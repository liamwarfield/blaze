//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java`: a Java
//! target's `JavaInfo`, unwrapped from the rules_java Starlark provider into its parts.

use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::rule_class::ProviderKey;
use blaze_rules::java::java_output::JavaOutput;
use blaze_rules::java::java_plugin_info::{JavaPluginData, JavaPluginInfo};
use blaze_starlark::Location;
use starlark::values::{Heap, OwnedFrozenValue, Value};

use super::{
    JavaCcInfoProvider, JavaCompilationArgsProvider, JavaCompilationInfoProvider,
    JavaGenJarsProvider, JavaModuleFlagsProvider, JavaRuleOutputJarsProvider,
    JavaSourceJarsProvider, JavaWrapError, frozen, get_value, java_module_flags_provider,
    sequence_cast_artifacts, sequence_cast_strings,
};
use crate::testing::cpp::LibraryToLink;

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:67 JavaInfo.STARLARK_NAME
pub const STARLARK_NAME: &str = "JavaInfo";

/// The three `JavaInfoProvider`s, each a `StarlarkProviderWrapper` of the rules_java `JavaInfo`
/// under a different `.bzl` key; Java's `JavaInfo` subclasses `RulesJavaJavaInfo` and
/// `WorkspaceJavaInfo` differ only by the provider they report.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:540 JavaInfo.JavaInfoProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:514 JavaInfo.RulesJavaJavaInfoProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:527 JavaInfo.WorkspaceJavaInfoProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:488 JavaInfo.RulesJavaJavaInfo
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:501 JavaInfo.WorkspaceJavaInfo
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JavaInfoProvider {
    /// `JavaInfo.PROVIDER` (line 74).
    Provider,
    /// `JavaInfo.RULES_JAVA_PROVIDER` (line 70).
    RulesJava,
    /// `JavaInfo.WORKSPACE_PROVIDER` (line 72).
    Workspace,
}

impl JavaInfoProvider {
    /// The wrapper's key: `keyForBuild(<bzl>)` and `STARLARK_NAME`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:542 JavaInfo.JavaInfoProvider.<init>
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:549 JavaInfo.JavaInfoProvider.<init>
    pub fn get_key(&self) -> ProviderKey {
        let bzl = match self {
            JavaInfoProvider::Provider => format!(
                "{}java/private:java_info.bzl",
                blaze_rules::java::java_semantics::RULES_JAVA_PROVIDER_LABELS_PREFIX
            ),
            // Java: RulesJavaJavaInfoProvider.<init> (line 515).
            JavaInfoProvider::RulesJava => "//java/private:java_info.bzl".to_owned(),
            // Java: WorkspaceJavaInfoProvider.<init> (line 528).
            JavaInfoProvider::Workspace => "@@rules_java//java/private:java_info.bzl".to_owned(),
        };
        ProviderKey::Starlark {
            extension_label: Label::parse_canonical_unchecked(&bzl),
            exported_name: STARLARK_NAME.to_owned(),
        }
    }

