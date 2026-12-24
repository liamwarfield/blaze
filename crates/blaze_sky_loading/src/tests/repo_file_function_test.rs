//! Port of RepoFileFunctionTest.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java. The Java
//! tests check the effect of REPO.bazel on configured targets, which needs packages and analysis;
//! they are ignored until those exist. The `repo_file_level_*` tests check the same REPO.bazel
//! contents at the REPO_FILE / REPO_PACKAGE_ARGS level.

use std::sync::{Arc, Mutex};

use blaze_cmdline::RepositoryName;
use blaze_cmdline::repository_name::MAIN;
use blaze_events::StoredEventHandler;
use blaze_skyframe::{EvaluationProgressReceiver, NodeState, SkyKey};
use blaze_vfs::Root;
use starlark::values::dict::DictRef;

use crate::repo_file::{BadRepoFileException, RepoFileKey, RepoPackageArgsKey};
use crate::test_util::{FakeRepos, TestSetup, evaluate, value_of};
use crate::tests::package_loading_test_case::invalidate_files_under_path_for_testing;

// Java: RepoFileFunctionTest.repoFileInTheMainRepo runs in blaze_sky_top/src/tests/repo_file_function_test.rs

// Java: RepoFileFunctionTest.repoFileInAnExternalRepo runs in blaze_sky_top/src/tests/repo_file_function_test.rs

// Java: RepoFileFunctionTest.cantCallRepoTwice
#[test]
fn cant_call_repo_twice() {
    let t = crate::tests::package_loading_test_case::PackageLoadingTestCase::new();
    t.scratch_file(
        "REPO.bazel",
        &[
            "repo(default_deprecation='EVERYTHING IS DEPRECATED')",
            "repo(features=['abc'])",
        ],
    );
    t.scratch_file("abc/def/BUILD", &["filegroup(name='what')"]);
    t.assert_target_error("abc/def", "what", "'repo' can only be called once");
}

// Java: RepoFileFunctionTest.featureMerger runs in blaze_sky_top/src/tests/repo_file_function_test.rs

// Java: RepoFileFunctionTest.restrictedSyntax
#[test]
fn restricted_syntax() {
    let t = crate::tests::package_loading_test_case::PackageLoadingTestCase::new();
    t.scratch_file(
        "REPO.bazel",
        &["if 3+5>7: repo(default_deprecation='EVERYTHING IS DEPRECATED')"],
    );
    t.scratch_file("abc/def/BUILD", &["filegroup(name='what')"]);
    t.assert_target_error(
        "abc/def",
        "what",
        "`if` statements are not allowed in REPO.bazel files. You may use an `if` expression for \
         simple cases.",
    );
}

fn repo_file_error(setup: &TestSetup, repo: RepositoryName) -> (String, Vec<String>) {
    let evaluator = setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let key = RepoFileKey::key(repo);
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        events.clone(),
    );
    let error = result
        .get_error(&SkyKey::new(key))
        .expect("REPO_FILE should fail");
    let e = error
        .exception_as::<BadRepoFileException>()
        .expect("a BadRepoFileException");
    (
        e.get_message().to_owned(),
        events
            .get_events()
            .iter()
            .map(|e| e.get_message().into_owned())
            .collect(),
    )
}

#[test]
fn repo_file_level_repo_file_in_the_main_repo() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(
        &setup.ws("REPO.bazel"),
        "repo(default_deprecation='EVERYTHING IS DEPRECATED')",
    );
    let evaluator = setup.evaluator();
    let value = value_of(&evaluator, RepoFileKey::key(MAIN.clone()));
    let args = value.package_args_map().expect("repo() was called");
    let dict = DictRef::from_value(args.value()).expect("a dict");
    let entries: Vec<(String, String)> = dict
        .iter()
        .map(|(k, v)| (k.unpack_str().unwrap().to_owned(), v.to_str()))
        .collect();
    assert_eq!(
        entries,
        vec![(
            "default_deprecation".to_owned(),
            "EVERYTHING IS DEPRECATED".to_owned()
        )]
    );
    assert!(value.ignored_directories().is_empty());

    let package_args = value_of(&evaluator, RepoPackageArgsKey::key(MAIN.clone()));
    assert_eq!(
        package_args.get_package_args().default_deprecation(),
        Some("EVERYTHING IS DEPRECATED")
    );
}

