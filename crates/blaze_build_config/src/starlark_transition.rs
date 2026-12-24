//! Starlark-defined configuration transitions: `StarlarkDefinedConfigTransition` (Java
//! `analysis/config/StarlarkDefinedConfigTransition.java`), the `exec_transition()` builtin
//! (`rules/config/ConfigGlobalLibrary.execTransition`), the Java objects that flow between
//! option values and Starlark, and the loading of the bundled
//! `@_builtins//:common/builtin_exec_platforms.bzl` (`StarlarkExecTransitionLoader`).
//!
//! PORT: move the Starlark value and `transition()`/`exec_transition()` to the crate that owns
//! `ConfigGlobalLibrary` (blaze_config / the rule-definition builtins) and the .bzl loading to the
//! shared `@_builtins` loader (blaze_sky_loading STARLARK_BUILTINS + BZL_LOAD) once they can load
//! `@_builtins` files; this module evaluates the two builtins files the exec transition needs
//! itself, from copies bundled in this crate (Bazel bundles them in its server jar).

use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_cmdline::label_constants::COMMAND_LINE_OPTION_PREFIX;
use blaze_cmdline::{Label, LabelPackageContext, RepositoryMapping};
use blaze_events::{Event, EventHandler};
use blaze_options::Value as OptionValue;
use blaze_options::definition::OptionDefinitionRef;
use blaze_starlark::label::LabelValue;
use blaze_starlark::thread::{Phase, ThreadContext};
use blaze_starlark::{Location, StarlarkSemantics};
use indexmap::IndexMap;
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::environment::FrozenModule;
use starlark::starlark_complex_value;
use starlark::starlark_simple_value;
use starlark::values::dict::{AllocDict, DictRef};
use starlark::values::list::{AllocList, ListRef};
use starlark::values::none::NoneType;
use starlark::values::tuple::TupleRef;
use starlark::values::{
    Freeze, FreezeResult, Freezer, FrozenValue, NoSerialize, OwnedFrozenValue, StarlarkValue,
    Trace, Value, ValueLike, starlark_value,
};

use crate::options_diff::OptionInfo;

/// `PATCH_TRANSITION_KEY` (`ConfigurationTransition.PATCH_TRANSITION_KEY`).
pub const PATCH_TRANSITION_KEY: &str = "";

// -------------------------------------------------------------------------------------------
// Java objects.

/// A Java `Object` passed between option values and Starlark: a build setting value read from
/// `BuildOptions` (`findNativeOptionValue`) or a value a transition function returned.
#[derive(Clone, Debug)]
pub enum JavaObject {
    /// Java `null` / `Starlark.NONE`.
    Null,
    Bool(bool),
    /// `Integer` from an option, `StarlarkInt` from Starlark.
    Int(i64),
    /// `StarlarkInt.Big`: a `StarlarkInt` outside the signed 64-bit range.
    BigInt(num_bigint::BigInt),
    Float(f64),
    Str(String),
    Label(Label),
    /// A Java `List` that is not a Starlark value (`ImmutableList` from an option).
    List(Vec<JavaObject>),
    /// A `StarlarkList` (a list from Starlark): `toString()` is its repr, and it only equals
    /// another `StarlarkList`.
    StarlarkList(Vec<JavaObject>),
    /// A Starlark `Tuple` (also a `java.util.List`, but never equal to a list).
    Tuple(Vec<JavaObject>),
    /// A Starlark `Dict` (also a `java.util.Map`). Its only source is [`to_java_object`] of a
    /// dict: no option value converts to it ([`JavaObject::from_option_value`]).
    Map(Vec<(JavaObject, JavaObject)>),
    /// A `StarlarkSet` (a `set` from Starlark, such as one a transition stored in a setting):
    /// elements in insertion order, each a valid Starlark value.
    Set(Vec<JavaObject>),
    /// A Java `Set` that is not a Starlark value: a `string_set` setting's command-line or
    /// default value (`Types.STRING_SET`'s set of strings), in insertion order.
    /// `Starlark.fromJava` copies it into a new, mutable `StarlarkSet`.
    JavaSet(Vec<JavaObject>),
    /// An option value whose Java class implements `StarlarkValue` (enums such as
    /// `CompilationMode` and `TriState`): Starlark sees the object itself.
    StarlarkValue(OptionValue),
    /// Any other option value (not readable by Starlark without conversion).
    Other(OptionValue),
    /// Any other Starlark object a transition function returned (`StarlarkFloat`, a struct, a
    /// function, ...). PORT: kept as its `Starlark.repr` and `Starlark.type`, all that the
    /// transition's validation errors read; it is never an option value of a configuration.
    StarlarkObject {
        repr: String,
        type_name: String,
        /// The value of a `StarlarkFloat`, for a composed transition whose next element reads it
        /// (`Starlark.fromJava` passes the float itself); `None` for any other object.
        float: Option<f64>,
        /// Any other object, frozen with the transition function's result
        /// (`call_frozen_and_freeze`), for the same purpose: the next transition of a composition
        /// sees the object itself.
        object: Option<starlark::values::OwnedFrozenValue>,
    },
}

