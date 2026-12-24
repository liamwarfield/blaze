//! Builtin (native) providers and objects of the .bzl environment.
//!
//! Java: packages/BuiltinProvider.java (repr, equality by provider class, key), the providers
//! that `StarlarkGlobalsImpl.getFixedBzlToplevels` and the rule sets put in the .bzl environment:
//! analysis/DefaultInfo.java (`DefaultInfo`), analysis/OutputGroupInfo.java
//! (`OutputGroupInfo`), analysis/RunEnvironmentInfo.java (`RunEnvironmentInfo`),
//! analysis/ActionsProvider.java (`Actions`), analysis/MaterializedDepsInfo.java
//! (`MaterializedDepsInfo`), analysis/PackageSpecificationProvider.java
//! (`PackageSpecificationInfo`), analysis/test/InstrumentedFilesInfo.java,
//! analysis/test/AnalysisFailureInfo.java, analysis/test/AnalysisTestResultInfo.java,
//! rules/proto/BazelProtoCommon.java (`proto_common_do_not_use`) and
//! analysis/BaseRuleClasses.java `createEmptySymbol` (the CcRules removed symbols).
//!
//! Every builtin provider value provides a [`BuiltinProviderId`] and a
//! `blaze_starlark::structs::ProviderInfo` through `StarlarkValue::provide`, so any file can
//! recognise it (Java `x instanceof BuiltinProvider`) without knowing its Rust type.
//!
//! PORT: Java's `Provider.Key` of a builtin provider compares the provider's Java class. Blaze
//! names that class by the provider's *value class* simple name (the `valueClass` argument of the
//! `BuiltinProvider` constructor), the convention `native_rules::builtin_provider_id` uses; the
//! value classes of all builtin providers are distinct (`struct`: StarlarkInfo, `Actions`:
//! StructImpl), and several provider classes are anonymous or share the simple name `Provider`.

use std::fmt;
use std::hash::Hash;

use blaze_cmdline::Label;
use blaze_starlark::Location;
use blaze_starlark::ThreadContext;
use blaze_starlark::structs::ProviderInfo;
use blaze_starlark::structs::StructProvider;
use starlark::any::ProvidesStaticType;
use starlark::environment::GlobalsBuilder;
use starlark::environment::Methods;
use starlark::environment::MethodsBuilder;
use starlark::environment::MethodsStatic;
use starlark::eval::Arguments;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::Demand;
use starlark::values::FrozenValue;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::list::AllocList;
use starlark::values::starlark_value;
use starlark_map::StarlarkHasher;

use crate::bzl_context::BazelModuleContext;
use crate::rule_class::ProviderKey;
use crate::rule_class::StarlarkProviderIdentifier;
use crate::starlark_defs::provider::StarlarkProviderBuilder;
use crate::starlark_defs::provider::StarlarkProviderGen;
use crate::starlark_defs::util::errorf;

/// The identity of a builtin provider: its Starlark name (Java `BuiltinProvider.name`, also its
/// printable name) and its provider class (see the module comment).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ProvidesStaticType)]
pub struct BuiltinProviderId {
    pub name: &'static str,
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:50 BuiltinProvider.getValueClass
    pub value_class: &'static str,
}

impl BuiltinProviderId {
    /// Java `BuiltinProvider.getKey`.
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:80 BuiltinProvider.getKey
    pub fn key(&self) -> ProviderKey {
        ProviderKey::Builtin {
            name: self.name.to_owned(),
            provider_class: self.value_class.to_owned(),
        }
    }

    /// Java `BuiltinProvider.id`.
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:100 BuiltinProvider.id
    pub fn id(&self) -> StarlarkProviderIdentifier {
        StarlarkProviderIdentifier::for_key(self.key())
    }
}

/// A native provider constructor (the provider's `selfCall` method).
pub type NativeConstructor = for<'v> fn(
    &BuiltinProviderId,
    Value<'v>,
    &Arguments<'v, '_>,
    &mut Evaluator<'v, '_, '_>,
) -> starlark::Result<Value<'v>>;

/// What calling a builtin provider does.
#[derive(Clone, Copy)]
pub enum BuiltinConstructor {
    /// The loading-phase stand-in of a constructor whose Java object is also the analysis one;
    /// the string is the Java method. Calling it is unreachable in the binary: see
    /// [`BuiltinProviderData::invoke`].
    Unported(&'static str),
    Native(NativeConstructor),
    /// No `selfCall` method: Java's `Starlark.getStarlarkCallable` refuses the provider ("'T'
    /// object is not callable") before the call's arguments are evaluated (starlark patch 0092).
    // Java: net/starlark/java/eval/Starlark.java:894 Starlark.getStarlarkCallable
    NotCallable,
}

impl fmt::Debug for BuiltinConstructor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuiltinConstructor::Unported(m) => write!(f, "Unported({m})"),
            BuiltinConstructor::Native(_) => write!(f, "Native"),
            BuiltinConstructor::NotCallable => write!(f, "NotCallable"),
        }
    }
}

/// One parameter of a `selfCall` method (Java `@Param`), as Java's annotation declares it.
#[derive(Debug, Clone, Copy)]
pub struct SelfCallParam {
    /// `@Param.name`.
    pub name: &'static str,
    /// `@Param.positional`.
    pub positional: bool,
    /// `@Param.named`.
    pub named: bool,
    /// `@Param.defaultValue` (Starlark source text), `None` for a mandatory parameter.
    pub default: Option<&'static str>,
}

