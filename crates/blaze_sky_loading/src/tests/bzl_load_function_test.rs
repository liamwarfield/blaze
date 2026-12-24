//! Port of BzlLoadFunctionTest.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/BzlLoadFunctionTest.java. Builtins
//! injection is disabled (`--experimental_builtins_bzl_path=`) unless a test says otherwise.
//!
//! Differences from the Java test environment (`BuildViewTestCase`) that the ports carry:
//! - Two fixtures. [`setup`] is blaze_starlark's minimal Starlark environment (the tests that
//!   need no Bazel symbol); `PackageLoadingTestCase` is Bazel's environment (`visibility()`,
//!   `struct` in .scl, ...), used by the load-visibility and .scl tests.
//! - Every lookup uses a fresh evaluator and its own event collector, so `assertNoEvents()` /
//!   `assertContainsEvent()` after a lookup are asserted on the events of that lookup, and
//!   Java's `eventCollector.clear()` between two lookups has nothing to do.
//! - `reporter.removeHandler(failFastHandler)`: [`check_successful_lookup`] always fails on an
//!   ERROR event (every Java call happens while the fail-fast handler is installed);
//!   [`check_failing_lookup`] never does.
//! - Java's workspace is `/workspace`; here it is a temp directory, so expected texts that name
//!   a workspace path are built with `PackageLoadingTestCase::workspace_path`.
//! - External repositories: Java declares them in MODULE.bazel (`bazel_dep` +
//!   `local_path_override`, or the test registry) and Bzlmod computes the repository mappings.
//!   Bzlmod is not in this crate, so [`set_external_repos`] supplies the mappings and the
//!   repository directories Bzlmod would compute (through [`FakeRepos`]; a directory is the
//!   repository root itself, where Bazel symlinks `<output_base>/external/<name>` to it for a
//!   local override; no test here reads that path).

use std::sync::Arc;

use blaze_cmdline::{Label, RepositoryName};
use blaze_events::{Event, EventKind, StoredEventHandler};
use blaze_skyframe::{EvaluationResult, SkyKey};
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, Path, Root};

use crate::bzl_load::{BzlLoadFailedException, BzlLoadKey};
use crate::starlark_builtins::{StarlarkBuiltinsKey, exports_entrypoint_key};
use crate::test_util::{FakeRepoMapping, FakeRepos, TestSetup, evaluate};
use crate::tests::package_loading_test_case::{
    PackageLoadingTestCase, assert_contains_event, event_strings,
};

fn setup() -> TestSetup {
    let mut setup = TestSetup::new(FakeRepos::default());
    setup.semantics.experimental_builtins_bzl_path = String::new();
    setup
}

// Java: BzlLoadFunctionTest.key
fn key(label: &str) -> BzlLoadKey {
    BzlLoadKey::key_for_build(Label::parse_canonical_unchecked(label))
}

fn file(setup: &TestSetup, rel: &str, contents: &str) {
    setup.scratch.file(&setup.ws(rel), contents);
}

/// Java `SkyframeExecutorTestUtils.evaluate(getSkyframeExecutor(), skyKey, /* keepGoing= */
/// false, reporter)`, with the events the reporter would have received.
fn eval_key(setup: &TestSetup, k: &BzlLoadKey) -> (EvaluationResult, Vec<Event>) {
    let evaluator = setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(k.clone())],
        false,
        events.clone(),
    );
    (result, events.get_events())
}

/// Loads a .bzl with the given label and asserts success; returns the events of the lookup.
// Java: BzlLoadFunctionTest.checkSuccessfulLookup (and BzlLoadFunctionTest.get)
fn check_successful_lookup(setup: &TestSetup, label: &str) -> Vec<Event> {
    let k = key(label);
    let (result, events) = eval_key(setup, &k);
    assert!(
        !result.has_error(),
        "{:?}\nevents: {:#?}",
        result,
        event_strings(&events)
    );
    // Ensure that the file has been processed by checking its Module for the label field.
    assert_eq!(
        result.get(&k).unwrap().get_module_context().label,
        Label::parse_canonical_unchecked(label)
    );
    // Java: FoundationTestCase.failFastHandler
    let errors: Vec<String> = events
        .iter()
        .filter(|e| EventKind::ERRORS.contains(e.get_kind()))
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:#?}");
    events
}

/// Loads a .bzl with the given label and asserts BzlLoadFailedException with the given message;
/// returns the events of the lookup.
// Java: BzlLoadFunctionTest.checkFailingLookup
fn check_failing_lookup(setup: &TestSetup, label: &str, expected_message: &str) -> Vec<Event> {
    let k = key(label);
    let (result, events) = eval_key(setup, &k);
    assert!(
        result.has_error(),
        "the lookup of {label} succeeded; events: {:#?}",
        event_strings(&events)
    );
    let error = result.get_error(&SkyKey::new(k)).expect("error entry");
    let e = error
        .exception_as::<BzlLoadFailedException>()
        .expect("a BzlLoadFailedException");
    assert!(
        e.get_message().contains(expected_message),
        "{:?} does not contain {:?}",
        e.get_message(),
        expected_message
    );
    events
}

/// Java `assertNoEvents()`: the test's `eventCollector` keeps
/// `EventKind.ERRORS_WARNINGS_AND_INFO` (FoundationTestCase).
fn assert_no_events(events: &[Event]) {
    let collected: Vec<String> = events
        .iter()
        .filter(|e| EventKind::ERRORS_WARNINGS_AND_INFO.contains(e.get_kind()))
        .map(|e| e.to_string())
        .collect();
    assert!(collected.is_empty(), "unexpected events: {collected:#?}");
}

/// Java `assertDoesNotContainEvent(unexpected)` (`MoreAsserts.assertDoesNotContainEvents`): no
/// event's message contains `unexpected`.
fn assert_does_not_contain_event(events: &[Event], unexpected: &str) {
    let messages: Vec<String> = events
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect();
    assert!(
        !messages.iter().any(|m| m.contains(unexpected)),
        "an event contains {unexpected:?}; events: {messages:#?}"
    );
}

/// One repository of [`set_external_repos`]: its canonical name, the module it belongs to, its
/// repository mapping (apparent name, canonical name) and its directory.
struct Repo<'a> {
    name: &'a str,
    module_name: &'a str,
    mapping: &'a [(&'a str, &'a str)],
    directory: Option<String>,
}

/// Replaces the external repositories of `setup` (see the module comment).
fn set_external_repos(setup: &mut TestSetup, repos: &[Repo<'_>]) {
    let output_base = setup.config.directories.get_output_base().clone();
    let mut fake = FakeRepos::default();
    for repo in repos {
        fake.mappings.insert(
            repo.name.to_owned(),
            FakeRepoMapping {
                module_name: repo.module_name.to_owned(),
                entries: repo
                    .mapping
                    .iter()
                    .map(|(apparent, canonical)| ((*apparent).to_owned(), (*canonical).to_owned()))
                    .collect(),
            },
        );
        if let Some(directory) = &repo.directory {
            fake.dirs.insert(
                repo.name.to_owned(),
                Path::create_from_str(directory, output_base.get_file_system()),
            );
        }
    }
    setup.config.external_repos = Arc::new(fake);
}

/// The `@bazel_tools` entry every repository set carries (nothing fetches it).
const BAZEL_TOOLS_REPO: Repo<'static> = Repo {
    name: "bazel_tools",
    module_name: "bazel_tools",
    mapping: &[("bazel_tools", "bazel_tools")],
    directory: None,
};

/// Makes reading `path` fail (Java `CustomInMemoryFs.badPathForRead`: `getInputStream` throws
/// an IOException; `stat` still works).
fn make_unreadable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(
        crate::test_util::platform(path),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    assert!(
        std::fs::read(crate::test_util::platform(path)).is_err(),
        "{} is still readable (is the test running as root?)",
        path.get_path_string()
    );
}

// Java: BzlLoadFunctionTest.testBzlLoadLabels
// Not a Java test: BZL_LOAD hands the rule class provider's tools repository to the
// BzlInitThreadContext as it is, null included (BzlLoadFunction.java:901-908), and
// configuration_field's late-bound default uses it (StarlarkLateBoundDefault.java:230-232, its
// CacheKey hashes it at :164), so a provider without one fails there instead of defaulting to
// @bazel_tools.
#[test]
#[should_panic(expected = "NullPointerException: toolsRepository is null")]
fn blaze_only_configuration_field_without_tools_repository_fails() {
    let mut t = PackageLoadingTestCase::new();
    // No builtins injection, so that only the file under test reads the tools repository.
    t.setup.semantics.experimental_builtins_bzl_path = String::new();
    t.setup.config.tools_repository = None;
    t.scratch_file("pkg/BUILD", &["load(':a.bzl', 'x')"]);
    t.scratch_file(
        "pkg/a.bzl",
        &["x = configuration_field(fragment = 'coverage', name = 'output_generator')"],
    );
    let _ = t.evaluate_package("pkg");
}