    /// `JavaInfoProvider.wrap(info)`: a struct is unwrapped (its `EvalException` and
    /// `TypeException` become a `RuleErrorException`); anything else is refused.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:554 JavaInfo.JavaInfoProvider.wrap
    pub fn wrap(&self, info: &OwnedFrozenValue) -> Result<JavaInfo, JavaWrapError> {
        let v = frozen(info).to_value();
        // Java: `info instanceof JavaInfo` (a native JavaInfo) cannot occur: the test-side
        // JavaInfo is never a Starlark value.
        if blaze_rules::java::provider_util::is_struct_impl(v) {
            return match self.make_new_instance(info) {
                Ok(java_info) => Ok(java_info),
                Err(e @ JavaWrapError::RuleError(_)) => Err(e),
                // Java: new RuleErrorException(e): the cause's toString() as the message.
                Err(e) => Err(JavaWrapError::RuleError(e.to_java_string())),
            };
        }
        Err(JavaWrapError::RuleError(format!(
            "got {}, wanted JavaInfo",
            v.get_type()
        )))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:567 JavaInfo.JavaInfoProvider.makeNewInstance
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:520 JavaInfo.RulesJavaJavaInfoProvider.makeNewInstance
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:533 JavaInfo.WorkspaceJavaInfoProvider.makeNewInstance
    fn make_new_instance(&self, info: &OwnedFrozenValue) -> Result<JavaInfo, JavaWrapError> {
        JavaInfo::from_struct(info, *self)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:573 JavaInfo.JavaInfoProvider.isExported
    pub fn is_exported(&self) -> bool {
        true
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:578 JavaInfo.JavaInfoProvider.getPrintableName
    pub fn get_printable_name(&self) -> &'static str {
        STARLARK_NAME
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:583 JavaInfo.JavaInfoProvider.getLocation
    pub fn get_location(&self) -> Location {
        Location::builtin()
    }
}

/// Marker for the parts `JavaInfo.getProvider(Class)` returns.
///
/// PORT: Java's `getProvider(Class<P>)` throws `IllegalArgumentException` for any other class;
/// here the trait's implementations are the accepted classes, checked at compile time.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:95 JavaInfo.JavaInfoInternalProvider
pub trait JavaInfoInternalProvider: Clone {
    /// The part of `java_info` of this class, `None` (Java `null`) when it has none.
    fn of(java_info: &JavaInfo) -> Option<&Self>;
}

impl JavaInfoInternalProvider for JavaCompilationArgsProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_compilation_args.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaSourceJarsProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_source_jars.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaRuleOutputJarsProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_rule_output_jars.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaGenJarsProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_gen_jars.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaCompilationInfoProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_compilation_info.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaCcInfoProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_java_cc_info.as_ref()
    }
}
impl JavaInfoInternalProvider for JavaModuleFlagsProvider {
    fn of(java_info: &JavaInfo) -> Option<&Self> {
        java_info.provider_module_flags.as_ref()
    }
}

/// A Java target's `JavaInfo`.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:63 JavaInfo
#[derive(Clone, Debug)]
pub struct JavaInfo {
    provider_java_compilation_args: Option<JavaCompilationArgsProvider>,
    provider_java_source_jars: Option<JavaSourceJarsProvider>,
    provider_java_rule_output_jars: Option<JavaRuleOutputJarsProvider>,
    provider_java_gen_jars: Option<JavaGenJarsProvider>,
    provider_java_compilation_info: Option<JavaCompilationInfoProvider>,
    provider_java_cc_info: Option<JavaCcInfoProvider>,
    provider_module_flags: Option<JavaModuleFlagsProvider>,
    provider_java_plugin: Option<JavaPluginInfo>,
    direct_runtime_jars: Vec<Artifact>,
    java_constraints: Vec<String>,
    neverlink: bool,
    /// Java `NativeInfo`'s creation location.
    creation_location: Location,
    /// Which wrapper made it: `JavaInfo`, `RulesJavaJavaInfo` or `WorkspaceJavaInfo`.
    provider: JavaInfoProvider,
}

/// A `JavaInfo` with no parts, for tests.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:102 JavaInfo.EMPTY_JAVA_INFO_FOR_TESTING
pub static EMPTY_JAVA_INFO_FOR_TESTING: LazyLock<JavaInfo> = LazyLock::new(|| {
    JavaInfo::new(
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        false,
        Vec::new(),
        Location::builtin(),
        JavaInfoProvider::Provider,
    )
});

/// `nullIfNone(object, Artifact.class)`: `None` for Starlark `None` (and Java `null`), else the
/// cast (a `ClassCastException` for a non-artifact).
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:98 JavaInfo.nullIfNone
pub(super) fn null_if_none_artifact(object: Option<Value<'_>>) -> Option<Artifact> {
    let object = object?;
    if object.is_none() {
        return None;
    }
    Some(artifact_from_value(object).unwrap_or_else(|| {
        panic!(
            "java.lang.ClassCastException: {} is not an Artifact",
            object.get_type()
        )
    }))
}

/// `nullIfNone(object, Boolean.class)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:98 JavaInfo.nullIfNone
fn null_if_none_bool(object: Option<Value<'_>>) -> Option<bool> {
    let object = object?;
    if object.is_none() {
        return None;
    }
    Some(object.unpack_bool().unwrap_or_else(|| {
        panic!(
            "java.lang.ClassCastException: {} is not a Boolean",
            object.get_type()
        )
    }))
}

impl JavaInfo {
    /// The target's runtime jars, empty when it has no `JavaInfo`.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:76 JavaInfo.transitiveRuntimeJars
    pub fn transitive_runtime_jars(
        target: &ConfiguredTarget,
    ) -> Result<NestedSet<Artifact>, JavaWrapError> {
        Self::transform_starlark_depset_api(target, JavaInfo::get_transitive_runtime_jars)
    }

