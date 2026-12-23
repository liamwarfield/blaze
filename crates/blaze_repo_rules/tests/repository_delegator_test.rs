//! Port of RepositoryDelegatorTest (src/test/java/com/google/devtools/build/lib/bazel/repository/
//! RepositoryDelegatorTest.java): REPOSITORY_DIRECTORY through `RepositoryFetchFunction`.
//!
//! The Java fixture registers every Bzlmod, loading and repository SkyFunction. The visibility
//! tests return before any dependency other than STARLARK_SEMANTICS and run on
//! [`setup_delegator`], the part of Java's `setupDelegator` they need.
//!
//! PORT: Java's base class is `FoundationTestCase`; the tests that reach REPO_DEFINITION run on
//! `blaze_sky_top::testing::BuildViewTestCase`, whose executor registers the same Bzlmod, loading
//! and repository functions over a scratch workspace. Java's `rootPath` (workspace, output base
//! and install base at once) is the harness's workspace for the files the tests write; each
//! evaluation goes to the executor with its own `StoredEventHandler`, keep_going false and 8
//! threads, as Java's `EvaluationContext`.

mod common;

use std::sync::Arc;

use blaze_cmdline::RepositoryName;
use blaze_cmdline::repository_name::MAIN;
use blaze_events::StoredEventHandler;
use blaze_repo_fetch::cache::local_repo_contents_cache::LocalRepoContentsCache;
use blaze_repo_rules::repository::repository_fetch_function::RepositoryFetchFunction;
use blaze_repo_rules::services::RepoServices;
use blaze_sky_loading::directories::LoadingDirectories;
use blaze_sky_loading::precomputed::STARLARK_SEMANTICS;
use blaze_sky_loading::repos::RepositoryDirectoryKey;
use blaze_sky_loading::repos::RepositoryDirectoryValue;
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_skyframe::EvaluationContext;
use blaze_skyframe::Evaluator;
use blaze_skyframe::EvaluatorBuilder;
use blaze_skyframe::SkyKey;
use blaze_starlark::StarlarkSemantics;
use blaze_vfs::DigestHashFunction;
use blaze_vfs::Path;
use blaze_vfs::UnixFileSystem;
use indexmap::IndexMap;

struct Fixture {
    _tmp: tempfile::TempDir,
    evaluator: Evaluator,
}

// Java: RepositoryDelegatorTest.setupDelegator (the part these tests need).
fn setup_delegator() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root = Path::create_from_str(tmp.path().to_str().unwrap(), &fs);
    let directories = LoadingDirectories {
        workspace: root.get_child("workspace"),
        output_base: root.get_child("outputbase"),
        install_base: root.get_child("install"),
    };
    let services = Arc::new(RepoServices {
        syscall_cache: Default::default(),
        directories,
        repo_env: Arc::new(IndexMap::new()),
        nonstrict_repo_env: Arc::new(IndexMap::new()),
        download_manager: None,
        timeout_scaling: 1.0,
        process_wrapper: None,
        process_wrapper_kill_delay: None,
        process_wrapper_graceful_sigterm: false,
        repo_contents_cache: Arc::new(LocalRepoContentsCache::new()),
        remote_repo_contents_cache: None,
        remote_executor: None,
    });
    let fetch_function = Arc::new(RepositoryFetchFunction::new(services));
    let builder = STARLARK_SEMANTICS.set(EvaluatorBuilder::new(), StarlarkSemantics::default());
    let builder = builder.typed_function::<RepositoryDirectoryKey, _>(move |key, env| {
        fetch_function.compute(&key.0, env)
    });
    Fixture {
        _tmp: tmp,
        evaluator: builder.build(),
    }
}

fn evaluate_directory(fixture: &Fixture, key: RepositoryDirectoryKey) -> RepositoryDirectoryValue {
    let evaluation_context = EvaluationContext {
        keep_going: false,
        parallelism: 8,
        ..Default::default()
    };
    let result = fixture
        .evaluator
        .evaluate(&[SkyKey::new(key.clone())], &evaluation_context)
        .unwrap();
    assert!(!result.has_error());
    (*result.get(&key).unwrap()).clone()
}