/// The `@StarlarkMethod(selfCall = true)` method by which Java calls a builtin provider: Java's
/// `BuiltinFunction` processes the call's arguments with these parameters (their allowed types are
/// the interpreter's table, `java_param_types.tsv`, under `receiver`), so an argument error is
/// Java's, raised as the arguments are added (starlark-rust patch 0096).
#[derive(Debug, Clone, Copy)]
pub struct SelfCallDeclaration {
    /// `@StarlarkMethod.name`.
    pub name: &'static str,
    /// The receiver the parameter table files the method under (`Provider` for the providers of
    /// `BuiltinProvider`).
    pub receiver: Option<&'static str>,
    /// `@StarlarkMethod.extraKeywords`: the name of the `**kwargs` parameter, if any.
    pub extra_keywords: Option<&'static str>,
    /// The `@Param`s, in Java's order.
    pub params: &'static [SelfCallParam],
}

impl SelfCallDeclaration {
    /// The interpreter's `JavaArgumentProcessor::Builtin` for this method.
    pub fn java_argument_processor<'v>(
        &self,
    ) -> starlark::values::function::JavaArgumentProcessor<'v> {
        use starlark::docs::{DocFunction, DocParam, DocParams, DocReturn};
        let mut params = DocParams::default();
        for p in self.params {
            let param = DocParam {
                name: p.name.to_owned(),
                docs: None,
                typ: starlark::typing::Ty::any(),
                default_value: p.default.map(str::to_owned),
            };
            match (p.positional, p.named) {
                (true, true) => params.pos_or_named.push(param),
                (true, false) => params.pos_only.push(param),
                (false, _) => params.named_only.push(param),
            }
        }
        params.kwargs = self.extra_keywords.map(|name| DocParam {
            name: name.to_owned(),
            docs: None,
            typ: starlark::typing::Ty::any(),
            default_value: None,
        });
        starlark::values::function::JavaArgumentProcessor::Builtin {
            name: self.name.to_owned(),
            receiver: self.receiver.map(str::to_owned),
            docs: DocFunction {
                docs: None,
                params,
                ret: DocReturn::default(),
            },
        }
    }
}

/// `DefaultInfoApi.DefaultInfoApiProvider.constructor` (`selfCall`, name `DefaultInfo`): five
/// named-only parameters, each defaulting to `None` (the oracle's jar, by reflection:
/// ~/.cache/blaze/work/debugger-fix/selfcall/decls.txt).
// Java: com/google/devtools/build/lib/starlarkbuildapi/DefaultInfoApi.java DefaultInfoApi.DefaultInfoApiProvider.constructor
pub const DEFAULT_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "DefaultInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[
        SelfCallParam {
            name: "files",
            positional: false,
            named: true,
            default: Some("None"),
        },
        SelfCallParam {
            name: "runfiles",
            positional: false,
            named: true,
            default: Some("None"),
        },
        SelfCallParam {
            name: "data_runfiles",
            positional: false,
            named: true,
            default: Some("None"),
        },
        SelfCallParam {
            name: "default_runfiles",
            positional: false,
            named: true,
            default: Some("None"),
        },
        SelfCallParam {
            name: "executable",
            positional: false,
            named: true,
            default: Some("None"),
        },
    ],
};

/// `TemplateVariableInfoApi.Provider.constructor` (`selfCall`, name `TemplateVariableInfo`):
/// `vars`, positional or named, mandatory.
// Java: com/google/devtools/build/lib/starlarkbuildapi/TemplateVariableInfoApi.java TemplateVariableInfoApi.Provider.constructor
pub const TEMPLATE_VARIABLE_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "TemplateVariableInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[SelfCallParam {
        name: "vars",
        positional: true,
        named: true,
        default: None,
    }],
};

/// `RunEnvironmentInfoApi.RunEnvironmentInfoApiProvider.constructor` (`selfCall`):
/// `environment` (default `{}`) and `inherited_environment` (default `[]`), positional or named.
// Java: com/google/devtools/build/lib/starlarkbuildapi/RunEnvironmentInfoApi.java:76 RunEnvironmentInfoApi.RunEnvironmentInfoApiProvider.constructor
pub const RUN_ENVIRONMENT_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "RunEnvironmentInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[
        SelfCallParam {
            name: "environment",
            positional: true,
            named: true,
            default: Some("{}"),
        },
        SelfCallParam {
            name: "inherited_environment",
            positional: true,
            named: true,
            default: Some("[]"),
        },
    ],
};

/// `MaterializedDepsInfoApi.Provider.materializedDepsInfo` (`selfCall`): `deps`, positional or
/// named, mandatory.
// Java: com/google/devtools/build/lib/starlarkbuildapi/MaterializedDepsInfoApi.java:49 MaterializedDepsInfoApi.Provider.materializedDepsInfo
pub const MATERIALIZED_DEPS_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "MaterializedDepsInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[SelfCallParam {
        name: "deps",
        positional: true,
        named: true,
        default: None,
    }],
};

/// `AnalysisTestResultInfoApi.AnalysisTestResultInfoProviderApi.testResultInfo` (`selfCall`):
/// `success` and `message`, positional or named, mandatory.
// Java: com/google/devtools/build/lib/starlarkbuildapi/test/AnalysisTestResultInfoApi.java:58 AnalysisTestResultInfoApi.AnalysisTestResultInfoProviderApi.testResultInfo
pub const ANALYSIS_TEST_RESULT_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "AnalysisTestResultInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[
        SelfCallParam {
            name: "success",
            positional: true,
            named: true,
            default: None,
        },
        SelfCallParam {
            name: "message",
            positional: true,
            named: true,
            default: None,
        },
    ],
};

