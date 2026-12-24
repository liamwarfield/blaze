/*
 * Copyright 2019 The Starlark in Rust Authors.
 * Copyright (c) Facebook, Inc. and its affiliates.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     https://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use std::cmp;
use std::collections::HashMap;
use std::fmt;

use allocative::Allocative;
use dupe::Dupe;
use starlark_derive::Coerce;
use starlark_derive::Freeze;
use starlark_derive::StarlarkPagable;
use starlark_derive::Trace;
use starlark_map::Hashed;
use starlark_map::small_map::SmallMap;
use starlark_syntax::function_error;
use starlark_syntax::other_error;
use starlark_syntax::syntax::def::DefParamIndices;

use crate as starlark;
use crate::__macro_refs::coerce;
use crate::cast::transmute;
use crate::collections::symbol::map::SymbolMap;
use crate::docs::DocParam;
use crate::docs::DocParams;
use crate::docs::DocString;
use crate::eval::Arguments;
use crate::eval::Evaluator;
use crate::eval::ParametersParser;
use crate::eval::runtime::arguments::ArgSymbol;
use crate::eval::runtime::arguments::ArgumentsImpl;
use crate::eval::runtime::arguments::FunctionError;
use crate::eval::runtime::arguments::ResolvedArgName;
use crate::eval::runtime::params::display::PARAM_FMT_OPTIONAL;
use crate::eval::runtime::params::display::ParamFmt;
use crate::eval::runtime::params::display::fmt_param_spec;
use crate::hint::unlikely;
use crate::pagable::StarlarkPagable;
use crate::typing::ParamIsRequired;
use crate::typing::Ty;
use crate::values::Heap;
use crate::values::StringValue;
use crate::values::Value;
use crate::values::ValueLike;
use crate::values::dict::Dict;
use crate::values::dict::DictRef;

/// Describe parameter for [`ParametersSpec`].
#[derive(
    Debug, Clone, Copy, Dupe, PartialEq, Eq, PartialOrd, Ord, Trace, Freeze, Allocative
)]
pub enum ParametersSpecParam<V> {
    /// Parameter is required.
    Required,
    /// Parameter is optional (returned as `None`).
    Optional,
    /// Parameter has default value.
    Defaulted(V),
}

impl<V> ParametersSpecParam<V> {
    pub(crate) fn is_required(&self) -> ParamIsRequired {
        match self {
            ParametersSpecParam::Required => ParamIsRequired::Yes,
            ParametersSpecParam::Optional | ParametersSpecParam::Defaulted(_) => {
                ParamIsRequired::No
            }
        }
    }
}

#[derive(
    Debug,
    Copy,
    Clone,
    Dupe,
    Coerce,
    PartialEq,
    Trace,
    Freeze,
    Allocative,
    StarlarkPagable
)]
#[repr(C)]
#[starlark_pagable(bound = "V: StarlarkPagable")]
pub(crate) enum ParameterKind<V> {
    Required,
    /// When optional parameter is not supplied, there's no error,
    /// but the slot remains `None`.
    ///
    /// This is used only in native code, parameters of type `Option<T>` become `Optional`.
    Optional,
    Defaulted(V),
    Args,
    KWargs,
}

#[derive(Debug, Copy, Clone, Dupe, PartialEq, Eq, PartialOrd, Ord)]
enum CurrentParameterStyle {
    /// Parameter can be only filled positionally.
    PosOnly,
    /// Parameter can be filled positionally or by name.
    PosOrNamed,
    /// Parameter can be filled by name only.
    NamedOnly,
    /// No more args accepted.
    NoMore,
}

/// Builder for [`ParametersSpec`]
pub(crate) struct ParametersSpecBuilder<V> {
    function_name: String,
    java_def_name: Option<String>, // BLAZE PATCH 0052
    params: Vec<(String, ParameterKind<V>)>,
    names: SymbolMap<u32>,
    /// Number of parameters that can be filled only positionally.
    positional_only: usize,
    /// Number of parameters that can be filled positionally.
    positional: usize,

    /// Has the no_args been passed
    current_style: CurrentParameterStyle,

    args: Option<usize>,
    kwargs: Option<usize>,
}

/// Define a list of parameters. This code assumes that all names are distinct and that
/// `*args`/`**kwargs` occur in well-formed locations.
// V = Value, or FrozenValue
#[derive(Debug, Clone, Trace, Freeze, Allocative, StarlarkPagable)]
#[repr(C)]
#[starlark_pagable(bound = "V: StarlarkPagable")]
pub struct ParametersSpec<V> {
    /// Only used in error messages
    function_name: String,
    /// BLAZE PATCH 0052: the name of the `def` or `lambda` these are the parameters of (Java
    /// `StarlarkFunction.getName`); `None` for a builtin. Selects Java's argument errors of
    /// `StarlarkFunction` or of `BuiltinFunction`.
    java_def_name: Option<String>, // BLAZE PATCH 0052

    /// Parameters in the order they occur.
    param_kinds: Box<[ParameterKind<V>]>,
    /// Parameter names in the order they occur.
    param_names: Box<[String]>,
    /// Mapping from name to index where the argument lives.
    #[freeze(identity)]
    #[starlark_pagable(pagable)]
    pub(crate) names: SymbolMap<u32>,
    #[freeze(identity)]
    #[starlark_pagable(pagable)]
    indices: DefParamIndices,
}

impl<V> ParametersSpec<V> {
    /// BLAZE PATCH 0052: the function's name as Java's errors give it (a builtin's name).
    pub(crate) fn function_name(&self) -> &str {
        match &self.java_def_name {
            Some(n) => n,
            None => &self.function_name,
        }
    }
}

impl<V> ParametersSpecBuilder<V> {
    /// BLAZE PATCH 0052: these are the parameters of the `def` or `lambda` named `name`.
    pub(crate) fn set_java_def_name(&mut self, name: &str) {
        self.java_def_name = Some(name.to_owned());
    }

    fn add(&mut self, name: &str, val: ParameterKind<V>) {
        assert!(
            !matches!(val, ParameterKind::Args | ParameterKind::KWargs),
            "adding parameter `{}` to `{}",
            name,
            self.function_name
        );

        // Regular arguments cannot follow `**kwargs`, but can follow `*args`.
        assert!(
            self.current_style < CurrentParameterStyle::NoMore,
            "adding parameter `{}` to `{}",
            name,
            self.function_name
        );
        assert!(
            self.kwargs.is_none(),
            "adding parameter `{}` to `{}",
            name,
            self.function_name
        );

        let i = self.params.len();
        self.params.push((name.to_owned(), val));
        if self.current_style != CurrentParameterStyle::PosOnly {
            let old = self.names.insert(name, i.try_into().unwrap());
            assert!(old.is_none(), "Repeated parameter `{name}`");
        }
        if self.args.is_none() && self.current_style != CurrentParameterStyle::NamedOnly {
            // If you've already seen `args` or `no_args`, you can't enter these
            // positionally
            self.positional = i + 1;
            if self.current_style == CurrentParameterStyle::PosOnly {
                self.positional_only = i + 1;
            }
        }
    }

    /// Add a required parameter. Will be an error if the caller doesn't supply
    /// it. If you want to supply a position-only argument, prepend a `$` to
    /// the name.
    pub(crate) fn required(&mut self, name: &str) {
        self.add(name, ParameterKind::Required);
    }

    /// Add an optional parameter. Will be None if the caller doesn't supply it.
    /// If you want to supply a position-only argument, prepend a `$` to the
    /// name.
    pub(crate) fn optional(&mut self, name: &str) {
        self.add(name, ParameterKind::Optional);
    }

    /// Add an optional parameter. Will be the default value if the caller
    /// doesn't supply it. If you want to supply a position-only argument,
    /// prepend a `$` to the name.
    pub(crate) fn defaulted(&mut self, name: &str, val: V) {
        self.add(name, ParameterKind::Defaulted(val));
    }

    fn param(&mut self, name: &str, param: ParametersSpecParam<V>) {
        match param {
            ParametersSpecParam::Required => self.required(name),
            ParametersSpecParam::Optional => self.optional(name),
            ParametersSpecParam::Defaulted(x) => self.defaulted(name, x),
        }
    }

    /// Add an `*args` parameter which will be an iterable sequence of parameters,
    /// recorded into a [`Vec`]. A function can only have one `args`
    /// parameter. After this call, any subsequent
    /// [`required`](ParametersSpecBuilder::required),
    /// [`optional`](ParametersSpecBuilder::optional) or
    /// [`defaulted`](ParametersSpecBuilder::defaulted)
    /// parameters can _only_ be supplied by name.
    pub(crate) fn args(&mut self) {
        assert!(
            self.args.is_none(),
            "adding *args to `{}`",
            self.function_name
        );
        assert!(
            self.current_style < CurrentParameterStyle::NamedOnly,
            "adding *args to `{}`",
            self.function_name
        );
        assert!(
            self.kwargs.is_none(),
            "adding *args to `{}`",
            self.function_name
        );
        self.params.push(("*args".to_owned(), ParameterKind::Args));
        self.args = Some(self.params.len() - 1);
        self.current_style = CurrentParameterStyle::NamedOnly;
    }

    /// Following parameters can be filled positionally or by name.
    pub(crate) fn no_more_positional_only_args(&mut self) {
        assert_eq!(
            self.current_style,
            CurrentParameterStyle::PosOnly,
            "adding / to `{}`",
            self.function_name
        );
        self.current_style = CurrentParameterStyle::PosOrNamed;
    }

    /// This function has no `*args` parameter, corresponds to the Python parameter `*`.
    /// After this call, any subsequent
    /// [`required`](ParametersSpecBuilder::required),
    /// [`optional`](ParametersSpecBuilder::optional) or
    /// [`defaulted`](ParametersSpecBuilder::defaulted)
    /// parameters can _only_ be supplied by name.
    pub(crate) fn no_more_positional_args(&mut self) {
        assert!(self.args.is_none(), "adding * to `{}`", self.function_name);
        assert!(
            self.current_style < CurrentParameterStyle::NamedOnly,
            "adding * to `{}`",
            self.function_name
        );
        assert!(
            self.kwargs.is_none(),
            "adding * to `{}`",
            self.function_name
        );
        self.current_style = CurrentParameterStyle::NamedOnly;
    }

    /// Add a `**kwargs` parameter which will be a dictionary, recorded into a [`SmallMap`].
    /// A function can only have one `kwargs` parameter.
    /// parameter. After this call, any subsequent
    /// [`required`](ParametersSpecBuilder::required),
    /// [`optional`](ParametersSpecBuilder::optional) or
    /// [`defaulted`](ParametersSpecBuilder::defaulted)
    /// parameters can _only_ be supplied by position.
    pub(crate) fn kwargs(&mut self) {
        assert!(
            self.kwargs.is_none(),
            "adding **kwargs to `{}`",
            self.function_name
        );
        self.params
            .push(("**kwargs".to_owned(), ParameterKind::KWargs));
        self.current_style = CurrentParameterStyle::NoMore;
        self.kwargs = Some(self.params.len() - 1);
    }

    /// Construct the parameters specification.
    pub(crate) fn finish(self) -> ParametersSpec<V> {
        let ParametersSpecBuilder {
            function_name,
            java_def_name, // BLAZE PATCH 0052
            positional_only,
            positional,
            args,
            current_style,
            kwargs,
            params,
            names,
        } = self;
        let _ = current_style;
        let positional_only: u32 = positional_only.try_into().unwrap();
        let positional: u32 = positional.try_into().unwrap();
        assert!(positional_only <= positional, "building `{function_name}`");
        let (param_names, param_kinds): (Vec<String>, Vec<ParameterKind<V>>) =
            params.into_iter().unzip();
        ParametersSpec {
            function_name,
            java_def_name, // BLAZE PATCH 0052
            param_kinds: param_kinds.into_boxed_slice(),
            param_names: param_names.into_boxed_slice(),
            names,
            indices: DefParamIndices {
                num_positional_only: positional_only,
                num_positional: positional,
                args: args.map(|args| args.try_into().unwrap()),
                kwargs: kwargs.map(|kwargs| kwargs.try_into().unwrap()),
            },
        }
    }
}

impl<V> ParametersSpec<V> {
    /// Create a new [`ParametersSpec`] with the given function name and an advance capacity hint.
    pub(crate) fn with_capacity(
        function_name: String,
        capacity: usize,
    ) -> ParametersSpecBuilder<V> {
        ParametersSpecBuilder {
            function_name,
            java_def_name: None, // BLAZE PATCH 0052
            params: Vec::with_capacity(capacity),
            names: SymbolMap::with_capacity(capacity),
            positional_only: 0,
            positional: 0,
            current_style: CurrentParameterStyle::PosOnly,
            args: None,
            kwargs: None,
        }
    }

    /// Create a new [`ParametersSpec`].
    pub fn new_parts<'a>(
        function_name: &str,
        pos_only: impl IntoIterator<Item = (&'a str, ParametersSpecParam<V>)>,
        pos_or_named: impl IntoIterator<Item = (&'a str, ParametersSpecParam<V>)>,
        args: bool,
        named_only: impl IntoIterator<Item = (&'a str, ParametersSpecParam<V>)>,
        kwargs: bool,
    ) -> ParametersSpec<V> {
        let pos_only = pos_only.into_iter();
        let pos_or_named = pos_or_named.into_iter();
        let named_only = named_only.into_iter();

        let mut builder = ParametersSpec::with_capacity(
            function_name.to_owned(),
            pos_only.size_hint().0
                + pos_or_named.size_hint().0
                + args as usize
                + named_only.size_hint().0
                + kwargs as usize,
        );

        for (name, val) in pos_only {
            builder.param(name, val);
        }
        builder.no_more_positional_only_args();
        for (name, val) in pos_or_named {
            builder.param(name, val);
        }
        if args {
            builder.args();
        } else {
            builder.no_more_positional_args();
        }
        for (name, val) in named_only {
            builder.param(name, val);
        }
        if kwargs {
            builder.kwargs();
        }
        builder.finish()
    }

    /// Parameter parse with only named parameters.
    pub fn new_named_only<'a>(
        function_name: &str,
        named_only: impl IntoIterator<Item = (&'a str, ParametersSpecParam<V>)>,
    ) -> ParametersSpec<V> {
        Self::new_parts(
            function_name,
            std::iter::empty(),
            std::iter::empty(),
            false,
            named_only,
            false,
        )
    }

    /// Produce an approximate signature for the function, combining the name and arguments.
    pub fn signature(&self) -> String {
        let mut collector = String::new();
        self.collect_signature(&mut collector);
        collector
    }

    // Generate a good error message for it
    pub(crate) fn collect_signature(&self, collector: &mut String) {
        collector.push_str(&self.function_name);

        // We used to make the "name" of a function include all its parameters, but that is a lot of
        // details and visually crowds out everything else. Try disabling, although we might want it
        // in some contexts, so don't delete it.
    }

    /// Function parameter as they would appear in `def`
    /// (excluding types, default values and formatting).
    pub fn parameters_str(&self) -> String {
        #[cold]
        fn err(args: fmt::Arguments) -> String {
            if cfg!(test) {
                panic!("{}", args);
            }
            format!("<{args}>")
        }

        if let Some(args) = self.indices.args {
            if args != self.indices.num_positional {
                return err(format_args!(
                    "Inconsistent *args: {:?}, args={}, positional={}",
                    self.function_name, args, self.indices.num_positional
                ));
            }
        }
        if let Some(kwargs) = self.indices.kwargs {
            if kwargs as usize + 1 != self.param_kinds.len() {
                return err(format_args!(
                    "Inconsistent **kwargs: {:?}, kwargs={}, param_kinds.len()={}",
                    self.function_name,
                    kwargs,
                    self.param_kinds.len()
                ));
            }
        }

        let pf = |i: usize| {
            let name = self.param_names[i].as_str();
            let name = name.strip_prefix("**").unwrap_or(name);
            let name = name.strip_prefix("*").unwrap_or(name);
            ParamFmt {
                name,
                ty: None::<&str>,
                default: match self.param_kinds[i] {
                    ParameterKind::Defaulted(_) | ParameterKind::Optional => {
                        Some(PARAM_FMT_OPTIONAL)
                    }
                    ParameterKind::Required | ParameterKind::Args | ParameterKind::KWargs => None,
                },
            }
        };

        let mut s = String::new();
        fmt_param_spec(
            &mut s,
            self.indices.pos_only().map(pf),
            self.indices.pos_or_named().map(pf),
            self.indices.args.map(|a| a as usize).map(pf),
            self.indices.named_only(self.param_kinds.len()).map(pf),
            self.indices.kwargs.map(|a| a as usize).map(pf),
        )
        .unwrap();
        s
    }

    pub(crate) fn resolve_name(&self, name: Hashed<&str>) -> ResolvedArgName {
        let hash = name.hash();
        let param_index = self.names.get_hashed_str(name).copied();
        ResolvedArgName { hash, param_index }
    }

    pub(crate) fn has_args_or_kwargs(&self) -> bool {
        self.indices.args.is_some() || self.indices.kwargs.is_some()
    }

    /// Generate documentation for each of the parameters, using a custom formatter for default values.
    pub fn documentation_with_default_value_formatter<F>(
        &self,
        parameter_types: Vec<Ty>,
        mut parameter_docs: HashMap<String, Option<DocString>>,
        formatter: F,
    ) -> DocParams
    where
        F: Fn(&V) -> String,
    {
        assert_eq!(
            self.param_kinds.len(),
            parameter_types.len(),
            "function: `{}`",
            self.function_name,
        );

        let mut dp = |i: usize| -> DocParam {
            let name = self.param_names[i].as_str();
            let name = name.strip_prefix("**").unwrap_or(name);
            let name = name.strip_prefix("*").unwrap_or(name);

            let docs = parameter_docs.remove(name).flatten();

            let name = name.to_owned();

            DocParam {
                name,
                docs,
                typ: parameter_types[i].dupe(),
                default_value: match &self.param_kinds[i] {
                    ParameterKind::Required => None,
                    ParameterKind::Optional => Some(PARAM_FMT_OPTIONAL.to_owned()),
                    ParameterKind::Defaulted(v) => Some(formatter(v)),
                    ParameterKind::Args => None,
                    ParameterKind::KWargs => None,
                },
            }
        };

        DocParams {
            pos_only: self.indices.pos_only().map(&mut dp).collect(),
            pos_or_named: self.indices.pos_or_named().map(&mut dp).collect(),
            args: self.indices.args.map(|a| a as usize).map(&mut dp),
            named_only: self
                .indices
                .named_only(self.param_kinds.len())
                .map(&mut dp)
                .collect(),
            kwargs: self.indices.kwargs.map(|a| a as usize).map(&mut dp),
        }
    }
}

impl<'v, V: ValueLike<'v>> ParametersSpec<V> {
    pub(crate) fn as_value(&self) -> &ParametersSpec<Value<'v>> {
        // Everything is `repr(C)` and `Value` and `FrozenValue` have the same layout.
        unsafe { transmute!(&ParametersSpec<V>, &ParametersSpec<Value>, self) }
    }

    /// Number of function parameters.
    pub fn len(&self) -> usize {
        self.param_kinds.len()
    }
}

impl<'v> ParametersSpec<Value<'v>> {
    /// Move parameters from [`Arguments`] to a list of [`Value`],
    /// using the supplied [`ParametersSpec`].
    #[inline]
    fn collect_impl(
        &self,
        args: &Arguments<'v, '_>,
        slots: &mut [Option<Value<'v>>],
        heap: Heap<'v>,
    ) -> crate::Result<()> {
        self.collect_inline(&args.0, slots, heap)
    }

    /// Collect `N` arguments.
    ///
    /// This function is called by generated code.
    #[inline]
    fn collect_into_impl<const N: usize>(
        &self,
        args: &Arguments<'v, '_>,
        heap: Heap<'v>,
    ) -> crate::Result<[Option<Value<'v>>; N]> {
        let mut slots = [(); N].map(|_| None);
        self.collect(args, &mut slots, heap)?;
        Ok(slots)
    }

    /// A variant of `collect` that is always inlined
    /// for Def and NativeFunction that are hot-spots
    #[inline(always)]
    fn collect_inline_impl<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        args: &A,
        slots: &mut [Option<Value<'v>>],
        heap: Heap<'v>,
    ) -> crate::Result<()>
    where
        'v: 'a,
    {
        // If the arguments equal the length and the kinds, and we don't have any other args,
        // then no_args, *args and **kwargs must all be unset,
        // and we don't have to crate args/kwargs objects, we can skip everything else
        if args.pos().len() == (self.indices.num_positional as usize)
            && args.pos().len() == self.param_kinds.len()
            && args.named().is_empty()
            && args.args().is_none()
            && args.kwargs().is_none()
        {
            for (v, s) in args.pos().iter().zip(slots.iter_mut()) {
                *s = Some(*v);
            }

            return Ok(());
        }

        // BLAZE PATCH 0052: on failure, Java's error for the same call.
        self.collect_slow(args, slots, heap)
            .map_err(|e| self.java_argument_error(args, heap).unwrap_or(e))
    }

    /// BLAZE PATCH 0052: the error Java reports for a call of a function with these parameters
    /// with `args`, if Java rejects it: Java's argument processing replayed in Java's order
    /// (`Eval.evalCall`: positional arguments, named arguments, `*args`, `**kwargs`; then the
    /// callee's `call`). `None` when Java's processing accepts the arguments.
    #[cold]
    #[inline(never)]
    pub(crate) fn java_argument_error<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        args: &A,
        heap: Heap<'v>,
    ) -> Option<crate::Error>
    where
        'v: 'a,
    {
        self.java_argument_error_impl(args, heap, true) // BLAZE PATCH 0089
    }

    /// BLAZE PATCH 0089: the error Java raises while adding `args` (the arguments evaluated so
    /// far), before the callee's `call`.
    #[cold]
    #[inline(never)]
    pub(crate) fn java_add_time_error<'a, A: ArgumentsImpl<'v, 'a>>( // BLAZE PATCH 0089
        &self, // BLAZE PATCH 0089
        args: &A, // BLAZE PATCH 0089
        heap: Heap<'v>, // BLAZE PATCH 0089
    ) -> Option<crate::Error> // BLAZE PATCH 0089
    where
        'v: 'a,
    {
        self.java_argument_error_impl(args, heap, false) // BLAZE PATCH 0089
    }

    fn java_argument_error_impl<'a, A: ArgumentsImpl<'v, 'a>>( // BLAZE PATCH 0089
        &self, // BLAZE PATCH 0089
        args: &A, // BLAZE PATCH 0089
        heap: Heap<'v>, // BLAZE PATCH 0089
        call: bool, // BLAZE PATCH 0089
    ) -> Option<crate::Error> // BLAZE PATCH 0089
    where
        'v: 'a,
    {
        let mut p = JavaArgs::new(self);
        // BLAZE PATCH 0061: each error says which step of Java's evalCall raised it (binding an
        // argument, `*x`, `**x`, or the callee's `call`), for where Bazel locates it
        // (`eval::runtime::java_call`).
        let binding = FunctionError::JavaBinding; // BLAZE PATCH 0061
        let mut run = || -> Result<(), FunctionError> {
            for _ in args.pos() {
                p.add_positional().map_err(binding)?;
            }
            for (_, name) in args.names().names() {
                p.add_named(name.as_str()).map_err(binding)?;
            }
            if let Some(star) = args.args() {
                // Java: net/starlark/java/eval/Eval.java:733 Eval.evalCall
                let iter = star.iterate(heap).map_err(|_| {
                    FunctionError::JavaStar(format!(
                        "argument after * must be an iterable, not {}",
                        star.get_type()
                    ))
                })?;
                for _ in iter {
                    p.add_positional().map_err(binding)?;
                }
            }
            if let Some(kwargs) = args.kwargs() {
                let Some(dict) = DictRef::from_value(kwargs) else {
                    return Err(FunctionError::JavaStarStar(format!(
                        "argument after ** must be a dict, not {}",
                        kwargs.get_type()
                    )));
                };
                let keys: Vec<Value<'v>> = dict.keys().collect();
                drop(dict);
                crate::values::dict::dict_record_all_keys_accessed(kwargs); // BLAZE PATCH 0063
                for k in keys {
                    let Some(k) = k.unpack_str() else {
                        return Err(FunctionError::JavaStarStar(format!(
                            "keywords must be strings, not {}",
                            k.get_type()
                        )));
                    };
                    p.add_named(k).map_err(binding)?;
                }
            }
            if !call { // BLAZE PATCH 0089
                return Ok(()); // BLAZE PATCH 0089
            } // BLAZE PATCH 0089
            p.call().map_err(FunctionError::Bazel)
        };
        match run() {
            Ok(()) => None,
            Err(e) => Some(e.into()),
        }
    }

    /// BLAZE PATCH 0098: the values a call of the `def` with these parameters binds explicitly
    /// (Java's `locals` before `applyDefaultsReportMissingArgs`), one per parameter that is not
    /// `*args`/`**kwargs`, in Java's order: a positional argument (`*x` values
    /// included) for the ordinary parameter at its position, a named argument (`**x` entries
    /// included) for the parameter of its name. `None` when Java rejects the call before that
    /// point (`addPositionalArg` / `addNamedArg`, `*`/`**` values, too many positional arguments,
    /// unexpected names).
    // Java: net/starlark/java/eval/StarlarkFunction.java:509 StarlarkFunction.ArgumentProcessor.call
    #[cold] // BLAZE PATCH 0098
    #[inline(never)] // BLAZE PATCH 0098
    fn java_def_bound_values_impl<'a, A: ArgumentsImpl<'v, 'a>>( // BLAZE PATCH 0098
        &self, // BLAZE PATCH 0098
        args: &A, // BLAZE PATCH 0098
        heap: Heap<'v>, // BLAZE PATCH 0098
    ) -> Option<Vec<Option<Value<'v>>>> // BLAZE PATCH 0098
    where
        'v: 'a,
    {
        let mut p = JavaArgs::new(self); // BLAZE PATCH 0098
        let n = p.num_positional(); // BLAZE PATCH 0098
        let mut bound: Vec<Option<Value<'v>>> = vec![None; self.param_kinds.len()]; // BLAZE PATCH 0098
        let positional = |p: &mut JavaArgs<'_, Value<'v>>, bound: &mut Vec<Option<Value<'v>>>, v: Value<'v>| { // BLAZE PATCH 0098
            let at = p.positional; // BLAZE PATCH 0098
            p.add_positional().ok()?; // BLAZE PATCH 0098
            if at < n { // BLAZE PATCH 0098
                bound[at] = Some(v); // BLAZE PATCH 0098
            } // BLAZE PATCH 0098
            Some(()) // BLAZE PATCH 0098
        }; // BLAZE PATCH 0098
        let named = |p: &mut JavaArgs<'_, Value<'v>>, bound: &mut Vec<Option<Value<'v>>>, name: &str, v: Value<'v>| { // BLAZE PATCH 0098
            p.add_named(name).ok()?; // BLAZE PATCH 0098
            if let Some(i) = p.param_index(name) { // BLAZE PATCH 0098
                bound[i] = Some(v); // BLAZE PATCH 0098
            } // BLAZE PATCH 0098
            Some(()) // BLAZE PATCH 0098
        }; // BLAZE PATCH 0098
        for v in args.pos() { // BLAZE PATCH 0098
            positional(&mut p, &mut bound, *v)?; // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        for ((_, name), v) in args.names().names().iter().zip(args.named()) { // BLAZE PATCH 0098
            named(&mut p, &mut bound, name.as_str(), *v)?; // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        if let Some(star) = args.args() { // BLAZE PATCH 0098
            for v in star.iterate(heap).ok()? { // BLAZE PATCH 0098
                positional(&mut p, &mut bound, v)?; // BLAZE PATCH 0098
            } // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        if let Some(kwargs) = args.kwargs() { // BLAZE PATCH 0098
            let entries: Vec<(Value<'v>, Value<'v>)> = DictRef::from_value(kwargs)?.iter().collect(); // BLAZE PATCH 0098
            for (k, v) in entries { // BLAZE PATCH 0098
                named(&mut p, &mut bound, k.unpack_str()?, v)?; // BLAZE PATCH 0098
            } // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        p.call_before_defaults().ok()?; // BLAZE PATCH 0098
        Some( // BLAZE PATCH 0098
            p.non_residual() // BLAZE PATCH 0098
                .map(|i| bound[i]) // BLAZE PATCH 0098
                .collect(), // BLAZE PATCH 0098
        ) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    fn collect_slow<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        args: &A,
        slots: &mut [Option<Value<'v>>],
        heap: Heap<'v>,
    ) -> crate::Result<()>
    where
        'v: 'a,
    {
        /// Lazily initialized `kwargs` object.
        #[derive(Default)]
        struct LazyKwargs<'v> {
            kwargs: Option<SmallMap<StringValue<'v>, Value<'v>>>,
        }

        impl<'v> LazyKwargs<'v> {
            // Return true if the value is a duplicate
            #[inline(always)]
            fn insert(&mut self, key: Hashed<StringValue<'v>>, val: Value<'v>) -> bool {
                match &mut self.kwargs {
                    None => {
                        let mut mp = SmallMap::with_capacity(12);
                        mp.insert_hashed_unique_unchecked(key, val);
                        self.kwargs = Some(mp);
                        false
                    }
                    Some(mp) => mp.insert_hashed(key, val).is_some(),
                }
            }

            #[inline(always)]
            fn insert_unique_unchecked(&mut self, key: Hashed<StringValue<'v>>, val: Value<'v>) {
                match &mut self.kwargs {
                    None => {
                        let mut mp = SmallMap::with_capacity(12);
                        mp.insert_hashed_unique_unchecked(key, val);
                        self.kwargs = Some(mp);
                    }
                    Some(mp) => {
                        mp.insert_hashed_unique_unchecked(key, val);
                    }
                }
            }

            fn alloc(self, heap: Heap<'v>) -> Value<'v> {
                let kwargs = match self.kwargs {
                    Some(kwargs) => Dict::new(coerce(kwargs)),
                    None => Dict::default(),
                };
                heap.alloc(kwargs)
            }
        }

        let len = self.param_kinds.len();
        // We might do unchecked stuff later on, so make sure we have as many slots as we expect
        assert!(slots.len() >= len);

        let mut star_args = Vec::new();
        let mut kwargs = LazyKwargs::default();
        let mut next_position = 0;

        // First deal with positional parameters
        if args.pos().len() <= (self.indices.num_positional as usize) {
            // fast path for when we don't need to bounce down to filling in args
            for (v, s) in args.pos().iter().zip(slots.iter_mut()) {
                *s = Some(*v);
            }
            next_position = args.pos().len();
        } else {
            for v in args.pos() {
                if next_position < (self.indices.num_positional as usize) {
                    slots[next_position] = Some(*v);
                    next_position += 1;
                } else {
                    star_args.push(*v);
                }
            }
        }

        // Next deal with named parameters
        // The lowest position at which we've written a name.
        // If at the end lowest_name is less than next_position, we got the same variable twice.
        // So no duplicate checking until after all positional arguments
        let mut lowest_name = usize::MAX;
        // Avoid a lot of loop setup etc in the common case
        if !args.names().names().is_empty() {
            for ((name, name_value), v) in args.names().names().iter().zip(args.named()) {
                // Safe to use new_unchecked because hash for the Value and str are the same
                match name.get_index_from_param_spec(self) {
                    None => {
                        kwargs.insert_unique_unchecked(
                            Hashed::new_unchecked(name.small_hash(), *name_value),
                            *v,
                        );
                    }
                    Some(i) => {
                        slots[i] = Some(*v);
                        lowest_name = cmp::min(lowest_name, i);
                    }
                }
            }
        }

        // Next up are the *args parameters
        if let Some(param_args) = args.args() {
            for v in param_args
                .iterate(heap)
                .map_err(|_| FunctionError::ArgsArrayIsNotIterable)?
            {
                if next_position < (self.indices.num_positional as usize) {
                    slots[next_position] = Some(v);
                    next_position += 1;
                } else {
                    star_args.push(v);
                }
            }
        }

        // Check if the named arguments clashed with the positional arguments
        if unlikely(next_position > lowest_name) {
            return Err(FunctionError::RepeatedArg {
                name: self.param_names[lowest_name].clone(),
            }
            .into());
        }

        // Now insert the kwargs, if there are any
        if let Some(param_kwargs) = args.kwargs() {
            match DictRef::from_value(param_kwargs) {
                Some(y) => {
                    crate::values::dict::dict_record_all_keys_accessed(param_kwargs); // BLAZE PATCH 0063
                    for (k, v) in y.iter_hashed() {
                        match StringValue::new(*k.key()) {
                            None => return Err(FunctionError::ArgsValueIsNotString.into()),
                            Some(s) => {
                                let repeat = match self
                                    .names
                                    .get_hashed_string_value(Hashed::new_unchecked(k.hash(), s))
                                {
                                    None => kwargs.insert(Hashed::new_unchecked(k.hash(), s), v),
                                    Some(i) => {
                                        let this_slot = &mut slots[*i as usize];
                                        let repeat = this_slot.is_some();
                                        *this_slot = Some(v);
                                        repeat
                                    }
                                };
                                if unlikely(repeat) {
                                    return Err(FunctionError::RepeatedArg {
                                        name: s.as_str().to_owned(),
                                    }
                                    .into());
                                }
                            }
                        }
                    }
                }
                None => return Err(FunctionError::KwArgsIsNotDict.into()),
            }
        }

        // We have moved parameters into all the relevant slots, so need to finalise things.
        // We need to set default values and error if any required values are missing
        let kinds = &*self.param_kinds;
        // This code is very hot, and setting up iterators was a noticeable bottleneck.
        for index in next_position..kinds.len() {
            // The number of locals must be at least the number of parameters, see `collect`
            // which reserves `max(_, kinds.len())`.
            let slot = unsafe { slots.get_unchecked_mut(index) };
            let def = unsafe { kinds.get_unchecked(index) };

            // We know that up to next_position got filled positionally, so we don't need to check those
            if slot.is_some() {
                continue;
            }
            match def {
                ParameterKind::Required => {
                    let function_name = &self.function_name;
                    let param_name = &self.param_names[index];
                    if index < self.indices.num_positional_only as usize {
                        return Err(function_error!(
                            "Missing positional-only parameter `{param_name}` for call to `{function_name}`",
                        ));
                    } else if index >= self.indices.num_positional as usize {
                        return Err(function_error!(
                            "Missing named-only parameter `{param_name}` for call to `{function_name}`",
                        ));
                    } else {
                        return Err(function_error!(
                            "Missing parameter `{param_name}` for call to `{function_name}`"
                        ));
                    }
                }
                ParameterKind::Defaulted(x) => {
                    *slot = Some(x.to_value());
                }
                _ => {}
            }
        }

        // Now set the kwargs/args slots, if they are requested, and fail it they are absent but used
        // Note that we deliberately give warnings about missing parameters _before_ giving warnings
        // about unexpected extra parameters, so if a user misspells an argument they get a better error.
        if let Some(args_pos) = self.indices.args {
            slots[args_pos as usize] = Some(heap.alloc_tuple(&star_args));
        } else if unlikely(!star_args.is_empty()) {
            return Err(FunctionError::ExtraPositionalArg {
                count: star_args.len(),
                function: self.signature(),
            }
            .into());
        }

        if let Some(kwargs_pos) = self.indices.kwargs {
            slots[kwargs_pos as usize] = Some(kwargs.alloc(heap));
        } else if let Some(kwargs) = kwargs.kwargs {
            return Err(FunctionError::ExtraNamedArg {
                names: kwargs.keys().map(|x| x.as_str().to_owned()).collect(),
                function: self.signature(),
            }
            .into());
        }
        Ok(())
    }

    /// Check if current parameters can be filled with given arguments signature.
    #[allow(clippy::needless_range_loop)]
    fn can_fill_with_args_impl(&self, pos: usize, names: &[&str]) -> bool {
        let mut filled = vec![false; self.param_kinds.len()];
        for p in 0..pos {
            if p < (self.indices.num_positional as usize) {
                filled[p] = true;
            } else if self.indices.args.is_some() {
                // Filled into `*args`.
            } else {
                return false;
            }
        }
        if pos > (self.indices.num_positional as usize) && self.indices.args.is_none() {
            return false;
        }
        for name in names {
            match self.names.get_str(name) {
                Some(i) => {
                    if filled[*i as usize] {
                        // Duplicate argument.
                        return false;
                    }
                    filled[*i as usize] = true;
                }
                None => {
                    if self.indices.kwargs.is_none() {
                        return false;
                    }
                }
            }
        }
        for (filled, p) in filled.iter().zip(self.param_kinds.iter()) {
            if *filled {
                continue;
            }
            match p {
                ParameterKind::Args => {}
                ParameterKind::KWargs => {}
                ParameterKind::Defaulted(_) => {}
                ParameterKind::Optional => {}
                ParameterKind::Required => return false,
            }
        }
        true
    }

    /// Create a [`ParametersParser`] for given arguments.
    #[inline]
    fn parser_impl<R, F>(
        &self,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
        k: F,
    ) -> crate::Result<R>
    where
        F: FnOnce(&mut ParametersParser<'v, '_>, &mut Evaluator<'v, '_, '_>) -> crate::Result<R>,
    {
        eval.alloca_init(
            self.len(),
            || None,
            |slots, eval| {
                self.collect_inline(&args.0, slots, eval.heap())?;
                let mut parser = ParametersParser::new(slots, &self.param_names);
                let r = k(&mut parser, eval)?;
                if !parser.is_eof() {
                    return Err(other_error!(
                        "Parser for `{}` did not consume all arguments",
                        self.function_name
                    ));
                }
                Ok(r)
            },
        )
    }
}

impl<'v, V: ValueLike<'v>> ParametersSpec<V> {
    /// Collect `N` arguments.
    ///
    /// This function is called by generated code.
    #[inline]
    pub fn collect_into<const N: usize>(
        &self,
        args: &Arguments<'v, '_>,
        heap: Heap<'v>,
    ) -> crate::Result<[Option<Value<'v>>; N]> {
        self.as_value().collect_into_impl(args, heap)
    }

    /// Move parameters from [`Arguments`] to a list of [`Value`],
    /// using the supplied [`ParametersSpec`].
    #[inline]
    pub fn collect(
        &self,
        args: &Arguments<'v, '_>,
        slots: &mut [Option<Value<'v>>],
        heap: Heap<'v>,
    ) -> crate::Result<()> {
        self.as_value().collect_impl(args, slots, heap)
    }

    /// Generate documentation for each of the parameters.
    ///
    /// # Arguments
    /// * `parameter_types` should be a mapping of parameter index to type
    /// * `parameter_docs` should be a mapping of parameter name to possible documentation for
    ///                    that parameter
    #[inline]
    pub fn documentation(
        &self,
        parameter_types: Vec<Ty>,
        parameter_docs: HashMap<String, Option<DocString>>,
    ) -> DocParams {
        self.as_value().documentation_with_default_value_formatter(
            parameter_types,
            parameter_docs,
            |v| v.to_value().to_repr(),
        )
    }

    /// Create a [`ParametersParser`] for given arguments.
    #[inline]
    pub fn parser<R, F>(
        &self,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
        k: F,
    ) -> crate::Result<R>
    where
        F: FnOnce(&mut ParametersParser<'v, '_>, &mut Evaluator<'v, '_, '_>) -> crate::Result<R>,
    {
        self.as_value().parser_impl(args, eval, k)
    }

    /// A variant of `collect` that is always inlined
    /// for Def and NativeFunction that are hot-spots
    #[inline(always)]
    pub(crate) fn collect_inline<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        args: &A,
        slots: &mut [Option<Value<'v>>],
        heap: Heap<'v>,
    ) -> crate::Result<()>
    where
        'v: 'a,
    {
        self.as_value().collect_inline_impl(args, slots, heap)
    }

    /// BLAZE PATCH 0098: see `java_def_bound_values_impl`.
    pub(crate) fn java_def_bound_values<'a, A: ArgumentsImpl<'v, 'a>>( // BLAZE PATCH 0098
        &self, // BLAZE PATCH 0098
        args: &A, // BLAZE PATCH 0098
        heap: Heap<'v>, // BLAZE PATCH 0098
    ) -> Option<Vec<Option<Value<'v>>>> // BLAZE PATCH 0098
    where
        'v: 'a,
    {
        self.as_value().java_def_bound_values_impl(args, heap) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    /// BLAZE PATCH 0098: the name of the parameter at Java position `index` (Java
    /// `getParameterNames().get(index)`: the parameters that are not `*args`/`**kwargs`, in
    /// order).
    pub(crate) fn java_parameter_name(&self, index: usize) -> Option<String> { // BLAZE PATCH 0098
        let p = JavaArgs::new(self); // BLAZE PATCH 0098
        let i = p.non_residual().nth(index)?; // BLAZE PATCH 0098
        Some(self.param_names[i].clone()) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    /// Check if current parameters can be filled with given arguments signature.
    pub fn can_fill_with_args(&self, pos: usize, names: &[&str]) -> bool {
        self.as_value().can_fill_with_args_impl(pos, names)
    }
}

/// BLAZE PATCH 0052: Java's argument processors without the values: which parameters are set,
/// and the errors in Java's order and wording.
// Java: net/starlark/java/eval/StarlarkFunction.java:302 StarlarkFunction.ArgumentProcessor
// Java: net/starlark/java/eval/BuiltinFunction.java:229 BuiltinFunction.ArgumentProcessor
struct JavaArgs<'s, V> {
    spec: &'s ParametersSpec<V>,
    /// Java `locals` / `vector`: which of the non-residual parameters are set.
    filled: Vec<bool>,
    /// def: numNonSurplusPositionalArgs. builtin: argIndex.
    positional: usize,
    /// builtin: unexpectedPositionalArgCount.
    unexpected_positional: usize,
    /// def: unexpectedNamedArgs.
    unexpected_named: Vec<String>,
    /// Names bound to `**kwargs`.
    kwargs: Vec<String>,
}

impl<'s, V> JavaArgs<'s, V> {
    fn new(spec: &'s ParametersSpec<V>) -> Self {
        JavaArgs {
            spec,
            filled: vec![false; spec.param_kinds.len()],
            positional: 0,
            unexpected_positional: 0,
            unexpected_named: Vec::new(),
            kwargs: Vec::new(),
        }
    }

    fn is_residual(&self, i: usize) -> bool {
        matches!(
            self.spec.param_kinds[i],
            ParameterKind::Args | ParameterKind::KWargs
        )
    }

    /// The number of parameters before `*args`/`**kwargs` that can be set positionally
    /// (Java `getNumOrdinaryParameters`; for a builtin, its `isPositional` parameters).
    fn num_positional(&self) -> usize {
        self.spec.indices.num_positional as usize
    }

    /// Indices of the parameters that are not `*args`/`**kwargs`, in order.
    fn non_residual(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.spec.param_kinds.len()).filter(|i| !self.is_residual(*i))
    }

    fn name(&self) -> &str {
        match &self.spec.java_def_name {
            Some(n) => n,
            None => &self.spec.function_name,
        }
    }

    fn plural(n: usize) -> &'static str {
        if n == 1 { "" } else { "s" }
    }

    fn add_positional(&mut self) -> Result<(), String> {
        let n = self.num_positional();
        if self.spec.java_def_name.is_some() {
            // Java: StarlarkFunction.java:432 addPositionalArg
            if self.positional < n {
                self.filled[self.positional] = true;
                self.positional += 1;
            } else if self.spec.indices.args.is_some() {
            } else {
                self.positional += 1;
            }
        } else {
            // Java: BuiltinFunction.java:309 addPositionalArg
            if self.positional < n {
                self.filled[self.positional] = true;
                self.positional += 1;
            } else if self.spec.indices.args.is_some() {
            } else {
                self.unexpected_positional += 1;
            }
        }
        Ok(())
    }

    fn param_index(&self, name: &str) -> Option<usize> {
        self.non_residual()
            .find(|i| self.spec.param_names[*i] == name)
    }

    fn add_named(&mut self, name: &str) -> Result<(), String> {
        let f = self.spec.java_def_name.as_deref().unwrap_or(&self.spec.function_name); // BLAZE PATCH 0052
        let has_kwargs = self.spec.indices.kwargs.is_some();
        if self.spec.java_def_name.is_some() {
            // Java: StarlarkFunction.java:458 addNamedArg
            match self.param_index(name) {
                Some(i) => {
                    if self.filled[i] {
                        return Err(format!(
                            "{f}() got multiple values for parameter '{name}'"
                        ));
                    }
                    self.filled[i] = true;
                }
                None if has_kwargs => {
                    if self.kwargs.iter().any(|k| k == name) {
                        return Err(format!(
                            "{f}() got multiple values for parameter '{name}'"
                        ));
                    }
                    self.kwargs.push(name.to_owned());
                }
                None => self.unexpected_named.push(name.to_owned()),
            }
            return Ok(());
        }
        // Java: BuiltinFunction.java:322 addNamedArg
        let spill = |this: &mut Self| -> Result<(), String> {
            if this.kwargs.iter().any(|k| k == name) {
                return Err(format!(
                    "{f}() got multiple values for keyword argument '{name}'"
                ));
            }
            this.kwargs.push(name.to_owned());
            Ok(())
        };
        match self.param_index(name) {
            None => {
                if !has_kwargs {
                    let all: Vec<&str> = self
                        .non_residual()
                        .map(|i| self.spec.param_names[i].as_str())
                        .collect();
                    return Err(format!(
                        "{f}() got unexpected keyword argument '{name}'{}",
                        crate::errors::spell_checker::did_you_mean(name, all)
                    ));
                }
                spill(self)
            }
            Some(i) if i < self.spec.indices.num_positional_only as usize => {
                if !has_kwargs {
                    return Err(format!(
                        "{f}() got named argument for positional-only parameter '{name}'"
                    ));
                }
                spill(self)
            }
            Some(i) => {
                if self.filled[i] {
                    return Err(format!(
                        "{f}() got multiple values for argument '{name}'"
                    ));
                }
                self.filled[i] = true;
                Ok(())
            }
        }
    }

    /// BLAZE PATCH 0098: the checks of a `def`'s `call` before its dynamic type check (moved
    /// here from `call`, patch 0052): too many positional arguments, unexpected names.
    // Java: net/starlark/java/eval/StarlarkFunction.java:509 StarlarkFunction.ArgumentProcessor.call
    fn call_before_defaults(&self) -> Result<(), String> { // BLAZE PATCH 0098
        let f = self.name(); // BLAZE PATCH 0098
        let n = self.num_positional(); // BLAZE PATCH 0098
        if self.positional > n {
            if n > 0 {
                return Err(format!(
                    "{f}() accepts no more than {n} positional argument{} but got {}",
                    Self::plural(n),
                    self.positional
                ));
            }
            return Err(format!(
                "{f}() does not accept positional arguments, but got {}",
                self.positional
            ));
        }
        if !self.unexpected_named.is_empty() {
            let u = &self.unexpected_named;
            let hint = if u.len() == 1 {
                let names: Vec<&str> = self
                    .non_residual()
                    .map(|i| self.spec.param_names[i].as_str())
                    .collect();
                crate::errors::spell_checker::did_you_mean(&u[0], names)
            } else {
                String::new()
            };
            return Err(format!(
                "{f}() got unexpected keyword argument{}: {}{hint}",
                Self::plural(u.len()),
                u.join(", ")
            ));
        }
        Ok(()) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    fn call(&mut self) -> Result<(), String> {
        let f = self.name().to_owned();
        let n = self.num_positional();
        let required = |i: usize| matches!(self.spec.param_kinds[i], ParameterKind::Required);
        if self.spec.java_def_name.is_some() {
            // Java: StarlarkFunction.java:497 ArgumentProcessor.call
            self.call_before_defaults()?; // BLAZE PATCH 0098
            // Java: StarlarkFunction.java:399 applyDefaultsReportMissingArgs
            let mut missing_positional = Vec::new();
            let mut missing_kwonly = Vec::new();
            for i in self.non_residual().filter(|i| *i >= self.positional) {
                if self.filled[i] || !required(i) {
                    continue;
                }
                if i < n {
                    missing_positional.push(self.spec.param_names[i].clone());
                } else {
                    missing_kwonly.push(self.spec.param_names[i].clone());
                }
            }
            if !missing_positional.is_empty() {
                return Err(format!(
                    "{f}() missing {} required positional argument{}: {}",
                    missing_positional.len(),
                    Self::plural(missing_positional.len()),
                    missing_positional.join(", ")
                ));
            }
            if !missing_kwonly.is_empty() {
                return Err(format!(
                    "{f}() missing {} required keyword-only argument{}: {}",
                    missing_kwonly.len(),
                    Self::plural(missing_kwonly.len()),
                    missing_kwonly.join(", ")
                ));
            }
            return Ok(());
        }
        // Java: BuiltinFunction.java:420 ArgumentProcessor.call
        if self.unexpected_positional > 0 {
            if self.positional == 0 {
                return Err(format!("{f}() got unexpected positional argument"));
            }
            return Err(format!(
                "{f}() accepts no more than {} positional argument{} but got {}",
                self.positional,
                Self::plural(self.positional),
                self.positional + self.unexpected_positional
            ));
        }
        // Java: BuiltinFunction.java:455 applyDefaultsReportMissingArgs
        let mut missing_positional = Vec::new();
        let mut missing_named = Vec::new();
        for i in self.non_residual() {
            if self.filled[i] || !required(i) {
                continue;
            }
            if i < n {
                missing_positional.push(self.spec.param_names[i].clone());
            } else {
                missing_named.push(self.spec.param_names[i].clone());
            }
        }
        if !missing_positional.is_empty() {
            return Err(format!(
                "{f}() missing {} required positional argument{}: {}",
                missing_positional.len(),
                Self::plural(missing_positional.len()),
                missing_positional.join(", ")
            ));
        }
        if !missing_named.is_empty() {
            return Err(format!(
                "{f}() missing {} required named argument{}: {}",
                missing_named.len(),
                Self::plural(missing_named.len()),
                missing_named.join(", ")
            ));
        }
        Ok(())
    }
}

impl<V: Copy> ParametersSpec<V> { // BLAZE PATCH 0065
    /// BLAZE PATCH 0065: the parameters as Java's `StarlarkFunction` lists them (ordinary, // BLAZE PATCH 0065
    /// keyword-only, `*args`, `**kwargs`): each name with its role and its default value. // BLAZE PATCH 0065
    /// BLAZE PATCH 0106: `star_name(i)` is the source identifier of the `*` or `**` parameter at // BLAZE PATCH 0106
    /// index `i` (the spec itself names them `*args` and `**kwargs`). // BLAZE PATCH 0106
    pub(crate) fn blaze_java_parameters(&self, star_name: impl Fn(usize) -> String) -> Vec<(String, crate::eval::compiler::def::DefParameterRole, Option<V>)> { // BLAZE PATCH 0065, 0106
        use crate::eval::compiler::def::DefParameterRole; // BLAZE PATCH 0065
        let default_of = |i: usize| match &self.param_kinds[i] { // BLAZE PATCH 0065
            ParameterKind::Defaulted(v) => Some(*v), // BLAZE PATCH 0065
            _ => None, // BLAZE PATCH 0065
        }; // BLAZE PATCH 0065
        let num_positional = self.indices.num_positional as usize; // BLAZE PATCH 0065
        let args = self.indices.args.map(|i| i as usize); // BLAZE PATCH 0065
        let kwargs = self.indices.kwargs.map(|i| i as usize); // BLAZE PATCH 0065
        let mut result = Vec::new(); // BLAZE PATCH 0065
        for i in 0..num_positional { // BLAZE PATCH 0065
            result.push((self.param_names[i].clone(), DefParameterRole::Ordinary, default_of(i))); // BLAZE PATCH 0065
        } // BLAZE PATCH 0065
        for i in num_positional..self.param_names.len() { // BLAZE PATCH 0065
            if Some(i) != args && Some(i) != kwargs { // BLAZE PATCH 0065
                result.push((self.param_names[i].clone(), DefParameterRole::KeywordOnly, default_of(i))); // BLAZE PATCH 0065
            } // BLAZE PATCH 0065
        } // BLAZE PATCH 0065
        // Java binds `*a` and `**kw` by their own identifiers, after the keyword-only parameters // BLAZE PATCH 0106
        // (net/starlark/java/syntax/Resolver.java:1106-1117). // BLAZE PATCH 0106
        if let Some(i) = args { // BLAZE PATCH 0065
            result.push((star_name(i), DefParameterRole::Varargs, None)); // BLAZE PATCH 0106
        } // BLAZE PATCH 0065
        if let Some(i) = kwargs { // BLAZE PATCH 0065
            result.push((star_name(i), DefParameterRole::Kwargs, None)); // BLAZE PATCH 0106
        } // BLAZE PATCH 0065
        result // BLAZE PATCH 0065
    } // BLAZE PATCH 0065
} // BLAZE PATCH 0065
