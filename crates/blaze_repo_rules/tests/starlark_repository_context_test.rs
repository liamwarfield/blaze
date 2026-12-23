//! Tests for `repository_ctx`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java.
//! The Java tests build a `StarlarkRepositoryContext` over a mocked Skyframe `Environment` and
//! call its methods directly. Here a real repository rule runs in a scratch workspace
//! (`common::Scratch`) and calls them from its implementation (see `fetch_rule`).

mod common;

use blaze_starlark::StarlarkSemantics;
use common::Scratch;
use common::run;
use indexmap::IndexMap;

use std::path::{Path, PathBuf};

/// The directory around the scratch workspace. Java's absolute paths outside the workspace and
/// the repository (`/bin`, `/path/sbin`, `/abcde/b`, `/some/inner`, `/my/folder`) are made under
/// it (PORT: Java's tests use an in-memory file system rooted at `/`).
fn scratch_root(s: &Scratch) -> PathBuf {
    s.workspace.parent().unwrap().to_path_buf()
}

/// Java's `setUpRepo` environment: repo and client environment `FOO=BAR`.
fn java_env() -> Vec<(&'static str, String)> {
    vec![("FOO", "BAR".to_string())]
}

/// The directory of the repository `name` of `my_rule` (Java's `outputDirectory`).
fn repo_dir(s: &Scratch, name: &str) -> PathBuf {
    s.output_base
        .join("external")
        .join(format!("+my_rule+{name}"))
}

/// Fetches the repository `name` of a rule `my_rule` whose implementation runs `body` (Starlark
/// lines, indented by two spaces), with the given repo and client environment and semantics;
/// returns the repository's directory or the fetch's error text.
///
/// PORT: Java builds a `StarlarkRepositoryContext` over a mocked Skyframe environment and calls
/// its methods from Java. Here a real repository rule calls them, and what Java asserts is
/// written into files of the repository (or, for an expected failure, found in the fetch's
/// error text); a failing call ends the rule, so a test that expects several failures runs one
/// fetch per failure. The listener mock is `Scratch::events`.
fn fetch_rule(
    s: &Scratch,
    name: &str,
    body: &str,
    env: &[(&str, String)],
    semantics: StarlarkSemantics,
) -> Result<PathBuf, String> {
    s.file(
        "MODULE.bazel",
        &format!("my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\nmy_rule(name = '{name}')\n"),
    );
    s.file("BUILD", "");
    // Java's `setUp` writes `/wsRoot/WORKSPACE`; `delete` finds the workspace root through it
    // (`PathPackageLocator.getWorkspaceFile`).
    s.file("WORKSPACE", "");
    s.file(
        "rule.bzl",
        &format!("def _impl(rctx):\n{body}\nmy_rule = repository_rule(implementation = _impl)\n"),
    );
    let env: IndexMap<String, String> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let ev = s.evaluator_with_semantics(&[], Default::default(), env, semantics);
    s.fetch(&ev, &format!("+my_rule+{name}"))
}

/// `fetch_rule` that must succeed.
fn fetch_ok(s: &Scratch, name: &str, body: &str, env: &[(&str, String)]) -> PathBuf {
    fetch_rule(s, name, body, env, StarlarkSemantics::default())
        .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()))
}

/// `fetch_rule` that must fail with the message `expected`, for a Java test that compares the
/// message of an `EvalException` cause (`Starlark.errorf`) with `isEqualTo`.
///
/// PORT: Java's repository directory is `/outputDir`; the expected texts have this test's
/// repository directory in its place (and that directory's parent where Java's is `/`), here and
/// in the helpers below. Java calls the context method directly; a fetch reports a Starlark error
/// by the `EvalException`'s own message, so the whole error is compared.
fn fetch_fails_with(s: &Scratch, name: &str, body: &str, expected: &str) {
    match fetch_rule(s, name, body, &java_env(), StarlarkSemantics::default()) {
        Ok(_) => panic!("expected the failure {expected:?}"),
        Err(e) => assert_eq!(e, expected),
    }
}