// Not a Java test: as above, through rule(test = True), whose base rule reads the tools
// repository (StarlarkRuleClassFunctions.java:258-259 getTestBaseRule). Java's failure on this
// path is not this text: it concatenates the null into "null//tools/test:test_wrapper" and fails
// in the label cache (:296, an IllegalArgumentException). The text pinned here is the port's
// read-failure helper, a recorded deviation (the PORT comment at blaze_packages
// `null_tools_repository`).
#[test]
#[should_panic(expected = "NullPointerException: toolsRepository is null")]
fn blaze_only_test_rule_without_tools_repository_fails() {
    let mut t = PackageLoadingTestCase::new();
    // No builtins injection, so that only the file under test reads the tools repository.
    t.setup.semantics.experimental_builtins_bzl_path = String::new();
    t.setup.config.tools_repository = None;
    t.scratch_file("pkg/BUILD", &["load(':a.bzl', 'my_test')"]);
    t.scratch_file(
        "pkg/a.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "my_test = rule(implementation = _impl, test = True)",
        ],
    );
    let _ = t.evaluate_package("pkg");
}

#[test]
fn test_bzl_load_labels() {
    let s = setup();
    file(&s, "pkg1/BUILD", "");
    file(&s, "pkg1/ext.bzl", "");
    check_successful_lookup(&s, "//pkg1:ext.bzl");

    file(&s, "pkg2/BUILD", "");
    file(&s, "pkg2/dir/ext.bzl", "");
    check_successful_lookup(&s, "//pkg2:dir/ext.bzl");

    file(&s, "dir/pkg3/BUILD", "");
    file(&s, "dir/pkg3/dir/ext.bzl", "");
    check_successful_lookup(&s, "//dir/pkg3:dir/ext.bzl");
}

// Java: BzlLoadFunctionTest.testBzlLoadLabelsAlternativeRoot (with
// BzlLoadFunctionTest.preparePackageLoading: the package path is the workspace and `/root_2`;
// here `root_2` is a sibling of the workspace in the scratch directory).
#[test]
fn test_bzl_load_labels_alternative_root() {
    let s = setup();
    let alternative_root = s.scratch.dir("root_2");
    s.set_package_path(vec![
        Root::from_path(s.workspace().clone()),
        Root::from_path(alternative_root),
    ]);
    s.scratch.file("root_2/pkg4/BUILD", "");
    s.scratch.file("root_2/pkg4/ext.bzl", "");
    check_successful_lookup(&s, "//pkg4:ext.bzl");
}

// Java: BzlLoadFunctionTest.testBzlLoadLabelsMultipleBuildFiles
#[test]
fn test_bzl_load_labels_multiple_build_files() {
    let s = setup();
    file(&s, "dir1/BUILD", "");
    file(&s, "dir1/dir2/BUILD", "");
    file(&s, "dir1/dir2/ext.bzl", "");
    check_successful_lookup(&s, "//dir1/dir2:ext.bzl");
}

// Java: BzlLoadFunctionTest.testLoadFromStarlarkFileInRemoteRepo
// Java's MODULE.bazel (`bazel_dep(name = 'a_remote_repo')` + `local_path_override(module_name =
// 'a_remote_repo', path = '/a_remote_repo')`) becomes the repository set below; `/a_remote_repo`
// is a sibling of the workspace in the scratch directory.
#[test]
fn test_load_from_starlark_file_in_remote_repo() {
    let mut s = setup();
    let remote_repo = s.scratch.dir("a_remote_repo");
    s.scratch.file(
        "a_remote_repo/MODULE.bazel",
        "module(name = 'a_remote_repo')",
    );
    s.scratch.file("a_remote_repo/remote_pkg/BUILD", "");
    s.scratch.file(
        "a_remote_repo/remote_pkg/ext1.bzl",
        "load(':ext2.bzl', 'CONST')",
    );
    s.scratch
        .file("a_remote_repo/remote_pkg/ext2.bzl", "CONST = 17");
    set_external_repos(
        &mut s,
        &[
            Repo {
                name: "",
                module_name: "",
                mapping: &[
                    ("", ""),
                    ("a_remote_repo", "a_remote_repo+"),
                    ("bazel_tools", "bazel_tools"),
                ],
                directory: None,
            },
            Repo {
                name: "a_remote_repo+",
                module_name: "a_remote_repo",
                mapping: &[
                    ("a_remote_repo", "a_remote_repo+"),
                    ("bazel_tools", "bazel_tools"),
                ],
                directory: Some(remote_repo.get_path_string().to_string()),
            },
            BAZEL_TOOLS_REPO,
        ],
    );
    check_successful_lookup(&s, "@@a_remote_repo+//remote_pkg:ext1.bzl");
}

// Java: BzlLoadFunctionTest.testLoadRelativeLabel
#[test]
fn test_load_relative_label() {
    let s = setup();
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext1.bzl", "a = 1");
    file(&s, "pkg/ext2.bzl", "load(':ext1.bzl', 'a')");
    check_successful_lookup(&s, "//pkg:ext2.bzl");
}

// Java: BzlLoadFunctionTest.testLoadAbsoluteLabel
#[test]
fn test_load_absolute_label() {
    let s = setup();
    file(&s, "pkg2/BUILD", "");
    file(&s, "pkg3/BUILD", "");
    file(&s, "pkg2/ext.bzl", "b = 1");
    file(&s, "pkg3/ext.bzl", "load('//pkg2:ext.bzl', 'b')");
    check_successful_lookup(&s, "//pkg3:ext.bzl");
}

// Java: BzlLoadFunctionTest.testLoadFromSameAbsoluteLabelTwice
#[test]
fn test_load_from_same_absolute_label_twice() {
    let s = setup();
    file(&s, "pkg1/BUILD", "");
    file(&s, "pkg2/BUILD", "");
    file(&s, "pkg1/ext.bzl", "a = 1\nb = 2\n");
    file(
        &s,
        "pkg2/ext.bzl",
        "load(\"//pkg1:ext.bzl\", \"a\", \"b\")\n",
    );
    check_successful_lookup(&s, "//pkg2:ext.bzl");
}

// Java: BzlLoadFunctionTest.testLoadFromSameRelativeLabelTwice
#[test]
fn test_load_from_same_relative_label_twice() {
    let s = setup();
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext1.bzl", "a = 1\nb = 2\n");
    file(&s, "pkg/ext2.bzl", "load(\":ext1.bzl\", \"a\", \"b\")\n");
    check_successful_lookup(&s, "//pkg:ext2.bzl");
}

// Java: BzlLoadFunctionTest.testLoadFromRelativeLabelInSubdir
#[test]
fn test_load_from_relative_label_in_subdir() {
    let s = setup();
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/subdir/ext1.bzl", "a = 1");
    file(&s, "pkg/subdir/ext2.bzl", "load(':subdir/ext1.bzl', 'a')");
    check_successful_lookup(&s, "//pkg:subdir/ext2.bzl");
}

// Java: BzlLoadFunctionTest.testLoadBadExtension_sclDisabled
#[test]
fn test_load_bad_extension_scl_disabled() {
    let mut s = setup();
    s.semantics.experimental_enable_scl_dialect = false;
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext.bzl", "load(':foo.garbage', 'a')");
    let events = check_failing_lookup(&s, "//pkg:ext.bzl", "has invalid load statements");
    assert_contains_event(
        &events,
        "The label must reference a file with extension \".bzl\"",
    );
    assert_does_not_contain_event(&events, ".scl");
}

// Java: BzlLoadFunctionTest.testLoadBadExtension_sclEnabled
#[test]
fn test_load_bad_extension_scl_enabled() {
    let mut s = setup();
    s.semantics.experimental_enable_scl_dialect = true;
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext.bzl", "load(':foo.garbage', 'a')");
    let events = check_failing_lookup(&s, "//pkg:ext.bzl", "has invalid load statements");
    assert_contains_event(
        &events,
        "The label must reference a file with extension \".bzl\" or \".scl\"",
    );
}

// Java: BzlLoadFunctionTest.testLoadingSclRequiresExperimentalFlag
#[test]
fn test_loading_scl_requires_experimental_flag() {
    let mut s = setup();
    s.semantics.experimental_enable_scl_dialect = false;
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext.scl", "");
    check_failing_lookup(
        &s,
        "//pkg:ext.scl",
        "loading .scl files requires setting --experimental_enable_scl_dialect",
    );
}

