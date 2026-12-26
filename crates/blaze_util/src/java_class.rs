//! `getClass().getName()` of the Java objects behind Starlark values: one table for every crate
//! that prints a Java class name of a Starlark value (`Object.toString`, a `ClassCastException`
//! message, `Class.toString`), and Java's `Object.toString` with its identity-hash stand-in.
//!
//! Data only. Each row names its Starlark type (`type(x)` as Blaze gives it) and the variant that
//! tells two classes of one type apart; the comment above it is the `// Java:` line of the class,
//! with the oracle record that showed the name where the name is not plain from the source (a
//! nested or anonymous class). Callers map their own value enums to `(type, variant)`.

/// What tells apart two Java classes of one Starlark type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The type has one class.
    Any,
    /// `StarlarkInt.Int32`: an int that fits 32 bits.
    Int32,
    /// `StarlarkInt.Int64`: an int that fits 64 bits but not 32.
    Int64,
    /// `StarlarkInt.Big`: an int beyond 64 bits.
    Big,
    /// `SingletonTuple`: a tuple of one element.
    Len1,
    /// `RegularTuple`: a tuple of zero or of two or more elements.
    LenOther,
    /// A mutable list (`MutableStarlarkList`).
    Mutable,
    /// An immutable list (`ImmutableStarlarkList`).
    Immutable,
    /// A provider instance with a schema (`StarlarkInfoWithSchema`).
    Schema,
    /// A struct or provider instance without a schema (`StarlarkInfoNoSchema`).
    NoSchema,
    /// A struct with a custom unknown-field message (`StarlarkInfoWithMessage`).
    WithMessage,
    /// `Artifact.SourceArtifact`: a source file.
    SourceArtifact,
    /// `Artifact.DerivedArtifact` itself: an output file of none of the three kinds below.
    DerivedArtifact,
    /// `Artifact.SpecialArtifact`: a tree artifact, a fileset, a runfiles tree or an unresolved
    /// symlink.
    SpecialArtifact,
    /// `Artifact.TreeFileArtifact`: a file inside a tree artifact.
    TreeFileArtifact,
    /// `Artifact.ArchivedTreeArtifact`: the archive of a tree artifact.
    ArchivedTreeArtifact,
}

/// One row: Starlark `type(x)` plus the variant, and `getClass().getName()`.
///
/// A value whose `type()` does not tell its class has a fixed pseudo-key in angle brackets
/// instead: `"<provider instance>"` (its `type()` is the provider's name) and `"<def>"` (a
/// function made by `def` or `lambda`; starlark-rust gives the type `function` to other values
/// too).
#[derive(Debug)]
pub struct Row {
    pub starlark_type: &'static str,
    pub variant: Variant,
    pub class: &'static str,
}

