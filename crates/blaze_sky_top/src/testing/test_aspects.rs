//! Native aspects, rules and providers for the aspect tests (Java
//! `analysis/util/TestAspects.java`), and the `setRulesAvailableInTests` /
//! `setRulesAndAspectsAvailableInTests` seams of `AnalysisTestCase` that offer them.
//!
//! Java's static singletons are `LazyLock`s here; the definitions of the aspects whose Java
//! definition is a static field are built once as well.
//!
//! PORT: `SimpleStarlarkNativeAspect`, `StarlarkNativeAspectWithProvider` and
//! `ParametrizedAspectWithProvider` extend Java's `StarlarkNativeAspect` (a native aspect that is
//! also a Starlark value, offered to .bzl files by the tests' `addStarlarkAccessibleTopLevels`).
//! Their definitions and factories are ported; Blaze has no Starlark value for a native aspect
//! (blaze_packages aspect_class.rs), so a .bzl file cannot name them yet.

use std::any::Any;
use std::sync::{Arc, LazyLock};

use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::runfiles::Runfiles;
use blaze_analysis::configured_aspect::{ConfiguredAspect, ConfiguredAspectBuilder};
use blaze_analysis::configured_aspect_factory::ConfiguredAspectFactory;
use blaze_analysis::configured_rule_class_provider::{
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::provider_map::TransitiveInfoProvider;
use blaze_analysis::providers::file_provider::{FileProvider, RunfilesProvider};
use blaze_analysis::rule::{RuleConfiguredTargetBuilder, RuleContext, RuleErrorConsumer};
use blaze_cmdline::{Label, PackageIdentifier, RepositoryName};
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::aspect::{AspectClass, AspectDefinition, AspectParameters, NativeAspectClass};
use blaze_packages::attribute::computed_default::LateBoundDefault;
use blaze_packages::attribute::{AllowedValueSet, AttributeBuilder, AttributeMap, attr};
use blaze_packages::rule_class::aspects_list::AspectParametersExtractor;
use blaze_packages::rule_class::{ProviderKey, StarlarkProviderIdentifier};
use blaze_packages::target::rule::Rule;
use blaze_packages::target::rule_or_macro_instance::RuleOrMacroInstance;
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_vfs::PathFragment;
use starlark::values::OwnedFrozenValue;

use super::build_view_test_case::BuildViewTestCase;
use super::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, FactoryClass, MockRule, MockRuleCustomBehavior,
    NativeRuleDefinition, TestNativeAspect, TestRuleClassProvider, attribute,
};

// ---------------------------------------------------------------------------------------------
// Providers
// ---------------------------------------------------------------------------------------------

/// A transitive info provider for collecting aspects in the transitive closure. Created by
/// aspects.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:93 TestAspects.AspectInfo
#[derive(Debug, Clone)]
pub struct AspectInfo {
    data: NestedSet<String>,
}