/// Blaze-only (survey row 35): a provider made in lib.bzl inside a struct is not exported there;
/// main.bzl binds it to a global, and the post-assign hook's export fails the provider's owner
/// check, which crashes the server.
///
/// PORT: Blaze-only test. Expected lines from the oracle (Bazel 9.3.2, 2026-12-23, the same three
/// files, `build //:t`: ~/.cache/blaze/work/sweep-2/probe35/oracle/build.stderr, sha256
/// 7a905950…, lines 8, 16, 17 and 18; exit code 37). Blaze's crash text names no class before the
/// first line's message, and the panic payload keeps the cause's house form (the simple class
/// name); the last cause is compared as Java's whole line through `Throwable.toString` of that
/// form. Java's JVM frames are not ported.
// Java: com/google/devtools/build/lib/packages/StarlarkProvider.java:480 StarlarkProvider.export
#[test]
fn blaze_only_provider_exported_by_another_file_crashes_with_the_owner_check() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("lib.bzl", &[r#"s = struct(p = provider(fields = ["x"]))"#]);
    t.scratch_file(
        "main.bzl",
        &[
            r#"load(":lib.bzl", "s")"#,
            "",
            "P = s.p",
            "",
            "def _impl(ctx):",
            "    return [P(x = 1)]",
            "",
            "r = rule(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "BUILD",
        &[r#"load(":main.bzl", "r")"#, "", r#"r(name = "t")"#],
    );

    let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.evaluate_package("")))
        .expect_err("the export's owner check crashes the evaluation");
    let text = crash
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| crash.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .expect("a crash message");
    let lines: Vec<&str> = text.lines().collect();
    // build.stderr:8, after Java's `java.lang.RuntimeException: `.
    assert_eq!(
        lines.first().copied(),
        Some(
            "Unrecoverable error while evaluating node 'KeyForBuild{label=//:main.bzl, \
             isBuildPrelude=false}' (requested by nodes '')"
        ),
        "{text}"
    );
    // build.stderr:16
    assert!(
        lines.contains(
            &"Caused by: net.starlark.java.eval.Starlark$UncheckedEvalException: \
              IllegalArgumentException thrown during Starlark evaluation"
        ),
        "{text}"
    );
    // build.stderr:17
    let toplevel = format!(
        "\tat <starlark>.<toplevel>({}:1)",
        t.workspace_path("main.bzl")
    );
    assert!(lines.contains(&toplevel.as_str()), "{text}");
    // build.stderr:18, the whole line: the last cause's house form through Throwable.toString.
    let last_cause = lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("Caused by: "))
        .expect("a cause");
    assert_eq!(
        blaze_util::java_exception::throwable_to_string(last_cause)
            .map(|cause| format!("Caused by: {cause}")),
        Some(
            "Caused by: java.lang.IllegalArgumentException: export extensionLabel=//:main.bzl, \
             but owner=KeyForBuild{label=//:lib.bzl, isBuildPrelude=false}"
                .to_owned()
        ),
        "{text}"
    );
}

/// Blaze-only (survey row 35): a provider bound to a global of the file that made it is exported
/// by the hook as before (the owner check passes).
// Java: com/google/devtools/build/lib/packages/StarlarkProvider.java:480 StarlarkProvider.export
#[test]
fn blaze_only_provider_exported_by_its_own_file_passes_the_owner_check() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/lib.bzl", &["P = provider(fields = ['x'])"]);
    check_successful_lookup(&t.setup, "//pkg:lib.bzl");
}

/// Loads `//pkg:defs.bzl` (`MyInfo = provider()`) under `k` and returns the `hashCode()` the
/// exported provider gives the transition printer.
fn exported_provider_java_hash_code(k: &BzlLoadKey) -> Option<i32> {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/defs.bzl", &["MyInfo = provider()"]);
    let (result, events) = eval_key(&t.setup, k);
    assert!(
        !result.has_error(),
        "{:?}\nevents: {:#?}",
        result,
        event_strings(&events)
    );
    let my_info = result
        .get(k)
        .unwrap()
        .get_module()
        .get_option("MyInfo")
        .unwrap()
        .expect("the global 'MyInfo'");
    blaze_starlark::java_object::java_hash_code(my_info.value())
}

/// Blaze-only: an exported provider's `hashCode()` is its key's,
/// `hashObjects(KeyForBuild(//pkg:defs.bzl), "MyInfo")` (StarlarkProvider.java:506, :629-631),
/// with the key's hash `hashObjects(getClass(), label) * 31 + 1237` then `* 31 + 1237`
/// (BzlLoadValue.java:190-194: not the prelude, not builtins). Worked by hand from the Java
/// formulas: `"defs.bzl".hashCode()` = 658779700 and `"pkg".hashCode()` = 111052; the main
/// repository's hash is `hashObjects("", null, null)` = 29791 (RepositoryName.java:167), so the
/// label's is `31 * (31 + 658779700) + hashObjects(29791, 111052)`. The Class term is Blaze's
/// fixed 0xBAD for `KeyForBuild` (PORT: java-hash-order; a Bazel server draws its own). The same
/// formulas give 1964812744 for `KeyForBuild(//pkg:defs.bzl)` and "my_aspect" with the Class
/// hash 255944888 recorded in a probe's JVM, the value blaze_cquery's
/// `reverse_dependency_key_hash_codes_match_java` pins.
#[test]
fn blaze_only_exported_provider_hash_code_is_its_keys() {
    let k = key("//pkg:defs.bzl");
    assert_eq!(exported_provider_java_hash_code(&k), Some(-782803828));
}

/// Blaze-only: the key a provider's hash takes in is its load thread's, here
/// the BUILD prelude's (`isBuildPrelude()` true: 1231 in place of the first 1237); otherwise as
/// [`blaze_only_exported_provider_hash_code_is_its_keys`].
#[test]
fn blaze_only_exported_provider_hash_code_takes_in_the_prelude_flag() {
    let k = BzlLoadKey::key_for_build_prelude(Label::parse_canonical_unchecked("//pkg:defs.bzl"));
    assert_eq!(exported_provider_java_hash_code(&k), Some(-782809594));
}

/// Blaze-only: a provider of a .bzl loaded under a Bzlmod key gives no hash
/// (no Class value for `KeyForBzlmod` here), so the printer keeps its identity fallback.
#[test]
fn blaze_only_bzlmod_exported_provider_gives_no_hash_code() {
    let k = BzlLoadKey::key_for_bzlmod(Label::parse_canonical_unchecked("//pkg:defs.bzl"));
    assert_eq!(exported_provider_java_hash_code(&k), None);
}

// Java: BzlLoadFunctionTest.testCanLoadScl
#[test]
fn test_can_load_scl() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext.scl", &[]);
    check_successful_lookup(&t.setup, "//pkg:ext.scl");
}

// Java: BzlLoadFunctionTest.testCanLoadSclFromBzlAndScl
#[test]
fn test_can_load_scl_from_bzl_and_scl() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext1.scl", &["a = 1"]);
    // Can use relative load label syntax from ext2a.bzl, but not from ext2b.scl.
    t.scratch_file("pkg/ext2a.bzl", &["load(':ext1.scl', 'a')"]);
    t.scratch_file("pkg/ext2b.scl", &["load('//pkg:ext1.scl', 'a')"]);

    check_successful_lookup(&t.setup, "//pkg:ext2a.bzl");
    check_successful_lookup(&t.setup, "//pkg:ext2b.scl");
}

// Java: BzlLoadFunctionTest.testSclCannotLoadNonSclFiles
#[test]
fn test_scl_cannot_load_non_scl_files() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext1a.bzl", &["a = 1"]);
    t.scratch_file("pkg/ext1a.garbage", &["a = 1"]);
    // Cannot use relative label.
    t.scratch_file("pkg/ext2a.scl", &["load('//pkg:ext1a.bzl', 'a')"]);
    t.scratch_file("pkg/ext2b.scl", &["load('//pkg:ext1b.garbage', 'a')"]);

    let events = check_failing_lookup(&t.setup, "//pkg:ext2a.scl", "has invalid load statements");
    assert_contains_event(
        &events,
        "The label must reference a file with extension \".scl\" (.scl files cannot load .bzl \
         files)",
    );
    let events = check_failing_lookup(&t.setup, "//pkg:ext2b.scl", "has invalid load statements");
    assert_contains_event(
        &events,
        "The label must reference a file with extension \".scl\"",
    );
    assert_does_not_contain_event(&events, ".bzl");
}

// Java: BzlLoadFunctionTest.testSclCanOnlyLoadLabelsRelativeToDefaultRepoRoot
#[test]
fn test_scl_can_only_load_labels_relative_to_default_repo_root() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext1.scl", &["load(':foo.scl', 'a')"]);
    t.scratch_file("pkg/ext2.scl", &["load('@repo//:foo.scl', 'a')"]);

    let events = check_failing_lookup(&t.setup, "//pkg:ext1.scl", "has invalid load statements");
    assert_contains_event(&events, "in .scl files, load labels must begin with \"//\"");
    let events = check_failing_lookup(&t.setup, "//pkg:ext2.scl", "has invalid load statements");
    assert_contains_event(&events, "in .scl files, load labels must begin with \"//\"");
}