/// `fetch_rule` that must fail with an `IOException` cause whose message is `expected`, for a
/// Java test that says `hasCauseThat().hasMessageThat().isEqualTo(...)` of such a cause.
///
/// PORT: the fetch's error is the `RepositoryFunctionException`'s message, which for an
/// `IOException` cause is that cause's `toString()` (the `Throwable(Throwable)` constructor). The
/// class name `java.io.IOException: ` is required (it stands for the cause's class, which Java's
/// test does not assert); the text after it is the cause's message.
fn fetch_fails_with_io_cause(s: &Scratch, name: &str, body: &str, expected: &str) {
    match fetch_rule(s, name, body, &java_env(), StarlarkSemantics::default()) {
        Ok(_) => panic!("expected the failure {expected:?}"),
        Err(e) => {
            let cause_message = e
                .strip_prefix("java.io.IOException: ")
                .unwrap_or_else(|| panic!("expected an IOException cause, got:\n{e}"));
            assert_eq!(cause_message, expected);
        }
    }
}

/// `fetch_rule` that must fail with a message that starts with `prefix` (Java: the
/// `EvalException`'s message, `startsWith`).
fn fetch_fails_starting_with(s: &Scratch, name: &str, body: &str, prefix: &str) {
    match fetch_rule(s, name, body, &java_env(), StarlarkSemantics::default()) {
        Ok(_) => panic!("expected a failure starting with {prefix:?}"),
        Err(e) => assert!(
            e.starts_with(prefix),
            "expected {prefix:?} at the start of:\n{e}"
        ),
    }
}