/// `ExecutionInfoApi.ExecutionInfoApiProvider.constructor` (`selfCall`, name `ExecutionInfo`):
/// `requirements` (default `{}`) and `exec_group` (default `'test'`), positional or named.
// Java: com/google/devtools/build/lib/starlarkbuildapi/test/ExecutionInfoApi.java ExecutionInfoApi.ExecutionInfoApiProvider.constructor
pub const EXECUTION_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "ExecutionInfo",
    receiver: Some("Provider"),
    extra_keywords: None,
    params: &[
        SelfCallParam {
            name: "requirements",
            positional: true,
            named: true,
            default: Some("{}"),
        },
        SelfCallParam {
            name: "exec_group",
            positional: true,
            named: true,
            default: Some("'test'"),
        },
    ],
};

/// The shared state and behaviour of builtin provider values (Java `BuiltinProvider`).
#[derive(Debug, Clone, Copy)]
pub struct BuiltinProviderData {
    pub id: BuiltinProviderId,
    pub constructor: BuiltinConstructor,
    /// The `selfCall` method Java calls the provider by, when Java's `BuiltinFunction` processes
    /// its arguments (see [`SelfCallDeclaration`]); `None` for a provider whose call Blaze's
    /// constructor processes alone.
    // Java: net/starlark/java/eval/BuiltinFunction.java:309 BuiltinFunction.fastcall
    pub self_call: Option<SelfCallDeclaration>,
}

impl BuiltinProviderData {
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:44 BuiltinProvider.BuiltinProvider
    // PORT: skipped, a builtin provider has no location (`StarlarkValue::callable_location` is none, Location.BUILTIN): BuiltinProvider.getLocation
    // PORT: skipped, no provider of the Bazel binary implements it: BuiltinProvider.WithLegacyStarlarkName.getStarlarkName
    pub const fn new(
        name: &'static str,
        value_class: &'static str,
        constructor: BuiltinConstructor,
    ) -> Self {
        BuiltinProviderData {
            id: BuiltinProviderId { name, value_class },
            constructor,
            // A provider made here declares no selfCall; one whose Java class has a selfCall
            // method sets the field in its own literal.
            self_call: None,
        }
    }

    /// Java `BuiltinProvider.repr`: `<function NAME>`.
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:94 BuiltinProvider.repr
    pub fn fmt_repr(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO(adonovan): change to '<provider name>'.
        write!(f, "<function {}>", self.id.name)
    }

    pub fn invoke<'v>(
        &self,
        me: Value<'v>,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        match self.constructor {
            // PORT: invariant (class A). Java registers one provider object for loading and
            // analysis (StarlarkGlobalsImpl.java:101 getFixedBzlToplevels, TestingBootstrap.java:48,
            // and the testing, platform_common and config_common modules). The binary builds
            // every Starlark environment, @_builtins included (bazel_starlark_environment.rs:280
            // create_builtins_bzl_env takes the same fixed toplevels and registrations), from
            // blaze_rules bazel_environment.rs:22 bzl_toplevels_with_analysis, whose
            // analysis_bzl_overrides (:28) replace these eight providers (DefaultInfo,
            // OutputGroupInfo, RunEnvironmentInfo, MaterializedDepsInfo, AnalysisTestResultInfo,
            // TemplateVariableInfo, ExecutionInfo, FeatureFlagInfo) with blaze_analysis's and
            // blaze_rules' constructors (blaze_sky_top skyframe_executor.rs:582). Only
            // environments without those overrides reach this arm: test harnesses built with
            // RuleSetObjects::stand_ins and the dev binaries blaze-fetch-dev and blaze-query-dev.
            BuiltinConstructor::Unported(m) => unreachable!(
                "{m}: the loading-phase stand-in of a provider constructor; the binary's \
                 environments use the analysis constructor (blaze_rules analysis_bzl_overrides)"
            ),
            BuiltinConstructor::Native(f) => f(&self.id, me, args, eval),
            BuiltinConstructor::NotCallable => {
                let _ = (args, eval);
                Err(starlark::values::java_not_callable_error(me.get_type()))
            }
        }
    }

    /// Java `Starlark.getStarlarkCallable` accepts the provider (it has a `selfCall` method).
    pub fn java_is_callable(&self) -> bool {
        !matches!(self.constructor, BuiltinConstructor::NotCallable)
    }

    /// Java `BuiltinProvider.equals`: same provider class.
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:58 BuiltinProvider.equals
    pub fn equals(&self, other: Value) -> bool {
        builtin_provider_id(other).is_some_and(|o| o.value_class == self.id.value_class)
    }

    /// Java `BuiltinProvider.hashCode` (the class) and `checkHashable` (always hashable).
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:63 BuiltinProvider.hashCode
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:68 BuiltinProvider.checkHashable
    pub fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        self.id.value_class.hash(hasher);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:88 BuiltinProvider.getPrintableName
    // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:73 BuiltinProvider.isExported
    pub fn provide<'v>(&self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(self.id);
        demand.provide_value(ProviderInfo {
            printable_name: self.id.name.to_owned(),
            exported: true,
        });
        // Java's toString: BuiltinProvider has no toString, so Object.toString, whose hash is
        // BuiltinProvider.hashCode, getClass().hashCode(): the identity hash of the provider's
        // Class object, one value per provider class.
        // PORT: java-identity-hash. Java's value differs from JVM run to JVM run too (an identity
        // hash: probe-pa/p1a.txt and p1b.txt print other identity hashes differently in two
        // runs); the address of the provider's static name stands in for the Class's identity.
        // Java: com/google/devtools/build/lib/packages/BuiltinProvider.java:64 BuiltinProvider.hashCode
        let name = self.id.name;
        if let Some(class) = java_provider_class(name) {
            demand.provide_value(blaze_starlark::java_object::JavaToStringLazy(Box::new(
                move || {
                    blaze_util::java_class::object_to_string(
                        class,
                        blaze_util::java_class::identity_hash_code(name),
                    )
                },
            )));
        }
    }
}