/// Records each key that enters `compute()`.
#[derive(Default)]
struct ComputedKeys(Mutex<Vec<SkyKey>>);

impl EvaluationProgressReceiver for ComputedKeys {
    fn state_starting(&self, sky_key: &SkyKey, node_state: NodeState) {
        if node_state == NodeState::Compute {
            self.0.lock().unwrap().push(sky_key.clone());
        }
    }
}

impl ComputedKeys {
    fn take(&self) -> Vec<SkyKey> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

// PORT: no Java counterpart. RepoFileValue is a record (RepoFileValue.java:29), so a REPO.bazel
// whose text changes but whose `repo()` arguments and ignored directories do not gives a value
// equal to the old one, and Skyframe does not re-run its reader REPO_PACKAGE_ARGS
// (DirtyBuildingState.java:214 unchangedFromLastBuild; RepoPackageArgsFunction.java:124 reads
// the map). A change of either field re-runs it.
#[test]
fn blaze_only_unchanged_repo_file_value_does_not_rerun_its_reader() {
    let setup = TestSetup::new(FakeRepos::default());
    let repo_file = setup.ws("REPO.bazel");
    let root = Root::from_path(setup.workspace().clone());
    let repo_file_key = SkyKey::new(RepoFileKey::key(MAIN.clone()));
    let package_args_key = SkyKey::new(RepoPackageArgsKey::key(MAIN.clone()));
    let computed = Arc::new(ComputedKeys::default());
    let evaluator = setup.evaluator_with_progress_receiver(computed.clone());

    setup.scratch.file(
        &repo_file,
        "repo(default_deprecation = 'old', features = ['a', 'b'])\n",
    );
    value_of(&evaluator, RepoPackageArgsKey::key(MAIN.clone()));
    assert!(computed.take().contains(&package_args_key));

    // Other text, the same arguments in another order.
    setup.scratch.file(
        &repo_file,
        "# A comment.\nrepo(features = ['a', 'b'], default_deprecation = 'old')\n",
    );
    invalidate_files_under_path_for_testing(&evaluator, &["REPO.bazel"], &root);
    let package_args = value_of(&evaluator, RepoPackageArgsKey::key(MAIN.clone()));
    assert_eq!(
        package_args.get_package_args().default_deprecation(),
        Some("old")
    );
    let keys = computed.take();
    assert!(
        keys.contains(&repo_file_key),
        "REPO_FILE did not re-run: {keys:?}"
    );
    assert!(
        !keys.contains(&package_args_key),
        "REPO_PACKAGE_ARGS re-ran: {keys:?}"
    );

    // The same arguments, one more ignored directory.
    setup.scratch.file(
        &repo_file,
        "# A comment.\nrepo(features = ['a', 'b'], default_deprecation = 'old')\nignore_directories(['x'])\n",
    );
    invalidate_files_under_path_for_testing(&evaluator, &["REPO.bazel"], &root);
    value_of(&evaluator, RepoPackageArgsKey::key(MAIN.clone()));
    let keys = computed.take();
    assert!(
        keys.contains(&package_args_key),
        "REPO_PACKAGE_ARGS did not re-run: {keys:?}"
    );

    // Another argument value.
    setup.scratch.file(
        &repo_file,
        "repo(features = ['a', 'b'], default_deprecation = 'new')\nignore_directories(['x'])\n",
    );
    invalidate_files_under_path_for_testing(&evaluator, &["REPO.bazel"], &root);
    let package_args = value_of(&evaluator, RepoPackageArgsKey::key(MAIN.clone()));
    assert_eq!(
        package_args.get_package_args().default_deprecation(),
        Some("new")
    );
    let keys = computed.take();
    assert!(
        keys.contains(&package_args_key),
        "REPO_PACKAGE_ARGS did not re-run: {keys:?}"
    );
}

#[test]
fn repo_file_level_no_repo_file() {
    let setup = TestSetup::new(FakeRepos::default());
    let evaluator = setup.evaluator();
    let value = value_of(&evaluator, RepoFileKey::key(MAIN.clone()));
    assert!(value.package_args_map().is_none());
    assert!(value.ignored_directories().is_empty());
}

#[test]
fn repo_file_level_cant_call_repo_twice() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(
        &setup.ws("REPO.bazel"),
        "repo(default_deprecation='EVERYTHING IS DEPRECATED')\nrepo(features=['abc'])\n",
    );
    let (message, events) = repo_file_error(&setup, MAIN.clone());
    assert_eq!(
        message,
        "error evaluating REPO.bazel file for the main repo"
    );
    assert!(
        events
            .iter()
            .any(|e| e.contains("'repo' can only be called once")),
        "{:?}",
        events
    );
}