fn write_executable(path: &Path, executable: bool) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn write_file(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:246 StarlarkRepositoryContextTest.testWhich
#[test]
fn test_which() {
    run(|| {
        let s = Scratch::new();
        let root = scratch_root(&s);
        // PORT: Java's PATH `/bin:/path/sbin:.` with `/bin` and `/path` under the scratch root.
        let path = format!(
            "{}:{}:.",
            root.join("bin").display(),
            root.join("path/sbin").display()
        );
        write_executable(&root.join("bin/true"), true);
        write_executable(&root.join("path/sbin/true"), true);
        write_executable(&root.join("path/sbin/false"), true);
        write_executable(&root.join("path/bin/undef"), true);
        write_executable(&root.join("path/bin/def"), true);
        write_executable(&root.join("bin/undef"), false);

        let dir = fetch_ok(
            &s,
            "test",
            "  r = [rctx.which(p) for p in ['anything', 'def', 'undef', 'true', 'false']]\n\
             \x20 rctx.file('which.txt', repr([str(p) if p != None else None for p in r]))",
            &[("PATH", path)],
        );

        assert_eq!(
            s.read(&dir.join("which.txt")),
            format!(
                "[None, None, None, \"{}\", \"{}\"]",
                root.join("bin/true").display(),
                root.join("path/sbin/false").display()
            )
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:269 StarlarkRepositoryContextTest.testFile
#[test]
fn test_file() {
    let create_files = "  rctx.file(rctx.path('foobar'), '', True, True)\n\
                        \x20 rctx.file(rctx.path('foo/bar'), 'foobar', True, True)\n\
                        \x20 rctx.file(rctx.path('bar/foo/bar'), '', True, True)\n";
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(&s, "test", create_files, &java_env());
        for (rel, content) in [("foobar", ""), ("foo/bar", "foobar"), ("bar/foo/bar", "")] {
            assert!(dir.join(rel).exists(), "{rel}");
            assert_eq!(s.read(&dir.join(rel)), content, "{rel}");
        }
    });
    // PORT: the repository directory is `<output base>/external/+my_rule+test`, so Java's
    // `/somepath` (outside `/outputDir`) is `<output base>/external/somepath` and
    // `/outputDir_1` is that directory with `_1`.
    run(|| {
        let s = Scratch::new();
        fetch_fails_with(
            &s,
            "test",
            &format!("{create_files}  rctx.file(rctx.path('/absolute'), '', True, True)"),
            "Cannot write outside of the repository directory for path /absolute",
        );
    });
    for relative in ["../somepath", "foo/../../somepath"] {
        run(|| {
            let s = Scratch::new();
            let expected = format!(
                "Cannot write outside of the repository directory for path {}",
                s.output_base.join("external/somepath").display()
            );
            fetch_fails_with(
                &s,
                "test",
                &format!("{create_files}  rctx.file(rctx.path('{relative}'), '', True, True)"),
                &expected,
            );
        });
    }
    run(|| {
        let s = Scratch::new();
        let expected = format!(
            "Cannot write outside of the repository directory for path {}_1",
            repo_dir(&s, "test").display()
        );
        fetch_fails_with(
            &s,
            "test",
            &format!("{create_files}  rctx.file(str(rctx.path('')) + '_1', '', True, True)"),
            &expected,
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:323 StarlarkRepositoryContextTest.testDelete
#[test]
fn test_delete() {
    run(|| {
        let s = Scratch::new();
        let root = scratch_root(&s);
        write_file(&root.join("abcde/b"), "123");
        std::fs::create_dir_all(root.join("some/inner/deeper")).unwrap();
        write_file(&root.join("some/inner/deeper.txt"), "");
        write_file(&root.join("some/inner/deeper/1.txt"), "");

        let dir = fetch_ok(
            &s,
            "testDelete",
            &format!(
                "  bar_path = rctx.path(str(rctx.path('')) + '/foo/bar')\n\
                 \x20 rctx.file(bar_path, 'content', True, True)\n\
                 \x20 r = [rctx.delete(bar_path)]\n\
                 \x20 r.append(rctx.delete(bar_path))\n\
                 \x20 r.append(rctx.delete(rctx.path('{}')))\n\
                 \x20 r.append(rctx.delete('{}'))\n\
                 \x20 rctx.file('delete.txt', repr(r))",
                root.join("abcde/b").display(),
                root.join("some/inner").display()
            ),
            &java_env(),
        );

        assert_eq!(s.read(&dir.join("delete.txt")), "[True, False, True, True]");
    });
    run(|| {
        let s = Scratch::new();
        fetch_fails_starting_with(
            &s,
            "testDelete",
            &format!(
                "  rctx.delete('{}')",
                s.workspace.join("under_workspace").display()
            ),
            "delete() can only be applied to external paths",
        );
    });
    // PORT: Java's `IgnoredSubdirectories.of({"under_workspace"})` reaches the context from the
    // main repository's `.bazelignore` here.
    run(|| {
        let s = Scratch::new();
        s.file("under_workspace", "123");
        s.file(".bazelignore", "under_workspace\n");
        let dir = fetch_ok(
            &s,
            "test",
            &format!(
                "  rctx.file('delete.txt', repr(rctx.delete('{}')))",
                s.workspace.join("under_workspace").display()
            ),
            &java_env(),
        );
        assert_eq!(s.read(&dir.join("delete.txt")), "True");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:364 StarlarkRepositoryContextTest.testRead
#[test]
fn test_read() {
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(
            &s,
            "test",
            "  rctx.file(rctx.path('foo/bar'), 'foobar', True, True)\n\
             \x20 rctx.file('read.txt', repr(rctx.read(rctx.path('foo/bar'), watch = 'auto')))",
            &java_env(),
        );
        assert_eq!(s.read(&dir.join("read.txt")), "\"foobar\"");
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:622 StarlarkRepositoryContextTest.testDirectoryListing
#[test]
fn test_directory_listing() {
    run(|| {
        let s = Scratch::new();
        let folder = scratch_root(&s).join("my/folder");
        for name in ["a", "b", "c"] {
            write_file(&folder.join(name), "");
        }
        let dir = fetch_ok(
            &s,
            "test",
            &format!(
                "  r = rctx.path('{}').readdir(watch = 'no')\n\
                 \x20 rctx.file('readdir.txt', repr(sorted([str(p) for p in r])))",
                folder.display()
            ),
            &java_env(),
        );
        // `containsExactly`: any order.
        assert_eq!(
            s.read(&dir.join("readdir.txt")),
            format!("[\"{0}/a\", \"{0}/b\", \"{0}/c\"]", folder.display())
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:635 StarlarkRepositoryContextTest.testWorkspaceRoot
#[test]
fn test_workspace_root() {
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(
            &s,
            "test",
            "  rctx.file('root.txt', str(rctx.workspace_root))",
            &java_env(),
        );
        assert_eq!(
            s.read(&dir.join("root.txt")),
            s.workspace.display().to_string()
        );
    })
}

/// Java: `context.getAttr().getFieldNames()` contains "foo" and `getValue("foo")` is "bar" for a
/// repo `test` of a rule with the string attribute `foo`, instantiated with `foo = "bar"`.
/// Here the rule's implementation reads `dir(rctx.attr)` and `rctx.attr.foo`.
// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:231 StarlarkRepositoryContextTest.testAttr
#[test]
fn test_attr() {
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\n\
             my_rule(name = 'test', foo = 'bar')\n",
        );
        s.file("BUILD", "");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n\
             \x20 rctx.file('BUILD', '')\n\
             \x20 rctx.file('attr.txt', repr(['foo' in dir(rctx.attr), rctx.attr.foo]))\n\
             my_rule = repository_rule(implementation = _impl, attrs = {'foo': attr.string()})\n",
        );
        let ev = s.evaluator(&[]);
        let dir = s
            .fetch(&ev, "+my_rule+test")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(s.read(&dir.join("attr.txt")), "[True, \"bar\"]");
    })
}

/// Java's `ONE_LINE_PATCH`, as a Starlark string literal's contents (`\n` escaped).
const ONE_LINE_PATCH: &str = "@@ -1,1 +1,2 @@\\n line one\\n+line two\\n";

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:373 StarlarkRepositoryContextTest.testPatch
#[test]
fn test_patch() {
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(
            &s,
            "test",
            &format!(
                "  foo = rctx.path('foo')\n\
                 \x20 rctx.file(foo, 'line one\\n', False, True)\n\
                 \x20 patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(rctx.path('my.patch'), '--- foo\\n+++ foo\\n' + '{ONE_LINE_PATCH}', False, True)\n\
                 \x20 rctx.patch(patch_file, 0, directory = '', watch_patch = 'auto')"
            ),
            &java_env(),
        );
        assert_eq!(s.read(&dir.join("foo")), "line one\nline two\n");
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:385 StarlarkRepositoryContextTest.testPatchInDirectory
#[test]
fn test_patch_in_directory() {
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(
            &s,
            "test",
            &format!(
                "  foo = rctx.path('sub/foo')\n\
                 \x20 rctx.file(foo, 'line one\\n', False, True)\n\
                 \x20 patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(patch_file, '--- a/foo\\n+++ b/foo\\n' + '{ONE_LINE_PATCH}', False, True)\n\
                 \x20 rctx.patch(patch_file, 1, directory = 'sub', watch_patch = 'auto')"
            ),
            &java_env(),
        );
        assert_eq!(s.read(&dir.join("sub/foo")), "line one\nline two\n");
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:396 StarlarkRepositoryContextTest.testPatchInDirectoryOutsideOfExternalRepository
#[test]
fn test_patch_in_directory_outside_of_external_repository() {
    run(|| {
        let s = Scratch::new();
        fetch_fails_with(
            &s,
            "test",
            &format!(
                "  patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(patch_file, '--- foo\\n+++ foo\\n' + '{ONE_LINE_PATCH}', False, True)\n\
                 \x20 rctx.patch(patch_file, 0, directory = '/other_root', watch_patch = 'auto')"
            ),
            "Cannot write outside of the repository directory for path /other_root",
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:412 StarlarkRepositoryContextTest.testCannotFindFileToPatch
#[test]
fn test_cannot_find_file_to_patch() {
    run(|| {
        let s = Scratch::new();
        // PORT: Java's `/outputDir` is the repository's directory.
        let expected = format!(
            "Error applying patch {}/my.patch: Cannot find file to patch (near line 1), old file \
             name (foo) doesn't exist, new file name (foo) doesn't exist.",
            repo_dir(&s, "test").display()
        );
        fetch_fails_with(
            &s,
            "test",
            &format!(
                "  patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(rctx.path('my.patch'), '--- foo\\n+++ foo\\n' + '{ONE_LINE_PATCH}', False, True)\n\
                 \x20 rctx.patch(patch_file, 0, directory = '', watch_patch = 'auto')"
            ),
            &expected,
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:431 StarlarkRepositoryContextTest.testPatchOutsideOfExternalRepository
#[test]
fn test_patch_outside_of_external_repository() {
    run(|| {
        let s = Scratch::new();
        // PORT: Java's `/outputDir` is the repository's directory.
        let repo = repo_dir(&s, "test");
        let expected = format!(
            "Error applying patch {}/my.patch: Cannot patch file outside of external repository \
             ({}), file path = \"../other_root/foo\" at line 1",
            repo.display(),
            repo.display()
        );
        fetch_fails_with(
            &s,
            "test",
            &format!(
                "  patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(rctx.path('my.patch'), '--- ../other_root/foo\\n' + '+++ ../other_root/foo\\n' + '{ONE_LINE_PATCH}', False, True)\n\
                 \x20 rctx.patch(patch_file, 0, directory = '', watch_patch = 'auto')"
            ),
            &expected,
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:454 StarlarkRepositoryContextTest.testPatchErrorWasThrown
#[test]
fn test_patch_error_was_thrown() {
    run(|| {
        let s = Scratch::new();
        // PORT: Java's `/outputDir` is the repository's directory.
        let repo = repo_dir(&s, "test");
        let expected = format!(
            "Error applying patch {}/my.patch: in patch applied to {}/foo: could not apply patch \
             due to CONTENT_DOES_NOT_MATCH_TARGET, error applying change near line 1",
            repo.display(),
            repo.display()
        );
        let patch = "--- foo\\n+++ foo\\n@@ -1,6 +1,7 @@\\n line1\\n line2\\n line3\\n line4\\n\
                     +inserted\\n line5\\n line6\\n";
        fetch_fails_with(
            &s,
            "test",
            &format!(
                "  foo = rctx.path('foo')\n\
                 \x20 patch_file = rctx.path('my.patch')\n\
                 \x20 rctx.file(foo, 'line1\\nline2\\nWRONG\\nALSO WRONG\\nline5\\nline6\\n', False, True)\n\
                 \x20 rctx.file(rctx.path('my.patch'), '{patch}', False, True)\n\
                 \x20 rctx.patch(patch_file, 0, directory = '', watch_patch = 'auto')"
            ),
            &expected,
        );
    })
}

/// Recording stand-in for Java's `Mockito.mock(RepositoryRemoteExecutor.class)`.
#[derive(Default)]
struct RecordingRemoteExecutor {
    calls: std::sync::Mutex<Vec<String>>,
}

impl blaze_repo_rules::repository::remote_helpers::RepositoryRemoteExecutor
    for RecordingRemoteExecutor
{
    fn execute(
        &self,
        arguments: &[String],
        input_files: &std::collections::BTreeMap<blaze_vfs::PathFragment, blaze_vfs::Path>,
        execution_properties: &indexmap::IndexMap<String, String>,
        environment: &indexmap::IndexMap<String, String>,
        working_directory: Option<&str>,
        timeout: blaze_util::java_duration::JavaDuration,
    ) -> std::io::Result<blaze_repo_rules::repository::remote_helpers::ExecutionResult> {
        self.calls.lock().unwrap().push(format!(
            "{arguments:?} {:?} {execution_properties:?} {environment:?} {working_directory:?} {}s",
            input_files.keys().collect::<Vec<_>>(),
            timeout.to_seconds()
        ));
        Ok(
            blaze_repo_rules::repository::remote_helpers::ExecutionResult::new(
                0,
                b"test-stdout".to_vec(),
                b"test-stderr".to_vec(),
            ),
        )
    }
}

struct RecordingFactory(std::sync::Arc<RecordingRemoteExecutor>);

impl blaze_repo_rules::repository::remote_helpers::RepositoryRemoteHelpersFactory
    for RecordingFactory
{
    fn create_executor(
        &self,
    ) -> Option<
        std::sync::Arc<dyn blaze_repo_rules::repository::remote_helpers::RepositoryRemoteExecutor>,
    > {
        Some(self.0.clone())
    }

    fn create_repo_contents_cache(
        &self,
    ) -> Option<
        std::sync::Arc<dyn blaze_repo_rules::repository::remote_helpers::RemoteRepoContentsCache>,
    > {
        None
    }
}

/// Java: `context.execute(["/bin/cmd", "arg1"], timeout = 10, quiet = True)` in a remotable rule
/// with `exec_properties = {"OSFamily": "Linux"}` and `--experimental_repo_remote_exec` goes to
/// the remote executor with these arguments, no input files, the execution properties, an empty
/// environment, the working directory "" and 10 seconds, and returns its result. Here a real
/// repository rule runs, with a recording executor registered as the runtime's factory.
// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:488 StarlarkRepositoryContextTest.testRemoteExec
#[test]
fn test_remote_exec() {
    use blaze_repo_rules::repository::remote_helpers::{
        init_repository_remote_helpers_factory, reset_repository_remote_helpers_factory,
    };
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "configure = use_repo_rule('//:rule.bzl', 'configure')\n\
             configure(name = 'configure', exec_properties = {'OSFamily': 'Linux'})\n",
        );
        s.file("BUILD", "");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n\
             \x20 r = rctx.execute(['/bin/cmd', 'arg1'], timeout = 10, quiet = True)\n\
             \x20 rctx.file('BUILD', '')\n\
             \x20 rctx.file('result.txt', repr([r.return_code, r.stdout, r.stderr]))\n\
             configure = repository_rule(implementation = _impl, remotable = True)\n",
        );
        let executor = std::sync::Arc::new(RecordingRemoteExecutor::default());
        init_repository_remote_helpers_factory(std::sync::Arc::new(RecordingFactory(
            executor.clone(),
        )));
        let semantics = blaze_starlark::StarlarkSemantics {
            experimental_repo_remote_exec: true,
            ..blaze_starlark::StarlarkSemantics::default()
        };
        let ev =
            s.evaluator_with_semantics(&[], Default::default(), Scratch::default_env(), semantics);
        reset_repository_remote_helpers_factory();
        let dir = s
            .fetch(&ev, "+configure+configure")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(
            *executor.calls.lock().unwrap(),
            vec![
                "[\"/bin/cmd\", \"arg1\"] [] {\"OSFamily\": \"Linux\"} {} Some(\"\") 10s"
                    .to_string()
            ]
        );
        assert_eq!(
            s.read(&dir.join("result.txt")),
            "[0, \"test-stdout\", \"test-stderr\"]"
        );
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:546 StarlarkRepositoryContextTest.testRename
#[test]
fn test_rename() {
    let create_and_rename = "  rctx.file(rctx.path('foo'), 'foobar', True, True)\n\
                             \x20 rctx.rename(rctx.path('foo'), rctx.path('bar/baz'))\n";
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(&s, "test", create_and_rename, &java_env());
        assert!(dir.join("bar/baz").exists());
        assert_eq!(s.read(&dir.join("bar/baz")), "foobar");
    });
    run(|| {
        let s = Scratch::new();
        fetch_fails_with(
            &s,
            "test",
            &format!("{create_and_rename}  rctx.rename(rctx.path('/foo'), rctx.path('bar'))"),
            "Cannot write outside of the repository directory for path /foo",
        );
    });
    run(|| {
        let s = Scratch::new();
        fetch_fails_with(
            &s,
            "test",
            &format!("{create_and_rename}  rctx.rename(rctx.path('foo'), rctx.path('/bar'))"),
            "Cannot write outside of the repository directory for path /bar",
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:575 StarlarkRepositoryContextTest.testRenameConflict
#[test]
fn test_rename_conflict() {
    let create_files = "  rctx.file(rctx.path('foo'), 'fooooo', True, True)\n\
                        \x20 rctx.file(rctx.path('bar'), 'baaaar', True, True)\n\
                        \x20 rctx.file(rctx.path('baz.d/baz'), 'baaaaz', True, True)\n";
    // PORT: Java's `/outputDir` is the repository's directory.
    for target in ["bar", "baz.d"] {
        run(|| {
            let s = Scratch::new();
            let repo = repo_dir(&s, "test");
            let expected = format!(
                "Could not rename {}/foo to {}/{target}: already exists",
                repo.display(),
                repo.display()
            );
            fetch_fails_with_io_cause(
                &s,
                "test",
                &format!("{create_files}  rctx.rename(rctx.path('foo'), rctx.path('{target}'))"),
                &expected,
            );
        });
    }
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:603 StarlarkRepositoryContextTest.testSymlink
#[test]
fn test_symlink() {
    run(|| {
        let s = Scratch::new();
        let dir = fetch_ok(
            &s,
            "test",
            "  rctx.file(rctx.path('foo'), 'foobar', True, True)\n\
             \x20 rctx.symlink(rctx.path('foo'), rctx.path('bar'))\n\
             \x20 rctx.file('realpath.txt', repr(str(rctx.path('bar').realpath) == str(rctx.path('foo'))))",
            &java_env(),
        );
        assert!(dir.join("bar").exists());
        assert_eq!(s.read(&dir.join("bar")), "foobar");
        assert_eq!(s.read(&dir.join("realpath.txt")), "True");
    })
}

/// The recorded file inputs of the repository `name` (`FILE:` lines of its marker file).
///
/// PORT: Java reads `context.getRecordedInputs()`; here they are what the fetch wrote into
/// `<output base>/external/@<name>.marker` (`DigestWriter`).
fn recorded_file_inputs(s: &Scratch, name: &str) -> Vec<String> {
    let marker = s
        .output_base
        .join("external")
        .join(format!("@+my_rule+{name}.marker"));
    s.read(&marker)
        .lines()
        .filter(|line| line.starts_with("FILE:"))
        .map(str::to_string)
        .collect()
}

/// `getPath` and `readFile` of the label `//:foo` with `watch = "no"`, under the given value
/// of `--incompatible_no_implicit_watch_label`.
fn read_label_without_watch(s: &Scratch, incompatible_no_implicit_watch_label: bool) {
    s.file("foo", "");
    let semantics = StarlarkSemantics {
        incompatible_no_implicit_watch_label,
        ..StarlarkSemantics::default()
    };
    // PORT: Java calls the implementation directly; a fetch also needs the rule to create its
    // directory (RepositoryFetchFunction.java:727), hence the `rctx.file`, which records no input.
    fetch_rule(
        s,
        "test",
        "  unused_path = rctx.path(Label('//:foo'))\n\
         \x20 unused_read = rctx.read(Label('//:foo'), watch = 'no')\n\
         \x20 rctx.file('BUILD', '')",
        &java_env(),
        semantics,
    )
    .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:641 StarlarkRepositoryContextTest.testNoIncompatibleNoImplicitWatchLabel
#[test]
fn test_no_incompatible_no_implicit_watch_label() {
    run(|| {
        let s = Scratch::new();
        read_label_without_watch(&s, false);
        assert!(!recorded_file_inputs(&s, "test").is_empty());
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:657 StarlarkRepositoryContextTest.testIncompatibleNoImplicitWatchLabel
#[test]
fn test_incompatible_no_implicit_watch_label() {
    run(|| {
        let s = Scratch::new();
        read_label_without_watch(&s, true);
        assert_eq!(recorded_file_inputs(&s, "test"), Vec::<String>::new());
    })
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java:673 StarlarkRepositoryContextTest.testRecordedFileInputIsLockedInOnFirstAccess
#[test]
fn test_recorded_file_input_is_locked_in_on_first_access() {
    run(|| {
        let s = Scratch::new();
        s.file("foo", "original\n");
        let foo = s.workspace.join("foo");
        // PORT: Java mocks a file value without fast digests and overwrites the file between the
        // reads from the test; here the rule itself changes the file with `rctx.execute`, the
        // case the Java comment describes (#29114), on the real file system.
        let dir = fetch_ok(
            &s,
            "test",
            &format!(
                "  r = [rctx.read(Label('//:foo'), watch = 'yes')]\n\
                 \x20 rctx.execute(['/bin/sh', '-c', 'printf \"modified\\\\n\" > {}'])\n\
                 \x20 r.append(rctx.read(Label('//:foo'), watch = 'yes'))\n\
                 \x20 r.append(rctx.read(Label('//:foo'), watch = 'yes'))\n\
                 \x20 rctx.file('read.txt', repr(r))",
                foo.display()
            ),
            &java_env(),
        );
        assert_eq!(
            s.read(&dir.join("read.txt")),
            "[\"original\\n\", \"modified\\n\", \"modified\\n\"]"
        );

        // A single warning is emitted for the change.
        // PORT: the repository is `@@+my_rule+test` (Java's is `@@test`).
        let warning = "Warning: file info or contents of @@//foo changed during the evaluation of \
                       repository @@+my_rule+test, which will cause it to be re-evaluated the \
                       next time Bazel is run. Report this issue to its maintainers.";
        assert_eq!(
            s.events().iter().filter(|e| *e == warning).count(),
            1,
            "{:?}",
            s.events()
        );
        // The recorded digest is that of the file as it was before the fetch modified it:
        // SHA-256 of "original\n" (Java: `fooPath.getDigest()` before the change).
        assert_eq!(
            recorded_file_inputs(&s, "test"),
            vec![
                "FILE:@@//foo 25718360e05d3c2d0963d1381e9dd4dae5fca789244ee4b9f861adcc0cc96218"
                    .to_string()
            ]
        );
    })
}
