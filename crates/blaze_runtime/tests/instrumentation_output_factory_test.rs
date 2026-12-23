//! Port of `src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java`.
//!
//! PORT: Java's test extends `BuildIntegrationTestCase` and takes its `CommandEnvironment` from
//! `runtimeWrapper.newCommand()`. Blaze has no runtime wrapper, and the factory reads only five
//! parts of the environment (`InstrumentationOutputEnv`), so each test builds that view itself:
//! the options from an `OptionsParser` with `CommonCommandOptions` (the wrapper's extra options
//! parsed into it), and the workspace, output base and working directory as directories on the
//! Unix file system inside a temporary directory, as the integration test case keeps them on
//! disk. The working directory is the workspace, as in a command run from the workspace root.
//! Every expected path is taken from those values, as Java takes it from the environment's
//! getters.
//!
//! PORT: the `@TestParameter` methods run their parameter values in a loop inside one test.
//!
//! PORT: Java's `EventHandler` is the factory's `warn` callback (the only event the factory
//! reports is that one warning); the tests collect what it receives.

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:38 InstrumentationOutputFactoryTest

use std::sync::{Arc, Mutex};

use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_options::{OptionsClass, OptionsParser};
use blaze_runtime::instrumentation_output_factory::{
    DestinationRelativeTo, InstrumentationOutputBuilder, InstrumentationOutputEnv,
    InstrumentationOutputFactory, InstrumentationOutputFactoryBuilder, JAVA_IO_TMPDIR,
};
use blaze_runtime::profiler_init::{
    BuildEventArtifactInstrumentationOutputBuilder, InstrumentationOutput,
    LocalInstrumentationOutputBuilder, RedirectedInstrumentationOutput,
};
use blaze_vfs::file_system::FileSystemRef;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};

/// The parts of `runtimeWrapper.newCommand()` the tests read.
struct TestCommand {
    _dir: tempfile::TempDir,
    env: InstrumentationOutputEnv,
    workspace: Path,
    output_base: Path,
    working_directory: Path,
    file_system: FileSystemRef,
}

/// `runtimeWrapper.addOptions(extra_options)` followed by `runtimeWrapper.newCommand()`.
fn new_command(extra_options: &[&str]) -> TestCommand {
    let dir = tempfile::tempdir().unwrap();
    let file_system: FileSystemRef = Arc::new(UnixFileSystem::new(DigestHashFunction::Sha256));
    let root = Path::create(
        PathFragment::create(dir.path().to_str().expect("UTF-8 temporary directory")),
        &file_system,
    );
    let workspace = root.get_relative_str("workspace");
    workspace.create_directory_and_parents().unwrap();
    let output_base = root.get_relative_str("output_base");
    output_base.create_directory_and_parents().unwrap();
    let working_directory = workspace.clone();

    let mut options = OptionsParser::builder()
        .options_classes(&[CommonCommandOptions::class()])
        .build()
        .unwrap();
    options.parse(extra_options).unwrap();

    let env = InstrumentationOutputEnv::new(
        Arc::new(options),
        output_base.clone(),
        Some(workspace.clone()),
        working_directory.clone(),
        file_system.clone(),
    );
    TestCommand {
        _dir: dir,
        env,
        workspace,
        output_base,
        working_directory,
        file_system,
    }
}

/// `LocalInstrumentationOutput.Builder::new`.
fn local_builder_supplier() -> Arc<dyn Fn() -> LocalInstrumentationOutputBuilder + Send + Sync> {
    Arc::new(LocalInstrumentationOutputBuilder::new)
}

/// `BuildEventArtifactInstrumentationOutput.Builder::new`.
fn bep_builder_supplier()
-> Arc<dyn Fn() -> BuildEventArtifactInstrumentationOutputBuilder + Send + Sync> {
    Arc::new(BuildEventArtifactInstrumentationOutputBuilder::new)
}

/// `mock(EventHandler.class)`: ignores what it is given.
fn ignore_warning(_message: &str) {}