// Java: BzlLoadFunctionTest.testSclSupportsStructAndVisibility
#[test]
fn test_scl_supports_struct_and_visibility() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext1.scl", &["visibility('private')", "a = struct()"]);
    t.scratch_file("pkg/ext2.scl", &["load('//pkg:ext1.scl', 'a')"]);
    t.scratch_file("pkg2/BUILD", &[]);
    t.scratch_file("pkg2/ext3.scl", &["load('//pkg:ext1.scl', 'a')"]);

    check_successful_lookup(&t.setup, "//pkg:ext2.scl");
    check_failing_lookup(
        &t.setup,
        "//pkg2:ext3.scl",
        "module //pkg2:ext3.scl contains .bzl load visibility violations",
    );
}

fn scl_does_not_support_other_bazel_symbols_events() -> Vec<Event> {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/ext.scl", &["a = depset([])"]);

    check_failing_lookup(
        &t.setup,
        "//pkg:ext.scl",
        "compilation of module 'pkg/ext.scl' failed",
    )
}

// Java: BzlLoadFunctionTest.testSclDoesNotSupportOtherBazelSymbols
// Holds the Java test without its last line, `assertContainsEvent("name 'depset' is not
// defined")` (the interpreter's text), which is in
// `test_scl_does_not_support_other_bazel_symbols_interpreter_text`.
#[test]
fn test_scl_does_not_support_other_bazel_symbols() {
    scl_does_not_support_other_bazel_symbols_events();
}

// Java: BzlLoadFunctionTest.testSclDoesNotSupportOtherBazelSymbols (its last line,
// BzlLoadFunctionTest.java:333 `assertContainsEvent("name 'depset' is not defined")`).
#[test]
fn test_scl_does_not_support_other_bazel_symbols_interpreter_text() {
    let events = scl_does_not_support_other_bazel_symbols_events();
    assert_contains_event(&events, "name 'depset' is not defined");
}

// Java: BzlLoadFunctionTest.testSclDisallowsNonAsciiStringLiterals
// Java's `scratch.file` writes ISO-8859-1 (Scratch.DEFAULT_CHARSET), so `'x\377z'` is the bytes
// `'x`, 0xFF, `z'`.
#[test]
fn test_scl_disallows_non_ascii_string_literals() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    t.scratch_file("pkg/BUILD", &[]);
    t.setup
        .scratch
        .file_bytes(&t.setup.ws("pkg/ext1.bzl"), b"'x\xffz'\n"); // xÿz
    t.setup
        .scratch
        .file_bytes(&t.setup.ws("pkg/ext2.scl"), b"'x\xffz'\n");

    check_successful_lookup(&t.setup, "//pkg:ext1.bzl");
    let events = check_failing_lookup(
        &t.setup,
        "//pkg:ext2.scl",
        "compilation of module 'pkg/ext2.scl' failed",
    );
    assert_contains_event(&events, "string literal contains non-ASCII character");
}

// Java: BzlLoadFunctionTest.testBzlLoadNoBuildFile
#[test]
fn test_bzl_load_no_build_file() {
    let s = setup();
    file(&s, "pkg/ext.bzl", "");
    check_failing_lookup(
        &s,
        "//pkg:ext.bzl",
        "Every .bzl file must have a corresponding package, but '//pkg:ext.bzl' does not",
    );
}

// Java: BzlLoadFunctionTest.testBzlLoadNoBuildFileForLoad
#[test]
fn test_bzl_load_no_build_file_for_load() {
    let s = setup();
    file(&s, "pkg2/BUILD", "");
    file(&s, "pkg1/ext.bzl", "a = 1");
    file(&s, "pkg2/ext.bzl", "load('//pkg1:ext.bzl', 'a')");
    check_failing_lookup(
        &s,
        "//pkg:ext.bzl",
        "Every .bzl file must have a corresponding package",
    );
}

// Java: BzlLoadFunctionTest.testBzlLoadFilenameWithControlChars
// Java expects `evaluate` to throw the AssertionError of FoundationTestCase.failFastHandler
// (`fail(event.toString())` on the first ERROR event) and asserts on its message; here the
// ERROR event is asserted.
#[test]
fn test_bzl_load_filename_with_control_chars() {
    let s = setup();
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/ext.bzl", "load('//pkg:oops\u{0}.bzl', 'a')");
    let (_, events) = eval_key(&s, &key("//pkg:ext.bzl"));
    let errors: Vec<String> = events
        .iter()
        .filter(|e| EventKind::ERRORS.contains(e.get_kind()))
        .map(|e| e.to_string())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains(
            "invalid target name 'oops<?>.bzl': target names may not contain non-printable \
             characters: '\\x00'"
        )),
        "{errors:#?}"
    );
}

// Java: BzlLoadFunctionTest.testLoadFromSubdirInSamePackageIsOk
#[test]
fn test_load_from_subdir_in_same_package_is_ok() {
    let s = setup();
    file(&s, "a/BUILD", "");
    file(&s, "a/a.bzl", "load('//a:b/b.bzl', 'b')");
    file(&s, "a/b/b.bzl", "b = 42");
    check_successful_lookup(&s, "//a:a.bzl");
}

// Java: BzlLoadFunctionTest.testLoadMustRespectPackageBoundary_ofSubpkg
#[test]
fn test_load_must_respect_package_boundary_of_subpkg() {
    let s = setup();
    file(&s, "a/BUILD", "");
    file(&s, "a/a.bzl", "load('//a:b/b.bzl', 'b')");
    file(&s, "a/b/BUILD", "");
    file(&s, "a/b/b.bzl", "b = 42");
    check_failing_lookup(
        &s,
        "//a:a.bzl",
        "Label '//a:b/b.bzl' is invalid because 'a/b' is a subpackage; perhaps you meant to put \
         the colon here: '//a/b:b.bzl'?",
    );
}

// Java: BzlLoadFunctionTest.testLoadMustRespectPackageBoundary_ofSubpkg_relative
#[test]
fn test_load_must_respect_package_boundary_of_subpkg_relative() {
    let s = setup();
    file(&s, "a/BUILD", "");
    file(&s, "a/a.bzl", "load('b/b.bzl', 'b')");
    file(&s, "a/b/BUILD", "");
    file(&s, "a/b/b.bzl", "b = 42");
    check_failing_lookup(
        &s,
        "//a:a.bzl",
        "Label '//a:b/b.bzl' is invalid because 'a/b' is a subpackage; perhaps you meant to put \
         the colon here: '//a/b:b.bzl'?",
    );
}

// Java: BzlLoadFunctionTest.testLoadMustRespectPackageBoundary_ofIndirectSubpkg
#[test]
fn test_load_must_respect_package_boundary_of_indirect_subpkg() {
    let s = setup();
    file(&s, "a/BUILD", "");
    file(&s, "a/a.bzl", "load('//a/b:c/c.bzl', 'c')");
    file(&s, "a/b/BUILD", "");
    file(&s, "a/b/c/BUILD", "");
    file(&s, "a/b/c/c.bzl", "c = 42");
    check_failing_lookup(
        &s,
        "//a:a.bzl",
        "Label '//a/b:c/c.bzl' is invalid because 'a/b/c' is a subpackage; perhaps you meant to \
         put the colon here: '//a/b/c:c.bzl'?",
    );
}