/// The Java class of the builtin provider object named `name` (`getClass().getName()`: the
/// provider classes are nested or anonymous classes of the info classes), for the providers a .bzl
/// can name; `None` for the others (their toString stays unported).
// Oracle: ~/.cache/blaze/work/debugger-fix/probe-pa/p1e.txt (rows 42-50, 52-58 of
// debugger-fix/p1-survey.md); the same classes in config's types probe (types.tsv).
fn java_provider_class(name: &str) -> Option<&'static str> {
    Some(match name {
        "Actions" => "com.google.devtools.build.lib.analysis.ActionsProvider",
        "AnalysisFailureInfo" => {
            "com.google.devtools.build.lib.analysis.test.AnalysisFailureInfo$AnalysisFailureInfoProvider"
        }
        "AnalysisTestResultInfo" => {
            "com.google.devtools.build.lib.analysis.test.AnalysisTestResultInfo$TestResultInfoProvider"
        }
        "DefaultInfo" => "com.google.devtools.build.lib.analysis.DefaultInfo$DefaultInfoProvider",
        "InstrumentedFilesInfo" => {
            "com.google.devtools.build.lib.analysis.test.InstrumentedFilesInfo$InstrumentedFilesProvider"
        }
        "MaterializedDepsInfo" => {
            "com.google.devtools.build.lib.analysis.MaterializedDepsInfo$Provider"
        }
        "OutputGroupInfo" => {
            "com.google.devtools.build.lib.analysis.OutputGroupInfo$OutputGroupInfoProvider"
        }
        "PackageSpecificationInfo" => {
            "com.google.devtools.build.lib.analysis.PackageSpecificationProvider$1"
        }
        "RunEnvironmentInfo" => {
            "com.google.devtools.build.lib.analysis.RunEnvironmentInfo$RunEnvironmentInfoProvider"
        }
        "FeatureFlagInfo" => {
            "com.google.devtools.build.lib.rules.config.ConfigFeatureFlagProvider$Constructor"
        }
        "ConstraintSettingInfo" => {
            "com.google.devtools.build.lib.analysis.platform.ConstraintSettingInfo$1"
        }
        "ConstraintValueInfo" => {
            "com.google.devtools.build.lib.analysis.platform.ConstraintValueInfo$1"
        }
        "PlatformInfo" => "com.google.devtools.build.lib.analysis.platform.PlatformInfo$1",
        "TemplateVariableInfo" => {
            "com.google.devtools.build.lib.analysis.TemplateVariableInfo$Provider"
        }
        "ToolchainInfo" => "com.google.devtools.build.lib.analysis.platform.ToolchainInfo$Provider",
        "ExecutionInfo" => {
            "com.google.devtools.build.lib.analysis.test.ExecutionInfo$ExecutionInfoProvider"
        }
        _ => return None,
    })
}

/// Defines a Starlark value type for builtin providers whose Starlark type name is `$type_name`
/// (Java `Starlark.type` of the provider class: `Provider` for most, the API name for a few).
macro_rules! builtin_provider_type {
    ($(#[$meta:meta])* $name:ident, $type_name:tt) => {
        $(#[$meta])*
        #[derive(
            Debug,
            starlark::any::ProvidesStaticType,
            starlark::values::NoSerialize,
            allocative::Allocative
        )]
        pub struct $name {
            #[allocative(skip)]
            pub provider: $crate::starlark_defs::builtin_providers::BuiltinProviderData,
        }

        starlark::starlark_simple_value!($name);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.provider.fmt_repr(f)
            }
        }

        #[starlark::values::starlark_value(type = $type_name)]
        impl<'v> starlark::values::StarlarkValue<'v> for $name {
            fn invoke(
                &self,
                me: starlark::values::Value<'v>,
                args: &starlark::eval::Arguments<'v, '_>,
                eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
            ) -> starlark::Result<starlark::values::Value<'v>> {
                self.provider.invoke(me, args, eval)
            }

            fn name_for_call_stack(&self, _me: starlark::values::Value<'v>) -> String {
                self.provider.id.name.to_owned()
            }

            fn java_is_callable(&self) -> bool {
                self.provider.java_is_callable()
            }

            // starlark-rust patch 0096: Java's argument processing of the provider's selfCall.
            fn java_argument_processor(
                &self,
                _me: starlark::values::Value<'v>,
            ) -> Option<starlark::values::function::JavaArgumentProcessor<'v>> {
                self.provider
                    .self_call
                    .as_ref()
                    .map(|declaration| declaration.java_argument_processor())
            }

            fn equals(&self, other: starlark::values::Value<'v>) -> starlark::Result<bool> {
                Ok(self.provider.equals(other))
            }

            fn write_hash(
                &self,
                hasher: &mut starlark_map::StarlarkHasher,
            ) -> starlark::Result<()> {
                self.provider.write_hash(hasher)
            }

            fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
                self.provider.provide(demand)
            }
        }
    };
}
pub(crate) use builtin_provider_type;