impl PartialEq for JavaObject {
    /// Java `Objects.equals`.
    fn eq(&self, other: &Self) -> bool {
        use JavaObject::*;
        match (self, other) {
            (Null, Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (BigInt(a), BigInt(b)) => a == b,
            (Float(a), Float(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Label(a), Label(b)) => a == b,
            (List(a), List(b)) => a == b,
            // ImmutableList.equals accepts any java.util.List; StarlarkList.equals only another
            // StarlarkList (net/starlark/java/eval/StarlarkList.java:244).
            (List(a), StarlarkList(b)) => a == b,
            (StarlarkList(a), StarlarkList(b)) => a == b,
            (Tuple(a), Tuple(b)) => a == b,
            (Map(a), Map(b)) => a.len() == b.len() && a.iter().all(|e| b.contains(e)),
            (Set(a), Set(b)) => a.len() == b.len() && a.iter().all(|e| b.contains(e)),
            (StarlarkValue(a), StarlarkValue(b)) => a == b,
            (Other(a), Other(b)) => a == b,
            (
                StarlarkObject {
                    repr: a,
                    type_name: ta,
                    ..
                },
                StarlarkObject {
                    repr: b,
                    type_name: tb,
                    ..
                },
            ) => a == b && ta == tb,
            _ => false,
        }
    }
}

impl JavaObject {
    /// Java `String.valueOf(object)`. A `JavaObject` is a value as a transition's Starlark code
    /// sees it, so [`JavaObject::Null`] is `Starlark.NONE` wherever its text is taken: nested in a
    /// dict or list, or an element of a list option's value. A top-level None is turned into Java
    /// null only when the option is set (FunctionTransitionUtil.java:665-667), and its text is
    /// never taken.
    pub fn java_to_string(&self) -> String {
        match self {
            // Java: net/starlark/java/eval/NoneType.java:39 NoneType.toString
            JavaObject::Null => "None".to_string(),
            JavaObject::Bool(b) => b.to_string(),
            JavaObject::Int(i) => i.to_string(),
            JavaObject::BigInt(i) => i.to_string(),
            JavaObject::Float(f) => blaze_options::value::java_double_to_string(*f),
            JavaObject::Str(s) => s.clone(),
            JavaObject::Label(l) => l.to_string(),
            // A Java Set prints like a list (AbstractCollection.toString).
            JavaObject::List(l) | JavaObject::JavaSet(l) => {
                blaze_options::value::java_list_to_string(l.iter().map(|e| e.java_to_string()))
            }
            // Java: net/starlark/java/eval/Tuple.java:139 Tuple.toString (the Starlark repr).
            // Java: net/starlark/java/eval/StarlarkSet.java:225 StarlarkSet.toString
            // Java: net/starlark/java/eval/StarlarkList.java:272 StarlarkList.toString
            // Java: net/starlark/java/eval/Dict.java:649 Dict.toString (a `Map` is always a
            // Starlark Dict, see the variant)
            JavaObject::StarlarkList(_)
            | JavaObject::Tuple(_)
            | JavaObject::Set(_)
            | JavaObject::Map(_) => self.starlark_repr(),
            JavaObject::StarlarkValue(v) | JavaObject::Other(v) => v.java_to_string(),
            // RangeList does not override toString, so it prints as a Java collection
            // (`[0, 1, 2]`), not as its repr (`range(0, 3)`).
            // Java: net/starlark/java/eval/RangeList.java:54 RangeList
            // Java: java/util/AbstractCollection.java AbstractCollection.toString
            JavaObject::StarlarkObject {
                type_name, object, ..
            } if type_name == "range" => match object {
                Some(_) => blaze_options::value::java_list_to_string(
                    crate::function_transition_util::starlark_object_iterable(self)
                        .expect("a range is iterable")
                        .iter()
                        .map(crate::build_options::StarlarkOptionValue::java_to_string),
                ),
                // Only `to_java_object` (no owner) keeps no object, and no product path calls it:
                // a transition's result, a stored option value and an analysis_test_transition's
                // settings all go through `to_java_object_owned` with their owner (blaze_analysis
                // config/transitions.rs, AnalysisTestTransition.changedSettings).
                None => unreachable!(
                    "RangeList.toString (RangeList.java:54): a range kept without its Starlark \
                     object; only owner-less test values have none"
                ),
            },
            // The name and the parameter names in parentheses, without `*` or `**`.
            // Java: net/starlark/java/eval/StarlarkFunction.java:238 StarlarkFunction.toString
            JavaObject::StarlarkObject {
                type_name, object, ..
            } if type_name == starlark::values::function::FUNCTION_TYPE => match object {
                Some(f) => {
                    let name = starlark::eval::DefModule::def_name(f.value())
                        .expect("a value of type function is a def or a lambda");
                    let params: Vec<String> = starlark::eval::DefModule::def_parameters(f.value())
                        .expect("a value of type function is a def or a lambda")
                        .into_iter()
                        .map(|p| p.name)
                        .collect();
                    format!("{name}({})", params.join(", "))
                }
                // As for a range above: only owner-less test values keep no object.
                None => unreachable!(
                    "StarlarkFunction.toString (StarlarkFunction.java:238): a function kept \
                     without its Starlark object; only owner-less test values have none"
                ),
            },
            // The method name, for a native function (`len`) and a bound method (`[].append`).
            // Java: net/starlark/java/eval/BuiltinFunction.java:206 BuiltinFunction.toString
            JavaObject::StarlarkObject {
                type_name,
                object,
                repr,
                ..
            } if type_name == starlark::values::function::BUILTIN_FUNCTION_TYPE => match object {
                Some(f) => match starlark::values::function::java_builtin_key(f.value()) {
                    Some((_, method_name)) => method_name,
                    // PORT: `java_builtin_key` names every native function and bound method; a
                    // value of this type that is neither has no Java BuiltinFunction to follow
                    // and keeps its repr.
                    None => repr.clone(),
                },
                // As for a range above: only owner-less test values keep no object.
                None => unreachable!(
                    "BuiltinFunction.toString (BuiltinFunction.java:206): a builtin kept \
                     without its Starlark object; only owner-less test values have none"
                ),
            },
            // PORT: see the variant: its repr.
            JavaObject::StarlarkObject { repr, .. } => repr.clone(),
        }
    }

    /// Java `Starlark.repr(x)`.
    // Java: net/starlark/java/eval/Printer.java:160 Printer.repr
    pub fn starlark_repr(&self) -> String {
        match self {
            JavaObject::Null => "None".to_string(),
            JavaObject::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            JavaObject::Int(i) => i.to_string(),
            JavaObject::BigInt(i) => i.to_string(),
            // Java: net/starlark/java/eval/StarlarkFloat.java StarlarkFloat.repr
            JavaObject::Float(f) => starlark::values::float::StarlarkFloat(*f).to_string(),
            JavaObject::Str(s) => blaze_starlark::printer::quote(s),
            // Java: com/google/devtools/build/lib/cmdline/Label.java:718 Label.repr
            JavaObject::Label(l) => format!(
                "Label({})",
                blaze_starlark::printer::quote(&l.get_canonical_form())
            ),
            // Java: net/starlark/java/eval/StarlarkList.java:266 StarlarkList.repr (a
            // non-Starlark `List` prints the same way, Printer.java:203).
            JavaObject::List(l) | JavaObject::StarlarkList(l) => format!(
                "[{}]",
                l.iter()
                    .map(JavaObject::starlark_repr)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            // Java: net/starlark/java/eval/RegularTuple.java:108 RegularTuple.repr and
            // SingletonTuple.repr (`(x,)`).
            JavaObject::Tuple(l) => {
                let elems: Vec<String> = l.iter().map(JavaObject::starlark_repr).collect();
                if elems.len() == 1 {
                    format!("({},)", elems[0])
                } else {
                    format!("({})", elems.join(", "))
                }
            }
            // Java: net/starlark/java/eval/Dict.java Dict.repr
            JavaObject::Map(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}: {}", k.starlark_repr(), v.starlark_repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            // A non-Starlark Set prints its toString().
            // Java: net/starlark/java/eval/Printer.java:210 Printer.repr
            JavaObject::JavaSet(_) => self.java_to_string(),
            // Java: net/starlark/java/eval/StarlarkSet.java:216 StarlarkSet.repr
            JavaObject::Set(l) => {
                if l.is_empty() {
                    "set()".to_string()
                } else {
                    format!(
                        "set([{}])",
                        l.iter()
                            .map(JavaObject::starlark_repr)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            // Java: net/starlark/java/eval/Printer.java:160 Printer.repr (a value whose class
            // is not a Starlark value prints its `toString()`).
            JavaObject::StarlarkValue(v) | JavaObject::Other(v) => v.java_to_string(),
            JavaObject::StarlarkObject { repr, .. } => repr.clone(),
        }
    }

    /// Java `Starlark.type(x)` for the error messages that name a value's type.
    pub fn starlark_type(&self) -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed(match self {
            JavaObject::Null => "NoneType",
            JavaObject::Bool(_) => "bool",
            JavaObject::Int(_) | JavaObject::BigInt(_) => "int",
            JavaObject::Float(_) => "float",
            JavaObject::Str(_) => "string",
            JavaObject::Label(_) => "Label",
            JavaObject::List(_) | JavaObject::StarlarkList(_) => "list",
            JavaObject::Tuple(_) => "tuple",
            JavaObject::Map(_) => "dict",
            JavaObject::Set(_) | JavaObject::JavaSet(_) => "set",
            // Java: net/starlark/java/eval/Starlark.java:337 Starlark.classType
            JavaObject::StarlarkValue(v) => java_starlark_class(v)
                .expect("a StarlarkValue option value")
                .simple_name(),
            // `classType` of a class that is not a Starlark value: "Map" for a Map, the simple name
            // otherwise (a List is converted by `fromJava` before any type is named).
            JavaObject::Other(_) => {
                let name = java_class_name(self);
                return std::borrow::Cow::Owned(if name == "java.util.EnumMap" {
                    "Map".to_owned()
                } else {
                    name.rsplit(['.', '$'])
                        .next()
                        .expect("a class name")
                        .to_owned()
                });
            }
            JavaObject::StarlarkObject { type_name, .. } => {
                return std::borrow::Cow::Owned(type_name.clone());
            }
        })
    }

    /// Classifies an option value by its Java class.
    pub fn from_option_value(value: Option<&OptionValue>) -> JavaObject {
        let Some(v) = value else {
            return JavaObject::Null;
        };
        if let Some(s) = v.downcast_ref::<String>() {
            return JavaObject::Str(s.clone());
        }
        if let Some(b) = v.downcast_ref::<bool>() {
            return JavaObject::Bool(*b);
        }
        if let Some(i) = v.downcast_ref::<i32>() {
            return JavaObject::Int(*i as i64);
        }
        if let Some(i) = v.downcast_ref::<i64>() {
            return JavaObject::Int(*i);
        }
        if let Some(f) = v.downcast_ref::<f64>() {
            return JavaObject::Float(*f);
        }
        if let Some(l) = v.downcast_ref::<blaze_options::Foreign<Label>>() {
            return JavaObject::Label(l.0.clone());
        }
        if let Some(list) = v.as_list() {
            return JavaObject::List(
                list.iter()
                    .map(|e| JavaObject::from_option_value(Some(e)))
                    .collect(),
            );
        }
        if is_java_starlark_value(v) {
            return JavaObject::StarlarkValue(v.clone());
        }
        JavaObject::Other(v.clone())
    }

    /// The option value for this object when it is already of the option's Java type
    /// (`def.setValue(options, object)`).
    pub fn to_option_value(&self) -> Option<OptionValue> {
        match self {
            JavaObject::Null => None,
            JavaObject::Bool(b) => Some(OptionValue::new(*b)),
            // An Integer (converted from StarlarkInt by `to_integer_unchecked`) only reaches an
            // `int` field.
            JavaObject::Int(i) => Some(OptionValue::new(
                i32::try_from(*i).expect("converted by to_integer_unchecked"),
            )),
            JavaObject::BigInt(_) => panic!("IllegalArgumentException: not a signed 32-bit value"),
            JavaObject::Float(f) => Some(OptionValue::new(*f)),
            JavaObject::Str(s) => Some(OptionValue::new(s.clone())),
            JavaObject::Label(l) => Some(OptionValue::new(blaze_options::Foreign(l.clone()))),
            JavaObject::List(l) | JavaObject::StarlarkList(l) | JavaObject::Tuple(l) => Some(
                OptionValue::list(l.iter().filter_map(|e| e.to_option_value()).collect()),
            ),
            // PORT: invariant (root's ruling, 2026-12-04): a Map object reaches a native option
            // only through `isInstance` on a Map-typed field (`JavaOptions.bytecodeOptimizers`,
            // `TestOptions.testTimeout`), which `function_transition_util::map_option_value`
            // converts to the field's type first; no fragment option of Bazel 9.3.2 has a Set
            // type (survey of every class extending FragmentOptions).
            JavaObject::Map(_) | JavaObject::Set(_) | JavaObject::JavaSet(_) => {
                blaze_util::check_state!(false, "a Map or Set object as a native option value");
                unreachable!()
            }
            JavaObject::StarlarkValue(v) | JavaObject::Other(v) => Some(v.clone()),
            // `to_option_value_if_typed` keeps it from `isInstance`, the only way here.
            JavaObject::StarlarkObject { type_name, .. } => {
                panic!("IllegalStateException: a {type_name} is not an option value")
            }
        }
    }
}

/// An option value class that implements `StarlarkValue` in Bazel 9.3.2: `Starlark.fromJava`
/// passes its objects through unchanged.
#[derive(Clone, Copy, Debug)]
struct JavaStarlarkClass {
    /// `Class.getName()`.
    binary_name: &'static str,
    /// Whether the class overrides `StarlarkValue.repr` (to print its `toString()`); the others
    /// keep the default `<unknown object CLASS>`.
    overrides_repr: bool,
}

impl JavaStarlarkClass {
    /// `Class.getSimpleName()`, which is `Starlark.type(x)` for these classes: none has a
    /// `@StarlarkBuiltin` annotation (`Starlark.classType` falls back to the simple name).
    // Java: net/starlark/java/eval/Starlark.java:337 Starlark.classType
    fn simple_name(&self) -> &'static str {
        let after_package = self.binary_name.rsplit('.').next().expect("a class name");
        after_package.rsplit('$').next().expect("a class name")
    }
}

/// The `StarlarkValue` class of an option value, `None` for an object of any other class.
// PORT: Java checks `x instanceof StarlarkValue` and calls the object's methods. Rust option values
// are type-erased, so the option value classes that implement StarlarkValue in Bazel 9.3.2 are
// listed here. None of their enum constants has a body, so `getClass()` is the enum class itself.
fn java_starlark_class(v: &OptionValue) -> Option<JavaStarlarkClass> {
    use blaze_optdefs::fragment::android_configuration as android;
    use blaze_optdefs::fragment::apple_configuration as apple;
    use blaze_optdefs::fragment::compilation_mode::CompilationMode;
    use blaze_optdefs::fragment::converters::CoreOptionConvertersStrictDepsMode;
    use blaze_optdefs::fragment::core_options as core;
    use blaze_optdefs::fragment::cpp_configuration as cpp;
    use blaze_optdefs::fragment::dotted_version::DottedVersionOption;
    use blaze_optdefs::fragment::java_configuration as java;
    use blaze_optdefs::fragment::python_version::PythonVersion;
    let classes: [(bool, &'static str, bool); 17] = [
        // Java: com/google/devtools/build/lib/analysis/config/CompilationMode.java:54 CompilationMode.repr
        (
            v.downcast_ref::<CompilationMode>().is_some(),
            "com.google.devtools.build.lib.analysis.config.CompilationMode",
            true,
        ),
        (
            v.downcast_ref::<blaze_options::TriState>().is_some(),
            "com.google.devtools.common.options.TriState",
            false,
        ),
        (
            v.downcast_ref::<core::CoreOptionsExecConfigurationDistinguisherScheme>()
                .is_some(),
            "com.google.devtools.build.lib.analysis.config.CoreOptions$ExecConfigurationDistinguisherScheme",
            false,
        ),
        (
            v.downcast_ref::<core::CoreOptionsOutputDirectoryNamingScheme>()
                .is_some(),
            "com.google.devtools.build.lib.analysis.config.CoreOptions$OutputDirectoryNamingScheme",
            false,
        ),
        (
            v.downcast_ref::<core::CoreOptionsOutputPathsMode>()
                .is_some(),
            "com.google.devtools.build.lib.analysis.config.CoreOptions$OutputPathsMode",
            false,
        ),
        (
            v.downcast_ref::<core::CoreOptionsIncludeConfigFragmentsEnum>()
                .is_some(),
            "com.google.devtools.build.lib.analysis.config.CoreOptions$IncludeConfigFragmentsEnum",
            false,
        ),
        (
            v.downcast_ref::<CoreOptionConvertersStrictDepsMode>()
                .is_some(),
            "com.google.devtools.build.lib.analysis.config.CoreOptionConverters$StrictDepsMode",
            false,
        ),
        (
            v.downcast_ref::<cpp::CppConfigurationDynamicMode>()
                .is_some(),
            "com.google.devtools.build.lib.rules.cpp.CppConfiguration$DynamicMode",
            false,
        ),
        (
            v.downcast_ref::<cpp::CppConfigurationStripMode>().is_some(),
            "com.google.devtools.build.lib.rules.cpp.CppConfiguration$StripMode",
            false,
        ),
        (
            v.downcast_ref::<java::JavaConfigurationJavaClasspathMode>()
                .is_some(),
            "com.google.devtools.build.lib.rules.java.JavaConfiguration$JavaClasspathMode",
            false,
        ),
        (
            v.downcast_ref::<java::JavaConfigurationOneVersionEnforcementLevel>()
                .is_some(),
            "com.google.devtools.build.lib.rules.java.JavaConfiguration$OneVersionEnforcementLevel",
            false,
        ),
        (
            v.downcast_ref::<PythonVersion>().is_some(),
            "com.google.devtools.build.lib.rules.python.PythonVersion",
            false,
        ),
        (
            v.downcast_ref::<android::AndroidConfigurationAndroidManifestMerger>()
                .is_some(),
            "com.google.devtools.build.lib.rules.android.AndroidConfiguration$AndroidManifestMerger",
            false,
        ),
        (
            v.downcast_ref::<android::AndroidConfigurationManifestMergerOrder>()
                .is_some(),
            "com.google.devtools.build.lib.rules.android.AndroidConfiguration$ManifestMergerOrder",
            false,
        ),
        (
            v.downcast_ref::<android::AndroidConfigurationConfigurationDistinguisher>()
                .is_some(),
            "com.google.devtools.build.lib.rules.android.AndroidConfiguration$ConfigurationDistinguisher",
            false,
        ),
        (
            v.downcast_ref::<apple::AppleConfigurationConfigurationDistinguisher>()
                .is_some(),
            "com.google.devtools.build.lib.rules.apple.AppleConfiguration$ConfigurationDistinguisher",
            false,
        ),
        // Java: com/google/devtools/build/lib/rules/apple/DottedVersion.java:114 DottedVersion.Option.repr
        (
            v.downcast_ref::<DottedVersionOption>().is_some(),
            "com.google.devtools.build.lib.rules.apple.DottedVersion$Option",
            true,
        ),
    ];
    classes
        .iter()
        .find(|(is, _, _)| *is)
        .map(|(_, binary_name, overrides_repr)| JavaStarlarkClass {
            binary_name,
            overrides_repr: *overrides_repr,
        })
}

/// Whether the Java class of an option value implements `StarlarkValue`, so `Starlark.fromJava`
/// passes it through unchanged.
fn is_java_starlark_value(v: &OptionValue) -> bool {
    java_starlark_class(v).is_some()
}

/// The `repr` (and `str`, `debugPrint`) of an object of a [`JavaStarlarkClass`].
// Java: net/starlark/java/eval/StarlarkValue.java:37 StarlarkValue.repr (the default:
// "<unknown object " + getClass().getName() + ">"); str and debugPrint default to repr.
fn java_starlark_object_repr(v: &OptionValue, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match java_starlark_class(v) {
        Some(class) if !class.overrides_repr => {
            write!(f, "<unknown object {}>", class.binary_name)
        }
        _ => f.write_str(&v.java_to_string()),
    }
}

/// One Starlark value type per [`JavaStarlarkClass`] simple name: starlark-rust's `type(x)` is a
/// constant of the Rust type, and Java's is the object's class (`Starlark.type`). Each wraps the
/// option value, carried through Starlark unchanged (transition settings such as
/// `CompilationMode`).
macro_rules! java_starlark_value_types {
    ($($rust:ident = $type:tt),* $(,)?) => {
        $(
            #[derive(Debug, Clone, ProvidesStaticType, NoSerialize, Allocative)]
            pub struct $rust(#[allocative(skip)] pub OptionValue);

            starlark_simple_value!($rust);

            impl fmt::Display for $rust {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    java_starlark_object_repr(&self.0, f)
                }
            }

            #[starlark_value(type = $type)]
            impl<'v> StarlarkValue<'v> for $rust {
                fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
                    Ok(other
                        .downcast_ref::<$rust>()
                        .is_some_and(|o| o.0 == self.0))
                }
            }
        )*

        /// `Starlark.fromJava` of an object of a [`JavaStarlarkClass`]: the object itself.
        fn alloc_java_starlark_object<'v>(
            heap: starlark::values::Heap<'v>,
            v: &OptionValue,
        ) -> Value<'v> {
            let class = java_starlark_class(v).expect("a StarlarkValue option value");
            match class.simple_name() {
                $($type => heap.alloc($rust(v.clone())),)*
                other => panic!("no Starlark value type for {other}"),
            }
        }

        /// The option value of a Starlark value made by [`alloc_java_starlark_object`].
        fn unpack_java_starlark_object(v: Value<'_>) -> Option<OptionValue> {
            $(
                if let Some(o) = v.downcast_ref::<$rust>() {
                    return Some(o.0.clone());
                }
            )*
            None
        }
    };
}

java_starlark_value_types! {
    CompilationModeValue = "CompilationMode",
    TriStateValue = "TriState",
    ExecConfigurationDistinguisherSchemeValue = "ExecConfigurationDistinguisherScheme",
    OutputDirectoryNamingSchemeValue = "OutputDirectoryNamingScheme",
    OutputPathsModeValue = "OutputPathsMode",
    IncludeConfigFragmentsEnumValue = "IncludeConfigFragmentsEnum",
    StrictDepsModeValue = "StrictDepsMode",
    DynamicModeValue = "DynamicMode",
    StripModeValue = "StripMode",
    JavaClasspathModeValue = "JavaClasspathMode",
    OneVersionEnforcementLevelValue = "OneVersionEnforcementLevel",
    PythonVersionValue = "PythonVersion",
    AndroidManifestMergerValue = "AndroidManifestMerger",
    ManifestMergerOrderValue = "ManifestMergerOrder",
    ConfigurationDistinguisherValue = "ConfigurationDistinguisher",
    DottedVersionOptionValue = "Option",
}

/// `Starlark.fromJava(x, mutability)`: `None` when the object is not Starlark-convertible
/// (`InvalidStarlarkValueException`).
pub fn from_java<'v>(x: &JavaObject, heap: starlark::values::Heap<'v>) -> Option<Value<'v>> {
    from_java_with(x, heap, None)
}

/// [`from_java`] into `module`, which can also hold an object a previous transition of a
/// composition returned ([`JavaObject::StarlarkObject`] with its frozen object).
pub fn from_java_in<'v>(
    x: &JavaObject,
    module: &starlark::environment::Module<'v>,
) -> Option<Value<'v>> {
    from_java_with(x, module.heap(), Some(module))
}