// Java: BzlLoadFunctionTest.testLoadMustRespectPackageBoundary_ofParentPkg
#[test]
fn test_load_must_respect_package_boundary_of_parent_pkg() {
    let s = setup();
    file(&s, "a/b/BUILD", "");
    file(&s, "a/b/b.bzl", "load('//a/c:c/c.bzl', 'c')");
    file(&s, "a/BUILD", "");
    file(&s, "a/c/c/c.bzl", "c = 42");
    check_failing_lookup(
        &s,
        "//a/b:b.bzl",
        "Label '//a/c:c/c.bzl' is invalid because 'a/c' is not a package; perhaps you meant to \
         put the colon here: '//a:c/c/c.bzl'?",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_disabledWithoutFlag
#[test]
fn test_bzl_visibility_disabled_without_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=false"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility(\"private\")", "x = 1"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'b/bar.bzl' failed",
    );
    assert_contains_event(
        &events,
        "Use of `visibility()` requires --experimental_bzl_visibility",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_publicExplicit
#[test]
fn test_bzl_visibility_public_explicit() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility(\"public\")", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a:foo.bzl");
    assert_no_events(&events);
}

// Java: BzlLoadFunctionTest.testBzlVisibility_publicImplicit
#[test]
fn test_bzl_visibility_public_implicit() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file(
        "b/bar.bzl",
        // No visibility() declaration, defaults to public.
        &["x = 1"],
    );

    let events = check_successful_lookup(&t.setup, "//a:foo.bzl");
    assert_no_events(&events);
}

// Java: BzlLoadFunctionTest.testBzlVisibility_privateSamePackage
#[test]
fn test_bzl_visibility_private_same_package() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//a:bar.bzl\", \"x\")"]);
    t.scratch_file("a/bar.bzl", &["visibility(\"private\")", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a:foo.bzl");
    assert_no_events(&events);
}

// Java: BzlLoadFunctionTest.testBzlVisibility_privateDifferentPackage
#[test]
fn test_bzl_visibility_private_different_package() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility(\"private\")", "x = 1"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "module //a:foo.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_emptyListMeansPrivate
#[test]
fn test_bzl_visibility_empty_list_means_private() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility([])", "x = 1"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "module //a:foo.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_publicListElement
#[test]
fn test_bzl_visibility_public_list_element() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file(
        "b/bar.bzl",
        &[
            "# Tests \"public\" as a list item, and alongside other list items.",
            "visibility([\"public\", \"//c\"])",
            "x = 1",
        ],
    );

    let events = check_successful_lookup(&t.setup, "//a:foo.bzl");
    assert_no_events(&events);
}

// Java: BzlLoadFunctionTest.testBzlVisibility_privateListElement
#[test]
fn test_bzl_visibility_private_list_element() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a1/BUILD", &[]);
    t.scratch_file("a1/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("a2/BUILD", &[]);
    t.scratch_file("a2/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file(
        "b/bar.bzl",
        &[
            "# Tests \"private\" as a list item, and alongside other list items.",
            "visibility([\"private\", \"//a1\"])",
            "x = 1",
        ],
    );

    let events = check_successful_lookup(&t.setup, "//a1:foo.bzl");
    assert_no_events(&events);
    let events = check_failing_lookup(
        &t.setup,
        "//a2:foo.bzl",
        "module //a2:foo.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a2.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_failureInDependency
#[test]
fn test_bzl_visibility_failure_in_dependency() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file(
        "b/bar.bzl",
        &[
            "load(\"//c:baz.bzl\", \"y\")",
            "",
            "visibility(\"public\")",
            "x = y",
        ],
    );
    t.scratch_file("c/BUILD", &[]);
    t.scratch_file("c/baz.bzl", &["visibility(\"private\")", "y = 1"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        // Java: "at /workspace/a/foo.bzl:1:6: module //b:bar.bzl contains .bzl load visibility
        // violations"
        &format!(
            "at {}:1:6: module //b:bar.bzl contains .bzl load visibility violations",
            t.workspace_path("a/foo.bzl")
        ),
    );
    assert_contains_event(
        &events,
        "Starlark file //c:baz.bzl is not visible for loading from package //b.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_cannotBeSetInFunction
#[test]
fn test_bzl_visibility_cannot_be_set_in_function() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file(
        "a/foo.bzl",
        &[
            "def helper():",
            "    visibility(\"public\")",
            "",
            "helper()",
        ],
    );

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'a/foo.bzl' failed",
    );
    assert_contains_event(&events, "load visibility may only be set at the top level");
}

// Java: BzlLoadFunctionTest.testBzlVisibility_cannotBeSetTwice
#[test]
fn test_bzl_visibility_cannot_be_set_twice() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file(
        "a/foo.bzl",
        &["visibility(\"public\")", "visibility(\"public\")"],
    );

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'a/foo.bzl' failed",
    );
    assert_contains_event(&events, "load visibility may not be set more than once");
}

// Java: BzlLoadFunctionTest.testBzlVisibility_enumeratedPackages
#[test]
fn test_bzl_visibility_enumerated_packages() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a1/BUILD", &[]);
    t.scratch_file("a1/foo1.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("a2/BUILD", &[]);
    t.scratch_file("a2/foo2.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility([\"//a1\"])", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a1:foo1.bzl");
    assert_no_events(&events);

    let events = check_failing_lookup(
        &t.setup,
        "//a2:foo2.bzl",
        "module //a2:foo2.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a2.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_singleEnumeratedPackageAsString
#[test]
fn test_bzl_visibility_single_enumerated_package_as_string() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a1/BUILD", &[]);
    t.scratch_file("a1/foo1.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("a2/BUILD", &[]);
    t.scratch_file("a2/foo2.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file(
        "b/bar.bzl",
        &[
            "# Note: \"//a1\", not [\"//a1\"]",
            "visibility(\"//a1\")",
            "x = 1",
        ],
    );

    let events = check_successful_lookup(&t.setup, "//a1:foo1.bzl");
    assert_no_events(&events);

    let events = check_failing_lookup(
        &t.setup,
        "//a2:foo2.bzl",
        "module //a2:foo2.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a2.",
    );
}

/// The repository set of the two tests whose Java MODULE.bazel is `bazel_dep(name = 'repo')` +
/// `local_path_override(module_name = 'repo', path = 'repo')`: module `repo` is `@@repo+`, in
/// `<workspace>/repo`, visible from the main repository as `@repo`.
fn set_local_path_override_of_repo(t: &mut PackageLoadingTestCase) {
    let repo_directory = t.workspace_path("repo");
    set_external_repos(
        &mut t.setup,
        &[
            Repo {
                name: "",
                module_name: "",
                mapping: &[("", ""), ("repo", "repo+"), ("bazel_tools", "bazel_tools")],
                directory: None,
            },
            Repo {
                name: "repo+",
                module_name: "repo",
                mapping: &[("repo", "repo+"), ("bazel_tools", "bazel_tools")],
                directory: Some(repo_directory),
            },
            BAZEL_TOOLS_REPO,
        ],
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_enumeratedPackagesMultipleRepos
#[test]
fn test_bzl_visibility_enumerated_packages_multiple_repos() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    // @repo//pkg:foo1.bzl and @//pkg:foo2.bzl both try to access @repo//lib:bar.bzl. Test that
    // when bar.bzl declares a visibility allowing "//pkg", it means @repo//pkg and *not* @//pkg.
    t.scratch_file("repo/MODULE.bazel", &["module(name = 'repo')"]);
    t.scratch_file("repo/pkg/BUILD", &[]);
    t.scratch_file("repo/pkg/foo1.bzl", &["load(\"//lib:bar.bzl\", \"x\")"]);
    t.scratch_file("repo/lib/BUILD", &[]);
    t.scratch_file("repo/lib/bar.bzl", &["visibility([\"//pkg\"])", "x = 1"]);
    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/foo2.bzl", &["load(\"@repo//lib:bar.bzl\", \"x\")"]);
    set_local_path_override_of_repo(&mut t);

    let events = check_successful_lookup(&t.setup, "@@repo+//pkg:foo1.bzl");
    assert_no_events(&events);

    let events = check_failing_lookup(
        &t.setup,
        "//pkg:foo2.bzl",
        "module //pkg:foo2.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file @@repo+//lib:bar.bzl is not visible for loading from package //pkg.",
    );
}

// TODO(#16365): This test case can be deleted once --incompatible_package_group_has_public_syntax
// is deleted (not just flipped).
// Java: BzlLoadFunctionTest.testBzlVisibility_canUsePublicPrivate_regardlessOfFlag
#[test]
fn test_bzl_visibility_can_use_public_private_regardless_of_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_bzl_visibility=true",
        // Test that we can use "public" and "private" visibility for .bzl files even when the
        // incompatible flag is disabled.
        "--incompatible_package_group_has_public_syntax=false",
    ]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo1.bzl", &["visibility(\"public\")"]);
    t.scratch_file("a/foo2.bzl", &["visibility(\"private\")"]);

    let events1 = check_successful_lookup(&t.setup, "//a:foo1.bzl");
    let events2 = check_successful_lookup(&t.setup, "//a:foo2.bzl");
    assert_no_events(&events1);
    assert_no_events(&events2);
}

// TODO(#16324): Once --incompatible_fix_package_group_reporoot_syntax is deleted (not just
// flipped), this test case will be redundant with tests for //... in PackageGroupTest. At that
// point we'll just delete this test case.
// Java: BzlLoadFunctionTest.testBzlVisibility_repoRootSubpackagesIsNotPublic_regardlessOfFlag
#[test]
fn test_bzl_visibility_repo_root_subpackages_is_not_public_regardless_of_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_bzl_visibility=true",
        // Test that we get the fixed behavior even when the incompatible flag is disabled.
        "--incompatible_fix_package_group_reporoot_syntax=false",
    ]);

    t.scratch_file("repo/MODULE.bazel", &["module(name = 'repo')"]);
    t.scratch_file("repo/a/BUILD", &[]);
    t.scratch_file("repo/a/foo.bzl", &["load(\"@@//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility([\"//...\"])", "x = 1"]);
    set_local_path_override_of_repo(&mut t);

    let events = check_failing_lookup(
        &t.setup,
        "@@repo+//a:foo.bzl",
        "module @@repo+//a:foo.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package @@repo+//a.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_disallowsSubpackagesWithoutWildcard
#[test]
fn test_bzl_visibility_disallows_subpackages_without_wildcard() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo1.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("a/subpkg/BUILD", &[]);
    t.scratch_file("a/subpkg/foo2.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility([\"//a\"])", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a:foo1.bzl");
    assert_no_events(&events);

    let events = check_failing_lookup(
        &t.setup,
        "//a/subpkg:foo2.bzl",
        "module //a/subpkg:foo2.bzl contains .bzl load visibility violations",
    );
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a/subpkg.",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_allowsSubpackagesWithWildcard
#[test]
fn test_bzl_visibility_allows_subpackages_with_wildcard() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo1.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("a/subpkg/BUILD", &[]);
    t.scratch_file("a/subpkg/foo2.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility([\"//a/...\"])", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a:foo1.bzl");
    assert_no_events(&events);

    let events = check_successful_lookup(&t.setup, "//a/subpkg:foo2.bzl");
    assert_no_events(&events);
}

// Java: BzlLoadFunctionTest.testBzlVisibility_invalid_badType
#[test]
fn test_bzl_visibility_invalid_bad_type() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["visibility(123)"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'a/foo.bzl' failed",
    );
    assert_contains_event(
        &events,
        "Invalid visibility: got 'int', want string or list of strings",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_invalid_badElementType
#[test]
fn test_bzl_visibility_invalid_bad_element_type() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["visibility([\"//a\", 123])"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'a/foo.bzl' failed",
    );
    assert_contains_event(
        &events,
        "at index 1 of visibility list, got element of type int, want string",
    );
}

// Java: BzlLoadFunctionTest.testBzlVisibility_packageWithRepoWorks
#[test]
fn test_bzl_visibility_package_with_repo_works() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["visibility([\"@repo//b\"])"]);

    check_successful_lookup(&t.setup, "//a:foo.bzl");
}