builtin_provider_type!(
    /// A builtin provider whose Starlark type is `Provider` (Java `ProviderApi`).
    BuiltinProvider,
    "Provider"
);

builtin_provider_type!(
    /// `Actions` (Java `ActionsProvider`, whose type is its API name `Actions`).
    ActionsProvider,
    "Actions"
);

impl BuiltinProvider {
    pub const fn new(provider: BuiltinProviderData) -> Self {
        BuiltinProvider { provider }
    }
}

/// The builtin provider id of `v`, if `v` is a builtin provider (Java
/// `x instanceof BuiltinProvider`), including `struct` (Java `StructProvider.STRUCT`).
pub fn builtin_provider_id(v: Value) -> Option<BuiltinProviderId> {
    if let Some(id) = v.request_value::<BuiltinProviderId>() {
        return Some(id);
    }
    if v.downcast_ref::<StructProvider>().is_some() {
        return Some(STRUCT);
    }
    None
}

/// Java `BuiltinProvider.getKey` of `v`, if `v` is a builtin provider.
pub fn builtin_provider_key(v: Value) -> Option<ProviderKey> {
    builtin_provider_id(v).map(|id| id.key())
}

// -------------------------------------------------------------------------------------------
// Provider identities.

/// Java `StructProvider.STRUCT` (owned by blaze_starlark).
// Java: com/google/devtools/build/lib/packages/StructProvider.java:34 StructProvider.<init>
pub const STRUCT: BuiltinProviderId = BuiltinProviderId {
    name: "struct",
    value_class: "StarlarkInfo",
};

// Java: com/google/devtools/build/lib/analysis/DefaultInfo.java:196 DefaultInfo.DefaultInfoProvider.<init>
pub const DEFAULT_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "DefaultInfo",
    value_class: "DefaultInfo",
};

// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:571 OutputGroupInfo.OutputGroupInfoProvider.<init>
pub const OUTPUT_GROUP_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "OutputGroupInfo",
    value_class: "OutputGroupInfo",
};

// Java: com/google/devtools/build/lib/analysis/RunEnvironmentInfo.java:93 RunEnvironmentInfo.RunEnvironmentInfoProvider.<init>
pub const RUN_ENVIRONMENT_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "RunEnvironmentInfo",
    value_class: "RunEnvironmentInfo",
};

// Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:39 ActionsProvider.<init>
pub const ACTIONS: BuiltinProviderId = BuiltinProviderId {
    name: "Actions",
    value_class: "StructImpl",
};

// Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:62 MaterializedDepsInfo.Provider.<init>
pub const MATERIALIZED_DEPS_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "MaterializedDepsInfo",
    value_class: "MaterializedDepsInfo",
};

// Java: com/google/devtools/build/lib/analysis/PackageSpecificationProvider.java:42 PackageSpecificationProvider.PROVIDER
pub const PACKAGE_SPECIFICATION_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "PackageSpecificationInfo",
    value_class: "PackageSpecificationProvider",
};

// Java: com/google/devtools/build/lib/analysis/test/InstrumentedFilesInfo.java:146 InstrumentedFilesInfo.InstrumentedFilesProvider.<init>
pub const INSTRUMENTED_FILES_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "InstrumentedFilesInfo",
    value_class: "InstrumentedFilesInfo",
};

// Java: com/google/devtools/build/lib/analysis/test/AnalysisFailureInfo.java:84 AnalysisFailureInfo.AnalysisFailureInfoProvider.<init>
pub const ANALYSIS_FAILURE_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "AnalysisFailureInfo",
    value_class: "AnalysisFailureInfo",
};

// Java: com/google/devtools/build/lib/analysis/test/AnalysisTestResultInfo.java:60 AnalysisTestResultInfo.TestResultInfoProvider.<init>
pub const ANALYSIS_TEST_RESULT_INFO: BuiltinProviderId = BuiltinProviderId {
    name: "AnalysisTestResultInfo",
    value_class: "AnalysisTestResultInfo",
};

// -------------------------------------------------------------------------------------------
// Provider values.

/// Java `DefaultInfo.PROVIDER`.
// Java: com/google/devtools/build/lib/analysis/DefaultInfo.java:34 DefaultInfo.PROVIDER
pub const fn default_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: DEFAULT_INFO,
        // PORT: needs Runfiles/Artifact (analysis).
        constructor: BuiltinConstructor::Unported("DefaultInfo.DefaultInfoProvider.constructor"),
        self_call: Some(DEFAULT_INFO_SELF_CALL),
    })
}

/// `OutputGroupInfoApi.OutputGroupInfoApiProvider.constructor`'s `@StarlarkMethod`: only
/// `**kwargs`, so a positional argument is "OutputGroupInfo() got unexpected positional argument".
// Java: com/google/devtools/build/lib/starlarkbuildapi/OutputGroupInfoApi.java:41 OutputGroupInfoApi.OutputGroupInfoApiProvider.constructor
pub const OUTPUT_GROUP_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "OutputGroupInfo",
    receiver: Some("Provider"),
    extra_keywords: Some("kwargs"),
    params: &[],
};

