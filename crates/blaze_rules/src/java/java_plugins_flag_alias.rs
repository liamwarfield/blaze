//! The implementation of `java_plugins_flag_alias` (Java
//! `rules/java/JavaPluginsFlagAliasRule.JavaPluginsFlagAlias`): provides the plugins specified
//! by the `--plugin` flag, as native `JavaPluginInfo` instances (`JavaPluginInfo` is a
//! `NativeInfo` whose provider is a `StarlarkProviderWrapper` of rules_java's `JavaPluginInfo`).
//!
//! The rule class is `blaze_packages::native_rules::java_rules::JavaPluginsFlagAliasRule`.

use std::fmt;

use allocative::Allocative;
use blaze_analysis::configured_rule_class_provider::{
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::info::{InfoProviderKey, freeze_native_info};
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::rule::depsets::{artifacts_to_depset, depset_value, strings_to_depset};
use blaze_analysis::rule::rule_configured_target_builder::{
    RuleConfiguredTargetBuildError, RuleConfiguredTargetBuilder,
};
use blaze_analysis::rule::rule_context::RuleContext;
use blaze_analysis::rule::rule_error_consumer::RuleErrorConsumer;
use blaze_cmdline::Label;
use blaze_packages::rule_class::ProviderKey;
use blaze_starlark::structs::{DeeplyImmutable, StructureMarker};
use starlark::any::ProvidesStaticType;
use starlark::environment::Module;
use starlark::starlark_simple_value;
use starlark::values::{
    Demand, Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value,
};

use super::java_plugin_info::{self, JavaPluginData, JavaPluginInfo};

/// The labels allowed to instantiate the private rule.
// Java: com/google/devtools/build/lib/rules/java/JavaPluginsFlagAliasRule.java:42 JavaPluginsFlagAliasRule.ALLOWLISTED_LABELS
fn allowlisted_labels() -> [Label; 2] {
    [
        Label::parse_canonical_unchecked("//tools/jdk:java_plugins_flag_alias"),
        Label::parse_canonical_unchecked("@bazel_tools//tools/jdk:java_plugins_flag_alias"),
    ]
}

/// Implementation of the 'java_plugins_flag_alias' rule. Provides plugins specified by the
/// --plugin flag.
// Java: com/google/devtools/build/lib/rules/java/JavaPluginsFlagAliasRule.java:75 JavaPluginsFlagAliasRule.JavaPluginsFlagAlias
pub struct JavaPluginsFlagAlias;

impl RuleConfiguredTargetFactory for JavaPluginsFlagAlias {
    // Java: com/google/devtools/build/lib/rules/java/JavaPluginsFlagAliasRule.java:78 JavaPluginsFlagAliasRule.JavaPluginsFlagAlias.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let rule_context: &RuleContext = rule_context;
        if !allowlisted_labels().contains(rule_context.get_label()) {
            rule_context.rule_error(&format!(
                "Rule {} cannot use private rule",
                rule_context.get_label()
            ));
            return Ok(None);
        }

        let mut plugins = get_prerequisites(rule_context, &java_plugin_info::provider_key())?;
        if plugins.is_empty() {
            plugins =
                get_prerequisites(rule_context, &java_plugin_info::rules_java_provider_key_())?;
        }
        let java_plugin_info =
            JavaPluginInfo::merge_without_java_outputs(&plugins, java_plugin_info::provider_key());
        let rules_java_provider_info = JavaPluginInfo::merge_without_java_outputs(
            &plugins,
            java_plugin_info::rules_java_provider_key_(),
        );
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .add_starlark_declared_provider(freeze_native_info(JavaPluginInfoValue(
                java_plugin_info,
            )))
            .add_starlark_declared_provider(freeze_native_info(JavaPluginInfoValue(
                rules_java_provider_info,
            )))
            .add_provider(RunfilesProvider::empty());
        match builder.build() {
            Ok(t) => Ok(t),
            Err(RuleConfiguredTargetBuildError::ActionConflict(m)) => {
                Err(CreateConfiguredTargetError::ActionConflict(m))
            }
            Err(RuleConfiguredTargetBuildError::Interrupted) => {
                Err(CreateConfiguredTargetError::Interrupted)
            }
        }
    }
}

