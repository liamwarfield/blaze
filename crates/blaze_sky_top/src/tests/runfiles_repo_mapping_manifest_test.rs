//! Port of `src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java`
//! (a `BuildViewTestCase` with external repositories and a module registry).

use blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingManifestAction;

use crate::testing::BuildViewTestCase;
use crate::testing::fake_registry::create_module_key;

/// The test case, with `allowExternalRepositories()` true (the harness always allows them: its
/// registry is passed as `--registry`), and `@Before setupBareBinaryRule`: a Bazel module
/// bare_rule@1.0, which provides a bare_binary rule that passes along runfiles in the data
/// attribute, and does nothing else.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:40 RunfilesRepoMappingManifestTest.allowExternalRepositories
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:49 RunfilesRepoMappingManifestTest.setupBareBinaryRule
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.registry().add_module(
        &create_module_key("bare_rule", "1.0"),
        &["module(name='bare_rule',version='1.0')"],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "bare_rule+1.0/REPO.bazel"), &[]);
    t.scratch.overwrite_file(
        &module_file(&t, "bare_rule+1.0/defs.bzl"),
        &[
            "def _bare_binary_impl(ctx):",
            "  exe = ctx.actions.declare_file(ctx.label.name)",
            "  ctx.actions.write(exe, 'i got nothing', True)",
            "  runfiles = ctx.runfiles(files=ctx.files.data)",
            "  for data in ctx.attr.data:",
            "    runfiles = runfiles.merge(data[DefaultInfo].default_runfiles)",
            "  return DefaultInfo(files=depset(direct=[exe]), executable=exe, runfiles=runfiles)",
            "bare_binary=rule(",
            "  implementation=_bare_binary_impl,",
            "  attrs={'data':attr.label_list(allow_files=True)},",
            "  executable=True,",
            ")",
        ],
    );
    t.scratch.overwrite_file(
        &module_file(&t, "bare_rule+1.0/BUILD"),
        &[
            "load('//:defs.bzl', 'bare_binary')",
            "bare_binary(name='bare_binary')",
        ],
    );
    t
}

/// `moduleRoot.getRelative(path).getPathString()`.
fn module_file(t: &BuildViewTestCase, path: &str) -> String {
    t.module_root
        .get_relative(&blaze_vfs::PathFragment::create(path))
        .get_path_string()
        .to_string()
}

/// `getRuleClassProvider().getRunfilesPrefix()`: the test case's provider is Bazel's
/// (`RuleClassProvider::create_bazel()`, the harness default).
fn runfiles_prefix() -> String {
    blaze_packages::native_rules::RuleClassProvider::create_bazel()
        .get_runfiles_prefix()
        .expect("a runfiles prefix")
        .to_string()
}

/// `getRunfilesSupport(label)`: `getFilesToRunProvider(getConfiguredTarget(label))
/// .getRunfilesSupport()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1908 BuildViewTestCase.getRunfilesSupport
fn get_runfiles_support(
    t: &mut BuildViewTestCase,
    label: &str,
) -> std::sync::Arc<blaze_actions::analysis::runfiles_support::RunfilesSupport> {
    let target = t
        .get_configured_target(label)
        .unwrap_or_else(|| panic!("the configured target {label}"));
    blaze_analysis::configuredtargets::get_files_to_run_provider(&target)
        .expect("a FilesToRunProvider")
        .get_runfiles_support()
        .expect("a RunfilesSupport")
        .clone()
}

/// `getRepoMappingManifestActionForTarget(label)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:73 RunfilesRepoMappingManifestTest.getRepoMappingManifestActionForTarget
fn get_repo_mapping_manifest_action_for_target(
    t: &mut BuildViewTestCase,
    label: &str,
) -> blaze_actions::ActionRef {
    let manifest = get_runfiles_support(t, label)
        .get_repo_mapping_manifest()
        .expect("a repo mapping manifest")
        .clone();
    let action = t
        .get_generating_action(&manifest)
        .expect("a generating action");
    assert!(
        action
            .as_any()
            .downcast_ref::<RepoMappingManifestAction>()
            .is_some(),
        "isInstanceOf(RepoMappingManifestAction.class): {}",
        action.get_mnemonic()
    );
    action
}