/// [`from_java_in`] for a transition's input setting: a `StarlarkList`, `Dict` or `Tuple` is a
/// Starlark value, which `Starlark.fromJava` passes on unchanged, and it is frozen: a transition
/// made it, and its `Mutability` closed when that transition's function returned. A Java `List`
/// read from an option is copied into a new, mutable list (`StarlarkList.copyOf(mu, ..)`).
/// Oracle (Bazel 9.3.2, ~/.cache/blaze/work/config-cluster/frozen-probe, 2026-12-13): a second
/// transition that mutates a list or dict the first one stored fails with "trying to mutate a
/// frozen list value" / "... dict value"; one that appends to `--copt` succeeds.
///
/// PORT: Blaze keeps a stored list or dict as its entries (`JavaObject::StarlarkList`,
/// `JavaObject::Map`), so it builds an equal value and freezes it, where Java hands on the one
/// object; equality is by content and a frozen value is never mutated, so Starlark code cannot
/// tell the copy from the object.
///
/// A set a transition stored (`JavaObject::Set`, a `StarlarkSet`) is frozen the same way; a
/// `string_set` setting's command-line or default value (`JavaObject::JavaSet`, a Java `Set`) is
/// copied into a new, mutable set (`StarlarkSet.copyOf(mu, ..)`). Oracle (Bazel 9.3.2,
/// ~/.cache/blaze/work/config-cluster/frozen-probe/set-run.sh, 2026-12-22,
/// out/oracle-set-<case>.err): `.add` on a stored set fails with "Error in add: trying to mutate
/// a frozen set value"; on a command-line or default value it succeeds.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:436 RegularTransition.createBuildSettingsDict
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:556 RegularTransition.evaluate
// Java: net/starlark/java/eval/Starlark.java:198 Starlark.fromJava
fn from_java_input<'v>(
    x: &JavaObject,
    module: &starlark::environment::Module<'v>,
) -> Option<Value<'v>> {
    match x {
        JavaObject::StarlarkList(_)
        | JavaObject::Map(_)
        | JavaObject::Tuple(_)
        | JavaObject::Set(_) => {
            let frozen = starlark::environment::Module::with_temp_heap(|temp| {
                let value = from_java_in(x, &temp)?;
                temp.set("value", value);
                Some(temp.freeze().expect("freezes"))
            })?;
            Some(blaze_starlark::eval::frozen_into(
                module,
                &frozen.get("value").expect("the frozen value"),
            ))
        }
        _ => from_java_in(x, module),
    }
}

fn from_java_with<'v>(
    x: &JavaObject,
    heap: starlark::values::Heap<'v>,
    module: Option<&starlark::environment::Module<'v>>,
) -> Option<Value<'v>> {
    match x {
        JavaObject::Null => Some(Value::new_none()),
        JavaObject::Bool(b) => Some(Value::new_bool(*b)),
        JavaObject::Str(s) => Some(heap.alloc(s.as_str())),
        JavaObject::Label(l) => Some(heap.alloc(LabelValue(l.clone()))),
        JavaObject::StarlarkValue(v) => Some(alloc_java_starlark_object(heap, v)),
        JavaObject::Int(i) => Some(heap.alloc(*i)),
        JavaObject::BigInt(i) => Some(heap.alloc(i.clone())),
        JavaObject::Float(f) => Some(heap.alloc(starlark::values::float::StarlarkFloat(*f))),
        JavaObject::List(l) => {
            // StarlarkList.copyOf checks each element with Starlark.checkValid.
            let mut elems = Vec::with_capacity(l.len());
            for e in l {
                elems.push(check_valid(e, heap)?);
            }
            Some(heap.alloc(AllocList(elems)))
        }
        // A StarlarkList is a StarlarkValue: Starlark.fromJava returns it unchanged.
        JavaObject::StarlarkList(l) => {
            let mut elems = Vec::with_capacity(l.len());
            for e in l {
                elems.push(from_java_with(e, heap, module)?);
            }
            Some(heap.alloc(AllocList(elems)))
        }
        // A Tuple is a StarlarkValue: Starlark.fromJava returns it unchanged.
        JavaObject::Tuple(l) => {
            let mut elems = Vec::with_capacity(l.len());
            for e in l {
                elems.push(from_java_with(e, heap, module)?);
            }
            Some(heap.alloc(starlark::values::tuple::AllocTuple(elems)))
        }
        // A Dict is a StarlarkValue: Starlark.fromJava returns it unchanged (its int values are
        // StarlarkInts, valid; Dict.copyOf's checkValid is not reached).
        JavaObject::Map(m) => {
            let mut entries = Vec::with_capacity(m.len());
            for (k, v) in m {
                entries.push((
                    from_java_with(k, heap, module)?,
                    from_java_with(v, heap, module)?,
                ));
            }
            Some(heap.alloc(AllocDict(entries)))
        }
        // A StarlarkSet is a StarlarkValue: Starlark.fromJava returns it unchanged (Starlark.java:201
        // `valid(x)`), its int elements included.
        // Java: net/starlark/java/eval/Starlark.java:198 Starlark.fromJava
        JavaObject::Set(l) => {
            let mut elems = Vec::with_capacity(l.len());
            for e in l {
                elems.push(from_java_with(e, heap, module)?);
            }
            starlark::values::set::alloc_set(heap, elems).ok()
        }
        // A Java Set: StarlarkSet.copyOf (Starlark.java:218) checks each element with
        // Starlark.checkValid.
        // Java: net/starlark/java/eval/StarlarkSet.java StarlarkSet.copyOf
        JavaObject::JavaSet(l) => {
            let mut elems = Vec::with_capacity(l.len());
            for e in l {
                elems.push(check_valid(e, heap)?);
            }
            starlark::values::set::alloc_set(heap, elems).ok()
        }
        JavaObject::Other(_) => None,
        // Reached when a transition of a composition (`t1.and_then(t2)`, validated once at the
        // end) set a Starlark setting to such an object and the next one reads it: Java passes the
        // object itself (oracle: `t2` sees `struct(x = 1)`). Blaze keeps only its repr and type
        // (`to_java_object`); passing the value on needs it frozen and owned by the configuration.
        JavaObject::StarlarkObject { float: Some(f), .. } => {
            Some(heap.alloc(starlark::values::float::StarlarkFloat(*f)))
        }
        JavaObject::StarlarkObject {
            object: Some(object),
            ..
        } => match module {
            Some(module) => Some(blaze_starlark::eval::frozen_into(module, object)),
            // PORT: invariant (root's ruling, 2026-12-04), Blaze's own: such an object is a build
            // setting's value only between the transitions of one composition (applyTransition
            // keeps the Java object and passes the module).
            None => {
                blaze_util::check_state!(
                    false,
                    "a {} outside a transition call",
                    x.starlark_type()
                );
                unreachable!()
            }
        },
        // PORT: invariant (oracle probe 2026-12-04, ws-oracle/at): the only object kept without
        // its object is an analysis-test transition's `config_settings` value (`to_java_object`
        // without an owner), and StarlarkTransition.validate rejects a non-string value for a
        // string setting before any later transition reads it: "expected value of type 'string'
        // for //at:flag, but got struct(x = 1) (struct)", the same in Blaze.
        JavaObject::StarlarkObject { type_name, .. } => {
            blaze_util::check_state!(
                false,
                "a {} build setting value without its Java object",
                type_name
            );
            unreachable!()
        }
    }
}

/// Whether `Starlark.fromJava` converts `x` (no `InvalidStarlarkValueException`).
fn is_from_java_convertible(x: &JavaObject) -> bool {
    match x {
        JavaObject::Null
        | JavaObject::Bool(_)
        | JavaObject::Str(_)
        | JavaObject::Label(_)
        | JavaObject::StarlarkValue(_)
        | JavaObject::Int(_)
        | JavaObject::BigInt(_)
        | JavaObject::Float(_) => true,
        JavaObject::List(l) => l.iter().all(is_valid),
        JavaObject::Tuple(l) | JavaObject::StarlarkList(l) => {
            l.iter().all(is_from_java_convertible)
        }
        // A Dict is a StarlarkValue (see from_java).
        JavaObject::Map(m) => m
            .iter()
            .all(|(k, v)| is_from_java_convertible(k) && is_from_java_convertible(v)),
        // A StarlarkSet is a StarlarkValue (see from_java).
        JavaObject::Set(l) => l.iter().all(is_from_java_convertible),
        // A Java Set: StarlarkSet.copyOf's checkValid of each element.
        JavaObject::JavaSet(l) => l.iter().all(is_valid),
        JavaObject::Other(_) => false,
        // A StarlarkValue.
        JavaObject::StarlarkObject { .. } => true,
    }
}

/// `Starlark.valid`: String, Boolean and StarlarkValue objects.
fn is_valid(x: &JavaObject) -> bool {
    matches!(
        x,
        JavaObject::Bool(_)
            | JavaObject::Str(_)
            | JavaObject::Label(_)
            | JavaObject::StarlarkValue(_)
            | JavaObject::Tuple(_)
            | JavaObject::StarlarkList(_)
            | JavaObject::Set(_)
    )
}

/// `Starlark.checkValid`: only String, Boolean and StarlarkValue objects.
fn check_valid<'v>(x: &JavaObject, heap: starlark::values::Heap<'v>) -> Option<Value<'v>> {
    match x {
        JavaObject::Bool(_)
        | JavaObject::Str(_)
        | JavaObject::Label(_)
        | JavaObject::StarlarkValue(_)
        | JavaObject::Tuple(_)
        | JavaObject::StarlarkList(_)
        | JavaObject::Set(_)
        | JavaObject::Null => {
            if matches!(x, JavaObject::Null) {
                return None;
            }
            from_java(x, heap)
        }
        _ => None,
    }
}

/// Converts a Starlark value returned by a transition function to the Java object Bazel sees.
/// Without an owner, an object other than a float keeps no handle to itself, so its
/// `java_to_string` cannot read it (a range); product code uses [`to_java_object_owned`].
pub fn to_java_object(v: Value) -> JavaObject {
    to_java_object_owned(v, None)
}

/// [`to_java_object`] of a value frozen in `owner`'s heap: another object keeps a frozen handle
/// (see [`JavaObject::StarlarkObject`]).
pub fn to_java_object_owned(
    v: Value,
    owner: Option<&starlark::values::OwnedFrozenValue>,
) -> JavaObject {
    if v.is_none() {
        return JavaObject::Null;
    }
    if let Some(b) = v.unpack_bool() {
        return JavaObject::Bool(b);
    }
    if let Some(i) = v.unpack_i32() {
        return JavaObject::Int(i as i64);
    }
    // A StarlarkInt of any size (the Int64 and Big representations).
    if let Ok(Some(i)) = <num_bigint::BigInt as starlark::values::UnpackValue>::unpack_value(v) {
        return match i64::try_from(&i) {
            Ok(i) => JavaObject::Int(i),
            Err(_) => JavaObject::BigInt(i),
        };
    }
    if let Some(s) = v.unpack_str() {
        return JavaObject::Str(s.to_string());
    }
    if let Some(l) = v.downcast_ref::<LabelValue>() {
        return JavaObject::Label(l.0.clone());
    }
    if let Some(o) = unpack_java_starlark_object(v) {
        return JavaObject::StarlarkValue(o);
    }
    if let Some(list) = ListRef::from_value(v) {
        return JavaObject::StarlarkList(
            list.iter()
                .map(|e| to_java_object_owned(e, owner))
                .collect(),
        );
    }
    if let Some(tuple) = TupleRef::from_value(v) {
        return JavaObject::Tuple(
            tuple
                .content()
                .iter()
                .map(|e| to_java_object_owned(*e, owner))
                .collect(),
        );
    }
    if let Some(dict) = DictRef::from_value(v) {
        let mut entries = Vec::new();
        for (k, val) in dict.iter() {
            entries.push((
                to_java_object_owned(k, owner),
                to_java_object_owned(val, owner),
            ));
        }
        return JavaObject::Map(entries);
    }
    if let Some(set) = starlark::values::set::SetRef::from_value(v) {
        return JavaObject::Set(set.iter().map(|e| to_java_object_owned(e, owner)).collect());
    }
    // Any other Starlark value: Java keeps the object.
    JavaObject::StarlarkObject {
        repr: v.to_repr(),
        type_name: v.get_type().to_string(),
        float: v
            .downcast_ref::<starlark::values::float::StarlarkFloat>()
            .map(|f| f.0),
        object: owner.and_then(|owner| v.unpack_frozen().map(|f| owner.map(|_| f))),
    }
}

// -------------------------------------------------------------------------------------------
// The Starlark transition object.

/// Which `StarlarkDefinedConfigTransition` subclass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Allocative)]
pub enum TransitionKind {
    /// `RegularTransition` (`transition()`).
    Regular,
    /// `ExecTransition` (`exec_transition()`).
    Exec,
    /// `AnalysisTestTransition` (`analysis_test_transition()`).
    AnalysisTest,
}

/// The data of a Starlark transition that is not a Starlark value.
#[derive(Debug, Allocative)]
pub struct TransitionData {
    pub kind: TransitionKind,
    #[allocative(skip)]
    pub inputs_canonicalized_to_given: Vec<(Label, String)>,
    #[allocative(skip)]
    pub outputs_canonicalized_to_given: Vec<(Label, String)>,
    #[allocative(skip)]
    pub parent_label: Label,
    #[allocative(skip)]
    pub location: Option<Location>,
    #[allocative(skip)]
    pub package_context: LabelPackageContext,
    #[allocative(skip)]
    pub repo_mapping: RepositoryMapping,
    /// `AnalysisTestTransition.changedSettings` (given setting -> value); empty for other kinds.
    #[allocative(skip)]
    pub changed_settings: Vec<(String, JavaObject)>,
    /// `RegularTransition.semantics`: the semantics of the thread that called `transition()`,
    /// used for the thread that runs the implementation; `None` for an
    /// `AnalysisTestTransition`.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:381 RegularTransition.semantics
    #[allocative(skip)]
    pub semantics: Option<Arc<StarlarkSemantics>>,
}

/// The Starlark value `transition()`/`exec_transition()` return (Java
/// `StarlarkDefinedConfigTransition` as a `ConfigurationTransitionApi`).
#[derive(Debug, Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct TransitionObjectGen<V: starlark::values::ValueLifetimeless> {
    implementation: V,
    #[trace(static)]
    data: Arc<TransitionData>,
}

starlark_complex_value!(pub TransitionObject);

// SAFETY: `repr(C)` and FrozenValue/Value have the same layout.
unsafe impl<'v> Coerce<TransitionObjectGen<Value<'v>>> for TransitionObjectGen<FrozenValue> {}

impl<'v> Freeze for TransitionObject<'v> {
    type Frozen = FrozenTransitionObject;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenTransitionObject> {
        Ok(TransitionObjectGen {
            implementation: self.implementation.freeze(freezer)?,
            data: self.data,
        })
    }
}

impl<V: starlark::values::ValueLifetimeless> fmt::Display for TransitionObjectGen<V> {
    // Java: StarlarkDefinedConfigTransition.RegularTransition.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<transition object>")
    }
}

