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

//! Implementation of `def`.

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::fmt;
use std::fmt::Write;
use std::ptr;

use allocative::Allocative;
use derivative::Derivative;
use derive_more::Display;
use dupe::Dupe;
use starlark_derive::NoSerialize;
use starlark_derive::StarlarkPagable;
use starlark_derive::VisitSpanMut;
use starlark_derive::starlark_value;
use starlark_map::StarlarkHasher;
use starlark_syntax::eval_exception::EvalException;
use starlark_syntax::slice_vec_ext::SliceExt;
use starlark_syntax::syntax::def::DefParam;
use starlark_syntax::syntax::def::DefParamIndices;
use starlark_syntax::syntax::def::DefParamKind;
use starlark_syntax::syntax::def::DefParams;

use crate as starlark;
use crate::any::ProvidesStaticType;
use crate::codemap::CodeMap;
use crate::codemap::FileSpan; // BLAZE PATCH 0024
use crate::codemap::Spanned;
use crate::collections::Hashed;
use crate::const_frozen_string;
use crate::docs::DocFunction;
use crate::docs::DocItem;
use crate::docs::DocMember;
use crate::docs::DocString;
use crate::docs::DocStringKind;
use crate::environment::FrozenModuleData;
use crate::environment::Globals;
use crate::eval::Arguments;
use crate::eval::bc::bytecode::Bc;
use crate::eval::bc::frame::alloca_frame;
use crate::eval::compiler::Compiler;
use crate::eval::compiler::def_inline::InlineDefBody;
use crate::eval::compiler::def_inline::inline_def_body;
use crate::eval::compiler::error::CompilerInternalError;
use crate::eval::compiler::expr::ExprCompiled;
use crate::eval::compiler::opt_ctx::OptCtx;
use crate::eval::compiler::scope::Captured;
use crate::eval::compiler::scope::ScopeId;
use crate::eval::compiler::scope::payload::CstAssignIdent;
use crate::eval::compiler::scope::payload::CstParameter;
use crate::eval::compiler::scope::payload::CstPayload;
use crate::eval::compiler::scope::payload::CstStmt;
use crate::eval::compiler::scope::payload::CstTypeExpr;
use crate::eval::compiler::span::IrSpanned;
use crate::eval::compiler::stmt::OptimizeOnFreezeContext;
use crate::eval::compiler::stmt::StmtCompileContext;
use crate::eval::compiler::stmt::StmtsCompiled;
use crate::eval::runtime::arguments::ArgumentsImpl;
use crate::eval::runtime::arguments::ResolvedArgName;
use crate::eval::runtime::evaluator::Evaluator;
use crate::eval::runtime::frame_span::FrameSpan;
use crate::eval::runtime::frozen_file_span::FrozenFileSpan;
use crate::eval::runtime::params::spec::ParametersSpec;
use crate::eval::runtime::profile::instant::ProfilerInstant;
use crate::eval::runtime::slots::LocalSlotId;
use crate::eval::runtime::slots::LocalSlotIdCapturedOrNot;
use crate::pagable::StarlarkPagable;
use crate::register_starlark_any;
use crate::starlark_complex_values;
use crate::static_starlark_value;
use crate::typing::ParamSpec;
use crate::typing::Ty;
use crate::typing::callable_param::ParamIsRequired;
use crate::util::arc_str::ArcStr;
use crate::values::Freeze;
use crate::values::FreezeResult;
use crate::values::Freezer;
use crate::values::FrozenHeap;
use crate::values::FrozenStringValue;
use crate::values::FrozenValue;
use crate::values::Heap;
use crate::values::StarlarkValue;
use crate::values::Trace;
use crate::values::Tracer;
use crate::values::Value;
use crate::values::ValueLike;
use crate::values::any::AtomicFrozenAnyValueOption;
use crate::values::any::FrozenAnyValue;
use crate::values::function::FUNCTION_TYPE;
use crate::values::types::any_array::AnyArray;
use crate::values::types::any_array::FrozenAnyArray;
use crate::values::typing::type_compiled::compiled::TypeCompiled;

static_starlark_value!(VALUE_EMPTY_PARAMETER_CAPTURES: AnyArray<LocalSlotId> = AnyArray::empty());

#[derive(thiserror::Error, Debug)]
enum DefError {
    #[error("Function has no type, while function was compiled with return type (internal error)")]
    CheckReturnTypeNoType,
}

/// Store frozen `StmtCompiled`.
/// This is initialized in `post_freeze`.
struct StmtCompiledCell {
    cell: UnsafeCell<Bc>,
}

unsafe impl<'v> Trace<'v> for StmtCompiledCell {
    fn trace(&mut self, _: &Tracer<'v>) {
        // Bytecode contains only frozen values.
    }
}

unsafe impl Sync for StmtCompiledCell {}
unsafe impl Send for StmtCompiledCell {}

impl StmtCompiledCell {
    fn new() -> StmtCompiledCell {
        StmtCompiledCell {
            cell: UnsafeCell::new(Bc::default()),
        }
    }

    /// This function is unsafe if other thread is executing the stmt.
    unsafe fn set(&self, value: Bc) {
        unsafe {
            ptr::drop_in_place(self.cell.get());
            ptr::write(self.cell.get(), value);
        }
    }

    fn get(&self) -> &Bc {
        unsafe { &*self.cell.get() }
    }
}

#[derive(Clone, Debug, VisitSpanMut, StarlarkPagable)]
pub(crate) struct ParameterName {
    pub(crate) name: String,
    captured: Captured,
}

#[derive(Clone, Debug, VisitSpanMut, StarlarkPagable)]
#[starlark_pagable(bound = "T: StarlarkPagable")]
pub(crate) enum ParameterCompiled<T> {
    Normal(
        /// Name.
        ParameterName,
        /// Type.
        Option<TypeCompiled<FrozenValue>>,
        /// Default value.
        Option<T>,
    ),
    Args(ParameterName, Option<TypeCompiled<FrozenValue>>),
    KwArgs(ParameterName, Option<TypeCompiled<FrozenValue>>),
}

impl<T> ParameterCompiled<T> {
    pub(crate) fn map_expr<U>(&self, f: impl FnMut(&T) -> U) -> ParameterCompiled<U> {
        match self {
            ParameterCompiled::Normal(n, o, t) => {
                ParameterCompiled::Normal(n.clone(), *o, t.as_ref().map(f))
            }
            ParameterCompiled::Args(n, o) => ParameterCompiled::Args(n.clone(), *o),
            ParameterCompiled::KwArgs(n, o) => ParameterCompiled::KwArgs(n.clone(), *o),
        }
    }

    pub(crate) fn accepts_positional(&self) -> bool {
        match self {
            ParameterCompiled::Normal(..) => true,
            _ => false,
        }
    }

    pub(crate) fn captured(&self) -> Captured {
        self.name_ty().0.captured
    }

    pub(crate) fn name_ty(&self) -> (&ParameterName, Option<TypeCompiled<FrozenValue>>) {
        match self {
            Self::Normal(n, t, _) => (n, *t),
            Self::Args(n, t) => (n, *t),
            Self::KwArgs(n, t) => (n, *t),
        }
    }

    pub(crate) fn has_type(&self) -> bool {
        match self.name_ty() {
            (_, Some(_)) => true,
            _ => false,
        }
    }

    pub(crate) fn ty(&self) -> Ty {
        match self.name_ty() {
            (_, Some(t)) => t.as_ty().clone(),
            (_, None) => Ty::any(),
        }
    }

