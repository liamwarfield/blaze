//! `android_common`: port of `rules/android/AndroidStarlarkCommon.java` (a .bzl toplevel of
//! `BazelRuleClassProvider`, exported to rules_android only once
//! `--incompatible_stop_exporting_language_modules` is set).

use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use blaze_actions::Artifact;
use blaze_actions::analysis::actions::custom_command_line::CustomCommandLine;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_analysis::actions::spawn_action_template::{
    OutputPathMapper, SpawnActionTemplateBuilder,
};
use blaze_analysis::providers::file_provider::FilesToRunProvider;
use blaze_analysis::rule::RuleContext;
use blaze_analysis::starlark::starlark_action_factory::files_to_run_provider_from_value;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::none::NoneType;
use starlark::values::{NoSerialize, OwnedFrozenValue, StarlarkValue, Value, starlark_value};

use super::android_common::{get_source_directory_relative_path_from_resource, merger_dexopts};
use crate::python::py_builtins::{ctx_param, param_type_error};

/// Common utilities and functionality related to Android rules.
// Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:51 AndroidStarlarkCommon
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct AndroidStarlarkCommon;

starlark_simple_value!(AndroidStarlarkCommon);

/// Java's default `StarlarkValue.repr`.
// Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
const ANDROID_COMMON_REPR: &str =
    "<unknown object com.google.devtools.build.lib.rules.android.AndroidStarlarkCommon>";

impl fmt::Display for AndroidStarlarkCommon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ANDROID_COMMON_REPR)
    }
}

/// `new AndroidStarlarkCommon()`, frozen: the value of the `android_common` toplevel in the
/// analysis-capable environment (`blaze_rules::bazel_environment`).
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:282 BazelRuleClassProvider.ANDROID_RULES
pub fn android_common_value() -> OwnedFrozenValue {
    blaze_packages::builtins::env::freeze_value(|m| m.heap().alloc(AndroidStarlarkCommon))
}

#[starlark_value(type = "android_common")]
impl<'v> StarlarkValue<'v> for AndroidStarlarkCommon {
    // Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:51 AndroidStarlarkCommon (Object.toString and hashCode: no override).
    // Oracle: ~/.cache/blaze/work/debugger-fix/probe-pa/p1e.txt (p1e2-default.txt and p1e2-flag.txt, r72_android_common: loaded at the default).
    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(blaze_starlark::java_object::JavaToStringLazy(Box::new(
            move || {
                blaze_util::java_class::object_to_string(
                    "com.google.devtools.build.lib.rules.android.AndroidStarlarkCommon",
                    blaze_util::java_class::identity_hash_code(self),
                )
            },
        )));
    }

    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("android_common", android_common_methods);
        Some(RES.methods())
    }

    fn collect_repr(&self, collector: &mut String) {
        collector.push_str(ANDROID_COMMON_REPR);
    }
}

