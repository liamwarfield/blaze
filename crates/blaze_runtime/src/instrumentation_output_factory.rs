//! `InstrumentationOutputFactory`: makes the outputs instrumentation writes (the profile, the
//! Starlark CPU profile, thread dumps, the command log) by where their destination is relative
//! to.

use std::sync::Arc;

use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_vfs::{FileSystemRef, Path, PathFragment};

use crate::command_environment::CommandEnvironment;
use crate::options_result::OptionsParsingResult;
use crate::profiler_init::{
    BuildEventArtifactInstrumentationOutput, BuildEventArtifactInstrumentationOutputBuilder,
    InstrumentationOutput, LocalInstrumentationOutput, LocalInstrumentationOutputBuilder,
};

/// `Supplier<LocalInstrumentationOutput.Builder>`.
pub type LocalInstrumentationOutputBuilderSupplier =
    Arc<dyn Fn() -> LocalInstrumentationOutputBuilder + Send + Sync>;

/// `Supplier<BuildEventArtifactInstrumentationOutput.Builder>`.
pub type BuildEventArtifactInstrumentationOutputBuilderSupplier =
    Arc<dyn Fn() -> BuildEventArtifactInstrumentationOutputBuilder + Send + Sync>;

/// `Supplier<InstrumentationOutputBuilder>`.
pub type RedirectInstrumentationOutputBuilderSupplier =
    Arc<dyn Fn() -> Box<dyn InstrumentationOutputBuilder> + Send + Sync>;

/// The value of `StandardSystemProperty.JAVA_IO_TMPDIR`, the default temporary logging
/// directory.
///
/// PORT: the server JVM's `java.io.tmpdir`. The Bazel client gives the server no
/// `-Djava.io.tmpdir` (src/main/cpp has none), and the oracle's JDK reports `/tmp` with and
/// without `TMPDIR` set (2026-12-22).
pub const JAVA_IO_TMPDIR: &str = "/tmp";

/// `InstrumentationOutputBuilder`: builds an `InstrumentationOutput` that a module writes
/// somewhere other than the local file system (`--redirect_local_instrumentation_output_writes`).
/// No Bazel module installs one; tests do.
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:22 InstrumentationOutputBuilder
pub trait InstrumentationOutputBuilder: Send {
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:25 InstrumentationOutputBuilder.setName
    fn set_name(&mut self, name: &str);

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:32 InstrumentationOutputBuilder.setDestination
    fn set_destination(&mut self, _destination: &PathFragment) {}

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:38 InstrumentationOutputBuilder.setDestinationRelatedToType
    fn set_destination_related_to_type(&mut self, _related_to_type: DestinationRelativeTo) {}

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:45 InstrumentationOutputBuilder.setOptions
    fn set_options(&mut self, _options: &Arc<OptionsParsingResult>) {}

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:51 InstrumentationOutputBuilder.setCreateParent
    fn set_create_parent(&mut self, create_parent: bool);

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputBuilder.java:54 InstrumentationOutputBuilder.build
    fn build(self: Box<Self>) -> InstrumentationOutput;
}

/// Defines types of directory the `InstrumentationOutput` path is relative to.
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:78 InstrumentationOutputFactory.DestinationRelativeTo
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationRelativeTo {
    /// Output is relative to the bazel workspace or user's home directory.
    WORKSPACE_OR_HOME,
    /// Output is relative to user's current working or home directory.
    WORKING_DIRECTORY_OR_HOME,
    /// Output is relative to the `output_base` directory.
    OUTPUT_BASE,
    /// Output is relative to the factory's temporary logging directory.
    TEMP_LOGGING_DIRECTORY,
}

/// The parts of the `CommandEnvironment` that `createInstrumentationOutput` reads.
///
/// PORT: Java passes the environment itself; the thread dump task, which runs on its own
/// thread after the command's environment is borrowed elsewhere, keeps this view instead
/// (Java's task keeps `env`, ThreadDumpModule.java:178).
#[derive(Clone)]
pub struct InstrumentationOutputEnv {
    options: Arc<OptionsParsingResult>,
    output_base: Path,
    workspace: Option<Path>,
    working_directory: Path,
    file_system: FileSystemRef,
}

impl InstrumentationOutputEnv {
    /// A view from its parts. Java's tests read them from the environment of
    /// `BlazeRuntimeWrapper.newCommand()`, which Blaze does not have.
    pub fn new(
        options: Arc<OptionsParsingResult>,
        output_base: Path,
        workspace: Option<Path>,
        working_directory: Path,
        file_system: FileSystemRef,
    ) -> Self {
        InstrumentationOutputEnv {
            options,
            output_base,
            workspace,
            working_directory,
            file_system,
        }
    }

    /// The view of `env`.
    pub fn of(env: &CommandEnvironment) -> Self {
        InstrumentationOutputEnv {
            options: env.get_options().clone(),
            output_base: env.get_output_base().clone(),
            workspace: env.get_workspace().cloned(),
            working_directory: env.get_working_directory().clone(),
            file_system: env.get_runtime().get_file_system().clone(),
        }
    }
}