impl AspectInfo {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:96 TestAspects.AspectInfo.<init>
    pub fn new(data: NestedSet<String>) -> AspectInfo {
        AspectInfo { data }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:100 TestAspects.AspectInfo.getData
    pub fn get_data(&self) -> &NestedSet<String> {
        &self.data
    }
}

impl TransitiveInfoProvider for AspectInfo {
    fn java_class_name(&self) -> &'static str {
        "AspectInfo"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A transitive info provider used as sentinel.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:109 TestAspects.FooProvider
#[derive(Debug, Clone)]
pub struct FooProvider;

impl TransitiveInfoProvider for FooProvider {
    fn java_class_name(&self) -> &'static str {
        "FooProvider"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A transitive info provider used as sentinel.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:116 TestAspects.BarProvider
#[derive(Debug, Clone)]
pub struct BarProvider;

impl TransitiveInfoProvider for BarProvider {
    fn java_class_name(&self) -> &'static str {
        "BarProvider"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A transitive info provider for collecting aspects in the transitive closure. Created by
/// configured targets.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:124 TestAspects.RuleInfo
#[derive(Debug, Clone)]
pub struct RuleInfo {
    data: NestedSet<String>,
}

impl RuleInfo {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:127 TestAspects.RuleInfo.<init>
    pub fn new(data: NestedSet<String>) -> RuleInfo {
        RuleInfo { data }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:131 TestAspects.RuleInfo.getData
    pub fn get_data(&self) -> &NestedSet<String> {
        &self.data
    }
}

impl TransitiveInfoProvider for RuleInfo {
    fn java_class_name(&self) -> &'static str {
        "RuleInfo"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:136 TestAspects.FAKE_LABEL
const FAKE_LABEL: &str = "//fake/label.bzl";

/// `new StarlarkProvider.Key(keyForBuild(FAKE_LABEL), name)`.
fn fake_label_key(name: &str) -> ProviderKey {
    ProviderKey::Starlark {
        extension_label: Label::parse_canonical_unchecked(FAKE_LABEL),
        exported_name: name.to_owned(),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:138 TestAspects.REQUIRED_PROVIDER_KEY
pub fn required_provider_key() -> ProviderKey {
    fake_label_key("RequiredProvider")
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:140 TestAspects.REQUIRED_PROVIDER2_KEY
pub fn required_provider2_key() -> ProviderKey {
    fake_label_key("RequiredProvider2")
}

/// `StarlarkInfo.create(provider, values, null)` for the exported Starlark provider of `key`
/// (Java's `StarlarkProvider.builder(Location.BUILTIN).buildExported(key)` singletons; an
/// exported provider equals another of the same key).
fn starlark_info_create(key: ProviderKey, values: &[(&str, String)]) -> OwnedFrozenValue {
    use blaze_packages::starlark_defs::provider::{StarlarkProviderBuilder, StarlarkProviderGen};
    use starlark::values::FrozenValue;
    blaze_packages::builtins::env::freeze_value(|module| {
        let provider: StarlarkProviderGen<FrozenValue> =
            StarlarkProviderBuilder::new(blaze_starlark::Location::builtin()).build_exported(key);
        let provider = module.frozen_heap().alloc(provider).to_value();
        let heap = module.heap();
        let fields = values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), heap.alloc(value.as_str())))
            .collect();
        heap.alloc(blaze_starlark::structs::StarlarkInfo::new(provider, fields))
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:150 TestAspects.collectAspectData
fn collect_aspect_data(me: &str, rule_context: &RuleContext) -> NestedSet<String> {
    let mut result: NestedSetBuilder<String> = NestedSetBuilder::new_builder(Order::STABLE_ORDER);
    result.add(me.to_owned());
    let attribute_names = rule_context.attributes().get_attribute_names();
    for attribute_name in attribute_names {
        let attribute_type = rule_context
            .attributes()
            .get_attribute_type(&attribute_name);
        if !matches!(attribute_type, Some(Type::Label) | Some(Type::LabelList)) {
            continue;
        }
        let prerequisites: Vec<AspectInfo> =
            rule_context
                .get_rule_prerequisites_collection()
                .get_prerequisites_providers::<AspectInfo>(&attribute_name);
        for prerequisite in prerequisites {
            result.add_transitive(prerequisite.get_data());
        }
    }
    result.build()
}

// ---------------------------------------------------------------------------------------------
// Rule factories
// ---------------------------------------------------------------------------------------------

/// A configured target factory that forwards the files of its `dep`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:180 TestAspects.FileProviderForwardingRuleFactory
pub struct FileProviderForwardingRuleFactory;

impl RuleConfiguredTargetFactory for FileProviderForwardingRuleFactory {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:182 TestAspects.FileProviderForwardingRuleFactory.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let dep = rule_context
            .get_prerequisite("dep")
            .expect("NullPointerException: getPrerequisite(\"dep\", FileProvider.class)");
        let files_to_build = blaze_analysis::configuredtargets::get_provider::<FileProvider>(&dep)
            .expect("NullPointerException: getPrerequisite(\"dep\", FileProvider.class)")
            .get_files_to_build()
            .clone();
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .set_files_to_build(files_to_build)
            .set_runfiles_support(None, None)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        Ok(builder.build()?)
    }
}

/// A very simple configured target factory, for the aspect tests.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:195 TestAspects.DummyRuleFactory
pub struct DummyRuleFactory;

impl RuleConfiguredTargetFactory for DummyRuleFactory {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:197 TestAspects.DummyRuleFactory.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let data = collect_aspect_data(&format!("rule {}", rule_context.get_label()), rule_context);
        let honest = rule_context.get_rule().get_rule_class_object().get_name() == "honest";
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .add_provider(RuleInfo::new(data))
            .set_files_to_build(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
            .set_runfiles_support(None, None)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        if honest {
            builder
                .add_starlark_declared_provider(starlark_info_create(required_provider_key(), &[]));
        }
        Ok(builder.build()?)
    }
}

/// A very simple configured target factory, for the aspect tests.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:219 TestAspects.DummyRuleFactory2
pub struct DummyRuleFactory2;

impl RuleConfiguredTargetFactory for DummyRuleFactory2 {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:221 TestAspects.DummyRuleFactory2.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let data = collect_aspect_data(&format!("rule {}", rule_context.get_label()), rule_context);
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .add_provider(RuleInfo::new(data))
            .set_files_to_build(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
            .set_runfiles_support(None, None)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        builder
            .add_starlark_declared_provider(starlark_info_create(required_provider_key(), &[]))
            .add_starlark_declared_provider(starlark_info_create(required_provider2_key(), &[]));
        Ok(builder.build()?)
    }
}

/// A simple rule configured target factory that is used in all the mock rules in this class.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:241 TestAspects.MultiAspectRuleFactory
pub struct MultiAspectRuleFactory;

impl RuleConfiguredTargetFactory for MultiAspectRuleFactory {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:243 TestAspects.MultiAspectRuleFactory.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let prerequisites = rule_context.get_rule_prerequisites_collection();
        let foo_attribute = prerequisites
            .get_prerequisite("foo")
            .expect("NullPointerException: foo");
        let bar_attribute = prerequisites
            .get_prerequisite("bar")
            .expect("NullPointerException: bar");
        let mut info_builder: NestedSetBuilder<String> = NestedSetBuilder::stable_order();
        if blaze_analysis::configuredtargets::get_provider::<FooProvider>(&foo_attribute).is_some()
        {
            info_builder.add("foo".to_owned());
        }
        if blaze_analysis::configuredtargets::get_provider::<BarProvider>(&bar_attribute).is_some()
        {
            info_builder.add("bar".to_owned());
        }
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .add_provider(RuleInfo::new(info_builder.build()))
            .set_files_to_build(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
            .set_runfiles_support(None, None)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        Ok(builder.build()?)
    }
}

fn new_dummy_rule_factory() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(DummyRuleFactory)
}
fn new_dummy_rule_factory_2() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(DummyRuleFactory2)
}
fn new_multi_aspect_rule_factory() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(MultiAspectRuleFactory)
}
fn new_file_provider_forwarding_rule_factory() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(FileProviderForwardingRuleFactory)
}

/// `DummyRuleFactory.class`.
pub const DUMMY_RULE_FACTORY: FactoryClass = FactoryClass {
    name: "DummyRuleFactory",
    new_instance: new_dummy_rule_factory,
};
/// `DummyRuleFactory2.class`.
pub const DUMMY_RULE_FACTORY_2: FactoryClass = FactoryClass {
    name: "DummyRuleFactory2",
    new_instance: new_dummy_rule_factory_2,
};
/// `MultiAspectRuleFactory.class`.
pub const MULTI_ASPECT_RULE_FACTORY: FactoryClass = FactoryClass {
    name: "MultiAspectRuleFactory",
    new_instance: new_multi_aspect_rule_factory,
};
/// `FileProviderForwardingRuleFactory.class`.
pub const FILE_PROVIDER_FORWARDING_RULE_FACTORY: FactoryClass = FactoryClass {
    name: "FileProviderForwardingRuleFactory",
    new_instance: new_file_provider_forwarding_rule_factory,
};

// ---------------------------------------------------------------------------------------------
// Aspects
// ---------------------------------------------------------------------------------------------

/// Java `BaseAspect.create`: an `AspectInfo` with the aspect's data.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:274 TestAspects.BaseAspect.create
fn base_aspect_create(
    rule_context: &mut RuleContext,
    parameters: &AspectParameters,
) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
    let information = if parameters.is_empty() {
        String::new()
    } else {
        format!(
            " data {}",
            parameters
                .get_attribute("baz")
                .first()
                .map(String::as_str)
                .unwrap_or("null")
        )
    };
    let data = collect_aspect_data(
        &format!("aspect {}{}", rule_context.get_label(), information),
        rule_context,
    );
    let mut builder = ConfiguredAspectBuilder::new(rule_context);
    builder.add_provider(AspectInfo::new(data));
    Ok(builder.build()?)
}

/// A native aspect class of this file: its simple class name, its definition and its factory.
macro_rules! native_aspect_class {
    ($ty:ident, $name:literal, $definition:expr, $create:expr) => {
        impl NativeAspectClass for $ty {
            fn get_name(&self) -> &str {
                $name
            }

            fn get_definition(
                &self,
                aspect_parameters: &AspectParameters,
            ) -> Arc<AspectDefinition> {
                #[allow(clippy::redundant_closure_call)]
                ($definition)(self, aspect_parameters)
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }

        impl ConfiguredAspectFactory for $ty {
            fn create(
                &self,
                target_label: &Label,
                ct: &ConfiguredTarget,
                context: &mut RuleContext,
                parameters: &AspectParameters,
                tools_repository: &RepositoryName,
            ) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
                #[allow(clippy::redundant_closure_call)]
                ($create)(
                    self,
                    target_label,
                    ct,
                    context,
                    parameters,
                    tools_repository,
                )
            }
        }
    };
}

/// `BaseAspect.create` as a `native_aspect_class!` factory.
fn base_create<A>(
    _aspect: &A,
    _target_label: &Label,
    _ct: &ConfiguredTarget,
    context: &mut RuleContext,
    parameters: &AspectParameters,
    _tools_repository: &RepositoryName,
) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
    base_aspect_create(context, parameters)
}

fn native(aspect: Arc<dyn NativeAspectClass>) -> AspectClass {
    AspectClass::Native(aspect)
}

/// `createAttrAspects(ImmutableList.of(...))`: a fixed list of attribute names.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:861 TestAspects.createAttrAspects
fn create_attr_aspects(
    attr_aspects: &[&str],
) -> blaze_packages::aspect::aspect_propagation_edges_supplier::AspectPropagationEdgesSupplier<String>
{
    use blaze_packages::aspect::aspect_propagation_edges_supplier::create_for_attr_aspects;
    starlark::environment::Module::with_temp_heap(|module| {
        let list = module.heap().alloc(starlark::values::list::AllocList(
            attr_aspects.iter().copied(),
        ));
        create_for_attr_aspects(
            list,
            None,
            &Arc::new(blaze_starlark::StarlarkSemantics::default()),
        )
        .unwrap_or_else(|e| panic!("IllegalStateException: {e}"))
    })
}

/// `createToolchainsAspects(ImmutableList.of(...))`: a fixed list of toolchain types, as labels
/// relative to the main repository's package `quux`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:871 TestAspects.createToolchainsAspects
fn create_toolchains_aspects(
    toolchains_aspects: &[&str],
) -> blaze_packages::aspect::aspect_propagation_edges_supplier::AspectPropagationEdgesSupplier<Label>
{
    use blaze_packages::aspect::aspect_propagation_edges_supplier::create_for_toolchains_aspects;
    let label_converter = blaze_packages::types::LabelConverter::new(
        &PackageIdentifier::create_in_main_repo(PathFragment::create("quux")),
        blaze_cmdline::repository_mapping::EMPTY.clone(),
    );
    starlark::environment::Module::with_temp_heap(|module| {
        let list = module.heap().alloc(starlark::values::list::AllocList(
            toolchains_aspects.iter().copied(),
        ));
        create_for_toolchains_aspects(
            list,
            None,
            &Arc::new(blaze_starlark::StarlarkSemantics::default()),
            &label_converter,
        )
        .unwrap_or_else(|e| panic!("IllegalStateException: {e}"))
    })
}

/// An aspect that provides files (its own empty file).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:295 TestAspects.FileProviderAspect
pub struct FileProviderAspect;

native_aspect_class!(
    FileProviderAspect,
    "FileProviderAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:312 TestAspects.FileProviderAspect.getDefinition
    |_: &FileProviderAspect, _: &AspectParameters| SIMPLE_ASPECT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:297 TestAspects.FileProviderAspect.create
    |_: &FileProviderAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let artifact =
            rule_context.get_bin_artifact(&PathFragment::create("file_provider_aspect_file"));
        rule_context.register_action(Arc::new(FileWriteAction::create_from_context(
            rule_context.get_action_owner(),
            artifact.clone(),
            "empty",
            false,
        )));
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider_arc(FileProvider::of(NestedSetBuilder::wrap(
            Order::STABLE_ORDER,
            [artifact],
        )));
        Ok(builder.build()?)
    }
);

/// A very simple aspect.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:360 TestAspects.SimpleAspect
pub struct SimpleAspect;

native_aspect_class!(
    SimpleAspect,
    "SimpleAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:362 TestAspects.SimpleAspect.getDefinition
    |_: &SimpleAspect, _: &AspectParameters| SIMPLE_ASPECT_DEFINITION.clone(),
    base_create::<SimpleAspect>
);

/// A simple aspect that provides `FooProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:370 TestAspects.FooProviderAspect
pub struct FooProviderAspect;

native_aspect_class!(
    FooProviderAspect,
    "FooProviderAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:373 TestAspects.FooProviderAspect.getDefinition
    |_: &FooProviderAspect, _: &AspectParameters| FOO_PROVIDER_ASPECT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:378 TestAspects.FooProviderAspect.create
    |_: &FooProviderAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider(FooProvider);
        Ok(builder.build()?)
    }
);