#[starlark_value(type = "transition")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for TransitionObjectGen<V> where
    Self: ProvidesStaticType<'v>
{
}

// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:133 StarlarkDefinedConfigTransition.canonicalizeSetting
/// Returns a build settings in canonicalized form taking into account repository remappings.
/// Native options only have one form so they are always returned unchanged (i.e.
/// `//command_line_option:<option-name>`).
fn canonicalize_setting(
    setting: &str,
    package_context: &LabelPackageContext,
) -> Result<Label, blaze_cmdline::LabelSyntaxException> {
    // native options
    if setting.starts_with(COMMAND_LINE_OPTION_PREFIX) {
        return Label::parse_canonical(setting);
    }
    Label::parse_with_package_context(setting, package_context)
}

// PORT: skipped (rust-idiom): a static utility class (private constructor; module items here): StarlarkExecTransitionLoader.<init>
// Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:38 StarlarkExecTransitionLoader.StarlarkExecTransitionLoadingException
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StarlarkExecTransitionLoadingException(pub String);

impl StarlarkExecTransitionLoadingException {
    pub fn with_context(context: &str, reference: &str, message: &str) -> Self {
        StarlarkExecTransitionLoadingException(format!(
            "Bad Starlark transition reference from {}: {}. {}.",
            context, reference, message
        ))
    }
}

/// Interface for loading the .bzl file of the exec transition (Java `BzlFileLoader`: callers load
/// `BzlLoadValue`s through their own Skyframe environment).
///
/// PORT: Java's key is `BzlLoadValue.keyForBuiltins(bzlFile)` for a file in `@_builtins` and
/// `BzlLoadValue.keyForBuild(bzlFile)` otherwise (`for_builtins`); `BzlLoadValue` lives in
/// `blaze_sky_loading`, which this crate does not depend on, so the loader returns the module.
/// `Ok(None)` means Skyframe deps need loading (Java `null`); `Err` carries
/// `BzlLoadFailedException.getMessage()`.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:55 StarlarkExecTransitionLoader.BzlFileLoader
pub trait BzlFileLoader {
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:60 StarlarkExecTransitionLoader.BzlFileLoader.getValue
    fn get_value(
        &self,
        bzl_file: &Label,
        for_builtins: bool,
    ) -> Result<Option<FrozenModule>, String>;

    /// Whether the `Err` of the last [`BzlFileLoader::get_value`] was Java's
    /// `InterruptedException` (the loader throws it out of `loadStarlarkExecTransition`).
    fn interrupted(&self) -> bool {
        false
    }

    /// `transition instanceof StarlarkDefinedConfigTransition` for a global of a file loaded
    /// with `keyForBuild`: such a file's `transition()` objects are the loading phase's
    /// (`blaze_config`), which this crate cannot name, so the loader converts them. `None` when
    /// the value is not a Starlark transition.
    fn convert_transition(
        &self,
        _value: &OwnedFrozenValue,
    ) -> Option<Arc<StarlarkDefinedConfigTransition>> {
        None
    }
}

// Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:78 StarlarkExecTransitionLoader.loadStarlarkExecTransition
/// Loads the Starlark transition that implements execution transition logic according to
/// `CoreOptions.starlarkExecConfig`, loading its .bzl file with `bzl_file_loader`.
///
/// Returns `Ok(None)` if Skyframe deps need loading, `Ok(Some(Some(_)))` if this build
/// implements the exec transition with a Starlark transition, and `Ok(Some(None))` if it
/// implements it with native logic.
pub fn load_starlark_exec_transition_with_loader(
    options: Option<&crate::build_options::BuildOptions>,
    bzl_file_loader: &dyn BzlFileLoader,
) -> Result<
    Option<Option<Arc<StarlarkDefinedConfigTransition>>>,
    StarlarkExecTransitionLoadingException,
> {
    let Some(options) = options else {
        return Ok(Some(None));
    };
    if *options == *crate::transitions::EMPTY_OPTIONS {
        return Ok(Some(None));
    }
    let user_ref = options
        .get::<blaze_optdefs::fragment::core_options::CoreOptions>()
        .expect("CoreOptions")
        .starlark_exec_config
        .clone();
    let flag_name = "--experimental_exec_config";
    let (bzl_file, symbol) = transition_reference_create(&user_ref, flag_name)?;
    let for_builtins = bzl_file.get_repository() == &*blaze_cmdline::repository_name::BUILTINS;
    let module = match bzl_file_loader.get_value(&bzl_file, for_builtins) {
        Ok(Some(module)) => module,
        Ok(None) => return Ok(None),
        Err(e) => {
            return Err(StarlarkExecTransitionLoadingException::with_context(
                flag_name, &user_ref, &e,
            ));
        }
    };
    let transition = module.get(&symbol).map_err(|_| {
        StarlarkExecTransitionLoadingException::with_context(
            flag_name,
            &user_ref,
            &format!("{} not found in {}", symbol, bzl_file),
        )
    })?;
    let converted = match StarlarkDefinedConfigTransition::from_frozen(transition.clone()) {
        Some(t) => Some(Arc::new(t)),
        None => bzl_file_loader.convert_transition(&transition),
    };
    match converted {
        Some(t) => Ok(Some(Some(t))),
        None => Err(StarlarkExecTransitionLoadingException::with_context(
            flag_name,
            &user_ref,
            &format!("{} is not a Starlark transition", symbol),
        )),
    }
}

/// How [`load_starlark_exec_transition_with_interruptible_loader`] fails:
/// Java's `InterruptedException` out of a Starlark transition's implementation (a cancelled
/// evaluation): it passes through `evaluate`, `FunctionTransitionUtil.applyAndValidate` and the
/// transition's `apply` without an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionInterrupted;

/// `StarlarkExecTransitionLoadingException` or `InterruptedException`.
#[derive(Debug)]
pub enum ExecTransitionLoadError {
    Loading(StarlarkExecTransitionLoadingException),
    Interrupted,
}

/// [`load_starlark_exec_transition_with_loader`] with a loader that can be interrupted
/// (`loadStarlarkExecTransition` `throws InterruptedException`).
// Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:78 StarlarkExecTransitionLoader.loadStarlarkExecTransition
pub fn load_starlark_exec_transition_with_interruptible_loader(
    options: Option<&crate::build_options::BuildOptions>,
    bzl_file_loader: &dyn BzlFileLoader,
) -> Result<Option<Option<Arc<StarlarkDefinedConfigTransition>>>, ExecTransitionLoadError> {
    match load_starlark_exec_transition_with_loader(options, bzl_file_loader) {
        Ok(v) => Ok(v),
        Err(_) if bzl_file_loader.interrupted() => Err(ExecTransitionLoadError::Interrupted),
        Err(e) => Err(ExecTransitionLoadError::Loading(e)),
    }
}

// PORT: skipped (rust-idiom): the record is the (label, symbol) pair returned below (both non-null by type): StarlarkExecTransitionLoader.TransitionReference.<init>
// Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:154 TransitionReference.create
/// Returns a structured form of a user-specified Starlark transition reference
/// (`//pkg:file.bzl%symbol`).
fn transition_reference_create(
    user_ref: &str,
    context: &str,
) -> Result<(Label, String), StarlarkExecTransitionLoadingException> {
    let splitval: Vec<&str> = user_ref.split('%').collect();
    if splitval.len() < 2 || splitval[1].is_empty() {
        return Err(StarlarkExecTransitionLoadingException::with_context(
            context,
            user_ref,
            "Doesn't match expected form //pkg:file.bzl%%symbol",
        ));
    }
    match Label::parse_canonical(splitval[0]) {
        Ok(l) => Ok((l, splitval[1].to_string())),
        Err(e) => Err(StarlarkExecTransitionLoadingException::with_context(
            context,
            user_ref,
            &format!("Bad label {}: {}", splitval[0], e.get_message()),
        )),
    }
}

/// The `attr` argument of a transition implementation (Java: the transition's `attrObject`, a
/// struct of the target's attribute values), allocated on the evaluation's heap.
// W4-analysis: built by blaze_analysis from the configured attributes.
pub trait TransitionAttrObject: Send + Sync {
    fn alloc<'v>(&self, heap: starlark::values::Heap<'v>) -> Value<'v>;
}

/// The empty `attr` struct (the exec transition and the baseline computation).
// W4-analysis: see TransitionAttrObject.
pub struct EmptyTransitionAttrs;

impl TransitionAttrObject for EmptyTransitionAttrs {
    fn alloc<'v>(&self, heap: starlark::values::Heap<'v>) -> Value<'v> {
        heap.alloc(blaze_starlark::structs::StarlarkInfo::new(
            heap.alloc(blaze_starlark::structs::StructProvider),
            Vec::new(),
        ))
    }
}

// -------------------------------------------------------------------------------------------
// StarlarkDefinedConfigTransition.

// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:75 StarlarkDefinedConfigTransition
/// A configuration transition defined in Starlark (frozen).
pub struct StarlarkDefinedConfigTransition {
    /// The frozen `TransitionObject`.
    object: OwnedFrozenValue,
    /// The frozen implementation function.
    implementation: OwnedFrozenValue,
    data: Arc<TransitionData>,
    /// For `object` and `implementation` held without their heap ([`Self::from_parts`]): the
    /// build arena generation that keeps the heap (`blaze_util::build_arena`); every read checks
    /// it, so a transition kept past a release fails loudly. `None`: the handles own their heap.
    arena_stamp: Option<blaze_util::build_arena::ArenaStamp>,
    /// For handles held without their heap: the liveness stamp of the heap that keeps them
    /// (debug builds; `UNKNOWN` otherwise).
    heap_stamp: blaze_starlark::heap_stamp::HeapStamp,
}

impl fmt::Debug for StarlarkDefinedConfigTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StarlarkDefinedConfigTransition({:?})", self.data)
    }
}

/// Java's two equals: a `RegularTransition` (an `ExecTransition` is one, :757) equals another
/// with equal inputs and outputs and the same implementation function (a `StarlarkFunction`
/// compares by identity); an `AnalysisTestTransition` equals another with equal inputs, outputs
/// and changed settings. `getOutputs()` is `ImmutableMap.values()` (:210-212), which compares by
/// content in order, so both compare the given names as lists.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:738 RegularTransition.equals
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:360 AnalysisTestTransition.equals
impl PartialEq for StarlarkDefinedConfigTransition {
    fn eq(&self, other: &StarlarkDefinedConfigTransition) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        let regular = |kind| matches!(kind, TransitionKind::Regular | TransitionKind::Exec);
        match (self.data.kind, other.data.kind) {
            (a, b) if regular(a) && regular(b) => {
                other.get_inputs() == self.get_inputs()
                    && other.get_outputs() == self.get_outputs()
                    && other
                        .implementation()
                        .value()
                        .to_value()
                        .ptr_eq(self.implementation().value().to_value())
            }
            (TransitionKind::AnalysisTest, TransitionKind::AnalysisTest) => {
                other.get_inputs() == self.get_inputs()
                    && other.get_outputs() == self.get_outputs()
                    && changed_settings_equal(
                        &other.data.changed_settings,
                        &self.data.changed_settings,
                    )
            }
            _ => false,
        }
    }
}

impl Eq for StarlarkDefinedConfigTransition {}

/// The hash over what equals compares (Java stores `HashCodes.hashObjects(inputs, outputs, impl)`
/// or `(inputs, outputs, changedSettings)`); the kind is left out so that a regular and an exec
/// transition that are equal hash alike. Changed settings contribute their names only.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:751 RegularTransition.hashCode
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:373 AnalysisTestTransition.hashCode
impl std::hash::Hash for StarlarkDefinedConfigTransition {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.get_inputs().hash(state);
        self.get_outputs().hash(state);
        match self.data.kind {
            TransitionKind::Regular | TransitionKind::Exec => {
                self.implementation()
                    .value()
                    .to_value()
                    .identity()
                    .hash(state);
            }
            TransitionKind::AnalysisTest => {
                let mut names: Vec<&String> =
                    self.data.changed_settings.iter().map(|(k, _)| k).collect();
                names.sort();
                names.hash(state);
            }
        }
    }
}

/// `Map.equals` of two changed-settings maps: the same names, each with an equal value, in any
/// order.
fn changed_settings_equal(a: &[(String, JavaObject)], b: &[(String, JavaObject)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.iter().any(|(k2, v2)| k2 == k && v2 == v))
}

/// `StarlarkDefinedConfigTransition.ValidationException`.
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:780 ValidationException.<init>
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:785 ValidationException.format
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ValidationException(pub String);

impl StarlarkDefinedConfigTransition {
    /// The transition held by a frozen Starlark value, if it is one.
    pub fn from_frozen(value: OwnedFrozenValue) -> Option<Self> {
        let data = value
            .value()
            .downcast_ref::<FrozenTransitionObject>()?
            .data
            .clone();
        let implementation = value.map(|v| {
            v.downcast_ref::<FrozenTransitionObject>()
                .expect("checked")
                .implementation
        });
        Some(StarlarkDefinedConfigTransition {
            object: value,
            implementation,
            data,
            arena_stamp: None,
            heap_stamp: blaze_starlark::heap_stamp::HeapStamp::UNKNOWN,
        })
    }

    /// A transition from its parts, for Starlark transitions created by another `transition()`
    /// implementation (the loading phase's `blaze_config` value): `object` is the frozen
    /// transition value, `implementation` its frozen implementation function.
    // W4-analysis: added for applying rule/attribute transitions (crates/blaze_analysis/DESIGN.md).
    ///
    /// `heap_stamp` names the heap that keeps both values alive (debug builds; see
    /// `blaze_starlark::heap_stamp`), checked at every read like the arena stamp.
    pub fn from_parts(
        object: OwnedFrozenValue,
        implementation: OwnedFrozenValue,
        data: TransitionData,
        heap_stamp: blaze_starlark::heap_stamp::HeapStamp,
    ) -> Self {
        StarlarkDefinedConfigTransition {
            object,
            implementation,
            data: Arc::new(data),
            // The caller makes both handles without an owner (see the caller's SAFETY note).
            arena_stamp: Some(blaze_util::build_arena::ArenaStamp::current()),
            heap_stamp,
        }
    }

    /// Panics if the build arena, or (debug builds) the module heap, that keeps an unowned
    /// transition's values was released.
    fn check_arena(&self) {
        if let Some(stamp) = self.arena_stamp {
            stamp.check("StarlarkDefinedConfigTransition");
        }
        self.heap_stamp.check("StarlarkDefinedConfigTransition");
    }

    pub fn object(&self) -> &OwnedFrozenValue {
        self.check_arena();
        &self.object
    }