/// The rows.
pub const ROWS: &[Row] = &[
    // Java: net/starlark/java/eval/NoneType.java:28 NoneType
    Row {
        starlark_type: "NoneType",
        variant: Variant::Any,
        class: "net.starlark.java.eval.NoneType",
    },
    // A Starlark bool is a java.lang.Boolean.
    Row {
        starlark_type: "bool",
        variant: Variant::Any,
        class: "java.lang.Boolean",
    },
    // StarlarkInt.of(long): an Int32 when the value fits an int, else an Int64 (StarlarkInt.java:69).
    // Java: net/starlark/java/eval/StarlarkInt.java:172 StarlarkInt.Int32
    Row {
        starlark_type: "int",
        variant: Variant::Int32,
        class: "net.starlark.java.eval.StarlarkInt$Int32",
    },
    // Java: net/starlark/java/eval/StarlarkInt.java:227 StarlarkInt.Int64
    Row {
        starlark_type: "int",
        variant: Variant::Int64,
        class: "net.starlark.java.eval.StarlarkInt$Int64",
    },
    // Java: net/starlark/java/eval/StarlarkInt.java:277 StarlarkInt.Big
    Row {
        starlark_type: "int",
        variant: Variant::Big,
        class: "net.starlark.java.eval.StarlarkInt$Big",
    },
    // Java: net/starlark/java/eval/StarlarkFloat.java:28 StarlarkFloat
    Row {
        starlark_type: "float",
        variant: Variant::Any,
        class: "net.starlark.java.eval.StarlarkFloat",
    },
    // Tuple.wrap: a SingletonTuple for one element, else a RegularTuple.
    // Java: net/starlark/java/eval/Tuple.java:58 Tuple.wrap
    Row {
        starlark_type: "tuple",
        variant: Variant::Len1,
        class: "net.starlark.java.eval.SingletonTuple",
    },
    // Java: net/starlark/java/eval/Tuple.java:58 Tuple.wrap
    Row {
        starlark_type: "tuple",
        variant: Variant::LenOther,
        class: "net.starlark.java.eval.RegularTuple",
    },
    // A built-in function or a bound method (`"a".upper`).
    // Java: net/starlark/java/eval/BuiltinFunction.java:41 BuiltinFunction
    Row {
        starlark_type: "builtin_function_or_method",
        variant: Variant::Any,
        class: "net.starlark.java.eval.BuiltinFunction",
    },
    // Oracle: ~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileGlobals.java:549 ModuleFileGlobals.ModuleExtensionProxy
    Row {
        starlark_type: "module_extension_proxy",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$ModuleExtensionProxy",
    },
    // Oracle: ~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileGlobals.java:579 ModuleFileGlobals.ModuleExtensionProxy.TagCallable
    Row {
        starlark_type: "TagCallable",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$ModuleExtensionProxy$TagCallable",
    },
    // Oracle: ~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileGlobals.java:833 ModuleFileGlobals.RepoRuleProxy
    Row {
        starlark_type: "repo_rule_proxy",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$RepoRuleProxy",
    },
    // The `attr` module. Oracle: ~/.cache/blaze/work/debugger-fix/probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttrModule.java:91 StarlarkAttrModule
    Row {
        starlark_type: "attr",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule",
    },
    // An attribute descriptor (`attr.string()`). Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttrModule.java:1192 StarlarkAttrModule.Descriptor
    Row {
        starlark_type: "Attribute",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule$Descriptor",
    },
    // The `json` module. Oracle: probe-pa/p1a.txt.
    // Java: net/starlark/java/lib/json/Json.java:58 Json
    Row {
        starlark_type: "json",
        variant: Variant::Any,
        class: "net.starlark.java.lib.json.Json",
    },
    // The `config` module. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkConfig.java:34 StarlarkConfig
    Row {
        starlark_type: "config",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkConfig",
    },
    // The `config_common` module. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/rules/config/ConfigStarlarkCommon.java:30 ConfigStarlarkCommon
    Row {
        starlark_type: "config_common",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.rules.config.ConfigStarlarkCommon",
    },
    // The `platform_common` module. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/rules/platform/PlatformCommon.java:26 PlatformCommon
    Row {
        starlark_type: "platform_common",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.rules.platform.PlatformCommon",
    },
    // `config.int(flag = True)` and the other build setting descriptors. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/packages/BuildSetting.java:26 BuildSetting
    Row {
        starlark_type: "BuildSetting",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.BuildSetting",
    },
    // No row for `transition`: five classes share the type (RegularTransition,
    // AnalysisTestTransition, NoConfigTransition$Factory, NoTransition$Factory,
    // ConfigFeatureFlagTransitionFactory; ~/.cache/blaze/work/config-cluster/types-probe/types.tsv),
    // so its rows wait for the ruling on the ambiguous types.
    // `aspect(...)`. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/packages/StarlarkDefinedAspect.java:49 StarlarkDefinedAspect
    Row {
        starlark_type: "Aspect",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.StarlarkDefinedAspect",
    },
    // `subrule(...)`. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkSubrule.java:74 StarlarkSubrule
    Row {
        starlark_type: "Subrule",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkSubrule",
    },
    // `repository_rule(...)`. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryModule.java:118 StarlarkRepositoryModule.StarlarkRepoRule
    Row {
        starlark_type: "repository_rule",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.repository.starlark.StarlarkRepositoryModule$StarlarkRepoRule",
    },
    // The `testing` module. Oracle: probe-pa/p1a.txt.
    // Java: com/google/devtools/build/lib/rules/test/StarlarkTestingModule.java:41 StarlarkTestingModule
    Row {
        starlark_type: "testing",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.rules.test.StarlarkTestingModule",
    },
    // Rows for Starlark transition values; each row names its oracle record.
    // Oracle: ~/.cache/blaze/work/config-cluster/cce-oracle.err.
    // A Starlark string is a java.lang.String.
    Row {
        starlark_type: "string",
        variant: Variant::Any,
        class: "java.lang.String",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt4-oracle-labelkey.err.
    // Java: com/google/devtools/build/lib/cmdline/Label.java:89 Label
    Row {
        starlark_type: "Label",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.cmdline.Label",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt2-list.err.
    // Java: net/starlark/java/eval/MutableStarlarkList.java:24 MutableStarlarkList
    Row {
        starlark_type: "list",
        variant: Variant::Mutable,
        class: "net.starlark.java.eval.MutableStarlarkList",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt4-oracle-dictval.err; Dict.ImmutableKeyTrackingDict is only ctx.var (a rule's context), which no transition sees.
    // Java: net/starlark/java/eval/Dict.java:109 Dict
    Row {
        starlark_type: "dict",
        variant: Variant::Any,
        class: "net.starlark.java.eval.Dict",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt4-oracle-setval.err.
    // Java: net/starlark/java/eval/StarlarkSet.java:152 StarlarkSet
    Row {
        starlark_type: "set",
        variant: Variant::Any,
        class: "net.starlark.java.eval.StarlarkSet",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt4-oracle-rangeval.err, ~/.cache/blaze/work/config-cluster/types-probe/types.tsv range.
    // Java: net/starlark/java/eval/RangeList.java:54 RangeList
    Row {
        starlark_type: "range",
        variant: Variant::Any,
        class: "net.starlark.java.eval.RangeList",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/mt4-oracle-depsetval.err, ~/.cache/blaze/work/config-cluster/types-probe/types.tsv depset.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:114 Depset
    Row {
        starlark_type: "depset",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.collect.nestedset.Depset",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv select.
    // Java: com/google/devtools/build/lib/packages/SelectorList.java:82 SelectorList
    Row {
        starlark_type: "select",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.SelectorList",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv analysis_test_result_info.
    // Java: com/google/devtools/build/lib/analysis/test/AnalysisTestResultInfo.java:25 AnalysisTestResultInfo
    Row {
        starlark_type: "AnalysisTestResultInfo",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.test.AnalysisTestResultInfo",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv config_exec.
    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:51 ExecutionTransitionFactory
    Row {
        starlark_type: "ExecTransitionFactory",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.config.ExecutionTransitionFactory",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv execution_info.
    // Java: com/google/devtools/build/lib/analysis/test/ExecutionInfo.java:32 ExecutionInfo
    Row {
        starlark_type: "ExecutionInfo",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.test.ExecutionInfo",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv configuration_field.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkLateBoundDefault.java:50 StarlarkLateBoundDefault
    Row {
        starlark_type: "LateBoundDefault",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkLateBoundDefault",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv provider_init_raw_ctor.
    // Java: com/google/devtools/build/lib/packages/StarlarkProvider.java:362 StarlarkProvider.RawConstructor
    Row {
        starlark_type: "RawConstructor",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.StarlarkProvider$RawConstructor",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv run_environment_info, test_environment.
    // Java: com/google/devtools/build/lib/analysis/RunEnvironmentInfo.java:36 RunEnvironmentInfo
    Row {
        starlark_type: "RunEnvironmentInfo",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.RunEnvironmentInfo",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv template_variable_info.
    // Java: com/google/devtools/build/lib/analysis/TemplateVariableInfo.java:31 TemplateVariableInfo
    Row {
        starlark_type: "TemplateVariableInfo",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.TemplateVariableInfo",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv toolchain_info.
    // Java: com/google/devtools/build/lib/analysis/platform/ToolchainInfo.java:98 ToolchainInfo
    Row {
        starlark_type: "ToolchainInfo",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.platform.ToolchainInfo",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv android_common.
    // Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:51 AndroidStarlarkCommon
    Row {
        starlark_type: "android_common",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.rules.android.AndroidStarlarkCommon",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv coverage_common.
    // Java: com/google/devtools/build/lib/analysis/test/CoverageCommon.java:38 CoverageCommon
    Row {
        starlark_type: "coverage_common",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.test.CoverageCommon",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv exec_group.
    // Java: com/google/devtools/build/lib/packages/DeclaredExecGroup.java:43 DeclaredExecGroup
    Row {
        starlark_type: "exec_group",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.DeclaredExecGroup",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv macro.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleClassFunctions.java:1542 StarlarkRuleClassFunctions.MacroFunction
    Row {
        starlark_type: "macro",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.starlark.StarlarkRuleClassFunctions$MacroFunction",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv tag_class.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/TagClass.java:28 TagClass
    Row {
        starlark_type: "tag_class",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.bzlmod.TagClass",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv toolchain_type.
    // Java: com/google/devtools/build/lib/analysis/config/ToolchainTypeRequirement.java:35 ToolchainTypeRequirement
    Row {
        starlark_type: "toolchain_type",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.config.ToolchainTypeRequirement",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv Actions.
    // Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:32 ActionsProvider
    Row {
        starlark_type: "Actions",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.analysis.ActionsProvider",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv module_extension.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtension.java:37 ModuleExtension
    Row {
        starlark_type: "ModuleExtension",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.bazel.bzlmod.ModuleExtension",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv proto.
    // Java: com/google/devtools/build/lib/packages/Proto.java:41 Proto
    Row {
        starlark_type: "proto",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.packages.Proto",
    },
    // Oracle: ~/.cache/blaze/work/debugger-fix/r2-class-names/summary.tsv lambda, def_control.
    // Java: net/starlark/java/eval/StarlarkFunction.java:36 StarlarkFunction
    Row {
        starlark_type: "<def>",
        variant: Variant::Any,
        class: "net.starlark.java.eval.StarlarkFunction",
    },
    // `struct(...)` is StarlarkInfo.create (StructProvider.java:39), a schemaless instance.
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/step3.tsv struct.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:36 StarlarkInfoNoSchema
    Row {
        starlark_type: "struct",
        variant: Variant::NoSchema,
        class: "com.google.devtools.build.lib.packages.StarlarkInfoNoSchema",
    },
    // Made only by StructProvider.create (StructProvider.java:51), so its type is `struct`.
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/types.tsv native.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:31 StarlarkInfoWithMessage
    Row {
        starlark_type: "struct",
        variant: Variant::WithMessage,
        class: "com.google.devtools.build.lib.packages.StarlarkInfoWithMessage",
    },
    // A provider with a schema makes this class, one without makes the next
    // (StarlarkProvider.java:260-263).
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/step3.tsv info_schema.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoWithSchema.java:42 StarlarkInfoWithSchema
    Row {
        starlark_type: "<provider instance>",
        variant: Variant::Schema,
        class: "com.google.devtools.build.lib.packages.StarlarkInfoWithSchema",
    },
    // Oracle: ~/.cache/blaze/work/config-cluster/types-probe/step3.tsv info_noschema.
    // Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:36 StarlarkInfoNoSchema
    Row {
        starlark_type: "<provider instance>",
        variant: Variant::NoSchema,
        class: "com.google.devtools.build.lib.packages.StarlarkInfoNoSchema",
    },
    // The five artifact classes. A member class's binary name joins it to its outer class with
    // `$`: record ~/.cache/blaze/work/debugger-fix/r1-class-cast-v2/record.txt (sha256 2c0fefdd…),
    // case cast-member-to-app, and the two Artifact members of its cases cast-string-to-derived
    // and cast-string-to-special.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:754 Artifact.SourceArtifact
    Row {
        starlark_type: "File",
        variant: Variant::SourceArtifact,
        class: "com.google.devtools.build.lib.actions.Artifact$SourceArtifact",
    },
    // Record 2c0fefdd, case cast-string-to-derived.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:218 Artifact.DerivedArtifact
    Row {
        starlark_type: "File",
        variant: Variant::DerivedArtifact,
        class: "com.google.devtools.build.lib.actions.Artifact$DerivedArtifact",
    },
    // Record 2c0fefdd, case cast-string-to-special.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:840 Artifact.SpecialArtifact
    Row {
        starlark_type: "File",
        variant: Variant::SpecialArtifact,
        class: "com.google.devtools.build.lib.actions.Artifact$SpecialArtifact",
    },
    // `$` form: record 2c0fefdd, case cast-member-to-app.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:1056 Artifact.TreeFileArtifact
    Row {
        starlark_type: "File",
        variant: Variant::TreeFileArtifact,
        class: "com.google.devtools.build.lib.actions.Artifact$TreeFileArtifact",
    },
    // `$` form: record 2c0fefdd, case cast-member-to-app.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:933 Artifact.ArchivedTreeArtifact
    Row {
        starlark_type: "File",
        variant: Variant::ArchivedTreeArtifact,
        class: "com.google.devtools.build.lib.actions.Artifact$ArchivedTreeArtifact",
    },
    // A final top-level class.
    // Java: com/google/devtools/build/lib/actions/ArtifactRoot.java:93 ArtifactRoot
    Row {
        starlark_type: "root",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.actions.ArtifactRoot",
    },
    // A member of the interface PathMapper; `$` form: record 2c0fefdd, case cast-member-to-app.
    // Java: com/google/devtools/build/lib/actions/PathMapper.java:229 PathMapper.MappedArtifactRoot
    Row {
        starlark_type: "mapped_root",
        variant: Variant::Any,
        class: "com.google.devtools.build.lib.actions.PathMapper$MappedArtifactRoot",
    },
];

/// The class of a value of Starlark type `starlark_type` and `variant`; `None` when no row
/// matches.
// PORT: no Java counterpart (a lookup in the table above; Java asks the object for its class).
pub fn binary_name(starlark_type: &str, variant: Variant) -> Option<&'static str> {
    ROWS.iter()
        .find(|row| row.starlark_type == starlark_type && row.variant == variant)
        .map(|row| row.class)
}

/// The message of the JVM's `ClassCastException` for casting an object of class `from` to class
/// `to`: the two classes' modules and loaders follow (`java.*` classes are in `java.base` of the
/// bootstrap loader; Bazel's and Starlark's classes are in the unnamed module of the app loader).
/// Oracle texts: `~/.cache/blaze/work/server-5/tagtypes-oracle-keys.txt` sha256
/// feb5e5716fb49aa7f0b2d8e571a4b0d66af9caefb013eda2ee84f2ddd972f7ff (application to bootstrap,
/// bootstrap to bootstrap);
/// `~/.cache/blaze/work/config-cluster/mt2-bool.err` sha256
/// 1d29e4b05a5a416b2ea949a99c345930818863bcc1f2a12df9820820ac36131c (bootstrap to application),
/// `mt2-int.err` sha256 f063990c9598e15ffdefec504d880ee68be9bb8b3f35235a274955d98ae6af74
/// (application to application) and `mt2-intkey.err` sha256
/// 565febc32d22678bea654209bffb6cacd437fbd5f0ca4547eee57375cf32a7c5 (application to bootstrap),
/// both in the same directory. The application-to-application form, also with a member class
/// (`Outer$Inner`) as `from`, on the embedded JDK 25.0.2:
/// `~/.cache/blaze/work/sweep-2/probe-class-cast/class-cast-output.txt` sha256
/// 5af59f0fa70432b77ce49444eb2ea833f0e77fb1aeea0126aac758b7175e40c4.
// Java (JDK): java/lang/ClassCastException (the message of SharedRuntime::generate_class_cast_message)
pub fn class_cast_exception_message(from: &str, to: &str) -> String {
    let place = |class: &str| {
        if class.starts_with("java.") {
            "module java.base of loader 'bootstrap'"
        } else {
            "unnamed module of loader 'app'"
        }
    };
    let (from_place, to_place) = (place(from), place(to));
    let where_ = if from_place == to_place {
        format!("{from} and {to} are in {from_place}")
    } else {
        format!("{from} is in {from_place}; {to} is in {to_place}")
    };
    format!("class {from} cannot be cast to class {to} ({where_})")
}

/// The variant of an int: `StarlarkInt.of(long)` makes an `Int32` when the value fits 32 bits,
/// else an `Int64` (StarlarkInt.java:69-73); `value` is `None` for an int beyond 64 bits, a
/// `Big`.
// PORT: no Java counterpart (the choice StarlarkInt.of makes when it creates the object).
pub fn int_variant(value: Option<i64>) -> Variant {
    match value {
        Some(v) if i32::try_from(v).is_ok() => Variant::Int32,
        Some(_) => Variant::Int64,
        None => Variant::Big,
    }
}

/// The variant of a tuple of `len` elements: `Tuple.wrap` makes a `SingletonTuple` for one
/// element, else a `RegularTuple` (Tuple.java:58).
// PORT: no Java counterpart (the choice Tuple.wrap makes when it creates the object).
pub fn tuple_variant(len: usize) -> Variant {
    if len == 1 {
        Variant::Len1
    } else {
        Variant::LenOther
    }
}

/// The message of the `ClassCastException` that `Class.cast` throws when an object of class
/// `from` is not an instance of class `to`: `Cannot cast <from> to <to>`, with both binary
/// names. The form is the record's, made by `scripts/java-class-cast-record` on the embedded
/// JDK 25.0.2: `~/.cache/blaze/work/debugger-fix/r1-class-cast-v2/record.txt` sha256
/// 2c0fefdda006f8f336f452887a9412ed9d1088840212e3dcd6a30e3847606d54
/// (cases `cast-*`: application, member and bootstrap classes on each side). It is not taken
/// from a JDK source file, so the function has no `Java` line.
pub fn class_cast_method_message(from: &str, to: &str) -> String {
    format!("Cannot cast {from} to {to}")
}

/// `Object.toString()`: the class name, `@`, and the hash code in unsigned hexadecimal.
// Java (JDK): java/lang/Object.java Object.toString
pub fn object_to_string(class: &str, hash_code: i32) -> String {
    format!("{class}@{:x}", hash_code as u32)
}

/// `System.identityHashCode` of the object at `address`.
///
/// PORT: java-identity-hash. Java assigns the hash per object and per JVM run (two oracle runs
/// print different values); an address-derived 31-bit value stands in for it (decisions
/// 2026-12-03 17:32, ruling (2)), fixed for the object's life. The low 31 address bits are kept
/// and the higher bits folded onto them, so two addresses in one 2 GiB-aligned region always get
/// different values, however close they are (statics and small values may lie a few bytes
/// apart); values at the same address (zero-sized ones) share a hash, which no two Java objects
/// do. Java's number is arbitrary and differs from run to run, so no expected output or test
/// may depend on the value (none in crates/ did when the formula last changed, by grep,
/// 2026-12-13); only equality between hashes of one run may be relied on. The one copy of the
/// formula in the tree (root, 2026-12-13).
// Java (JDK): java/lang/System.java System.identityHashCode
pub fn identity_hash_code_of_address(address: usize) -> i32 {
    let address = address as u64;
    ((address ^ (address >> 31)) as u32 & 0x7fff_ffff) as i32
}

/// [`identity_hash_code_of_address`] of `object`.
// Java (JDK): java/lang/System.java System.identityHashCode
pub fn identity_hash_code<T: ?Sized>(object: &T) -> i32 {
    identity_hash_code_of_address(object as *const T as *const () as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Integer.toHexString of a negative hash code is its unsigned (two's complement) form.
    #[test]
    fn object_to_string_prints_the_hash_code_in_unsigned_hex() {
        assert_eq!(object_to_string("a.B", 0x54be1292), "a.B@54be1292");
        assert_eq!(object_to_string("a.B", -1), "a.B@ffffffff");
        assert_eq!(object_to_string("a.B", 0), "a.B@0");
    }

    #[test]
    fn identity_hash_codes_are_31_bit_and_differ_between_objects() {
        let a = Box::new(1u64);
        let b = Box::new(2u64);
        assert!(identity_hash_code(&*a) >= 0);
        assert_eq!(identity_hash_code(&*a), identity_hash_code(&*a));
        assert_ne!(identity_hash_code(&*a), identity_hash_code(&*b));
        assert_eq!(identity_hash_code_of_address(0x10), 0x10);
    }

    // Objects closer than 16 bytes (here two u8 a byte apart) still get different hashes.
    #[test]
    fn identity_hash_codes_differ_for_adjacent_objects() {
        let bytes = [0u8; 2];
        assert_ne!(identity_hash_code(&bytes[0]), identity_hash_code(&bytes[1]));
        assert_ne!(
            identity_hash_code_of_address(0x7f00_0000_1000),
            identity_hash_code_of_address(0x7f00_0000_1008)
        );
    }

    // Every (type, variant) has one row.
    #[test]
    fn rows_are_unique() {
        for (i, a) in ROWS.iter().enumerate() {
            for b in &ROWS[i + 1..] {
                assert!(
                    a.starlark_type != b.starlark_type || a.variant != b.variant,
                    "two rows for {} {:?}",
                    a.starlark_type,
                    a.variant
                );
            }
        }
    }

    // Oracle texts (tagtypes-oracle-keys.txt): a Bazel class and a java.* class cast to String.
    #[test]
    fn class_cast_exception_messages_of_the_oracle() {
        assert_eq!(
            class_cast_exception_message(
                "net.starlark.java.eval.StarlarkInt$Int32",
                "java.lang.String"
            ),
            "class net.starlark.java.eval.StarlarkInt$Int32 cannot be cast to class \
             java.lang.String (net.starlark.java.eval.StarlarkInt$Int32 is in unnamed module of \
             loader 'app'; java.lang.String is in module java.base of loader 'bootstrap')"
        );
        assert_eq!(
            class_cast_exception_message("java.lang.Boolean", "java.lang.String"),
            "class java.lang.Boolean cannot be cast to class java.lang.String \
             (java.lang.Boolean and java.lang.String are in module java.base of loader \
             'bootstrap')"
        );
    }

    /// Built from the record `~/.cache/blaze/work/debugger-fix/r1-class-cast-v2/record.txt` sha256
    /// 2c0fefdda006f8f336f452887a9412ed9d1088840212e3dcd6a30e3847606d54
    /// (cases `cast-*`): each expected text is the record's message line for the same two classes.
    #[test]
    fn class_cast_method_messages_of_the_record() {
        let cases = [
            (
                "blazeprobe.CastFrom",
                "blazeprobe.CastTo",
                "Cannot cast blazeprobe.CastFrom to blazeprobe.CastTo",
            ),
            (
                "blazeprobe.CastFrom$Inner",
                "blazeprobe.CastTo",
                "Cannot cast blazeprobe.CastFrom$Inner to blazeprobe.CastTo",
            ),
            (
                "java.lang.String",
                "blazeprobe.CastTo",
                "Cannot cast java.lang.String to blazeprobe.CastTo",
            ),
            (
                "blazeprobe.CastFrom",
                "blazeprobe.CastTo$Inner",
                "Cannot cast blazeprobe.CastFrom to blazeprobe.CastTo$Inner",
            ),
            (
                "blazeprobe.CastFrom",
                "java.lang.String",
                "Cannot cast blazeprobe.CastFrom to java.lang.String",
            ),
            (
                "net.starlark.java.eval.StarlarkInt$Int32",
                "com.google.devtools.build.lib.actions.Artifact",
                "Cannot cast net.starlark.java.eval.StarlarkInt$Int32 to com.google.devtools.build.lib.actions.Artifact",
            ),
            (
                "java.lang.String",
                "com.google.devtools.build.lib.actions.Artifact",
                "Cannot cast java.lang.String to com.google.devtools.build.lib.actions.Artifact",
            ),
            (
                "java.lang.String",
                "com.google.devtools.build.lib.actions.Artifact$DerivedArtifact",
                "Cannot cast java.lang.String to com.google.devtools.build.lib.actions.Artifact$DerivedArtifact",
            ),
            (
                "java.lang.String",
                "com.google.devtools.build.lib.actions.Artifact$SpecialArtifact",
                "Cannot cast java.lang.String to com.google.devtools.build.lib.actions.Artifact$SpecialArtifact",
            ),
        ];
        for (from, to, message) in cases {
            assert_eq!(class_cast_method_message(from, to), message);
        }
    }

    /// Int widths from StarlarkInt.java:69-73 (an `int` that fits keeps 32 bits); the tuple
    /// classes from record 2c0fefdd, cases tuple-class-0 (`RegularTuple`) and tuple-class-1
    /// (`SingletonTuple`).
    #[test]
    fn int_and_tuple_variants() {
        assert_eq!(int_variant(Some(0)), Variant::Int32);
        assert_eq!(int_variant(Some(i64::from(i32::MAX))), Variant::Int32);
        assert_eq!(int_variant(Some(i64::from(i32::MIN))), Variant::Int32);
        assert_eq!(int_variant(Some(i64::from(i32::MAX) + 1)), Variant::Int64);
        assert_eq!(int_variant(Some(i64::from(i32::MIN) - 1)), Variant::Int64);
        assert_eq!(int_variant(None), Variant::Big);
        assert_eq!(
            binary_name("tuple", tuple_variant(0)),
            Some("net.starlark.java.eval.RegularTuple")
        );
        assert_eq!(
            binary_name("tuple", tuple_variant(1)),
            Some("net.starlark.java.eval.SingletonTuple")
        );
        assert_eq!(tuple_variant(2), Variant::LenOther);
    }

    /// Each class's declaring line (Artifact.java:754, :218, :840, :1056, :933;
    /// ArtifactRoot.java:93; PathMapper.java:229), with the `$` form of record 2c0fefdd.
    #[test]
    fn file_and_root_rows_follow_the_table() {
        let a = "com.google.devtools.build.lib.actions.";
        for (variant, class) in [
            (Variant::SourceArtifact, "Artifact$SourceArtifact"),
            (Variant::DerivedArtifact, "Artifact$DerivedArtifact"),
            (Variant::SpecialArtifact, "Artifact$SpecialArtifact"),
            (Variant::TreeFileArtifact, "Artifact$TreeFileArtifact"),
            (
                Variant::ArchivedTreeArtifact,
                "Artifact$ArchivedTreeArtifact",
            ),
        ] {
            assert_eq!(
                binary_name("File", variant),
                Some(format!("{a}{class}").as_str())
            );
        }
        assert_eq!(
            binary_name("root", Variant::Any),
            Some("com.google.devtools.build.lib.actions.ArtifactRoot")
        );
        assert_eq!(
            binary_name("mapped_root", Variant::Any),
            Some("com.google.devtools.build.lib.actions.PathMapper$MappedArtifactRoot")
        );
        assert_eq!(binary_name("File", Variant::Any), None);
    }
}
