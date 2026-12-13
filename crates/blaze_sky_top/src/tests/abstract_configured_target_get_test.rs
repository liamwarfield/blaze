//! Blaze-only tests of `AbstractConfiguredTarget.get(String)` (AbstractConfiguredTarget.java:217),
//! ported as `blaze_analysis::configuredtargets::get_legacy`. No JUnit test at the pin covers the
//! method directly; JUnit tests that call it (e.g. `JavaStarlarkApiTest.testJavaRuntimeProviderFiles`,
//! `configuredTarget.get("files")`) depend on it. One test per arm of Java's switch, plus the
//! alias forwarding (AliasConfiguredTarget.java:182) and the fallback to the target's own legacy
//! keys.

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::{get_info, get_legacy};
use blaze_analysis::info::downcast_info;
use blaze_analysis::providers::file_provider::FilesToRunProvider;
use blaze_analysis::providers::output_group_info::OutputGroupInfo;
use blaze_analysis::providers::starlark_runfiles::StarlarkRunfiles;
use blaze_packages::starlark_defs::builtin_providers::OUTPUT_GROUP_INFO;
use blaze_starlark::depset::Depset;
use starlark::values::OwnedFrozenValue;

use crate::testing::{BuildViewTestCase, pretty_artifact_names};

/// An executable Starlark rule `//a:r` whose `DefaultInfo` sets every field `get(String)` reads,
/// and an alias `//a:al` of it.
fn scenario() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "a/defs.bzl",
        &[
            "def _impl(ctx):",
            "    exe = ctx.actions.declare_file(ctx.label.name + '.exe')",
            "    ctx.actions.write(exe, '', is_executable = True)",
            "    extra = ctx.actions.declare_file(ctx.label.name + '.extra')",
            "    ctx.actions.write(extra, '')",
            "    return [",
            "        DefaultInfo(",
            "            executable = exe,",
            "            files = depset([exe, extra]),",
            "            default_runfiles = ctx.runfiles(files = ctx.files.default_data),",
            "            data_runfiles = ctx.runfiles(files = ctx.files.data_data),",
            "        ),",
            "        OutputGroupInfo(group = depset([extra])),",
            "    ]",
            "",
            "r = rule(",
            "    _impl,",
            "    executable = True,",
            "    attrs = {",
            "        'default_data': attr.label_list(allow_files = True),",
            "        'data_data': attr.label_list(allow_files = True),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load(':defs.bzl', 'r')",
            "r(name = 'r', default_data = ['d.txt'], data_data = ['e.txt'])",
            "alias(name = 'al', actual = ':r')",
        ],
    );
    t
}

fn target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: {label}"))
}

/// The artifacts of a frozen depset of `File`s, in its order.
fn depset_artifacts(value: &OwnedFrozenValue) -> Vec<Artifact> {
    // SAFETY: the value is used only while `value` (which keeps its frozen heap alive) lives.
    let v = unsafe { value.unchecked_frozen_value() }.to_value();
    Depset::from_value(v)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Depset", v.get_type()))
        .to_list()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|x| {
            artifact_from_value(x)
                .unwrap_or_else(|| panic!("ClassCastException: {} is not a File", x.get_type()))
        })
        .collect()
}

/// The pretty names of the artifacts of a frozen `runfiles` value.
fn runfiles_artifact_names(value: &OwnedFrozenValue) -> Vec<String> {
    let runfiles = downcast_info::<StarlarkRunfiles>(value)
        .expect("ClassCastException: not a Runfiles")
        .runfiles();
    pretty_artifact_names(runfiles.get_artifacts().to_list().iter())
}

// Java: AbstractConfiguredTarget.java:220 `case FILES_FIELD -> getDefaultProvider().getFiles()`.
#[test]
fn get_files_is_the_default_provider_files() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    let files = get_legacy(&ct, "files").expect("NullPointerException: files");
    assert_eq!(
        pretty_artifact_names(&depset_artifacts(&files)),
        ["a/r.exe", "a/r.extra"]
    );
}