/// A simple aspect that provides `BarProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:390 TestAspects.BarProviderAspect
pub struct BarProviderAspect;

native_aspect_class!(
    BarProviderAspect,
    "BarProviderAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:393 TestAspects.BarProviderAspect.getDefinition
    |_: &BarProviderAspect, _: &AspectParameters| BAR_PROVIDER_ASPECT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:398 TestAspects.BarProviderAspect.create
    |_: &BarProviderAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider(BarProvider);
        Ok(builder.build()?)
    }
);

/// A simple Starlark native aspect that provides `FooProvider` (see the module docs).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:338 TestAspects.SimpleStarlarkNativeAspect
pub struct SimpleStarlarkNativeAspect;

/// Java `SimpleStarlarkNativeAspect extends StarlarkNativeAspect` (no override).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:338 TestAspects.SimpleStarlarkNativeAspect
impl blaze_packages::starlark_defs::aspect::StarlarkNativeAspectClass
    for SimpleStarlarkNativeAspect
{
}

native_aspect_class!(
    SimpleStarlarkNativeAspect,
    "SimpleStarlarkNativeAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:341 TestAspects.SimpleStarlarkNativeAspect.getDefinition
    |_: &SimpleStarlarkNativeAspect, _: &AspectParameters| {
        SIMPLE_STARLARK_NATIVE_ASPECT_DEFINITION.clone()
    },
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:346 TestAspects.SimpleStarlarkNativeAspect.create
    |_: &SimpleStarlarkNativeAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider(FooProvider);
        Ok(builder.build()?)
    }
);

/// An aspect that adds an implicit dependency on `dep_label` and provides `PROVIDER` with its
/// label.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:421 TestAspects.ExtraAttributeAspect
pub struct ExtraAttributeAspect {
    dep_label: Label,
    apply_to_files: bool,
    required_aspect_providers: Vec<StarlarkProviderIdentifier>,
    /// `getName()`: `<simple name>_<dep label>_<applyToFiles>`.
    name: String,
}

