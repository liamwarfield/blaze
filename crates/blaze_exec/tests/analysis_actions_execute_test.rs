//! Execution parts of the `analysis/actions` JUnit tests: `FileWriteActionTest` (via
//! `FileWriteActionTestCase`), `AbstractFileWriteActionTest`, `TemplateExpansionActionTest`,
//! `SymlinkActionTest` and `SpawnActionTest`, plus execution of the other `blaze_actions` action
//! classes (`UnresolvedSymlinkAction`, `SolibSymlinkAction`, `RunfilesTreeAction`,
//! `BazelWorkspaceStatusAction`, `ParameterFileWriteAction`).
//!
//! The analysis-only parts of these Java tests are ported in `blaze_actions/tests`.

#![allow(clippy::result_large_err)]

mod analysis_actions_common;

use analysis_actions_common::{TestDirs, null_action_owner, read, write};
use blaze_actions::Action;
use blaze_exec::actions::{ExecutableAction, as_executable};

fn execute(
    ctx: &analysis_actions_common::TestContext,
    action: &dyn Action,
) -> Result<blaze_exec::actions::ActionResult, blaze_exec::actions::ActionExecutionException> {
    let executable: &dyn ExecutableAction =
        as_executable(action).expect("action class has a registered ExecutableAction");
    executable.execute(ctx)
}

/// `FileWriteActionTest` / `FileWriteActionTestCase` (execution parts).
mod file_write_action_test {
    use super::*;
    use blaze_actions::analysis::actions::file_write_action::{Compression, FileWriteAction};

    // Java: FileWriteActionTest.createAction
    fn create_action(
        output_artifact: blaze_actions::Artifact,
        data: &str,
        make_executable: bool,
    ) -> FileWriteAction {
        FileWriteAction::create(
            null_action_owner(),
            output_artifact,
            data,
            make_executable,
            Compression::DISALLOW,
        )
    }