/// `computeKey(action)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:80 RunfilesRepoMappingManifestTest.computeKey
fn compute_key(action: &blaze_actions::ActionRef) -> String {
    let mut fp = blaze_util::Fingerprint::new();
    action
        .compute_key(
            &blaze_actions::actions::action_key_context::ActionKeyContext::new(),
            /* input_metadata_provider= */ None,
            &mut fp,
        )
        .unwrap();
    fp.hex_digest_and_reset()
}

/// `getRepoMappingManifestForTarget(label)`: the lines the action's deterministic writer writes.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:87 RunfilesRepoMappingManifestTest.getRepoMappingManifestForTarget
fn get_repo_mapping_manifest_for_target(t: &mut BuildViewTestCase, label: &str) -> Vec<String> {
    let action = get_repo_mapping_manifest_action_for_target(t, label);
    let action = action
        .as_any()
        .downcast_ref::<RepoMappingManifestAction>()
        .unwrap();
    let mut bytes = Vec::new();
    action.write_contents(&mut bytes).unwrap();
    String::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:97 RunfilesRepoMappingManifestTest.diamond
#[test]
fn diamond() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='bbb',version='1.0')",
            "bazel_dep(name='ccc',version='2.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.registry().add_module(
        &create_module_key("bbb", "1.0"),
        &[
            "module(name='bbb',version='1.0')",
            "bazel_dep(name='ddd',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.registry().add_module(
        &create_module_key("ccc", "2.0"),
        &[
            "module(name='ccc',version='2.0')",
            "bazel_dep(name='ddd',version='2.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.registry().add_module(
        &create_module_key("ddd", "1.0"),
        &[
            "module(name='ddd',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.registry().add_module(
        &create_module_key("ddd", "2.0"),
        &[
            "module(name='ddd',version='2.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );

    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='aaa',data=['@bbb'])",
        ],
    );
    let build_files = [
        ("bbb+1.0", "bare_binary(name='bbb',data=['@ddd'])"),
        ("ccc+2.0", "bare_binary(name='ccc',data=['@ddd'])"),
        ("ddd+1.0", "bare_binary(name='ddd')"),
        ("ddd+2.0", "bare_binary(name='ddd')"),
    ];
    for (repo, build_file) in build_files {
        t.scratch
            .overwrite_file(&module_file(&t, &format!("{repo}/REPO.bazel")), &[]);
        t.scratch.overwrite_file(
            &module_file(&t, &format!("{repo}/BUILD")),
            &["load('@bare_rule//:defs.bzl', 'bare_binary')", build_file],
        );
    }

    // Called last as it triggers package invalidation, which requires a valid MODULE.bazel setup.
    t.invalidate_packages();

    // containsExactly(...).inOrder()
    assert_eq!(
        get_repo_mapping_manifest_for_target(&mut t, "//:aaa"),
        vec![
            format!(",aaa,{}", runfiles_prefix()),
            ",bbb,bbb+".to_string(),
            "bbb+,bbb,bbb+".to_string(),
            "bbb+,ddd,ddd+".to_string(),
            "ddd+,ddd,ddd+".to_string(),
        ]
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        get_repo_mapping_manifest_for_target(&mut t, "@@ccc+//:ccc"),
        vec![
            "ccc+,ccc,ccc+".to_string(),
            "ccc+,ddd,ddd+".to_string(),
            "ddd+,ddd,ddd+".to_string(),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:159 RunfilesRepoMappingManifestTest.runfilesFromToolchain
#[test]
fn runfiles_from_toolchain() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='tooled_rule',version='1.0')"],
    );
    // tooled_rule offers a tooled_binary rule, which uses a toolchain backed by a binary from
    // bare_rule. tooled_binary explicitly requests that runfiles from this binary are included in
    // its runfiles tree, which would mean that bare_rule should be included in the repo mapping
    // manifest.
    t.registry().add_module(
        &create_module_key("tooled_rule", "1.0"),
        &[
            "module(name='tooled_rule',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
            "register_toolchains('//:all')",
        ],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "tooled_rule+1.0/REPO.bazel"), &[]);
    t.scratch.overwrite_file(
        &module_file(&t, "tooled_rule+1.0/defs.bzl"),
        &[
            "def _tooled_binary_impl(ctx):",
            "  exe = ctx.actions.declare_file(ctx.label.name)",
            "  ctx.actions.write(exe, 'i got something', True)",
            "  runfiles = ctx.runfiles(files=ctx.files.data)",
            "  for data in ctx.attr.data:",
            "    runfiles = runfiles.merge(data[DefaultInfo].default_runfiles)",
            "  runfiles = runfiles.merge(",
            "      ctx.toolchains['//:toolchain_type'].tooled_info[DefaultInfo].default_runfiles)",
            "  return DefaultInfo(files=depset(direct=[exe]), executable=exe, runfiles=runfiles)",
            "tooled_binary = rule(",
            "  implementation=_tooled_binary_impl,",
            "  attrs={'data':attr.label_list(allow_files=True)},",
            "  executable=True,",
            "  toolchains=['//:toolchain_type'],",
            ")",
            "",
            "def _tooled_toolchain_rule_impl(ctx):",
            "  return [platform_common.ToolchainInfo(tooled_info = ctx.attr.backing_binary)]",
            "tooled_toolchain_rule=rule(_tooled_toolchain_rule_impl,",
            "  attrs={'backing_binary':attr.label()})",
            "def tooled_toolchain(name, backing_binary):",
            "  tooled_toolchain_rule(name=name+'_impl',backing_binary=backing_binary)",
            "  native.toolchain(",
            "    name=name,",
            "    toolchain=':'+name+'_impl',",
            "    toolchain_type=Label('//:toolchain_type'),",
            "  )",
        ],
    );
    t.scratch.overwrite_file(
        &module_file(&t, "tooled_rule+1.0/BUILD"),
        &[
            "load('//:defs.bzl', 'tooled_toolchain')",
            "toolchain_type(name='toolchain_type')",
            "tooled_toolchain(name='tooled_toolchain', backing_binary='@bare_rule//:bare_binary')",
        ],
    );

    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@tooled_rule//:defs.bzl', 'tooled_binary')",
            "tooled_binary(name='tooled')",
        ],
    );

    // Called last as it triggers package invalidation, which requires a valid MODULE.bazel setup.
    t.invalidate_packages();

    // containsExactly(...).inOrder()
    assert_eq!(
        get_repo_mapping_manifest_for_target(&mut t, "//:tooled"),
        vec![
            "bare_rule+,bare_rule,bare_rule+".to_string(),
            "tooled_rule+,bare_rule,bare_rule+".to_string(),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:220 RunfilesRepoMappingManifestTest.actionRerunsOnRepoMappingChange_repoName
#[test]
fn action_reruns_on_repo_mapping_change_repo_name() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='aaa')",
        ],
    );
    t.invalidate_packages();

    let action_before_change = get_repo_mapping_manifest_action_for_target(&mut t, "//:aaa");

    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0',repo_name='not_aaa')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.invalidate_packages();

    let action_after_change = get_repo_mapping_manifest_action_for_target(&mut t, "//:aaa");
    assert_ne!(
        compute_key(&action_before_change),
        compute_key(&action_after_change)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:242 RunfilesRepoMappingManifestTest.actionRerunsOnRepoMappingChange_newEntry
#[test]
fn action_reruns_on_repo_mapping_change_new_entry() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='aaa')",
        ],
    );

    t.registry().add_module(
        &create_module_key("bbb", "1.0"),
        &[
            "module(name='bbb',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "bbb+1.0/REPO.bazel"), &[]);
    t.scratch
        .overwrite_file(&module_file(&t, "bbb+1.0/BUILD"), &[]);
    t.scratch
        .overwrite_file(&module_file(&t, "bbb+1.0/def.bzl"), &["BBB = '1'"]);
    t.invalidate_packages();

    let action_before_change = get_repo_mapping_manifest_action_for_target(&mut t, "//:aaa");

    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='bbb',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "load('@bbb//:def.bzl', 'BBB')",
            "bare_binary(name='aaa')",
        ],
    );
    t.invalidate_packages();

    let action_after_change = get_repo_mapping_manifest_action_for_target(&mut t, "//:aaa");
    assert_ne!(
        compute_key(&action_before_change),
        compute_key(&action_after_change)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:280 RunfilesRepoMappingManifestTest.hasMappingForSymlinks
#[test]
fn has_mapping_for_symlinks() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='my_module',version='1.0')",
            "bazel_dep(name='aaa',version='1.0')",
        ],
    );

    t.registry().add_module(
        &create_module_key("aaa", "1.0"),
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='my_module',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
            "bazel_dep(name='symlinks',version='1.0')",
        ],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "aaa+1.0/REPO.bazel"), &[]);
    t.scratch.overwrite_file(
        &module_file(&t, "aaa+1.0/BUILD"),
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='aaa',data=['@symlinks'])",
        ],
    );

    t.registry().add_module(
        &create_module_key("symlinks", "1.0"),
        &[
            "module(name='symlinks',version='1.0')",
            "bazel_dep(name='ddd',version='1.0')",
        ],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "symlinks+1.0/REPO.bazel"), &[]);
    t.scratch.overwrite_file(
        &module_file(&t, "symlinks+1.0/defs.bzl"),
        &[
            "def _symlinks_impl(ctx):",
            "  runfiles = ctx.runfiles(",
            "    symlinks = {'path/to/pkg/symlink': ctx.file.data},",
            "    root_symlinks = {ctx.label.workspace_name + '/path/to/pkg/root_symlink': ctx.file.data},",
            "  )",
            "  return DefaultInfo(runfiles=runfiles)",
            "symlinks = rule(",
            "  implementation=_symlinks_impl,",
            "  attrs={'data':attr.label(allow_single_file=True)},",
            ")",
        ],
    );
    t.scratch.overwrite_file(
        &module_file(&t, "symlinks+1.0/BUILD"),
        &[
            "load('//:defs.bzl', 'symlinks')",
            "symlinks(name='symlinks',data='@ddd')",
        ],
    );

    t.registry().add_module(
        &create_module_key("ddd", "1.0"),
        &[
            "module(name='ddd',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
        ],
    );
    t.scratch
        .overwrite_file(&module_file(&t, "ddd+1.0/REPO.bazel"), &[]);
    t.scratch.overwrite_file(
        &module_file(&t, "ddd+1.0/BUILD"),
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='ddd')",
        ],
    );
    t.invalidate_packages();

    let runfiles_support = get_runfiles_support(&mut t, "@aaa+//:aaa");
    let runfiles_paths: Vec<String> = runfiles_support
        .get_runfiles()
        .get_runfiles_inputs(runfiles_support.get_repo_mapping_manifest())
        .keys()
        .map(|p| p.get_path_string().to_string())
        .collect();
    // containsAtLeast(...)
    for expected in [
        "aaa+/aaa".to_string(),
        format!("{}/path/to/pkg/symlink", runfiles_prefix()),
        "symlinks+/path/to/pkg/root_symlink".to_string(),
        "_repo_mapping".to_string(),
    ] {
        assert!(
            runfiles_paths.contains(&expected),
            "{expected} not in {runfiles_paths:?}"
        );
    }

    // containsExactly(...).inOrder()
    assert_eq!(
        get_repo_mapping_manifest_for_target(&mut t, "@aaa+//:aaa"),
        vec![
            // @aaa+ contributes the top-level executable to runfiles.
            "aaa+,aaa,aaa+".to_string(),
            // The symlink is staged under the main repository's runfiles directory and aaa has a
            // repo mapping entry for it.
            format!("aaa+,my_module,{}", runfiles_prefix()),
            // @symlinks+ appears as the first segment of a root symlink.
            "aaa+,symlinks,symlinks+".to_string(),
            "symlinks+,symlinks,symlinks+".to_string(),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:362 RunfilesRepoMappingManifestTest.repoMappingOnFilesToRunProvider
#[test]
fn repo_mapping_on_files_to_run_provider() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='bare_rule',version='1.0')"],
    );
    t.scratch.overwrite_file(
        "defs.bzl",
        &[
            "def _get_repo_mapping_impl(ctx):",
            "    files_to_run = ctx.attr.bin[DefaultInfo].files_to_run",
            "    return [",
            "        DefaultInfo(files = depset([files_to_run.repo_mapping_manifest])),",
            "    ]",
            "",
            "get_repo_mapping = rule(",
            "    implementation = _get_repo_mapping_impl,",
            "    attrs = {\"bin\": attr.label(cfg = \"target\", executable = True)},",
            ")",
        ],
    );
    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "load('//:defs.bzl', 'get_repo_mapping')",
            "bare_binary(name='aaa')",
            "get_repo_mapping(name='get_repo_mapping', bin=':aaa')",
        ],
    );
    t.invalidate_packages();

    let target = t
        .get_configured_target("//:get_repo_mapping")
        .expect("the configured target");
    let files = crate::testing::get_files_to_build(&target).to_list();
    let manifest = get_runfiles_support(&mut t, "//:aaa")
        .get_repo_mapping_manifest()
        .expect("a repo mapping manifest")
        .clone();
    // containsExactly(manifest)
    assert_eq!(files.to_vec(), vec![manifest]);
}