// Java: BzlLoadFunctionTest.testBzlVisibility_invalid_negationNotSupported
#[test]
fn test_bzl_visibility_invalid_negation_not_supported() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["visibility([\"-//a\"])"]);

    let events = check_failing_lookup(
        &t.setup,
        "//a:foo.bzl",
        "initialization of module 'a/foo.bzl' failed",
    );
    assert_contains_event(&events, "Cannot use negative package patterns here");
}

// Java: BzlLoadFunctionTest.testBzlVisibility_errorsDemotedToWarningWhenBreakGlassFlagIsSet
#[test]
fn test_bzl_visibility_errors_demoted_to_warning_when_break_glass_flag_is_set() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_bzl_visibility=true",
        "--check_bzl_visibility=false",
    ]);

    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/foo.bzl", &["load(\"//b:bar.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/bar.bzl", &["visibility(\"private\")", "x = 1"]);

    let events = check_successful_lookup(&t.setup, "//a:foo.bzl");
    assert_contains_event(
        &events,
        "Starlark file //b:bar.bzl is not visible for loading from package //a.",
    );
    assert_contains_event(
        &events,
        "Continuing because --nocheck_bzl_visibility is active",
    );
}

// Java: BzlLoadFunctionTest.testLoadFromNonExistentRepository_producesMeaningfulError
#[test]
fn test_load_from_non_existent_repository_produces_meaningful_error() {
    let s = setup();
    file(&s, "BUILD", "load(\"@repository//dir:file.bzl\", \"foo\")");
    check_failing_lookup(
        &s,
        "@repository//dir:file.bzl",
        "Unable to find package for @@repository//dir:file.bzl: The repository '@@repository' \
         could not be resolved: Repository '@@repository' is not defined.",
    );
}

// Java: BzlLoadFunctionTest.testLoadBzlFileFromBzlmod
// Java's registry (modules foo@1.0 and bar@2.0, foo depending on bar as `bar_alias`) and module
// root become the repository set below; the module directories are siblings of the workspace
// in the scratch directory.
#[test]
fn test_load_bzl_file_from_bzlmod() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_enable_scl_dialect"]);
    let foo_dir = t.setup.scratch.dir("modules/foo+1.0");
    t.setup.scratch.file("modules/foo+1.0/REPO.bazel", "");
    t.setup.scratch.file("modules/foo+1.0/BUILD", "");
    t.setup.scratch.file(
        "modules/foo+1.0/test.bzl",
        // Also test that bzlmod .bzl files can load .scl files.
        "load('@bar_alias//:test.scl', 'haha')\nl = Label('@foo//:whatever')\nhoho = haha\n",
    );
    let bar_dir = t.setup.scratch.dir("modules/bar+2.0");
    t.setup.scratch.file("modules/bar+2.0/REPO.bazel", "");
    t.setup.scratch.file("modules/bar+2.0/BUILD", "");
    t.setup
        .scratch
        .file("modules/bar+2.0/test.scl", "haha = 5\n");
    set_external_repos(
        &mut t.setup,
        &[
            Repo {
                name: "",
                module_name: "",
                mapping: &[("", ""), ("foo", "foo+"), ("bazel_tools", "bazel_tools")],
                directory: None,
            },
            Repo {
                name: "foo+",
                module_name: "foo",
                mapping: &[
                    ("foo", "foo+"),
                    ("bar_alias", "bar+"),
                    ("bazel_tools", "bazel_tools"),
                ],
                directory: Some(foo_dir.get_path_string().to_string()),
            },
            Repo {
                name: "bar+",
                module_name: "bar",
                mapping: &[("bar", "bar+"), ("bazel_tools", "bazel_tools")],
                directory: Some(bar_dir.get_path_string().to_string()),
            },
            BAZEL_TOOLS_REPO,
        ],
    );

    let sky_key = BzlLoadKey::key_for_bzlmod(Label::parse_canonical_unchecked("@@foo+//:test.bzl"));
    let (result, events) = eval_key(&t.setup, &sky_key);

    assert!(
        !result.has_error(),
        "{:?}\nevents: {:#?}",
        result,
        event_strings(&events)
    );
    let bzl_load_value = result.get(&sky_key).unwrap();
    let hoho = bzl_load_value
        .get_module()
        .get_option("hoho")
        .unwrap()
        .expect("the global 'hoho'");
    assert_eq!(hoho.unpack_i32(), Some(5));
    assert_eq!(
        bzl_load_value.get_recorded_repo_mappings().to_vec(),
        vec![
            (
                RepositoryName::create_unvalidated("foo+"),
                "bar_alias".to_owned(),
                RepositoryName::create_unvalidated("bar+")
            ),
            (
                RepositoryName::create_unvalidated("foo+"),
                "foo".to_owned(),
                RepositoryName::create_unvalidated("foo+")
            ),
        ]
    );
    // Note that we're not testing the case of a non-registry override using @bazel_tools here,
    // but that is incredibly hard to set up in a unit test. So we should just rely on
    // integration tests for that.
}

