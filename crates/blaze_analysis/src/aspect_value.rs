//! Port of `analysis/AspectValue.java` (with `AspectValueWithTransitivePackages`,
//! `AspectValueForAlias` and `AspectValueWithTransitivePackagesForAlias`).

use std::fmt;

use blaze_actions::ActionRef;
use blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata;
use blaze_collect::NestedSet;
use blaze_packages::aspect::Aspect;

use crate::aspect_key_creator::AspectKey;
use crate::configured_aspect::ConfiguredAspect;
use crate::provider_map::TransitiveInfoProviderMap;

/// An aspect in the context of the Skyframe graph (the value of `ASPECT`).
///
/// PORT: Java's four classes are one struct: `key` and `transitive_packages` are set for the
/// `...WithTransitivePackages` classes, `for_alias` for the `...ForAlias` ones. `clear()`
/// (`--discard_analysis_cache`) empties the aspect, the providers, the key and the transitive
/// packages as Java's fields; a reader of a cleared part fails loudly.
// Java: com/google/devtools/build/lib/analysis/AspectValue.java:34 AspectValue
pub struct AspectValue {
    /// Java `BasicActionLookupValue.actions`.
    actions: Vec<ActionRef>,
    /// `None` only after `clear(true)`.
    aspect: parking_lot::RwLock<Option<Aspect>>,
    /// `None` only after `clear(true)`.
    providers: parking_lot::RwLock<Option<std::sync::Arc<TransitiveInfoProviderMap>>>,
    /// We store this in a boolean because the aspect variable from which it comes may be cleared
    /// to save memory.
    writes_output_to_master_log: bool,
    /// Java `AspectValueWithTransitivePackages.key` (`None` after `clear`).
    key: parking_lot::RwLock<Option<AspectKey>>,
    /// Java `AspectValueWithTransitivePackages.transitivePackages` (`None` after `clear`).
    transitive_packages: parking_lot::RwLock<Option<NestedSet<RepoMappingPackageMetadata>>>,
    /// Java `instanceof AspectValueWithTransitivePackages` (the class, which `clear` keeps).
    with_transitive_packages: bool,
    /// Java `instanceof AspectValueForAlias || instanceof AspectValueWithTransitivePackagesForAlias`.
    for_alias: bool,
}