/// `runfilesFromExtension(@TestParameter boolean compactRepoMapping)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:391 RunfilesRepoMappingManifestTest.runfilesFromExtension
fn runfiles_from_extension(compact_repo_mapping: bool) {
    let mut t = set_up();
    if compact_repo_mapping {
        t.use_configuration(&["--incompatible_compact_repo_mapping_manifest"]);
    } else {
        t.use_configuration(&["--noincompatible_compact_repo_mapping_manifest"]);
    }

    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "module(name='aaa',version='1.0')",
            "bazel_dep(name='bare_rule',version='1.0')",
            "deps = use_extension('//:deps.bzl', 'deps')",
            "use_repo(deps, dep='dep1')",
        ],
    );

    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(name='aaa',data=['@dep//:dep1'])",
        ],
    );
    t.scratch.overwrite_file(
        "deps.bzl",
        &[
            "def _deps_repo_impl(ctx):",
            "    ctx.file('BUILD', \"\"\"",
            "load('@bare_rule//:defs.bzl', 'bare_binary')",
            "bare_binary(",
            "    name = 'dep' + str({count}),",
            "    data = ['@dep' + str({count} + 1)] if {count} < 3 else [],",
            "    visibility = ['//visibility:public']",
            ")",
            "\"\"\".format(count = ctx.attr.count))",
            "_deps_repo = repository_rule(_deps_repo_impl, attrs = {'count': attr.int()})",
            "def _deps_impl(_):",
            "    _deps_repo(name = 'dep1', count = 1)",
            "    _deps_repo(name = 'dep2', count = 2)",
            "    _deps_repo(name = 'dep3', count = 3)",
            "deps = module_extension(_deps_impl)",
        ],
    );

    // Called last as it triggers package invalidation, which requires a valid MODULE.bazel setup.
    t.invalidate_packages();

    if compact_repo_mapping {
        // containsExactly(...).inOrder()
        assert_eq!(
            get_repo_mapping_manifest_for_target(&mut t, "//:aaa"),
            vec![
                format!(",aaa,{}", runfiles_prefix()),
                ",dep,+deps+dep1".to_string(),
                format!("+deps+*,aaa,{}", runfiles_prefix()),
                "+deps+*,dep,+deps+dep1".to_string(),
                "+deps+*,dep1,+deps+dep1".to_string(),
                "+deps+*,dep2,+deps+dep2".to_string(),
                "+deps+*,dep3,+deps+dep3".to_string(),
            ]
        );
    } else {
        // containsExactly(...).inOrder()
        assert_eq!(
            get_repo_mapping_manifest_for_target(&mut t, "//:aaa"),
            vec![
                format!(",aaa,{}", runfiles_prefix()),
                ",dep,+deps+dep1".to_string(),
                format!("+deps+dep1,aaa,{}", runfiles_prefix()),
                "+deps+dep1,dep,+deps+dep1".to_string(),
                "+deps+dep1,dep1,+deps+dep1".to_string(),
                "+deps+dep1,dep2,+deps+dep2".to_string(),
                "+deps+dep1,dep3,+deps+dep3".to_string(),
                format!("+deps+dep2,aaa,{}", runfiles_prefix()),
                "+deps+dep2,dep,+deps+dep1".to_string(),
                "+deps+dep2,dep1,+deps+dep1".to_string(),
                "+deps+dep2,dep2,+deps+dep2".to_string(),
                "+deps+dep2,dep3,+deps+dep3".to_string(),
                format!("+deps+dep3,aaa,{}", runfiles_prefix()),
                "+deps+dep3,dep,+deps+dep1".to_string(),
                "+deps+dep3,dep1,+deps+dep1".to_string(),
                "+deps+dep3,dep2,+deps+dep2".to_string(),
                "+deps+dep3,dep3,+deps+dep3".to_string(),
            ]
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:391 RunfilesRepoMappingManifestTest.runfilesFromExtension (compactRepoMapping = true)
#[test]
fn runfiles_from_extension_compact_repo_mapping_true() {
    runfiles_from_extension(true);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RunfilesRepoMappingManifestTest.java:391 RunfilesRepoMappingManifestTest.runfilesFromExtension (compactRepoMapping = false)
#[test]
fn runfiles_from_extension_compact_repo_mapping_false() {
    runfiles_from_extension(false);
}