    pub(crate) fn required(&self) -> ParamIsRequired {
        match self {
            ParameterCompiled::Normal(_, _, None) => ParamIsRequired::Yes,
            ParameterCompiled::Normal(_, _, Some(_)) => ParamIsRequired::No,
            ParameterCompiled::Args(..) => ParamIsRequired::No,
            ParameterCompiled::KwArgs(..) => ParamIsRequired::No,
        }
    }

    pub(crate) fn is_star_or_star_star(&self) -> bool {
        matches!(
            self,
            ParameterCompiled::Args(_, _) | ParameterCompiled::KwArgs(_, _)
        )
    }
}

#[derive(Debug, Clone, VisitSpanMut, StarlarkPagable)]
#[starlark_pagable(bound = "T: StarlarkPagable")]
pub(crate) struct ParametersCompiled<T> {
    pub(crate) params: Vec<IrSpanned<ParameterCompiled<T>>>,
    #[starlark_pagable(pagable)]
    pub(crate) indices: DefParamIndices,
}

impl<T> ParametersCompiled<T> {
    /// How many expressions this parameters references (default values and types).
    pub(crate) fn count_exprs(&self) -> u32 {
        let mut count = 0;
        for p in &self.params {
            p.map_expr(|_e| count += 1);
        }
        count
    }

    /// How many parameter variables?
    pub(crate) fn count_param_variables(&self) -> u32 {
        self.params.len().try_into().unwrap()
    }

    /// Any parameter has type annotation?
    pub(crate) fn has_types(&self) -> bool {
        self.params.iter().any(|p| p.has_type())
    }

    /// Has `*args` or `*kwargs` parameter? `*` is fine.
    pub(crate) fn has_args_or_kwargs(&self) -> bool {
        self.params.iter().any(|p| {
            matches!(
                p.node,
                ParameterCompiled::Args(..) | ParameterCompiled::KwArgs(..)
            )
        })
    }

    pub(crate) fn parameter_captures(&self) -> Vec<LocalSlotId> {
        self.params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                if p.captured() == Captured::Yes {
                    Some(LocalSlotId(i as u32))
                } else {
                    None
                }
            })
            .collect()
    }

    pub(crate) fn to_ty_params(&self) -> ParamSpec {
        ParamSpec::new_parts(
            self.indices.pos_only().map(|i| {
                let p = &self.params[i].node;
                (p.required(), p.ty())
            }),
            self.indices.pos_or_named().map(|i| {
                let p = &self.params[i].node;
                (
                    ArcStr::from(p.name_ty().0.name.as_str()),
                    p.required(),
                    p.ty(),
                )
            }),
            self.indices.args.map(|i| {
                let p = &self.params[i as usize].node;
                p.ty()
            }),
            self.indices.named_only(self.params.len()).map(|i| {
                let p = &self.params[i].node;
                (
                    ArcStr::from(p.name_ty().0.name.as_str()),
                    p.required(),
                    p.ty(),
                )
            }),
            self.indices.kwargs.map(|i| {
                let p = &self.params[i as usize].node;
                p.ty()
            }),
        )
        // TODO(nga): do not unwrap.
        .unwrap()
    }
}

/// Copy local variable slot to nested function.
#[derive(
    Debug,
    Clone,
    Dupe,
    pagable::Pagable,
    starlark_derive::StarlarkPagableViaPagable
)]
pub(crate) struct CopySlotFromParent {
    /// Slot in the outer function.
    pub(crate) parent: LocalSlotIdCapturedOrNot,
    /// Slot in the nested function.
    pub(crate) child: LocalSlotIdCapturedOrNot,
}

/// BLAZE PATCH 0073: the slot of a comprehension variable and the comprehension's lexical
/// scope, as offsets in the function's file: the comprehension, and its first iterable, which
/// is resolved outside it (Java `Resolver.ComprehensionBinding.inScope`, Resolver.java:168).
#[derive(
    Debug,
    Clone,
    Copy,
    Dupe,
    pagable::Pagable,
    starlark_derive::StarlarkPagableViaPagable
)]
pub(crate) struct ComprehensionSlot { // BLAZE PATCH 0073
    pub(crate) slot: u32, // BLAZE PATCH 0073
    pub(crate) begin: u32, // BLAZE PATCH 0073
    pub(crate) end: u32, // BLAZE PATCH 0073
    pub(crate) iterable0_begin: u32, // BLAZE PATCH 0073
    pub(crate) iterable0_end: u32, // BLAZE PATCH 0073
} // BLAZE PATCH 0073

impl ComprehensionSlot { // BLAZE PATCH 0073
    /// Java `ComprehensionBinding.inScope(loc)` for a position `at` in the same file.
    pub(crate) fn in_scope(&self, at: u32) -> bool { // BLAZE PATCH 0073
        if at >= self.iterable0_begin && at < self.iterable0_end { // BLAZE PATCH 0073
            return false; // BLAZE PATCH 0073
        } // BLAZE PATCH 0073
        at >= self.begin && at < self.end // BLAZE PATCH 0073
    } // BLAZE PATCH 0073
} // BLAZE PATCH 0073

/// Static info for `def`, `lambda` or module.
#[derive(Derivative, Display, StarlarkPagable)]
#[derivative(Debug)]
#[display("DefInfo")]
pub(crate) struct DefInfo {
    pub(crate) name: FrozenStringValue,
    /// Span of function signature.
    pub(crate) signature_span: FrozenFileSpan,
    /// BLAZE PATCH 0024: where the function is declared, as Java reports it
    /// (net/starlark/java/eval/StarlarkFunction.java:172 `getLocation`): the name of a `def`,
    /// the whole expression of a `lambda` (so it starts at the `lambda` keyword).
    pub(crate) declaration_span: FrozenFileSpan,
    /// Indices of parameters, which are captured in nested defs.
    parameter_captures: FrozenAnyArray<LocalSlotId>,
    /// Type of this function, for the typechecker.
    #[starlark_pagable(pagable)]
    ty: Ty,
    /// Codemap of the file where the function is declared.
    pub(crate) codemap: FrozenAnyValue<CodeMap>,
    /// The raw docstring pulled out of the AST.
    pub(crate) docstring: Option<String>,
    /// Slots this scope uses, including for parameters and `parent`.
    /// Indexed by [`LocalSlotId`], values are variable names.
    pub(crate) used: FrozenAnyArray<FrozenStringValue>,
    /// Slots to copy from the parent.
    /// Module-level identifiers are not copied over, to avoid excess copying.
    pub(crate) parent: FrozenAnyArray<CopySlotFromParent>,
    /// BLAZE PATCH 0073: the slots of comprehension variables (see [`ComprehensionSlot`]).
    pub(crate) comprehension_slots: FrozenAnyArray<ComprehensionSlot>, // BLAZE PATCH 0073
    /// Statement compiled for non-frozen def.
    #[derivative(Debug = "ignore")]
    stmt_compiled: Bc,
    // The compiled expression for the body of this definition, to be run
    // after the parameters are evaluated.
    #[derivative(Debug = "ignore")]
    body_stmts: StmtsCompiled,
    /// How to compile the statement on freeze.
    stmt_compile_context: StmtCompileContext,
    /// Function can be inlined.
    pub(crate) inline_def_body: Option<InlineDefBody>,
    /// Globals captured during function or module creation.
    /// Only needed for debugger evaluation.
    pub(crate) globals: FrozenAnyValue<Globals>,
    /// BLAZE PATCH 0098: the function's static type for Java's dynamic type checks (Java
    /// `Resolver.Function.getFunctionType`), from the evaluator's `JavaFunctionTypes` when the
    /// function was compiled. Not paged (Blaze does not page modules).
    #[starlark_pagable(skip)] // BLAZE PATCH 0098
    #[derivative(Debug = "ignore")] // BLAZE PATCH 0098
    pub(crate) java_function_type: Option<std::sync::Arc<dyn crate::eval::JavaFunctionType>>, // BLAZE PATCH 0098
}

