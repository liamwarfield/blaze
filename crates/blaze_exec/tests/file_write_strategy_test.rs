//! Port of `FileWriteStrategyTest`.
// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:53 FileWriteStrategyTest
//
// `@TestParameter` values become one test each. Java's `SpiedFileSystem.createInMemorySpy()` is
// a `FaultInjectingFileSystem` over an `InMemoryFileSystem`; Mockito's
// `when(fileSystem.getOutputStream(outputPath, false, false))` is its
// `get_output_stream_for_close` hook for that path and those arguments.

mod analysis_actions_common;

use std::any::Any;
use std::io::{self, Read, Write};
use std::sync::Arc;

use analysis_actions_common::{NullArtifactOwner, TestContext, null_action_owner};
use blaze_actions::actions::action::{
    AbstractAction, Action, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::analysis::actions::abstract_file_write_action::DeterministicWriter;
use blaze_actions::{ActionKeyContext, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
use blaze_collect::{NestedSetBuilder, Order};
use blaze_exec::actions::ExecException;
use blaze_exec::actions::action_execution::ActionExecutionException;
use blaze_exec::analysis::actions::file_write_action_context::FileWriteActionContext;
use blaze_exec::analysis::actions::file_write_strategy::FileWriteStrategy;
use blaze_protos::failure_details::{execution::Code, failure_detail};
use blaze_util::Fingerprint;
use blaze_util::exit_code::{DetailedExitCode, ExitCode};
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, OutputStream, Path,
    PathFragment,
};

/// `INJECTED_EXCEPTION`: `new IOException("oh no!")`. PORT: Java checks that the cause is this
/// very instance; the port's `ExecException` keeps the cause as its `Throwable.toString()` text,
/// so the tests check that text (root's ruling, 2026-12-23).
fn injected_exception() -> io::Error {
    io::Error::other("oh no!")
}

/// `INJECTED_EXCEPTION.toString()`.
const INJECTED_EXCEPTION_TO_STRING: &str = "java.io.IOException: oh no!";

/// A dummy Action class for use in tests (`ActionsTestUtil.NullAction`; blaze_sky_top's port
/// is above this crate).
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:452 ActionsTestUtil.NullAction
#[derive(Debug)]
struct NullAction {
    base: AbstractAction,
}

impl NullAction {
    /// `new NullAction(outputs...)`: owned by `NULL_ACTION_OWNER`, no inputs.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:469 NullAction.<init>
    fn with_outputs(outputs: Vec<Artifact>) -> NullAction {
        NullAction {
            base: AbstractAction::new(
                null_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                outputs,
            ),
        }
    }
}

impl Action for NullAction {
    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.actions.util.ActionsTestUtil$NullAction"
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:497 NullAction.getMnemonic
    fn get_mnemonic(&self) -> String {
        "Null".to_owned()
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:489 NullAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_string("action");
        Ok(())
    }
}

/// `ActionsTestUtil.DUMMY_ARTIFACT`: the source artifact `/dummy` under an absolute root;
/// `new NullAction()` has it as its output.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:415 ActionsTestUtil.DUMMY_ARTIFACT
fn dummy_artifact() -> Artifact {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    Artifact::new_source_artifact(
        ArtifactRoot::as_source_root(blaze_vfs::Root::absolute_root(&fs)),
        PathFragment::create("/dummy"),
        blaze_actions::ArtifactOwner::NullOwner,
    )
}

/// The fields of the Java test class after `createOutputRoot`.
struct Fixture {
    exec_root: Path,
    output_root: ArtifactRoot,
}

// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:64 FileWriteStrategyTest.createOutputRoot
fn create_output_root(hooks: Hooks) -> Fixture {
    let file_system: FileSystemRef = FaultInjectingFileSystem::new(
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
        hooks,
    );
    // scratch.dir("/execroot")
    let exec_root = file_system.get_path("/execroot");
    exec_root.create_directory_and_parents().unwrap();
    let output_root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["bazel-out"]);
    output_root
        .get_root()
        .as_path()
        .unwrap()
        .create_directory()
        .unwrap();
    Fixture {
        exec_root,
        output_root,
    }
}

impl Fixture {
    // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:147 FileWriteStrategyTest.createActionExecutionContext
    fn create_action_execution_context(&self) -> TestContext {
        TestContext::new(self.exec_root.clone())
    }

    // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:152 FileWriteStrategyTest.createAction
    fn create_action(&self, output_relative_path: &str) -> NullAction {
        // ActionsTestUtil.createArtifactWithRootRelativePath(outputRoot, path)
        NullAction::with_outputs(vec![Artifact::create_derived_artifact(
            self.output_root.clone(),
            self.output_root
                .get_exec_path()
                .get_relative(&PathFragment::create(output_relative_path)),
            ActionLookupKeyRef::new(NullArtifactOwner),
        )])
    }
}