/// `Starlark.errorf(...)`.
fn errorf(msg: String) -> starlark::Error {
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

/// An `Artifact` parameter.
fn artifact_param(method: &str, param: &str, v: Value) -> starlark::Result<Artifact> {
    artifact_from_value(v).ok_or_else(|| param_type_error(method, param, v, "File"))
}

#[starlark_module]
fn android_common_methods(builder: &mut MethodsBuilder) {
    /// Returns a source directory for Android resource file. The source directory is a prefix of
    /// resource's relative path up to a directory that designates resource kind (cf.
    /// http://developer.android.com/guide/topics/resources/providing-resources.html).
    // Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:70 AndroidStarlarkCommon.getSourceDirectoryRelativePathFromResource
    fn resource_source_directory<'v>(
        this: &AndroidStarlarkCommon,
        #[starlark(require = pos)] resource: Value<'v>,
    ) -> starlark::Result<String> {
        let _ = this;
        let resource = artifact_param("resource_source_directory", "resource", resource)?;
        // `AndroidCommon.getSourceDirectoryRelativePathFromResource(resource).toString()`: a
        // resource outside a resource directory is a NullPointerException, which crashes Bazel.
        match get_source_directory_relative_path_from_resource(&resource) {
            Some(path) => Ok(path.get_path_string().to_owned()),
            // The JDK's helpful NullPointerException message (oracle, 2026-12-02).
            None => panic!(
                "NullPointerException: Cannot invoke \"com.google.devtools.build.lib.vfs.PathFragment.toString()\" \
                 because the return value of \"com.google.devtools.build.lib.rules.android.AndroidCommon.getSourceDirectoryRelativePathFromResource(com.google.devtools.build.lib.actions.Artifact)\" \
                 is null"
            ),
        }
    }

    /// Creates a list of DexMerger actions to be run in parallel, each action taking one shard
    /// from the input directory, merging all the dex archives inside the shard to a single
    /// dexarchive under the output directory.
    // Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:127 AndroidStarlarkCommon.createDexMergerActions
    fn create_dex_merger_actions<'v>(
        this: &AndroidStarlarkCommon,
        #[starlark(require = pos)] ctx: Value<'v>,
        #[starlark(require = named)] output: Value<'v>,
        #[starlark(require = named)] input: Value<'v>,
        #[starlark(require = named)] dexopts: Option<Value<'v>>,
        #[starlark(require = named)] dexmerger: Value<'v>,
        #[starlark(require = named)] min_sdk_version: Option<Value<'v>>,
        #[starlark(require = named)] desugar_globals: Option<Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        let _ = this;
        const METHOD: &str = "create_dex_merger_actions";
        let rule_context = ctx_param(METHOD, ctx)?;
        let output = artifact_param(METHOD, "output", output)?;
        let input = artifact_param(METHOD, "input", input)?;
        let dexopts = match dexopts {
            // defaultValue = "[]"
            None => Vec::new(),
            Some(v) => {
                let heap = eval.heap();
                if !crate::cpp::util::is_sequence(v) {
                    return Err(param_type_error(METHOD, "dexopts", v, "sequence"));
                }
                crate::cpp::util::sequence_cast_strings(v, "dexopts", heap)?
            }
        };
        let dexmerger = files_to_run_provider_from_value(dexmerger).ok_or_else(|| {
            param_type_error(METHOD, "dexmerger", dexmerger, "FilesToRunProvider")
        })?;
        let min_sdk_version = match min_sdk_version {
            // defaultValue = "0"
            None => 0,
            Some(v) => {
                if v.get_type() != "int" {
                    return Err(param_type_error(METHOD, "min_sdk_version", v, "int"));
                }
                // StarlarkInt.toInt("min_sdk_version")
                v.unpack_i32().ok_or_else(|| {
                    errorf(format!(
                        "got {} for min_sdk_version, want value in signed 32-bit range",
                        v.to_repr()
                    ))
                })?
            }
        };
        // desugar_globals: Artifact or None (defaultValue = "None").
        let desugar_globals = match desugar_globals {
            None => None,
            Some(v) if v.is_none() => None,
            Some(v) => Some(artifact_from_value(v).ok_or_else(|| {
                param_type_error(METHOD, "desugar_globals", v, "File or NoneType")
            })?),
        };
        // (SpecialArtifact) output, (SpecialArtifact) input
        for artifact in [&output, &input] {
            if !artifact.is_tree_artifact() {
                panic!(
                    "ClassCastException: {} cannot be cast to SpecialArtifact",
                    artifact.get_exec_path_string()
                );
            }
        }
        create_templated_merger_actions(
            &rule_context,
            output,
            input,
            &dexopts,
            &dexmerger,
            min_sdk_version,
            desugar_globals,
        );
        Ok(NoneType)
    }
}

// Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:146 AndroidStarlarkCommon.createTemplatedMergerActions
fn create_templated_merger_actions(
    rule_context: &RuleContext,
    output_tree: Artifact,
    input_tree: Artifact,
    dexopts: &[String],
    executable: &FilesToRunProvider,
    min_sdk_version: i32,
    desugar_globals: Option<Artifact>,
) {
    let output_path_mapper: OutputPathMapper = Arc::new(|tree_file_artifact: &Artifact| {
        // TreeFileArtifact::getParentRelativePath
        tree_file_artifact
            .get_parent_relative_path()
            .expect("a TreeFileArtifact")
    });
    let mut dexmerger = SpawnActionTemplateBuilder::new(input_tree.clone(), output_tree.clone());
    dexmerger
        .set_executable_files_to_run(executable)
        .set_mnemonics("DexShardsToMerge", "DexMerger")
        .set_output_path_mapper(output_path_mapper);
    let mut command_line = CustomCommandLine::builder();
    command_line
        .add_placeholder_tree_artifact_exec_path_with_arg("--input", Some(input_tree))
        .add_placeholder_tree_artifact_exec_path_with_arg("--output", Some(output_tree))
        .add("--multidex=given_shard")
        .add_all(merger_dexopts(
            rule_context,
            dexopts
                .iter()
                .map(String::as_str)
                .filter(|d| *d != "--minimal-main-dex"),
        ));
    if min_sdk_version > 0 {
        command_line.add_with_arg("--min_sdk_version", Some(min_sdk_version.to_string()));
    }
    // fromNoneable(desugarGlobals, Artifact.class)
    if let Some(desugar_globals_artifact) = desugar_globals {
        dexmerger.add_common_inputs([desugar_globals_artifact.clone()]);
        command_line.add_path_with_arg(
            "--global_synthetics_path",
            Some(desugar_globals_artifact.get_exec_path().clone()),
        );
    }
    dexmerger.set_command_line_template(command_line.build());
    rule_context.register_action(Arc::new(dexmerger.build(rule_context.get_action_owner())));
}

// The Java helpers `isNone` and `fromNoneable` are the `is_none()` checks above.
// Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:189 AndroidStarlarkCommon.isNone
// Java: com/google/devtools/build/lib/rules/android/AndroidStarlarkCommon.java:205 AndroidStarlarkCommon.fromNoneable