/// The local output inside `output`, failing as `isInstanceOf(LocalInstrumentationOutput.class)`
/// does for any other kind.
fn assert_local(output: &InstrumentationOutput) {
    assert!(
        matches!(output, InstrumentationOutput::Local(_)),
        "expected a LocalInstrumentationOutput"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:40 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_cannotCreateFactoryIfLocalSupplierUnset
#[test]
#[should_panic(expected = "NullPointerException")]
fn test_instrumentation_output_factory_cannot_create_factory_if_local_supplier_unset() {
    let mut factory_builder = InstrumentationOutputFactoryBuilder::new();
    factory_builder
        .set_build_event_artifact_instrumentation_output_builder_supplier(bep_builder_supplier());

    factory_builder.build();
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:53 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_cannotCreateFactorIfBepSupplierUnset
#[test]
#[should_panic(expected = "NullPointerException")]
fn test_instrumentation_output_factory_cannot_create_factor_if_bep_supplier_unset() {
    let mut factory_builder = InstrumentationOutputFactoryBuilder::new();
    factory_builder.set_local_instrumentation_output_builder_supplier(local_builder_supplier());

    factory_builder.build();
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:65 InstrumentationOutputFactoryTest.createInstrumentationOutputFactory
fn create_instrumentation_output_factory(
    set_local_temp_logging_dir: bool,
) -> InstrumentationOutputFactory {
    let mut factory_builder = InstrumentationOutputFactoryBuilder::new();
    factory_builder.set_local_instrumentation_output_builder_supplier(local_builder_supplier());
    factory_builder
        .set_build_event_artifact_instrumentation_output_builder_supplier(bep_builder_supplier());
    if set_local_temp_logging_dir {
        factory_builder.set_local_temp_logging_dir_path_str("/tmp");
    }
    factory_builder.build()
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:80 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_successfullyCreateLocalOutputWithConvenientLink
#[test]
fn test_instrumentation_output_factory_successfully_create_local_output_with_convenient_link() {
    let output_factory =
        create_instrumentation_output_factory(/* set_local_temp_logging_dir= */ false);

    let env = new_command(&[]);
    // The method's return type is LocalInstrumentationOutput, which is what Java's
    // isInstanceOf checks.
    let output = output_factory.create_local_output_with_convenient_name(
        /* name= */ "output",
        env.workspace.get_relative_str("output-file"),
        /* convenience_name= */ "link-to-output",
    );

    output.make_convenience_link().unwrap();
    assert!(
        env.workspace
            .get_relative_str("link-to-output")
            .is_symbolic_link()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:98 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_localRelativeToOutputBase
#[test]
fn test_instrumentation_output_factory_local_relative_to_output_base() {
    let output_factory =
        create_instrumentation_output_factory(/* set_local_temp_logging_dir= */ false);

    let env = new_command(&[]);
    let output = output_factory.create_instrumentation_output(
        /* name= */ "output-baseoutput",
        &PathFragment::create("output-baseoutput"),
        DestinationRelativeTo::OUTPUT_BASE,
        &env.env,
        &mut ignore_warning,
        /* append= */ None,
        /* internal= */ None,
    );

    assert_local(&output);
    assert_eq!(
        output.get_path_string(),
        Some(
            env.output_base
                .get_relative_str("output-baseoutput")
                .get_path_string()
        )
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:119 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_localAbsolutePath
#[test]
fn test_instrumentation_output_factory_local_absolute_path() {
    let output_factory =
        create_instrumentation_output_factory(/* set_local_temp_logging_dir= */ false);

    let env = new_command(&[]);
    let output = output_factory.create_instrumentation_output(
        /* name= */ "output-absolute",
        &PathFragment::create("/tmp/absolute-path-output"),
        DestinationRelativeTo::WORKSPACE_OR_HOME,
        &env.env,
        &mut ignore_warning,
        /* append= */ None,
        /* internal= */ None,
    );

    assert_local(&output);
    assert_eq!(
        output.get_path_string(),
        Some(
            Path::create(
                PathFragment::create("/tmp/absolute-path-output"),
                &env.file_system
            )
            .get_path_string()
        )
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:141 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_localRelativePath
#[test]
fn test_instrumentation_output_factory_local_relative_path() {
    for relative_to in [
        DestinationRelativeTo::WORKSPACE_OR_HOME,
        DestinationRelativeTo::WORKING_DIRECTORY_OR_HOME,
    ] {
        let output_factory =
            create_instrumentation_output_factory(/* set_local_temp_logging_dir= */ false);

        let env = new_command(&[]);
        let output = output_factory.create_instrumentation_output(
            /* name= */ "output-relative",
            &PathFragment::create("relative-output"),
            relative_to,
            &env.env,
            &mut ignore_warning,
            /* append= */ None,
            /* internal= */ None,
        );

        assert_local(&output);
        let base = if relative_to == DestinationRelativeTo::WORKSPACE_OR_HOME {
            &env.workspace
        } else {
            &env.working_directory
        };
        assert_eq!(
            output.get_path_string(),
            Some(base.get_relative_str("relative-output").get_path_string()),
            "{relative_to:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:170 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_localRelativeToTempLogging
#[test]
fn test_instrumentation_output_factory_local_relative_to_temp_logging() {
    for set_local_temp_logging_dir in [false, true] {
        let output_factory = create_instrumentation_output_factory(set_local_temp_logging_dir);

        let env = new_command(&[]);
        let output = output_factory.create_instrumentation_output(
            /* name= */ "output-relative",
            &PathFragment::create("relative-output"),
            DestinationRelativeTo::TEMP_LOGGING_DIRECTORY,
            &env.env,
            &mut ignore_warning,
            /* append= */ None,
            /* internal= */ None,
        );

        assert_local(&output);
        let expected_output_base_dir = if set_local_temp_logging_dir {
            "/tmp"
        } else {
            JAVA_IO_TMPDIR
        };
        assert_eq!(
            output.get_path_string(),
            Some(format!("{expected_output_base_dir}/relative-output").as_str()),
            "set_local_temp_logging_dir={set_local_temp_logging_dir}"
        );
    }
}

/// `mock(InstrumentationOutput.class)`: an output that does nothing. Not zero-sized, so its box
/// has an address of its own that identifies it.
struct FakeRedirectInstrumentationOutput {
    _not_zero_sized: u8,
}

impl RedirectedInstrumentationOutput for FakeRedirectInstrumentationOutput {
    fn create_output_stream(&self) -> std::io::Result<Box<dyn std::io::Write + Send>> {
        Ok(Box::new(std::io::sink()))
    }

    fn publish(
        &self,
        _build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
    ) {
    }
}

/// The anonymous `InstrumentationOutputBuilder` whose `build` returns the one fake output.
// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:211 InstrumentationOutputFactoryTest$1
struct FakeRedirectInstrumentationBuilder {
    fake_redirect_instrumentation_output:
        Arc<Mutex<Option<Box<dyn RedirectedInstrumentationOutput>>>>,
}

impl InstrumentationOutputBuilder for FakeRedirectInstrumentationBuilder {
    // Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:214 InstrumentationOutputFactoryTest$1.setName
    fn set_name(&mut self, _name: &str) {}

    // Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:220 InstrumentationOutputFactoryTest$1.setCreateParent
    fn set_create_parent(&mut self, _create_parent: bool) {}

    // Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:225 InstrumentationOutputFactoryTest$1.build
    fn build(self: Box<Self>) -> InstrumentationOutput {
        InstrumentationOutput::Redirected(
            self.fake_redirect_instrumentation_output
                .lock()
                .unwrap()
                .take()
                .expect("the fake output is built once"),
        )
    }
}

/// The address of the output a box holds.
fn data_address(output: &dyn RedirectedInstrumentationOutput) -> *const () {
    output as *const dyn RedirectedInstrumentationOutput as *const ()
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:192 InstrumentationOutputFactoryTest.testInstrumentationOutputFactory_successfulFactoryCreation
#[test]
fn test_instrumentation_output_factory_successful_factory_creation() {
    for inject_redirect_output_builder_supplier in [false, true] {
        for create_redirect_output in [false, true] {
            successful_factory_creation(
                inject_redirect_output_builder_supplier,
                create_redirect_output,
            );
        }
    }
}

fn successful_factory_creation(
    inject_redirect_output_builder_supplier: bool,
    create_redirect_output: bool,
) {
    let case = format!(
        "inject_redirect_output_builder_supplier={inject_redirect_output_builder_supplier}, \
         create_redirect_output={create_redirect_output}"
    );
    let extra_options: &[&str] = if create_redirect_output {
        &["--redirect_local_instrumentation_output_writes"]
    } else {
        &[]
    };
    let env = new_command(extra_options);

    let mut factory_builder = InstrumentationOutputFactoryBuilder::new();
    factory_builder.set_local_instrumentation_output_builder_supplier(local_builder_supplier());
    factory_builder
        .set_build_event_artifact_instrumentation_output_builder_supplier(bep_builder_supplier());

    let fake_redirect_instrumentation_output: Box<dyn RedirectedInstrumentationOutput> =
        Box::new(FakeRedirectInstrumentationOutput { _not_zero_sized: 0 });
    let fake_address = data_address(fake_redirect_instrumentation_output.as_ref());
    let fake_slot = Arc::new(Mutex::new(Some(fake_redirect_instrumentation_output)));
    if inject_redirect_output_builder_supplier {
        let fake_slot = fake_slot.clone();
        factory_builder.set_redirect_instrumentation_output_builder_supplier(Arc::new(
            move || -> Box<dyn InstrumentationOutputBuilder> {
                Box::new(FakeRedirectInstrumentationBuilder {
                    fake_redirect_instrumentation_output: fake_slot.clone(),
                })
            },
        ));
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java:236 InstrumentationOutputFactoryTest$2
    let mut warning_events: Vec<String> = Vec::new();
    let mut event_handler = |message: &str| warning_events.push(message.to_owned());

    let output_factory = factory_builder.build();
    let instrumentation_output = output_factory.create_instrumentation_output(
        /* name= */ "local",
        /* destination= */ &PathFragment::create("/file"),
        DestinationRelativeTo::WORKSPACE_OR_HOME,
        &env.env,
        &mut event_handler,
        /* append= */ None,
        /* internal= */ None,
    );

    // A non-local output only when the redirect builder supplier is given and the redirect is
    // asked for; a local output in every other case.
    if create_redirect_output && inject_redirect_output_builder_supplier {
        match &instrumentation_output {
            InstrumentationOutput::Redirected(output) => {
                assert_eq!(data_address(output.as_ref()), fake_address, "{case}")
            }
            _ => panic!("expected the fake redirect output ({case})"),
        }
    } else {
        assert!(
            matches!(instrumentation_output, InstrumentationOutput::Local(_)),
            "expected a LocalInstrumentationOutput ({case})"
        );
    }

    // A redirect asked for without its builder supplier gets one warning.
    if create_redirect_output && !inject_redirect_output_builder_supplier {
        assert_eq!(
            warning_events,
            vec![
                "Redirecting to write Instrumentation Output on a different machine is not \
                 supported. Defaulting to writing output locally."
                    .to_owned()
            ],
            "{case}"
        );
    } else {
        assert!(warning_events.is_empty(), "{case}: {warning_events:?}");
    }
    // mock(BuildEventArtifactUploader.class): any uploader; the local one.
    let _bep_output = output_factory.create_build_event_artifact_instrumentation_output(
        /* name= */ "bep",
        Arc::new(blaze_bep::buildeventstream::LocalFilesArtifactUploader::new()),
    );
}