/// `ToolchainInfoApi.Provider.toolchainInfo`'s `@StarlarkMethod`: only `**kwargs`.
// Java: com/google/devtools/build/lib/starlarkbuildapi/platform/ToolchainInfoApi.java:43 ToolchainInfoApi.Provider.toolchainInfo
pub const TOOLCHAIN_INFO_SELF_CALL: SelfCallDeclaration = SelfCallDeclaration {
    name: "ToolchainInfo",
    receiver: Some("Provider"),
    extra_keywords: Some("kwargs"),
    params: &[],
};

/// Java `OutputGroupInfo.STARLARK_CONSTRUCTOR`.
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:79 OutputGroupInfo.STARLARK_CONSTRUCTOR
pub const fn output_group_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: OUTPUT_GROUP_INFO,
        constructor: BuiltinConstructor::Unported(
            "OutputGroupInfo.OutputGroupInfoProvider.constructor",
        ),
        self_call: Some(OUTPUT_GROUP_INFO_SELF_CALL),
    })
}

/// Java `RunEnvironmentInfo.PROVIDER`.
// Java: com/google/devtools/build/lib/analysis/RunEnvironmentInfo.java:39 RunEnvironmentInfo.PROVIDER
pub const fn run_environment_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: RUN_ENVIRONMENT_INFO,
        constructor: BuiltinConstructor::Unported(
            "RunEnvironmentInfo.RunEnvironmentInfoProvider.constructor",
        ),
        self_call: Some(RUN_ENVIRONMENT_INFO_SELF_CALL),
    })
}

/// Java `ActionsProvider.INSTANCE`.
// Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:36 ActionsProvider.INSTANCE
pub const fn actions_provider() -> ActionsProvider {
    ActionsProvider {
        // Java ActionsProvider has no selfCall method: calling it fails in the interpreter.
        provider: BuiltinProviderData {
            id: ACTIONS,
            constructor: BuiltinConstructor::NotCallable,
            // Not callable from Starlark: no selfCall to declare.
            self_call: None,
        },
    }
}

/// Java `MaterializedDepsInfo.PROVIDER`.
// Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:31 MaterializedDepsInfo.PROVIDER
pub const fn materialized_deps_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: MATERIALIZED_DEPS_INFO,
        constructor: BuiltinConstructor::Unported("MaterializedDepsInfo.Provider.constructor"),
        self_call: Some(MATERIALIZED_DEPS_INFO_SELF_CALL),
    })
}

/// Java `PackageSpecificationProvider.PROVIDER`.
// Java: com/google/devtools/build/lib/analysis/PackageSpecificationProvider.java:42 PackageSpecificationProvider.PROVIDER
pub const fn package_specification_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: PACKAGE_SPECIFICATION_INFO,
        // Java: an anonymous BuiltinProvider without selfCall.
        constructor: BuiltinConstructor::NotCallable,
        // Not callable from Starlark: no selfCall to declare.
        self_call: None,
    })
}

/// Java `InstrumentedFilesInfo.STARLARK_CONSTRUCTOR`.
// Java: com/google/devtools/build/lib/analysis/test/InstrumentedFilesInfo.java:33 InstrumentedFilesInfo.STARLARK_CONSTRUCTOR
pub const fn instrumented_files_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: INSTRUMENTED_FILES_INFO,
        // Java: InstrumentedFilesProvider has no selfCall method.
        constructor: BuiltinConstructor::NotCallable,
        // Not callable from Starlark: no selfCall to declare.
        self_call: None,
    })
}

/// Java `AnalysisFailureInfo.STARLARK_CONSTRUCTOR`.
// Java: com/google/devtools/build/lib/analysis/test/AnalysisFailureInfo.java:31 AnalysisFailureInfo.STARLARK_CONSTRUCTOR
pub const fn analysis_failure_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: ANALYSIS_FAILURE_INFO,
        // Java: AnalysisFailureInfoProvider (a BuiltinProvider, AnalysisFailureInfo.java:80) has no
        // selfCall method: calling it fails in the interpreter, as for any provider that is not
        // callable.
        // Java: com/google/devtools/build/lib/analysis/test/AnalysisFailureInfo.java:80 AnalysisFailureInfo.AnalysisFailureInfoProvider
        constructor: BuiltinConstructor::NotCallable,
        // Not callable from Starlark: no selfCall to declare.
        self_call: None,
    })
}

/// Java `AnalysisTestResultInfo.STARLARK_CONSTRUCTOR`.
// Java: com/google/devtools/build/lib/analysis/test/AnalysisTestResultInfo.java:28 AnalysisTestResultInfo.STARLARK_CONSTRUCTOR
pub const fn analysis_test_result_info() -> BuiltinProvider {
    BuiltinProvider::new(BuiltinProviderData {
        id: ANALYSIS_TEST_RESULT_INFO,
        constructor: BuiltinConstructor::Unported(
            "AnalysisTestResultInfo.TestResultInfoProvider.testResultInfo",
        ),
        self_call: Some(ANALYSIS_TEST_RESULT_INFO_SELF_CALL),
    })
}

// -------------------------------------------------------------------------------------------
// CcRules removed symbols.