/// The files and the lookup of BzlLoadFunctionTest.testBuiltinsInjectionFailure: the harness,
/// the result of `//pkg:foo.bzl` and its events.
fn builtins_injection_failure() -> (PackageLoadingTestCase, EvaluationResult, Vec<Event>) {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);
    t.scratch_file(
        "tools/builtins_staging/exports.bzl",
        &[
            "1 // 0  # <-- dynamic error",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    t.scratch_file("pkg/BUILD", &[]);
    t.scratch_file("pkg/foo.bzl", &[]);

    let (result, events) = eval_key(&t.setup, &key("//pkg:foo.bzl"));
    (t, result, events)
}

// Java: BzlLoadFunctionTest.testBuiltinsInjectionFailure
// Holds the Java test without `assertContainsEvent("Error: integer division by zero")` (the
// interpreter's text), which is in `test_builtins_injection_failure_interpreter_text`.
#[test]
fn test_builtins_injection_failure() {
    let (t, result, events) = builtins_injection_failure();

    // Java: "File \"/workspace/tools/builtins_staging/exports.bzl\", line 1, column 3, in
    // <toplevel>"
    assert_contains_event(
        &events,
        &format!(
            "File \"{}\", line 1, column 3, in <toplevel>",
            t.workspace_path("tools/builtins_staging/exports.bzl")
        ),
    );
    let ex = result
        .get_error(&SkyKey::new(key("//pkg:foo.bzl")))
        .expect("error entry")
        .get_exception()
        .expect("an exception")
        .to_string();
    assert!(
        ex.contains(
            "Internal error while loading Starlark builtins for //pkg:foo.bzl: Failed to load \
             builtins sources: initialization of module 'exports.bzl' (internal) failed"
        ),
        "{ex}"
    );
}

// Java: BzlLoadFunctionTest.testBuiltinsInjectionFailure (BzlLoadFunctionTest.java:1116
// `assertContainsEvent("Error: integer division by zero")`).
#[test]
fn test_builtins_injection_failure_interpreter_text() {
    let (_t, _result, events) = builtins_injection_failure();
    assert_contains_event(&events, "Error: integer division by zero");
}

// Java: BzlLoadFunctionTest.testErrorReadingBzlFileIsTransientWhenUsingASTInlining
// Java's CustomInMemoryFs throws an IOException from `getInputStream` of the file; on the real
// file system of the harness the file has no read permission.
#[test]
fn test_error_reading_bzl_file_is_transient_when_using_ast_inlining() {
    let s = setup();
    file(&s, "a/BUILD", "");
    make_unreadable(&s.scratch.file(&s.ws("a/a1.bzl"), "doesntmatter"));

    let k = key("//a:a1.bzl");
    let (result, events) = eval_key(&s, &k);
    let error = result
        .get_error(&SkyKey::new(k))
        .unwrap_or_else(|| panic!("no error entry; events: {:#?}", event_strings(&events)));
    assert!(error.is_transitively_transient(), "{error:?}");
}

// Java: BzlLoadFunctionTest.testErrorReadingOtherBzlFileIsPersistentFromPerspectiveOfParent
// (the read failure as in the test above).
#[test]
fn test_error_reading_other_bzl_file_is_persistent_from_perspective_of_parent() {
    let s = setup();
    file(&s, "a/BUILD", "");
    file(&s, "a/a1.bzl", "load('//a:a2.bzl', 'a2')");
    make_unreadable(&s.scratch.file(&s.ws("a/a2.bzl"), "doesntmatter"));

    let k = key("//a:a1.bzl");
    let (result, events) = eval_key(&s, &k);
    let error = result
        .get_error(&SkyKey::new(k))
        .unwrap_or_else(|| panic!("no error entry; events: {:#?}", event_strings(&events)));
    assert!(!error.is_transitively_transient(), "{error:?}");
}

// Java: BzlLoadFunctionTest.testErrorStatingBzlFileInFileStateFunctionIsPersistent
//   CustomInMemoryFs fs = (CustomInMemoryFs) fileSystem;
//   scratch.file("a/BUILD");
//   fs.badPathForStat = scratch.file("a/a1.bzl", "doesntmatter");
//   SkyKey key = key("//a:a1.bzl");
//   ... evaluate(key) ...
//   assertThatEvaluationResult(result).hasErrorEntryForKeyThat(key).isNotTransient();
#[test]
fn test_error_stating_bzl_file_in_file_state_function_is_persistent() {
    // Java CustomInMemoryFs.badPathForStat: `statIfFound` of that path throws
    // `IOException("bad")`.
    let bad_path_for_stat: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
    let hook_path = bad_path_for_stat.clone();
    let scratch = crate::test_util::Scratch::with_file_system(move |unix| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                stat: Some(Box::new(move |path, _follow| {
                    (hook_path.lock().unwrap().as_deref() == Some(path))
                        .then(|| Err(std::io::Error::other("bad")))
                })),
                ..Default::default()
            },
        )
    });
    let mut s = TestSetup::with_scratch(FakeRepos::default(), scratch);
    s.semantics.experimental_builtins_bzl_path = String::new();
    file(&s, "a/BUILD", "");
    let bad = s.scratch.file(&s.ws("a/a1.bzl"), "doesntmatter");
    *bad_path_for_stat.lock().unwrap() = Some(bad.get_path_string().to_owned());

    let k = key("//a:a1.bzl");
    let (result, events) = eval_key(&s, &k);
    let error = result
        .get_error(&SkyKey::new(k))
        .unwrap_or_else(|| panic!("no error entry; events: {:#?}", event_strings(&events)));
    assert!(!error.is_transitively_transient(), "{error:?}");
}