/// Makes `LocalInstrumentationOutput`s, build-event-artifact outputs and, when a module gave a
/// builder for it, redirected outputs.
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:29 InstrumentationOutputFactory
pub struct InstrumentationOutputFactory {
    local_instrumentation_output_builder_supplier: LocalInstrumentationOutputBuilderSupplier,
    build_event_artifact_instrumentation_output_builder_supplier:
        BuildEventArtifactInstrumentationOutputBuilderSupplier,
    redirect_instrumentation_output_builder_supplier:
        Option<RedirectInstrumentationOutputBuilderSupplier>,
    local_temp_logging_dir_path_str: String,
}

impl InstrumentationOutputFactory {
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:41 InstrumentationOutputFactory.<init>
    fn new(
        local_instrumentation_output_builder_supplier: LocalInstrumentationOutputBuilderSupplier,
        build_event_artifact_instrumentation_output_builder_supplier: BuildEventArtifactInstrumentationOutputBuilderSupplier,
        redirect_instrumentation_output_builder_supplier: Option<
            RedirectInstrumentationOutputBuilderSupplier,
        >,
        local_temp_logging_dir_path_str: String,
    ) -> Self {
        InstrumentationOutputFactory {
            local_instrumentation_output_builder_supplier,
            build_event_artifact_instrumentation_output_builder_supplier,
            redirect_instrumentation_output_builder_supplier,
            local_temp_logging_dir_path_str,
        }
    }

    /// Creates a [`LocalInstrumentationOutput`] at `path`, whose
    /// [`LocalInstrumentationOutput::make_convenience_link`] makes a symlink named
    /// `convenience_name`, in the same directory, pointing to it.
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:65 InstrumentationOutputFactory.createLocalOutputWithConvenientName
    pub fn create_local_output_with_convenient_name(
        &self,
        name: &str,
        path: Path,
        convenience_name: &str,
    ) -> LocalInstrumentationOutput {
        (self.local_instrumentation_output_builder_supplier)()
            .set_name(name)
            .set_path(path)
            .set_convenience_name(convenience_name)
            .build()
    }

    /// The overload without `createParent` (false).
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:96 InstrumentationOutputFactory.createInstrumentationOutput
    pub fn create_instrumentation_output(
        &self,
        name: &str,
        destination: &PathFragment,
        destination_relative_to: DestinationRelativeTo,
        env: &InstrumentationOutputEnv,
        warn: &mut dyn FnMut(&str),
        append: Option<bool>,
        internal: Option<bool>,
    ) -> InstrumentationOutput {
        self.create_instrumentation_output_with_create_parent(
            name,
            destination,
            destination_relative_to,
            env,
            warn,
            append,
            internal,
            /* create_parent= */ false,
        )
    }

    /// Creates a [`LocalInstrumentationOutput`], or a redirected output when
    /// `--redirect_local_instrumentation_output_writes` is set and a redirecting builder was
    /// given; without one that flag only gets a warning and the output stays local.
    ///
    /// PORT: `eventHandler` is `warn`, the one event the method reports: Blaze's callers hold
    /// two kinds of handler (the reporter and the dispatcher's stored handler).
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:128 InstrumentationOutputFactory.createInstrumentationOutput
    pub fn create_instrumentation_output_with_create_parent(
        &self,
        name: &str,
        destination: &PathFragment,
        destination_relative_to: DestinationRelativeTo,
        env: &InstrumentationOutputEnv,
        warn: &mut dyn FnMut(&str),
        append: Option<bool>,
        internal: Option<bool>,
        create_parent: bool,
    ) -> InstrumentationOutput {
        let is_redirect = env
            .options
            .get_options::<CommonCommandOptions>()
            .unwrap_or_else(|| panic!("NullPointerException: CommonCommandOptions"))
            .redirect_local_instrumentation_output_writes;
        if is_redirect {
            if let Some(supplier) = &self.redirect_instrumentation_output_builder_supplier {
                let mut builder = supplier();
                builder.set_name(name);
                builder.set_destination(destination);
                builder.set_destination_related_to_type(destination_relative_to);
                builder.set_options(&env.options);
                builder.set_create_parent(create_parent);
                return builder.build();
            }
            warn(
                "Redirecting to write Instrumentation Output on a different machine is not \
                 supported. Defaulting to writing output locally.",
            );
        }
        // The flag converter turns a leading `~/` into the home directory, so the destination
        // is absolute or relative to the output base, the workspace, the working directory or
        // the temporary logging directory.
        let base = match destination_relative_to {
            DestinationRelativeTo::OUTPUT_BASE => env.output_base.clone(),
            DestinationRelativeTo::WORKSPACE_OR_HOME => match &env.workspace {
                Some(workspace) => workspace.clone(),
                // env.getWorkspace() is null outside a workspace; Java fails on getRelative.
                None => panic!(
                    "java.lang.NullPointerException: Cannot invoke \"com.google.devtools.build.lib.vfs.Path.getRelative(com.google.devtools.build.lib.vfs.PathFragment)\""
                ),
            },
            DestinationRelativeTo::WORKING_DIRECTORY_OR_HOME => env.working_directory.clone(),
            DestinationRelativeTo::TEMP_LOGGING_DIRECTORY => Path::create(
                PathFragment::create(&self.local_temp_logging_dir_path_str),
                &env.file_system,
            ),
        };
        let local_output_path = base.get_relative(destination);
        InstrumentationOutput::Local(
            (self.local_instrumentation_output_builder_supplier)()
                .set_name(name)
                .set_path(local_output_path)
                .set_append(append)
                .set_internal(internal)
                .set_create_parent(create_parent)
                .build(),
        )
    }