    /// The implementation function (checked like [`Self::object`]).
    fn implementation(&self) -> &OwnedFrozenValue {
        self.check_arena();
        &self.implementation
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:126 StarlarkDefinedConfigTransition.isExecTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:339 AnalysisTestTransition.isExecTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:408 RegularTransition.isExecTransition
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:773 ExecTransition.isExecTransition
    pub fn is_exec_transition(&self) -> bool {
        self.data.kind == TransitionKind::Exec
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:192 StarlarkDefinedConfigTransition.isForAnalysisTesting
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:403 RegularTransition.isForAnalysisTesting
    pub fn is_for_analysis_testing(&self) -> bool {
        // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:334 AnalysisTestTransition.isForAnalysisTesting
        self.data.kind == TransitionKind::AnalysisTest
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:198 StarlarkDefinedConfigTransition.getInputs
    /// Returns the given input option keys for this transition.
    pub fn get_inputs(&self) -> Vec<String> {
        self.data
            .inputs_canonicalized_to_given
            .iter()
            .map(|(_, g)| g.clone())
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:202 StarlarkDefinedConfigTransition.getInputsCanonicalizedToGiven
    pub fn get_inputs_canonicalized_to_given(&self) -> &[(Label, String)] {
        &self.data.inputs_canonicalized_to_given
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:210 StarlarkDefinedConfigTransition.getOutputs
    /// Returns the given output option keys for this transition.
    pub fn get_outputs(&self) -> Vec<String> {
        self.data
            .outputs_canonicalized_to_given
            .iter()
            .map(|(_, g)| g.clone())
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:214 StarlarkDefinedConfigTransition.getOutputsCanonicalizedToGiven
    pub fn get_outputs_canonicalized_to_given(&self) -> &[(Label, String)] {
        &self.data.outputs_canonicalized_to_given
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:219 StarlarkDefinedConfigTransition.getLocation
    pub fn get_location(&self) -> Option<&Location> {
        self.data.location.as_ref()
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:121 StarlarkDefinedConfigTransition.getPackageContext
    pub fn get_package_context(&self) -> &LabelPackageContext {
        &self.data.package_context
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:475 RegularTransition.getTransitionSafeString
    /// Converts a Java-native flag value to a Starlark-readable string, or fails if the flag's
    /// type can't be represented in Starlark.
    fn get_transition_safe_string(
        name: &str,
        value: &JavaObject,
        option_info_map: &IndexMap<String, OptionInfo>,
    ) -> Result<JavaObject, String> {
        let raw = match value {
            JavaObject::Other(v) | JavaObject::StarlarkValue(v) => Some(v),
            _ => None,
        };
        if let Some(v) = raw {
            if let Some(r) = v.downcast_ref::<blaze_optdefs::fragment::regex_filter::RegexFilter>()
            {
                // RegExFilter doesn't serialize to the same value it originally had on the
                // command line. Call toOriginalString, to do that properly.
                return Ok(JavaObject::Str(
                    r.to_original_string().expect("verifyNotNull").to_string(),
                ));
            }
            if let Some(p) = v.downcast_ref::<blaze_options::Foreign<blaze_vfs::PathFragment>>() {
                // Starlark#fromJava doesn't understand this Bazel-specific Java type. But its
                // toString() method serializes cleanly.
                return Ok(JavaObject::Str(p.0.to_string()));
            }
        }
        // See if the option's converter knows how to produce to Starlark values.
        let option_def: OptionDefinitionRef = option_info_map
            .get(&name[COMMAND_LINE_OPTION_PREFIX.len()..])
            .expect("native option")
            .get_definition();
        let converter = option_def.get_converter();
        if !converter.starlark_convertible() {
            return Err(format!(
                "Input build setting {} is of type {}, which is unreadable in Starlark. Please submit a feature request.",
                name,
                java_class_of(value, option_def.field_info().java_type_name)
            ));
        }
        if option_def.allows_multiple() {
            let JavaObject::List(as_list) = value else {
                panic!("ClassCastException: allowMultiple option value is not a List");
            };
            // If this is an empty list, Starlark#fromJava should have handled it.
            blaze_util::check_state!(!as_list.is_empty());
            blaze_util::check_state!(!matches!(as_list[0], JavaObject::List(_)));
            Ok(JavaObject::List(
                as_list
                    .iter()
                    .map(|o| {
                        JavaObject::Str(
                            converter.reverse_for_starlark(
                                &o.to_option_value().expect("non-null element"),
                            ),
                        )
                    })
                    .collect(),
            ))
        } else {
            // This isn't allowMultiple, so the converter is a straightforward reversal.
            Ok(JavaObject::Str(converter.reverse_for_starlark(
                &value.to_option_value().expect("non-null value"),
            )))
        }
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:548 RegularTransition.evaluate
    /// Given a map of a subset of the "previous" build settings, returns the changed build
    /// settings as a result of applying this transition. Returns `None` if errors were reported
    /// to the handler.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:265 StarlarkDefinedConfigTransition.evaluate
    pub fn evaluate(
        &self,
        previous_settings: &IndexMap<String, JavaObject>,
        option_info_map: &IndexMap<String, OptionInfo>,
        handler: &dyn EventHandler,
    ) -> Result<Option<IndexMap<String, IndexMap<Label, JavaObject>>>, TransitionInterrupted> {
        self.evaluate_with_attrs(
            previous_settings,
            option_info_map,
            &EmptyTransitionAttrs,
            handler,
        )
    }

    /// [`Self::evaluate`] with the `attr` object passed to the implementation.
    // W4-analysis: rule and attribute transitions read the target's attributes.
    ///
    /// `Err(TransitionInterrupted)`: the implementation's evaluation was cancelled (Java's
    /// `InterruptedException`, which `evaluate` does not catch), with no event.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:265 StarlarkDefinedConfigTransition.evaluate
    pub fn evaluate_with_attrs(
        &self,
        previous_settings: &IndexMap<String, JavaObject>,
        option_info_map: &IndexMap<String, OptionInfo>,
        attr_object: &dyn TransitionAttrObject,
        handler: &dyn EventHandler,
    ) -> Result<Option<IndexMap<String, IndexMap<Label, JavaObject>>>, TransitionInterrupted> {
        let interrupted = std::cell::Cell::new(false);
        let result = self.evaluate_with_attrs_reporting(
            previous_settings,
            option_info_map,
            attr_object,
            handler,
            &interrupted,
        );
        if interrupted.get() {
            return Err(TransitionInterrupted);
        }
        Ok(result)
    }

    /// The body of [`Self::evaluate_with_attrs`]: `None` when errors were reported to `handler`,
    /// or when the evaluation was cancelled (then `interrupted` is set and nothing reported).
    fn evaluate_with_attrs_reporting(
        &self,
        previous_settings: &IndexMap<String, JavaObject>,
        option_info_map: &IndexMap<String, OptionInfo>,
        attr_object: &dyn TransitionAttrObject,
        handler: &dyn EventHandler,
        interrupted: &std::cell::Cell<bool>,
    ) -> Option<IndexMap<String, IndexMap<Label, JavaObject>>> {
        if self.data.kind == TransitionKind::AnalysisTest {
            // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:344 AnalysisTestTransition.evaluate
            // Maps.transformValues(getOutputsCanonicalizedToGiven(), changedSettings::get)
            let mut changed: IndexMap<Label, JavaObject> = IndexMap::new();
            for (canonical, given) in &self.data.outputs_canonicalized_to_given {
                let value = self
                    .data
                    .changed_settings
                    .iter()
                    .find(|(k, _)| k == given)
                    .map(|(_, v)| v.clone())
                    .unwrap_or(JavaObject::Null);
                changed.insert(canonical.clone(), value);
            }
            let mut result = IndexMap::new();
            result.insert(PATCH_TRANSITION_KEY.to_string(), changed);
            return Some(result);
        }
        // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:436 RegularTransition.createBuildSettingsDict
        // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:414 RegularTransition.UnreadableInputSettingException.<init>
        // createBuildSettingsDict: values Starlark#fromJava can't read are converted first.
        let mut settings: Vec<(String, JavaObject, bool)> = Vec::new();
        for (key, value) in previous_settings {
            settings.push((key.clone(), value.clone(), false));
        }
        // Detect the values fromJava cannot convert.
        let convertible: Vec<bool> = settings
            .iter()
            .map(|(_, v, _)| is_from_java_convertible(v))
            .collect();
        for (i, ok) in convertible.into_iter().enumerate() {
            if !ok {
                let (key, value, _) = &settings[i];
                match Self::get_transition_safe_string(key, value, option_info_map) {
                    Ok(converted) => settings[i] = (key.clone(), converted, true),
                    Err(message) => {
                        // TODO(blaze-configurability-team): Ideally, the error would happen (and
                        // thus location) at the transition() call during loading phase.
                        handler.handle(&Event::error(format!(
                            "{}before calling {}: {}",
                            self.impl_location_prefix(),
                            self.impl_name(),
                            message
                        )));
                        return None;
                    }
                }
            }
        }

        // thread.setPrintHandler(Event.makeDebugPrintHandler(handler)): print() output of the
        // implementation function reaches `handler` as DEBUG events, before the error of a
        // failed call.
        // PORT: the events are collected while the function runs (the Starlark thread context
        // needs a 'static sink) and handed to `handler` in order right after the call returns.
        let print_events = Arc::new(blaze_starlark::thread::CollectingEvents::default());
        let result = blaze_starlark::eval::run_with_evaluation_stack(|| {
            // StarlarkThread.createTransient(mu, semantics): the transition's own semantics.
            // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:563 RegularTransition.evaluate
            let semantics = self
                .data
                .semantics
                .clone()
                .expect("a RegularTransition carries its semantics");
            let ctx = ThreadContext::new(Phase::Analysis, semantics, print_events.clone());
            // PORT: the result is frozen, so that an object the function returns for a build
            // setting (a struct, ...) can reach the next transition of a composition, as Java's
            // object does (`and_then`; JavaObject::StarlarkObject).
            blaze_starlark::eval::call_frozen_and_freeze(
                self.implementation(),
                &ctx,
                &blaze_starlark::eval::EvalOptions::default(),
                |module| {
                    let heap = module.heap();
                    let entries: Vec<(&str, Value)> = settings
                        .iter()
                        .map(|(k, v, _)| {
                            (
                                k.as_str(),
                                from_java_input(v, module).expect("convertible after fallback"),
                            )
                        })
                        .collect();
                    let dict = heap.alloc(AllocDict(entries));
                    // The attributes of the target (empty for the exec transition).
                    let attr = attr_object.alloc(heap);
                    (vec![dict, attr], vec![])
                },
            )
            .map(|frozen| Self::extract_result(frozen.value(), &frozen))
        });
        // Java: com/google/devtools/build/lib/events/Event.java:425 Event.makeDebugPrintHandler
        for event in print_events.take() {
            let location = event.location.as_ref().map(|l| {
                blaze_events::Location::new(l.file.clone(), l.line as i32, l.column as i32)
            });
            handler.handle(&match event.kind {
                "DEBUG" => Event::debug_at(location, event.message),
                "WARNING" => Event::warn_at(location, event.message),
                _ => Event::error_at(location, event.message),
            });
        }
        let result = match result {
            Ok(r) => r,
            // Java catches only `EvalException`: the InterruptedException of a cancelled
            // evaluation leaves `evaluate` without an event.
            Err(e) if e.kind == blaze_starlark::error::EvalErrorKind::Cancelled => {
                interrupted.set(true);
                return None;
            }
            Err(e) => {
                // Java: handler.handle(Event.error(null, ex.getMessageWithStack())). The
                // implementation is called from native code, so the stack starts at its frame
                // (oracle: scripts/w4/scenarios/flags-transitions step 23).
                handler.handle(&Event::error(e.to_string()));
                return None;
            }
        };
        match result {
            ExtractedResult::None => Some(IndexMap::new()),
            ExtractedResult::Dict(entries) => {
                if entries.is_empty() {
                    return Some(IndexMap::new());
                }
                // Try dict of dicts.
                let all_dicts = entries.iter().all(|(k, v)| {
                    matches!(k, JavaObject::Str(_)) && matches!(v, JavaObject::Map(_))
                });
                if all_dicts {
                    let mut builder = IndexMap::new();
                    // Java: an `EvalException` of the inner `Dict.cast(entry.getValue(),
                    // String.class, Object.class, "dictionary of options")` (a non-string key)
                    // falls through to the patch-transition attempt below; a
                    // `ValidationException` of an earlier entry is reported first (analysis
                    // review R2-11).
                    let mut fall_through = false;
                    for (k, v) in &entries {
                        let (JavaObject::Str(k), JavaObject::Map(raw)) = (k, v) else {
                            unreachable!()
                        };
                        if raw.iter().any(|(ik, _)| !matches!(ik, JavaObject::Str(_))) {
                            fall_through = true;
                            break;
                        }
                        match self.canonicalize_transition_output_dict(raw) {
                            Ok(d) => {
                                builder.insert(k.clone(), d);
                            }
                            Err(message) => {
                                self.errorf(
                                    handler,
                                    &format!(
                                        "invalid result from transition function: {}",
                                        message
                                    ),
                                );
                                return None;
                            }
                        }
                    }
                    if !fall_through {
                        return Some(builder);
                    }
                }
                // Try if this is a patch transition.
                // Java: net/starlark/java/eval/Dict.java:659 Dict.cast
                if let Some((k, v)) = entries
                    .iter()
                    .find(|(k, _)| !matches!(k, JavaObject::Str(_)))
                {
                    self.errorf(
                        handler,
                        &format!(
                            "invalid result from transition function: got dict<{}, {}> for 'dictionary of options', want dict<string, unknown>",
                            k.starlark_type(),
                            v.starlark_type()
                        ),
                    );
                    return None;
                }
                match self.canonicalize_transition_output_dict(&entries) {
                    Ok(d) => {
                        let mut m = IndexMap::new();
                        m.insert(PATCH_TRANSITION_KEY.to_string(), d);
                        Some(m)
                    }
                    Err(message) => {
                        self.errorf(
                            handler,
                            &format!("invalid result from transition function: {}", message),
                        );
                        None
                    }
                }
            }
            ExtractedResult::List(items) => {
                if items.is_empty() {
                    return Some(IndexMap::new());
                }
                let mut builder = IndexMap::new();
                // Sequence.cast(result, Dict.class, "dictionary of options dictionaries") checks
                // every element before any entry is canonicalized.
                // Java: net/starlark/java/eval/Sequence.java:132 Sequence.cast
                for (i, entry) in items.iter().enumerate() {
                    if !matches!(entry, JavaObject::Map(_)) {
                        self.errorf(
                            handler,
                            &format!(
                                "invalid result from transition function: at index {} of dictionary of options dictionaries, got element of type {}, want dict",
                                i,
                                entry.starlark_type()
                            ),
                        );
                        return None;
                    }
                }
                for (i, entry) in items.into_iter().enumerate() {
                    let JavaObject::Map(raw) = entry else {
                        unreachable!("checked by the cast above")
                    };
                    // Dict.cast(entry, String.class, Object.class, "dictionary of options")
                    // Java: net/starlark/java/eval/Dict.java:659 Dict.cast
                    if let Some((k, v)) = raw.iter().find(|(k, _)| !matches!(k, JavaObject::Str(_)))
                    {
                        self.errorf(
                            handler,
                            &format!(
                                "invalid result from transition function: got dict<{}, {}> for 'dictionary of options', want dict<string, unknown>",
                                k.starlark_type(),
                                v.starlark_type()
                            ),
                        );
                        return None;
                    }
                    match self.canonicalize_transition_output_dict(&raw) {
                        Ok(d) => {
                            builder.insert(i.to_string(), d);
                        }
                        Err(message) => {
                            self.errorf(
                                handler,
                                &format!("invalid result from transition function: {}", message),
                            );
                            return None;
                        }
                    }
                }
                Some(builder)
            }
            ExtractedResult::Other(t) => {
                self.errorf(
                    handler,
                    &format!(
                        "transition function returned {}, want dict or list of dicts",
                        t
                    ),
                );
                None
            }
        }
    }

    fn extract_result(res: Value, owner: &starlark::values::OwnedFrozenValue) -> ExtractedResult {
        if res.downcast_ref::<NoneType>().is_some() {
            return ExtractedResult::None;
        }
        if let Some(dict) = DictRef::from_value(res) {
            let mut entries = Vec::new();
            for (k, v) in dict.iter() {
                entries.push((
                    to_java_object_owned(k, Some(owner)),
                    to_java_object_owned(v, Some(owner)),
                ));
            }
            return ExtractedResult::Dict(entries);
        }
        if ListRef::from_value(res).is_some() || TupleRef::from_value(res).is_some() {
            return match to_java_object_owned(res, Some(owner)) {
                JavaObject::StarlarkList(items) | JavaObject::Tuple(items) => {
                    ExtractedResult::List(items)
                }
                _ => unreachable!(),
            };
        }
        ExtractedResult::Other(res.get_type().to_string())
    }

    /// `impl.getLocation()` as an event location prefix: where the implementation function is
    /// declared (the name of its `def`), not where `transition()` was called.
    // Java: net/starlark/java/eval/StarlarkFunction.java:172 StarlarkFunction.getLocation
    fn impl_location_prefix(&self) -> String {
        let impl_location = blaze_starlark::defining_module::DefModule::declaration_span(
            self.implementation().value(),
        )
        .map(|span| Location::of_span_start(&span));
        match impl_location {
            Some(l) => format!("{}: ", l),
            // Java: a callable that is not a StarlarkFunction has Location.BUILTIN.
            // Java: net/starlark/java/syntax/Location.java:114 Location.BUILTIN
            None => "<builtin>: ".to_owned(),
        }
    }

    /// `impl.getName()` (`StarlarkCallable.getName`: a `def` function's name, `lambda` for a
    /// lambda, a builtin's name: `transition(implementation = ...)` takes any `StarlarkCallable`,
    /// ConfigGlobalLibraryApi.java:95).
    fn impl_name(&self) -> String {
        self.implementation().value().to_value().callable_name()
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:653 RegularTransition.errorf
    fn errorf(&self, handler: &dyn EventHandler, message: &str) {
        handler.handle(&Event::error(format!(
            "{}{}",
            self.impl_location_prefix(),
            message
        )));
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:667 RegularTransition.validateFunctionOutputsMatchesDeclaredOutputs
    /// Validates that function outputs exactly the set of outputs it declares.
    fn validate_function_outputs_matches_declared_outputs(
        returned_key_set: &[String],
        declared_return_settings: &[String],
    ) -> Result<(), String> {
        if declared_return_settings
            .iter()
            .all(|d| returned_key_set.contains(d))
            && returned_key_set.len() == declared_return_settings.len()
        {
            return Ok(());
        }
        let mut remaining_outputs: Vec<&String> = declared_return_settings.iter().collect();
        for output_key in returned_key_set {
            match remaining_outputs.iter().position(|o| *o == output_key) {
                Some(i) => {
                    remaining_outputs.remove(i);
                }
                None => {
                    return Err(format!(
                        "transition function returned undeclared output '{}'",
                        output_key
                    ));
                }
            }
        }
        if !remaining_outputs.is_empty() {
            return Err(format!(
                "transition outputs [{}] were not defined by transition function",
                remaining_outputs
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:700 RegularTransition.canonicalizeTransitionOutputDict
    /// Given a map of build settings to their values, return a map with the same build settings
    /// but in their canonicalized string form to their values.
    fn canonicalize_transition_output_dict(
        &self,
        dict: &[(JavaObject, JavaObject)],
    ) -> Result<IndexMap<Label, JavaObject>, String> {
        let keys: Vec<String> = dict
            .iter()
            .map(|(k, _)| match k {
                JavaObject::Str(s) => s.clone(),
                other => other.java_to_string(),
            })
            .collect();
        Self::validate_function_outputs_matches_declared_outputs(&keys, &self.get_outputs())?;

        let mut canonicalized_to_given: Vec<(Label, String)> = Vec::new();
        let mut canonicalized_dict: Vec<(Label, JavaObject)> = Vec::new();
        for (returned_setting, (_, value)) in keys.iter().zip(dict.iter()) {
            let label = canonicalize_setting(returned_setting, &self.data.package_context)
                .map_err(|_| {
                    format!(
                        "Malformed label in transition return dictionary: '{}'",
                        returned_setting
                    )
                })?;
            if let Some((_, previous_given)) =
                canonicalized_to_given.iter().find(|(l, _)| *l == label)
            {
                return Err(format!(
                    "Transition implementation function returns the same option '{}' in two different keys: '{}' and '{}'",
                    label, returned_setting, previous_given
                ));
            }
            canonicalized_to_given.push((label.clone(), returned_setting.clone()));
            canonicalized_dict.push((label, value.clone()));
        }
        // ImmutableSortedMap with natural Label ordering.
        canonicalized_dict.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(canonicalized_dict.into_iter().collect())
    }
}

enum ExtractedResult {
    None,
    Dict(Vec<(JavaObject, JavaObject)>),
    List(Vec<JavaObject>),
    Other(String),
}

/// `getClass().getName()` of the Java object a Starlark value is (a value `Starlark.fromJava`
/// leaves as it is, or an object a transition function returned), for a `ClassCastException`
/// where Java casts it. Oracle (Bazel 9.3.2, a transition setting `bytecode_optimizers` to each
/// value as a key or a value, read by `JavaConfiguration.<init>` as `Map<String, Label>`;
/// ws-oracle/mt, mt2, mt4, mt5 and types-probe/step3): the classes of blaze_util::java_class's
/// rows.
fn starlark_java_class_name(value: &JavaObject) -> String {
    use blaze_util::java_class::Variant;
    let row = |starlark_type: &str, variant: Variant| -> String {
        blaze_util::java_class::binary_name(starlark_type, variant)
            .unwrap_or_else(|| {
                panic!("no row of blaze_util::java_class for {starlark_type} {variant:?}")
            })
            .to_owned()
    };
    match value {
        JavaObject::Null => row("NoneType", Variant::Any),
        JavaObject::Bool(_) => row("bool", Variant::Any),
        JavaObject::Int(i) if i32::try_from(*i).is_ok() => row("int", Variant::Int32),
        JavaObject::Int(_) => row("int", Variant::Int64),
        JavaObject::BigInt(_) => row("int", Variant::Big),
        JavaObject::Float(_) => row("float", Variant::Any),
        JavaObject::Str(_) => row("string", Variant::Any),
        JavaObject::Label(_) => row("Label", Variant::Any),
        // PORT: not applicable, 2026-12-13 (root; docs/not-ported.md, "Object.getClass() of a
        // Starlark value"). Every list here is named `MutableStarlarkList`. A list a builtin made
        // immutable (such as `"ab".elems()`) is one of Java's immutable list classes,
        // `RegularImmutableStarlarkList` (types-probe/types.tsv string_elems),
        // `ImmutableSingletonStarlarkList` or `LazyImmutableStarlarkList`; once the value is
        // frozen, starlark-rust no longer records which kind it was.
        JavaObject::StarlarkList(_) => row("list", Variant::Mutable),
        JavaObject::Tuple(t) if t.len() == 1 => row("tuple", Variant::Len1),
        JavaObject::Tuple(_) => row("tuple", Variant::LenOther),
        JavaObject::Map(_) => row("dict", Variant::Any),
        JavaObject::Set(_) => row("set", Variant::Any),
        JavaObject::StarlarkObject {
            type_name, object, ..
        } => {
            starlark_object_java_class_name(type_name, object.as_ref().map(OwnedFrozenValue::value))
        }
        JavaObject::List(_)
        | JavaObject::JavaSet(_)
        | JavaObject::StarlarkValue(_)
        | JavaObject::Other(_) => {
            unreachable!("an option value object is named by java_class_name")
        }
    }
}

/// `getClass().getName()` of any other Starlark object a transition function returned: from
/// the value where the value decides the class, from blaze_util::java_class's rows where the
/// Starlark type alone decides it, the ruled marker otherwise. Oracle: types-probe/types.tsv
/// (`function`, `struct`, `native`, `struct_provider`).
fn starlark_object_java_class_name(type_name: &str, object: Option<Value>) -> String {
    if let Some(v) = object {
        // Java: net/starlark/java/eval/StarlarkFunction.java:36 StarlarkFunction
        if starlark::values::function::is_def(v) {
            return "net.starlark.java.eval.StarlarkFunction".to_owned();
        }
        if let Some(info) = blaze_starlark::structs::StarlarkInfo::from_value(v) {
            // The subclass exists exactly when the custom message is set.
            // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:83 StarlarkInfoWithMessage.createWithCustomMessage
            if info.has_custom_unknown_field_error() {
                return "com.google.devtools.build.lib.packages.StarlarkInfoWithMessage".to_owned();
            }
            // `struct(...)`: StarlarkInfo.create, a schemaless instance.
            // Java: com/google/devtools/build/lib/packages/StructProvider.java:39 StructProvider.createStruct
            // Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:36 StarlarkInfo.create
            if info
                .provider()
                .downcast_ref::<blaze_starlark::structs::StructProvider>()
                .is_some()
            {
                return "com.google.devtools.build.lib.packages.StarlarkInfoNoSchema".to_owned();
            }
        }
        // Java: com/google/devtools/build/lib/packages/StructProvider.java:27 StructProvider
        if v.downcast_ref::<blaze_starlark::structs::StructProvider>()
            .is_some()
        {
            return "com.google.devtools.build.lib.packages.StructProvider".to_owned();
        }
    }
    if let Some(class) =
        blaze_util::java_class::binary_name(type_name, blaze_util::java_class::Variant::Any)
    {
        return class.to_owned();
    }
    // PORT: not applicable, 2026-12-13 (root; docs/not-ported.md, "Object.getClass() of a
    // Starlark value"). This Starlark value doesn't decide its Java class, so the marker stands
    // in for the class name. Candidates (types-probe/types.tsv, 73 oracle rows):
    // - a provider instance other than `struct()`: StarlarkInfoWithSchema or StarlarkInfoNoSchema,
    //   depending on its provider's schema; DefaultInfo$DefaultDefaultInfo and
    //   OutputGroupInfo$EmptyFiles, depending on contents;
    // - a Provider other than `struct` (17 classes, such as StarlarkProvider and
    //   DefaultInfo$DefaultInfoProvider);
    // - a transition (5: StarlarkDefinedConfigTransition$RegularTransition and
    //   $AnalysisTestTransition, NoTransition$Factory, NoConfigTransition$Factory,
    //   ConfigFeatureFlagTransitionFactory);
    // - a rule (2: StarlarkRuleClassFunctions$StarlarkRuleFunction,
    //   RuleFactory$BuiltinRuleFunction);
    // - a value whose object this side no longer has.
    format!("<Starlark value of type '{type_name}'; Java class not applicable>")
}

/// `value.getClass()` for the unreadable-setting error.
/// `Class.toString()` of a value's class: `class <binary name>`. `declared_type` is the binary
/// name of the option field's declared type (`FieldType::JAVA_TYPE_NAME`).
// Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:494 RegularTransition.getTransitionSafeString
fn java_class_of(value: &JavaObject, declared_type: &str) -> String {
    format!(
        "class {}",
        option_value_java_class_name(value, declared_type)
    )
}

/// `value.getClass().getName()` of a native option's value object, `declared_type` being the
/// binary name of the option field's declared type.
fn option_value_java_class_name(value: &JavaObject, declared_type: &str) -> String {
    let (JavaObject::Other(v) | JavaObject::StarlarkValue(v)) = value else {
        return java_class_name(value);
    };
    if let Some(class) = listed_option_value_class(v) {
        return class;
    }
    // PORT: the declared type stands for `getClass()`. That is exact when the declared type is a
    // final class, a record or an enum without constant bodies; every product option value whose
    // class differs from its field's declared type (a subclass, an implementation of an
    // interface, an enum constant with a body) is listed in `listed_option_value_class`, and the
    // test `every_product_option_default_reads_or_names_its_java_class` checks that no product
    // option reaches this line. Only options outside the product (tests' fragments, such as
    // `DummyTestFragment.DummyTestOptions.UnreadableStringBox`, a record) do.
    blaze_util::check_state!(
        declared_type.contains('.'),
        "an option field type without its Java binary name: {declared_type} (value {v:?})"
    );
    declared_type.to_owned()
}

/// `getClass().getName()` of the Java object an option value is, for the values that reach
/// [`StarlarkDefinedConfigTransition::get_transition_safe_string`]'s error (not convertible by
/// `Starlark.fromJava`, converter not Starlark-convertible). Oracle (Bazel 9.3.2, a transition
/// reading each option): `--define` (one and two entries), `--run_under` (a label and a command),
/// `--test_sharding_strategy` (`explicit`, `disabled`, `forced=3`), `--test_timeout`.
pub(crate) fn java_class_name(value: &JavaObject) -> String {
    match value {
        JavaObject::Other(v) | JavaObject::StarlarkValue(v) => {
            if let Some(class) = listed_option_value_class(v) {
                return class;
            }
            // PORT: invariant (survey of every option of
            // `all_known_fragment_options_classes`, 2026-12-12; the test
            // `every_product_option_default_reads_or_names_its_java_class` walks them): every
            // other value class of a native option whose converter is not Starlark-convertible is
            // a String, Boolean, Integer, Label, List, `StarlarkValue` class, `RegexFilter` or
            // `PathFragment` (both converted by `getTransitionSafeString` before any class is
            // named), so no other option value object reaches here. (The unreadable-setting
            // error, which also sees tests' options, names the field's declared type:
            // `option_value_java_class_name`.)
            blaze_util::check_state!(
                false,
                "an option value of a class outside Bazel 9.3.2's fragment options: {v:?}"
            );
            unreachable!()
        }
        // A repeatable option's value is `ImmutableList.toImmutableList()` of its values
        // (`OptionValueDescription.RepeatableOptionValueDescription.getValue`): Guava's
        // `SingletonImmutableList` for one element, `RegularImmutableList` otherwise. (A list a
        // transition set holds Starlark-convertible elements and never reaches here.)
        // Java: com/google/devtools/common/options/OptionValueDescription.java:332 OptionValueDescription.RepeatableOptionValueDescription.getValue
        JavaObject::List(l) => if l.len() == 1 {
            "com.google.common.collect.SingletonImmutableList"
        } else {
            "com.google.common.collect.RegularImmutableList"
        }
        .to_owned(),
        // PORT: invariant, Blaze's own: a string_set setting's Java Set always converts
        // (`Starlark.fromJava` copies a Set of strings), so no error names its class.
        JavaObject::JavaSet(_) => {
            blaze_util::check_state!(false, "a string_set setting's value named by its class");
            unreachable!()
        }
        other => starlark_java_class_name(other),
    }
}

/// `getClass().getName()` of the option value objects whose class is listed: a `StarlarkValue`
/// class, and the product's value classes that differ from their field's declared type or whose
/// declared type has no binary name here (`option_enum!` types).
fn listed_option_value_class(v: &OptionValue) -> Option<String> {
    use blaze_optdefs::common::test_timeout::TestTimeoutMap;
    use blaze_optdefs::fragment::android_configuration::AndroidConfigurationApkSigningMethod;
    use blaze_optdefs::fragment::run_under::RunUnder;
    use blaze_optdefs::fragment::test_configuration::TestConfigurationTestOptionsCancelConcurrentTests;
    use blaze_optdefs::fragment::test_sharding_strategy::TestShardingStrategy;
    use blaze_options::converters::JavaEnum;
    if let Some(class) = java_starlark_class(v) {
        return Some(class.binary_name.to_owned());
    }
    // Java: com/google/devtools/build/lib/analysis/test/TestTimeout.java TestTimeout.TestTimeoutConverter.convert
    // (an `EnumMap` of `TestTimeout` to `Duration`).
    if v.downcast_ref::<TestTimeoutMap>().is_some() {
        return Some("java.util.EnumMap".to_owned());
    }
    if let Some(r) = v.downcast_ref::<RunUnder>() {
        return Some(
            match r {
                RunUnder::LabelRunUnder { .. } => {
                    "com.google.devtools.build.lib.analysis.config.RunUnder$LabelRunUnder"
                }
                RunUnder::CommandRunUnder { .. } => {
                    "com.google.devtools.build.lib.analysis.config.RunUnder$CommandRunUnder"
                }
            }
            .to_owned(),
        );
    }
    // The constants of `TestShardingStrategyNotForced` have bodies, so each is an
    // anonymous class, numbered in declaration order.
    if let Some(s) = v.downcast_ref::<TestShardingStrategy>() {
        return Some(
            match s {
                TestShardingStrategy::EXPLICIT => {
                    "com.google.devtools.build.lib.analysis.test.TestShardingStrategyNotForced$1"
                }
                TestShardingStrategy::DISABLED => {
                    "com.google.devtools.build.lib.analysis.test.TestShardingStrategyNotForced$2"
                }
                TestShardingStrategy::Forced(_) => {
                    "com.google.devtools.build.lib.analysis.test.TestShardingStrategyForced"
                }
            }
            .to_owned(),
        );
    }
    // Plain enums (no constant bodies, not `StarlarkValue`): the enum class itself, as its
    // `option_enum!` declaration names it (`JavaEnum::java_class_name`).
    // Oracle: a transition reading `apk_signing_method` fails with "is of type class
    // com.google.devtools.build.lib.rules.android.AndroidConfiguration$ApkSigningMethod".
    // Java: com/google/devtools/build/lib/rules/android/AndroidConfiguration.java:116 AndroidConfiguration.ApkSigningMethod
    if v.downcast_ref::<AndroidConfigurationApkSigningMethod>()
        .is_some()
    {
        return Some(AndroidConfigurationApkSigningMethod::java_class_name().to_owned());
    }
    // Nested in `TestOptions`. An `--experimental_*` option, so `transition()` rejects it
    // as an input (oracle: "Cannot transition on --experimental_* or --incompatible_*
    // options") and no transition reads it; named for `classType` all the same.
    // Java: com/google/devtools/build/lib/analysis/test/TestConfiguration.java:297 TestConfiguration.TestOptions.CancelConcurrentTests
    if v.downcast_ref::<TestConfigurationTestOptionsCancelConcurrentTests>()
        .is_some()
    {
        return Some(
            TestConfigurationTestOptionsCancelConcurrentTests::java_class_name().to_owned(),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The native option values of `StarlarkValue` classes reach a transition function with
    /// Java's type name and repr (oracle: `type(settings["//command_line_option:compilation_mode"])`
    /// is `CompilationMode` and prints `dbg`; `TriState` prints the default repr; a
    /// `DottedVersion.Option` is an `Option`).
    #[test]
    fn option_value_objects_have_their_java_type_names() {
        use blaze_optdefs::fragment::compilation_mode::CompilationMode;
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let cases = [
                (
                    OptionValue::new(CompilationMode::DBG),
                    "CompilationMode",
                    "dbg".to_owned(),
                ),
                (
                    OptionValue::new(blaze_options::TriState::YES),
                    "TriState",
                    "<unknown object com.google.devtools.common.options.TriState>".to_owned(),
                ),
            ];
            for (option_value, type_name, repr) in cases {
                let java = JavaObject::from_option_value(Some(&option_value));
                assert_eq!(java.starlark_type(), type_name);
                let value = from_java(&java, heap).expect("a Starlark value");
                assert_eq!(value.get_type(), type_name);
                assert_eq!(value.to_repr(), repr);
                assert_eq!(value.to_str(), repr);
                // And back to the same option value.
                let JavaObject::StarlarkValue(back) = to_java_object(value) else {
                    panic!("not the option value object");
                };
                assert!(back == option_value);
            }
        });
    }

    /// The class names in "Input build setting X is of type class C, which is unreadable in
    /// Starlark" (oracle, a transition reading each option).
    #[test]
    fn unreadable_option_values_name_their_java_class() {
        use blaze_optdefs::fragment::test_sharding_strategy::TestShardingStrategy;
        let cases = [
            (
                JavaObject::Other(OptionValue::new(TestShardingStrategy::EXPLICIT)),
                "class com.google.devtools.build.lib.analysis.test.TestShardingStrategyNotForced$1",
            ),
            (
                JavaObject::Other(OptionValue::new(TestShardingStrategy::DISABLED)),
                "class com.google.devtools.build.lib.analysis.test.TestShardingStrategyNotForced$2",
            ),
            (
                JavaObject::Other(OptionValue::new(TestShardingStrategy::Forced(3))),
                "class com.google.devtools.build.lib.analysis.test.TestShardingStrategyForced",
            ),
            (
                JavaObject::List(vec![JavaObject::Str("a".to_owned())]),
                "class com.google.common.collect.SingletonImmutableList",
            ),
            (
                JavaObject::List(vec![
                    JavaObject::Str("a".to_owned()),
                    JavaObject::Str("b".to_owned()),
                ]),
                "class com.google.common.collect.RegularImmutableList",
            ),
        ];
        for (value, class) in cases {
            assert_eq!(java_class_of(&value, "java.lang.Object"), class);
        }
    }

    /// The classes of a plain-enum option value (oracle: a transition reading
    /// `apk_signing_method`), and of the Starlark objects a transition puts in a
    /// `bytecode_optimizers` entry (oracle: the `ClassCastException` of each, probe
    /// `ws-oracle/mt4` and `mt5`).
    #[test]
    fn unreadable_enum_and_starlark_entry_objects_name_their_java_class() {
        use blaze_optdefs::fragment::android_configuration::AndroidConfigurationApkSigningMethod;
        let object = |type_name: &str| JavaObject::StarlarkObject {
            repr: String::new(),
            type_name: type_name.to_owned(),
            float: None,
            object: None,
        };
        let s = |x: &str| JavaObject::Str(x.to_owned());
        let cases = [
            (
                JavaObject::Other(OptionValue::new(
                    AndroidConfigurationApkSigningMethod::V1_V2,
                )),
                "com.google.devtools.build.lib.rules.android.AndroidConfiguration$ApkSigningMethod",
            ),
            (
                JavaObject::Label(Label::parse_canonical_unchecked("//mt4:leaf")),
                "com.google.devtools.build.lib.cmdline.Label",
            ),
            (
                JavaObject::Tuple(vec![]),
                "net.starlark.java.eval.RegularTuple",
            ),
            (
                JavaObject::Tuple(vec![s("a")]),
                "net.starlark.java.eval.SingletonTuple",
            ),
            (
                JavaObject::Tuple(vec![s("a"), s("b")]),
                "net.starlark.java.eval.RegularTuple",
            ),
            (
                JavaObject::Map(vec![(s("a"), JavaObject::Int(1))]),
                "net.starlark.java.eval.Dict",
            ),
            (
                JavaObject::Set(vec![JavaObject::Int(1)]),
                "net.starlark.java.eval.StarlarkSet",
            ),
            (
                object("builtin_function_or_method"),
                "net.starlark.java.eval.BuiltinFunction",
            ),
            (object("range"), "net.starlark.java.eval.RangeList"),
            (
                object("depset"),
                "com.google.devtools.build.lib.collect.nestedset.Depset",
            ),
        ];
        for (value, class) in cases {
            assert_eq!(java_class_name(&value), class);
        }
    }

    /// The class of an object the value decides: a `def` (StarlarkFunction), `struct()`
    /// (StarlarkInfoNoSchema), a struct with a custom unknown-field message
    /// (StarlarkInfoWithMessage), the `struct` provider (StructProvider), and the one-class types
    /// of blaze_util::java_class (`range`, a builtin). Oracle: types-probe/types.tsv rows
    /// function, struct, native, struct_provider, range, builtin.
    #[test]
    fn frozen_starlark_objects_name_their_java_class() {
        use blaze_starlark::structs::{StarlarkInfo, StructProvider};
        let frozen = starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "def f():\n    pass\nr = range(3)\nb = len\n".to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            let provider = heap.alloc(StructProvider);
            module.set(
                "s",
                heap.alloc(StarlarkInfo::new(
                    provider,
                    vec![("a".to_owned(), heap.alloc(1))],
                )),
            );
            module.set(
                "m",
                heap.alloc(StarlarkInfo::with_message(
                    provider,
                    vec![("a".to_owned(), heap.alloc(1))],
                    "no native function or rule '%s'",
                )),
            );
            module.set("p", provider);
            module.freeze()
        })
        .unwrap();
        let cases = [
            ("f", "net.starlark.java.eval.StarlarkFunction"),
            (
                "s",
                "com.google.devtools.build.lib.packages.StarlarkInfoNoSchema",
            ),
            (
                "m",
                "com.google.devtools.build.lib.packages.StarlarkInfoWithMessage",
            ),
            ("p", "com.google.devtools.build.lib.packages.StructProvider"),
            ("r", "net.starlark.java.eval.RangeList"),
            ("b", "net.starlark.java.eval.BuiltinFunction"),
        ];
        for (name, class) in cases {
            let owned = frozen.get(name).unwrap();
            let java = to_java_object_owned(owned.value(), Some(&owned));
            assert!(
                matches!(
                    java,
                    JavaObject::StarlarkObject {
                        object: Some(_),
                        ..
                    }
                ),
                "{name}"
            );
            assert_eq!(java_class_name(&java), class, "{name}");
        }
    }

    /// An object whose class the value cannot decide here (a Provider other than `struct`), or
    /// whose value this side no longer has, is named by the ruled marker (docs/not-ported.md,
    /// "Object.getClass() of a Starlark value").
    #[test]
    fn undecidable_starlark_objects_name_the_marker() {
        let object = |type_name: &str| JavaObject::StarlarkObject {
            repr: String::new(),
            type_name: type_name.to_owned(),
            float: None,
            object: None,
        };
        assert_eq!(
            java_class_name(&object("Provider")),
            "<Starlark value of type 'Provider'; Java class not applicable>"
        );
        assert_eq!(
            java_class_name(&object("struct")),
            "<Starlark value of type 'struct'; Java class not applicable>"
        );
        // The marker is not a `java.` class: the JVM message puts it in the app loader.
        assert_eq!(
            blaze_util::java_class::class_cast_exception_message(
                &java_class_name(&object("Provider")),
                "com.google.devtools.build.lib.cmdline.Label"
            ),
            "class <Starlark value of type 'Provider'; Java class not applicable> cannot be cast \
             to class com.google.devtools.build.lib.cmdline.Label (<Starlark value of type \
             'Provider'; Java class not applicable> and com.google.devtools.build.lib.cmdline.Label \
             are in unnamed module of loader 'app')"
        );
    }

    /// Every Starlark list is named `MutableStarlarkList` (PORT: not applicable for the
    /// immutable lists, root 2026-12-13); ints by their StarlarkInt class.
    #[test]
    fn lists_and_ints_name_their_java_class() {
        assert_eq!(
            java_class_name(&JavaObject::StarlarkList(vec![])),
            "net.starlark.java.eval.MutableStarlarkList"
        );
        assert_eq!(
            java_class_name(&JavaObject::Int(1)),
            "net.starlark.java.eval.StarlarkInt$Int32"
        );
        assert_eq!(
            java_class_name(&JavaObject::Int(1 << 40)),
            "net.starlark.java.eval.StarlarkInt$Int64"
        );
        assert_eq!(
            java_class_name(&JavaObject::BigInt(num_bigint::BigInt::from(1u128 << 70))),
            "net.starlark.java.eval.StarlarkInt$Big"
        );
        assert_eq!(
            java_class_name(&JavaObject::Null),
            "net.starlark.java.eval.NoneType"
        );
    }

    /// An option value object of a class not listed is named by its field's declared type
    /// (Java `value.getClass()` of a record, `DummyTestOptions.UnreadableStringBox`); a declared
    /// type without a binary name fails loudly.
    #[test]
    fn unlisted_option_value_is_named_by_its_declared_type() {
        let value = JavaObject::Other(OptionValue::new(String::from("x")));
        let declared = "com.google.devtools.build.lib.analysis.util.DummyTestFragment$DummyTestOptions$UnreadableStringBox";
        assert_eq!(java_class_of(&value, declared), format!("class {declared}"));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            java_class_of(&value, "UnreadableStringBox")
        }));
        assert!(caught.is_err());
    }

    /// Every native option of the product, at its default value, either reads in Starlark or
    /// fails with the unreadable-setting error naming its class, and no product option value
    /// is named by its field's declared type (each one whose class differs from it is listed in
    /// `listed_option_value_class`): no option value reaches the `check_state` of
    /// [`java_class_name`] or the declared-type line of `option_value_java_class_name`.
    #[test]
    fn every_product_option_default_reads_or_names_its_java_class() {
        let classes = crate::fragment_options_class::all_known_fragment_options_classes();
        let options =
            crate::build_options::BuildOptions::get_default_build_options_for_fragments(&classes);
        let map = crate::options_diff::OptionInfo::build_map_from(&options);
        let mut unreadable = 0;
        for (name, info) in &map {
            let raw = info
                .get_definition()
                .get_raw_value(options.get_dyn(info.get_option_class()).expect("present"));
            let value = JavaObject::from_option_value(raw.as_ref());
            if is_from_java_convertible(&value) {
                continue;
            }
            let key = format!("{COMMAND_LINE_OPTION_PREFIX}{name}");
            if let Err(message) =
                StarlarkDefinedConfigTransition::get_transition_safe_string(&key, &value, &map)
            {
                assert!(
                    message.contains(", which is unreadable in Starlark."),
                    "{message}"
                );
                if let JavaObject::Other(v) | JavaObject::StarlarkValue(v) = &value {
                    assert!(
                        listed_option_value_class(v).is_some(),
                        "{name}: a product option value named by its declared type"
                    );
                }
                unreadable += 1;
            }
        }
        assert!(unreadable > 0);
    }

    /// A float a transition set as a Starlark setting's value reaches the next transition of a
    /// composition as the float itself (oracle: `t1.and_then(t2)` with `t1` returning 1.5, `t2`
    /// prints `1.5 (float)`); a struct is kept as its repr only.
    /// A dict a transition returned, as the next reader sees it: Starlark.fromJava returns the
    /// Dict itself (Starlark.java:201 `valid(x)`), its int values included (oracle: the A10
    /// probe, `f_dict` reads `{"x": 1, "y": 2}` as a dict).
    #[test]
    fn dict_with_int_values_round_trips_through_from_java() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let dict = starlark::values::dict::AllocDict([("x", 1), ("y", 2)]);
            let java = to_java_object(heap.alloc(dict));
            assert!(is_from_java_convertible(&java));
            let back = from_java(&java, heap).expect("a dict");
            assert_eq!(back.to_repr(), "{\"x\": 1, \"y\": 2}");
            assert_eq!(back.get_type(), "dict");
        });
    }

    /// A set a transition returned, as the next transition of a composition reads it:
    /// Starlark.fromJava returns the StarlarkSet itself, its int elements included (oracle:
    /// config-cluster/set-probe/oracle.err, `t1.and_then(t2)` with `t1` returning `set([1, 2])`:
    /// `SEE set_ints repr=set([1, 2]) type=set`).
    #[test]
    fn set_with_int_elements_round_trips_through_from_java() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let set = starlark::values::set::alloc_set(heap, vec![heap.alloc(1), heap.alloc(2)])
                .expect("hashable");
            let java = to_java_object(set);
            assert!(is_from_java_convertible(&java));
            let back = from_java(&java, heap).expect("a set");
            assert_eq!(back.to_repr(), "set([1, 2])");
            assert_eq!(back.get_type(), "set");
        });
    }

    #[test]
    fn float_object_round_trips_through_from_java() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let java = to_java_object(heap.alloc(starlark::values::float::StarlarkFloat(1.5)));
            assert_eq!(java.starlark_type(), "float");
            assert_eq!(java.starlark_repr(), "1.5");
            let back = from_java(&java, heap).expect("a float");
            assert_eq!(back.to_repr(), "1.5");
            assert_eq!(back.get_type(), "float");
        });
    }

    /// `toString()` of a None and of a dict that a transition nests in a stored dict or list:
    /// `NoneType.toString` and the dict's repr. Oracle: hash-probe/run2.sh, cases none, dict and
    /// cnone (oracle_configurations_test.rs).
    #[test]
    fn nested_none_and_dict_java_to_string_follow_their_java_classes() {
        let frozen = starlark::environment::Module::with_temp_heap(|module| {
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "n = None\nd = {\"a\": 1, \"b\": None}\nl = [\"a\", None]\n".to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            module.freeze()
        })
        .unwrap();
        for (name, text) in [
            ("n", "None"),
            ("d", "{\"a\": 1, \"b\": None}"),
            ("l", "[\"a\", None]"),
        ] {
            let owned = frozen.get(name).unwrap();
            let java = to_java_object_owned(owned.value(), Some(&owned));
            assert_eq!(java.java_to_string(), text, "{name}");
        }
        // The elements of a list option's value are converted one by one from their text.
        let owned = frozen.get("l").unwrap();
        let java = to_java_object_owned(owned.value(), Some(&owned));
        let JavaObject::StarlarkList(list) = &java else {
            panic!("a list: {java:?}")
        };
        let elements: Vec<String> = list.iter().map(JavaObject::java_to_string).collect();
        assert_eq!(elements, ["a", "None"]);
    }

    /// `toString()` of functions a transition nests in a stored dict or list: a `def` prints its
    /// name and its parameter names (ordinary, keyword-only, then the `*` and `**` names, as Java's
    /// resolver orders them, Resolver.java:1107-1117), a builtin its method name (a native function or a bound method). Oracle:
    /// hash-probe/run2.sh, cases fn and bfn (oracle_configurations_test.rs).
    #[test]
    fn nested_functions_java_to_string_follow_their_java_classes() {
        let frozen = starlark::environment::Module::with_temp_heap(|module| {
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "def f(x, y):\n    return x\n\
                 g = len\nm = [].append\nl = lambda: 1\n"
                    .to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            module.freeze()
        })
        .unwrap();
        // Every case is checked before the test fails, and the texts are named on one line.
        let mut mismatches = Vec::new();
        for (name, text) in [
            ("f", "f(x, y)"),
            ("g", "len"),
            ("m", "append"),
            ("l", "lambda()"),
        ] {
            let owned = frozen.get(name).unwrap();
            let got = to_java_object_owned(owned.value(), Some(&owned)).java_to_string();
            if got != text {
                mismatches.push(format!("{name}: got {got:?}, want {text:?}"));
            }
        }
        assert!(mismatches.is_empty(), "FAILED: {}", mismatches.join("; "));
    }

    /// A `def` with `*` and `**` parameters prints them under their own names after the
    /// keyword-only ones (Java's resolver binds the `*` and `**` parameters last,
    /// Resolver.java:1107-1117; StarlarkFunction.java:238 prints getParameterNames).
    #[test]
    fn nested_def_with_star_parameters_java_to_string_names_them() {
        let frozen = starlark::environment::Module::with_temp_heap(|module| {
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "def h(x, y, *a, k = 1, **kw):\n    return x\n".to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            module.freeze()
        })
        .unwrap();
        let owned = frozen.get("h").unwrap();
        let java = to_java_object_owned(owned.value(), Some(&owned));
        assert_eq!(java.java_to_string(), "h(x, y, k, a, kw)");
    }

    /// A range converted without its owner keeps no object; printing it is the unreachable arm
    /// (no product path converts without the owner).
    #[test]
    #[should_panic(expected = "RangeList.toString (RangeList.java:54)")]
    fn owner_less_range_has_no_java_text() {
        starlark::environment::Module::with_temp_heap(|module| {
            let range = module.heap().alloc(starlark::values::range::Range::new(
                0,
                3,
                std::num::NonZeroI32::new(1).unwrap(),
            ));
            to_java_object(range).java_to_string();
        });
    }

    /// A range a transition returned prints as a Java collection where Java calls `toString`
    /// (an option's cache key, the elements of a list option's conversion). Oracle: the
    /// configuration with `bytecode_optimizers = {"Opt": range(3)}` has the checksum of the one
    /// with `{"Opt": "[0, 1, 2]"}` (oracle_configurations_test.rs).
    #[test]
    fn range_object_java_to_string_is_abstract_collection_text() {
        let frozen = starlark::environment::Module::with_temp_heap(|module| {
            let ast = starlark::syntax::AstModule::parse(
                "t.bzl",
                "a = range(3)\nb = range(1, 7, 2)\nc = range(0)\nd = {\"Opt\": range(3)}\n"
                    .to_owned(),
                &starlark::syntax::Dialect::Extended,
            )
            .unwrap();
            let globals = starlark::environment::Globals::standard();
            let mut eval = starlark::eval::Evaluator::new(&module);
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            module.freeze()
        })
        .unwrap();
        for (name, repr, text) in [
            ("a", "range(0, 3)", "[0, 1, 2]"),
            ("b", "range(1, 7, 2)", "[1, 3, 5]"),
            ("c", "range(0, 0)", "[]"),
            ("d", "{\"Opt\": range(0, 3)}", "{\"Opt\": range(0, 3)}"),
        ] {
            let owned = frozen.get(name).unwrap();
            let java = to_java_object_owned(owned.value(), Some(&owned));
            assert_eq!(java.starlark_repr(), repr, "{name}");
            assert_eq!(java.java_to_string(), text, "{name}");
        }
    }
}

/// Not Java tests (Java tests these equals only through
/// StarlarkIntegrationTest.testTransitionEquality): one test per arm of
/// `StarlarkDefinedConfigTransition`'s equals and hash.
#[cfg(test)]
mod transition_equality_tests {
    use super::*;
    use starlark::values::FrozenHeap;
    use std::hash::{Hash, Hasher};

    /// Two frozen values on one heap, standing for two implementation functions.
    fn two_values() -> (OwnedFrozenValue, OwnedFrozenValue) {
        let heap = FrozenHeap::new();
        let a = heap.alloc("impl_a");
        let b = heap.alloc("impl_b");
        let heap = heap.into_ref();
        // SAFETY: both values live on the heap each handle owns.
        unsafe {
            (
                OwnedFrozenValue::new(heap.clone(), a),
                OwnedFrozenValue::new(heap, b),
            )
        }
    }

    fn transition(
        kind: TransitionKind,
        implementation: &OwnedFrozenValue,
        inputs: &[&str],
        outputs: &[&str],
        changed_settings: Vec<(String, JavaObject)>,
    ) -> StarlarkDefinedConfigTransition {
        let main = blaze_cmdline::repository_mapping::EMPTY.clone();
        let given = |names: &[&str]| -> Vec<(Label, String)> {
            names
                .iter()
                .map(|n| (Label::parse_canonical_unchecked(n), (*n).to_owned()))
                .collect()
        };
        StarlarkDefinedConfigTransition::from_parts(
            implementation.clone(),
            implementation.clone(),
            TransitionData {
                kind,
                inputs_canonicalized_to_given: given(inputs),
                outputs_canonicalized_to_given: given(outputs),
                parent_label: Label::parse_canonical_unchecked("//a:b"),
                location: None,
                package_context: LabelPackageContext::of(
                    &blaze_cmdline::PackageIdentifier::create(
                        blaze_cmdline::repository_name::MAIN.clone(),
                        blaze_vfs::PathFragment::empty_fragment(),
                    ),
                    main.clone(),
                ),
                repo_mapping: main,
                changed_settings,
                semantics: None,
            },
            blaze_starlark::heap_stamp::HeapStamp::UNKNOWN,
        )
    }

    fn hash_of(t: &StarlarkDefinedConfigTransition) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        t.hash(&mut h);
        h.finish()
    }

    #[test]
    fn regular_transitions_compare_inputs_outputs_and_implementation_identity() {
        let (f, g) = two_values();
        let t = transition(TransitionKind::Regular, &f, &["//x:i"], &["//x:o"], vec![]);
        let same = transition(TransitionKind::Regular, &f, &["//x:i"], &["//x:o"], vec![]);
        assert!(t == same && same == t);
        assert_eq!(hash_of(&t), hash_of(&same));
        let other_impl = transition(TransitionKind::Regular, &g, &["//x:i"], &["//x:o"], vec![]);
        assert!(t != other_impl);
        let other_inputs = transition(TransitionKind::Regular, &f, &["//x:j"], &["//x:o"], vec![]);
        assert!(t != other_inputs);
        let other_outputs = transition(TransitionKind::Regular, &f, &["//x:i"], &["//x:p"], vec![]);
        assert!(t != other_outputs);
        let two = transition(
            TransitionKind::Regular,
            &f,
            &[],
            &["//x:o", "//x:p"],
            vec![],
        );
        let two_swapped = transition(
            TransitionKind::Regular,
            &f,
            &[],
            &["//x:p", "//x:o"],
            vec![],
        );
        assert!(two != two_swapped, "outputs compare in order");
    }

    #[test]
    fn exec_transition_equals_a_regular_transition_with_the_same_parts() {
        let (f, _) = two_values();
        let regular = transition(TransitionKind::Regular, &f, &["//x:i"], &["//x:o"], vec![]);
        let exec = transition(TransitionKind::Exec, &f, &["//x:i"], &["//x:o"], vec![]);
        assert!(regular == exec && exec == regular);
        assert_eq!(hash_of(&regular), hash_of(&exec));
    }

    #[test]
    fn analysis_test_transitions_compare_changed_settings_as_a_map() {
        let (f, g) = two_values();
        let s = |k: &str, v: &str| (k.to_owned(), JavaObject::Str(v.to_owned()));
        let t = transition(
            TransitionKind::AnalysisTest,
            &f,
            &[],
            &["//x:o", "//x:p"],
            vec![s("//x:o", "1"), s("//x:p", "2")],
        );
        // Another stand-in object and the settings in another order: still equal.
        let same = transition(
            TransitionKind::AnalysisTest,
            &g,
            &[],
            &["//x:o", "//x:p"],
            vec![s("//x:p", "2"), s("//x:o", "1")],
        );
        assert!(t == same && same == t);
        assert_eq!(hash_of(&t), hash_of(&same));
        let other_value = transition(
            TransitionKind::AnalysisTest,
            &f,
            &[],
            &["//x:o", "//x:p"],
            vec![s("//x:o", "1"), s("//x:p", "3")],
        );
        assert!(t != other_value);
        let regular = transition(
            TransitionKind::Regular,
            &f,
            &[],
            &["//x:o", "//x:p"],
            vec![],
        );
        assert!(t != regular && regular != t);
    }
}