/// The symbols `CcRules` registers with `BaseRuleClasses.createEmptySymbol(name, bzlLoadLabel)`
/// (name, load label), in registration order. They are never accessible: referencing one fails
/// at resolution with [`create_empty_symbol_error`].
///
/// PORT: Java registers them as `GuardedValue`s in the predeclared environment; the environment
/// composer (agent D, `builtins::env::Guard::Removed`) owns that mechanism, so they are not
/// registered by [`register_builtin_providers`].
// Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:42 CcRules.init
pub const CC_RULES_EMPTY_SYMBOLS: &[(&str, &str)] = &[
    ("CcInfo", "@rules_cc//cc/common:cc_info.bzl"),
    (
        "DebugPackageInfo",
        "@rules_cc//cc/common:debug_package_info.bzl",
    ),
    (
        "CcSharedLibraryInfo",
        "@rules_cc//cc/common:cc_shared_library_info.bzl",
    ),
    (
        "CcSharedLibraryHintInfo",
        "@rules_cc//cc/common:cc_shared_library_hint_info.bzl",
    ),
];

/// Java `createEmptySymbol(...).getErrorFromAttemptingAccess(name)`.
// Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:506 BaseRuleClasses.createEmptySymbol
pub fn create_empty_symbol_error(name: &str, bzl_load_label: &str) -> String {
    format!(
        "The {name} symbol has been removed, add the following to your BUILD/bzl file:\n\nload(\"{bzl_load_label}\", \"{name}\")\n"
    )
}

// -------------------------------------------------------------------------------------------
// proto_common_do_not_use

/// `proto_common_do_not_use` (Java `BazelProtoCommon.INSTANCE`, type `proto_common`).
#[derive(Debug, ProvidesStaticType, NoSerialize, allocative::Allocative)]
pub struct BazelProtoCommon;

starlark_simple_value!(BazelProtoCommon);

impl fmt::Display for BazelProtoCommon {
    // Java: StarlarkValue.repr default (BazelProtoCommon has no repr).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<unknown object com.google.devtools.build.lib.rules.proto.BazelProtoCommon>"
        )
    }
}

// Java: com/google/devtools/build/lib/rules/proto/BazelProtoCommon.java:31 BazelProtoCommon
#[starlark_value(type = "proto_common")]
impl<'v> StarlarkValue<'v> for BazelProtoCommon {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("proto_common", bazel_proto_common_methods);
        Some(RES.methods())
    }

    fn write_hash(&self, _hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        // Java: StarlarkValue.checkHashable (isImmutable is false).
        Err(errorf("unhashable type: 'proto_common'"))
    }
}

/// Java `BuiltinRestriction.failIfCalledOutsideAllowlist(thread, ImmutableSet.of())`.
// PORT: move to packages/BuiltinRestriction when it is ported.
// Java: com/google/devtools/build/lib/packages/BuiltinRestriction.java:168 BuiltinRestriction.failIfCalledOutsideAllowlist
fn fail_if_called_outside_empty_allowlist(eval: &Evaluator) -> starlark::Result<()> {
    // Java: BazelModuleContext.ofInnermostBzlOrThrow (NullPointerException when absent).
    let module_context = BazelModuleContext::of_innermost_bzl(eval)
        .expect("NullPointerException: no BazelModuleContext for the innermost .bzl");
    let label = &module_context.label;
    // Java: BuiltinRestriction.isNotAllowed with an empty allowlist.
    if label.get_repository() == &*blaze_cmdline::repository_name::BUILTINS {
        return Ok(());
    }
    Err(errorf(format!(
        "file '{}' cannot use private API",
        label.get_canonical_form()
    )))
}

/// Java `ProtoConstants.EXTERNAL_PROTO_INFO_KEYS` labels.
// Java: com/google/devtools/build/lib/rules/proto/ProtoConstants.java:27 ProtoConstants.EXTERNAL_PROTO_INFO_KEYS
const EXTERNAL_PROTO_INFO_LABELS: [&str; 3] = [
    // WORKSPACE
    "@com_google_protobuf//bazel/private:proto_info.bzl",
    // tests
    "@com_google_protobuf+//bazel/private:proto_info.bzl",
    // bzlmod
    "@@protobuf+//bazel/private:proto_info.bzl",
];

#[starlark_module]
fn bazel_proto_common_methods(builder: &mut MethodsBuilder) {
    // Java: com/google/devtools/build/lib/rules/proto/BazelProtoCommon.java:45 BazelProtoCommon.getDefineProtoToolchains
    fn incompatible_enable_proto_toolchain_resolution<'v>(
        this: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<bool> {
        let _ = this;
        fail_if_called_outside_empty_allowlist(eval)?;
        let cx = ThreadContext::get(eval)?;
        Ok(cx.semantics.incompatible_enable_proto_toolchain_resolution)
    }

    // Java: com/google/devtools/build/lib/rules/proto/BazelProtoCommon.java:53 BazelProtoCommon.getExternalProtoInfos
    fn external_proto_infos<'v>(
        this: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let _ = this;
        fail_if_called_outside_empty_allowlist(eval)?;
        // Java: a static immutable list of exported providers. The frozen heap makes the list
        // immutable.
        let heap = eval.frozen_heap();
        let providers: Vec<FrozenValue> = EXTERNAL_PROTO_INFO_LABELS
            .iter()
            .map(|l| {
                let provider: StarlarkProviderGen<FrozenValue> = StarlarkProviderBuilder::new(
                    Location::builtin(),
                )
                .build_exported(ProviderKey::Starlark {
                    extension_label: Label::parse_canonical_unchecked(l),
                    exported_name: "ProtoInfo".to_owned(),
                });
                heap.alloc(provider)
            })
            .collect();
        Ok(heap.alloc(AllocList(providers)).to_value())
    }
}