    // Java: FileWriteActionTestCase.checkCanWriteNonExecutableFile
    #[test]
    fn test_can_write_non_executable_file() {
        let dirs = TestDirs::new();
        let output_artifact = dirs.bin_artifact("destination.txt");
        let output = output_artifact.get_path();
        output
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action = create_action(output_artifact, "Hello World", false);
        let ctx = dirs.context();
        let action_result = execute(&ctx, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
        assert_eq!(read(&output), b"Hello World");
        assert!(!output.is_executable().unwrap());
    }

    // Java: FileWriteActionTestCase.checkCanWriteExecutableFile
    #[test]
    fn test_can_write_executable_file() {
        let dirs = TestDirs::new();
        let output_artifact = dirs.bin_artifact("hello");
        let output = output_artifact.get_path();
        output
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action = create_action(output_artifact, "echo 'Hello World'", true);
        let ctx = dirs.context();
        let action_result = execute(&ctx, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
        assert_eq!(read(&output), b"echo 'Hello World'");
        assert!(output.is_executable().unwrap());
    }

    /// `FileWriteActionTest.testFileWriteActionWithLongStringAndCompression`, executed: the
    /// compressed action writes the original bytes.
    #[test]
    fn test_file_write_action_with_long_string_and_compression_executes() {
        let dirs = TestDirs::new();
        let output_artifact = dirs.bin_artifact("destination.txt");
        let output = output_artifact.get_path();
        output
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let contents: String = (0..100_000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        let action = FileWriteAction::create(
            null_action_owner(),
            output_artifact,
            contents.clone(),
            false,
            Compression::ALLOW,
        );
        assert!(action.is_compressed());
        let ctx = dirs.context();
        execute(&ctx, &action).unwrap();
        assert_eq!(read(&output), contents.as_bytes());
    }

    /// A write failure becomes `EnvironmentalExecException(e, FILE_WRITE_IO_EXCEPTION)` and then
    /// `ActionExecutionException.fromExecException`. The message is the cause's `toString()`: the
    /// output stream's open fails in `java.io.FileOutputStream` (DiskBackedFileSystem.java:102-103),
    /// whose `FileNotFoundException` reads "<path> (No such file or directory)" (JDK
    /// FileOutputStream.open0). Before (io-error row, 2026-12-13): "java.io.IOException: ...".
    #[test]
    fn write_failure_is_file_write_io_exception() {
        let dirs = TestDirs::new();
        // The parent directory is missing, so opening the output fails.
        let output_artifact = dirs.bin_artifact("missing/destination.txt");
        let action = create_action(output_artifact, "x", false);
        let ctx = dirs.context();
        let e = execute(&ctx, &action).unwrap_err();
        assert!(
            e.get_message()
                .starts_with("java.io.FileNotFoundException: ")
                && e.get_message()
                    .ends_with("/missing/destination.txt (No such file or directory)"),
            "{}",
            e.get_message()
        );
        let detail = e.get_failure_detail();
        assert_eq!(
            detail.message,
            format!("{} failed: {}", action.describe(), e.get_message())
        );
        assert!(matches!(
            detail.category,
            Some(blaze_protos::failure_details::failure_detail::Category::Execution(ref x))
                if x.code == blaze_protos::failure_details::execution::Code::FileWriteIoException as i32
        ));
    }
}

/// `AbstractFileWriteActionTest`. Java spies on the action and mocks `FileWriteActionContext`;
/// here the test action counts its `afterWrite` calls and a test context answers the write.
mod abstract_file_write_action_test {
    use std::any::{Any, TypeId};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use blaze_actions::actions::action::AbstractAction;
    use blaze_actions::analysis::actions::abstract_file_write_action::{
        self as afwa, AbstractFileWriteAction, DeterministicWriter, FileWriteExecutionContext,
        NewDeterministicWriterError,
    };
    use blaze_collect::{NestedSetBuilder, Order};
    use blaze_exec::actions::action_execution::ActionContextRef;
    use blaze_exec::actions::{
        ActionExecutionException, ActionResult, EnvironmentalExecException, ExecException,
        SpawnResult,
    };
    use blaze_exec::analysis::actions::abstract_file_write_action::execute_file_write_with_after_write;
    use blaze_exec::analysis::actions::file_write_action_context::FileWriteActionContext;
    use blaze_exec::exec::action_execution_context::ActionExecutionContext;
    use blaze_protos::failure_details::{self, FailureDetail};

    use super::*;

    /// `DeterministicWriter writer = ignored -> {}`.
    struct NoOpWriter;

    impl DeterministicWriter for NoOpWriter {
        fn write_to(&self, _out: &mut dyn std::io::Write) -> std::io::Result<()> {
            Ok(())
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/AbstractFileWriteActionTest.java:109 AbstractFileWriteActionTest.TestFileWriteAction
    struct TestFileWriteAction {
        base: AbstractAction,
        make_executable: bool,
        is_remotable: bool,
        after_write_calls: AtomicUsize,
    }

    impl TestFileWriteAction {
        fn new(output: blaze_actions::Artifact, executable: bool, is_remotable: bool) -> Self {
            TestFileWriteAction {
                base: afwa::new_abstract_file_write_action(
                    null_action_owner(),
                    NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                    output,
                ),
                make_executable: executable,
                is_remotable,
                after_write_calls: AtomicUsize::new(0),
            }
        }

        /// `action.execute(actionExecutionContext)` with the spied `afterWrite`.
        fn execute(
            &self,
            ctx: &dyn ActionExecutionContext,
        ) -> Result<ActionResult, ActionExecutionException> {
            execute_file_write_with_after_write(
                self,
                ctx,
                |_| Ok(Box::new(NoOpWriter) as Box<dyn DeterministicWriter>),
                |_| {
                    self.after_write_calls.fetch_add(1, Ordering::SeqCst);
                },
            )
        }
    }

    impl std::fmt::Debug for TestFileWriteAction {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("TestFileWriteAction")
        }
    }

    impl Action for TestFileWriteAction {
        fn java_class_name(&self) -> &'static str {
            "com.google.devtools.build.lib.analysis.actions.AbstractFileWriteActionTest$TestFileWriteAction"
        }

        fn abstract_action(&self) -> &AbstractAction {
            &self.base
        }

        fn as_any(&self) -> &dyn Any {
            self
        }

        fn get_mnemonic(&self) -> String {
            afwa::MNEMONIC.to_string()
        }

        // Java: AbstractFileWriteActionTest.java:139 TestFileWriteAction.computeKey (throws
        // UnsupportedOperationException; the tests never ask for the key)
        fn compute_key(
            &self,
            _action_key_context: &blaze_actions::actions::action_key_context::ActionKeyContext,
            _input_metadata_provider: Option<
                &dyn blaze_actions::actions::action::InputMetadataProvider,
            >,
            _fp: &mut blaze_util::Fingerprint,
        ) -> Result<(), blaze_actions::actions::action::ComputeKeyError> {
            panic!("UnsupportedOperationException")
        }
    }

    impl AbstractFileWriteAction for TestFileWriteAction {
        fn make_executable(&self) -> bool {
            self.make_executable
        }

        fn new_deterministic_writer(
            &self,
            _ctx: Option<&dyn FileWriteExecutionContext>,
        ) -> Result<Box<dyn DeterministicWriter + '_>, NewDeterministicWriterError> {
            Ok(Box::new(NoOpWriter))
        }

        fn is_remotable(&self) -> bool {
            self.is_remotable
        }
    }

    /// The mocked `FileWriteActionContext`: records the flags it was called with and answers
    /// with `result`.
    struct TestFileWriteContext {
        result: Result<Vec<SpawnResult>, ExecException>,
        calls: parking_lot::Mutex<Vec<(bool, bool)>>,
    }

    impl FileWriteActionContext for TestFileWriteContext {
        fn write_output_to_file_with_output(
            &self,
            _action: &dyn Action,
            _action_execution_context: &dyn ActionExecutionContext,
            _deterministic_writer: &dyn DeterministicWriter,
            make_executable: bool,
            is_remotable: bool,
            _output: &blaze_actions::Artifact,
        ) -> Result<Vec<SpawnResult>, ExecException> {
            self.calls.lock().push((make_executable, is_remotable));
            self.result.clone()
        }
    }

    // Java: AbstractFileWriteActionTest.createMockActionExecutionContext
    fn create_action_execution_context(
        dirs: &TestDirs,
        file_write_context: Arc<TestFileWriteContext>,
    ) -> analysis_actions_common::TestContext {
        let mut ctx = dirs.context();
        let context: Arc<dyn FileWriteActionContext> = file_write_context;
        ctx.register((
            TypeId::of::<Arc<dyn FileWriteActionContext>>(),
            Arc::new(context) as ActionContextRef,
        ));
        ctx
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/AbstractFileWriteActionTest.java:51 AbstractFileWriteActionTest.executeAction_successfulWrite_callsAfterWrite
    #[test]
    fn execute_action_successful_write_calls_after_write() {
        let dirs = TestDirs::new();
        let action = TestFileWriteAction::new(dirs.bin_artifact("dummy"), false, false);
        let success = blaze_exec::actions::spawn_result::SpawnResultBuilder::new()
            .set_runner_name("test")
            .set_status(blaze_exec::actions::spawn_result::Status::Success)
            .build();
        let file_write_context = Arc::new(TestFileWriteContext {
            result: Ok(vec![success.clone()]),
            calls: parking_lot::Mutex::new(Vec::new()),
        });
        let ctx = create_action_execution_context(&dirs, file_write_context.clone());

        let result = action.execute(&ctx).unwrap();

        // containsExactly(success): SpawnResult has no equality; the one result is that one.
        assert_eq!(result.spawn_results().len(), 1);
        assert_eq!(
            result.spawn_results()[0].get_runner_name(),
            success.get_runner_name()
        );
        assert_eq!(result.spawn_results()[0].status(), success.status());
        assert_eq!(*file_write_context.calls.lock(), vec![(false, false)]);
        assert_eq!(action.after_write_calls.load(Ordering::SeqCst), 1);
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/AbstractFileWriteActionTest.java:75 AbstractFileWriteActionTest.executeAction_failedWrite_doesNotCallAfterWrite
    #[test]
    fn execute_action_failed_write_does_not_call_after_write() {
        let dirs = TestDirs::new();
        let action = TestFileWriteAction::new(dirs.bin_artifact("dummy"), false, false);
        let failure_detail = FailureDetail {
            category: Some(failure_details::failure_detail::Category::Execution(
                failure_details::Execution {
                    code: failure_details::execution::Code::FileWriteIoException as i32,
                    ..Default::default()
                },
            )),
            ..Default::default()
        };
        let failure = ExecException::Environmental(EnvironmentalExecException::new(failure_detail));
        let file_write_context = Arc::new(TestFileWriteContext {
            result: Err(failure.clone()),
            calls: parking_lot::Mutex::new(Vec::new()),
        });
        let ctx = create_action_execution_context(&dirs, file_write_context.clone());

        let exception = action.execute(&ctx).unwrap_err();

        // Java: hasCauseThat().isSameInstanceAs(failure); the Rust exception keeps the cause's
        // message and failure detail, not the object.
        assert_eq!(
            exception.get_failure_detail(),
            &failure
                .get_failure_detail(&exception.get_failure_detail().message)
                .unwrap()
        );
        assert_eq!(*file_write_context.calls.lock(), vec![(false, false)]);
        assert_eq!(action.after_write_calls.load(Ordering::SeqCst), 0);
    }
}

/// `TemplateExpansionActionTest` (execution parts).
mod template_expansion_action_test {
    use super::*;
    use blaze_actions::analysis::actions::substitution::Substitution;
    use blaze_actions::analysis::actions::template::Template;
    use blaze_actions::analysis::actions::template_expansion_action::TemplateExpansionAction;

    const TEMPLATE: &str = "key=%key%\nvalue=%value%";
    const SPECIAL_CHARS: &str = "Š©±½_strøget";

    struct Fixture {
        dirs: TestDirs,
        input_artifact: blaze_actions::Artifact,
        output_artifact: blaze_actions::Artifact,
        substitutions: Vec<Substitution>,
    }

    // Java: TemplateExpansionActionTest.createDirectoriesAndTools / createArtifacts
    fn fixture(template: &str) -> Fixture {
        let dirs = TestDirs::new();
        // scratch.overwriteFile appends a newline.
        let input_artifact = dirs.source_artifact("input.txt");
        write(&input_artifact.get_path(), &format!("{template}\n"));
        let output_artifact = dirs.bin_artifact("destination.txt");
        output_artifact
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        Fixture {
            dirs,
            input_artifact,
            output_artifact,
            substitutions: vec![
                Substitution::of("%key%", "foo"),
                Substitution::of("%value%", "bar"),
            ],
        }
    }

    #[test]
    fn test_expansion() {
        let f = fixture(TEMPLATE);
        let action = TemplateExpansionAction::new(
            null_action_owner(),
            f.output_artifact.clone(),
            Template::for_string(TEMPLATE),
            f.substitutions.clone(),
            false,
        );
        let ctx = f.dirs.context();
        execute(&ctx, &action).unwrap();
        assert_eq!(read(&f.output_artifact.get_path()), b"key=foo\nvalue=bar");
    }

    // Java: TemplateExpansionActionTest.executeTemplateExpansion
    fn execute_template_expansion(f: &Fixture, expected: &str, substitutions: Vec<Substitution>) {
        let action = TemplateExpansionAction::for_template_artifact(
            null_action_owner(),
            f.input_artifact.clone(),
            f.output_artifact.clone(),
            substitutions,
            false,
        );
        let ctx = f.dirs.context();
        execute(&ctx, &action).unwrap();
        let actual = String::from_utf8(read(&f.output_artifact.get_path())).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn test_artifact_template_expansion() {
        let f = fixture(TEMPLATE);
        // The trailing "" is needed because scratch.overwriteFile implicitly appends "\n".
        execute_template_expansion(&f, "key=foo\nvalue=bar\n", f.substitutions.clone());
    }

    #[test]
    fn test_with_special_characters() {
        // We have to overwrite the artifacts since we need our template in "inputs"
        let f = fixture(&format!("{SPECIAL_CHARS}%key%"));
        // scratch.overwriteFile appends a newline, so we need an additional \n here
        let expected = format!("{SPECIAL_CHARS}{SPECIAL_CHARS}\n");
        execute_template_expansion(
            &f,
            &expected,
            vec![Substitution::of(
                "%key%",
                &*blaze_util::string_encoding::unicode_to_internal(SPECIAL_CHARS),
            )],
        );
    }

    /// The template artifact is read as ISO-8859-1 (`ArtifactTemplate.getContent`) and the
    /// expansion written with `getBytes(ISO_8859_1)` (`LocalTemplateExpansionStrategy`), so its
    /// bytes, UTF-8 or not, reach the output unchanged; an internal substitution value is written
    /// as its bytes.
    // Java: com/google/devtools/build/lib/analysis/actions/Template.java:107 ArtifactTemplate.getContent
    // Java: com/google/devtools/build/lib/analysis/actions/LocalTemplateExpansionStrategy.java:51 LocalTemplateExpansionStrategy.expandTemplate
    #[test]
    fn artifact_template_bytes_are_copied_unchanged() {
        let f = fixture(TEMPLATE);
        std::fs::write(
            f.input_artifact.get_path().get_path_string(),
            b"\xc3\xa9 \xe9 \xff \xf0\x9f\x90\xb7 %key%\n",
        )
        .unwrap();
        let action = TemplateExpansionAction::for_template_artifact(
            null_action_owner(),
            f.input_artifact.clone(),
            f.output_artifact.clone(),
            vec![Substitution::of(
                "%key%",
                &*blaze_util::string_encoding::latin1_decode(b"\xc3\xbc\xfe"),
            )],
            false,
        );
        let ctx = f.dirs.context();
        execute(&ctx, &action).unwrap();
        assert_eq!(
            read(&f.output_artifact.get_path()),
            b"\xc3\xa9 \xe9 \xff \xf0\x9f\x90\xb7 \xc3\xbc\xfe\n"
        );
    }

    /// `String.getBytes(ISO_8859_1)` replaces a char above U+00FF (a substitution that is not an
    /// internal string, like the Unicode literal `SPECIAL_CHARS` without `unicodeToInternal`)
    /// with '?'.
    // Java: com/google/devtools/build/lib/analysis/actions/LocalTemplateExpansionStrategy.java:51 LocalTemplateExpansionStrategy.expandTemplate
    #[test]
    fn char_above_latin1_is_written_as_question_mark() {
        let f = fixture("%key%");
        let action = TemplateExpansionAction::for_template_artifact(
            null_action_owner(),
            f.input_artifact.clone(),
            f.output_artifact.clone(),
            vec![Substitution::of("%key%", SPECIAL_CHARS)],
            false,
        );
        let ctx = f.dirs.context();
        execute(&ctx, &action).unwrap();
        // Š (U+0160) -> '?'; ©, ±, ½, ø are Latin-1 chars and become one byte each.
        assert_eq!(
            read(&f.output_artifact.get_path()),
            b"?\xa9\xb1\xbd_str\xf8get\n"
        );
    }

    /// A missing template artifact fails with `EnvironmentalExecException(e,
    /// LOCAL_TEMPLATE_EXPANSION_FAILURE)`, whose message is `"" + ": " + e.getMessage()`.
    #[test]
    fn missing_template_is_local_template_expansion_failure() {
        let f = fixture(TEMPLATE);
        std::fs::remove_file(f.input_artifact.get_path().get_path_string()).unwrap();
        let action = TemplateExpansionAction::for_template_artifact(
            null_action_owner(),
            f.input_artifact.clone(),
            f.output_artifact.clone(),
            f.substitutions.clone(),
            false,
        );
        let ctx = f.dirs.context();
        let e = execute(&ctx, &action).unwrap_err();
        assert!(
            e.get_message().starts_with(&format!(
                ": failed to load template file '{}' due to I/O error: ",
                f.input_artifact.get_path().get_path_string()
            )),
            "{}",
            e.get_message()
        );
    }
}

/// `SymlinkActionTest` (execution parts).
mod symlink_action_test {
    use super::*;
    use blaze_actions::SpecialArtifactType;
    use blaze_actions::analysis::actions::symlink_action::SymlinkAction;
    use blaze_vfs::PathFragment;

    // Java: SymlinkActionTest.runSymlinkAction + execute
    fn run_symlink_action(dirs: &TestDirs, action: SymlinkAction) {
        assert_eq!(
            action.get_progress_message(None).as_deref(),
            Some("Test symlink action")
        );
        let ctx = dirs.context();
        for input in action.get_inputs().to_list().iter() {
            ctx.metadata.put_for_testing(input);
        }
        let action_result = execute(&ctx, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
    }

    fn symlink_to_source(directory: bool, use_exec_root_for_source: bool) {
        let dirs = TestDirs::new();
        let input_artifact = dirs.source_artifact("input");
        let output_artifact = dirs.bin_artifact("output");

        let input_path = dirs.exec_root.get_relative_str("input");
        if directory {
            input_path.create_directory_and_parents().unwrap();
        } else {
            write(&input_path, "");
        }
        input_artifact
            .get_path()
            .create_symbolic_link(&input_path)
            .unwrap();
        output_artifact
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();

        let action = SymlinkAction::to_artifact_with_exec_root(
            null_action_owner(),
            input_artifact.clone(),
            output_artifact.clone(),
            Some("Test symlink action".to_string()),
            use_exec_root_for_source,
        );
        assert_eq!(
            action.get_inputs().to_list().as_slice(),
            std::slice::from_ref(&input_artifact)
        );
        assert_eq!(action.get_outputs(), vec![output_artifact.clone()]);
        run_symlink_action(&dirs, action);

        let expected_target = if use_exec_root_for_source {
            dirs.exec_root
                .get_relative(input_artifact.get_exec_path())
                .as_fragment()
                .clone()
        } else {
            input_artifact.get_path().as_fragment().clone()
        };
        assert!(output_artifact.get_path().is_symbolic_link());
        assert_eq!(
            output_artifact.get_path().read_symbolic_link().unwrap(),
            expected_target
        );
        // PORT: the SymlinkTargetType verification (verify(fs).createSymbolicLink(..., FILE)) is
        // Windows-only behaviour and not observable on Linux.
    }

    #[test]
    fn test_symlink_to_source_file_use_exec_root_for_source_false() {
        symlink_to_source(false, false);
    }

    #[test]
    fn test_symlink_to_source_file_use_exec_root_for_source_true() {
        symlink_to_source(false, true);
    }

    #[test]
    fn test_symlink_to_source_directory_use_exec_root_for_source_false() {
        symlink_to_source(true, false);
    }

    #[test]
    fn test_symlink_to_source_directory_use_exec_root_for_source_true() {
        symlink_to_source(true, true);
    }

    #[test]
    fn test_symlink_to_output_file() {
        let dirs = TestDirs::new();
        let input_artifact = dirs.bin_artifact("input");
        let output_artifact = dirs.bin_artifact("output");
        write(&input_artifact.get_path(), "hello world");

        let action = SymlinkAction::to_artifact(
            null_action_owner(),
            input_artifact.clone(),
            output_artifact.clone(),
            Some("Test symlink action".to_string()),
        );
        run_symlink_action(&dirs, action);

        assert!(output_artifact.get_path().is_symbolic_link());
        assert_eq!(
            &output_artifact.get_path().read_symbolic_link().unwrap(),
            input_artifact.get_path().as_fragment()
        );
    }

    #[test]
    fn test_symlink_to_output_tree() {
        let dirs = TestDirs::new();
        let input_artifact = dirs.special_artifact("input", SpecialArtifactType::TREE);
        let output_artifact = dirs.special_artifact("output", SpecialArtifactType::TREE);
        input_artifact
            .get_path()
            .create_directory_and_parents()
            .unwrap();
        // The output directory created prior to execution is deleted by the action.
        output_artifact
            .get_path()
            .create_directory_and_parents()
            .unwrap();

        let action = SymlinkAction::to_artifact(
            null_action_owner(),
            input_artifact.clone(),
            output_artifact.clone(),
            Some("Test symlink action".to_string()),
        );
        run_symlink_action(&dirs, action);

        assert!(output_artifact.get_path().is_symbolic_link());
        assert_eq!(
            &output_artifact.get_path().read_symbolic_link().unwrap(),
            input_artifact.get_path().as_fragment()
        );
    }

    #[test]
    fn test_symlink_to_absolute_path() {
        let dirs = TestDirs::new();
        let output_artifact = dirs.bin_artifact("output");
        output_artifact
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();

        let action = SymlinkAction::to_absolute_path(
            null_action_owner(),
            PathFragment::create("/some/path"),
            output_artifact.clone(),
            Some("Test symlink action".to_string()),
        );
        assert!(action.get_inputs().is_empty());
        run_symlink_action(&dirs, action);

        assert!(output_artifact.get_path().is_symbolic_link());
        assert_eq!(
            output_artifact.get_path().read_symbolic_link().unwrap(),
            PathFragment::create("/some/path")
        );
    }

    // SymlinkActionTest.testCodec is not ported: it round-trips the action through Skyframe
    // serialization (SerializationTester), category `serialization` in docs/not-ported.md.

    /// `ExecutableSymlink` to a non-executable file fails with Java's message.
    #[test]
    fn executable_symlink_to_non_executable_file_fails() {
        let dirs = TestDirs::new();
        let input_artifact = dirs.bin_artifact("input");
        let output_artifact = dirs.bin_artifact("output");
        write(&input_artifact.get_path(), "hello world");
        input_artifact.get_path().set_executable(false).unwrap();
        let action = SymlinkAction::to_executable(
            null_action_owner(),
            input_artifact.clone(),
            output_artifact.clone(),
            Some("Test symlink action".to_string()),
        );
        let ctx = dirs.context();
        ctx.metadata.put_for_testing(&input_artifact);
        let e = execute(&ctx, &action).unwrap_err();
        assert_eq!(
            e.get_message(),
            format!(
                "failed to create symbolic link '{}': file '{}' is not executable",
                output_artifact.get_exec_path_string(),
                input_artifact.get_exec_path_string()
            )
        );
        input_artifact.get_path().set_executable(true).unwrap();
        execute(&ctx, &action).unwrap();
        assert!(output_artifact.get_path().is_symbolic_link());
    }
}

/// `UnresolvedSymlinkAction`, `SolibSymlinkAction`, `RunfilesTreeAction`.
mod other_symlink_actions {
    use super::*;
    use blaze_actions::SpecialArtifactType;
    use blaze_actions::actions::runfiles_tree_action::RunfilesTreeAction;
    use blaze_actions::analysis::runfiles::RunfilesBuilder;
    use blaze_actions::analysis::runfiles_support::RunfilesTreeImpl;
    use blaze_actions::analysis::starlark::unresolved_symlink_action::{
        SymlinkTargetType, UnresolvedSymlinkAction,
    };
    use blaze_collect::{NestedSetBuilder, Order};
    use blaze_vfs::PathFragment;
    use std::sync::Arc;

    #[test]
    fn unresolved_symlink_action_creates_textual_symlink() {
        let dirs = TestDirs::new();
        let output = dirs.special_artifact("link", SpecialArtifactType::UNRESOLVED_SYMLINK);
        output
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action = UnresolvedSymlinkAction::create(
            null_action_owner(),
            output.clone(),
            "../some/target",
            SymlinkTargetType::UNSPECIFIED,
            "Creating symlink",
        );
        let ctx = dirs.context();
        execute(&ctx, &action).unwrap();
        assert_eq!(
            output.get_path().read_symbolic_link().unwrap(),
            PathFragment::create("../some/target")
        );
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:138 UnresolvedSymlinkActionTest.testSymlink
    #[test]
    fn test_symlink() {
        let dirs = TestDirs::new();
        let output_artifact =
            dirs.special_artifact("dir/output.link", SpecialArtifactType::UNRESOLVED_SYMLINK);
        let output = output_artifact.get_path();
        output
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action = UnresolvedSymlinkAction::create(
            null_action_owner(),
            output_artifact.clone(),
            "../some/relative/path",
            SymlinkTargetType::UNSPECIFIED,
            "Creating unresolved symlink",
        );
        let ctx = dirs.context();
        let action_result = execute(&ctx, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
        assert!(output.is_symbolic_link());
        assert_eq!(
            output.read_symbolic_link().unwrap(),
            PathFragment::create("../some/relative/path")
        );
        assert!(action.get_primary_input().is_none());
        assert_eq!(action.get_primary_output(), output_artifact);
    }

    /// `UnresolvedSymlinkActionTest.setUp`: the unresolved-symlink output `symlink` in the bin
    /// root and its action to `../some/relative/path`.
    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:58 UnresolvedSymlinkActionTest.setUp
    fn unresolved_symlink_set_up() -> (TestDirs, blaze_actions::Artifact, UnresolvedSymlinkAction) {
        let dirs = TestDirs::new();
        let output_artifact =
            dirs.special_artifact("symlink", SpecialArtifactType::UNRESOLVED_SYMLINK);
        output_artifact
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action = UnresolvedSymlinkAction::create(
            null_action_owner(),
            output_artifact.clone(),
            "../some/relative/path",
            SymlinkTargetType::UNSPECIFIED,
            "Creating unresolved symlink",
        );
        (dirs, output_artifact, action)
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:183 UnresolvedSymlinkActionTest.computeKey
    fn compute_key(action: &UnresolvedSymlinkAction) -> String {
        let mut fp = blaze_util::Fingerprint::new();
        action
            .compute_key(
                &blaze_actions::actions::action_key_context::ActionKeyContext::new(),
                None,
                &mut fp,
            )
            .unwrap();
        fp.hex_digest_and_reset()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:80 UnresolvedSymlinkActionTest.testInputsAreEmpty
    #[test]
    fn test_inputs_are_empty() {
        let (_dirs, _output_artifact, action) = unresolved_symlink_set_up();
        assert!(action.get_inputs().to_list().is_empty());
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:85 UnresolvedSymlinkActionTest.testOutputArtifactIsOutput
    #[test]
    fn test_output_artifact_is_output() {
        let (_dirs, output_artifact, action) = unresolved_symlink_set_up();
        assert_eq!(action.get_outputs(), vec![output_artifact]);
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:90 UnresolvedSymlinkActionTest.testTargetAffectsKey
    #[test]
    fn test_target_affects_key() {
        let (_dirs, output_artifact, _action) = unresolved_symlink_set_up();
        let action1 = UnresolvedSymlinkAction::create(
            null_action_owner(),
            output_artifact.clone(),
            "some/path",
            SymlinkTargetType::UNSPECIFIED,
            "Creating unresolved symlink",
        );
        let action2 = UnresolvedSymlinkAction::create(
            null_action_owner(),
            output_artifact,
            "some/other/path",
            SymlinkTargetType::UNSPECIFIED,
            "Creating unresolved symlink",
        );
        assert_ne!(compute_key(&action1), compute_key(&action2));
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/UnresolvedSymlinkActionTest.java:110 UnresolvedSymlinkActionTest.testTargetTypeAffectsKey
    #[test]
    fn test_target_type_affects_key() {
        let (_dirs, output_artifact, _action) = unresolved_symlink_set_up();
        let create = |t| {
            UnresolvedSymlinkAction::create(
                null_action_owner(),
                output_artifact.clone(),
                "some/path",
                t,
                "Creating unresolved symlink",
            )
        };
        let action1 = create(SymlinkTargetType::UNSPECIFIED);
        let action2 = create(SymlinkTargetType::FILE);
        let action3 = create(SymlinkTargetType::DIRECTORY);
        assert_ne!(compute_key(&action1), compute_key(&action2));
        assert_ne!(compute_key(&action2), compute_key(&action3));
    }

    // UnresolvedSymlinkActionTest.testCodec (UnresolvedSymlinkActionTest.java:165) is not ported:
    // it is serialization, docs/not-ported.md paragraph "Added on 2026-12-23, 06:50".

    #[test]
    fn runfiles_tree_action_sets_rich_artifact_data() {
        let dirs = TestDirs::new();
        let file = dirs.bin_artifact("pkg/file");
        let tree_artifact =
            dirs.special_artifact("pkg/bin.runfiles", SpecialArtifactType::RUNFILES);
        let mut b = RunfilesBuilder::new("_main");
        b.add_artifact(file.clone());
        let tree =
            RunfilesTreeImpl::new_for_testing(tree_artifact.get_exec_path().clone(), b.build());
        let action = RunfilesTreeAction::new(
            null_action_owner(),
            Arc::new(tree),
            NestedSetBuilder::create(Order::STABLE_ORDER, [file.clone()]),
            vec![tree_artifact.clone()],
        );
        let ctx = dirs.context();
        // createRunfilesArtifactValue reads the metadata of every input of the action.
        let file_metadata = blaze_exec::actions::FileArtifactValue::create_for_normal_file(
            Some(vec![1, 2, 3]),
            None,
            3,
        );
        ctx.metadata.metadata.lock().insert(
            file.get_exec_path_string().to_string(),
            file_metadata.clone(),
        );
        let result = execute(&ctx, &action).unwrap();
        assert!(result.is_empty());
        let data = ctx.rich_artifact_data.lock().clone().unwrap();
        // RunfilesArtifactValue.forEachFile: the action's inputs with their metadata.
        let mut files = Vec::new();
        data.for_each_file(|artifact, metadata| {
            files.push((artifact.get_exec_path().clone(), metadata.clone()));
        });
        assert_eq!(files, vec![(file.get_exec_path().clone(), file_metadata)]);
        // RunfilesArtifactValue.getMetadata: a runfiles proxy with the digest of the layout and
        // of the inputs.
        assert!(matches!(
            data.get_metadata(),
            blaze_exec::actions::FileArtifactValue::RunfilesProxy { .. }
        ));
        let t = data.get_runfiles_tree();
        assert_eq!(&t.get_exec_path(), tree_artifact.get_exec_path());
        assert_eq!(t.get_workspace_name(), "_main");
        let mapping = t.get_mapping();
        assert_eq!(mapping.len(), 1);
        assert_eq!(mapping[0].0, PathFragment::create("_main/pkg/file"));
        assert_eq!(
            mapping[0].1.as_ref().unwrap().0.get_exec_path(),
            file.get_exec_path()
        );
    }
}

/// `SpawnActionTest` (the parts that read the action's spawn), and SpawnAction execution
/// through a `SpawnStrategyResolver`.
mod spawn_action_test {
    use super::*;
    use std::sync::Arc;

    use blaze_actions::actions::param_file_info::ParamFileInfo;
    use blaze_actions::actions::parameter_file::ParameterFileType;
    use blaze_actions::actions::path_mapper::OutputPathsMode;
    use blaze_actions::analysis::actions::custom_command_line::CustomCommandLine;
    use blaze_actions::analysis::actions::spawn_action::{
        SpawnAction, SpawnActionBuilder, SpawnActionConfiguration,
    };
    use blaze_actions::{ActionEnvironment, ActionOwner};
    use blaze_exec::actions::spawn_strategy::SpawnStrategy;
    use blaze_exec::actions::{
        ExecException, ResourceSet, SpawnExecException, SpawnResult, SpawnResultBuilder, Status,
    };
    use blaze_exec::analysis::actions::spawn_action::get_spawn_with_env;
    use blaze_exec::exec::action_execution_context::{
        ActionContextRegistry, ActionExecutionContext,
    };
    use blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry;
    use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
    use indexmap::{IndexMap, IndexSet};

    struct TestConfiguration;

    impl SpawnActionConfiguration for TestConfiguration {
        fn get_action_environment(&self) -> Arc<ActionEnvironment> {
            Arc::new(ActionEnvironment::create(IndexMap::new(), IndexSet::new()))
        }
        fn modified_execution_info(
            &self,
            execution_info: &IndexMap<String, String>,
            _mnemonic: &str,
        ) -> IndexMap<String, String> {
            execution_info.clone()
        }
        fn get_output_paths_mode(&self) -> OutputPathsMode {
            OutputPathsMode::OFF
        }
    }

    #[test]
    fn test_builder() {
        let dirs = TestDirs::new();
        let input = dirs.source_artifact("input");
        let output = dirs.bin_artifact("output");
        let mut b = SpawnActionBuilder::new();
        b.add_input(input.clone())
            .add_output(output.clone())
            .set_executable_path(&blaze_vfs::PathFragment::create("/bin/xxx"))
            .set_progress_message("Test");
        let action = b.build(null_action_owner(), &TestConfiguration);
        assert_eq!(action.get_inputs().to_list().as_slice(), &[input]);
        assert_eq!(action.get_outputs(), vec![output]);
        let ctx = dirs.context();
        let spawn = get_spawn_with_env(&action, &ctx, &IndexMap::new(), true).unwrap();
        use blaze_exec::actions::Spawn;
        // AbstractAction.DEFAULT_RESOURCE_SET = createWithRamCpu(250, 1)
        assert_eq!(
            spawn.get_local_resources().unwrap(),
            ResourceSet::create_with_ram_cpu(250.0, 1.0)
        );
        assert_eq!(spawn.get_arguments(), ["/bin/xxx".to_string()]);
        assert_eq!(action.get_progress_message(None).as_deref(), Some("Test"));
    }

    /// A `resource_set` callback (`StarlarkActionResourceSetBuilder`) stand-in: records the
    /// arguments, returns `memory = 10 * inputsSize`, or fails like Java's `EvalException` path.
    #[derive(Debug)]
    struct FakeResourceSetBuilder {
        fail: bool,
        calls: std::sync::Mutex<Vec<(String, i32)>>,
    }

    impl blaze_actions::analysis::actions::spawn_action::ResourceSetBuilder for FakeResourceSetBuilder {
        fn build_resource_set(
            &self,
            os: blaze_shell::util::os::OS,
            inputs_size: i32,
        ) -> Result<
            blaze_actions::analysis::actions::spawn_action::ResourceSet,
            blaze_actions::analysis::actions::spawn_action::ResourceSetBuildError,
        > {
            self.calls
                .lock()
                .unwrap()
                .push((os.get_canonical_name().to_string(), inputs_size));
            if self.fail {
                return Err(
                    blaze_actions::analysis::actions::spawn_action::ResourceSetBuildError::user(
                        "Could not build resources for Fake. Illegal resource keys: (gpu)"
                            .to_string(),
                    ),
                );
            }
            Ok(
                blaze_actions::analysis::actions::spawn_action::ResourceSet {
                    memory_mb: 10.0 * inputs_size as f64,
                    cpu_usage: 2.0,
                    extra_resource_usage: IndexMap::new(),
                    local_test_count: 0,
                },
            )
        }
    }

    fn action_with_resource_builder(
        dirs: &TestDirs,
        builder: Arc<FakeResourceSetBuilder>,
    ) -> SpawnAction {
        let mut b = SpawnActionBuilder::new();
        b.add_input(dirs.source_artifact("in1"))
            .add_input(dirs.source_artifact("in2"))
            .add_input(dirs.source_artifact("in3"))
            .add_output(dirs.bin_artifact("output"))
            .set_executable_path(&blaze_vfs::PathFragment::create("/bin/xxx"))
            .set_resources_builder(builder);
        b.build(null_action_owner(), &TestConfiguration)
    }

    /// S2-10: the spawn's local resources come from the `resource_set` callback, called once with
    /// the current OS and the number of the action's inputs (Java `BaseSpawn.getLocalResources`).
    #[test]
    fn starlark_resource_set_builder_is_honoured_for_local_resources() {
        let dirs = TestDirs::new();
        let builder = Arc::new(FakeResourceSetBuilder {
            fail: false,
            calls: Default::default(),
        });
        let action = action_with_resource_builder(&dirs, builder.clone());
        let ctx = dirs.context();
        let spawn = get_spawn_with_env(&action, &ctx, &IndexMap::new(), true).unwrap();
        use blaze_exec::actions::Spawn;
        let expected = ResourceSet::create_with_ram_cpu(30.0, 2.0);
        assert_eq!(spawn.get_local_resources().unwrap(), expected);
        // Cached: the callback runs once (BaseSpawn.localResourcesCached).
        assert_eq!(spawn.get_local_resources().unwrap(), expected);
        assert_eq!(
            *builder.calls.lock().unwrap(),
            vec![("linux".to_string(), 3)]
        );
    }

    /// S2-10: a failing callback is a `UserExecException` with the callback's message and
    /// `StarlarkAction.Code.STARLARK_ACTION_UNKNOWN`.
    #[test]
    fn starlark_resource_set_builder_failure_is_user_exec_exception() {
        let dirs = TestDirs::new();
        let builder = Arc::new(FakeResourceSetBuilder {
            fail: true,
            calls: Default::default(),
        });
        let action = action_with_resource_builder(&dirs, builder);
        let ctx = dirs.context();
        let spawn = get_spawn_with_env(&action, &ctx, &IndexMap::new(), true).unwrap();
        use blaze_exec::actions::Spawn;
        let err = spawn.get_local_resources().unwrap_err();
        assert!(
            matches!(err, ExecException::User(_)),
            "expected UserExecException, got {err:?}"
        );
        assert_eq!(
            err.get_message(),
            "Could not build resources for Fake. Illegal resource keys: (gpu)"
        );
        let detail = err.get_failure_detail("ignored").unwrap();
        assert_eq!(
            detail.category,
            Some(Category::StarlarkAction(failure_details::StarlarkAction {
                code: failure_details::starlark_action::Code::StarlarkActionUnknown as i32,
            }))
        );
    }

    /// `nullOwnerWithTargetConfig()` under `--min_param_file_size=0`: `NULL_ACTION_OWNER` with
    /// the target configuration, whose command line limit is `minParamFileSize`
    /// (`BuildConfigurationValue.java:336`).
    ///
    /// PORT: of the target configuration only the command line limit is read by the test that
    /// uses this owner; the other fields stay those of `NULL_ACTION_OWNER`.
    // Java: com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:566 SpawnActionTest.nullOwnerWithTargetConfig
    fn null_owner_with_target_config_min_param_file_size_0() -> ActionOwner {
        use blaze_actions::actions::command_line_limits::CommandLineLimits;
        use blaze_actions::{
            AutoBuildConfigurationInfo, BuildConfigurationEvent, BuildConfigurationInfo,
        };

        /// `NULL_ACTION_OWNER`'s configuration with the limit `minParamFileSize` = 0.
        #[derive(Debug)]
        struct TargetConfig(AutoBuildConfigurationInfo);

        impl BuildConfigurationInfo for TargetConfig {
            fn get_mnemonic(&self) -> &str {
                self.0.get_mnemonic()
            }
            fn checksum(&self) -> &str {
                self.0.checksum()
            }
            fn to_build_event(&self) -> Option<&BuildConfigurationEvent> {
                self.0.to_build_event()
            }
            fn is_tool_configuration(&self) -> bool {
                self.0.is_tool_configuration()
            }
            fn get_command_line_limits(&self) -> CommandLineLimits {
                CommandLineLimits::new(0)
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }

        let null_owner = null_action_owner();
        let null_config = null_owner
            .get_build_configuration_info()
            .as_any()
            .downcast_ref::<AutoBuildConfigurationInfo>()
            .expect("NULL_ACTION_OWNER's configuration is an AutoBuildConfigurationInfo")
            .clone();
        ActionOwner::create(
            null_owner.get_label().cloned(),
            null_owner.get_location().clone(),
            null_owner.get_target_kind(),
            std::sync::Arc::new(TargetConfig(null_config)),
            null_owner.get_execution_platform().cloned(),
            null_owner.get_aspect_descriptors().to_vec(),
            null_owner.get_exec_properties().clone(),
        )
    }

    // Java: com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:233 SpawnActionTest.testBuilderWithJarExecutableAndParameterFile2
    #[test]
    fn test_builder_with_jar_executable_and_parameter_file2() {
        // `useConfiguration("--min_param_file_size=0")`: see the owner below.
        let dirs = TestDirs::new();
        let jar_artifact = dirs.source_artifact("pkg/exe.jar");
        let output = dirs.bin_artifact("output");
        let mut b = SpawnActionBuilder::new();
        b.add_output(output.clone())
            .set_jar_executable(
                blaze_vfs::PathFragment::create("/bin/java"),
                jar_artifact,
                blaze_collect::NestedSetBuilder::create(
                    blaze_collect::Order::STABLE_ORDER,
                    ["-jvmarg".to_string()],
                ),
            )
            .add_command_line_with_param_file(
                Arc::new(CustomCommandLine::builder().add("-X").build()),
                Some(ParamFileInfo::builder(ParameterFileType::UNQUOTED).build()),
            );
        let action = b.build(
            null_owner_with_target_config_min_param_file_size_0(),
            &TestConfiguration,
        );

        // The action reports all arguments, including those inside the param file
        use blaze_actions::actions::action::CommandAction;
        assert_eq!(
            action.get_arguments().unwrap(),
            ["/bin/java", "-jvmarg", "-jar", "pkg/exe.jar", "-X"]
        );

        let ctx = dirs.context();
        let spawn = get_spawn_with_env(&action, &ctx, &IndexMap::new(), true).unwrap();
        use blaze_exec::actions::Spawn;
        let param_file_name = format!("{}-0.params", output.get_exec_path_string());
        // The spawn's primary arguments should reference the param file
        assert_eq!(
            spawn.get_arguments(),
            [
                "/bin/java".to_string(),
                "-jvmarg".to_string(),
                "-jar".to_string(),
                "pkg/exe.jar".to_string(),
                format!("@{param_file_name}"),
            ]
        );

        // Asserts that the inputs contain the param file virtual input
        let inputs = spawn.get_input_files().to_list();
        let param_file = inputs
            .iter()
            .find_map(|i| i.0.as_virtual_action_input())
            .expect("param file input");
        let mut bytes = Vec::new();
        param_file.write_to(&mut bytes).unwrap();
        // `getBytes().toString(ISO_8859_1)`: the bytes are ASCII here.
        assert_eq!(String::from_utf8(bytes).unwrap().trim(), "-X");
    }

    /// The param-file part of `testBuilderWithJarExecutableAndParameterFile`: the spawn's
    /// arguments reference `<output>-0.params` and its inputs hold the param file.
    #[test]
    fn get_spawn_with_parameter_file() {
        let dirs = TestDirs::new();
        let output = dirs.bin_artifact("output");
        let mut b = SpawnActionBuilder::new();
        b.add_output(output.clone())
            .set_executable_path(&blaze_vfs::PathFragment::create("/bin/java"))
            .add_command_line_with_param_file(
                Arc::new(CustomCommandLine::builder().add("-X").build()),
                // PORT: the Java test's target configuration has a small command line limit; the
                // null owner here is UNLIMITED, so the param file is forced instead.
                Some(
                    ParamFileInfo::builder(ParameterFileType::UNQUOTED)
                        .set_use_always(true)
                        .build(),
                ),
            );
        let action = b.build(null_action_owner(), &TestConfiguration);
        let ctx = dirs.context();
        let spawn = get_spawn_with_env(&action, &ctx, &IndexMap::new(), true).unwrap();
        use blaze_exec::actions::Spawn;
        let param_file_name = format!("{}-0.params", output.get_exec_path_string());
        assert_eq!(
            spawn.get_arguments(),
            ["/bin/java".to_string(), format!("@{param_file_name}")]
        );
        let inputs = spawn.get_input_files().to_list();
        let param_file = inputs
            .iter()
            .find_map(|i| i.0.as_virtual_action_input())
            .expect("param file input");
        let mut bytes = Vec::new();
        param_file.write_to(&mut bytes).unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap().trim(), "-X");
    }

    /// A strategy that fails every spawn like a genrule whose command exits 1.
    struct FailingStrategy;

    impl std::fmt::Display for FailingStrategy {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("failing")
        }
    }

    fn spawn_failure_detail() -> FailureDetail {
        FailureDetail {
            message: "error executing Genrule command".to_string(),
            category: Some(Category::Spawn(failure_details::Spawn {
                code: failure_details::spawn::Code::NonZeroExit as i32,
                ..Default::default()
            })),
        }
    }

    impl SpawnStrategy for FailingStrategy {
        fn exec(
            &self,
            _spawn: &dyn blaze_exec::actions::Spawn,
            _ctx: &dyn ActionExecutionContext,
        ) -> Result<Vec<SpawnResult>, ExecException> {
            let result = SpawnResultBuilder::new()
                .set_status(Status::NonZeroExit)
                .set_exit_code(1)
                .set_failure_detail(spawn_failure_detail())
                .set_runner_name("failing")
                .build();
            Err(SpawnExecException::new(
                "bash failed: error executing Genrule command (from target //:x) /bin/bash -c 'exit 1'"
                    .to_string(),
                result,
                false,
            )
            .into())
        }
        fn can_exec(
            &self,
            _spawn: &dyn blaze_exec::actions::Spawn,
            _registry: &dyn ActionContextRegistry,
        ) -> bool {
            true
        }
        fn get_simple_class_name(&self) -> String {
            "FailingStrategy".to_string()
        }
    }

    fn genrule_action(dirs: &TestDirs) -> SpawnAction {
        let output = dirs.bin_artifact("x.out");
        let mut b = SpawnActionBuilder::new();
        b.add_output(output)
            .set_executable_path(&blaze_vfs::PathFragment::create("/bin/bash"))
            .set_progress_message("Executing genrule //:x")
            .set_mnemonic("Genrule");
        b.build(null_action_owner(), &TestConfiguration)
    }

    /// `SpawnExecException.toActionExecutionException`: the message is the spawn result's detail
    /// message, so the user-visible "<describe> failed: <message>" reads like Bazel's.
    #[test]
    fn spawn_exec_exception_to_action_execution_exception() {
        let dirs = TestDirs::new();
        let action = genrule_action(&dirs);
        let mut ctx = dirs.context();
        let strategy: Arc<dyn SpawnStrategy> = Arc::new(FailingStrategy);
        ctx.spawn_strategy_registry = Some(Arc::new(
            SpawnStrategyRegistry::builder()
                .register_strategy(strategy, &["failing"])
                .build()
                .unwrap(),
        ));
        let e = execute(&ctx, &action).unwrap_err();
        assert_eq!(
            format!("{} failed: {}", action.describe(), e.get_message()),
            "Executing genrule //:x failed: (Exit 1): bash failed: error executing Genrule command (from target //:x) /bin/bash -c 'exit 1'"
        );
        assert_eq!(e.get_failure_detail(), &spawn_failure_detail());
        assert!(!e.is_catastrophe());
        let root_causes = e.get_root_causes();
        assert_eq!(root_causes.len(), 1);
        // Cause.getLabel() of either kind of cause.
        let label = match &root_causes[0] {
            blaze_exec::actions::action_execution::RootCause::ActionFailed(c) => &c.label,
            blaze_exec::actions::action_execution::RootCause::Label(c) => &c.label,
        };
        assert_eq!(
            *label,
            blaze_cmdline::Label::parse_canonical("//null/action:owner").unwrap()
        );
    }
}

/// `BazelWorkspaceStatusAction` execution.
mod workspace_status_action_test {
    use super::*;
    use std::sync::Arc;

    use blaze_actions::bazel::bazel_workspace_status_module::BazelWorkspaceStatusAction;
    use blaze_exec::analysis::actions::bazel_workspace_status_module::{
        BazelWorkspaceStatusActionContext, BuildInfoEvent, WorkspaceStatusOptions,
        workspace_status_context_entry,
    };
    use blaze_vfs::PathFragment;
    use indexmap::IndexMap;

    #[test]
    fn writes_stable_and_volatile_status() {
        let dirs = TestDirs::new();
        let stable = dirs.bin_artifact("stable-status.txt");
        let volatile = dirs.bin_artifact("volatile-status.txt");
        stable
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let action =
            BazelWorkspaceStatusAction::new(stable.clone(), volatile.clone(), "user", "host");
        let mut client_env = IndexMap::new();
        client_env.insert("SOURCE_DATE_EPOCH".to_string(), "1700000000".to_string());
        let mut ctx = dirs.context();
        ctx.register(workspace_status_context_entry(Arc::new(
            BazelWorkspaceStatusActionContext::new(
                WorkspaceStatusOptions {
                    embed_label: String::new(),
                    workspace_status_command: PathFragment::empty_fragment(),
                },
                client_env,
                dirs.workspace.clone(),
            ),
        )));
        execute(&ctx, &action).unwrap();
        assert_eq!(
            String::from_utf8(read(&stable.get_path())).unwrap(),
            "BUILD_EMBED_LABEL \nBUILD_HOST host\nBUILD_USER user\n"
        );
        assert_eq!(
            String::from_utf8(read(&volatile.get_path())).unwrap(),
            "BUILD_TIMESTAMP 1700000000\nFORMATTED_DATE 2023 Nov 14 22 13 20 Tue\n"
        );
        let posts = ctx.events.get_posts();
        let event = posts
            .iter()
            .find_map(|p| (p.as_ref() as &dyn std::any::Any).downcast_ref::<BuildInfoEvent>())
            .expect("BuildInfoEvent posted");
        assert_eq!(event.get_build_info_map().len(), 5);
    }
}

/// `EnhancedStarlarkAction.getUnusedInputListInputStream`: the list the spawn did not leave.
// PORT: StarlarkActionTest has no execution case for it; the expected text and code are
// StarlarkAction.java:394-397's.
mod starlark_action_unused_inputs_list_test {
    use super::*;
    use std::sync::Arc;

    use blaze_actions::ActionEnvironment;
    use blaze_actions::actions::path_mapper::OutputPathsMode;
    use blaze_actions::analysis::actions::spawn_action::{SpawnAction, SpawnActionConfiguration};
    use blaze_actions::analysis::actions::starlark_action::{
        set_unused_inputs_list, starlark_action_builder,
    };
    use blaze_exec::actions::spawn_strategy::SpawnStrategy;
    use blaze_exec::actions::{ExecException, SpawnResult, SpawnResultBuilder, Status};
    use blaze_exec::exec::action_execution_context::{
        ActionContextRegistry, ActionExecutionContext,
    };
    use blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry;
    use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
    use indexmap::{IndexMap, IndexSet};

    struct TestConfiguration;

    impl SpawnActionConfiguration for TestConfiguration {
        fn get_action_environment(&self) -> Arc<ActionEnvironment> {
            Arc::new(ActionEnvironment::create(IndexMap::new(), IndexSet::new()))
        }
        fn modified_execution_info(
            &self,
            execution_info: &IndexMap<String, String>,
            _mnemonic: &str,
        ) -> IndexMap<String, String> {
            execution_info.clone()
        }
        fn get_output_paths_mode(&self) -> OutputPathsMode {
            OutputPathsMode::OFF
        }
    }

    /// A strategy whose spawns succeed without writing anything.
    struct SucceedingStrategy;

    impl std::fmt::Display for SucceedingStrategy {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("succeeding")
        }
    }

    impl SpawnStrategy for SucceedingStrategy {
        fn exec(
            &self,
            _spawn: &dyn blaze_exec::actions::Spawn,
            _ctx: &dyn ActionExecutionContext,
        ) -> Result<Vec<SpawnResult>, ExecException> {
            Ok(vec![
                SpawnResultBuilder::new()
                    .set_status(Status::Success)
                    .set_exit_code(0)
                    .set_runner_name("succeeding")
                    .build(),
            ])
        }
        fn can_exec(
            &self,
            _spawn: &dyn blaze_exec::actions::Spawn,
            _registry: &dyn ActionContextRegistry,
        ) -> bool {
            true
        }
        fn get_simple_class_name(&self) -> String {
            "SucceedingStrategy".to_string()
        }
    }

    fn action_with_unused_inputs_list(dirs: &TestDirs) -> SpawnAction {
        let unused = dirs.bin_artifact("unused.txt");
        let mut b = starlark_action_builder();
        b.add_input(dirs.source_artifact("in"))
            .add_output(dirs.bin_artifact("out"))
            .add_output(unused.clone())
            .set_executable_path(&blaze_vfs::PathFragment::create("/bin/true"))
            .set_mnemonic("Probe");
        set_unused_inputs_list(&mut b, Some(unused));
        b.build(null_action_owner(), &TestConfiguration)
    }

    fn context(dirs: &TestDirs) -> analysis_actions_common::TestContext {
        let mut ctx = dirs.context();
        let strategy: Arc<dyn SpawnStrategy> = Arc::new(SucceedingStrategy);
        ctx.spawn_strategy_registry = Some(Arc::new(
            SpawnStrategyRegistry::builder()
                .register_strategy(strategy, &["succeeding"])
                .build()
                .unwrap(),
        ));
        ctx
    }

    /// The detail of the action's failure: "<progress message> failed: " (the action's
    /// `ActionExecutionException`), then the `UserExecException`'s message, the detail's message
    /// and the cause's (StarlarkAction.java:394-397), here the failed open of `<path>`.
    fn expected_detail(dirs: &TestDirs, strerror: &str) -> FailureDetail {
        FailureDetail {
            message: format!(
                "Probe out failed: Action did not create expected output file listing unused \
                 inputs: bazel-out/k8-fastbuild/bin/unused.txt: {} ({strerror})",
                dirs.bin_artifact("unused.txt").get_path().get_path_string()
            ),
            category: Some(Category::StarlarkAction(failure_details::StarlarkAction {
                code: failure_details::starlark_action::Code::UnusedInputListFileNotFound as i32,
            })),
        }
    }

    #[test]
    fn a_missing_unused_inputs_list_is_a_user_failure() {
        let dirs = TestDirs::new();
        let action = action_with_unused_inputs_list(&dirs);
        let e = execute(&context(&dirs), &action).unwrap_err();
        assert_eq!(
            e.get_failure_detail(),
            &expected_detail(&dirs, "No such file or directory")
        );
    }

    /// `new FileInputStream` of a directory throws `FileNotFoundException` ("(Is a directory)"),
    /// so a directory at the list's path is the same failure as a missing file.
    #[test]
    fn a_directory_at_the_unused_inputs_list_path_is_the_same_failure() {
        let dirs = TestDirs::new();
        let action = action_with_unused_inputs_list(&dirs);
        dirs.bin_artifact("unused.txt")
            .get_path()
            .create_directory_and_parents()
            .unwrap();
        let e = execute(&context(&dirs), &action).unwrap_err();
        assert_eq!(
            e.get_failure_detail(),
            &expected_detail(&dirs, "Is a directory")
        );
    }
}

/// `BuildInfoFileWriteActionTest` (the parts that execute the action; the analysis parts are in
/// `blaze_actions/tests/build_info_file_write_action_test.rs`).
mod build_info_file_write_action_test {
    use super::*;
    use blaze_actions::analysis::actions::build_info_file_write_action::BuildInfoFileWriteAction;
    use blaze_actions::analysis::workspace_status_action::BUILD_INFO_KEY;
    use blaze_actions::{ActionLookupKeyRef, Artifact, ArtifactOwner};
    use blaze_starlark::eval::{EvalOptions, compile, exec_module};
    use blaze_starlark::loader::LoadMap;
    use blaze_starlark::thread::{CollectingEvents, Phase, ThreadContext};
    use blaze_starlark::{FileKind, StarlarkSemantics};
    use blaze_vfs::PathFragment;
    use std::sync::Arc;

    /// `getSourceArtifact("input.txt", WorkspaceStatusValue.BUILD_INFO_KEY)`.
    fn build_info_input(dirs: &TestDirs, name: &str) -> Artifact {
        Artifact::new_source_artifact(
            dirs.source_root.clone(),
            PathFragment::create(name),
            ArtifactOwner::ActionLookupKey(ActionLookupKeyRef::new(BUILD_INFO_KEY)),
        )
    }

    /// `scratch.file(name, lines...)`: the lines, each ended by a newline.
    fn scratch_file(dirs: &TestDirs, name: &str, lines: &[&str]) {
        let mut content = String::new();
        for line in lines {
            content.push_str(line);
            content.push('\n');
        }
        write(&dirs.workspace.get_relative_str(name), &content);
    }

    /// `createOutputFile()` and the action of the tests: `exec(lines...)` evaluates the lines as
    /// the module `test/label.bzl` (universe only, `StarlarkSemantics.DEFAULT`) and passes its
    /// function `t` to `new BuildInfoFileWriteAction(NULL_ACTION_OWNER, getSourceArtifact(
    /// "input.txt", BUILD_INFO_KEY), outputFile, t, getSourceArtifact("template.txt"), false,
    /// StarlarkSemantics.DEFAULT)`.
    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:71 BuildInfoFileWriteActionTest.exec
    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:93 BuildInfoFileWriteActionTest.createOutputFile
    fn create_action(dirs: &TestDirs, lines: &[&str]) -> (BuildInfoFileWriteAction, Artifact) {
        let output_file = dirs.bin_artifact("output.txt");
        output_file
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let semantics = Arc::new(StarlarkSemantics::default());
        let globals = blaze_starlark::env::universe_builder(&semantics).build();
        let compiled = compile(FileKind::Bzl, "test/label.bzl", lines.join("\n")).unwrap();
        let thread = ThreadContext::new(
            Phase::BzlLoad,
            semantics.clone(),
            Arc::new(CollectingEvents::default()),
        );
        let module = exec_module(
            compiled,
            &globals,
            &LoadMap::new(),
            &thread,
            &EvalOptions::default(),
        )
        .unwrap();
        let action = BuildInfoFileWriteAction::new(
            null_action_owner(),
            build_info_input(dirs, "input.txt"),
            output_file.clone(),
            module.get("t").unwrap(),
            dirs.source_artifact("template.txt"),
            false,
            // bzlTransitiveDigest of the test module (`new byte[0]`).
            Vec::new(),
            semantics,
        );
        (action, output_file)
    }

    const NAME_CLIENT_FUNCTION: &[&str] = &[
        "def t(d):",
        " r = {}",
        " r[\"{NAME}\"] = d[\"name\"] + \"_foo\"",
        " r[\"{CLIENT}\"] = d[\"client\"] + \"_c\"",
        " return r",
    ];

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:120 BuildInfoFileWriteActionTest.execute_writesToOutputFile
    #[test]
    fn execute_writes_to_output_file() {
        let dirs = TestDirs::new();
        scratch_file(
            &dirs,
            "input.txt",
            &["name test_name", "client test_client"],
        );
        scratch_file(
            &dirs,
            "template.txt",
            &["#define NAME {NAME}", "#define CLIENT {CLIENT}"],
        );
        let (action, output_file) = create_action(&dirs, NAME_CLIENT_FUNCTION);
        let expected = "#define NAME test_name_foo\n#define CLIENT test_client_c\n";

        let ctx = dirs.context();
        let action_result = execute(&ctx, &action).unwrap();
        let actual = read(&output_file.get_path());

        assert!(action_result.spawn_results().is_empty());
        assert_eq!(action.get_outputs(), vec![output_file.clone()]);
        assert_eq!(String::from_utf8_lossy(&actual), expected);
    }

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:157 BuildInfoFileWriteActionTest.keyMissing_templatePartiallyExpanded
    #[test]
    fn key_missing_template_partially_expanded() {
        let dirs = TestDirs::new();
        scratch_file(
            &dirs,
            "input.txt",
            &["name test_name", "client test_client"],
        );
        scratch_file(
            &dirs,
            "template.txt",
            &["#define NAME {NAME}", "#define CLIENT {CLIENT_MISSING}"],
        );
        let (action, output_file) = create_action(&dirs, NAME_CLIENT_FUNCTION);
        let expected = "#define NAME test_name_foo\n#define CLIENT {CLIENT_MISSING}\n";

        let ctx = dirs.context();
        let action_result = execute(&ctx, &action).unwrap();
        let actual = read(&output_file.get_path());

        assert!(action_result.spawn_results().is_empty());
        assert_eq!(action.get_outputs(), vec![output_file.clone()]);
        assert_eq!(String::from_utf8_lossy(&actual), expected);
    }

    /// `assertThrows(ActionExecutionException.class, () -> action.execute(context))`, then
    /// `hasMessageThat().contains(expected)`.
    fn assert_execute_fails_with(
        dirs: &TestDirs,
        action: &BuildInfoFileWriteAction,
        expected: &str,
    ) {
        let ctx = dirs.context();
        let e = execute(&ctx, action).unwrap_err();
        assert!(
            e.get_message().contains(expected),
            "message {:?} does not contain {:?}",
            e.get_message(),
            expected
        );
    }

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:238 BuildInfoFileWriteActionTest.wrongKeyRead_exceptionThrown
    #[test]
    fn wrong_key_read_exception_thrown() {
        let dirs = TestDirs::new();
        scratch_file(
            &dirs,
            "input.txt",
            &["name test_name", "extra_client test_client"],
        );
        scratch_file(
            &dirs,
            "template.txt",
            &["#define NAME {NAME}", "#define CLIENT {CLIENT}"],
        );
        let (action, _) = create_action(&dirs, NAME_CLIENT_FUNCTION);
        assert_execute_fails_with(&dirs, &action, "key \"client\" not found in dictionary");
    }

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:271 BuildInfoFileWriteActionTest.callbackReturnValueInvalidType_exceptionThrown
    #[test]
    fn callback_return_value_invalid_type_exception_thrown() {
        let dirs = TestDirs::new();
        scratch_file(&dirs, "input.txt", &[]);
        scratch_file(&dirs, "template.txt", &[]);
        let (action, _) = create_action(&dirs, &["def t(d):", " return [2, 5]"]);
        assert_execute_fails_with(
            &dirs,
            &action,
            "BuildInfo translation callback function is expected to return dict of strings to \
             strings, could not convert return value to Java type: got list for \
             'substitution_dict', want dict",
        );
    }

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:294 BuildInfoFileWriteActionTest.callbackReturnDictContainsInvalidType_exceptionThrown
    #[test]
    fn callback_return_dict_contains_invalid_type_exception_thrown() {
        let dirs = TestDirs::new();
        scratch_file(&dirs, "input.txt", &[]);
        scratch_file(&dirs, "template.txt", &[]);
        let (action, _) = create_action(&dirs, &["def t(d):", " return {'a': 'b', 'c': 5}"]);
        assert_execute_fails_with(
            &dirs,
            &action,
            "could not convert return value to Java type: got dict<string, int> for \
             'substitution_dict', want dict<string, string>",
        );
    }

    // Java: com/google/devtools/build/lib/analysis/actions/BuildInfoFileWriteActionTest.java:316 BuildInfoFileWriteActionTest.callbackFails_exceptionThrown
    #[test]
    fn callback_fails_exception_thrown() {
        let dirs = TestDirs::new();
        scratch_file(&dirs, "input.txt", &[]);
        scratch_file(&dirs, "template.txt", &[]);
        let (action, _) = create_action(&dirs, &["def t(d):", " fail('starlark error')"]);
        assert_execute_fails_with(&dirs, &action, "Error in fail: starlark error");
    }
}

/// `ExecutableSymlinkActionTest` (the parts that execute the action; the analysis parts are in
/// `blaze_actions/tests/executable_symlink_action_test.rs`).
mod executable_symlink_action_test {
    use super::*;
    use analysis_actions_common::NullArtifactOwner;
    use blaze_actions::analysis::actions::symlink_action::SymlinkAction;
    use blaze_actions::{ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
    use blaze_vfs::Path;

    /// `createExecutor()`: the exec root with the derived roots `in` and `out` under it.
    // Java: com/google/devtools/build/lib/actions/ExecutableSymlinkActionTest.java:56 ExecutableSymlinkActionTest.createExecutor
    struct Roots {
        dirs: TestDirs,
        input_root: ArtifactRoot,
        output_root: ArtifactRoot,
    }

    fn create_executor() -> Roots {
        let dirs = TestDirs::new();
        let exec_root = dirs.exec_root.clone();
        exec_root
            .get_relative_str("in")
            .create_directory_and_parents()
            .unwrap();
        let input_root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["in"]);
        exec_root
            .get_child("out")
            .create_directory_and_parents()
            .unwrap();
        let output_root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out"]);
        Roots {
            dirs,
            input_root,
            output_root,
        }
    }

    /// `ActionsTestUtil.createArtifact(root, path)`.
    // Java: com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:260 ActionsTestUtil.createArtifact
    fn create_artifact(root: &ArtifactRoot, path: &Path) -> Artifact {
        let exec_path = root
            .get_exec_path()
            .get_relative(&root.get_root().relativize(path));
        Artifact::create_derived_artifact(
            root.clone(),
            exec_path,
            ActionLookupKeyRef::new(NullArtifactOwner),
        )
    }

    // Java: com/google/devtools/build/lib/actions/ExecutableSymlinkActionTest.java:88 ExecutableSymlinkActionTest.testSimple
    #[test]
    fn test_simple() {
        let r = create_executor();
        let input_file = r.input_root.get_root().get_relative_str("some-file");
        let output_file = r.output_root.get_root().get_relative_str("some-output");
        write(&input_file, "");
        input_file.set_executable(true).unwrap();
        let input = create_artifact(&r.input_root, &input_file);
        let output = create_artifact(&r.output_root, &output_file);
        let action = SymlinkAction::to_executable(
            null_action_owner(),
            input.clone(),
            output,
            Some("progress".to_string()),
        );

        let ctx = r.dirs.context();
        // inputMetadataProvider.put(input, FileArtifactValue.createForTesting(input))
        ctx.metadata.put_for_testing(&input);

        let action_result = execute(&ctx, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
        assert_eq!(output_file.resolve_symbolic_links().unwrap(), input_file);
    }

    // Java: com/google/devtools/build/lib/actions/ExecutableSymlinkActionTest.java:106 ExecutableSymlinkActionTest.testFailIfInputIsNotAFile
    #[test]
    fn test_fail_if_input_is_not_a_file() {
        let r = create_executor();
        let dir = r.input_root.get_root().get_relative_str("some-dir");
        dir.create_directory_and_parents().unwrap();
        let input = create_artifact(&r.input_root, &dir);
        let output = create_artifact(
            &r.output_root,
            &r.output_root.get_root().get_relative_str("some-output"),
        );
        let action = SymlinkAction::to_executable(
            null_action_owner(),
            input.clone(),
            output,
            Some("progress".to_string()),
        );
        let ctx = r.dirs.context();
        ctx.metadata.put_for_testing(&input);
        let e = execute(&ctx, &action).unwrap_err();
        assert!(
            e.get_message().contains("'in/some-dir' is not a file"),
            "{}",
            e.get_message()
        );
    }

    // Java: com/google/devtools/build/lib/actions/ExecutableSymlinkActionTest.java:123 ExecutableSymlinkActionTest.testFailIfInputIsNotExecutable
    #[test]
    fn test_fail_if_input_is_not_executable() {
        let r = create_executor();
        let file = r.input_root.get_root().get_relative_str("some-file");
        // FileSystemUtils.createEmptyFile(file)
        write(&file, "");
        file.set_executable(/* executable= */ false).unwrap();
        let input = create_artifact(&r.input_root, &file);
        let output = create_artifact(
            &r.output_root,
            &r.output_root.get_root().get_relative_str("some-output"),
        );
        let action = SymlinkAction::to_executable(
            null_action_owner(),
            input.clone(),
            output,
            Some("progress".to_string()),
        );
        let ctx = r.dirs.context();
        // inputMetadataProvider.put(input, FileArtifactValue.createForTesting(input))
        ctx.metadata.put_for_testing(&input);
        let e = execute(&ctx, &action).unwrap_err();
        let want = "'in/some-file' is not executable";
        let got = e.get_message();
        assert!(got.contains(want), "got {got}, want {want}");
    }
}

/// `ParamFileWriteActionTest` (the parts that execute the action; the analysis parts are in
/// `blaze_actions/tests/param_file_write_action_test.rs`).
mod param_file_write_action_test {
    use super::*;
    use analysis_actions_common::NullArtifactOwner;
    use blaze_actions::actions::action_lookup::ActionLookupData;
    use blaze_actions::actions::parameter_file::ParameterFileType;
    use blaze_actions::actions::path_mapper::OutputPathsMode;
    use blaze_actions::analysis::actions::abstract_file_write_action::MNEMONIC;
    use blaze_actions::analysis::actions::custom_command_line::CustomCommandLine;
    use blaze_actions::analysis::actions::parameter_file_write_action::ParameterFileWriteAction;
    use blaze_actions::{
        ActionLookupKeyRef, Artifact, ArtifactRoot, RootType, SpecialArtifactType,
    };
    use blaze_collect::{NestedSet, NestedSetBuilder, Order};
    use blaze_exec::actions::action_adapters::artifact_input;
    use blaze_exec::actions::{FileArtifactValue, TreeArtifactValue};
    use indexmap::IndexMap;
    use std::sync::Arc;

    /// `createArtifacts()`.
    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:64 ParamFileWriteActionTest.createArtifacts
    struct Fixture {
        dirs: TestDirs,
        output_artifact: Artifact,
        tree_artifact: Artifact,
    }

    fn create_artifacts() -> Fixture {
        let dirs = TestDirs::new();
        let exec_root = blaze_vfs::Path::create(
            blaze_vfs::PathFragment::create(dirs.tmp.path().to_str().unwrap()),
            &dirs.fs,
        )
        .get_relative_str("exec");
        let root_dir = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out"]);
        let output_artifact = dirs.bin_artifact("destination.txt");
        output_artifact
            .get_path()
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let tree_artifact = create_tree_artifact(&root_dir, "artifact/myTreeFileArtifact");
        Fixture {
            dirs,
            output_artifact,
            tree_artifact,
        }
    }

    /// `ActionsTestUtil.createTreeArtifactWithGeneratingAction(rootDir,
    /// rootDir.getExecPath().getRelative(rootRelativePath))`.
    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:144 ParamFileWriteActionTest.createTreeArtifact
    fn create_tree_artifact(root_dir: &ArtifactRoot, root_relative_path: &str) -> Artifact {
        let owner = ActionLookupKeyRef::new(NullArtifactOwner);
        let tree = Artifact::create_special_artifact(
            root_dir.clone(),
            root_dir
                .get_exec_path()
                .get_relative_str(root_relative_path),
            owner.clone(),
            SpecialArtifactType::TREE,
        );
        tree.set_generating_action_key(ActionLookupData::create(owner, 0));
        tree
    }

    impl Fixture {
        // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:149 ParamFileWriteActionTest.createParameterFileWriteAction
        fn create_parameter_file_write_action(
            &self,
            input_tree_artifacts: NestedSet<Artifact>,
            command_line: blaze_actions::actions::command_line::CommandLineRef,
            executable: bool,
        ) -> ParameterFileWriteAction {
            ParameterFileWriteAction::with_inputs(
                null_action_owner(),
                input_tree_artifacts,
                self.output_artifact.clone(),
                command_line,
                ParameterFileType::UNQUOTED,
                executable,
                MNEMONIC,
                /* execution_info= */ &IndexMap::new(),
                OutputPathsMode::OFF,
            )
        }

        /// `actionExecutionContext()`: the tree artifact's two children with
        /// `MISSING_FILE_MARKER` in the input metadata provider.
        // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:178 ParamFileWriteActionTest.actionExecutionContext
        fn action_execution_context(&self) -> analysis_actions_common::TestContext {
            let child1 = Artifact::create_tree_output_str(
                &self.tree_artifact,
                "artifacts/treeFileArtifact1",
            );
            let child2 = Artifact::create_tree_output_str(
                &self.tree_artifact,
                "artifacts/treeFileArtifact2",
            );
            let tree_artifact_value = TreeArtifactValue::build(
                vec![
                    (
                        artifact_input(&child1),
                        FileArtifactValue::MissingFileMarker,
                    ),
                    (
                        artifact_input(&child2),
                        FileArtifactValue::MissingFileMarker,
                    ),
                ],
                None,
                None,
            );
            let ctx = self.dirs.context();
            ctx.metadata.trees.lock().insert(
                self.tree_artifact.get_exec_path_string().to_string(),
                Arc::new(tree_artifact_value),
            );
            ctx
        }
    }

    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:163 ParamFileWriteActionTest.createNormalCommandLine
    fn create_normal_command_line() -> blaze_actions::actions::command_line::CommandLineRef {
        Arc::new(
            CustomCommandLine::builder()
                .add("--flag1")
                .add("--flag2")
                .add_all_with_arg("--flag3", ["value1", "value2"])
                .build(),
        )
    }

    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:93 ParamFileWriteActionTest.testNonExecutableOutput
    #[test]
    fn test_non_executable_output() {
        let f = create_artifacts();
        let action = f.create_parameter_file_write_action(
            NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            create_normal_command_line(),
            false,
        );
        let context = f.action_execution_context();
        execute(&context, &action).unwrap();
        assert!(!f.output_artifact.get_path().is_executable().unwrap());
    }

    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:103 ParamFileWriteActionTest.testExecutableOutput
    #[test]
    fn test_executable_output() {
        let f = create_artifacts();
        let action = f.create_parameter_file_write_action(
            NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            create_normal_command_line(),
            true,
        );
        let context = f.action_execution_context();
        execute(&context, &action).unwrap();
        assert!(f.output_artifact.get_path().is_executable().unwrap());
    }

    // Java: com/google/devtools/build/lib/analysis/actions/ParamFileWriteActionTest.java:113 ParamFileWriteActionTest.testWriteCommandLineWithoutTreeArtifactExpansion
    #[test]
    fn test_write_command_line_without_tree_artifact_expansion() {
        let f = create_artifacts();
        let action = f.create_parameter_file_write_action(
            NestedSetBuilder::empty_set(Order::STABLE_ORDER),
            create_normal_command_line(),
            false,
        );
        let context = f.action_execution_context();
        let action_result = execute(&context, &action).unwrap();
        assert!(action_result.spawn_results().is_empty());
        let output_path = f.output_artifact.get_path();
        let content = blaze_vfs::file_system_utils::read_content_as_latin1(&output_path).unwrap();
        assert_eq!(content.trim(), "--flag1\n--flag2\n--flag3\nvalue1\nvalue2");
    }
}