/// `ruleContext.getRulePrerequisitesCollection().getPrerequisites(":java_plugins", provider)`:
/// the wrapped provider of every prerequisite that has it.
// Java: com/google/devtools/build/lib/analysis/PrerequisitesCollection.java PrerequisitesCollection.getPrerequisites
fn get_prerequisites(
    rule_context: &RuleContext,
    key: &ProviderKey,
) -> Result<Vec<JavaPluginInfo>, CreateConfiguredTargetError> {
    let mut result = Vec::new();
    for prerequisite in rule_context
        .get_rule_prerequisites_collection()
        .get_prerequisites(":java_plugins")
    {
        let Some(info) = blaze_analysis::configuredtargets::get_info(&prerequisite, key) else {
            continue;
        };
        // Java: StarlarkProviderWrapper.wrap (a RuleErrorException is reported by the caller).
        if let Some(native) = info.value().downcast_ref::<JavaPluginInfoValue>() {
            result.push(native.0.clone());
            continue;
        }
        let wrapped = Module::with_temp_heap(|module| {
            // SAFETY: `info` keeps the frozen heap alive for the duration of the closure.
            let value = unsafe { info.unchecked_frozen_value() }.to_value();
            JavaPluginInfo::wrap(value, module.heap()).map_err(|e| e.to_string())
        });
        match wrapped {
            Ok(w) => result.push(w),
            Err(message) => {
                return Err(rule_context.throw_with_rule_error(&message).into());
            }
        }
    }
    Ok(result)
}

/// A native `JavaOutput` (a record implementing `JavaOutputApi`, a `StructApi`), as Starlark
/// sees it.
// Java: com/google/devtools/build/lib/rules/java/JavaOutput.java:47 JavaOutput
// Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaOutputApi.java:25 JavaOutputApi
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct JavaOutputValue(#[allocative(skip)] pub super::java_output::JavaOutput);

starlark_simple_value!(JavaOutputValue);

impl fmt::Display for JavaOutputValue {
    /// `StarlarkValue.repr`'s default: the record overrides neither `repr` nor `StructApi` does.
    // Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<unknown object com.google.devtools.build.lib.rules.java.JavaOutput>")
    }
}

/// The struct fields of `JavaOutputApi`, in Java's (sorted) `dir` order.
const JAVA_OUTPUT_FIELDS: [&str; 12] = [
    "class_jar",
    "compile_jar",
    "compile_jdeps",
    "generated_class_jar",
    "generated_source_jar",
    "header_compilation_jar",
    "ijar",
    "jdeps",
    "manifest_proto",
    "native_headers_jar",
    "source_jar",
    "source_jars",
];

/// `Starlark.type`: the `@StarlarkBuiltin` of `StructApi`, "struct".
#[starlark_value(type = "struct")]
impl<'v> StarlarkValue<'v> for JavaOutputValue {
    // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaOutputApi.java:27 JavaOutputApi.getClassJar
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        let file = |a: Option<&blaze_actions::Artifact>| match a {
            Some(a) => heap.alloc(
                blaze_actions::analysis::starlark::starlark_file::StarlarkFile::new(a.clone()),
            ),
            None => Value::new_none(),
        };
        let output = &self.0;
        Some(match attribute {
            "class_jar" => file(Some(output.get_class_jar())),
            // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaOutputApi.java:31 JavaOutputApi.getIJar
            "ijar" => file(output.get_i_jar()),
            "compile_jar" => file(output.get_compile_jar()),
            "header_compilation_jar" => file(output.get_header_compilation_jar()),
            "compile_jdeps" => file(output.get_compile_jdeps()),
            "generated_class_jar" => file(output.get_generated_class_jar()),
            "generated_source_jar" => file(output.get_generated_source_jar()),
            "native_headers_jar" => file(output.get_native_headers_jar()),
            "manifest_proto" => file(output.get_manifest_proto()),
            "jdeps" => file(output.get_jdeps()),
            // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaOutputApi.java:110 JavaOutputApi.getSrcJar
            "source_jar" => file(output.get_src_jar().as_ref()),
            // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaOutputApi.java:119 JavaOutputApi.getSrcJarsStarlark
            "source_jars" => depset_value(heap, &output.get_src_jars_starlark()),
            _ => return None,
        })
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        JAVA_OUTPUT_FIELDS.contains(&attribute)
    }

    fn dir_attr(&self) -> Vec<String> {
        JAVA_OUTPUT_FIELDS.iter().map(|s| s.to_string()).collect()
    }
}

/// A native `JavaPluginInfo` (Java's `AutoValue_JavaPluginInfo`), as Starlark sees it.
// Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:48 JavaPluginInfo
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct JavaPluginInfoValue(#[allocative(skip)] pub JavaPluginInfo);

starlark_simple_value!(JavaPluginInfoValue);

impl fmt::Display for JavaPluginInfoValue {
    // `toString()` is `Starlark.repr(this)`: NativeInfo.repr over the legacy fields.
    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:140 NativeInfo.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::new();
        blaze_analysis::info::native_info_collect_repr(self, &mut s);
        f.write_str(&s)
    }
}