/// The lambda `out -> out.write(content.getBytes(UTF_8))`.
struct ContentWriter(&'static str);

impl DeterministicWriter for ContentWriter {
    fn write_to(&self, out: &mut dyn Write) -> io::Result<()> {
        out.write_all(self.0.as_bytes())
    }
}

// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:71 FileWriteStrategyTest.writeOutputToFile_writesCorrectOutput
fn write_output_to_file_writes_correct_output(content: &'static str) {
    let f = create_output_root(Hooks::default());
    let action = f.create_action("file");

    let _unused = FileWriteStrategy
        .write_output_to_file(
            &action,
            &f.create_action_execution_context(),
            &ContentWriter(content),
            /* make_executable= */ false,
            /* is_remotable= */ false,
        )
        .unwrap();

    // FileSystemUtils.readContent(action.getPrimaryOutput().getPath(), UTF_8)
    let mut read = String::new();
    action
        .get_primary_output()
        .get_path()
        .get_input_stream()
        .unwrap()
        .read_to_string(&mut read)
        .unwrap();
    assert_eq!(read, content);
}

#[test]
fn write_output_to_file_writes_correct_output_empty() {
    write_output_to_file_writes_correct_output("");
}

#[test]
fn write_output_to_file_writes_correct_output_hello() {
    write_output_to_file_writes_correct_output("hello");
}

#[test]
fn write_output_to_file_writes_correct_output_hello_there() {
    write_output_to_file_writes_correct_output("hello there");
}

/// The mock `OutputStream` of `CLOSE_FAILURE`: writes do nothing, `close()` throws
/// `INJECTED_EXCEPTION`.
struct FailingCloseStream;

impl Write for FailingCloseStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl OutputStream for FailingCloseStream {
    fn close(self: Box<Self>) -> io::Result<()> {
        Err(injected_exception())
    }
}

// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:87 FileWriteStrategyTest.FailureMode
#[derive(Clone, Copy)]
enum FailureMode {
    OpenFailure,
    WriteFailure,
    CloseFailure,
}

impl FailureMode {
    /// `setupFileSystem(fileSystem, outputPath)`: the hooks of the spied file system.
    fn setup_file_system(self, output_path: &PathFragment) -> Hooks {
        let output_path = output_path.get_path_string().to_string();
        let answer: fn() -> io::Result<Box<dyn OutputStream>> = match self {
            // when(getOutputStream(outputPath, false, false)).thenThrow(INJECTED_EXCEPTION)
            // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:88 FailureMode.OPEN_FAILURE
            FailureMode::OpenFailure => || Err(injected_exception()),
            // when(getOutputStream(outputPath, false, false)).thenReturn(outputStream)
            // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:101 FailureMode.CLOSE_FAILURE
            FailureMode::CloseFailure => || Ok(Box::new(FailingCloseStream)),
            FailureMode::WriteFailure => return Hooks::default(),
        };
        Hooks {
            get_output_stream_for_close: Some(Box::new(
                move |path: &str, append: bool, internal: bool| {
                    (path == output_path && !append && !internal).then(answer)
                },
            )),
            ..Default::default()
        }
    }
}

impl DeterministicWriter for FailureMode {
    fn write_to(&self, _out: &mut dyn Write) -> io::Result<()> {
        match self {
            // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:97 FailureMode.WRITE_FAILURE.writeTo
            FailureMode::WriteFailure => Err(injected_exception()),
            // Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:114 FailureMode.writeTo
            FailureMode::OpenFailure | FailureMode::CloseFailure => Ok(()),
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:142 FileWriteStrategyTest.getDetailExitCode
fn get_detail_exit_code(e: &ExecException) -> DetailedExitCode {
    // ActionExecutionException.getDetailedExitCode(): DetailedExitCode.of(its failure detail).
    DetailedExitCode::of(
        ActionExecutionException::from_exec_exception(
            e,
            None,
            &NullAction::with_outputs(vec![dummy_artifact()]),
        )
        .get_failure_detail()
        .clone(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/exec/FileWriteStrategyTest.java:118 FileWriteStrategyTest.writeOutputToFile_errorInWriter_returnsFailure
fn write_output_to_file_error_in_writer_returns_failure(failure_mode: FailureMode) {
    // PORT: the hooks are fixed when the file system is made, so the output path
    // (`action.getPrimaryOutput().getPath().asFragment()`) is named before; the assertion
    // checks it is that of the action.
    let output_path = PathFragment::create("/execroot/bazel-out/file");
    let f = create_output_root(failure_mode.setup_file_system(&output_path));
    let action = f.create_action("file");
    assert_eq!(
        action.get_primary_output().get_path().as_fragment(),
        &output_path
    );

    let e = FileWriteStrategy
        .write_output_to_file(
            &action,
            &f.create_action_execution_context(),
            &failure_mode,
            /* make_executable= */ false,
            /* is_remotable= */ false,
        )
        .expect_err("expected EnvironmentalExecException");
    let ExecException::Environmental(environmental) = &e else {
        panic!(
            "expected EnvironmentalExecException, got {}",
            e.get_message()
        );
    };

    assert_eq!(environmental.message, INJECTED_EXCEPTION_TO_STRING);
    let detail_exit_code = get_detail_exit_code(&e);
    assert_eq!(
        detail_exit_code.get_exit_code(),
        ExitCode::LOCAL_ENVIRONMENTAL_ERROR
    );
    let execution_code = match detail_exit_code
        .get_failure_detail()
        .and_then(|d| d.category.as_ref())
    {
        Some(failure_detail::Category::Execution(execution)) => execution.code,
        other => panic!("expected an Execution failure detail, got {other:?}"),
    };
    assert_eq!(execution_code, Code::FileWriteIoException as i32);
}

#[test]
fn write_output_to_file_error_in_writer_returns_failure_open_failure() {
    write_output_to_file_error_in_writer_returns_failure(FailureMode::OpenFailure);
}

#[test]
fn write_output_to_file_error_in_writer_returns_failure_write_failure() {
    write_output_to_file_error_in_writer_returns_failure(FailureMode::WriteFailure);
}

#[test]
fn write_output_to_file_error_in_writer_returns_failure_close_failure() {
    write_output_to_file_error_in_writer_returns_failure(FailureMode::CloseFailure);
}