impl DefInfo {
    pub(crate) fn for_module(
        codemap: FrozenAnyValue<CodeMap>,
        local_names: FrozenAnyArray<FrozenStringValue>,
        parent: FrozenAnyArray<CopySlotFromParent>,
        comprehension_slots: FrozenAnyArray<ComprehensionSlot>, // BLAZE PATCH 0073
        globals: FrozenAnyValue<Globals>,
    ) -> DefInfo {
        DefInfo {
            name: const_frozen_string!("<module>"),
            signature_span: FrozenFileSpan::default(),
            declaration_span: FrozenFileSpan::default(), // BLAZE PATCH 0024
            parameter_captures: VALUE_EMPTY_PARAMETER_CAPTURES.unpack(),
            ty: Ty::any(),
            codemap,
            docstring: None,
            used: local_names,
            parent,
            comprehension_slots, // BLAZE PATCH 0073
            stmt_compiled: Bc::default(),
            body_stmts: StmtsCompiled::empty(),
            stmt_compile_context: StmtCompileContext::default(),
            inline_def_body: None,
            globals,
            java_function_type: None, // BLAZE PATCH 0098
        }
    }
}

#[derive(Clone, Debug, VisitSpanMut, StarlarkPagable)]
pub(crate) struct DefCompiled {
    pub(crate) function_name: String,
    pub(crate) params: ParametersCompiled<IrSpanned<ExprCompiled>>,
    pub(crate) return_type: Option<TypeCompiled<FrozenValue>>,
    pub(crate) info: FrozenAnyValue<DefInfo>,
}

impl Compiler<'_, '_, '_, '_> {
    fn parameter_name(&mut self, ident: &CstAssignIdent) -> ParameterName {
        let binding_id = ident.payload.expect("no binding for parameter");
        let binding = self.scope_data.get_binding(binding_id);
        ParameterName {
            name: ident.node.ident.clone(),
            captured: binding.captured,
        }
    }

    fn parameter(
        &mut self,
        x: &Spanned<DefParam<'_, CstPayload>>,
    ) -> Result<IrSpanned<ParameterCompiled<IrSpanned<ExprCompiled>>>, CompilerInternalError> {
        let span = FrameSpan::new(FrozenFileSpan::new(self.codemap, x.span));
        let parameter_name = self.parameter_name(x.ident);
        Ok(IrSpanned {
            span,
            node: match &x.node.kind {
                DefParamKind::Regular(_mode, default_value) => ParameterCompiled::Normal(
                    parameter_name,
                    self.expr_for_type(x.ty).map(|t| t.node),
                    default_value.as_ref().map(|d| self.expr(d)).transpose()?,
                ),
                DefParamKind::Args => ParameterCompiled::Args(
                    parameter_name,
                    self.expr_for_type(x.ty).map(|t| t.node),
                ),
                DefParamKind::Kwargs => ParameterCompiled::KwArgs(
                    parameter_name,
                    self.expr_for_type(x.ty).map(|t| t.node),
                ),
            },
        })
    }

    pub fn function(
        &mut self,
        name: &str,
        signature_span: FrozenFileSpan,
        declaration_span: FrozenFileSpan, // BLAZE PATCH 0024
        scope_id: ScopeId,
        params: &[CstParameter],
        return_type: Option<&CstTypeExpr>,
        suite: &CstStmt,
    ) -> Result<ExprCompiled, CompilerInternalError> {
        // BLAZE PATCH 0061: a function body is a new Java frame: no enclosing error location.
        self.with_java_handler(None, |this| { // BLAZE PATCH 0061
            this.function_body( // BLAZE PATCH 0061
                name, signature_span, declaration_span, scope_id, params, return_type, suite, // BLAZE PATCH 0061
            ) // BLAZE PATCH 0061
        }) // BLAZE PATCH 0061
    } // BLAZE PATCH 0061

    #[allow(clippy::too_many_arguments)] // BLAZE PATCH 0061
    fn function_body( // BLAZE PATCH 0061
        &mut self,
        name: &str,
        signature_span: FrozenFileSpan,
        declaration_span: FrozenFileSpan,
        scope_id: ScopeId,
        params: &[CstParameter],
        return_type: Option<&CstTypeExpr>,
        suite: &CstStmt,
    ) -> Result<ExprCompiled, CompilerInternalError> {
        let file = self.codemap.file_span(suite.span);
        let function_name = format!("{}.{}", file.file.filename(), name);
        let name = self.eval.frozen_heap().alloc_str_intern(name);

        let DefParams { params, indices } = match DefParams::unpack(params, &self.codemap) {
            Ok(def_params) => def_params,
            Err(e) => return Err(CompilerInternalError::from_eval_exception(e)),
        };

        // The parameters run in the scope of the parent, so compile them with the outer
        // scope
        let params: Vec<_> = params
            .iter()
            .map(|x| self.parameter(x))
            .collect::<Result<_, CompilerInternalError>>()?;
        let params = ParametersCompiled { params, indices };
        let return_type = self.expr_for_type(return_type).map(|t| t.node);

        let ty = Ty::function(
            params.to_ty_params(),
            return_type.map_or(Ty::any(), |t| t.as_ty().clone()),
        );

        self.enter_scope(scope_id);

        let docstring = DocString::extract_raw_starlark_docstring(suite);
        let body = self.stmt(suite, false)?;
        let scope_id = self.exit_scope();
        let scope_names = self.scope_data.get_scope(scope_id);

        let has_types = return_type.is_some() || params.has_types();

        // BLAZE PATCH 0098: Java's static type of this function, keyed by where it is declared.
        let java_function_type = self // BLAZE PATCH 0098
            .eval // BLAZE PATCH 0098
            .java_function_types // BLAZE PATCH 0098
            .and_then(|t| t.function_type(declaration_span.span().begin().get())); // BLAZE PATCH 0098

        // BLAZE PATCH 0098: a function with Java's dynamic type checks is not inlined (the checks
        // run in its call).
        let inline_def_body = if has_types || java_function_type.is_some() { // BLAZE PATCH 0098
            // It is harder to inline if a function declares parameter types or return type.
            None
        } else {
            inline_def_body(&params, &body)
        };

        let param_count = params.count_param_variables();

        let used = self
            .eval
            .frozen_heap()
            .alloc_any_array_value(&scope_names.used);
        let info = self.eval.module_env.frozen_heap().alloc_any_value(DefInfo {
            name,
            signature_span,
            declaration_span, // BLAZE PATCH 0024
            parameter_captures: self
                .eval
                .frozen_heap()
                .alloc_any_array_value(&params.parameter_captures()),
            ty,
            codemap: self.codemap,
            docstring,
            used,
            parent: self
                .eval
                .frozen_heap()
                .alloc_any_array_value(&scope_names.parent),
            comprehension_slots: self // BLAZE PATCH 0073
                .eval // BLAZE PATCH 0073
                .frozen_heap() // BLAZE PATCH 0073
                .alloc_any_array_value(&scope_names.comprehension_slots), // BLAZE PATCH 0073
            stmt_compiled: body.as_bc(
                &self.compile_context(return_type.is_some()),
                used,
                param_count,
                self.eval.module_env.frozen_heap(),
            ),
            body_stmts: body,
            inline_def_body,
            stmt_compile_context: self.compile_context(return_type.is_some()),
            globals: self.globals,
            java_function_type, // BLAZE PATCH 0098
        });

        Ok(ExprCompiled::Def(DefCompiled {
            function_name,
            params,
            return_type,
            info,
        }))
    }
}