impl AspectValue {
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:37 AspectValue.create
    pub fn create(
        key: AspectKey,
        aspect: Aspect,
        configured_aspect: &ConfiguredAspect,
        transitive_packages: Option<NestedSet<RepoMappingPackageMetadata>>,
    ) -> AspectValue {
        Self::new(
            key,
            aspect,
            configured_aspect,
            transitive_packages,
            /* for_alias= */ false,
        )
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:47 AspectValue.createForAlias
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:185 AspectValue.AspectValueForAlias.<init>
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:189 AspectValue.AspectValueForAlias.<init>
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:201 AspectValue.AspectValueWithTransitivePackagesForAlias.<init>
    pub fn create_for_alias(
        key: AspectKey,
        aspect: Aspect,
        configured_aspect: &ConfiguredAspect,
        transitive_packages: Option<NestedSet<RepoMappingPackageMetadata>>,
    ) -> AspectValue {
        Self::new(
            key,
            aspect,
            configured_aspect,
            transitive_packages,
            /* for_alias= */ true,
        )
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:67 AspectValue.<init>
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:149 AspectValue.AspectValueWithTransitivePackages.<init>
    fn new(
        key: AspectKey,
        aspect: Aspect,
        configured_aspect: &ConfiguredAspect,
        transitive_packages: Option<NestedSet<RepoMappingPackageMetadata>>,
        for_alias: bool,
    ) -> AspectValue {
        let writes_output_to_master_log = aspect
            .get_definition()
            .get_attributes()
            .contains_key("$print_to_master_log");
        // Java: `transitivePackages == null ? new AspectValue(...) : new
        // AspectValueWithTransitivePackages(key, ...)`.
        let key = transitive_packages.as_ref().map(|_| key);
        AspectValue {
            actions: configured_aspect.get_actions().to_vec(),
            aspect: parking_lot::RwLock::new(Some(aspect)),
            providers: parking_lot::RwLock::new(Some(std::sync::Arc::new(
                configured_aspect.get_providers().clone(),
            ))),
            writes_output_to_master_log,
            with_transitive_packages: transitive_packages.is_some(),
            key: parking_lot::RwLock::new(key),
            transitive_packages: parking_lot::RwLock::new(transitive_packages),
            for_alias,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:87 AspectValue.getKeyForTransitivePackageTracking
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:165 AspectValue.AspectValueWithTransitivePackages.getKeyForTransitivePackageTracking
    pub fn get_key_for_transitive_package_tracking(&self) -> AspectKey {
        if !self.with_transitive_packages {
            panic!(
                "UnsupportedOperationException: Only supported if transitive packages are tracked."
            );
        }
        self.key
            .read()
            .clone()
            .unwrap_or_else(|| panic!("IllegalStateException: the key of a cleared AspectValue"))
    }

    /// PORT: Java returns null after `clear(true)`; a reader of a cleared value fails here.
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:91 AspectValue.getAspect
    pub fn get_aspect(&self) -> Aspect {
        self.aspect.read().clone().unwrap_or_else(|| {
            panic!("IllegalStateException: the aspect of a cleared AspectValue was read")
        })
    }

    /// PORT: as [`Self::get_aspect`].
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:96 AspectValue.getProviders
    pub fn get_providers(&self) -> std::sync::Arc<TransitiveInfoProviderMap> {
        self.providers.read().clone().unwrap_or_else(|| {
            panic!("IllegalStateException: the providers of a cleared AspectValue were read")
        })
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:105 AspectValue.isCleared
    pub fn is_cleared(&self) -> bool {
        self.aspect.read().is_none()
    }

    /// Clears data from this value (`--discard_analysis_cache`): the aspect and the providers
    /// if `clear_everything`; for the `...WithTransitivePackages` classes also the transitive
    /// packages and the key. The actions stay.
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:115 AspectValue.clear
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:170 AspectValue.AspectValueWithTransitivePackages.clear
    pub fn clear(&self, clear_everything: bool) {
        if clear_everything {
            *self.aspect.write() = None;
            *self.providers.write() = None;
        }
        if self.with_transitive_packages {
            *self.transitive_packages.write() = None;
            *self.key.write() = None;
        }
    }

    /// Java `BasicActionLookupValue.getActions()`.
    // Java: com/google/devtools/build/lib/actions/BasicActionLookupValue.java:33 BasicActionLookupValue.getActions
    pub fn get_actions(&self) -> &[ActionRef] {
        &self.actions
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:100 AspectValue.getWritesOutputToMasterLog
    pub fn get_writes_output_to_master_log(&self) -> bool {
        self.writes_output_to_master_log
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:124 AspectValue.getTransitivePackages
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:160 AspectValue.AspectValueWithTransitivePackages.getTransitivePackages
    pub fn get_transitive_packages(&self) -> Option<NestedSet<RepoMappingPackageMetadata>> {
        self.transitive_packages.read().clone()
    }

    /// Java `getConfiguredObject()`: the value itself, as a `ProviderCollection` (a
    /// `ConfiguredAspect`).
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:129 AspectValue.getConfiguredObject
    pub fn get_configured_object(self: &std::sync::Arc<Self>) -> ConfiguredAspect {
        ConfiguredAspect::Value(crate::configured_aspect::AspectValueView::new(self.clone()))
    }

    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:210 AspectValue.isForAliasTarget
    pub fn is_for_alias_target(aspect_value: &AspectValue) -> bool {
        aspect_value.for_alias
    }

    /// Java's class simple name (`MoreObjects.toStringHelper(this)`).
    fn java_class_simple_name(&self) -> &'static str {
        match (self.with_transitive_packages, self.for_alias) {
            (false, false) => "AspectValue",
            (true, false) => "AspectValueWithTransitivePackages",
            (false, true) => "AspectValueForAlias",
            (true, true) => "AspectValueWithTransitivePackagesForAlias",
        }
    }
}

impl fmt::Debug for AspectValue {
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:134 AspectValue.getStringHelper
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:177 AspectValue.AspectValueWithTransitivePackages.getStringHelper
    // PORT: the actions and providers print with their Rust `Debug` forms.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{{actions={:?}, aspect=Aspect {}, providers={:?}",
            self.java_class_simple_name(),
            self.actions,
            self.aspect
                .read()
                .as_ref()
                .map(|a| a.get_descriptor().to_string())
                .unwrap_or_else(|| "null".to_owned()),
            self.providers.read()
        )?;
        if self.with_transitive_packages {
            write!(
                f,
                ", key={}, transitivePackages={:?}",
                self.key
                    .read()
                    .as_ref()
                    .map(|k| format!("{k:?}"))
                    .unwrap_or_else(|| "null".to_owned()),
                self.transitive_packages.read()
            )?;
        }
        f.write_str("}")
    }
}

impl fmt::Display for AspectValue {
    /// `MoreObjects.toStringHelper(this)`: the class's simple name and the fields of
    /// `getStringHelper`. `TransitiveInfoProviderMapImpl` has no `toString` (`Object.toString`).
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:139 AspectValue.toString
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:134 AspectValue.getStringHelper
    // Java: com/google/devtools/build/lib/analysis/AspectValue.java:177 AspectValue.AspectValueWithTransitivePackages.getStringHelper
    // Java: com/google/devtools/build/lib/actions/BasicActionLookupValue.java:38 BasicActionLookupValue.getStringHelper
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let actions: Vec<String> = self.actions.iter().map(|a| a.to_string_java()).collect();
        let aspect = match self.aspect.read().as_ref() {
            // Java: com/google/devtools/build/lib/packages/Aspect.java:114 Aspect.toString
            Some(a) => format!("Aspect {}", a.get_descriptor()),
            None => "null".to_owned(),
        };
        let providers = match self.providers.read().as_ref() {
            Some(p) => crate::java_hash_codes::object_to_string(
                "com.google.devtools.build.lib.analysis.TransitiveInfoProviderMapImpl",
                &**p,
            ),
            None => "null".to_owned(),
        };
        write!(
            f,
            "{}{{actions=[{}], aspect={aspect}, providers={providers}",
            self.java_class_simple_name(),
            actions.join(", ")
        )?;
        if self.with_transitive_packages {
            let key = match self.key.read().as_ref() {
                Some(k) => k.to_string(),
                None => "null".to_owned(),
            };
            let transitive_packages = match self.transitive_packages.read().as_ref() {
                None => "null".to_owned(),
                Some(packages) => nested_set_to_string(
                    &packages
                        .to_list()
                        .iter()
                        .map(|p| package_metadata_to_string(p.metadata()))
                        .collect::<Vec<_>>(),
                ),
            };
            write!(f, ", key={key}, transitivePackages={transitive_packages}")?;
        }
        f.write_str("}")
    }
}

/// `NestedSet.toString` of a set whose `toList()` gives `elements` (as their `toString`s): the
/// list's `toString`, truncated after `MAX_ELEMENTS_TO_STRING` elements.
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:565 NestedSet.toString
fn nested_set_to_string(elements: &[String]) -> String {
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:562 NestedSet.MAX_ELEMENTS_TO_STRING
    const MAX_ELEMENTS_TO_STRING: usize = 1_000_000;
    if elements.len() <= MAX_ELEMENTS_TO_STRING {
        return format!("[{}]", elements.join(", "));
    }
    format!(
        "[{}] (truncated, full size {})",
        elements[..MAX_ELEMENTS_TO_STRING].join(", "),
        elements.len()
    )
}

/// The record's `toString`: `Metadata[<component>=<value>, ...]` in declaration order.
/// `Optional.toString` is `Optional[<value>]` or `Optional.empty`; `RootedPath.toString` is
/// `[<root>]/[<relative path>]`.
// Java: com/google/devtools/build/lib/packages/Package.java:1389 Package.Metadata
fn package_metadata_to_string(m: &blaze_packages::package::PackageMetadata) -> String {
    use blaze_packages::package::ConfigSettingVisibilityPolicy;
    let optional = |v: &Option<String>| match v {
        Some(v) => format!("Optional[{v}]"),
        None => "Optional.empty".to_owned(),
    };
    // Java: com/google/devtools/build/lib/packages/Package.java:113 Package.ConfigSettingVisibilityPolicy
    let policy = match m.config_setting_visibility_policy {
        None => "null",
        Some(ConfigSettingVisibilityPolicy::LegacyOff) => "LEGACY_OFF",
        Some(ConfigSettingVisibilityPolicy::DefaultPublic) => "DEFAULT_PUBLIC",
        Some(ConfigSettingVisibilityPolicy::DefaultStandard) => "DEFAULT_STANDARD",
    };
    format!(
        "Metadata[packageIdentifier={}, buildFilename={}, buildFileLabel={}, workspaceName={}, \
         repositoryMapping={}, associatedModuleName={}, associatedModuleVersion={}, \
         configSettingVisibilityPolicy={policy}, succinctTargetNotFoundErrors={}, sourceRoot={}]",
        m.package_identifier,
        m.build_filename,
        m.build_file_label,
        m.workspace_name,
        m.repository_mapping,
        optional(&m.associated_module_name),
        optional(&m.associated_module_version),
        m.succinct_target_not_found_errors,
        m.source_root
    )
}

/// Registers the value's `debugPrint` for `blaze dump --skyframe=value` (its `toString`).
pub fn register_debug_print() {
    blaze_skyframe::dump::register_to_string::<AspectValue>(|v| v.to_string());
}

/// Port of `src/test/java/.../analysis/AspectValueTest.java`. Expected values come from the Java
/// test.
#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::hash::{Hash, Hasher};
    use std::sync::Arc;

    use blaze_build_config::build_configuration_key::BuildConfigurationKey;
    use blaze_cmdline::Label;
    use blaze_packages::aspect::{
        AspectClass, AspectDefinition, AspectDescriptor, AspectParameters, NativeAspectClass,
    };

    use crate::aspect_key_creator::{AspectKey, AspectKeyCreator};
    use crate::configured_target_key::ConfiguredTargetKey;

    /// Java `TestAspects.ATTRIBUTE_ASPECT` (`AttributeAspect`) and `EXTRA_ATTRIBUTE_ASPECT`
    /// (`new ExtraAttributeAspect("//extra", false)`): singleton native aspect classes, named by
    /// `getName()`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:579 TestAspects.ATTRIBUTE_ASPECT
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:409 TestAspects.EXTRA_ATTRIBUTE_ASPECT
    struct TestAspectClass(&'static str);

    /// `ExtraAttributeAspect.getName()` of `EXTRA_ATTRIBUTE_ASPECT`: `"%s_%s_%s"` of the class's
    /// simple name, the dep label's canonical form and `applyToFiles`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:470 TestAspects.ExtraAttributeAspect.getName
    const EXTRA_ATTRIBUTE_ASPECT_NAME: &str = "ExtraAttributeAspect_//extra:extra_false";

    impl NativeAspectClass for TestAspectClass {
        fn get_name(&self) -> &str {
            self.0
        }

        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:626 TestAspects.AttributeAspect.getDefinition
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:475 TestAspects.ExtraAttributeAspect.getDefinition
        fn get_definition(&self, _aspect_parameters: &AspectParameters) -> Arc<AspectDefinition> {
            use blaze_packages::aspect::aspect_propagation_edges_supplier::create_for_attr_aspects;
            let aspect_class = AspectClass::Native(Arc::new(TestAspectClass(self.0)));
            let mut builder = AspectDefinition::builder(aspect_class);
            if self.0 == EXTRA_ATTRIBUTE_ASPECT_NAME {
                // .add(attr("$dep", LABEL).value(depLabel)).applyToFiles(applyToFiles)
                // .advertiseProvider(ImmutableList.of(forKey(PROVIDER.getKey())))
                let dep_label = Label::parse_canonical("//extra").unwrap();
                builder.add_builder(
                    blaze_packages::attribute::attribute::attr(
                        "$dep",
                        blaze_packages::types::Type::Label,
                    )
                    .value(Some(blaze_packages::types::AttrValue::Label(dep_label))),
                );
                builder.apply_to_files(false);
                // ExtraAttributeAspect.PROVIDER: key (keyForBuild(FAKE_LABEL), "Provider").
                builder.advertise_provider(&[
                    blaze_packages::rule_class::StarlarkProviderIdentifier::for_key(
                        blaze_packages::rule_class::ProviderKey::Starlark {
                            extension_label: Label::parse_canonical("//fake/label.bzl").unwrap(),
                            exported_name: "Provider".to_owned(),
                        },
                    ),
                ]);
            } else {
                // .propagateToAttributes(createAttrAspects(ImmutableList.of("foo")))
                let supplier = starlark::environment::Module::with_temp_heap(|module| {
                    let attr_aspects = module
                        .heap()
                        .alloc(starlark::values::list::AllocList(["foo"]));
                    create_for_attr_aspects(
                        attr_aspects,
                        None,
                        &Arc::new(blaze_starlark::StarlarkSemantics::default()),
                    )
                    .unwrap_or_else(|e| panic!("IllegalStateException: {e}"))
                });
                builder.propagate_to_attributes(supplier);
            }
            builder.build()
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    fn create_key(
        label: &Label,
        base_configuration: &Option<BuildConfigurationKey>,
        aspect_class: &AspectClass,
        parameters: &AspectParameters,
    ) -> AspectKey {
        AspectKeyCreator::create_aspect_key_no_base_keys(
            AspectDescriptor::of(aspect_class.clone(), parameters.clone()),
            ConfiguredTargetKey::builder()
                .set_label(label.clone())
                .set_configuration_key(base_configuration.clone())
                .build(),
        )
    }

    fn create_derived_key(
        label: &Label,
        base_configuration: &Option<BuildConfigurationKey>,
        aspect_class1: &AspectClass,
        parameters1: &AspectParameters,
        aspect_class2: &AspectClass,
        parameters2: &AspectParameters,
    ) -> AspectKey {
        let base_key = create_key(label, base_configuration, aspect_class1, parameters1);
        AspectKeyCreator::create_aspect_key(
            AspectDescriptor::of(aspect_class2.clone(), parameters2.clone()),
            vec![base_key],
            ConfiguredTargetKey::builder()
                .set_label(label.clone())
                .set_configuration_key(base_configuration.clone())
                .build(),
        )
    }

    fn hash_of(k: &AspectKey) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        k.hash(&mut h);
        h.finish()
    }

    /// Guava `EqualsTester`: members of a group are equal (with equal hashes), members of
    /// different groups are not.
    fn test_equals(groups: &[Vec<AspectKey>]) {
        for (i, group) in groups.iter().enumerate() {
            for a in group {
                for b in group {
                    assert_eq!(a, b);
                    assert_eq!(hash_of(a), hash_of(b));
                }
                for (j, other) in groups.iter().enumerate() {
                    if i != j {
                        for b in other {
                            assert_ne!(a, b, "{a:?} vs {b:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn key_equality() {
        // PORT: Java uses the target and exec configurations of an AnalysisTestCase build; any
        // two distinct configuration keys exercise the same equality.
        let c1: Option<BuildConfigurationKey> = Some(BuildConfigurationKey::create(Arc::new(
            blaze_build_config::transitions::EMPTY_OPTIONS.clone(),
        )));
        let c2: Option<BuildConfigurationKey> = None;
        let l1 = Label::parse_canonical("//a:l1").unwrap();
        let l1b = Label::parse_canonical("//a:l1").unwrap();
        let l2 = Label::parse_canonical("//a:l2").unwrap();
        let mut b = AspectParameters::builder();
        b.add_attribute("foo", "bar");
        let i1 = b.build();
        let mut b = AspectParameters::builder();
        b.add_attribute("foo", "bar");
        let i1b = b.build();
        let mut b = AspectParameters::builder();
        b.add_attribute("foo", "baz");
        let i2 = b.build();
        let attribute_aspect: Arc<dyn NativeAspectClass> =
            Arc::new(TestAspectClass("AttributeAspect"));
        let a1 = AspectClass::Native(attribute_aspect.clone());
        let a1b = AspectClass::Native(attribute_aspect);
        let a2 = AspectClass::Native(Arc::new(TestAspectClass(EXTRA_ATTRIBUTE_ASPECT_NAME)));

        // label: //a:l1 or //a:l2
        // baseConfiguration: target or exec
        // aspect: Attribute or ExtraAttribute
        // parameters: bar or baz

        let k = create_key;
        test_equals(&[
            vec![
                k(&l1, &c1, &a1, &i1),
                k(&l1, &c1, &a1, &i1b),
                k(&l1, &c1, &a1b, &i1),
                k(&l1, &c1, &a1b, &i1b),
                k(&l1b, &c1, &a1, &i1),
                k(&l1b, &c1, &a1, &i1b),
                k(&l1b, &c1, &a1b, &i1),
                k(&l1b, &c1, &a1b, &i1b),
            ],
            vec![
                k(&l1, &c1, &a1, &i2),
                k(&l1, &c1, &a1b, &i2),
                k(&l1b, &c1, &a1, &i2),
                k(&l1b, &c1, &a1b, &i2),
            ],
            vec![
                k(&l1, &c1, &a2, &i1),
                k(&l1, &c1, &a2, &i1b),
                k(&l1b, &c1, &a2, &i1),
                k(&l1b, &c1, &a2, &i1b),
            ],
            vec![k(&l1, &c1, &a2, &i2), k(&l1b, &c1, &a2, &i2)],
            vec![
                k(&l1, &c2, &a1, &i1),
                k(&l1, &c2, &a1, &i1b),
                k(&l1, &c2, &a1b, &i1),
                k(&l1, &c2, &a1b, &i1b),
                k(&l1b, &c2, &a1, &i1),
                k(&l1b, &c2, &a1, &i1b),
                k(&l1b, &c2, &a1b, &i1),
                k(&l1b, &c2, &a1b, &i1b),
            ],
            vec![
                k(&l1, &c2, &a1, &i2),
                k(&l1, &c2, &a1b, &i2),
                k(&l1b, &c2, &a1, &i2),
                k(&l1b, &c2, &a1b, &i2),
            ],
            vec![
                k(&l1, &c2, &a2, &i1),
                k(&l1, &c2, &a2, &i1b),
                k(&l1b, &c2, &a2, &i1),
                k(&l1b, &c2, &a2, &i1b),
            ],
            vec![k(&l1, &c2, &a2, &i2), k(&l1b, &c2, &a2, &i2)],
            vec![
                k(&l2, &c1, &a1, &i1),
                k(&l2, &c1, &a1, &i1b),
                k(&l2, &c1, &a1b, &i1),
                k(&l2, &c1, &a1b, &i1b),
            ],
            vec![k(&l2, &c1, &a1, &i2), k(&l2, &c1, &a1b, &i2)],
            vec![k(&l2, &c1, &a2, &i1), k(&l2, &c1, &a2, &i1b)],
            vec![k(&l2, &c1, &a2, &i2)],
            vec![
                k(&l2, &c2, &a1, &i1),
                k(&l2, &c2, &a1, &i1b),
                k(&l2, &c2, &a1b, &i1),
                k(&l2, &c2, &a1b, &i1b),
            ],
            vec![k(&l2, &c2, &a1, &i2), k(&l2, &c2, &a1b, &i2)],
            vec![k(&l2, &c2, &a2, &i1), k(&l2, &c2, &a2, &i1b)],
            vec![k(&l2, &c2, &a2, &i2)],
            vec![
                create_derived_key(&l1, &c1, &a1, &i1, &a2, &i2),
                create_derived_key(&l1, &c1, &a1, &i1b, &a2, &i2),
            ],
            vec![
                create_derived_key(&l1, &c1, &a2, &i1, &a1, &i2),
                create_derived_key(&l1, &c1, &a2, &i1b, &a1, &i2),
            ],
        ]);
    }

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, serialization): needs AutoCodec serialization (roundTripMemoized), not ported"]
    fn round_tripping_empty_aspect_parameters_outputs_single_instance() {}

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, serialization): needs AutoCodec serialization (roundTripMemoized), not ported"]
    fn round_tripping_merges_equivalent_aspect_parameters() {}
}