impl ExtraAttributeAspect {
    /// Java `ExtraAttributeAspect.PROVIDER`'s key.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:423 TestAspects.ExtraAttributeAspect.PROVIDER
    pub fn provider_key() -> ProviderKey {
        fake_label_key("Provider")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:432 TestAspects.ExtraAttributeAspect.<init>
    pub fn new(
        dep_label: &str,
        apply_to_files: bool,
        required_aspect_providers: Vec<StarlarkProviderIdentifier>,
    ) -> ExtraAttributeAspect {
        let dep_label = Label::parse_canonical_unchecked(dep_label);
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:469 TestAspects.ExtraAttributeAspect.getName
        let name = format!(
            "{}_{}_{}",
            "ExtraAttributeAspect",
            dep_label.get_canonical_form(),
            apply_to_files
        );
        ExtraAttributeAspect {
            dep_label,
            apply_to_files,
            required_aspect_providers,
            name,
        }
    }
}

impl NativeAspectClass for ExtraAttributeAspect {
    fn get_name(&self) -> &str {
        &self.name
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:474 TestAspects.ExtraAttributeAspect.getDefinition
    fn get_definition(&self, _aspect_parameters: &AspectParameters) -> Arc<AspectDefinition> {
        let this = registered_native_aspect(self.get_name());
        let mut aspect_definition = AspectDefinition::builder(native(this));
        aspect_definition
            .add_builder(
                attr("$dep", Type::Label).value(Some(AttrValue::Label(self.dep_label.clone()))),
            )
            .apply_to_files(self.apply_to_files)
            .advertise_provider(&[StarlarkProviderIdentifier::for_key(Self::provider_key())]);
        if !self.required_aspect_providers.is_empty() {
            aspect_definition
                .require_aspects_with_providers([self.required_aspect_providers.clone()]);
        }
        aspect_definition.build()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ConfiguredAspectFactory for ExtraAttributeAspect {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:443 TestAspects.ExtraAttributeAspect.create
    fn create(
        &self,
        _target_label: &Label,
        _ct: &ConfiguredTarget,
        rule_context: &mut RuleContext,
        _parameters: &AspectParameters,
        _tools_repository: &RepositoryName,
    ) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
        let dep = rule_context
            .get_main_aspect_prerequisites_collection()
            .get_prerequisite("$dep");
        let Some(dep) = dep else {
            rule_context.attribute_error("$dep", "$dep attribute not resolved");
            return Ok(ConfiguredAspect::builder(rule_context).build()?);
        };
        let info = starlark_info_create(
            Self::provider_key(),
            &[("label", dep.get_label().get_canonical_form())],
        );
        let mut builder = ConfiguredAspect::builder(rule_context);
        builder
            .add_starlark_declared_provider(info)
            .unwrap_or_else(|e| panic!("IllegalStateException: {e}"));
        Ok(builder.build()?)
    }
}

/// An aspect that applies to files and propagates along `dep_attr` and toolchains of
/// `toolchain_type`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:496 TestAspects.DepsVisitingFileAspect
pub struct DepsVisitingFileAspect {
    dep_attr: String,
    toolchain_type: String,
    /// `getName()`: `<simple name>_<dep attr>_<toolchain type>`.
    name: String,
}

impl DepsVisitingFileAspect {
    /// Java `DepsVisitingFileAspect.PROVIDER`'s key.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:498 TestAspects.DepsVisitingFileAspect.PROVIDER
    pub fn provider_key() -> ProviderKey {
        fake_label_key("AspectProvider")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:506 TestAspects.DepsVisitingFileAspect.<init>
    pub fn new(dep_attr: &str, toolchain_type: &str) -> DepsVisitingFileAspect {
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:532 TestAspects.DepsVisitingFileAspect.getName
        let name = format!(
            "{}_{}_{}",
            "DepsVisitingFileAspect", dep_attr, toolchain_type
        );
        DepsVisitingFileAspect {
            dep_attr: dep_attr.to_owned(),
            toolchain_type: toolchain_type.to_owned(),
            name,
        }
    }
}

impl NativeAspectClass for DepsVisitingFileAspect {
    fn get_name(&self) -> &str {
        &self.name
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:537 TestAspects.DepsVisitingFileAspect.getDefinition
    fn get_definition(&self, _aspect_parameters: &AspectParameters) -> Arc<AspectDefinition> {
        let this = registered_native_aspect(self.get_name());
        let mut aspect_definition = AspectDefinition::builder(native(this));
        aspect_definition
            .apply_to_files(true)
            .propagate_to_attributes(create_attr_aspects(&[&self.dep_attr]))
            .propagate_to_toolchains_types(create_toolchains_aspects(&[&self.toolchain_type]));
        aspect_definition.build()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ConfiguredAspectFactory for DepsVisitingFileAspect {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:512 TestAspects.DepsVisitingFileAspect.create
    fn create(
        &self,
        _target_label: &Label,
        ct: &ConfiguredTarget,
        rule_context: &mut RuleContext,
        _parameters: &AspectParameters,
        _tools_repository: &RepositoryName,
    ) -> Result<Option<ConfiguredAspect>, CreateConfiguredTargetError> {
        let info = starlark_info_create(
            Self::provider_key(),
            &[("val", ct.get_label().get_canonical_form())],
        );
        let mut builder = ConfiguredAspect::builder(rule_context);
        builder
            .add_starlark_declared_provider(info)
            .unwrap_or_else(|e| panic!("IllegalStateException: {e}"));
        Ok(builder.build()?)
    }
}

/// An aspect with an implicit dependency that must provide `PackageSpecificationProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:549 TestAspects.PackageGroupAttributeAspect
pub struct PackageGroupAttributeAspect;

native_aspect_class!(
    PackageGroupAttributeAspect,
    "PackageGroupAttributeAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:551 TestAspects.PackageGroupAttributeAspect.getDefinition
    |_: &PackageGroupAttributeAspect, _: &AspectParameters| {
        PACKAGE_GROUP_ATTRIBUTE_ASPECT_DEFINITION.clone()
    },
    base_create::<PackageGroupAttributeAspect>
);

/// An aspect with no attributes, for computed-default tests.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:572 TestAspects.ComputedAttributeAspect
pub struct ComputedAttributeAspect;

native_aspect_class!(
    ComputedAttributeAspect,
    "ComputedAttributeAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:574 TestAspects.ComputedAttributeAspect.getDefinition
    |_: &ComputedAttributeAspect, _: &AspectParameters| {
        COMPUTED_ATTRIBUTE_ASPECT_DEFINITION.clone()
    },
    base_create::<ComputedAttributeAspect>
);

/// An aspect that propagates along all attributes.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:588 TestAspects.AllAttributesAspect
pub struct AllAttributesAspect;

native_aspect_class!(
    AllAttributesAspect,
    "AllAttributesAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:590 TestAspects.AllAttributesAspect.getDefinition
    |_: &AllAttributesAspect, _: &AspectParameters| ALL_ATTRIBUTES_ASPECT_DEFINITION.clone(),
    base_create::<AllAttributesAspect>
);

/// An aspect that propagates along all attributes and has a tool dependency.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:602 TestAspects.AllAttributesWithToolAspect
pub struct AllAttributesWithToolAspect;

native_aspect_class!(
    AllAttributesWithToolAspect,
    "AllAttributesWithToolAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:604 TestAspects.AllAttributesWithToolAspect.getDefinition
    |_: &AllAttributesWithToolAspect, _: &AspectParameters| {
        ALL_ATTRIBUTES_WITH_TOOL_ASPECT_DEFINITION.clone()
    },
    base_create::<AllAttributesWithToolAspect>
);

/// An aspect that propagates along `foo`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:624 TestAspects.AttributeAspect
pub struct AttributeAspect;

native_aspect_class!(
    AttributeAspect,
    "AttributeAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:626 TestAspects.AttributeAspect.getDefinition
    |_: &AttributeAspect, _: &AspectParameters| ATTRIBUTE_ASPECT_DEFINITION.clone(),
    base_create::<AttributeAspect>
);

/// An aspect with an implicit dependency that applies only to rules with `RequiredProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:634 TestAspects.ExtraAttributeAspectRequiringProvider
pub struct ExtraAttributeAspectRequiringProvider;

native_aspect_class!(
    ExtraAttributeAspectRequiringProvider,
    "ExtraAttributeAspectRequiringProvider",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:636 TestAspects.ExtraAttributeAspectRequiringProvider.getDefinition
    |_: &ExtraAttributeAspectRequiringProvider, _: &AspectParameters| {
        EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER_DEFINITION.clone()
    },
    base_create::<ExtraAttributeAspectRequiringProvider>
);

/// An aspect that applies only to rules with `RequiredProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:641 TestAspects.AspectRequiringProvider
pub struct AspectRequiringProvider;

native_aspect_class!(
    AspectRequiringProvider,
    "AspectRequiringProvider",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:643 TestAspects.AspectRequiringProvider.getDefinition
    |_: &AspectRequiringProvider, _: &AspectParameters| {
        ASPECT_REQUIRING_PROVIDER_DEFINITION.clone()
    },
    base_create::<AspectRequiringProvider>
);

/// An aspect that applies to rules with `RequiredProvider` or `RequiredProvider2`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:652 TestAspects.AspectRequiringProviderSets
pub struct AspectRequiringProviderSets;

native_aspect_class!(
    AspectRequiringProviderSets,
    "AspectRequiringProviderSets",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:654 TestAspects.AspectRequiringProviderSets.getDefinition
    |_: &AspectRequiringProviderSets, _: &AspectParameters| {
        ASPECT_REQUIRING_PROVIDER_SETS_DEFINITION.clone()
    },
    base_create::<AspectRequiringProviderSets>
);

/// A Starlark native aspect that requires `RequiredProvider` (see the module docs).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:660 TestAspects.StarlarkNativeAspectWithProvider
pub struct StarlarkNativeAspectWithProvider;

/// Java `StarlarkNativeAspectWithProvider extends StarlarkNativeAspect` (no override).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:660 TestAspects.StarlarkNativeAspectWithProvider
impl blaze_packages::starlark_defs::aspect::StarlarkNativeAspectClass
    for StarlarkNativeAspectWithProvider
{
}

native_aspect_class!(
    StarlarkNativeAspectWithProvider,
    "StarlarkNativeAspectWithProvider",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:663 TestAspects.StarlarkNativeAspectWithProvider.getDefinition
    |_: &StarlarkNativeAspectWithProvider, _: &AspectParameters| {
        let mut builder = AspectDefinition::builder(native(
            STARLARK_NATIVE_ASPECT_WITH_PROVIDER.clone() as Arc<dyn NativeAspectClass>,
        ));
        builder.require_starlark_providers(&[StarlarkProviderIdentifier::for_key(
            required_provider_key(),
        )]);
        builder.build()
    },
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:671 TestAspects.StarlarkNativeAspectWithProvider.create
    |_: &StarlarkNativeAspectWithProvider,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let value = blaze_packages::builtins::env::freeze_value(|module| {
            module.heap().alloc("native_aspect_val")
        });
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_starlark_transitive_info("native_aspect_prov", value);
        Ok(builder.build()?)
    }
);

/// A parametrized Starlark native aspect (see the module docs).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:689 TestAspects.ParametrizedAspectWithProvider
pub struct ParametrizedAspectWithProvider;

impl ParametrizedAspectWithProvider {
    /// The parameters of a rule: its `aspect_attr`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:719 TestAspects.ParametrizedAspectWithProvider.getDefaultParametersExtractor
    pub fn get_default_parameters_extractor(&self) -> AspectParametersExtractor {
        PARAMETRIZED_ASPECT_WITH_PROVIDER_EXTRACTOR.clone()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:731 TestAspects.ParametrizedAspectWithProvider.getParamAttributes
    pub fn get_param_attributes(&self) -> Vec<String> {
        vec!["aspect_attr".to_owned()]
    }
}

/// Java `ParametrizedAspectWithProvider extends StarlarkNativeAspect`: it overrides both methods.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:689 TestAspects.ParametrizedAspectWithProvider
impl blaze_packages::starlark_defs::aspect::StarlarkNativeAspectClass
    for ParametrizedAspectWithProvider
{
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:719 TestAspects.ParametrizedAspectWithProvider.getDefaultParametersExtractor
    fn get_default_parameters_extractor(&self) -> AspectParametersExtractor {
        ParametrizedAspectWithProvider::get_default_parameters_extractor(self)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:731 TestAspects.ParametrizedAspectWithProvider.getParamAttributes
    fn get_param_attributes(&self) -> indexmap::IndexSet<String> {
        ParametrizedAspectWithProvider::get_param_attributes(self)
            .into_iter()
            .collect()
    }
}

static PARAMETRIZED_ASPECT_WITH_PROVIDER_EXTRACTOR: LazyLock<AspectParametersExtractor> =
    LazyLock::new(|| {
        AspectParametersExtractor::new(|rule: &Rule| {
            let attributes =
                blaze_packages::attribute::raw_attribute_mapper::RawAttributeMapper::of(rule);
            let value = attributes
                .get("aspect_attr", Type::String)
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| "null".to_owned());
            let mut builder = AspectParameters::builder();
            builder.add_attribute("aspect_attr", &value);
            Some(builder.build())
        })
    });

native_aspect_class!(
    ParametrizedAspectWithProvider,
    "ParametrizedAspectWithProvider",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:692 TestAspects.ParametrizedAspectWithProvider.getDefinition
    |_: &ParametrizedAspectWithProvider, aspect_parameters: &AspectParameters| {
        let mut builder = AspectDefinition::builder(native(
            PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER.clone() as Arc<dyn NativeAspectClass>,
        ));
        let aspect_attr = aspect_parameters.get_attribute("aspect_attr");
        if let Some(first) = aspect_attr.first() {
            builder.add_builder(
                attr("aspect_attr", Type::String)
                    .allowed_values(Arc::new(AllowedValueSet::new(vec![
                        AttrValue::String("v1".to_owned()),
                        AttrValue::String("v2".to_owned()),
                    ])))
                    .value(Some(AttrValue::String(first.clone()))),
            );
        }
        builder.build()
    },
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:708 TestAspects.ParametrizedAspectWithProvider.create
    |_: &ParametrizedAspectWithProvider,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider(FooProvider);
        Ok(builder.build()?)
    }
);

/// An aspect whose definition depends on its parameters: `$dep` is the label in `baz`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:737 TestAspects.ParametrizedDefinitionAspect
pub struct ParametrizedDefinitionAspect;

native_aspect_class!(
    ParametrizedDefinitionAspect,
    "ParametrizedDefinitionAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:740 TestAspects.ParametrizedDefinitionAspect.getDefinition
    |_: &ParametrizedDefinitionAspect, aspect_parameters: &AspectParameters| {
        let mut builder = AspectDefinition::builder(native(
            PARAMETRIZED_DEFINITION_ASPECT.clone() as Arc<dyn NativeAspectClass>
        ));
        builder.propagate_to_attributes(create_attr_aspects(&["foo"]));
        let baz = aspect_parameters.get_attribute("baz");
        if let Some(first) = baz.first() {
            let label = Label::parse_canonical(first)
                .unwrap_or_else(|e| panic!("IllegalStateException: {}", e.get_message()));
            builder.add_builder(attr("$dep", Type::Label).value(Some(AttrValue::Label(label))));
        }
        builder.build()
    },
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:757 TestAspects.ParametrizedDefinitionAspect.create
    |_: &ParametrizedDefinitionAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     parameters: &AspectParameters,
     _: &RepositoryName| {
        let mut information = format!("aspect {}", rule_context.get_label());
        if !parameters.is_empty() {
            information.push_str(&format!(
                " data {}",
                parameters
                    .get_attribute("baz")
                    .first()
                    .map(String::as_str)
                    .unwrap_or("null")
            ));
            information.push(' ');
        }
        let deps = rule_context
            .get_main_aspect_prerequisites_collection()
            .get_prerequisites("$dep");
        information.push_str("$dep:[");
        for dep in &deps {
            information.push(' ');
            information.push_str(&dep.get_label().to_string());
        }
        information.push(']');
        let data = collect_aspect_data(&information, rule_context);
        let mut builder = ConfiguredAspectBuilder::new(rule_context);
        builder.add_provider(AspectInfo::new(data));
        Ok(builder.build()?)
    }
);

/// An aspect that reports a warning on each target.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:807 TestAspects.WarningAspect
pub struct WarningAspect;

native_aspect_class!(
    WarningAspect,
    "WarningAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:822 TestAspects.WarningAspect.getDefinition
    |_: &WarningAspect, _: &AspectParameters| WARNING_ASPECT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:811 TestAspects.WarningAspect.create
    |_: &WarningAspect,
     target_label: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        rule_context.rule_warning(&format!("Aspect warning on {target_label}"));
        Ok(ConfiguredAspectBuilder::new(rule_context).build()?)
    }
);

/// An aspect that reports an error.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:837 TestAspects.ErrorAspect
pub struct ErrorAspect;

native_aspect_class!(
    ErrorAspect,
    "ErrorAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:851 TestAspects.ErrorAspect.getDefinition
    |_: &ErrorAspect, _: &AspectParameters| ERROR_ASPECT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:841 TestAspects.ErrorAspect.create
    |_: &ErrorAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        rule_context.rule_error("Aspect error");
        Ok(None)
    }
);

/// An aspect that advertises a provider it does not return.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:888 TestAspects.FalseAdvertisementAspect
pub struct FalseAdvertisementAspect;

native_aspect_class!(
    FalseAdvertisementAspect,
    "FalseAdvertisementAspect",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:891 TestAspects.FalseAdvertisementAspect.getDefinition
    |_: &FalseAdvertisementAspect, _: &AspectParameters| FALSE_ADVERTISEMENT_DEFINITION.clone(),
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:896 TestAspects.FalseAdvertisementAspect.create
    |_: &FalseAdvertisementAspect,
     _: &Label,
     _: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| { Ok(ConfiguredAspectBuilder::new(rule_context).build()?) }
);

/// An aspect that applies to files and provides the target's label.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1151 TestAspects.AspectApplyingToFiles
pub struct AspectApplyingToFiles;

/// The provider of [`AspectApplyingToFiles`].
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1156 TestAspects.AspectApplyingToFiles.Provider
#[derive(Debug, Clone)]
pub struct AspectApplyingToFilesProvider {
    label: Label,
}

impl AspectApplyingToFilesProvider {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1163 TestAspects.AspectApplyingToFiles.Provider.getLabel
    pub fn get_label(&self) -> &Label {
        &self.label
    }
}

impl TransitiveInfoProvider for AspectApplyingToFilesProvider {
    fn java_class_name(&self) -> &'static str {
        "Provider"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

native_aspect_class!(
    AspectApplyingToFiles,
    "AspectApplyingToFiles",
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1168 TestAspects.AspectApplyingToFiles.getDefinition
    |_: &AspectApplyingToFiles, _: &AspectParameters| {
        let mut builder = AspectDefinition::builder(native(Arc::new(AspectApplyingToFiles)));
        builder.apply_to_files(true);
        builder.build()
    },
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1173 TestAspects.AspectApplyingToFiles.create
    |_: &AspectApplyingToFiles,
     _: &Label,
     ct: &ConfiguredTarget,
     rule_context: &mut RuleContext,
     _: &AspectParameters,
     _: &RepositoryName| {
        let mut builder = ConfiguredAspect::builder(rule_context);
        builder.add_provider(AspectApplyingToFilesProvider {
            label: ct.get_label(),
        });
        Ok(builder.build()?)
    }
);

// ---------------------------------------------------------------------------------------------
// Singletons and static definitions
// ---------------------------------------------------------------------------------------------

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:317 TestAspects.SIMPLE_ASPECT
pub static SIMPLE_ASPECT: LazyLock<Arc<SimpleAspect>> = LazyLock::new(|| Arc::new(SimpleAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:318 TestAspects.FILE_PROVIDER_ASPECT
pub static FILE_PROVIDER_ASPECT: LazyLock<Arc<FileProviderAspect>> =
    LazyLock::new(|| Arc::new(FileProviderAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:319 TestAspects.FOO_PROVIDER_ASPECT
pub static FOO_PROVIDER_ASPECT: LazyLock<Arc<FooProviderAspect>> =
    LazyLock::new(|| Arc::new(FooProviderAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:320 TestAspects.BAR_PROVIDER_ASPECT
pub static BAR_PROVIDER_ASPECT: LazyLock<Arc<BarProviderAspect>> =
    LazyLock::new(|| Arc::new(BarProviderAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:321 TestAspects.SIMPLE_STARLARK_NATIVE_ASPECT
pub static SIMPLE_STARLARK_NATIVE_ASPECT: LazyLock<Arc<SimpleStarlarkNativeAspect>> =
    LazyLock::new(|| Arc::new(SimpleStarlarkNativeAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:323 TestAspects.PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER
pub static PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER: LazyLock<
    Arc<ParametrizedAspectWithProvider>,
> = LazyLock::new(|| Arc::new(ParametrizedAspectWithProvider));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:325 TestAspects.STARLARK_NATIVE_ASPECT_WITH_PROVIDER
pub static STARLARK_NATIVE_ASPECT_WITH_PROVIDER: LazyLock<Arc<StarlarkNativeAspectWithProvider>> =
    LazyLock::new(|| Arc::new(StarlarkNativeAspectWithProvider));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:409 TestAspects.EXTRA_ATTRIBUTE_ASPECT
pub static EXTRA_ATTRIBUTE_ASPECT: LazyLock<Arc<ExtraAttributeAspect>> =
    LazyLock::new(|| Arc::new(ExtraAttributeAspect::new("//extra", false, Vec::new())));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:411 TestAspects.EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER
pub static EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER: LazyLock<
    Arc<ExtraAttributeAspectRequiringProvider>,
> = LazyLock::new(|| Arc::new(ExtraAttributeAspectRequiringProvider));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:560 TestAspects.PACKAGE_GROUP_ATTRIBUTE_ASPECT
pub static PACKAGE_GROUP_ATTRIBUTE_ASPECT: LazyLock<Arc<PackageGroupAttributeAspect>> =
    LazyLock::new(|| Arc::new(PackageGroupAttributeAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:570 TestAspects.COMPUTED_ATTRIBUTE_ASPECT
pub static COMPUTED_ATTRIBUTE_ASPECT: LazyLock<Arc<ComputedAttributeAspect>> =
    LazyLock::new(|| Arc::new(ComputedAttributeAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:579 TestAspects.ATTRIBUTE_ASPECT
pub static ATTRIBUTE_ASPECT: LazyLock<Arc<AttributeAspect>> =
    LazyLock::new(|| Arc::new(AttributeAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:595 TestAspects.ALL_ATTRIBUTES_ASPECT
pub static ALL_ATTRIBUTES_ASPECT: LazyLock<Arc<AllAttributesAspect>> =
    LazyLock::new(|| Arc::new(AllAttributesAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:609 TestAspects.ALL_ATTRIBUTES_WITH_TOOL_ASPECT
pub static ALL_ATTRIBUTES_WITH_TOOL_ASPECT: LazyLock<Arc<AllAttributesWithToolAspect>> =
    LazyLock::new(|| Arc::new(AllAttributesWithToolAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:791 TestAspects.PARAMETRIZED_DEFINITION_ASPECT
pub static PARAMETRIZED_DEFINITION_ASPECT: LazyLock<Arc<ParametrizedDefinitionAspect>> =
    LazyLock::new(|| Arc::new(ParametrizedDefinitionAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:793 TestAspects.ASPECT_REQUIRING_PROVIDER
pub static ASPECT_REQUIRING_PROVIDER: LazyLock<Arc<AspectRequiringProvider>> =
    LazyLock::new(|| Arc::new(AspectRequiringProvider));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:794 TestAspects.ASPECT_REQUIRING_PROVIDER_SETS
pub static ASPECT_REQUIRING_PROVIDER_SETS: LazyLock<Arc<AspectRequiringProviderSets>> =
    LazyLock::new(|| Arc::new(AspectRequiringProviderSets));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:828 TestAspects.WARNING_ASPECT
pub static WARNING_ASPECT: LazyLock<Arc<WarningAspect>> = LazyLock::new(|| Arc::new(WarningAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:857 TestAspects.ERROR_ASPECT
pub static ERROR_ASPECT: LazyLock<Arc<ErrorAspect>> = LazyLock::new(|| Arc::new(ErrorAspect));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:905 TestAspects.FALSE_ADVERTISEMENT_ASPECT
pub static FALSE_ADVERTISEMENT_ASPECT: LazyLock<Arc<FalseAdvertisementAspect>> =
    LazyLock::new(|| Arc::new(FalseAdvertisementAspect));

/// The singleton of a native aspect of this file whose definition names itself
/// (`new AspectDefinition.Builder(this)` of the classes with instance state).
fn registered_native_aspect(name: &str) -> Arc<dyn NativeAspectClass> {
    if name == EXTRA_ATTRIBUTE_ASPECT.get_name() {
        return EXTRA_ATTRIBUTE_ASPECT.clone();
    }
    // A test's own ExtraAttributeAspect / DepsVisitingFileAspect instance: Java's `this`. The
    // definition's aspect class is compared by name (NativeAspectClass equality).
    Arc::new(NamedNativeAspect(name.to_owned()))
}

/// A stand-in for `this` in a definition: equal (by name) to the instance it names.
struct NamedNativeAspect(String);

impl NativeAspectClass for NamedNativeAspect {
    fn get_name(&self) -> &str {
        &self.0
    }

    fn get_definition(&self, _aspect_parameters: &AspectParameters) -> Arc<AspectDefinition> {
        blaze_util::check_state!(
            false,
            "the definition of {} is asked of the instance, not of its name",
            self.0
        );
        unreachable!()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn simple_definition(aspect: Arc<dyn NativeAspectClass>) -> Arc<AspectDefinition> {
    AspectDefinition::builder(native(aspect)).build()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:327 TestAspects.SIMPLE_ASPECT_DEFINITION
static SIMPLE_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| simple_definition(SIMPLE_ASPECT.clone()));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:329 TestAspects.FOO_PROVIDER_ASPECT_DEFINITION
static FOO_PROVIDER_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| simple_definition(FOO_PROVIDER_ASPECT.clone()));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:331 TestAspects.BAR_PROVIDER_ASPECT_DEFINITION
static BAR_PROVIDER_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| simple_definition(BAR_PROVIDER_ASPECT.clone()));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:333 TestAspects.SIMPLE_STARLARK_NATIVE_ASPECT_DEFINITION
static SIMPLE_STARLARK_NATIVE_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| simple_definition(SIMPLE_STARLARK_NATIVE_ASPECT.clone()));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:413 TestAspects.EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER_DEFINITION
static EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| {
        let mut builder =
            AspectDefinition::builder(native(EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER.clone()));
        builder
            .add_builder(attr("$dep", Type::Label).value(Some(AttrValue::Label(
                Label::parse_canonical_unchecked("//extra:extra"),
            ))))
            .require_starlark_providers(&[StarlarkProviderIdentifier::for_key(
                required_provider_key(),
            )]);
        builder.build()
    });
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:562 TestAspects.PACKAGE_GROUP_ATTRIBUTE_ASPECT_DEFINITION
static PACKAGE_GROUP_ATTRIBUTE_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| {
        let mut builder = AspectDefinition::builder(native(PACKAGE_GROUP_ATTRIBUTE_ASPECT.clone()));
        builder.add_builder(
            attr("$dep", Type::Label)
                .value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                    "//extra:extra",
                ))))
                .mandatory_builtin_providers(vec!["PackageSpecificationProvider".to_owned()]),
        );
        builder.build()
    });
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:568 TestAspects.COMPUTED_ATTRIBUTE_ASPECT_DEFINITION
static COMPUTED_ATTRIBUTE_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| simple_definition(COMPUTED_ATTRIBUTE_ASPECT.clone()));
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:580 TestAspects.ATTRIBUTE_ASPECT_DEFINITION
static ATTRIBUTE_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> = LazyLock::new(|| {
    let mut builder = AspectDefinition::builder(native(ATTRIBUTE_ASPECT.clone()));
    builder.propagate_to_attributes(create_attr_aspects(&["foo"]));
    builder.build()
});
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:596 TestAspects.ALL_ATTRIBUTES_ASPECT_DEFINITION
static ALL_ATTRIBUTES_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> = LazyLock::new(|| {
    let mut builder = AspectDefinition::builder(native(ALL_ATTRIBUTES_ASPECT.clone()));
    builder.propagate_to_attributes(create_attr_aspects(&["*"]));
    builder.build()
});
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:611 TestAspects.ALL_ATTRIBUTES_WITH_TOOL_ASPECT_DEFINITION
static ALL_ATTRIBUTES_WITH_TOOL_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| {
        let mut builder =
            AspectDefinition::builder(native(ALL_ATTRIBUTES_WITH_TOOL_ASPECT.clone()));
        builder
            .propagate_to_attributes(create_attr_aspects(&["*"]))
            .add_builder(
                attr("$tool", Type::Label)
                    .allowed_file_types(FileTypeSet::AnyFile)
                    .value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                        "//a:tool",
                    )))),
            );
        builder.build()
    });
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:795 TestAspects.ASPECT_REQUIRING_PROVIDER_DEFINITION
static ASPECT_REQUIRING_PROVIDER_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| {
        let mut builder = AspectDefinition::builder(native(ASPECT_REQUIRING_PROVIDER.clone()));
        builder
            .require_starlark_providers(&[StarlarkProviderIdentifier::for_key(
                required_provider_key(),
            )])
            .propagate_to_attributes(create_attr_aspects(&["foo"]));
        builder.build()
    });
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:800 TestAspects.ASPECT_REQUIRING_PROVIDER_SETS_DEFINITION
static ASPECT_REQUIRING_PROVIDER_SETS_DEFINITION: LazyLock<Arc<AspectDefinition>> =
    LazyLock::new(|| {
        let mut builder = AspectDefinition::builder(native(ASPECT_REQUIRING_PROVIDER_SETS.clone()));
        builder.require_starlark_provider_sets([
            vec![StarlarkProviderIdentifier::for_key(required_provider_key())],
            vec![StarlarkProviderIdentifier::for_key(required_provider2_key())],
        ]);
        builder.build()
    });
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:830 TestAspects.WARNING_ASPECT_DEFINITION
static WARNING_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> = LazyLock::new(|| {
    let mut builder = AspectDefinition::builder(native(WARNING_ASPECT.clone()));
    builder.propagate_to_attributes(create_attr_aspects(&["bar"]));
    builder.build()
});
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:858 TestAspects.ERROR_ASPECT_DEFINITION
static ERROR_ASPECT_DEFINITION: LazyLock<Arc<AspectDefinition>> = LazyLock::new(|| {
    let mut builder = AspectDefinition::builder(native(ERROR_ASPECT.clone()));
    builder.propagate_to_attributes(create_attr_aspects(&["bar"]));
    builder.build()
});
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:907 TestAspects.FALSE_ADVERTISEMENT_DEFINITION
static FALSE_ADVERTISEMENT_DEFINITION: LazyLock<Arc<AspectDefinition>> = LazyLock::new(|| {
    let mut builder = AspectDefinition::builder(native(FALSE_ADVERTISEMENT_ASPECT.clone()));
    builder.advertise_provider(&[StarlarkProviderIdentifier::for_key(required_provider_key())]);
    builder.build()
});

// ---------------------------------------------------------------------------------------------
// Mock rules
// ---------------------------------------------------------------------------------------------

/// `MockRule.ancestor(BASE_RULE.getClass())`.
fn base_rule_class() -> String {
    blaze_packages::native_rules::RuleDefinition::definition_class(&*BASE_RULE)
}

/// `MockRule.ancestor(BASE_RULE.getClass()).factory(factory)`.
fn derived(factory: FactoryClass) -> super::test_rule_class_provider::MockRuleStateBuilder {
    MockRule::ancestor(&[&base_rule_class()]).factory(factory)
}

/// `attr(name, LABEL_LIST).allowedFileTypes(FileTypeSet.ANY_FILE)`.
fn any_file_label_list(name: &str) -> AttributeBuilder {
    attribute(name, Type::LabelList, |a| {
        a.allowed_file_types(FileTypeSet::AnyFile);
    })
}

/// `any_file_label_list(name).aspect(aspect)`.
fn label_list_with_aspect(name: &str, aspect: Arc<dyn NativeAspectClass>) -> AttributeBuilder {
    let mut a = any_file_label_list(name);
    a.native_aspect(aspect);
    a
}

/// Java `TEST_ASPECT_PARAMETERS_EXTRACTOR`: `baz` when it is a non-empty string attribute.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:962 TestAspects.TEST_ASPECT_PARAMETERS_EXTRACTOR
static TEST_ASPECT_PARAMETERS_EXTRACTOR: LazyLock<AspectParametersExtractor> =
    LazyLock::new(|| {
        AspectParametersExtractor::new(|rule: &Rule| {
            if rule.is_attr_defined("baz", Type::String) {
                let value = match rule.get_attr("baz") {
                    Some(AttrValue::String(s)) => s,
                    other => panic!("NullPointerException: baz is {other:?}"),
                };
                if !value.is_empty() {
                    let mut builder = AspectParameters::builder();
                    builder.add_attribute("baz", &value);
                    return Some(builder.build());
                }
            }
            Some(AspectParameters::empty())
        })
    });

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:922 TestAspects.BASE_RULE
pub static BASE_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| MockRule::factory(DUMMY_RULE_FACTORY).define("base", vec![]))
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:925 TestAspects.FILE_PROVIDER_ASPECT_REQUIRING_RULE
pub static FILE_PROVIDER_ASPECT_REQUIRING_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(FILE_PROVIDER_FORWARDING_RULE_FACTORY).define(
            "file_provider_aspect",
            vec![attribute("dep", Type::Label, |a| {
                a.allowed_file_types(FileTypeSet::AnyFile)
                    .native_aspect(FILE_PROVIDER_ASPECT.clone());
            })],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:938 TestAspects.ASPECT_REQUIRING_RULE
pub static ASPECT_REQUIRING_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "aspect",
            vec![
                label_list_with_aspect("foo", SIMPLE_ASPECT.clone()),
                label_list_with_aspect("bar", SIMPLE_ASPECT.clone()),
            ],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:949 TestAspects.MULTI_ASPECT_RULE
pub static MULTI_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(MULTI_ASPECT_RULE_FACTORY).define(
            "multi_aspect",
            vec![
                attribute("foo", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .mandatory()
                        .native_aspect(FOO_PROVIDER_ASPECT.clone());
                }),
                attribute("bar", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .mandatory()
                        .native_aspect(BAR_PROVIDER_ASPECT.clone());
                }),
            ],
        )
    })
});

/// `(builder, env) -> builder.add(foo with aspect and extractor).add(attr("baz", STRING))`.
fn foo_with_extractor_and_baz(aspect: Arc<dyn NativeAspectClass>) -> MockRuleCustomBehavior {
    Arc::new(move |builder, _env| {
        let mut foo = any_file_label_list("foo");
        foo.native_aspect_with_extractor(aspect.clone(), TEST_ASPECT_PARAMETERS_EXTRACTOR.clone());
        builder.add(&foo).add(&attr("baz", Type::String));
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:973 TestAspects.ASPECT_REQUIRING_PROVIDER_RULE
pub static ASPECT_REQUIRING_PROVIDER_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define_custom(
            "aspect_requiring_provider",
            foo_with_extractor_and_baz(ASPECT_REQUIRING_PROVIDER.clone()),
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:987 TestAspects.ASPECT_REQUIRING_PROVIDER_SETS_RULE
pub static ASPECT_REQUIRING_PROVIDER_SETS_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "aspect_requiring_provider_sets",
            vec![
                label_list_with_aspect("foo", ASPECT_REQUIRING_PROVIDER_SETS.clone()),
                attr("baz", Type::String),
            ],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:997 TestAspects.EXTRA_ATTRIBUTE_ASPECT_RULE
pub static EXTRA_ATTRIBUTE_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "rule_with_extra_deps_aspect",
            vec![label_list_with_aspect(
                "foo",
                EXTRA_ATTRIBUTE_ASPECT.clone(),
            )],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1004 TestAspects.PACKAGE_GROUP_ATTRIBUTE_ASPECT_RULE
pub static PACKAGE_GROUP_ATTRIBUTE_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "rule_with_package_group_deps_aspect",
            vec![label_list_with_aspect(
                "foo",
                PACKAGE_GROUP_ATTRIBUTE_ASPECT.clone(),
            )],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1015 TestAspects.COMPUTED_ATTRIBUTE_ASPECT_RULE
pub static COMPUTED_ATTRIBUTE_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "rule_with_computed_deps_aspect",
            vec![label_list_with_aspect(
                "foo",
                COMPUTED_ATTRIBUTE_ASPECT.clone(),
            )],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1028 TestAspects.PARAMETERIZED_DEFINITION_ASPECT_RULE
pub static PARAMETERIZED_DEFINITION_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define_custom(
            "parametrized_definition_aspect",
            foo_with_extractor_and_baz(PARAMETRIZED_DEFINITION_ASPECT.clone()),
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1043 TestAspects.EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER_RULE
pub static EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER_RULE: LazyLock<MockRule> =
    LazyLock::new(|| {
        MockRule::new(|| {
            derived(DUMMY_RULE_FACTORY).define(
                "extra_attribute_aspect_requiring_provider",
                vec![label_list_with_aspect(
                    "foo",
                    EXTRA_ATTRIBUTE_ASPECT_REQUIRING_PROVIDER.clone(),
                )],
            )
        })
    });

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1052 TestAspects.ALL_ATTRIBUTES_ASPECT_RULE
pub static ALL_ATTRIBUTES_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "all_attributes_aspect",
            vec![label_list_with_aspect("foo", ALL_ATTRIBUTES_ASPECT.clone())],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1059 TestAspects.ALL_ATTRIBUTES_WITH_TOOL_ASPECT_RULE
pub static ALL_ATTRIBUTES_WITH_TOOL_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "all_attributes_with_tool_aspect",
            vec![label_list_with_aspect(
                "foo",
                ALL_ATTRIBUTES_WITH_TOOL_ASPECT.clone(),
            )],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1069 TestAspects.WARNING_ASPECT_RULE
pub static WARNING_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "warning_aspect",
            vec![
                label_list_with_aspect("foo", WARNING_ASPECT.clone()),
                any_file_label_list("bar"),
            ],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1079 TestAspects.ERROR_ASPECT_RULE
pub static ERROR_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "error_aspect",
            vec![
                label_list_with_aspect("foo", ERROR_ASPECT.clone()),
                any_file_label_list("bar"),
            ],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1089 TestAspects.SIMPLE_RULE
pub static SIMPLE_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "simple",
            vec![
                any_file_label_list("foo"),
                attribute("foo1", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile);
                }),
                attr("txt", Type::String),
            ],
        )
    })
});

/// `(builder, env) -> builder.add(foo).advertiseStarlarkProvider(forKey(key))`.
fn foo_advertising(key: fn() -> ProviderKey) -> MockRuleCustomBehavior {
    Arc::new(move |builder, _env| {
        builder
            .add(&any_file_label_list("foo"))
            .advertise_starlark_provider(vec![StarlarkProviderIdentifier::for_key(key())]);
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1098 TestAspects.HONEST_RULE
pub static HONEST_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define_custom("honest", foo_advertising(required_provider_key))
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1111 TestAspects.HONEST_RULE_2
pub static HONEST_RULE_2: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY_2)
            .define_custom("honest2", foo_advertising(required_provider2_key))
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1124 TestAspects.IMPLICIT_DEP_RULE
pub static IMPLICIT_DEP_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "implicit_dep",
            vec![attribute("$dep", Type::Label, |a| {
                a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                    "//extra:extra",
                ))));
            })],
        )
    })
});