/// Starlark function internal representation and implementation of
/// [`StarlarkValue`].
#[derive(
    Derivative,
    NoSerialize,
    ProvidesStaticType,
    Trace,
    Allocative,
    starlark_derive::StarlarkPagable
)]
#[derivative(Debug)]
pub(crate) struct DefGen<V> {
    pub(crate) parameters: ParametersSpec<V>, // The parameters, **kwargs etc including defaults (which are evaluated afresh each time)
    /// Indices of parameters, which are captured in nested defs.
    /// This is a copy of `DefInfo.parameter_captures`.
    parameter_captures: FrozenAnyArray<LocalSlotId>,
    // The types of the parameters.
    // (Sparse indexed array, (0, argm T) implies parameter 0 named arg must have type T).
    parameter_types: Vec<(LocalSlotId, String, TypeCompiled<FrozenValue>)>,
    pub(crate) return_type: Option<TypeCompiled<FrozenValue>>, // The return type annotation for the function
    /// Data created during function compilation but before function instantiation.
    /// `DefInfo` can be shared by multiple `def` instances, for example,
    /// `lambda` functions can be instantiated multiple times.
    pub(crate) def_info: FrozenAnyValue<DefInfo>,
    /// Any variables captured from the outer scope (nested def/lambda).
    /// Values are either [`Value`] or [`FrozenValue`] pointing respectively to
    /// [`ValueCaptured`] or [`FrozenValueCaptured`].
    captured: Vec<V>,
    /// BLAZE PATCH 0067: `str` of the extra value of the module the function was created in, // BLAZE PATCH 0067
    /// when that module was still executing (`module` is then `None` until it is frozen): Java's // BLAZE PATCH 0067
    /// `StarlarkFunction` knows its module (and the module's client data, printed by `repr`) // BLAZE PATCH 0067
    /// from creation on. `None` without an extra value (or a `None` one). // BLAZE PATCH 0067
    #[derivative(Debug = "ignore")] // BLAZE PATCH 0067
    creation_module_extra: Option<String>, // BLAZE PATCH 0067
    // Important to ignore these field as it probably references DefGen in a cycle
    #[derivative(Debug = "ignore")]
    /// A reference to the module where the function is defined after the module has been frozen.
    /// When the module is not frozen yet, this field contains `None`, and function's module
    /// can be accessed from evaluator's module.
    #[allocative(skip)]
    pub(crate) module: AtomicFrozenAnyValueOption<FrozenModuleData>,
    /// This field is only used in `FrozenDef`. It is populated in `post_freeze`.
    #[derivative(Debug = "ignore")]
    #[allocative(skip)]
    #[starlark_pagable(
        serialize_with = "serialize_optimized_on_freeze_stmt",
        deserialize_with = "deserialize_optimized_on_freeze_stmt"
    )]
    optimized_on_freeze_stmt: StmtCompiledCell,
}

fn serialize_optimized_on_freeze_stmt(
    cell: &StmtCompiledCell,
    ctx: &mut dyn crate::pagable::StarlarkSerializeContext,
) -> crate::Result<()> {
    // SAFETY: `StmtCompiledCell::set` is only called from `DefGen::post_freeze`,
    // which runs as part of the freeze pipeline before the frozen def is
    // exposed to any caller. Pagable serialization is downstream of freeze,
    // so the cell is stable here.
    let bc: &Bc = unsafe { &*cell.cell.get() };
    <Bc as crate::pagable::StarlarkSerialize>::starlark_serialize(bc, ctx)
}

fn deserialize_optimized_on_freeze_stmt(
    ctx: &mut dyn crate::pagable::StarlarkDeserializeContext<'_>,
) -> crate::Result<StmtCompiledCell> {
    Ok(StmtCompiledCell {
        cell: UnsafeCell::new(
            <Bc as crate::pagable::StarlarkDeserialize>::starlark_deserialize(ctx)?,
        ),
    })
}

impl<V> Display for DefGen<V> {
    // BLAZE PATCH 0009: Java StarlarkFunction.repr (StarlarkFunction.java:222):
    // `<function NAME>`, plus ` from CLIENT_DATA` when the defining module has client data (the
    // frozen module's extra value, its `str`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<function {}", self.def_info.name.as_str())?; // BLAZE PATCH 0009
        let module = self.module.load_relaxed(); // BLAZE PATCH 0009
        if let Some(extra) = module.and_then(|m| m.as_ref().extra_value) { // BLAZE PATCH 0009
            if !extra.is_none() { // BLAZE PATCH 0009
                write!(f, " from {}", extra.to_value().to_str())?; // BLAZE PATCH 0009
            } // BLAZE PATCH 0009
        } else if let Some(extra) = &self.creation_module_extra { // BLAZE PATCH 0067
            // The defining module is still executing (Java: the module is known from creation). // BLAZE PATCH 0067
            write!(f, " from {extra}")?; // BLAZE PATCH 0067
        } // BLAZE PATCH 0067
        write!(f, ">") // BLAZE PATCH 0009
    }
}

pub(crate) type Def<'v> = DefGen<Value<'v>>;
pub(crate) type FrozenDef = DefGen<FrozenValue>;

/// BLAZE PATCH 0065: the role of a parameter (Java `StarlarkFunction`'s order). // BLAZE PATCH 0065
#[derive(Debug, Clone, Copy, PartialEq, Eq)] // BLAZE PATCH 0065
pub enum DefParameterRole { // BLAZE PATCH 0065
    /// A parameter that can be given positionally. // BLAZE PATCH 0065
    Ordinary, // BLAZE PATCH 0065
    /// A parameter after `*` or `*args`. // BLAZE PATCH 0065
    KeywordOnly, // BLAZE PATCH 0065
    /// `*args`. // BLAZE PATCH 0065
    Varargs, // BLAZE PATCH 0065
    /// `**kwargs`. // BLAZE PATCH 0065
    Kwargs, // BLAZE PATCH 0065
} // BLAZE PATCH 0065

/// BLAZE PATCH 0065: a parameter of a `def` (see [`DefModule::def_parameters`]). // BLAZE PATCH 0065
#[derive(Debug, Clone)] // BLAZE PATCH 0065
pub struct DefParameter<'v> { // BLAZE PATCH 0065
    /// The parameter's name. // BLAZE PATCH 0065
    pub name: String, // BLAZE PATCH 0065
    /// The parameter's role. // BLAZE PATCH 0065
    pub role: DefParameterRole, // BLAZE PATCH 0065
    /// The default value (`None` for a mandatory parameter, `*args` and `**kwargs`). // BLAZE PATCH 0065
    pub default_value: Option<Value<'v>>, // BLAZE PATCH 0065
} // BLAZE PATCH 0065

/// BLAZE PATCH 0017: the module a `def` or `lambda` was defined in (Java
/// net/starlark/java/eval/StarlarkFunction.java:195 `StarlarkFunction.getModule`), or the module
/// whose top level is executing.
///
/// Identity is the compiled file ([`CodeMap`]): Bazel executes each compiled file once, into one
/// module, so the file stands for the module. [`DefModule::file_name`] is the name the file was
/// compiled with, which is how Blaze finds the module's `BazelModuleContext`.
#[derive(Clone)]
pub struct DefModule<'v> {
    codemap: CodeMap,
    /// The frozen module, once the defining module is frozen (`None` while it still executes).
    frozen: Option<FrozenAnyValue<FrozenModuleData>>,
    _marker: std::marker::PhantomData<Value<'v>>,
}