#[test]
fn repo_file_level_restricted_syntax() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(
        &setup.ws("REPO.bazel"),
        "if 3+5>7: repo(default_deprecation='EVERYTHING IS DEPRECATED')",
    );
    let (message, events) = repo_file_error(&setup, MAIN.clone());
    assert_eq!(message, "error parsing REPO.bazel file for the main repo");
    assert!(
        events.iter().any(|e| e.contains(
            "`if` statements are not allowed in REPO.bazel files. You may use an `if` expression \
             for simple cases."
        )),
        "{:?}",
        events
    );
}

#[test]
fn repo_file_level_parse_error() {
    let setup = TestSetup::new(FakeRepos::default());
    let path = setup.scratch.file(&setup.ws("REPO.bazel"), "repo(\n");
    let (message, _events) = repo_file_error(&setup, MAIN.clone());
    assert_eq!(
        message,
        format!("error parsing REPO.bazel file at {}", path)
    );
}

#[test]
fn repo_file_level_ignore_directories_after_repo() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(
        &setup.ws("REPO.bazel"),
        "repo(features=['a'])\nignore_directories(['x', 'y/**'])\n",
    );
    let evaluator = setup.evaluator();
    let value = value_of(&evaluator, RepoFileKey::key(MAIN.clone()));
    assert_eq!(
        value.ignored_directories(),
        &["x".to_owned(), "y/**".to_owned()]
    );
}

#[test]
fn repo_file_level_repo_after_ignore_directories() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(
        &setup.ws("REPO.bazel"),
        "ignore_directories(['x'])\nrepo(features=['a'])\n",
    );
    let (message, events) = repo_file_error(&setup, MAIN.clone());
    assert_eq!(
        message,
        "error evaluating REPO.bazel file for the main repo"
    );
    assert!(
        events.iter().any(
            |e| e.contains("if repo() is called, it must be called before any other functions")
        ),
        "{:?}",
        events
    );
}

#[test]
fn repo_file_level_external_repo_display_name() {
    let scratch_dir = crate::test_util::Scratch::new();
    let repo_dir = scratch_dir.dir("foo_repo");
    scratch_dir.file("foo_repo/REPO.bazel", "repo()\n");
    let mut repos = FakeRepos::default();
    repos.dirs.insert("foo+".to_owned(), repo_dir);
    let setup = TestSetup::new(repos);
    let (message, events) = repo_file_error(&setup, RepositoryName::create_unvalidated("foo+"));
    assert_eq!(message, "error evaluating REPO.bazel file for @@foo+");
    assert!(
        events
            .iter()
            .any(|e| e.contains("at least one argument must be given to the 'repo' function")),
        "{:?}",
        events
    );
}

// Not a Java test: REPO_PACKAGE_ARGS converts the repo() arguments with PackageArgs.processParam.
#[test]
fn repo_package_args_bad_argument() {
    let setup = TestSetup::new(FakeRepos::default());
    setup
        .scratch
        .file(&setup.ws("REPO.bazel"), "repo(default_testonly='yes')\n");
    let evaluator = setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let key = RepoPackageArgsKey::key(MAIN.clone());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        events.clone(),
    );
    let error = result
        .get_error(&SkyKey::new(key))
        .expect("REPO_PACKAGE_ARGS should fail");
    let e = error
        .exception_as::<crate::repo_file::BadPackageArgsException>()
        .expect("a BadPackageArgsException");
    assert_eq!(
        e.get_message(),
        "error evaluating REPO.bazel file for the main repo"
    );
    assert!(
        events.get_events().iter().any(|e| e
            .get_message()
            .contains("repo() argument 'default_testonly'")),
        "{:?}",
        events.get_events()
    );
}