/// Java `PLUGINS_LABEL_LIST`: `javaConfig.getPlugins()` of the target configuration.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1133 TestAspects.PLUGINS_LABEL_LIST
static PLUGINS_LABEL_LIST: LazyLock<Arc<LateBoundDefault>> = LazyLock::new(|| {
    Arc::new(
        LateBoundDefault::label_list(Some("JavaConfiguration"))
            .with_resolver_name("TestAspects.PLUGINS_LABEL_LIST"),
    )
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1137 TestAspects.LATE_BOUND_DEP_RULE
pub static LATE_BOUND_DEP_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "late_bound_dep",
            vec![attribute(":plugins", Type::LabelList, |a| {
                a.value_late_bound(PLUGINS_LABEL_LIST.clone());
            })],
        )
    })
});

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1145 TestAspects.FALSE_ADVERTISEMENT_ASPECT_RULE
pub static FALSE_ADVERTISEMENT_ASPECT_RULE: LazyLock<MockRule> = LazyLock::new(|| {
    MockRule::new(|| {
        derived(DUMMY_RULE_FACTORY).define(
            "false_advertisement_aspect",
            vec![attribute("deps", Type::LabelList, |a| {
                a.allowed_file_types(FileTypeSet::NoFile)
                    .native_aspect(FALSE_ADVERTISEMENT_ASPECT.clone());
            })],
        )
    })
});