impl<'v> DefModule<'v> {
    /// The module `function` was defined in, if it is a `def` or `lambda` (Java
    /// `fn.getModule()` for a `StarlarkFunction`); `None` for other values.
    pub fn of_function(function: Value<'v>) -> Option<DefModule<'v>> {
        let (def_info, module) = if let Some(f) = function.downcast_ref::<Def<'v>>() {
            (f.def_info, f.module.load_relaxed())
        } else if let Some(f) = function.downcast_ref::<FrozenDef>() {
            (f.def_info, f.module.load_relaxed())
        } else {
            return None;
        };
        Some(DefModule {
            codemap: def_info.codemap.as_ref().dupe(),
            frozen: module,
            _marker: std::marker::PhantomData,
        })
    }

    /// The name of a `def` (`"lambda"` for a lambda), as Java `StarlarkFunction.getName`;
    /// `None` for other values.
    pub fn def_name(function: Value<'v>) -> Option<String> {
        let def_info = if let Some(f) = function.downcast_ref::<Def<'v>>() {
            f.def_info
        } else if let Some(f) = function.downcast_ref::<FrozenDef>() {
            f.def_info
        } else {
            return None;
        };
        Some(def_info.name.as_str().to_owned())
    }

    pub(crate) fn of_module_def_info(def_info: FrozenAnyValue<DefInfo>) -> DefModule<'v> {
        DefModule {
            codemap: def_info.codemap.as_ref().dupe(),
            frozen: None,
            _marker: std::marker::PhantomData,
        }
    }

    /// BLAZE PATCH 0065: the parameters of a `def` or `lambda` as Java's `StarlarkFunction` // BLAZE PATCH 0065
    /// lists them (`getParameterNames`, `getNumOrdinaryParameters`, // BLAZE PATCH 0065
    /// `getNumKeywordOnlyParameters`, `hasVarargs`, `hasKwargs`, `getDefaultValue`); `None` for // BLAZE PATCH 0065
    /// other values. // BLAZE PATCH 0065
    pub fn def_parameters(function: Value<'v>) -> Option<Vec<DefParameter<'v>>> { // BLAZE PATCH 0065
        // BLAZE PATCH 0106: parameter `i` lives in local slot `i` (the slot names are the source // BLAZE PATCH 0106
        // identifiers), so the slot names give the `*` and `**` parameters their own names. // BLAZE PATCH 0106
        let slot_name = |def_info: FrozenAnyValue<DefInfo>| move |i: usize| def_info.used.as_slice()[i].as_str().to_owned(); // BLAZE PATCH 0106
        let params: Vec<(String, DefParameterRole, Option<Value<'v>>)> = // BLAZE PATCH 0065
            if let Some(f) = function.downcast_ref::<Def<'v>>() { // BLAZE PATCH 0065
                f.parameters.blaze_java_parameters(slot_name(f.def_info)) // BLAZE PATCH 0065, 0106
            } else if let Some(f) = function.downcast_ref::<FrozenDef>() { // BLAZE PATCH 0065
                f.parameters // BLAZE PATCH 0065
                    .blaze_java_parameters(slot_name(f.def_info)) // BLAZE PATCH 0065, 0106
                    .into_iter() // BLAZE PATCH 0065
                    .map(|(n, r, d)| (n, r, d.map(|v| v.to_value()))) // BLAZE PATCH 0065
                    .collect() // BLAZE PATCH 0065
            } else { // BLAZE PATCH 0065
                return None; // BLAZE PATCH 0065
            }; // BLAZE PATCH 0065
        Some( // BLAZE PATCH 0065
            params // BLAZE PATCH 0065
                .into_iter() // BLAZE PATCH 0065
                .map(|(name, role, default_value)| DefParameter { name, role, default_value }) // BLAZE PATCH 0065
                .collect(), // BLAZE PATCH 0065
        ) // BLAZE PATCH 0065
    } // BLAZE PATCH 0065

    /// BLAZE PATCH 0065: the docstring of a `def` (Java `StarlarkFunction.getDocumentation`, // BLAZE PATCH 0065
    /// the raw string); `Some(None)` without one, `None` for values that are not a `def`. // BLAZE PATCH 0065
    pub fn def_docstring(function: Value<'v>) -> Option<Option<String>> { // BLAZE PATCH 0065
        let def_info = if let Some(f) = function.downcast_ref::<Def<'v>>() { // BLAZE PATCH 0065
            f.def_info // BLAZE PATCH 0065
        } else if let Some(f) = function.downcast_ref::<FrozenDef>() { // BLAZE PATCH 0065
            f.def_info // BLAZE PATCH 0065
        } else { // BLAZE PATCH 0065
            return None; // BLAZE PATCH 0065
        }; // BLAZE PATCH 0065
        Some(def_info.docstring.clone()) // BLAZE PATCH 0065
    } // BLAZE PATCH 0065

    /// BLAZE PATCH 0098: the static type of a `def` or `lambda` that the evaluator's // BLAZE PATCH 0098
    /// `JavaFunctionTypes` gave it when it was compiled (Java `StarlarkFunction.getStarlarkType`, // BLAZE PATCH 0098
    /// net/starlark/java/eval/StarlarkFunction.java:96: `rfn.getFunctionType()`, `ANY` when it // BLAZE PATCH 0098
    /// is null, read by `TypeChecker.type`, TypeChecker.java:150); `Some(None)` for one without a // BLAZE PATCH 0098
    /// type, `None` for values that are not a `def` or `lambda`. // BLAZE PATCH 0098
    pub fn def_java_function_type( // BLAZE PATCH 0098
        function: Value<'v>, // BLAZE PATCH 0098
    ) -> Option<Option<std::sync::Arc<dyn crate::eval::JavaFunctionType>>> { // BLAZE PATCH 0098
        Self::def_info_of_function(function).map(|d| d.java_function_type.clone()) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    /// BLAZE PATCH 0024: where `function` (a `def` or `lambda`) is declared, Java
    /// `StarlarkFunction.getLocation()` (net/starlark/java/eval/StarlarkFunction.java:172): the
    /// span of the name of a `def`, or of the whole `lambda` expression. Its start is the
    /// position Java prints. `None` for other values.
    pub fn declaration_span(function: Value<'v>) -> Option<FileSpan> {
        let def_info = if let Some(f) = function.downcast_ref::<Def<'v>>() {
            f.def_info
        } else if let Some(f) = function.downcast_ref::<FrozenDef>() {
            f.def_info
        } else {
            return None;
        };
        Some(def_info.declaration_span.to_file_span())
    }

    /// BLAZE PATCH 0083: the static info of a `def` or `lambda` value.
    pub(crate) fn def_info_of_function(function: Value<'v>) -> Option<FrozenAnyValue<DefInfo>> { // BLAZE PATCH 0083
        if let Some(f) = function.downcast_ref::<Def<'v>>() { // BLAZE PATCH 0083
            Some(f.def_info) // BLAZE PATCH 0083
        } else { // BLAZE PATCH 0083
            function.downcast_ref::<FrozenDef>().map(|f| f.def_info) // BLAZE PATCH 0083
        } // BLAZE PATCH 0083
    } // BLAZE PATCH 0083

    /// BLAZE PATCH 0081: Java `StarlarkFunction.isGlobal()`
    /// (net/starlark/java/eval/StarlarkFunction.java:91, `module.getGlobal(getName()) == this`):
    /// whether `function` (a `def` or `lambda`) is the global of its name in its module (a `def`
    /// at a file's top level not rebound since; never a lambda or a nested `def`). The module is
    /// the frozen one once frozen, else the module `eval` executes, where the function was
    /// created. `None` for other values.
    pub fn is_global(function: Value<'v>, eval: &Evaluator<'v, '_, '_>) -> Option<bool> { // BLAZE PATCH 0081
        let (def_info, module) = if let Some(f) = function.downcast_ref::<Def<'v>>() { // BLAZE PATCH 0081
            (f.def_info, f.module.load_relaxed()) // BLAZE PATCH 0081
        } else if let Some(f) = function.downcast_ref::<FrozenDef>() { // BLAZE PATCH 0081
            (f.def_info, f.module.load_relaxed()) // BLAZE PATCH 0081
        } else { // BLAZE PATCH 0081
            return None; // BLAZE PATCH 0081
        }; // BLAZE PATCH 0081
        let name = def_info.name.as_str(); // BLAZE PATCH 0081
        let global = match module { // BLAZE PATCH 0081
            Some(m) => m // BLAZE PATCH 0081
                .names // BLAZE PATCH 0081
                .get_name(name) // BLAZE PATCH 0081
                .and_then(|(slot, _)| m.get_slot(slot)) // BLAZE PATCH 0081
                .map(|v| v.to_value()), // BLAZE PATCH 0081
            None => eval // BLAZE PATCH 0081
                .module() // BLAZE PATCH 0081
                .get_any_visibility(crate::collections::Hashed::new(name)) // BLAZE PATCH 0081
                .map(|(v, _)| v), // BLAZE PATCH 0081
        }; // BLAZE PATCH 0081
        Some(global.is_some_and(|g| g.ptr_eq(function))) // BLAZE PATCH 0081
    } // BLAZE PATCH 0081

    /// BLAZE PATCH 0081: Java `StarlarkCallable.getLocation()` of any callable value: a `def`'s
    /// or `lambda`'s declaration ([`DefModule::declaration_span`], Java
    /// `StarlarkFunction.getLocation`), or a native callable's own location (patch 0066,
    /// `StarlarkValue::callable_location`); `None` for `Location.BUILTIN` and non-callables.
    pub fn callable_location(function: Value<'v>) -> Option<FileSpan> { // BLAZE PATCH 0081
        Self::declaration_span(function).or_else(|| function.get_ref().callable_location()) // BLAZE PATCH 0081
    } // BLAZE PATCH 0081

    /// The compiled file of the module.
    pub fn codemap(&self) -> &CodeMap {
        &self.codemap
    }

    /// The name the module's file was compiled with.
    pub fn file_name(&self) -> &str {
        self.codemap.filename()
    }

    /// Whether the defining module is frozen.
    pub fn is_frozen(&self) -> bool {
        self.frozen.is_some()
    }

    /// BLAZE PATCH 0022: the extra value of the frozen defining module
    /// (`FrozenModule::extra_value`), Java `Module.getClientData()` of `fn.getModule()`. `None`
    /// while the defining module still executes: then it is the module of the evaluator running
    /// the function (`Evaluator::module().extra_value()`), since an evaluator has one mutable
    /// module.
    pub fn frozen_extra_value(&self) -> Option<FrozenValue> {
        self.frozen.and_then(|module| module.extra_value)
    }

    /// BLAZE PATCH 0065: the globals of the frozen defining module in definition order (Java // BLAZE PATCH 0065
    /// `Module.getGlobals()` as `StarlarkFunctionInfoExtractor` searches it), `None` while the // BLAZE PATCH 0065
    /// module is not frozen. starlark-rust keeps `load` bindings among the names (see // BLAZE PATCH 0065
    /// `get_global`). // BLAZE PATCH 0065
    pub fn frozen_globals(&self) -> Option<Vec<(String, FrozenValue)>> { // BLAZE PATCH 0065
        let module = self.frozen?; // BLAZE PATCH 0065
        Some( // BLAZE PATCH 0065
            module // BLAZE PATCH 0065
                .names // BLAZE PATCH 0065
                .all_symbols() // BLAZE PATCH 0065
                .filter_map(|(name, slot)| Some((name.as_str().to_owned(), module.slots.get_slot(slot)?))) // BLAZE PATCH 0065
                .collect(), // BLAZE PATCH 0065
        ) // BLAZE PATCH 0065
    } // BLAZE PATCH 0065

    /// Whether `self` and `other` are the same module (same compiled file).
    pub fn same_module(&self, other: &DefModule) -> bool {
        self.codemap == other.codemap
    }

    /// Java `Module.getGlobal(name)`: the module's global `name`, `_private` names included. A
    /// frozen module is read directly; a module that is still executing can only be read through
    /// the evaluator executing it, so this returns `None` when `eval` is not executing this
    /// module's top level.
    ///
    /// Deviation: starlark-rust keeps `load` bindings among the module's names, so a loaded name
    /// is found too (Java: a file-local binding, not a global). For Bazel's use, "is `fn` the
    /// global of its own module named `fn.getName()`", this cannot change the answer: a loaded
    /// value was defined in another module.
    pub fn get_global(&self, name: &str, eval: &Evaluator<'v, '_, '_>) -> Option<Value<'v>> {
        match self.frozen {
            Some(module) => {
                let (slot, _) = module.names.get_name(name)?;
                module.slots.get_slot(slot).map(|v| v.to_value())
            }
            None => {
                let current = eval.module_def_info?;
                if current.codemap.as_ref() != &self.codemap {
                    return None;
                }
                eval.module_env
                    .get_any_visibility(Hashed::new(name))
                    .map(|(v, _)| v)
            }
        }
    }
}