/// `evaluator.evaluate(ImmutableList.of(key), evaluationContext)` with `setKeepGoing(false)`,
/// `setParallelism(8)` and `setEventHandler(eventHandler)`, on the harness's executor.
fn evaluate_on_harness(
    t: &mut BuildViewTestCase,
    key: &RepositoryDirectoryKey,
    event_handler: &Arc<StoredEventHandler>,
) -> blaze_skyframe::EvaluationResult {
    t.skyframe_executor()
        .evaluate(
            &[SkyKey::new(key.clone())],
            /* keep_going= */ false,
            /* num_threads= */ 8,
            event_handler.clone(),
        )
        .unwrap_or_else(|_| panic!("InterruptedException"))
}

// Java: com/google/devtools/build/lib/bazel/repository/RepositoryDelegatorTest.java:250 RepositoryDelegatorTest.testOverride
//
// PORT: runs on the scratch fetch evaluator of `tests/common` (`create_evaluator`), which sets
// REPOSITORY_OVERRIDES from `--override_repository` as Bazel's command setup does; Java sets the
// precomputed value on its differencer. Java's `overrideDirectory` is `/foo` of its scratch file
// system with a `REPO.bazel` (setUp, :223-224), here `foo` beside the scratch workspace.
#[test]
fn test_override() {
    let s = common::Scratch::new();
    let override_directory = s.workspace.parent().unwrap().join("foo");
    std::fs::create_dir_all(&override_directory).unwrap();
    std::fs::write(override_directory.join("REPO.bazel"), "").unwrap();
    let ev = s.evaluator(&[&format!(
        "--override_repository=foo={}",
        override_directory.display()
    )]);

    let event_handler = Arc::new(StoredEventHandler::new());
    let key = RepositoryDirectoryKey::key(RepositoryName::create_unvalidated("foo"));
    let evaluation_context = EvaluationContext {
        keep_going: false,
        parallelism: 8,
        event_handler,
        ..Default::default()
    };
    let result = common::run(|| {
        ev.evaluator
            .evaluate(&[SkyKey::new(key.clone())], &evaluation_context)
            .unwrap()
    });
    assert!(
        !result.has_error(),
        "{:?}\n{:?}",
        result.get_error(&SkyKey::new(key.clone())),
        s.events()
    );
    let repository_directory_value = result.get(&key).unwrap();
    let RepositoryDirectoryValue::Success { root, .. } = &*repository_directory_value else {
        panic!("ClassCastException: {repository_directory_value:?}");
    };
    let expected_path = s.output_base.join("external/foo");
    let actual_path = root.as_path().unwrap();
    assert_eq!(
        actual_path.get_path_string(),
        expected_path.to_str().unwrap()
    );
    assert!(actual_path.is_symbolic_link());
    assert_eq!(
        actual_path.read_symbolic_link().unwrap().get_path_string(),
        override_directory.to_str().unwrap()
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepositoryDelegatorTest.java:274 RepositoryDelegatorTest.testFetchRepositoryException_eventHandled
#[test]
fn test_fetch_repository_exception_event_handled() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "rule.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "sample = rule(",
            "    implementation = _impl,",
            "    toolchains = ['//:toolchain_type'],",
            ")",
        ],
    );
    t.scratch.overwrite_file(
        "BUILD",
        &[
            "load('rule.bzl', 'sample')",
            "toolchain_type(name = 'toolchain_type')",
            "sample(name = 'sample')",
        ],
    );
    t.scratch.file(
        "repo_rule.bzl",
        &[
            "def _impl(repo_ctx):",
            "# Error: no file written",
            "    pass",
            "broken_repo = repository_rule(implementation = _impl)",
        ],
    );
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &[
            "broken_repo = use_repo_rule('//:repo_rule.bzl', 'broken_repo')",
            "broken_repo(name = 'broken')",
        ],
    );
    t.invalidate_packages();

    let event_handler = Arc::new(StoredEventHandler::new());
    let key =
        RepositoryDirectoryKey::key(RepositoryName::create_unvalidated("+broken_repo+broken"));
    // Make it be evaluated every time, as we are testing evaluation.
    // (The harness's executor is new after invalidate_packages: the key was never evaluated.)
    let result = evaluate_on_harness(&mut t, &key, &event_handler);

    assert!(result.has_error());
    let exception = result
        .get_first_error()
        .expect("an error")
        .get_exception()
        .expect("an exception");
    let already_reported = exception
        .downcast_ref::<blaze_sky_loading::exceptions::AlreadyReportedException>()
        .unwrap_or_else(|| panic!("not an AlreadyReportedException: {exception:?}"));
    assert_eq!(
        already_reported.java_class(),
        "com.google.devtools.build.lib.bazel.repository.RepositoryFunctionException$AlreadyReportedRepositoryAccessException"
    );
    assert!(event_handler.has_errors());
    assert_eq!(
        event_handler.get_events().len(),
        1,
        "{:?}",
        event_handler.get_events()
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepositoryDelegatorTest.java:321 RepositoryDelegatorTest.loadRepositoryNotDefined
#[test]
fn load_repository_not_defined() {
    let mut t = BuildViewTestCase::new();
    // WORKSPACE is empty
    t.scratch.overwrite_file("MODULE.bazel", &[""]);
    t.invalidate_packages();

    let event_handler = Arc::new(StoredEventHandler::new());
    let key = RepositoryDirectoryKey::key(RepositoryName::create_unvalidated("foo"));
    // Make it be evaluated every time, as we are testing evaluation.
    // (The harness's executor is new after invalidate_packages: the key was never evaluated.)
    let result = evaluate_on_harness(&mut t, &key, &event_handler);
    assert!(!result.has_error(), "{:?}", result.get_first_error());
    let repository_directory_value = (*result.get(&key).unwrap()).clone();
    let RepositoryDirectoryValue::Failure { error_msg } = repository_directory_value else {
        panic!("expected a Failure, got {repository_directory_value:?}");
    };
    assert!(
        error_msg.contains("Repository '@@foo' is not defined"),
        "{error_msg}"
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepositoryDelegatorTest.java:345 RepositoryDelegatorTest.loadInvisibleRepository
#[test]
fn load_invisible_repository() {
    let fixture = setup_delegator();
    let key = RepositoryDirectoryKey::key(
        RepositoryName::create_unvalidated("foo")
            .to_non_visible(&RepositoryName::create_unvalidated("fake_owner_repo")),
    );
    let repository_directory_value = evaluate_directory(&fixture, key);
    let RepositoryDirectoryValue::Failure { error_msg } = repository_directory_value else {
        panic!("expected a Failure, got {repository_directory_value:?}");
    };
    assert!(
        error_msg.contains("No repository visible as '@foo' from repository '@@fake_owner_repo'"),
        "{error_msg}"
    );
}

// Java: com/google/devtools/build/lib/bazel/repository/RepositoryDelegatorTest.java:368 RepositoryDelegatorTest.loadInvisibleRepositoryFromMain
#[test]
fn load_invisible_repository_from_main() {
    let fixture = setup_delegator();
    let key = RepositoryDirectoryKey::key(
        RepositoryName::create_unvalidated("foo").to_non_visible(&MAIN),
    );
    let repository_directory_value = evaluate_directory(&fixture, key);
    let RepositoryDirectoryValue::Failure { error_msg } = repository_directory_value else {
        panic!("expected a Failure, got {repository_directory_value:?}");
    };
    assert!(
        error_msg.contains("No repository visible as '@foo' from main repository"),
        "{error_msg}"
    );
}