    /// PORT: Java's `api` returns a `Depset` whose `getSet(Artifact.class)` cannot fail for these
    /// sets of artifacts; here it returns the set.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:81 JavaInfo.transformStarlarkDepsetApi
    fn transform_starlark_depset_api(
        target: &ConfiguredTarget,
        api: impl Fn(&JavaInfo) -> NestedSet<Artifact>,
    ) -> Result<NestedSet<Artifact>, JavaWrapError> {
        if let Some(java_info) = Self::get_java_info(target)? {
            return Ok(api(&java_info));
        }
        Ok(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:145 JavaInfo.getJavaPluginInfo
    pub fn get_java_plugin_info(&self) -> Option<&JavaPluginInfo> {
        self.provider_java_plugin.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:154 JavaInfo.getProvider
    pub fn get_provider_of_class<P: JavaInfoInternalProvider>(&self) -> Option<&P> {
        P::of(self)
    }

    /// The part `P` of the target's `JavaInfo`; `None` when the target has no `JavaInfo` or
    /// the `JavaInfo` has no such part.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:176 JavaInfo.getProvider
    pub fn get_provider_of<P: JavaInfoInternalProvider>(
        target: &ConfiguredTarget,
    ) -> Result<Option<P>, JavaWrapError> {
        let Some(java_info) = Self::get_java_info(target)? else {
            return Ok(None);
        };
        Ok(java_info.get_provider_of_class::<P>().cloned())
    }

    /// The target's `JavaInfo` under `PROVIDER`, else `RULES_JAVA_PROVIDER`, else
    /// `WORKSPACE_PROVIDER` (`target.get(wrapper)` wraps the provider instance of the
    /// wrapper's key).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:185 JavaInfo.getJavaInfo
    pub fn get_java_info(target: &ConfiguredTarget) -> Result<Option<JavaInfo>, JavaWrapError> {
        for provider in [
            JavaInfoProvider::Provider,
            JavaInfoProvider::RulesJava,
            JavaInfoProvider::Workspace,
        ] {
            if let Some(info) = target.get(&provider.get_key()) {
                return provider.wrap(&info).map(Some);
            }
        }
        Ok(None)
    }

    /// The wrapper matching the provider instance's key (`PROVIDER` for any other key).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:197 JavaInfo.wrap
    pub fn wrap(info: &OwnedFrozenValue) -> Result<JavaInfo, JavaWrapError> {
        let key = blaze_rules::java::provider_util::info_key(frozen(info).to_value());
        if key == Some(JavaInfoProvider::RulesJava.get_key()) {
            JavaInfoProvider::RulesJava.wrap(info)
        } else if key == Some(JavaInfoProvider::Workspace.get_key()) {
            JavaInfoProvider::Workspace.wrap(info)
        } else {
            JavaInfoProvider::Provider.wrap(info)
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:208 JavaInfo.<init>
    #[allow(clippy::too_many_arguments)]
    fn new(
        java_cc_info_provider: Option<JavaCcInfoProvider>,
        java_compilation_args_provider: Option<JavaCompilationArgsProvider>,
        java_compilation_info_provider: Option<JavaCompilationInfoProvider>,
        java_gen_jars_provider: Option<JavaGenJarsProvider>,
        java_module_flags_provider: Option<JavaModuleFlagsProvider>,
        java_plugin_info: Option<JavaPluginInfo>,
        java_rule_output_jars_provider: Option<JavaRuleOutputJarsProvider>,
        java_source_jars_provider: Option<JavaSourceJarsProvider>,
        direct_runtime_jars: Vec<Artifact>,
        neverlink: bool,
        java_constraints: Vec<String>,
        creation_location: Location,
        provider: JavaInfoProvider,
    ) -> JavaInfo {
        JavaInfo {
            provider_java_compilation_args: java_compilation_args_provider,
            provider_java_source_jars: java_source_jars_provider,
            provider_java_rule_output_jars: java_rule_output_jars_provider,
            provider_java_gen_jars: java_gen_jars_provider,
            provider_java_compilation_info: java_compilation_info_provider,
            provider_java_cc_info: java_cc_info_provider,
            provider_module_flags: java_module_flags_provider,
            provider_java_plugin: java_plugin_info,
            direct_runtime_jars,
            java_constraints,
            neverlink,
            creation_location,
            provider,
        }
    }

    /// The parts of a rules_java `JavaInfo` struct, read in the order of Java's constructor
    /// arguments (the first that fails ends it).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:235 JavaInfo.<init>
    fn from_struct(
        java_info: &OwnedFrozenValue,
        provider: JavaInfoProvider,
    ) -> Result<JavaInfo, JavaWrapError> {
        Heap::temp(|heap| {
            let v = frozen(java_info).to_value();
            let java_cc_info = JavaCcInfoProvider::from_starlark_java_info(java_info, v, heap)?;
            let java_compilation_args =
                JavaCompilationArgsProvider::from_starlark_java_info(v, heap)?;
            let java_compilation_info =
                JavaCompilationInfoProvider::from_starlark_java_info(v, heap)?;
            let java_gen_jars =
                JavaGenJarsProvider::from(get_value(v, "annotation_processing", heap), heap)?;
            let java_module_flags = JavaModuleFlagsProvider::from_starlark_java_info(v, heap)?;
            let java_plugin = JavaPluginInfo::from_starlark_java_info(v, heap)?;
            let java_rule_output_jars =
                JavaRuleOutputJarsProvider::from_starlark_java_info(v, heap)?;
            let java_source_jars = JavaSourceJarsProvider::from_starlark_java_info(v, heap)?;
            let direct_runtime_jars = extract_direct_runtime_jars(v, heap)?;
            let neverlink = extract_never_link(v, heap);
            let java_constraints = extract_constraints(v, heap)?;
            let creation_location = match blaze_starlark::structs::StarlarkInfo::from_value(v) {
                Some(info) => info.creation_location().clone(),
                None => native_info_creation_location(java_info),
            };
            Ok(JavaInfo::new(
                java_cc_info,
                java_compilation_args,
                java_compilation_info,
                Some(java_gen_jars),
                java_module_flags,
                Some(java_plugin),
                Some(java_rule_output_jars),
                Some(java_source_jars),
                direct_runtime_jars,
                neverlink,
                java_constraints,
                creation_location,
                provider,
            ))
        })
    }

    /// The wrapper that made this `JavaInfo` (`JavaInfo.getProvider()`, overridden by
    /// `RulesJavaJavaInfo` and `WorkspaceJavaInfo`).
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:273 JavaInfo.getProvider
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:496 JavaInfo.RulesJavaJavaInfo.getProvider
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:508 JavaInfo.WorkspaceJavaInfo.getProvider
    pub fn get_provider(&self) -> JavaInfoProvider {
        self.provider
    }

    /// Java `NativeInfo.getCreationLocation()`.
    pub fn get_creation_location(&self) -> &Location {
        &self.creation_location
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:278 JavaInfo.isNeverlink
    pub fn is_neverlink(&self) -> bool {
        self.neverlink
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:283 JavaInfo.getTransitiveRuntimeJars
    pub fn get_transitive_runtime_jars(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(JavaCompilationArgsProvider::runtime_jars)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:291 JavaInfo.getTransitiveCompileTimeJars
    pub fn get_transitive_compile_time_jars(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(JavaCompilationArgsProvider::transitive_compile_time_jars)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:300 JavaInfo.getCompileTimeJars
    pub fn get_compile_time_jars(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(JavaCompilationArgsProvider::direct_compile_time_jars)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:308 JavaInfo.getFullCompileTimeJars
    pub fn get_full_compile_time_jars(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(JavaCompilationArgsProvider::direct_full_compile_time_jars)
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:317 JavaInfo.getSourceJars
    pub fn get_source_jars(&self) -> Vec<Artifact> {
        match &self.provider_java_source_jars {
            None => Vec::new(),
            Some(p) => p.source_jars().to_vec(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:326 JavaInfo.getOutputJars
    pub fn get_output_jars(&self) -> Option<&JavaRuleOutputJarsProvider> {
        self.provider_java_rule_output_jars.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:331 JavaInfo.getJavaOutputs
    pub fn get_java_outputs(&self) -> Vec<JavaOutput> {
        match &self.provider_java_rule_output_jars {
            None => Vec::new(),
            Some(p) => p.java_outputs().to_vec(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:338 JavaInfo.getGenJarsProvider
    pub fn get_gen_jars_provider(&self) -> Option<&JavaGenJarsProvider> {
        self.provider_java_gen_jars.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:343 JavaInfo.getCompilationInfoProvider
    pub fn get_compilation_info_provider(&self) -> Option<&JavaCompilationInfoProvider> {
        self.provider_java_compilation_info.as_ref()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:348 JavaInfo.getRuntimeOutputJars
    pub fn get_runtime_output_jars(&self) -> Vec<Artifact> {
        self.get_direct_runtime_jars().to_vec()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:352 JavaInfo.getDirectRuntimeJars
    pub fn get_direct_runtime_jars(&self) -> &[Artifact] {
        &self.direct_runtime_jars
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:357 JavaInfo.getTransitiveSourceJars
    pub fn get_transitive_source_jars(&self) -> NestedSet<Artifact> {
        match &self.provider_java_source_jars {
            None => NestedSetBuilder::stable_order().build(),
            Some(p) => p.transitive_source_jars().clone(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:370 JavaInfo.getTransitiveNativeLibraries
    pub fn get_transitive_native_libraries(&self) -> NestedSet<LibraryToLink> {
        match &self.provider_java_cc_info {
            None => NestedSetBuilder::stable_order().build(),
            Some(p) => p.cc_info().get_transitive_cc_native_libraries_for_tests(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:376 JavaInfo.getTransitiveNativeLibrariesForStarlark
    pub fn get_transitive_native_libraries_for_starlark(&self) -> ! {
        panic!("java.lang.UnsupportedOperationException")
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:381 JavaInfo.getJavaModuleFlagsInfo
    pub fn get_java_module_flags_info(&self) -> JavaModuleFlagsProvider {
        match &self.provider_module_flags {
            None => java_module_flags_provider::EMPTY.clone(),
            Some(p) => p.clone(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:386 JavaInfo.getTransitiveFullCompileJars
    pub fn get_transitive_full_compile_jars(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(
            JavaCompilationArgsProvider::transitive_full_compile_time_jars,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:395 JavaInfo.getCompileTimeJavaDependencies
    pub fn get_compile_time_java_dependencies(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(
            JavaCompilationArgsProvider::compile_time_java_dependency_artifacts,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:404 JavaInfo.plugins
    pub fn plugins(&self) -> JavaPluginData {
        match &self.provider_java_plugin {
            None => JavaPluginData::empty(),
            Some(p) => p.plugins().clone(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:409 JavaInfo.apiGeneratingPlugins
    pub fn api_generating_plugins(&self) -> JavaPluginData {
        match &self.provider_java_plugin {
            None => JavaPluginData::empty(),
            Some(p) => p.api_generating_plugins().clone(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:416 JavaInfo.getJavaConstraints
    pub fn get_java_constraints(&self) -> &[String] {
        &self.java_constraints
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:421 JavaInfo.getJavaConstraintsStarlark
    pub fn get_java_constraints_starlark(&self) -> Vec<String> {
        self.java_constraints.clone()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:426 JavaInfo.headerCompilationDirectDeps
    pub fn header_compilation_direct_deps(&self) -> NestedSet<Artifact> {
        self.get_provider_as_nested_set(JavaCompilationArgsProvider::direct_header_compilation_jars)
    }

    /// A set of the compilation-args part, or an empty stable-order set when there is none.
    ///
    /// PORT: every Java caller passes `JavaCompilationArgsProvider` except
    /// `getTransitiveSourceJars` and `getTransitiveNativeLibraries`, which read their part
    /// directly above.
    // Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:446 JavaInfo.getProviderAsNestedSet
    fn get_provider_as_nested_set(
        &self,
        mapper: impl Fn(&JavaCompilationArgsProvider) -> &NestedSet<Artifact>,
    ) -> NestedSet<Artifact> {
        match &self.provider_java_compilation_args {
            None => NestedSetBuilder::stable_order().build(),
            Some(p) => mapper(p).clone(),
        }
    }
}

/// Equal parts (the eight providers; the jars, constraints and neverlink are not compared).
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:457 JavaInfo.equals
impl PartialEq for JavaInfo {
    fn eq(&self, other: &Self) -> bool {
        self.provider_java_compilation_args == other.provider_java_compilation_args
            && self.provider_java_source_jars == other.provider_java_source_jars
            && self.provider_java_rule_output_jars == other.provider_java_rule_output_jars
            && self.provider_java_gen_jars == other.provider_java_gen_jars
            && self.provider_java_compilation_info == other.provider_java_compilation_info
            && self.provider_java_cc_info == other.provider_java_cc_info
            && self.provider_module_flags == other.provider_module_flags
            && plugin_info_equals(&self.provider_java_plugin, &other.provider_java_plugin)
    }
}

impl Eq for JavaInfo {}

/// `Objects.equals` of two `JavaPluginInfo`s: AutoValue's equality of its properties (the
/// outputs, both plugin data and the provider).
fn plugin_info_equals(a: &Option<JavaPluginInfo>, b: &Option<JavaPluginInfo>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.get_java_outputs() == b.get_java_outputs()
                && a.plugins() == b.plugins()
                && a.api_generating_plugins() == b.api_generating_plugins()
                && a.get_provider() == b.get_provider()
        }
        _ => false,
    }
}

/// PORT: Java hashes all eight parts; the parts without a Rust `Hash` (rule output jars, C++
/// info, plugins) are left out, which keeps the hash consistent with `eq`.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:476 JavaInfo.hashCode
impl Hash for JavaInfo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.provider_java_compilation_args.hash(state);
        self.provider_java_source_jars.hash(state);
        self.provider_java_gen_jars.hash(state);
        self.provider_java_compilation_info.hash(state);
        self.provider_module_flags.hash(state);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:251 JavaInfo.extractDirectRuntimeJars
fn extract_direct_runtime_jars<'v>(
    java_info: Value<'v>,
    heap: Heap<'v>,
) -> Result<Vec<Artifact>, JavaWrapError> {
    sequence_cast_artifacts(
        get_value(java_info, "runtime_output_jars", heap),
        "runtime_output_jars",
    )
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:258 JavaInfo.extractNeverLink
fn extract_never_link<'v>(java_info: Value<'v>, heap: Heap<'v>) -> bool {
    null_if_none_bool(get_value(java_info, "_neverlink", heap)) == Some(true)
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:263 JavaInfo.extractConstraints
fn extract_constraints<'v>(
    java_info: Value<'v>,
    heap: Heap<'v>,
) -> Result<Vec<String>, JavaWrapError> {
    match get_value(java_info, "_constraints", heap) {
        None => Ok(Vec::new()),
        Some(c) if c.is_none() => Ok(Vec::new()),
        c => sequence_cast_strings(c, "_constraints"),
    }
}

/// `getCreationLocation()` of a native info: the location its constructor was given (the
/// Starlark call that made a `DefaultInfo` or a `TemplateVariableInfo`), else `Location.BUILTIN`,
/// which `NativeInfo()` gives by default. No native info has JavaInfo's fields, so the extracts
/// before this one fail first for every native value; this answers as Java would if one got here.
/// Of Java's native infos only `DefaultInfo`, `TemplateVariableInfo` and `PlatformInfo` pass a
/// creation location to `NativeInfo` (DefaultInfo.java:52/:99, TemplateVariableInfo.java:54,
/// PlatformInfo.java:103); the rest get `BUILTIN`.
// Java: com/google/devtools/build/lib/packages/NativeInfo.java:53 NativeInfo.getCreationLocation
// Java: com/google/devtools/build/lib/packages/Info.java:61 Info.getCreationLocation
fn native_info_creation_location(info: &OwnedFrozenValue) -> Location {
    use blaze_analysis::info::downcast_info;
    if let Some(default_info) =
        downcast_info::<blaze_analysis::providers::default_info::FrozenDefaultInfo>(info)
    {
        return default_info.get_creation_location();
    }
    if let Some(template_variable_info) = downcast_info::<
        blaze_analysis::platform::template_variable_info::TemplateVariableInfo,
    >(info)
    {
        return template_variable_info
            .get_creation_location()
            .cloned()
            .unwrap_or_else(Location::builtin);
    }
    if downcast_info::<blaze_analysis::platform::platform_info::PlatformInfo>(info).is_some() {
        // Java: com/google/devtools/build/lib/analysis/platform/PlatformInfo.java:103 PlatformInfo.<init>
        unreachable!(
            "native_info_creation_location: a PlatformInfo got past the JavaInfo extracts; Java \
             answers the location its builder was given (PlatformInfo.java:103), which Blaze's \
             PlatformInfo does not keep"
        );
    }
    Location::builtin()
}