#[starlark_value(type = "JavaPluginInfo")]
impl<'v> StarlarkValue<'v> for JavaPluginInfoValue {
    // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaPluginInfoApi.java:38 JavaPluginInfoApi.plugins
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            "plugins" => Some(heap.alloc(JavaPluginDataValue(self.0.plugins().clone()))),
            // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaPluginInfoApi.java:49 JavaPluginInfoApi.apiGeneratingPlugins
            "api_generating_plugins" => {
                Some(heap.alloc(JavaPluginDataValue(self.0.api_generating_plugins().clone())))
            }
            // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaPluginInfoApi.java:84 JavaPluginInfoApi.getJavaOutputs
            // (The flag alias, the only creator of a native JavaPluginInfo, merges without Java
            // outputs, so the list is empty there; the getter is Java's for any info.)
            "java_outputs" => {
                let outputs: Vec<Value<'v>> = self
                    .0
                    .get_java_outputs()
                    .iter()
                    .map(|output| heap.alloc(JavaOutputValue(output.clone())))
                    .collect();
                Some(starlark::values::list::alloc_immutable_list(heap, &outputs))
            }
            _ => None,
        }
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        matches!(
            attribute,
            "plugins" | "api_generating_plugins" | "java_outputs"
        )
    }

    fn dir_attr(&self) -> Vec<String> {
        vec![
            "api_generating_plugins".to_owned(),
            "java_outputs".to_owned(),
            "plugins".to_owned(),
        ]
    }

    /// `AutoValue_JavaPluginInfo.equals`: the same `plugins`, `apiGeneratingPlugins` and
    /// `providerType` (a `JavaPluginData` compares its nested sets by identity).
    // Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:47 JavaPluginInfo (@AutoValue equals)
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<JavaPluginInfoValue>()
            .is_some_and(|o| {
                o.0.plugins() == self.0.plugins()
                    && o.0.api_generating_plugins() == self.0.api_generating_plugins()
                    && o.0.get_provider() == self.0.get_provider()
            }))
    }

    /// `AutoValue_JavaPluginInfo.hashCode` over the same three properties; hashable (a
    /// NativeInfo is immutable).
    // Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:47 JavaPluginInfo (@AutoValue hashCode)
    fn write_hash(&self, hasher: &mut starlark_map::StarlarkHasher) -> starlark::Result<()> {
        use std::hash::Hash;
        for data in [self.0.plugins(), self.0.api_generating_plugins()] {
            data.processor_classes().hash(hasher);
            data.processor_classpath().hash(hasher);
            data.data().hash(hasher);
        }
        self.0.get_provider().hash(hasher);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:125 NativeInfo.repr
    fn collect_repr(&self, collector: &mut String) {
        blaze_analysis::info::native_info_collect_repr(self, collector)
    }

    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        // Java: getProvider() is the provider type it was created with (PROVIDER or
        // RULES_JAVA_PROVIDER).
        demand.provide_value(InfoProviderKey(self.0.get_provider().clone()));
        demand.provide_value(StructureMarker { native_info: true });
        demand.provide_value(DeeplyImmutable);
    }
}

/// `JavaPluginInfo.JavaPluginData` as Starlark sees it (a `StructApi`).
// Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:141 JavaPluginInfo.JavaPluginData
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct JavaPluginDataValue(#[allocative(skip)] pub JavaPluginData);

starlark_simple_value!(JavaPluginDataValue);

impl fmt::Display for JavaPluginDataValue {
    /// `StarlarkValue.repr` (the AutoValue class does not override it): `<unknown object ` and
    /// the class name.
    // Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "<unknown object com.google.devtools.build.lib.rules.java.AutoValue_JavaPluginInfo_JavaPluginData>",
        )
    }
}

#[starlark_value(type = "JavaPluginData")]
impl<'v> StarlarkValue<'v> for JavaPluginDataValue {
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            // Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:199 JavaPluginInfo.JavaPluginData.getProcessorJarsForStarlark
            "processor_jars" => Some(depset_value(
                heap,
                &artifacts_to_depset(self.0.processor_classpath()),
            )),
            // Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:204 JavaPluginInfo.JavaPluginData.getProcessorClassesForStarlark
            "processor_classes" => Some(depset_value(
                heap,
                &strings_to_depset(self.0.processor_classes()),
            )),
            // Java: com/google/devtools/build/lib/rules/java/JavaPluginInfo.java:209 JavaPluginInfo.JavaPluginData.getProcessorDataForStarlark
            "processor_data" => Some(depset_value(heap, &artifacts_to_depset(self.0.data()))),
            _ => None,
        }
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        matches!(
            attribute,
            "processor_jars" | "processor_classes" | "processor_data"
        )
    }

    fn dir_attr(&self) -> Vec<String> {
        vec![
            "processor_classes".to_owned(),
            "processor_data".to_owned(),
            "processor_jars".to_owned(),
        ]
    }

    // Java: com/google/devtools/build/lib/starlarkbuildapi/java/JavaPluginInfoApi.java:75 JavaPluginInfoApi.JavaPluginDataApi.isImmutable
    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(StructureMarker { native_info: false });
        demand.provide_value(DeeplyImmutable);
    }
}