impl fmt::Debug for DefModule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DefModule")
            .field("file_name", &self.file_name())
            .field("frozen", &self.is_frozen())
            .finish()
    }
}

starlark_complex_values!(Def);

impl<'v> Def<'v> {
    pub(crate) fn new(
        parameters: ParametersSpec<Value<'v>>,
        parameter_types: Vec<(LocalSlotId, String, TypeCompiled<FrozenValue>)>,
        return_type: Option<TypeCompiled<FrozenValue>>,
        stmt: FrozenAnyValue<DefInfo>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<Value<'v>> {
        let captured = stmt
            .parent
            .as_ref()
            .map(|copy| eval.clone_slot_capture(copy, &stmt));
        let frozen_module = eval.top_frame_def_frozen_module(false)?; // BLAZE PATCH 0067
        // A function created by a function of an already frozen module has that module; one // BLAZE PATCH 0067
        // created by the executing module's code has the executing module (Java // BLAZE PATCH 0067
        // `StarlarkFunction.module`), whose extra value is read now. // BLAZE PATCH 0067
        let creation_module_extra = match frozen_module { // BLAZE PATCH 0067
            Some(_) => None, // BLAZE PATCH 0067
            None => eval // BLAZE PATCH 0067
                .module() // BLAZE PATCH 0067
                .extra_value() // BLAZE PATCH 0067
                .filter(|extra| !extra.is_none()) // BLAZE PATCH 0067
                .map(|extra| extra.to_str()), // BLAZE PATCH 0067
        }; // BLAZE PATCH 0067
        Ok(eval.heap().alloc(Self {
            parameters,
            parameter_captures: stmt.parameter_captures,
            parameter_types,
            return_type,
            captured,
            creation_module_extra, // BLAZE PATCH 0067
            module: AtomicFrozenAnyValueOption::new(frozen_module), // BLAZE PATCH 0067
            optimized_on_freeze_stmt: StmtCompiledCell::new(),
            def_info: stmt,
        }))
    }
}

impl<'v> Freeze for Def<'v> {
    type Frozen = FrozenDef;