// ---------------------------------------------------------------------------------------------
// The AnalysisTestCase seams
// ---------------------------------------------------------------------------------------------

impl BuildViewTestCase {
    /// Makes `rules` available in tests, in addition to all the rules available to Blaze at
    /// running time (e.g., java_library), with the aspects of this file.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:656 AnalysisTestCase.setRulesAvailableInTests
    pub fn set_rules_available_in_tests(&mut self, rules: Vec<Box<dyn NativeRuleDefinition>>) {
        // Not all of these aspects are needed for all tests, but it makes it simple to offer
        // them all.
        self.set_rules_and_aspects_available_in_tests(
            vec![
                SIMPLE_ASPECT.clone(),
                PARAMETRIZED_DEFINITION_ASPECT.clone(),
                ASPECT_REQUIRING_PROVIDER.clone(),
                FALSE_ADVERTISEMENT_ASPECT.clone(),
                ALL_ATTRIBUTES_ASPECT.clone(),
                ALL_ATTRIBUTES_WITH_TOOL_ASPECT.clone(),
                BAR_PROVIDER_ASPECT.clone(),
                EXTRA_ATTRIBUTE_ASPECT.clone(),
                PACKAGE_GROUP_ATTRIBUTE_ASPECT.clone(),
                COMPUTED_ATTRIBUTE_ASPECT.clone(),
                FILE_PROVIDER_ASPECT.clone(),
                FOO_PROVIDER_ASPECT.clone(),
                ASPECT_REQUIRING_PROVIDER_SETS.clone(),
                WARNING_ASPECT.clone(),
                ERROR_ASPECT.clone(),
            ],
            rules,
        );
    }

    /// Makes `aspects` and `rules` available in tests, in addition to all the rules available
    /// to Blaze at running time (e.g., java_library).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:682 AnalysisTestCase.setRulesAndAspectsAvailableInTests
    pub fn set_rules_and_aspects_available_in_tests(
        &mut self,
        aspects: Vec<Arc<dyn TestNativeAspect>>,
        rules: Vec<Box<dyn NativeRuleDefinition>>,
    ) {
        let mut builder = ConfiguredRuleClassProviderBuilder::new();
        TestRuleClassProvider::add_standard_rules(&mut builder);
        for aspect in aspects {
            builder.add_native_aspect_class(aspect);
        }
        for rule in rules {
            builder.add_rule_definition(rule);
        }
        self.use_rule_class_provider(builder.build());
        if let Err(e) = self.update(&[]) {
            panic!("AnalysisTestCase.update failed: {e:?}");
        }
    }
}

/// Keeps the trait in scope for `get_attribute_names` on the rule context's attributes.
#[allow(unused)]
fn _uses(_: &dyn AttributeMap, _: &dyn RuleOrMacroInstance, _: &dyn NativeRuleDefinition) {}
