//! Ports of `analysis/configuredtargets/*` (`AbstractConfiguredTarget`, `RuleConfiguredTarget`,
//! `FileConfiguredTarget` with `InputFileConfiguredTarget` and `OutputFileConfiguredTarget`,
//! `PackageGroupConfiguredTarget`, `EnvironmentGroupConfiguredTarget`,
//! `MergedConfiguredTarget`), `rules/AliasConfiguredTarget` and `analysis/Util.findImplicitDeps`,
//! plus the `AbstractConfiguredTarget` lookups every configured target shares (`get`,
//! `getProvider`, `DefaultInfo.build`) as functions over `crate::configured_target::ConfiguredTarget`.
//!
//! Each struct's `providers()` is its `TransitiveInfoProviderMap`. For the classes whose Java
//! `getProvider` synthesizes providers (file targets, package groups), the map holds those
//! providers, in the order Java's `getProvidersDictForQuery` lists them, so the lead's
//! `ConfiguredTarget::get_provider` finds them.

pub mod extra_action_artifacts_provider;
pub mod target_value;

use std::any::TypeId;
use std::sync::Arc;

use blaze_actions::{ActionLookupKeyRef, ActionRef, Artifact};
use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::attribute::AttributeMap;
use blaze_packages::rule_class::{
    AdvertisedProviderSet, ProviderKey, RequiredProviders, RuleClassId, StarlarkProviderIdentifier,
};
use blaze_packages::starlark_defs::builtin_providers::{
    ANALYSIS_FAILURE_INFO, DEFAULT_INFO, INSTRUMENTED_FILES_INFO, OUTPUT_GROUP_INFO,
};
use blaze_packages::target::{PackageGroup, RuleOrMacroInstance};
use blaze_util::compact::SmallArc;
use blaze_util::thin_slice::ThinSlice;
use blaze_util::{check_argument, check_state};
use indexmap::{IndexMap, IndexSet};
use starlark::values::OwnedFrozenValue;

use crate::config::config_matching_provider::ConfigMatchingProvider;
use crate::configured_aspect::ConfiguredAspect;
use crate::configured_target::{ConfiguredTarget, ConfiguredTargetBase};
use crate::configured_target_key::ConfiguredTargetKey;
use crate::configuredtargets::extra_action_artifacts_provider::ExtraActionArtifactsProvider;
use crate::info::downcast_info;
use crate::provider_map::{
    ProviderInstance, ProviderMapKey, TransitiveInfoProvider, TransitiveInfoProviderMap,
    TransitiveInfoProviderMapBuilder,
};
use crate::providers::alias_provider::AliasProvider;
use crate::providers::default_info;
use crate::providers::file_provider::{FileProvider, FilesToRunProvider, RunfilesProvider};
use crate::providers::output_group_info::{self, OutputGroupInfo};
use crate::providers::package_specification_provider::{
    PackageSpecificationProvider, TransitiveVisibilityProvider,
};
use crate::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider;
use crate::providers::visibility::{
    Visibility, VisibilityProvider, VisibilityProviderData, private_visibility, public_visibility,
};
use crate::rule::rule_context::RuleContext;
use crate::rule::rule_error_consumer::RuleErrorConsumer;
use crate::rule::target_context::TargetContext;
use crate::toolchains::toolchain_context::ToolchainContext;

fn base_of(lookup_key: ActionLookupKeyRef, visibility: Visibility) -> ConfiguredTargetBase {
    ConfiguredTargetBase {
        lookup_key,
        visibility: Some(VisibilityProviderData::shared(visibility)),
    }
}

fn visibility_of(base: &ConfiguredTargetBase) -> Visibility {
    base.visibility
        .as_ref()
        .map(|v| v.visibility.clone())
        .unwrap_or_else(private_visibility)
}

/// Marks targets instantiated in a symbolic macro (Java
/// `RuleConfiguredTarget.CreatedInSymbolicMacroMarker`).
// Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:178 RuleConfiguredTarget.CreatedInSymbolicMacroMarker
#[derive(Clone, Debug)]
pub struct CreatedInSymbolicMacroMarker;

impl TransitiveInfoProvider for CreatedInSymbolicMacroMarker {
    fn java_class_name(&self) -> &'static str {
        "CreatedInSymbolicMacroMarker"
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// -------------------------------------------------------------------------------------------
// RuleConfiguredTarget

/// A `ConfiguredTarget` that is produced by a rule.
///
/// Created by `RuleConfiguredTargetBuilder`. There is an instance of this class for every
/// analyzed rule. For more information about how analysis works, see
/// `RuleConfiguredTargetFactory`.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:63 RuleConfiguredTarget
#[derive(Debug)]
pub struct RuleConfiguredTarget {
    pub base: ConfiguredTargetBase,
    /// The configuration transition keys of implicit deps (Java `implicitDeps`), interned so
    /// targets with the same implicit deps share one set.
    implicit_deps: SmallArc<IndexSet<ConfiguredTargetKey>>,
    providers: TransitiveInfoProviderMap,
    config_conditions: SmallArc<IndexMap<Label, ConfigMatchingProvider>>,
    /// Java `ruleClassId`: the rule class's name and key, shared by the class's targets.
    rule_class_id: SmallArc<RuleClassId>,
    /// Shared with the target's `ConfiguredTargetValue`, as in Java.
    actions: ThinSlice<ActionRef>,
}

/// The one `Arc<RuleClassId>` of a rule class.
// PORT: no Java counterpart (performance): Java's targets share their rule class's `RuleClassId`
// object; here one shared copy per distinct id (bounded like `intern_provider_key`).
fn intern_rule_class_id(id: &RuleClassId) -> Arc<RuleClassId> {
    use std::collections::HashSet;
    use std::sync::LazyLock;
    static INTERNED: LazyLock<parking_lot::RwLock<HashSet<Arc<RuleClassId>>>> =
        LazyLock::new(|| parking_lot::RwLock::new(HashSet::new()));
    const MAX_INTERNED: usize = 4096;
    if let Some(interned) = INTERNED.read().get(id) {
        return Arc::clone(interned);
    }
    let mut interned = INTERNED.write();
    if let Some(existing) = interned.get(id) {
        return Arc::clone(existing);
    }
    let arc = Arc::new(id.clone());
    if interned.len() < MAX_INTERNED {
        interned.insert(Arc::clone(&arc));
    }
    arc
}

// PORT: no Java counterpart (performance, 43a077f9): one shared set per distinct
// implicit-dependency set.
fn intern_implicit_deps(deps: IndexSet<ConfiguredTargetKey>) -> Arc<IndexSet<ConfiguredTargetKey>> {
    use std::collections::HashMap;
    use std::sync::LazyLock;
    if deps.is_empty() {
        static EMPTY: LazyLock<Arc<IndexSet<ConfiguredTargetKey>>> =
            LazyLock::new(|| Arc::new(IndexSet::new()));
        return EMPTY.clone();
    }
    static CACHE: LazyLock<
        parking_lot::Mutex<HashMap<Vec<ConfiguredTargetKey>, Arc<IndexSet<ConfiguredTargetKey>>>>,
    > = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));
    let key: Vec<ConfiguredTargetKey> = deps.iter().cloned().collect();
    let mut cache = CACHE.lock();
    if let Some(existing) = cache.get(&key) {
        return existing.clone();
    }
    let mut compact = deps;
    compact.shrink_to_fit();
    let arc = Arc::new(compact);
    if cache.len() >= 4096 {
        cache.clear();
    }
    cache.insert(key, arc.clone());
    arc
}