    fn freeze(self, freezer: &Freezer) -> FreezeResult<Self::Frozen> {
        let parameters = self.parameters.freeze(freezer)?;
        let parameter_types = self.parameter_types.freeze(freezer)?;
        let return_type = self.return_type.freeze(freezer)?;
        let captured = self.captured.try_map(|x| x.freeze(freezer))?;
        let creation_module_extra = self.creation_module_extra; // BLAZE PATCH 0067
        let module = AtomicFrozenAnyValueOption::new(self.module.load_relaxed());
        Ok(FrozenDef {
            parameters,
            parameter_captures: self.parameter_captures,
            parameter_types,
            return_type,
            def_info: self.def_info,
            captured,
            creation_module_extra, // BLAZE PATCH 0067
            module,
            optimized_on_freeze_stmt: self.optimized_on_freeze_stmt,
        })
    }
}

pub(crate) trait DefLike<'v> {
    const FROZEN: bool;
}

impl<'v> DefLike<'v> for DefGen<Value<'v>> {
    const FROZEN: bool = false;
}

impl<'v> DefLike<'v> for DefGen<FrozenValue> {
    const FROZEN: bool = true;
}

#[starlark_value(type = FUNCTION_TYPE)]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for DefGen<V>
where
    Self: ProvidesStaticType<'v> + DefLike<'v>,
{
    fn name_for_call_stack(&self, _me: Value<'v>) -> String {
        self.def_info.name.as_str().to_owned()
    }

    fn invoke(
        &self,
        me: Value<'v>,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> crate::Result<Value<'v>> {
        self.invoke_impl(me, &args.0, eval)
    }

    fn documentation(&self) -> DocItem {
        let mut parameter_types = vec![Ty::any(); self.parameters.len()];
        for (idx, _, ty) in &self.parameter_types {
            // Local slot number for parameter is the same as parameter index.
            parameter_types[idx.0 as usize] = ty.as_ty().clone();
        }

        let return_type = self.return_type.map_or(Ty::any(), |r| r.as_ty().clone());

        let function_docs = DocFunction::from_docstring(
            DocStringKind::Starlark,
            self.parameters
                .documentation(parameter_types, HashMap::new()),
            return_type,
            self.def_info.docstring.as_ref().map(String::as_ref),
        );

        DocItem::Member(DocMember::Function(function_docs))
    }

    fn typechecker_ty(&self) -> Option<Ty> {
        Some(self.def_info.ty.clone())
    }

    fn write_hash(&self, hasher: &mut StarlarkHasher) -> crate::Result<()> {
        // It's hard to come up with a good hash here, but let's at least make an effort.
        self.def_info.name.write_hash(hasher)
    }
}

impl<'v, V: ValueLike<'v>> DefGen<V>
where
    Self: DefLike<'v>,
{
    pub(crate) fn bc(&self) -> &Bc {
        if Self::FROZEN {
            self.optimized_on_freeze_stmt.get()
        } else {
            &self.def_info.stmt_compiled
        }
    }

    fn check_parameter_types(&self, eval: &mut Evaluator<'v, '_, '_>) -> crate::Result<()> {
        let start = if eval.typecheck_profile.enabled {
            Some(ProfilerInstant::now())
        } else {
            None
        };
        for (i, arg_name, ty) in &self.parameter_types {
            match eval.current_frame.get_slot(i.to_captured_or_not()) {
                None => {
                    panic!("Not allowed optional unassigned with type annotations on them")
                }
                Some(v) => ty.check_type(v, Some(arg_name))?,
            }
        }
        if let Some(start) = start {
            eval.typecheck_profile
                .add(self.def_info.name, start.elapsed());
        }
        Ok(())
    }

    pub(crate) fn check_return_type(
        &self,
        ret: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> crate::Result<()> {
        let return_type_ty: TypeCompiled<FrozenValue> = self
            .return_type
            .ok_or_else(|| crate::Error::new_other(DefError::CheckReturnTypeNoType))?;
        let start = if eval.typecheck_profile.enabled {
            Some(ProfilerInstant::now())
        } else {
            None
        };
        return_type_ty.check_type(ret, None)?;
        if let Some(start) = start {
            eval.typecheck_profile
                .add(self.def_info.name, start.elapsed());
        }
        Ok(())
    }

    /// BLAZE PATCH 0004: Bazel forbids recursion (moved after argument binding by 0028, as in
    /// Java StarlarkFunction.java:565-573).
    fn check_recursion(&self, eval: &mut Evaluator<'v, '_, '_>) -> crate::Result<()> { // BLAZE PATCH 0028
        // BLAZE PATCH 0004: Bazel forbids recursion. Two function values are the same function
        // when they share the compiled definition (closures of one lambda included).
        if eval.forbid_recursion {
            let info: *const DefInfo = &*self.def_info;
            let same = |v: Value<'v>| {
                let other: Option<*const DefInfo> = if let Some(d) = v.downcast_ref::<Def>() {
                    Some(&*d.def_info)
                } else {
                    v.downcast_ref::<FrozenDef>().map(|d| &*d.def_info as *const DefInfo)
                };
                other == Some(info)
            };
            if eval.call_stack.has_active_def_below_top(same) {
                return Err(crate::Error::new_other(anyhow::anyhow!(
                    "function '{}' called recursively",
                    self.def_info.name.as_str()
                )));
            }
        }
        Ok(()) // BLAZE PATCH 0028
    } // BLAZE PATCH 0028

    /// BLAZE PATCH 0028: `e` located at the function's declaration (unless already located).
    #[cold] // BLAZE PATCH 0028
    fn at_declaration(&self, mut e: crate::Error) -> crate::Error { // BLAZE PATCH 0028
        let span = &self.def_info.declaration_span; // BLAZE PATCH 0028
        e.set_span(span.span(), span.file().as_ref()); // BLAZE PATCH 0028
        e // BLAZE PATCH 0028
    } // BLAZE PATCH 0028

    /// BLAZE PATCH 0098: Java's dynamic check of the arguments the call binds explicitly (an
    /// unset parameter's default was checked when the `def` ran), when the flag is set; `None`
    /// also when Java rejects the call before the check.
    // Java: net/starlark/java/eval/StarlarkFunction.java:540 StarlarkFunction.ArgumentProcessor.call
    #[cold] // BLAZE PATCH 0098
    #[inline(never)] // BLAZE PATCH 0098
    fn java_check_arguments<'a, A: ArgumentsImpl<'v, 'a>>( // BLAZE PATCH 0098
        &self, // BLAZE PATCH 0098
        t: &dyn crate::eval::JavaFunctionType, // BLAZE PATCH 0098
        args: &A, // BLAZE PATCH 0098
        heap: Heap<'v>, // BLAZE PATCH 0098
    ) -> Option<crate::Error> // BLAZE PATCH 0098
    where
        'v: 'a,
    {
        if !crate::eval::runtime::java_type_check::java_type_checking_enabled() { // BLAZE PATCH 0098
            return None; // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        let bound = self.parameters.java_def_bound_values(args, heap)?; // BLAZE PATCH 0098
        debug_assert_eq!(bound.len(), t.parameter_count()); // BLAZE PATCH 0098
        for (i, value) in bound.iter().enumerate().take(t.parameter_count()) { // BLAZE PATCH 0098
            let Some(value) = value else { continue }; // BLAZE PATCH 0098
            if let Some((got, want)) = t.check_parameter(i, *value) { // BLAZE PATCH 0098
                let name = self.parameters.java_parameter_name(i).expect("a bound value has a parameter"); // BLAZE PATCH 0098
                return Some(crate::eval::runtime::java_type_check::argument_error( // BLAZE PATCH 0098
                    self.def_info.name.as_str(), &name, &got, &want, // BLAZE PATCH 0098
                )); // BLAZE PATCH 0098
            } // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        None // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    /// BLAZE PATCH 0098: Java's dynamic check of the return value, when the flag is set; the
    /// error stands where the callee's frame stands (`fr.loc`: its last call's `(`, else its
    /// declaration).
    // Java: net/starlark/java/eval/StarlarkFunction.java:580 StarlarkFunction.ArgumentProcessor.call
    #[cold] // BLAZE PATCH 0098
    #[inline(never)] // BLAZE PATCH 0098
    fn java_check_return( // BLAZE PATCH 0098
        &self, // BLAZE PATCH 0098
        t: &dyn crate::eval::JavaFunctionType, // BLAZE PATCH 0098
        ret: Value<'v>, // BLAZE PATCH 0098
        eval: &Evaluator<'v, '_, '_>, // BLAZE PATCH 0098
    ) -> crate::Result<()> { // BLAZE PATCH 0098
        if !crate::eval::runtime::java_type_check::java_type_checking_enabled() { // BLAZE PATCH 0098
            return Ok(()); // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        let Some((got, want)) = t.check_return(ret) else { return Ok(()) }; // BLAZE PATCH 0098
        let mut e = crate::eval::runtime::java_type_check::return_error( // BLAZE PATCH 0098
            self.def_info.name.as_str(), &got, &want, // BLAZE PATCH 0098
        ); // BLAZE PATCH 0098
        if let Some(at) = crate::eval::runtime::java_call::running_frame_location(eval) { // BLAZE PATCH 0098
            e.set_span(at.0.span(), &at.0.file()); // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        Err(e) // BLAZE PATCH 0098
    } // BLAZE PATCH 0098

    #[inline(always)]
    fn invoke_impl<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        me: Value<'v>,
        args: &A,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> crate::Result<Value<'v>>
    where
        'v: 'a,
    {
        let bc = self.bc();
        alloca_frame(
            eval,
            bc.local_count,
            bc.max_stack_size,
            bc.max_loop_depth,
            |eval| {
                // SAFETY: `slots` is unique: `alloca_frame` just allocated the frame,
                //   so there are no references to the frame except `eval.current_frame`.
                //   We use `slots` only in `collect_inline`,
                //   which does not have access to `eval` thus cannot access the frame indirectly.
                let slots = unsafe { eval.current_frame.locals_mut() };
                // BLAZE PATCH 0028: argument and recursion errors are located at the callee's
                // declaration (Java: StarlarkThread.push sets the new frame's location to
                // StarlarkFunction.getLocation; ArgumentProcessor and the recursion check,
                // StarlarkFunction.java:572, throw inside that frame).
                let collected = self.parameters.collect_inline(args, slots, eval.heap()); // BLAZE PATCH 0098
                // BLAZE PATCH 0098: Java checks the type of each argument the call bound after
                // the positional count and unexpected names, before the missing arguments
                // (StarlarkFunction.java:540-560).
                if let Some(t) = &self.def_info.java_function_type { // BLAZE PATCH 0098
                    if let Some(e) = self.java_check_arguments(&**t, args, eval.heap()) { // BLAZE PATCH 0098
                        return Err(self.at_declaration(e)); // BLAZE PATCH 0098
                    } // BLAZE PATCH 0098
                } // BLAZE PATCH 0098
                collected.map_err(|e| self.at_declaration(e))?; // BLAZE PATCH 0028
                self.check_recursion(eval).map_err(|e| self.at_declaration(e))?; // BLAZE PATCH 0028
                // BLAZE PATCH 0095: Java `Eval.execFunctionBody` checks the thread's interrupt
                // before the body (Eval.java:66), also for a function a builtin calls.
                eval.java_check_interrupt()?; // BLAZE PATCH 0095
                self.invoke_raw(me, eval)
            },
        )
    }

    pub(crate) fn invoke_with_args<'a, A: ArgumentsImpl<'v, 'a>>(
        &self,
        me: Value<'v>,
        args: &A,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> crate::Result<Value<'v>>
    where
        'v: 'a,
    {
        // This is trivial function which delegates to `invoke_impl`.
        // `invoke_impl` is called from two places,
        // giving this function different name makes this function easier to see in profiler.
        self.invoke_impl(me, args, eval)
    }

    /// Invoke the function, assuming that:
    /// * the frame has been allocated and stored in `eval.current_frame`
    /// * the arguments have been collected into the frame
    #[inline(always)]
    fn invoke_raw(
        &self,
        me: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> crate::Result<Value<'v>> {
        // println!("invoking {}", self.def.stmt.name.node);

        if !self.parameter_types.is_empty() {
            self.check_parameter_types(eval)?;
        }

        // Parameters are collected into local slots without captures
        // (to avoid even more branches in parameter capture),
        // and this loop wraps captured parameters.
        for &captured in self.parameter_captures.as_slice() {
            eval.wrap_local_slot_captured(captured);
        }

        // Copy over the parent slots.
        // Explicitly check `self.captured` is not empty to avoid accessing
        // self.def_info.scope_names which is two indirections.
        if !self.captured.is_empty() {
            for (copy, captured) in self.def_info.parent.iter().zip(self.captured.iter()) {
                eval.current_frame.set_slot(copy.child, captured.to_value());
            }
        }

        if Self::FROZEN {
            debug_assert!(self.module.load_relaxed().is_some());
        }

        let ret = eval.eval_bc(me, self.bc()) // BLAZE PATCH 0098
            .map_err(EvalException::into_error)?; // BLAZE PATCH 0098
        // BLAZE PATCH 0098: Java checks the return value's type after the body.
        if let Some(t) = &self.def_info.java_function_type { // BLAZE PATCH 0098
            self.java_check_return(&**t, ret, eval)?; // BLAZE PATCH 0098
        } // BLAZE PATCH 0098
        Ok(ret) // BLAZE PATCH 0098
    }

    pub(crate) fn resolve_arg_name(&self, name: Hashed<&str>) -> ResolvedArgName {
        self.parameters.resolve_name(name)
    }

    pub(crate) fn dump_debug(&self) -> String {
        let mut w = String::new();
        writeln!(w, "Bytecode:").unwrap();
        self.bc()
            .dump_debug()
            .lines()
            .for_each(|l| writeln!(w, "  {l}").unwrap());
        w
    }
}

impl FrozenDef {
    pub(crate) fn post_freeze(
        &self,
        module: FrozenAnyValue<FrozenModuleData>,
        heap: Heap<'_>,
        frozen_heap: &FrozenHeap,
    ) {
        // Module passed to this function is not always module where the function is declared:
        // A function can be created in a frozen module and frozen later in another module.
        // `def_module` variable contains a module where this `def` is declared.
        let def_module = match self.module.load_relaxed() {
            None => {
                self.module.store_relaxed(module);
                module
            }
            Some(module) => module,
        };

        // Now perform the optimization of function body with fully frozen module:
        // all module variables are frozen, so we can inline more aggressively.
        let body_optimized = self
            .def_info
            .body_stmts
            .optimize(&mut OptCtx::new(
                &mut OptimizeOnFreezeContext {
                    module: &def_module,
                    heap,
                    frozen_heap,
                },
                self.parameters.len().try_into().unwrap(),
            ))
            .as_bc(
                &self.def_info.stmt_compile_context,
                self.def_info.used,
                self.parameters.len() as u32,
                frozen_heap,
            );

        // Store the optimized body.
        // This is (relatively) safe because we know that during freeze
        // nobody has a reference to stmt: nobody is executing this `def`.
        unsafe {
            self.optimized_on_freeze_stmt.set(body_optimized);
        }
    }
}

register_starlark_any!(DefInfo);
register_starlark_any!(CopySlotFromParent);
register_starlark_any!(ComprehensionSlot); // BLAZE PATCH 0073