// Java: AbstractConfiguredTarget.java:221
// `case DEFAULT_RUNFILES_FIELD -> getDefaultProvider().getDefaultRunfiles()`.
#[test]
fn get_default_runfiles_is_the_default_provider_default_runfiles() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    let runfiles =
        get_legacy(&ct, "default_runfiles").expect("NullPointerException: default_runfiles");
    let names = runfiles_artifact_names(&runfiles);
    assert!(names.contains(&"a/d.txt".to_string()), "{names:?}");
    assert!(!names.contains(&"a/e.txt".to_string()), "{names:?}");
}

// Java: AbstractConfiguredTarget.java:222
// `case DATA_RUNFILES_FIELD -> getDefaultProvider().getDataRunfiles()`.
#[test]
fn get_data_runfiles_is_the_default_provider_data_runfiles() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    let runfiles = get_legacy(&ct, "data_runfiles").expect("NullPointerException: data_runfiles");
    let names = runfiles_artifact_names(&runfiles);
    assert!(names.contains(&"a/e.txt".to_string()), "{names:?}");
    assert!(!names.contains(&"a/d.txt".to_string()), "{names:?}");
}

// Java: AbstractConfiguredTarget.java:223
// `case FilesToRunProvider.STARLARK_NAME -> getDefaultProvider().getFilesToRun()`.
#[test]
fn get_files_to_run_is_the_default_provider_files_to_run() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    let files_to_run = get_legacy(&ct, "files_to_run").expect("NullPointerException: files_to_run");
    let provider = downcast_info::<FilesToRunProvider>(&files_to_run)
        .expect("ClassCastException: not a FilesToRunProvider");
    assert_eq!(
        provider.get_executable().map(|a| a.pretty_print()),
        Some("a/r.exe".to_string())
    );
}

// Java: AbstractConfiguredTarget.java:224
// `case OutputGroupInfo.STARLARK_NAME -> get(OutputGroupInfo.STARLARK_CONSTRUCTOR)`.
#[test]
fn get_output_groups_is_the_output_group_info() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    let output_groups =
        get_legacy(&ct, "output_groups").expect("NullPointerException: output_groups");
    let info = downcast_info::<OutputGroupInfo>(&output_groups)
        .expect("ClassCastException: not an OutputGroupInfo");
    assert_eq!(
        pretty_artifact_names(info.get_output_group("group").to_list().iter()),
        ["a/r.extra"]
    );
    let by_key = get_info(&ct, &OUTPUT_GROUP_INFO.key()).expect("NullPointerException");
    let by_key = downcast_info::<OutputGroupInfo>(&by_key).expect("ClassCastException");
    assert_eq!(
        pretty_artifact_names(by_key.get_output_group("group").to_list().iter()),
        pretty_artifact_names(info.get_output_group("group").to_list().iter())
    );
}

// Java: AliasConfiguredTarget.java:182 `get(String providerKey)` is `actual.get(providerKey)`.
#[test]
fn get_on_an_alias_is_the_actual_targets_get() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:al");
    let files = get_legacy(&ct, "files").expect("NullPointerException: files");
    assert_eq!(
        pretty_artifact_names(&depset_artifacts(&files)),
        ["a/r.exe", "a/r.extra"]
    );
}

// Java: AbstractConfiguredTarget.java:225 `default -> rawGetStarlarkProvider(providerKey)`: a
// Starlark rule target has no legacy key of that name (RuleConfiguredTarget.java:271
// rawGetStarlarkProvider(String) finds none in its providers: null).
#[test]
fn get_of_another_key_is_the_targets_own_legacy_key() {
    let mut t = scenario();
    let ct = target(&mut t, "//a:r");
    assert!(get_legacy(&ct, "no_such_key").is_none());
}