    /// PORT: Java's second parameter, the `BuildEventArtifactUploader`, is not taken: Blaze has
    /// no uploader type, and every uploader at the pin starts this output's upload as
    /// `EMPTY_UPLOAD` (see [`crate::profiler_init::BuildEventArtifactInstrumentationOutput`]).
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:180 InstrumentationOutputFactory.createBuildEventArtifactInstrumentationOutput
    pub fn create_build_event_artifact_instrumentation_output(
        &self,
        name: &str,
    ) -> BuildEventArtifactInstrumentationOutput {
        (self.build_event_artifact_instrumentation_output_builder_supplier)()
            .set_name(name)
            .build()
    }
}

/// Builder for [`InstrumentationOutputFactory`].
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:190 InstrumentationOutputFactory.Builder
#[derive(Default)]
pub struct InstrumentationOutputFactoryBuilder {
    local_instrumentation_output_builder_supplier:
        Option<LocalInstrumentationOutputBuilderSupplier>,
    build_event_artifact_instrumentation_output_builder_supplier:
        Option<BuildEventArtifactInstrumentationOutputBuilderSupplier>,
    redirect_instrumentation_output_builder_supplier:
        Option<RedirectInstrumentationOutputBuilderSupplier>,
    local_temp_logging_dir_path_str: Option<String>,
}

impl InstrumentationOutputFactoryBuilder {
    /// `new InstrumentationOutputFactory.Builder()`.
    pub fn new() -> Self {
        Self::default()
    }

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:204 InstrumentationOutputFactory.Builder.setLocalInstrumentationOutputBuilderSupplier
    pub fn set_local_instrumentation_output_builder_supplier(
        &mut self,
        supplier: LocalInstrumentationOutputBuilderSupplier,
    ) -> &mut Self {
        self.local_instrumentation_output_builder_supplier = Some(supplier);
        self
    }

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:211 InstrumentationOutputFactory.Builder.setBuildEventArtifactInstrumentationOutputBuilderSupplier
    pub fn set_build_event_artifact_instrumentation_output_builder_supplier(
        &mut self,
        supplier: BuildEventArtifactInstrumentationOutputBuilderSupplier,
    ) -> &mut Self {
        self.build_event_artifact_instrumentation_output_builder_supplier = Some(supplier);
        self
    }

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:220 InstrumentationOutputFactory.Builder.setRedirectInstrumentationOutputBuilderSupplier
    pub fn set_redirect_instrumentation_output_builder_supplier(
        &mut self,
        supplier: RedirectInstrumentationOutputBuilderSupplier,
    ) -> &mut Self {
        self.redirect_instrumentation_output_builder_supplier = Some(supplier);
        self
    }

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:228 InstrumentationOutputFactory.Builder.setLocalTempLoggingDirPathStr
    pub fn set_local_temp_logging_dir_path_str(&mut self, path: &str) -> &mut Self {
        self.local_temp_logging_dir_path_str = Some(path.to_owned());
        self
    }

    /// Panics as Java's `checkNotNull` throws when either the local or the build-event-artifact
    /// builder supplier is unset.
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:233 InstrumentationOutputFactory.Builder.build
    pub fn build(&self) -> InstrumentationOutputFactory {
        let Some(local) = self.local_instrumentation_output_builder_supplier.clone() else {
            panic!(
                "NullPointerException: Cannot create InstrumentationOutputFactory without localOutputBuilderSupplier"
            )
        };
        let Some(bep) = self
            .build_event_artifact_instrumentation_output_builder_supplier
            .clone()
        else {
            panic!(
                "NullPointerException: Cannot create InstrumentationOutputFactory without bepOutputBuilderSupplier"
            )
        };
        InstrumentationOutputFactory::new(
            local,
            bep,
            self.redirect_instrumentation_output_builder_supplier
                .clone(),
            self.local_temp_logging_dir_path_str
                .clone()
                .unwrap_or_else(|| JAVA_IO_TMPDIR.to_owned()),
        )
    }
}