// -------------------------------------------------------------------------------------------
// Registration

/// The providers of `StarlarkGlobalsImpl.getFixedBzlToplevels`: `OutputGroupInfo`, `Actions`,
/// `DefaultInfo`, `RunEnvironmentInfo`, `MaterializedDepsInfo` (`struct` is blaze_starlark's).
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkGlobalsImpl.java:101 StarlarkGlobalsImpl.getFixedBzlToplevels
#[starlark_module]
pub fn register_fixed_bzl_providers(builder: &mut GlobalsBuilder) {
    const OutputGroupInfo: BuiltinProvider = output_group_info();
    const Actions: ActionsProvider = actions_provider();
    const DefaultInfo: BuiltinProvider = default_info();
    const RunEnvironmentInfo: BuiltinProvider = run_environment_info();
    const MaterializedDepsInfo: BuiltinProvider = materialized_deps_info();
}

/// The providers of `TestingBootstrap`: `InstrumentedFilesInfo`, `AnalysisFailureInfo`,
/// `AnalysisTestResultInfo` (`testing` and `coverage_common` are in `testing.rs`).
// Java: com/google/devtools/build/lib/starlarkbuildapi/test/TestingBootstrap.java:48 TestingBootstrap.addBindingsToBuilder
#[starlark_module]
pub fn register_testing_providers(builder: &mut GlobalsBuilder) {
    const InstrumentedFilesInfo: BuiltinProvider = instrumented_files_info();
    const AnalysisFailureInfo: BuiltinProvider = analysis_failure_info();
    const AnalysisTestResultInfo: BuiltinProvider = analysis_test_result_info();
}

/// `PROTO_RULES`: `proto_common_do_not_use`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:258 BazelRuleClassProvider.PROTO_RULES
#[starlark_module]
pub fn register_proto_rules(builder: &mut GlobalsBuilder) {
    const proto_common_do_not_use: BazelProtoCommon = BazelProtoCommon;
}

/// `PACKAGING_RULES`: `PackageSpecificationInfo`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:323 BazelRuleClassProvider.PACKAGING_RULES
#[starlark_module]
pub fn register_packaging_rules(builder: &mut GlobalsBuilder) {
    const PackageSpecificationInfo: BuiltinProvider = package_specification_info();
}

/// Every builtin provider/object of this file: [`register_fixed_bzl_providers`],
/// [`register_testing_providers`], [`register_proto_rules`], [`register_packaging_rules`].
/// The CcRules removed symbols are not registered (see [`CC_RULES_EMPTY_SYMBOLS`]).
pub fn register_builtin_providers(builder: &mut GlobalsBuilder) {
    register_fixed_bzl_providers(builder);
    register_testing_providers(builder);
    register_proto_rules(builder);
    register_packaging_rules(builder);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starlark_defs::provider::test_support::exec_bzl;
    use crate::starlark_defs::provider::test_support::string_global;

    #[test]
    fn builtin_provider_type_repr_and_equality() {
        // Expected values recorded from the oracle (Bazel 9.3.2).
        let m = exec_bzl(
            "builtin_providers_test_1.bzl",
            r#"
def _p(x):
    return "%s|%s" % (type(x), repr(x))
result = ",".join([
    _p(DefaultInfo), _p(OutputGroupInfo), _p(RunEnvironmentInfo), _p(Actions),
    _p(MaterializedDepsInfo), _p(PackageSpecificationInfo), _p(InstrumentedFilesInfo),
    _p(AnalysisFailureInfo), _p(AnalysisTestResultInfo),
    str(DefaultInfo == DefaultInfo), str(DefaultInfo == OutputGroupInfo),
    str({DefaultInfo: 1}[DefaultInfo]),
])
"#,
        )
        .unwrap();
        assert_eq!(
            string_global(&m, "result"),
            "Provider|<function DefaultInfo>,Provider|<function OutputGroupInfo>,\
             Provider|<function RunEnvironmentInfo>,Actions|<function Actions>,\
             Provider|<function MaterializedDepsInfo>,\
             Provider|<function PackageSpecificationInfo>,\
             Provider|<function InstrumentedFilesInfo>,Provider|<function AnalysisFailureInfo>,\
             Provider|<function AnalysisTestResultInfo>,True,False,1"
        );
    }

    #[test]
    fn builtin_provider_keys() {
        assert_eq!(
            DEFAULT_INFO.key(),
            ProviderKey::Builtin {
                name: "DefaultInfo".to_owned(),
                provider_class: "DefaultInfo".to_owned()
            }
        );
        assert_eq!(DEFAULT_INFO.key().to_string(), "DefaultInfo");
        assert_ne!(ACTIONS.key(), STRUCT.key());
    }

    #[test]
    fn create_empty_symbol_error_text() {
        assert_eq!(
            create_empty_symbol_error("CcInfo", "@rules_cc//cc/common:cc_info.bzl"),
            "The CcInfo symbol has been removed, add the following to your BUILD/bzl file:\n\n\
             load(\"@rules_cc//cc/common:cc_info.bzl\", \"CcInfo\")\n"
        );
    }
}