impl RuleConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:86 RuleConfiguredTarget.<init>
    fn new_internal(
        action_lookup_key: ActionLookupKeyRef,
        visibility: Visibility,
        is_created_in_symbolic_macro: bool,
        providers: TransitiveInfoProviderMap,
        config_conditions: Arc<IndexMap<Label, ConfigMatchingProvider>>,
        implicit_deps: Arc<IndexSet<ConfiguredTargetKey>>,
        rule_class_id: &RuleClassId,
        actions: Vec<ActionRef>,
    ) -> RuleConfiguredTarget {
        let mut provider_builder = TransitiveInfoProviderMapBuilder::default();
        provider_builder.add_all(&providers);
        if is_created_in_symbolic_macro {
            provider_builder.add_native(CreatedInSymbolicMacroMarker);
        }
        check_state!(
            provider_builder.contains_native::<RunfilesProvider>(),
            "{}",
            action_lookup_key
        );
        check_state!(
            provider_builder.contains_native::<FileProvider>(),
            "{}",
            action_lookup_key
        );
        check_state!(
            provider_builder.contains_native::<FilesToRunProvider>(),
            "{}",
            action_lookup_key
        );
        // Initialize every StarlarkApiProvider: no class extends StarlarkApiProvider at the
        // pin, so no provider is one.
        // PORT: skipped, no subclass at the pin: StarlarkApiProvider.init, StarlarkApiProvider.getInfo
        RuleConfiguredTarget {
            base: base_of(action_lookup_key, visibility),
            implicit_deps: implicit_deps.into(),
            providers: provider_builder.build(),
            config_conditions: config_conditions.into(),
            rule_class_id: intern_rule_class_id(rule_class_id).into(),
            actions: ThinSlice::new(actions),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:115 RuleConfiguredTarget.<init>
    pub fn new(
        rule_context: &RuleContext,
        providers: TransitiveInfoProviderMap,
        actions: Vec<ActionRef>,
    ) -> RuleConfiguredTarget {
        let t = Self::new_internal(
            rule_context.get_owner().clone(),
            rule_context.get_visibility().clone(),
            /* is_created_in_symbolic_macro= */
            blaze_packages::target::Target::Rule(rule_context.get_rule().clone())
                .is_created_in_symbolic_macro(),
            providers,
            rule_context.get_config_conditions().clone(),
            intern_implicit_deps(find_implicit_deps(rule_context)),
            // ruleContext.getRule().getRuleClassObject().getRuleClassId()
            rule_context
                .get_rule()
                .get_rule_class_object()
                .get_rule_class_id(),
            actions,
        );
        // If this rule is the run_under target, then check that we have an executable; note
        // that this can only be set to a non-null value if the target is run in the target
        // configuration and the rule is an executable rule.
        if !rule_context.has_errors() {
            for out in rule_context.get_rule().get_output_files() {
                rule_context.create_output_artifact_for(&out);
            }
        }
        t
    }

    /// Constructor for rules that are incompatible with the target platform (no actions; the
    /// providers include `IncompatiblePlatformProvider`).
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:135 RuleConfiguredTarget.<init>
    pub fn new_incompatible(
        action_lookup_key: ActionLookupKeyRef,
        visibility: Visibility,
        is_created_in_symbolic_macro: bool,
        providers: TransitiveInfoProviderMap,
        config_conditions: Arc<IndexMap<Label, ConfigMatchingProvider>>,
        rule_class_id: &RuleClassId,
    ) -> RuleConfiguredTarget {
        Self::new_internal(
            action_lookup_key,
            visibility,
            is_created_in_symbolic_macro,
            providers,
            config_conditions,
            intern_implicit_deps(IndexSet::new()),
            rule_class_id,
            Vec::new(),
        )
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:185 RuleConfiguredTarget.isCreatedInSymbolicMacro
    pub fn is_created_in_symbolic_macro(&self) -> bool {
        self.providers
            .get_provider::<CreatedInSymbolicMacroMarker>()
            .is_some()
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:190 RuleConfiguredTarget.getConfigConditions
    pub fn get_config_conditions(&self) -> Arc<IndexMap<Label, ConfigMatchingProvider>> {
        self.config_conditions.to_arc()
    }

    /// The implicit dependencies (Java `getImplicitDeps()`), used by cquery's
    /// `--noimplicit_deps`.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:200 RuleConfiguredTarget.getImplicitDeps
    pub fn get_implicit_deps(&self) -> &IndexSet<ConfiguredTargetKey> {
        &self.implicit_deps
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:205 RuleConfiguredTarget.getRuleClassString
    pub fn get_rule_class_string(&self) -> &str {
        // ruleClassId.name()
        &self.rule_class_id.name
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:228 RuleConfiguredTarget.getRuleClassId
    pub fn get_rule_class_id(&self) -> &RuleClassId {
        &self.rule_class_id
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:296 RuleConfiguredTarget.getActions
    pub fn get_actions(&self) -> &[ActionRef] {
        self.actions.as_slice()
    }

    /// [`Self::get_actions`] for another holder of the same list.
    // PORT: no Java counterpart (performance).
    pub fn shared_actions(&self) -> ThinSlice<ActionRef> {
        self.actions.clone()
    }

    /// Returns the output artifact of an output file of this rule.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:300 RuleConfiguredTarget.findArtifactByOutputLabel
    pub fn find_artifact_by_output_label(&self, output_label: &Label) -> Artifact {
        let label = self.base.lookup_key.get_label().expect("label");
        check_argument!(
            output_label.get_package_identifier() == label.get_package_identifier(),
            "{} not in same package as {}",
            output_label,
            label
        );
        let relative_output_path = output_label.to_path_fragment();
        for action in self.get_actions() {
            for output in action.get_outputs() {
                if output.get_exec_path().ends_with(&relative_output_path) {
                    return output;
                }
            }
        }
        panic!(
            "IllegalArgumentException: No output matching {} in ConfiguredTarget({}, {})",
            output_label,
            label,
            self.base
                .lookup_key
                .get_configuration_checksum()
                .unwrap_or_else(|| "null".to_owned())
        );
    }
}

/// Returns the implicit dependencies of a rule (attribute values not explicitly specified, the
/// target platform and resolved toolchains), minus the explicit ones.
// Java: com/google/devtools/build/lib/analysis/Util.java:82 Util.findImplicitDeps
pub fn find_implicit_deps(rule_context: &RuleContext) -> IndexSet<ConfiguredTargetKey> {
    let mut maybe_implicit_deps: IndexSet<ConfiguredTargetKey> = IndexSet::new();
    let mut explicit_deps: IndexSet<ConfiguredTargetKey> = IndexSet::new();
    let attributes = rule_context.attributes();
    for attr_name in attributes.get_attribute_names() {
        let attr_values = rule_context.get_prerequisite_configured_targets(&attr_name);
        if !attr_values.is_empty() {
            let set = if attributes.is_attribute_value_explicitly_specified(&attr_name) {
                &mut explicit_deps
            } else {
                &mut maybe_implicit_deps
            };
            // Java: com/google/devtools/build/lib/analysis/Util.java:135 Util.addLabelsAndConfigs
            for dep in attr_values {
                set.insert(
                    ConfiguredTargetKey::builder()
                        .set_label(dep.get_configured_target().get_original_label())
                        .set_configuration(dep.get_configuration().map(|c| c.as_ref()))
                        .build(),
                );
            }
        }
    }

    if rule_context.get_rule().use_toolchain_resolution() {
        if let Some(platform_configuration) = rule_context
            .get_configuration()
            .get_fragment::<blaze_build_config::fragments::platform_configuration::PlatformConfiguration>()
        {
            // PORT: no Java counterpart (performance, 43a077f9): the key made once.
            static EMPTY_OPTIONS_CONFIG_KEY: std::sync::LazyLock<BuildConfigurationKey> =
                std::sync::LazyLock::new(|| {
                    let opts = blaze_build_config::transitions::EMPTY_OPTIONS.clone();
                    let _ = opts.checksum();
                    BuildConfigurationKey::create(Arc::new(opts))
                });
            maybe_implicit_deps.insert(
                ConfiguredTargetKey::builder()
                    .set_label(platform_configuration.get_target_platform().clone())
                    .set_configuration_key(Some(EMPTY_OPTIONS_CONFIG_KEY.clone()))
                    .build(),
            );
        }
    }

    if let Some(toolchain_contexts) = rule_context.get_toolchain_contexts() {
        for toolchain_context in toolchain_contexts.context_map().values() {
            let target_configuration = rule_context.get_configuration();
            for toolchain in toolchain_context.resolved_toolchain_labels() {
                maybe_implicit_deps.insert(
                    ConfiguredTargetKey::builder()
                        .set_label(toolchain.clone())
                        .set_configuration(Some(target_configuration.as_ref()))
                        .set_execution_platform_label(Some(
                            toolchain_context.execution_platform().label().clone(),
                        ))
                        .build(),
                );
            }
        }
    }
    // Java: ImmutableSet.copyOf(Sets.difference(maybeImplicitDeps, explicitDeps)).
    maybe_implicit_deps
        .into_iter()
        .filter(|k| !explicit_deps.contains(k))
        .collect()
}

// -------------------------------------------------------------------------------------------
// File targets

/// The common part of input and output file targets (Java `FileConfiguredTarget`).
// Java: com/google/devtools/build/lib/analysis/configuredtargets/FileConfiguredTarget.java:39 FileConfiguredTarget
fn file_target_providers(
    visibility: &Visibility,
    is_created_in_symbolic_macro: bool,
    artifact: &Artifact,
) -> (NestedSet<Artifact>, TransitiveInfoProviderMap) {
    let single_file = NestedSetBuilder::create(Order::STABLE_ORDER, [artifact.clone()]);
    // Java: FileConfiguredTarget.getProvidersDictForQuery order: VisibilityProvider,
    // FileProvider, FilesToRunProvider.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/FileConfiguredTarget.java:94 FileConfiguredTarget.createFileProvider
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/FileConfiguredTarget.java:98 FileConfiguredTarget.createFilesToRunProvider
    let providers = TransitiveInfoProviderMap::of_file(
        VisibilityProvider::shared(visibility.clone(), is_created_in_symbolic_macro),
        single_file.clone(),
    );
    (single_file, providers)
}

/// A `ConfiguredTarget` for an input file.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/InputFileConfiguredTarget.java:37 InputFileConfiguredTarget
#[derive(Debug)]
pub struct InputFileConfiguredTarget {
    pub base: ConfiguredTargetBase,
    single_file: NestedSet<Artifact>,
    is_created_in_symbolic_macro: bool,
    providers: TransitiveInfoProviderMap,
}

impl InputFileConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/InputFileConfiguredTarget.java:42 InputFileConfiguredTarget.<init>
    pub fn new(target_context: &TargetContext, artifact: Artifact) -> InputFileConfiguredTarget {
        check_argument!(
            target_context.get_target().is_input_file(),
            "{}",
            target_context.get_target()
        );
        let is_created_in_symbolic_macro =
            target_context.get_target().is_created_in_symbolic_macro();
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/InputFileConfiguredTarget.java:79 InputFileConfiguredTarget.createTransitiveVisibilityProvider
        let tv = target_context
            .get_transitive_visibility_imposed_by_this_package()
            .map(|p| TransitiveVisibilityProvider::new(vec![p.clone()]));
        let (single_file, mut providers) = file_target_providers(
            target_context.get_visibility(),
            is_created_in_symbolic_macro,
            &artifact,
        );
        if let Some(tv) = tv {
            providers = TransitiveInfoProviderMap::builder()
                .add_all(&providers)
                .add_native(tv)
                .build();
        }
        let t = InputFileConfiguredTarget {
            base: base_of(
                target_context
                    .get_analysis_environment()
                    .get_owner()
                    .clone(),
                target_context.get_visibility().clone(),
            ),
            single_file,
            is_created_in_symbolic_macro,
            providers,
        };
        // Java: checkArgument(getConfigurationKey() == null, getLabel()).
        check_argument!(
            t.base.lookup_key.get_configuration_checksum().is_none(),
            "{}",
            target_context.get_label()
        );
        t
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/FileConfiguredTarget.java:58 FileConfiguredTarget.getArtifact
    pub fn get_artifact(&self) -> &Artifact {
        self.single_file.get_singleton()
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/InputFileConfiguredTarget.java:68 InputFileConfiguredTarget.isCreatedInSymbolicMacro
    pub fn is_created_in_symbolic_macro(&self) -> bool {
        self.is_created_in_symbolic_macro
    }
}

/// A `ConfiguredTarget` for an output file.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:39 OutputFileConfiguredTarget
#[derive(Debug)]
pub struct OutputFileConfiguredTarget {
    pub base: ConfiguredTargetBase,
    single_file: NestedSet<Artifact>,
    generating_rule: Arc<RuleConfiguredTarget>,
    providers: TransitiveInfoProviderMap,
}

impl OutputFileConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:44 OutputFileConfiguredTarget.<init>
    pub fn new(
        target_context: &TargetContext,
        output_artifact: Artifact,
        generating_rule: Arc<RuleConfiguredTarget>,
    ) -> OutputFileConfiguredTarget {
        check_argument!(
            target_context.get_target().is_output_file(),
            "{}",
            target_context.get_target()
        );
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:75 OutputFileConfiguredTarget.createTransitiveVisibilityProvider
        let tv = generating_rule
            .providers()
            .get_provider::<TransitiveVisibilityProvider>()
            .cloned();
        let (single_file, providers) = file_target_providers(
            target_context.get_visibility(),
            generating_rule.is_created_in_symbolic_macro(),
            &output_artifact,
        );
        let mut b = TransitiveInfoProviderMap::builder();
        b.add_all(&providers);
        if let Some(tv) = tv {
            b.add_native(tv);
        }
        // Java: OutputFileConfiguredTarget.rawGetStarlarkProvider and getProvidersDictForQuery:
        // InstrumentedFilesInfo, the validation OutputGroupInfo, and the rule's
        // RequiredConfigFragmentsProvider.
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:89 OutputFileConfiguredTarget.rawGetStarlarkProvider
        let instrumented = generating_rule
            .providers()
            .get(&INSTRUMENTED_FILES_INFO.key())
            .map(|v| v.clone())
            .unwrap_or_else(crate::test::instrumented_files_info::empty_instrumented_files_info);
        b.put_info(instrumented);
        if let Some(ogi) = generating_rule.providers().output_groups() {
            let validation_outputs = ogi.get_output_group(output_group_info::VALIDATION);
            if !validation_outputs.is_empty() {
                b.put_output_groups(OutputGroupInfo::single_group(
                    output_group_info::VALIDATION,
                    validation_outputs,
                ));
            }
        }
        if let Some(p) = generating_rule
            .providers()
            .get_provider::<RequiredConfigFragmentsProvider>()
        {
            b.add_native(p.clone());
        }
        OutputFileConfiguredTarget {
            base: base_of(
                target_context
                    .get_analysis_environment()
                    .get_owner()
                    .clone(),
                target_context.get_visibility().clone(),
            ),
            single_file,
            generating_rule,
            providers: b.build(),
        }
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/FileConfiguredTarget.java:58 FileConfiguredTarget.getArtifact
    pub fn get_artifact(&self) -> &Artifact {
        self.single_file.get_singleton()
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:62 OutputFileConfiguredTarget.getGeneratingRule
    pub fn get_generating_rule(&self) -> &Arc<RuleConfiguredTarget> {
        &self.generating_rule
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/OutputFileConfiguredTarget.java:67 OutputFileConfiguredTarget.isCreatedInSymbolicMacro
    pub fn is_created_in_symbolic_macro(&self) -> bool {
        self.generating_rule.is_created_in_symbolic_macro()
    }
}

// -------------------------------------------------------------------------------------------
// Package groups and environment groups

/// Dummy ConfiguredTarget for package groups. Contains no functionality, since package groups
/// are not really first-class Targets.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:36 PackageGroupConfiguredTarget
#[derive(Debug)]
pub struct PackageGroupConfiguredTarget {
    pub base: ConfiguredTargetBase,
    package_specification_provider: Arc<PackageSpecificationProvider>,
    providers: TransitiveInfoProviderMap,
}

impl PackageGroupConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:52 PackageGroupConfiguredTarget.<init>
    pub fn new(
        action_lookup_key: ActionLookupKeyRef,
        target_context: &TargetContext,
        package_group: &PackageGroup,
    ) -> PackageGroupConfiguredTarget {
        Self::from_provider(
            action_lookup_key,
            Arc::new(PackageSpecificationProvider::create(
                target_context,
                package_group,
            )),
        )
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:59 PackageGroupConfiguredTarget.<init>
    pub fn from_provider(
        action_lookup_key: ActionLookupKeyRef,
        package_specification_provider: Arc<PackageSpecificationProvider>,
    ) -> PackageGroupConfiguredTarget {
        let mut b = TransitiveInfoProviderMapBuilder::default();
        // Java: PackageGroupConfiguredTarget.getProvider (FileProvider.EMPTY, the
        // PackageSpecificationProvider, and itself as the VisibilityProvider) and
        // rawGetStarlarkProvider (the PackageSpecificationInfo).
        b.add_native_arc(VisibilityProvider::shared(public_visibility(), false).to_arc());
        b.add_native_arc(FileProvider::empty());
        b.add_native_arc(package_specification_provider.clone());
        b.put_info(crate::info::freeze_native_info(
            package_specification_provider.as_ref().clone(),
        ));
        PackageGroupConfiguredTarget {
            base: base_of(action_lookup_key, public_visibility()),
            package_specification_provider,
            providers: b.build(),
        }
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    pub fn get_package_specification_provider(&self) -> &Arc<PackageSpecificationProvider> {
        &self.package_specification_provider
    }
}

/// Dummy ConfiguredTarget for environment groups. Contains no functionality, since environment
/// groups are not really first-class Targets.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/EnvironmentGroupConfiguredTarget.java:30 EnvironmentGroupConfiguredTarget
#[derive(Debug)]
pub struct EnvironmentGroupConfiguredTarget {
    pub base: ConfiguredTargetBase,
    providers: TransitiveInfoProviderMap,
}

impl EnvironmentGroupConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/EnvironmentGroupConfiguredTarget.java:33 EnvironmentGroupConfiguredTarget.<init>
    pub fn new(action_lookup_key: ActionLookupKeyRef) -> EnvironmentGroupConfiguredTarget {
        check_state!(
            action_lookup_key.get_configuration_checksum().is_none(),
            "{}",
            action_lookup_key
        );
        let mut b = TransitiveInfoProviderMapBuilder::default();
        b.add_native_arc(VisibilityProvider::shared(private_visibility(), false).to_arc());
        EnvironmentGroupConfiguredTarget {
            base: base_of(action_lookup_key, private_visibility()),
            providers: b.build(),
        }
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }
}

// -------------------------------------------------------------------------------------------
// Alias and merged targets

/// This configured target pretends to be whatever type of target "actual" is, returning its
/// label, transitive info providers and target, but returning its own visibility.
// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:54 AliasConfiguredTarget
#[derive(Debug)]
pub struct AliasConfiguredTarget {
    pub base: ConfiguredTargetBase,
    pub actual: ConfiguredTarget,
    /// Java `overrides` merged over the actual target's providers (overrides win).
    providers: TransitiveInfoProviderMap,
    /// Java `overrides` alone (for `toString`).
    overrides: TransitiveInfoProviderMap,
    config_conditions: Arc<IndexMap<Label, ConfigMatchingProvider>>,
}

impl AliasConfiguredTarget {
    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:56 AliasConfiguredTarget.create
    pub fn create(
        rule_context: &RuleContext,
        actual: ConfiguredTarget,
        visibility: Visibility,
    ) -> AliasConfiguredTarget {
        Self::create_with_overrides(
            rule_context,
            actual,
            visibility,
            TransitiveInfoProviderMap::default(),
        )
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:64 AliasConfiguredTarget.createWithOverrides
    pub fn create_with_overrides(
        rule_context: &RuleContext,
        actual: ConfiguredTarget,
        visibility: Visibility,
        overrides: TransitiveInfoProviderMap,
    ) -> AliasConfiguredTarget {
        let mut all = TransitiveInfoProviderMapBuilder::default();
        all.add_all(&overrides);
        all.add_native(AliasProvider::from_alias_rule(
            rule_context.get_rule(),
            &actual,
        ));
        all.add_native(VisibilityProvider::new(
            visibility.clone(),
            blaze_packages::target::Target::Rule(rule_context.get_rule().clone())
                .is_created_in_symbolic_macro(),
        ));
        if let Some(r) = rule_context.get_required_config_fragments() {
            all.add_native(r);
        }
        Self::new(
            rule_context.get_owner().clone(),
            actual,
            all.build(),
            rule_context.get_config_conditions().clone(),
            visibility,
        )
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:93 AliasConfiguredTarget.<init>
    pub fn new(
        action_lookup_key: ActionLookupKeyRef,
        actual: ConfiguredTarget,
        overrides: TransitiveInfoProviderMap,
        config_conditions: Arc<IndexMap<Label, ConfigMatchingProvider>>,
        visibility: Visibility,
    ) -> AliasConfiguredTarget {
        // Java: getProvider returns the override, else the actual target's provider.
        let mut merged = TransitiveInfoProviderMapBuilder::default();
        merged.add_all(actual.providers());
        merged.add_all(&overrides);
        AliasConfiguredTarget {
            base: base_of(action_lookup_key, visibility),
            actual,
            providers: merged.build(),
            overrides,
            config_conditions,
        }
    }

    /// `toString()`: `MoreObjects.toStringHelper` of the label, the configuration key, the
    /// actual target, the overrides (an `ImmutableClassToInstanceMap`) and the config
    /// conditions.
    ///
    /// PORT: the overrides print `Object.toString()` (`<class>@<identity hash>`) of providers
    /// that have no `toString`; the identity hash of a Java object is assigned per run, Blaze's
    /// stands for it with a hash of the provider's address. `RequiredConfigFragmentsProvider`
    /// (an override only with `--include_config_fragments_provider`) prints its own `toString`.
    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:252 AliasConfiguredTarget.toString
    pub fn to_string_java(&self, label: &Label, configuration_checksum: Option<&str>) -> String {
        let mut overrides = Vec::new();
        for (_key, instance) in self.overrides.entries() {
            let ProviderInstance::Native(provider) = instance else {
                unreachable!(
                    "an Info override of an alias: the overrides are an \
                     ImmutableClassToInstanceMap<TransitiveInfoProvider> \
                     (AliasConfiguredTarget.java:105)"
                );
            };
            // RequiredConfigFragmentsProvider (with --include_config_fragments_provider) overrides
            // toString.
            // Java: com/google/devtools/build/lib/analysis/RequiredConfigFragmentsProvider.java:68 RequiredConfigFragmentsProvider.toString
            if let Some(fragments) = provider
                .as_any()
                .downcast_ref::<crate::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider>()
            {
                overrides.push(format!(
                    "class com.google.devtools.build.lib.analysis.RequiredConfigFragmentsProvider={fragments:?}"
                ));
                continue;
            }
            // Class.toString() of the key, and the value's toString().
            let (key, value_class) = match provider.java_class_name() {
                "AliasProvider" => (
                    "class com.google.devtools.build.lib.analysis.AliasProvider",
                    "com.google.devtools.build.lib.analysis.AliasProvider",
                ),
                "VisibilityProvider" => (
                    "interface com.google.devtools.build.lib.analysis.VisibilityProvider",
                    "com.google.devtools.build.lib.analysis.VisibilityProviderImpl",
                ),
                "LateBoundAliasProvider" => (
                    "class com.google.devtools.build.lib.analysis.AliasProvider$LateBoundAliasProvider",
                    "com.google.devtools.build.lib.analysis.AliasProvider$LateBoundAliasProvider",
                ),
                "BuildSettingProvider" => (
                    "class com.google.devtools.build.lib.analysis.BuildSettingProvider",
                    "com.google.devtools.build.lib.analysis.BuildSettingProvider",
                ),
                other => unreachable!(
                    "override {other} of an alias: AliasConfiguredTarget.java:106-123 \
                     (AliasProvider, VisibilityProviderImpl, RequiredConfigFragmentsProvider) and \
                     LateBoundAlias.java:57-78 (LateBoundAliasProvider, BuildSettingProvider) \
                     close the set"
                ),
            };
            // Object.toString(): getClass().getName() + "@" + Integer.toHexString(hashCode())
            let identity_hash =
                blaze_util::java_class::identity_hash_code_of_address(Arc::as_ptr(&provider)
                    as *const ()
                    as usize);
            overrides.push(format!(
                "{key}={}",
                blaze_util::java_class::object_to_string(value_class, identity_hash)
            ));
        }
        // ImmutableMap<Label, ConfigMatchingProvider>: ConfigMatchingProvider.toString() is its
        // label.
        let config_conditions: Vec<String> = self
            .config_conditions
            .iter()
            .map(|(label, provider)| format!("{label}={}", provider.label()))
            .collect();
        // BuildConfigurationKey.toString(): "BuildConfigurationKey[" + options.checksum() + "]"
        let configuration_key = match configuration_checksum {
            Some(checksum) => format!("BuildConfigurationKey[{checksum}]"),
            None => "null".to_string(),
        };
        format!(
            "AliasConfiguredTarget{{label={label}, configurationKey={configuration_key}, \
             actual={}, overrides={{{}}}, configConditions={{{}}}}}",
            configured_target_to_string(&self.actual),
            overrides.join(", "),
            config_conditions.join(", ")
        )
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:107 AliasConfiguredTarget.getActualNoFollow
    pub fn get_actual_no_follow(&self) -> &ConfiguredTarget {
        &self.actual
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:170 AliasConfiguredTarget.getActual
    pub fn get_actual(&self) -> ConfiguredTarget {
        self.actual.get_actual()
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:176 AliasConfiguredTarget.getOriginalLabel
    pub fn get_original_label(&self) -> Label {
        self.base.lookup_key.get_label().expect("label")
    }

    // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:122 AliasConfiguredTarget.getConfigConditions
    pub fn get_config_conditions(&self) -> &Arc<IndexMap<Label, ConfigMatchingProvider>> {
        &self.config_conditions
    }
}

/// This exception is thrown when the providers of a configured target and the aspects applied to
/// it cannot be merged.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:67 MergedConfiguredTarget.MergingException
#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct MergingException {
    message: String,
}

impl MergingException {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:68 MergedConfiguredTarget.MergingException.<init>
    pub fn new(message: impl Into<String>) -> MergingException {
        MergingException {
            message: message.into(),
        }
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }
}

/// A single dependency with its configured target and aspects merged together.
///
/// This is an ephemeral object created only for the analysis of a single configured target.
/// After that configured target is analyzed, this is thrown away.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:62 MergedConfiguredTarget
#[derive(Debug)]
pub struct MergedConfiguredTarget {
    /// Java passes a null key and `VisibilityProvider.PRIVATE_VISIBILITY` (a placeholder because
    /// this target isn't consumed). PORT: the lookup key slot holds the base target's key; it is
    /// never returned (`ConfiguredTarget::get_lookup_key` fails for a merged target, as Java's).
    pub base: ConfiguredTargetBase,
    /// Java `base`.
    pub base_configured_target: ConfiguredTarget,
    aspects: Vec<ConfiguredAspect>,
    /// Providers that come from any source that isn't a pure pointer to the base rule's
    /// providers.
    ///
    /// Examples include providers from aspects and merged providers that appear in both the base
    /// rule and aspects.
    non_base_providers: TransitiveInfoProviderMap,
    /// The provider lookup view (`getProvider(Class)`): `non_base_providers` over the base
    /// target's providers.
    providers: TransitiveInfoProviderMap,
}

impl MergedConfiguredTarget {
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:89 MergedConfiguredTarget.<init>
    fn new(
        base: ConfiguredTarget,
        aspects: &[ConfiguredAspect],
        non_base_providers: TransitiveInfoProviderMap,
    ) -> MergedConfiguredTarget {
        // Java getProvider(Class): nonBaseProviders first, then the base target.
        let mut providers = TransitiveInfoProviderMapBuilder::default();
        providers.add_all(base.providers());
        providers.add_all(&non_base_providers);
        MergedConfiguredTarget {
            base: base_of(base.raw_lookup_key().clone(), private_visibility()),
            base_configured_target: base,
            aspects: aspects.to_vec(),
            non_base_providers,
            providers: providers.build(),
        }
    }

    pub fn providers(&self) -> &TransitiveInfoProviderMap {
        &self.providers
    }

    /// Java `nonBaseProviders`.
    pub fn get_non_base_providers(&self) -> &TransitiveInfoProviderMap {
        &self.non_base_providers
    }

    /// Java `aspects`.
    pub fn get_aspects(&self) -> &[ConfiguredAspect] {
        &self.aspects
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:105 MergedConfiguredTarget.isCreatedInSymbolicMacro
    pub fn is_created_in_symbolic_macro(&self) -> bool {
        // Technically, like visibility, we can return anything here because this target isn't
        // consumed. If we wanted the correct answer we could obtain it from the base CT's
        // visibility provider.
        false
    }

    /// Java `rawGetStarlarkProvider(Provider.Key)`.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:163 MergedConfiguredTarget.rawGetStarlarkProvider
    pub fn raw_get_starlark_provider(
        &self,
        provider_key: &ProviderKey,
    ) -> Option<OwnedFrozenValue> {
        let provider = self.non_base_providers.get(provider_key).map(|v| v.clone());
        if provider.is_none() {
            return get_info(&self.base_configured_target, provider_key);
        }
        provider
    }

    /// Java `rawGetStarlarkProvider(String)` for every key but `actions` (the `Target` value
    /// handles `actions`; see `target_value`).
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:172 MergedConfiguredTarget.rawGetStarlarkProvider
    pub fn raw_get_starlark_provider_legacy(&self, provider_key: &str) -> Option<OwnedFrozenValue> {
        let provider = self.non_base_providers.get_legacy(provider_key).cloned();
        if provider.is_none() {
            return get_legacy(&self.base_configured_target, provider_key);
        }
        provider
    }

    /// Creates an instance based on a configured target and a set of aspects.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:196 MergedConfiguredTarget.of
    pub fn of(
        base: ConfiguredTarget,
        aspects: &[ConfiguredAspect],
    ) -> Result<ConfiguredTarget, MergingException> {
        if aspects.is_empty() {
            return Ok(base); // If there are no aspects, don't bother with creating a proxy object.
        }

        let mut non_base_providers = TransitiveInfoProviderMapBuilder::default();

        // filesToBuild is special: for native aspects, it is returned in a FileProvider, for
        // Starlark ones, in a DefaultInfo. Furthermore, DefaultInfo is not a "normal" provider on
        // configured targets but is created on demand from FileProvider, etc. So we need to jump
        // through some hoops here.
        let mut files_to_build: Vec<NestedSet<Artifact>> = Vec::new();
        files_to_build.push(
            base.get_provider::<FileProvider>()
                .expect("NullPointerException: FileProvider of the base target")
                .get_files_to_build()
                .clone(),
        );
        for aspect in aspects {
            if let Some(file_provider) = aspect.get_provider::<FileProvider>() {
                files_to_build.push(file_provider.get_files_to_build().clone());
            } else if let Some(default_info_value) = aspect.get(&DEFAULT_INFO.key()) {
                let default_info =
                    default_info::DefaultInfo::from_value(default_info_value.value())
                        .expect("ClassCastException: DefaultInfo");
                if default_info.get_data_runfiles().is_some()
                    || default_info.get_default_runfiles().is_some()
                    || default_info.get_executable().is_some()
                    || default_info.get_files_to_run().is_some()
                {
                    return Err(MergingException::new(
                        "Provider 'DefaultInfo' returned by an aspect not at top level must only \
                         have the 'files' field set",
                    ));
                }

                if let Some(files) = default_info.get_files() {
                    match crate::rule::depsets::depset_to_artifacts(files, "files") {
                        Ok(set) => files_to_build.push(set),
                        Err(_) => {
                            return Err(MergingException::new(
                                "'files' field of 'DefaultInfo' should contain a depset of files",
                            ));
                        }
                    }
                }
            }
        }

        if files_to_build.len() > 1 {
            non_base_providers.add_native_arc(FileProvider::of(
                NestedSetBuilder::from_nested_sets(&files_to_build).build(),
            ));
        }

        // Merge output group providers.
        if let Some(merged_output_group_info) =
            Self::merge_output_group_providers(Some(&base), aspects)?
        {
            non_base_providers.put_output_groups(merged_output_group_info);
        }

        // Merge analysis failures.
        let analysis_failures = Self::get_analysis_failures(&base, aspects);
        if !analysis_failures.is_empty() {
            non_base_providers.put_info(crate::info::freeze_native_info(
                crate::test::analysis_failure_info::AnalysisFailureInfo::for_analysis_failure_sets(
                    analysis_failures,
                ),
            ));
        }

        // Merge extra-actions provider.
        let merged_extra_action_providers =
            ExtraActionArtifactsProvider::merge(&Self::get_all_providers::<
                ExtraActionArtifactsProvider,
            >(&base, aspects));
        non_base_providers.add_native(merged_extra_action_providers);

        // Merge required config fragments provider.
        let required_config_fragment_providers =
            Self::get_all_providers::<RequiredConfigFragmentsProvider>(&base, aspects);
        if !required_config_fragment_providers.is_empty() {
            non_base_providers.add_native(RequiredConfigFragmentsProvider::merge(
                &required_config_fragment_providers,
            ));
        }

        let output_group_info_key = ProviderMapKey::info(OUTPUT_GROUP_INFO.key());
        let analysis_failure_info_key = ProviderMapKey::info(ANALYSIS_FAILURE_INFO.key());
        let file_provider_key = ProviderMapKey::Class(TypeId::of::<FileProvider>());
        let extra_action_artifacts_provider_key =
            ProviderMapKey::Class(TypeId::of::<ExtraActionArtifactsProvider>());
        let required_config_fragments_provider_key =
            ProviderMapKey::Class(TypeId::of::<RequiredConfigFragmentsProvider>());
        let default_info_key = ProviderMapKey::info(DEFAULT_INFO.key());

        for aspect in aspects {
            let providers = aspect.get_providers();
            for (provider_key, instance) in providers.entries() {
                if provider_key == output_group_info_key
                    || provider_key == analysis_failure_info_key
                    || provider_key == file_provider_key
                    || provider_key == extra_action_artifacts_provider_key
                    || provider_key == required_config_fragments_provider_key
                {
                    continue;
                }

                if provider_key == default_info_key {
                    // This was handled when creating FileProvider above.
                    continue;
                }
                match &provider_key {
                    ProviderMapKey::Class(_) => {
                        let ProviderInstance::Native(native) = &instance else {
                            continue;
                        };
                        if base.providers().contains(&provider_key)
                            || non_base_providers.contains(&provider_key)
                        {
                            // Java: "Provider " + providerKey + " provided twice", where
                            // providerKey is the provider's Class (`class <qualified name>`).
                            // PORT: only the simple class name is known.
                            return Err(MergingException::new(format!(
                                "Provider class {} provided twice",
                                native.java_class_name()
                            )));
                        }
                        non_base_providers.put_entry(provider_key, instance);
                    }
                    ProviderMapKey::Legacy(legacy_id) => {
                        if get_legacy(&base, legacy_id).is_some()
                            || non_base_providers.contains(&provider_key)
                        {
                            return Err(MergingException::new(format!(
                                "Provider {legacy_id} provided twice"
                            )));
                        }
                        non_base_providers.put_entry(provider_key, instance);
                    }
                    ProviderMapKey::Info(key) => {
                        // If InstrumentedFilesInfo is on both the base target and an aspect,
                        // ignore the one from the base. Otherwise, sharing implementation between
                        // a rule which returns InstrumentedFilesInfo (e.g. *_library) and a
                        // related aspect (e.g. *_proto_library) can add an implicit brittle
                        // assumption that the underlying rule (e.g. proto_library) does not
                        // return InstrumentedFilesInfo.
                        if (INSTRUMENTED_FILES_INFO.key() != **key
                            && get_info(&base, key).is_some())
                            || non_base_providers.contains(&provider_key)
                        {
                            return Err(MergingException::new(format!(
                                "Provider {key} provided twice"
                            )));
                        }
                        non_base_providers.put_entry(provider_key, instance);
                    }
                }
            }
        }
        Ok(ConfiguredTarget::Merged(Arc::new(
            MergedConfiguredTarget::new(base, aspects, non_base_providers.build()),
        )))
    }

    /// Returns the merged `OutputGroupInfo` (the provider itself when there is only one, as Java's
    /// `OutputGroupInfo.merge` returns it).
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:314 MergedConfiguredTarget.mergeOutputGroupProviders
    fn merge_output_group_providers(
        base: Option<&ConfiguredTarget>,
        aspects: &[ConfiguredAspect],
    ) -> Result<Option<OutputGroupInfo>, MergingException> {
        let mut providers: Vec<OutputGroupInfo> = Vec::new();

        if let Some(base) = base {
            // Java: OutputGroupInfo.get(base).
            if let Some(base_provider) = get_output_groups(base) {
                providers.push(base_provider);
            }
        }

        for configured_aspect in aspects {
            // Java: OutputGroupInfo.get(configuredAspect).
            let Some(aspect_provider) = configured_aspect.get_providers().output_groups() else {
                continue;
            };
            providers.push(aspect_provider);
        }
        Ok(OutputGroupInfo::merge(&providers))
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:335 MergedConfiguredTarget.getAnalysisFailures
    fn get_analysis_failures(
        base: &ConfiguredTarget,
        aspects: &[ConfiguredAspect],
    ) -> Vec<blaze_collect::NestedSet<crate::test::analysis_failure_info::AnalysisFailure>> {
        use crate::test::analysis_failure_info::AnalysisFailureInfo;
        let causes = |info: &starlark::values::OwnedFrozenValue| {
            crate::info::downcast_info::<AnalysisFailureInfo>(info)
                .expect("ClassCastException: AnalysisFailureInfo")
                .get_causes_nested_set()
                .clone()
        };
        let mut analysis_failures = Vec::new();
        if let Some(base_failure_info) = get_info(base, &ANALYSIS_FAILURE_INFO.key()) {
            analysis_failures.push(causes(&base_failure_info));
        }
        for configured_aspect in aspects {
            if let Some(aspect_failure_info) = configured_aspect.get(&ANALYSIS_FAILURE_INFO.key()) {
                analysis_failures.push(causes(&aspect_failure_info));
            }
        }
        analysis_failures
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:352 MergedConfiguredTarget.getAllProviders
    fn get_all_providers<T: TransitiveInfoProvider + Clone>(
        base: &ConfiguredTarget,
        aspects: &[ConfiguredAspect],
    ) -> Vec<T> {
        let mut providers: Vec<T> = Vec::new();
        if let Some(base_provider) = base.get_provider::<T>() {
            providers.push(base_provider.clone());
        }

        for configured_aspect in aspects {
            let Some(aspect_provider) = configured_aspect.get_provider::<T>() else {
                continue;
            };
            providers.push(aspect_provider.clone());
        }
        providers
    }

    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:388 MergedConfiguredTarget.getBaseConfiguredTarget
    pub fn get_base_configured_target(&self) -> &ConfiguredTarget {
        &self.base_configured_target
    }

    /// Java `getProvidersDictForQuery()` reads only the non-base providers.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:376 MergedConfiguredTarget.getProvidersDictForQuery
    pub fn get_providers_for_query(&self) -> &TransitiveInfoProviderMap {
        &self.non_base_providers
    }

    /// Returns only the providers from the aspects.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:398 MergedConfiguredTarget.getAspectsProviders
    pub fn get_aspects_providers(&self) -> Result<TransitiveInfoProviderMap, MergingException> {
        let mut aspects_providers = TransitiveInfoProviderMapBuilder::default();

        // Merge output group providers of aspects only. Filtering the base target output groups
        // from `nonBaseProviders` does not work because some groups like
        // `OutputGroupInfo#Validation` contains artifacts from both base target and aspects.
        if let Some(output_groups) =
            Self::merge_output_group_providers(/* base= */ None, &self.aspects)?
        {
            aspects_providers.put_output_groups(output_groups);
        }

        let output_group_info_key = ProviderMapKey::info(OUTPUT_GROUP_INFO.key());
        let analysis_failure_info_key = ProviderMapKey::info(ANALYSIS_FAILURE_INFO.key());
        let extra_action_artifacts_provider_key =
            ProviderMapKey::Class(TypeId::of::<ExtraActionArtifactsProvider>());
        let required_config_fragments_provider_key =
            ProviderMapKey::Class(TypeId::of::<RequiredConfigFragmentsProvider>());

        // Merge other aspects providers.
        for (provider_key, instance) in self.non_base_providers.entries() {
            if provider_key == output_group_info_key
                || provider_key == analysis_failure_info_key
                || provider_key == extra_action_artifacts_provider_key
                || provider_key == required_config_fragments_provider_key
            {
                continue;
            }
            aspects_providers.put_entry(provider_key, instance);
        }

        Ok(aspects_providers.build())
    }
}

// -------------------------------------------------------------------------------------------
// The `ConfiguredTarget` interface methods shared by all classes.

/// Java `ConfiguredTarget.getLabel()`: an alias reports its actual target's label, a merged
/// target its base's.
// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:132 AliasConfiguredTarget.getLabel
pub fn get_label(ct: &ConfiguredTarget) -> Label {
    match ct {
        ConfiguredTarget::Alias(a) => get_label(&a.actual),
        ConfiguredTarget::Merged(m) => get_label(&m.base_configured_target),
        _ => ct.get_label(),
    }
}

/// Java `getProvider(Class)`.
pub fn get_provider<P: TransitiveInfoProvider>(ct: &ConfiguredTarget) -> Option<&P> {
    ct.providers().get_provider::<P>()
}

/// Java `getProvider(FilesToRunProvider.class)` as a shared handle.
pub fn get_files_to_run_provider(ct: &ConfiguredTarget) -> Option<Arc<FilesToRunProvider>> {
    // PORT: the provider is cheap to clone (a NestedSet and shared handles); Java returns the
    // same object, which only matters for identity-based hashing of the Starlark value.
    get_provider::<FilesToRunProvider>(ct).map(|p| Arc::new(p.clone()))
}

/// Java `getProvider(VisibilityProvider.class)`: the target itself for every
/// `AbstractConfiguredTarget`, or an alias's override.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:104 AbstractConfiguredTarget.getProvider
pub fn get_visibility_provider(ct: &ConfiguredTarget) -> VisibilityProvider {
    if let ConfiguredTarget::Merged(m) = ct {
        // Java: MergedConfiguredTarget.getProvider: nonBaseProviders, then the base target
        // (which is itself a VisibilityProvider).
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/MergedConfiguredTarget.java:131 MergedConfiguredTarget.getProvider
        if let Some(v) = m
            .get_non_base_providers()
            .get_provider::<VisibilityProvider>()
        {
            return v.clone();
        }
        return get_visibility_provider(&m.base_configured_target);
    }
    if let Some(v) = get_provider::<VisibilityProvider>(ct) {
        return v.clone();
    }
    let is_created_in_symbolic_macro = match ct {
        ConfiguredTarget::Rule(r) => r.is_created_in_symbolic_macro(),
        ConfiguredTarget::InputFile(t) => t.is_created_in_symbolic_macro(),
        ConfiguredTarget::OutputFile(t) => t.is_created_in_symbolic_macro(),
        // Package groups are always public, so the answer is irrelevant; environment_group is not
        // allowed in symbolic macros.
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:67 PackageGroupConfiguredTarget.isCreatedInSymbolicMacro
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/EnvironmentGroupConfiguredTarget.java:51 EnvironmentGroupConfiguredTarget.isCreatedInSymbolicMacro
        _ => false,
    };
    let visibility = ct
        .get_visibility()
        .map(|v| v.visibility.clone())
        .unwrap_or_else(private_visibility);
    VisibilityProvider::new(visibility, is_created_in_symbolic_macro)
}

/// Java `get(Provider.Key)`: `DefaultInfo` is built from the target's native providers; other
/// infos come from the provider map (an alias forwards to its actual target).
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:209 AbstractConfiguredTarget.get
// ProviderCollection's `get(BuiltinProvider)`, `get(StarlarkProviderWrapper)` and
// `get(StarlarkProviderIdentifier)` are `get(provider.getKey())`, this function with the key.
// Java: com/google/devtools/build/lib/analysis/ProviderCollection.java:57 ProviderCollection.get
// Java: com/google/devtools/build/lib/analysis/ProviderCollection.java:71 ProviderCollection.get
// Java: com/google/devtools/build/lib/analysis/ProviderCollection.java:84 ProviderCollection.get
// Java: com/google/devtools/build/lib/analysis/configuredtargets/RuleConfiguredTarget.java:265 RuleConfiguredTarget.rawGetStarlarkProvider
pub fn get_info(ct: &ConfiguredTarget, key: &ProviderKey) -> Option<OwnedFrozenValue> {
    if let ConfiguredTarget::Alias(a) = ct {
        // Java: AliasConfiguredTarget.get(Provider.Key) -> actual.get(providerKey).
        return get_info(&a.actual, key);
    }
    if *key == DEFAULT_INFO.key() {
        return Some(get_default_info(ct));
    }
    if let ConfiguredTarget::Merged(m) = ct {
        return m.raw_get_starlark_provider(key);
    }
    // The provider map: a package group holds its PackageSpecificationProvider, an environment
    // group nothing.
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:73 PackageGroupConfiguredTarget.rawGetStarlarkProvider
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/EnvironmentGroupConfiguredTarget.java:39 EnvironmentGroupConfiguredTarget.rawGetStarlarkProvider
    ct.providers().get(key).map(|v| v.clone())
}

/// Whether [`get_info`] has a value.
pub fn has_info(ct: &ConfiguredTarget, key: &ProviderKey) -> bool {
    match ct {
        ConfiguredTarget::Alias(a) => has_info(&a.actual, key),
        _ if *key == DEFAULT_INFO.key() => true,
        ConfiguredTarget::Merged(m) => {
            m.non_base_providers.contains_info(key) || has_info(&m.base_configured_target, key)
        }
        _ => ct.providers().contains_info(key),
    }
}

/// Java `OutputGroupInfo.get(TransitiveInfoCollection)`: [`get_info`] of its key, without making a
/// Starlark value.
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:132 OutputGroupInfo.get
pub fn get_output_groups(ct: &ConfiguredTarget) -> Option<OutputGroupInfo> {
    match ct {
        ConfiguredTarget::Alias(a) => get_output_groups(&a.actual),
        ConfiguredTarget::Merged(m) => m
            .non_base_providers
            .output_groups()
            .or_else(|| get_output_groups(&m.base_configured_target)),
        _ => ct.providers().output_groups(),
    }
}

/// Java `DefaultInfo.build(this)` (a `DelegatingDefaultInfo`).
// Java: com/google/devtools/build/lib/analysis/DefaultInfo.java:72 DefaultInfo.build
pub fn get_default_info(ct: &ConfiguredTarget) -> OwnedFrozenValue {
    if let ConfiguredTarget::Alias(a) = ct {
        return get_default_info(&a.actual);
    }
    let files_to_build = get_provider::<FileProvider>(ct)
        .map(|p| p.get_files_to_build().clone())
        .unwrap_or_else(|| NestedSetBuilder::empty_set(Order::STABLE_ORDER));
    default_info::delegating(
        files_to_build,
        get_files_to_run_provider(ct),
        get_provider::<RunfilesProvider>(ct).cloned(),
    )
}

/// Allocates Java `DefaultInfo.build(this)` directly on `heap` without creating a separate
/// per-target `FrozenHeap`.
// PORT: no Java counterpart (performance, baab60e9): `DefaultInfo.build(this)` allocated on the
// caller's heap.
pub fn get_default_info_on_heap<'v>(
    ct: &ConfiguredTarget,
    heap: starlark::values::Heap<'v>,
) -> starlark::values::Value<'v> {
    if let ConfiguredTarget::Alias(a) = ct {
        return get_default_info_on_heap(&a.actual, heap);
    }
    let files_to_build = get_provider::<FileProvider>(ct)
        .map(|p| p.get_files_to_build().clone())
        .unwrap_or_else(|| NestedSetBuilder::empty_set(Order::STABLE_ORDER));
    default_info::delegating_on_heap(
        heap,
        files_to_build,
        get_files_to_run_provider(ct),
        get_provider::<RunfilesProvider>(ct).cloned(),
    )
}

/// Java `get(String providerKey)`: "files", "default_runfiles", "data_runfiles" and
/// "files_to_run" are the fields of the default provider (`DefaultInfo.build(this)`),
/// "output_groups" the target's `OutputGroupInfo`; any other key is the target's
/// `rawGetStarlarkProvider(String)`. An alias forwards to its actual target. A merged target is an
/// `AbstractConfiguredTarget` too, so the switch comes before its own
/// `rawGetStarlarkProvider(String)`; `MergedConfiguredTarget.of`'s "provided twice" check of a
/// legacy key (`base.get(legacyId)`) goes through this switch as well.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:217 AbstractConfiguredTarget.get
// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:182 AliasConfiguredTarget.get
pub fn get_legacy(ct: &ConfiguredTarget, key: &str) -> Option<OwnedFrozenValue> {
    if let ConfiguredTarget::Alias(a) = ct {
        return get_legacy(&a.actual, key);
    }
    match key {
        // Java: AbstractConfiguredTarget.FILES_FIELD, DEFAULT_RUNFILES_FIELD, DATA_RUNFILES_FIELD
        // and FilesToRunProvider.STARLARK_NAME.
        "files" | "default_runfiles" | "data_runfiles" | "files_to_run" => {
            return default_provider_field(ct, key);
        }
        // Java: OutputGroupInfo.STARLARK_NAME -> get(OutputGroupInfo.STARLARK_CONSTRUCTOR).
        "output_groups" => return get_info(ct, &OUTPUT_GROUP_INFO.key()),
        _ => {}
    }
    match ct {
        ConfiguredTarget::Alias(_) => unreachable!("an alias forwarded above"),
        ConfiguredTarget::Merged(m) => m.raw_get_starlark_provider_legacy(key),
        // Package and environment groups have no legacy keys.
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/PackageGroupConfiguredTarget.java:82 PackageGroupConfiguredTarget.rawGetStarlarkProvider
        // Java: com/google/devtools/build/lib/analysis/configuredtargets/EnvironmentGroupConfiguredTarget.java:45 EnvironmentGroupConfiguredTarget.rawGetStarlarkProvider
        _ => ct.providers().get_legacy(key).cloned(),
    }
}

/// The default-provider arms of [`get_legacy`]: `getDefaultProvider().getFiles()`,
/// `.getDefaultRunfiles()`, `.getDataRunfiles()` and `.getFilesToRun()` of the target's
/// `DelegatingDefaultInfo` ([`get_default_info`]), as frozen values. `getFilesToRun()` is null
/// (`None`) for a target without a `FilesToRunProvider`.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:219 AbstractConfiguredTarget.get
// Java: com/google/devtools/build/lib/analysis/DefaultInfo.java:153 DefaultInfo.DelegatingDefaultInfo.getFiles
fn default_provider_field(ct: &ConfiguredTarget, key: &str) -> Option<OwnedFrozenValue> {
    let default_provider = get_default_info(ct);
    let info = downcast_info::<default_info::FrozenDefaultInfo>(&default_provider)
        .expect("DefaultInfo.build returns a DefaultInfo");
    match key {
        "files" => match info.data() {
            default_info::DefaultInfoData::Delegating { files_to_build, .. } => {
                Some(crate::rule::depsets::artifacts_to_depset(files_to_build))
            }
            default_info::DefaultInfoData::Default { .. } => {
                unreachable!("DefaultInfo.build returns a DelegatingDefaultInfo")
            }
        },
        "default_runfiles" => info.get_default_runfiles().map(|r| {
            crate::info::freeze_native_info(
                crate::providers::starlark_runfiles::StarlarkRunfiles::new(r),
            )
        }),
        "data_runfiles" => info.get_data_runfiles().map(|r| {
            crate::info::freeze_native_info(
                crate::providers::starlark_runfiles::StarlarkRunfiles::new(r),
            )
        }),
        "files_to_run" => info
            .get_files_to_run()
            .map(|p| crate::info::freeze_native_info(p.as_ref().clone())),
        other => unreachable!("not a default provider field: {other}"),
    }
}

/// The providers a configured target has, as an advertised provider set (builtin providers by
/// Java simple class name, Starlark providers by key), for `RequiredProviders` checks.
fn advertised_set_of(ct: &ConfiguredTarget) -> AdvertisedProviderSet {
    let mut b = AdvertisedProviderSet::builder();
    // Every AbstractConfiguredTarget is a VisibilityProvider.
    b.add_builtin("VisibilityProvider");
    for (k, v) in ct.providers().entries() {
        match (k, v) {
            (ProviderMapKey::Class(_), ProviderInstance::Native(p)) => {
                b.add_builtin(p.java_class_name());
            }
            (ProviderMapKey::Info(key), _) => {
                b.add_starlark(StarlarkProviderIdentifier::for_key((*key).clone()));
            }
            _ => {}
        }
    }
    b.add_starlark(StarlarkProviderIdentifier::for_key(DEFAULT_INFO.key()));
    b.build()
}

/// Java `TransitiveInfoCollection.satisfies(RequiredProviders)`.
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoCollection.java:89 TransitiveInfoCollection.satisfies
pub fn satisfies(ct: &ConfiguredTarget, required_providers: &RequiredProviders) -> bool {
    let set = advertised_set_of(ct);
    required_providers.is_satisfied_by_predicates(
        &|name: &String| set.get_builtin_providers().contains(name),
        &|id: &StarlarkProviderIdentifier| set.get_starlark_providers().contains(id),
    )
}

/// Java `TransitiveInfoCollection.missingProviders(RequiredProviders)`.
// Java: com/google/devtools/build/lib/analysis/TransitiveInfoCollection.java:101 TransitiveInfoCollection.missingProviders
pub fn missing_providers(
    ct: &ConfiguredTarget,
    required_providers: &RequiredProviders,
) -> RequiredProviders {
    required_providers.get_missing(&advertised_set_of(ct))
}

/// Whether the target has the native provider with the given Java simple class name.
pub fn has_builtin_provider_named(ct: &ConfiguredTarget, name: &str) -> bool {
    advertised_set_of(ct).get_builtin_providers().contains(name)
}

/// Java `getRuleClassString()` ("" for non-rules).
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:236 AbstractConfiguredTarget.getRuleClassString
pub fn get_rule_class_string(ct: &ConfiguredTarget) -> String {
    match ct {
        ConfiguredTarget::Rule(r) => r.get_rule_class_string().to_owned(),
        ConfiguredTarget::Merged(m) => get_rule_class_string(&m.base_configured_target),
        _ => String::new(),
    }
}

/// Java `toString()`: `ConfiguredTarget(<label>, <config checksum>)`.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:98 AbstractConfiguredTarget.toString
pub fn to_string(ct: &ConfiguredTarget) -> String {
    match ct {
        ConfiguredTarget::InputFile(_) => format!("InputFileConfiguredTarget({})", ct.get_label()),
        _ => format!(
            "ConfiguredTarget({}, {})",
            ct.get_label(),
            ct.get_configuration_checksum()
                .unwrap_or_else(|| "null".to_owned())
        ),
    }
}

/// Keeps `RuleErrorConsumer` in scope for trait method calls on the rule context.
#[allow(unused)]
fn _uses(_: &dyn RuleErrorConsumer, _: &dyn AttributeMap, _: &dyn RuleOrMacroInstance) {}

/// The visibility of a configured target's base (for callers holding the struct).
pub fn base_visibility(base: &ConfiguredTargetBase) -> Visibility {
    visibility_of(base)
}

/// A configured target as a Starlark `Target` value.
///
/// Java reads `--incompatible_disable_target_default_provider_fields` from the semantics of the
/// thread that accesses a field (`AbstractConfiguredTarget.getValue(semantics, name)`). A
/// `StarlarkValue::get_attr` has no thread, so the value carries the flag of the semantics it was
/// created under: the analysis semantics of the rule (or subrule) whose `ctx` exposes it. Every
/// analysis thread of one build has the same `BuildLanguageOptions`, so the value equals Java's.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:131 AbstractConfiguredTarget.getValue
pub fn target_to_starlark<'v>(
    target: &ConfiguredTarget,
    heap: starlark::values::Heap<'v>,
    semantics: &blaze_starlark::semantics::StarlarkSemantics,
) -> starlark::values::Value<'v> {
    heap.alloc(target_value::StarlarkTarget::new(
        target.clone(),
        semantics.incompatible_disable_target_default_provider_fields,
    ))
}

/// The configured target of a Starlark `Target` value.
pub fn target_from_starlark(v: starlark::values::Value) -> Option<ConfiguredTarget> {
    target_value::StarlarkTarget::configured_target_of(v).cloned()
}

/// `ConfiguredTarget.toString()`.
// Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:111 AbstractConfiguredTarget.toString
// Java: com/google/devtools/build/lib/analysis/configuredtargets/InputFileConfiguredTarget.java:105 InputFileConfiguredTarget.toString
pub fn configured_target_to_string(configured_target: &ConfiguredTarget) -> String {
    match configured_target {
        ConfiguredTarget::InputFile(_) => {
            format!(
                "InputFileConfiguredTarget({})",
                configured_target.get_label()
            )
        }
        // `toStringHelper.add("label", actionLookupKey.getLabel())`: the alias's own label.
        // Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:252 AliasConfiguredTarget.toString
        ConfiguredTarget::Alias(alias) => alias.to_string_java(
            &alias.get_original_label(),
            configured_target.get_configuration_checksum().as_deref(),
        ),
        _ => format!(
            "ConfiguredTarget({}, {})",
            configured_target.get_label(),
            configured_target
                .get_configuration_checksum()
                .unwrap_or_else(|| "null".to_string())
        ),
    }
}