/// The first half of Java's `bzlCompileCacheHitFromNodeWithOtherKeyKind_registersFileDep`: the
/// KeyForBuild node of `//pkg:foo.bzl` is interrupted after foo.bzl was compiled into the
/// bzlCompileCache, so the entry stays there for the KeyForBzlmod node of the same file.
fn strand_bzl_compile_cache_entry_of_key_for_build()
-> (TestSetup, blaze_skyframe::Evaluator, blaze_vfs::Root) {
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Java `CustomInMemoryFs.pathToBlockOnStat` with its two latches (`blockedStatReached`,
    /// `blockedStatMayProceed`); the blocked stat throws an IOException when the evaluation is
    /// interrupted (Java: the latch's InterruptedException).
    #[derive(Default)]
    struct BlockingStat {
        path_to_block_on_stat: std::sync::Mutex<Option<String>>,
        blocked_stat_reached: AtomicBool,
        blocked_stat_may_proceed: AtomicBool,
        interrupt_flag: std::sync::Mutex<Option<Arc<AtomicBool>>>,
    }
    let blocking = Arc::new(BlockingStat::default());
    let hook = blocking.clone();
    let scratch = crate::test_util::Scratch::with_file_system(move |unix| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                stat: Some(Box::new(move |path, _follow| {
                    if hook.path_to_block_on_stat.lock().unwrap().as_deref() != Some(path) {
                        return None;
                    }
                    hook.blocked_stat_reached.store(true, Ordering::SeqCst);
                    loop {
                        if hook.blocked_stat_may_proceed.load(Ordering::SeqCst) {
                            return None;
                        }
                        let interrupted = hook
                            .interrupt_flag
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|f| f.load(Ordering::SeqCst));
                        if interrupted {
                            return Some(Err(std::io::Error::other("interrupted")));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                })),
                ..Default::default()
            },
        )
    });
    let mut s = TestSetup::with_scratch(FakeRepos::default(), scratch);
    s.semantics.experimental_builtins_bzl_path = String::new();
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/foo.bzl", "load(\":bar.bzl\", \"x\")\n\ny = x\n");
    let bar_bzl = s.scratch.file(&s.ws("pkg/bar.bzl"), "x = 1");
    let evaluator = s.evaluator();
    *blocking.interrupt_flag.lock().unwrap() = Some(evaluator.interrupt_flag());

    // Evaluate the KeyForBuild node on another thread and interrupt the evaluation while it is
    // blocked statting bar.bzl. At that point foo.bzl has already been compiled and cached in the
    // bzlCompileCache (a .bzl is compiled before its load() deps are requested), and the interrupt
    // strands the entry there since it is only released when the owning BzlLoadValue node
    // completes.
    let key_for_build = SkyKey::new(key("//pkg:foo.bzl"));
    *blocking.path_to_block_on_stat.lock().unwrap() = Some(bar_bzl.get_path_string().to_owned());
    let evaluation_interrupted = std::thread::scope(|scope| {
        let eval_thread = scope.spawn(|| {
            let ctx = blaze_skyframe::EvaluationContext {
                keep_going: false,
                event_handler: Arc::new(StoredEventHandler::new()),
                ..blaze_skyframe::EvaluationContext::default()
            };
            evaluator
                .evaluate(std::slice::from_ref(&key_for_build), &ctx)
                .is_err()
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !blocking.blocked_stat_reached.load(Ordering::SeqCst) {
            assert!(
                std::time::Instant::now() < deadline,
                "the blocked stat was not reached"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        evaluator.interrupt();
        eval_thread.join().unwrap()
    });
    assert!(evaluation_interrupted);
    evaluator.clear_interrupt();
    *blocking.path_to_block_on_stat.lock().unwrap() = None;
    blocking
        .blocked_stat_may_proceed
        .store(true, Ordering::SeqCst);

    // The interrupted evaluation may have committed an error for bar.bzl's FileStateValue (the
    // blocked stat throws IOException when the evaluation shuts down). Invalidate it so
    // that the next evaluation stats the file afresh.
    let root = blaze_vfs::Root::from_path(s.workspace().clone());
    crate::tests::package_loading_test_case::invalidate_files_under_path_for_testing(
        &evaluator,
        &["pkg/bar.bzl"],
        &root,
    );

    (s, evaluator, root)
}

// Java: BzlLoadFunctionTest.bzlCompileCacheHitFromNodeWithOtherKeyKind_registersFileDep
//   Regression test for https://github.com/bazelbuild/bazel/issues/30900: evaluates
//   keyForBuild(//pkg:foo.bzl) on a thread that blocks in the stat of pkg/bar.bzl
//   (CustomInMemoryFs.pathToBlockOnStat), interrupts it, invalidates pkg/bar.bzl, evaluates
//   keyForBzlmod(//pkg:foo.bzl) on the same SkyframeExecutor (y == 1), overwrites foo.bzl,
//   invalidates it and evaluates again (y == 2).
#[test]
fn bzl_compile_cache_hit_from_node_with_other_key_kind_registers_file_dep() {
    let (s, evaluator, root) = strand_bzl_compile_cache_entry_of_key_for_build();

    // The KeyForBzlmod node gets a bzlCompileCache hit for the entry compiled on behalf of the
    // KeyForBuild node above.
    let key_for_bzlmod =
        BzlLoadKey::key_for_bzlmod(Label::parse_canonical_unchecked("//pkg:foo.bzl"));
    let y_of = |evaluator: &blaze_skyframe::Evaluator| {
        let result = evaluate(
            evaluator,
            vec![SkyKey::new(key_for_bzlmod.clone())],
            false,
            Arc::new(StoredEventHandler::new()),
        );
        assert!(!result.has_error(), "{result:?}");
        result
            .get(&key_for_bzlmod)
            .unwrap()
            .get_module()
            .get_option("y")
            .unwrap()
            .expect("the global 'y'")
            .unpack_i32()
    };
    assert_eq!(y_of(&evaluator), Some(1));

    // Change foo.bzl. The KeyForBzlmod node must pick up the new file contents.
    s.scratch.file(&s.ws("pkg/foo.bzl"), "y = 2");
    crate::tests::package_loading_test_case::invalidate_files_under_path_for_testing(
        &evaluator,
        &["pkg/foo.bzl"],
        &root,
    );
    assert_eq!(y_of(&evaluator), Some(2));
}

// Not a Java test: the dep groups of the two nodes of that test. The node that misses the
// bzlCompileCache compiles the file inline and so requests PrecomputedValue.STARLARK_SEMANTICS
// itself (BzlCompileFunction.java:146 via InliningAndCachingGetter.getBzlCompileValue,
// BzlLoadFunction.java:1491); the node that hits the entry another node compiled requests only
// the .bzl's FileValue (BzlLoadFunction.java:1500). KeyForBuild and KeyForBzlmod nodes do not
// request the semantics otherwise (getBuiltins reads it only for keys without builtins
// injection, BzlLoadFunction.java:606). Which node of a shared compile key misses depends on
// timing, so a whole-graph comparison sees the edge PRECOMPUTED:starlark_semantics <- BZL_LOAD
// on different keys from run to run, in Bazel as here.
#[test]
fn bzl_compile_cache_hit_requests_no_starlark_semantics() {
    use blaze_skyframe::WalkableGraph;

    let (_s, evaluator, _root) = strand_bzl_compile_cache_entry_of_key_for_build();
    let semantics = SkyKey::new(crate::precomputed::STARLARK_SEMANTICS.get_key());
    let foo_bzl_file = |deps: &[SkyKey]| {
        deps.iter().any(|k| {
            k.function_name() == crate::sky_functions::FILE
                && format!("{k:?}").contains("pkg/foo.bzl")
        })
    };

    // The KeyForBzlmod node hits the entry compiled on behalf of the KeyForBuild node.
    let key_for_bzlmod = SkyKey::new(BzlLoadKey::key_for_bzlmod(
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    ));
    let result = evaluate(
        &evaluator,
        vec![key_for_bzlmod.clone()],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");
    let deps = evaluator.get_direct_deps(&key_for_bzlmod);
    assert!(foo_bzl_file(&deps), "{deps:?}");
    assert!(!deps.contains(&semantics), "{deps:?}");

    // Its completion released the entry, so the KeyForBuild node, evaluated again, misses and
    // compiles foo.bzl itself.
    let key_for_build = SkyKey::new(key("//pkg:foo.bzl"));
    let result = evaluate(
        &evaluator,
        vec![key_for_build.clone()],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");
    let deps = evaluator.get_direct_deps(&key_for_build);
    assert!(foo_bzl_file(&deps), "{deps:?}");
    assert!(deps.contains(&semantics), "{deps:?}");
}

// Not a Java test: the transitive digest is Java's Fingerprint of the file's digest followed by
// the transitive digests of its loads, in load order (no builtins digest with injection off).
#[test]
fn transitive_digest_matches_java_formula() {
    let s = setup();
    file(&s, "pkg/BUILD", "");
    let b = "b = 1\n";
    let a = "load(':b.bzl', 'b')\na = b\n";
    file(&s, "pkg/b.bzl", b);
    file(&s, "pkg/a.bzl", a);
    let evaluator = s.evaluator();
    let k = key("//pkg:a.bzl");
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(k.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{:?}", result);
    let sha = |c: &str| {
        DigestHashFunction::Sha256
            .hash_reader(&mut c.as_bytes())
            .unwrap()
    };
    let digest_b = Fingerprint::new().add_bytes(&sha(b)).digest_and_reset();
    let digest_a = Fingerprint::new()
        .add_bytes(&sha(a))
        .add_bytes(&digest_b)
        .digest_and_reset();
    assert_eq!(result.get(&k).unwrap().get_transitive_digest(), digest_a);
    assert_eq!(
        format!("{:?}", k),
        "KeyForBuild{label=//pkg:a.bzl, isBuildPrelude=false}"
    );
}

// Not a Java test: the bundled @_builtins exports.bzl and STARLARK_BUILTINS evaluate on Bazel's
// Starlark environment (the rule-definition builtins the bundled files call), with builtins
// injection on (`--experimental_builtins_bzl_path=%bundled%`, the default), and hold what the
// pinned files define. Expected names and values are read from the pinned
// src/main/starlark/builtins_bzl/exports.bzl (the union of common/exports.bzl and
// bazel/exports.bzl), never from Blaze's output.
#[test]
fn builtins_exports_evaluate() {
    let mut s = TestSetup::with_bazel_rules(FakeRepos::default());
    s.semantics.experimental_builtins_bzl_path = "%bundled%".to_owned();
    let evaluator = s.evaluator();
    let exports_key = exports_entrypoint_key();
    let builtins_key = StarlarkBuiltinsKey::key(false);
    let result = evaluate(
        &evaluator,
        vec![
            SkyKey::new(exports_key.clone()),
            SkyKey::new(builtins_key.clone()),
        ],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{:?}", result);

    // The three dicts of exports.bzl:32-34.
    let exports = result.get(&exports_key).expect("exports.bzl");
    let module = exports.get_module();
    let dict = |name: &str| -> Vec<(String, String)> {
        let value = module.get(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let dict = starlark::values::dict::DictRef::from_value(value.value())
            .unwrap_or_else(|| panic!("{name} is not a dict"));
        dict.iter()
            .map(|(k, v)| {
                (
                    k.unpack_str().expect("string key").to_owned(),
                    v.get_type().to_owned(),
                )
            })
            .collect()
    };
    // common/exports.bzl:17-26 and bazel/exports.bzl:46-51.
    let mut toplevel_names: Vec<String> = dict("exported_toplevels")
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    toplevel_names.sort();
    assert_eq!(
        toplevel_names,
        [
            "_builtins_dummy",
            "apple_common",
            "cc_common",
            "java_common",
            "proto_common_do_not_use",
            "py_internal",
        ]
    );
    let toplevels = dict("exported_toplevels");
    assert!(toplevels.contains(&("_builtins_dummy".to_owned(), "string".to_owned())));
    assert!(toplevels.contains(&("cc_common".to_owned(), "struct".to_owned())));
    // bazel/exports.bzl:22-37 and 53-58: cc_toolchain_suite (a lambda) and the 14 removed rules
    // (one def); common/exports.bzl:34 adds none.
    let rules = dict("exported_rules");
    assert_eq!(rules.len(), 15, "{rules:?}");
    assert!(rules.contains(&("cc_toolchain_suite".to_owned(), "function".to_owned())));
    assert!(rules.contains(&("cc_library".to_owned(), "function".to_owned())));
    assert!(rules.contains(&("objc_library".to_owned(), "function".to_owned())));
    // common/exports.bzl:37 and bazel/exports.bzl:60 are both empty at the pin.
    assert!(dict("exported_to_java").is_empty());

    // Injection applied: the .bzl toplevel `_builtins_dummy` (natively "original value",
    // GenericRules.java:57) is the exported "overridden value", and the BUILD toplevel
    // `cc_library` is the exported Starlark function.
    let builtins = result.get(&builtins_key).expect("STARLARK_BUILTINS");
    assert_eq!(
        builtins.predeclared_for_build_bzl["_builtins_dummy"]
            .value
            .value()
            .unpack_str(),
        Some("overridden value")
    );
    assert_eq!(
        builtins.predeclared_for_build["cc_library"]
            .value
            .value()
            .get_type(),
        "function"
    );
    assert!(builtins.exported_to_java.is_empty());
}

// Not a Java test: `--experimental_starlark_type_checking` reaches BZL_LOAD. Java's
// BzlCompileFunction compiles with `resolveTypeSyntax(true)` and Program.compileFile runs
// TypeResolver.annotateFile; its error (TypeResolverTest's message, as blaze_starlark's
// `the_type_pass_reports_invalid_types`) fails the load.
#[test]
fn type_checking_reports_an_invalid_type_and_fails_the_load() {
    let mut s = setup();
    s.semantics.experimental_starlark_type_syntax = true;
    s.semantics.experimental_starlark_type_checking = true;
    file(&s, "pkg/BUILD", "");
    file(&s, "pkg/bad.bzl", "x : list[int, str] = []\n");

    let k = key("//pkg:bad.bzl");
    let (result, events) = eval_key(&s, &k);
    assert!(result.get_error(&SkyKey::new(k)).is_some(), "{result:?}");
    assert!(
        event_strings(&events)
            .iter()
            .any(|e| e.contains("list[] accepts exactly 1 argument but got 2")),
        "{:#?}",
        event_strings(&events)
    );
}
