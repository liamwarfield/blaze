//! Where the runtime starts and stops the profiler: `BlazeRuntime.initProfiler`,
//! `BlazeRuntime.manageProfiles`, the `ProfilerStartedEvent` and the local
//! `InstrumentationOutput` the profile is written to (decisions.md 2026-11-19, profiling ruling
//! (3): Bazel writes `command.profile.gz` on every command).

use std::io;
use std::sync::Arc;

use blaze_bep::buildeventstream::{BuildEventArtifactUploader, LocalFileType};
use blaze_events::Clock as _;
use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_optdefs::misc::build_event_protocol_options::BuildEventProtocolOptions;
use blaze_options::OptionsParser;
use blaze_options::rc::handler::{HandlerEvent, StoredEventHandler};
use blaze_util::profiler::{Format, ProfilePhase, Profiler, ProfilerTask, ProfilerTaskSet};
use blaze_vfs::{Path, Symlinks};
use parking_lot::Mutex;

use crate::collect_local_resource_usage::CollectLocalResourceUsage;
use crate::command_environment::CommandEnvironment;
use crate::instrumentation_output_factory::{DestinationRelativeTo, InstrumentationOutputEnv};

/// The profiler's clock: Blaze's `BlazeClock` (`blaze_events::JavaClock`), whose `nanoTime`
/// origin the rest of Blaze uses (`blaze_events::ui::nano_time_of`).
// Java: com/google/devtools/build/lib/clock/JavaClock.java:22 JavaClock
pub struct ProfilerClock;

impl blaze_util::profiler::Clock for ProfilerClock {
    fn current_time_millis(&self) -> i64 {
        blaze_events::JavaClock.current_time_millis()
    }

    fn nano_time(&self) -> i64 {
        blaze_events::JavaClock.nano_time()
    }
}

/// Used when instrumentation output is written to a local file.
// Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:27 LocalInstrumentationOutput
pub struct LocalInstrumentationOutput {
    path: Path,
    name: String,
    convenience_name: Option<String>,
    append: Option<bool>,
    internal: Option<bool>,
    create_parent: bool,
}

impl LocalInstrumentationOutput {
    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:35 LocalInstrumentationOutput.<init>
    pub fn new(
        name: impl Into<String>,
        path: Path,
        convenience_name: Option<String>,
        append: Option<bool>,
        internal: Option<bool>,
        create_parent: bool,
    ) -> Self {
        LocalInstrumentationOutput {
            path,
            name: name.into(),
            convenience_name,
            append,
            internal,
            create_parent,
        }
    }

    /// `publish(buildToolLogCollection)`.
    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:51 LocalInstrumentationOutput.publish
    pub fn publish(
        &self,
        build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
    ) {
        build_tool_log_collection.add_local_file(&self.name, self.path.clone());
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:55 LocalInstrumentationOutput.makeConvenienceLink
    pub fn make_convenience_link(&self) -> io::Result<()> {
        if let Some(convenience_name) = &self.convenience_name {
            let link = self
                .path
                .get_parent_directory()
                .expect("parent directory")
                .get_child(convenience_name);
            link.delete()?;
            link.create_symbolic_link_to_fragment(&blaze_vfs::PathFragment::create(
                self.path.get_base_name(),
            ))?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:64 LocalInstrumentationOutput.createOutputStream
    pub fn create_output_stream(&self) -> io::Result<Box<dyn io::Write + Send>> {
        if self.create_parent {
            self.path
                .get_parent_directory()
                .expect("parent directory")
                .create_directory_and_parents()?;
        }
        if let (Some(append), Some(internal)) = (self.append, self.internal) {
            return self.path.get_output_stream_with(append, internal);
        }
        if let Some(append) = self.append {
            return self.path.get_output_stream_with(append, false);
        }
        self.path.get_output_stream()
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:78 LocalInstrumentationOutput.getPathString
    pub fn get_path_string(&self) -> &str {
        self.path.get_path_string()
    }
}

/// Used when instrumentation output is uploaded as a build event artifact while it is written
/// (`--experimental_stream_log_file_uploads`).
///
/// The uploader at Bazel's two sites is `newUploader(env, bepOptions.buildEventUploadStrategy)`:
/// when the profiler starts, before the modules' `beforeCommand`, every strategy gives a
/// `LocalFilesArtifactUploader` (RemoteModule's "remote" factory delegates to it until its
/// `beforeCommand` sets the remote one; an unknown strategy selects the local factory), whose
/// `startUpload` is the interface default, `EMPTY_UPLOAD`: a null output stream and a URI future
/// that failed with `IOException("No available uploader")`.
// Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:30 BuildEventArtifactInstrumentationOutput
pub struct BuildEventArtifactInstrumentationOutput {
    name: String,
    build_event_artifact_uploader: Arc<dyn BuildEventArtifactUploader>,
    /// `uploadContext.uriFuture()` once `createOutputStream` started the upload (`None` until
    /// then): the URI, or the text of the exception the future failed with. The context's
    /// output stream goes to the caller of `createOutputStream`.
    upload_uri: Mutex<Option<Result<String, String>>>,
}

impl BuildEventArtifactInstrumentationOutput {
    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:35 BuildEventArtifactInstrumentationOutput.<init>
    pub fn new(
        name: impl Into<String>,
        build_event_artifact_uploader: Arc<dyn BuildEventArtifactUploader>,
    ) -> Self {
        BuildEventArtifactInstrumentationOutput {
            name: name.into(),
            build_event_artifact_uploader,
            upload_uri: Mutex::new(None),
        }
    }

    /// `buildToolLogCollection.addUriFuture(name, uploadContext.uriFuture())`; panics as Java's
    /// `checkNotNull` throws when the upload never started.
    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:42 BuildEventArtifactInstrumentationOutput.publish
    pub fn publish(
        &self,
        build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
    ) {
        let Some(uri) = self.upload_uri.lock().clone() else {
            panic!(
                "NullPointerException: Cannot publish to buildToolLogCollection if upload never \
                 starts."
            )
        };
        // addUriFuture of the context's (already resolved) future.
        match uri {
            Ok(uri) => build_tool_log_collection.add_uri(&self.name, &uri),
            Err(failure) => build_tool_log_collection.add_failed_uri_future(&self.name, &failure),
        };
    }

    /// `uploadContext = uploader.startUpload(LocalFileType.LOG, null)`; its output stream.
    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:48 BuildEventArtifactInstrumentationOutput.createOutputStream
    pub fn create_output_stream(&self) -> io::Result<Box<dyn io::Write + Send>> {
        let upload_context = self
            .build_event_artifact_uploader
            .start_upload(LocalFileType::Log, None);
        *self.upload_uri.lock() = Some(upload_context.uri.map_err(|e| e.to_string()));
        Ok(upload_context.output_stream)
    }
}

/// Builder for [`BuildEventArtifactInstrumentationOutput`].
// Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:54 BuildEventArtifactInstrumentationOutput.Builder
#[derive(Default)]
pub struct BuildEventArtifactInstrumentationOutputBuilder {
    name: Option<String>,
    uploader: Option<Arc<dyn BuildEventArtifactUploader>>,
}

impl BuildEventArtifactInstrumentationOutputBuilder {
    /// `new BuildEventArtifactInstrumentationOutput.Builder()`.
    pub fn new() -> Self {
        Self::default()
    }

    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:60 BuildEventArtifactInstrumentationOutput.Builder.setName
    pub fn set_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:66 BuildEventArtifactInstrumentationOutput.Builder.setUploader
    pub fn set_uploader(mut self, uploader: Arc<dyn BuildEventArtifactUploader>) -> Self {
        self.uploader = Some(uploader);
        self
    }

    /// A no-op: the output is never written to a local path.
    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:79 BuildEventArtifactInstrumentationOutput.Builder.setCreateParent
    pub fn set_create_parent(self, _create_parent: bool) -> Self {
        self
    }

    /// Panics as Java's `checkNotNull` throws when the name or the uploader is unset (the name is
    /// checked first).
    // Java: com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutput.java:84 BuildEventArtifactInstrumentationOutput.Builder.build
    pub fn build(self) -> BuildEventArtifactInstrumentationOutput {
        let Some(name) = self.name else {
            panic!(
                "NullPointerException: Cannot create BuildEventArtifactInstrumentationOutput without name"
            )
        };
        let Some(uploader) = self.uploader else {
            panic!(
                "NullPointerException: Cannot create BuildEventArtifactInstrumentationOutput without bepUploader"
            )
        };
        BuildEventArtifactInstrumentationOutput::new(name, uploader)
    }
}

/// An `InstrumentationOutput` that a redirecting builder made
/// ([`crate::instrumentation_output_factory::InstrumentationOutputBuilder`]); no Bazel module has one.
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:22 InstrumentationOutput
pub trait RedirectedInstrumentationOutput: Send + Sync {
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:25 InstrumentationOutput.createOutputStream
    fn create_output_stream(&self) -> io::Result<Box<dyn io::Write + Send>>;

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:28 InstrumentationOutput.publish
    fn publish(
        &self,
        build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
    );

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:32 InstrumentationOutput.getPathString
    fn get_path_string(&self) -> Option<&str> {
        None
    }
}

/// `InstrumentationOutput`: where an instrumentation output (the profile) goes.
// Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:22 InstrumentationOutput
pub enum InstrumentationOutput {
    Local(LocalInstrumentationOutput),
    BuildEventArtifact(BuildEventArtifactInstrumentationOutput),
    Redirected(Box<dyn RedirectedInstrumentationOutput>),
}

impl InstrumentationOutput {
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:28 InstrumentationOutput.publish
    pub fn publish(
        &self,
        build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
    ) {
        match self {
            InstrumentationOutput::Local(o) => o.publish(build_tool_log_collection),
            InstrumentationOutput::BuildEventArtifact(o) => o.publish(build_tool_log_collection),
            InstrumentationOutput::Redirected(o) => o.publish(build_tool_log_collection),
        }
    }

    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:25 InstrumentationOutput.createOutputStream
    pub fn create_output_stream(&self) -> io::Result<Box<dyn io::Write + Send>> {
        match self {
            InstrumentationOutput::Local(o) => o.create_output_stream(),
            InstrumentationOutput::BuildEventArtifact(o) => o.create_output_stream(),
            InstrumentationOutput::Redirected(o) => o.create_output_stream(),
        }
    }

    /// The output's path, `None` for an output with no local path.
    // Java: com/google/devtools/build/lib/runtime/InstrumentationOutput.java:32 InstrumentationOutput.getPathString
    pub fn get_path_string(&self) -> Option<&str> {
        match self {
            InstrumentationOutput::Local(o) => Some(o.get_path_string()),
            InstrumentationOutput::BuildEventArtifact(_) => None,
            InstrumentationOutput::Redirected(o) => o.get_path_string(),
        }
    }
}

/// Builder for [`LocalInstrumentationOutput`].
// Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:83 LocalInstrumentationOutput.Builder
#[derive(Default)]
pub struct LocalInstrumentationOutputBuilder {
    name: Option<String>,
    path: Option<Path>,
    convenience_name: Option<String>,
    append: Option<bool>,
    internal: Option<bool>,
    create_parent: bool,
}

impl LocalInstrumentationOutputBuilder {
    /// `new LocalInstrumentationOutput.Builder()`.
    pub fn new() -> Self {
        Self::default()
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:93 LocalInstrumentationOutput.Builder.setName
    pub fn set_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the path to the local instrumentation output.
    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:100 LocalInstrumentationOutput.Builder.setPath
    pub fn set_path(mut self, path: Path) -> Self {
        self.path = Some(path);
        self
    }

    /// Sets the convenience name: a symlink of that name pointing to the output is made by
    /// [`LocalInstrumentationOutput::make_convenience_link`].
    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:111 LocalInstrumentationOutput.Builder.setConvenienceName
    pub fn set_convenience_name(mut self, name: impl Into<String>) -> Self {
        self.convenience_name = Some(name.into());
        self
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:117 LocalInstrumentationOutput.Builder.setAppend
    pub fn set_append(mut self, append: Option<bool>) -> Self {
        self.append = append;
        self
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:123 LocalInstrumentationOutput.Builder.setInternal
    pub fn set_internal(mut self, internal: Option<bool>) -> Self {
        self.internal = internal;
        self
    }

    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:130 LocalInstrumentationOutput.Builder.setCreateParent
    pub fn set_create_parent(mut self, create_parent: bool) -> Self {
        self.create_parent = create_parent;
        self
    }

    /// Panics as Java's `checkNotNull` throws (a `NullPointerException` with its message) when the
    /// name or the path is unset.
    // Java: com/google/devtools/build/lib/runtime/LocalInstrumentationOutput.java:136 LocalInstrumentationOutput.Builder.build
    pub fn build(self) -> LocalInstrumentationOutput {
        let Some(name) = self.name else {
            panic!(
                "NullPointerException: Cannot create LocalInstrumentationOutputBuilder without name"
            )
        };
        let Some(path) = self.path else {
            panic!(
                "NullPointerException: Cannot create LocalInstrumentationOutputBuilder without path"
            )
        };
        LocalInstrumentationOutput::new(
            name,
            path,
            self.convenience_name,
            self.append,
            self.internal,
            self.create_parent,
        )
    }
}

// The factory that makes these outputs: crate::instrumentation_output_factory.

/// `ProfilerStartedEvent`: the profile the command writes, if any.
// Java: com/google/devtools/build/lib/buildtool/buildevent/ProfilerStartedEvent.java:21 ProfilerStartedEvent
#[derive(Clone, Default)]
pub struct ProfilerStartedEvent {
    profile: Option<Arc<InstrumentationOutput>>,
}

impl ProfilerStartedEvent {
    // Java: com/google/devtools/build/lib/buildtool/buildevent/ProfilerStartedEvent.java:29 ProfilerStartedEvent.getProfile
    pub fn get_profile(&self) -> Option<&Arc<InstrumentationOutput>> {
        self.profile.as_ref()
    }
}

/// `BuildSummaryStatsModule.profileEvent`: the command's `ProfilerStartedEvent`, which
/// `BuildSummaryStatsModule.profileStarting` keeps for `buildComplete`.
///
/// PORT: the module's subscriber field; the dispatcher posts here and clears it after the
/// command.
static PROFILE_EVENT: Mutex<Option<ProfilerStartedEvent>> = Mutex::new(None);

/// `storedEventHandler.post(profilerStartedEvent)` reaching
/// `BuildSummaryStatsModule.profileStarting`.
// Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:127 BuildSummaryStatsModule.profileStarting
pub fn profile_starting(event: ProfilerStartedEvent) {
    *PROFILE_EVENT.lock() = Some(event);
}

/// The part of `BuildSummaryStatsModule.buildComplete` that stops the profiler and lists the
/// profile in the build tool logs. Returns the error message to report, if any.
// Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:154 BuildSummaryStatsModule.buildComplete
pub fn stop_and_publish_profile(
    build_tool_log_collection: &mut blaze_buildtool::buildtool::build_result::BuildToolLogCollection,
) -> Option<String> {
    let profile = PROFILE_EVENT
        .lock()
        .as_ref()
        .and_then(|e| e.get_profile().cloned());
    if let Some(profile) = profile {
        // The profiler has to be stopped before `BuildEventServiceModule#afterCommand` is called,
        // especially when it is a bep artifact. An unstopped bep artifact could lead to a deadlock
        // in `BuildEventServiceModule#afterCommand`.
        //
        // We choose to stop profiler here instead of in `BuildSummaryStatsModule#afterCommand` so
        // that no ordering between GoogleBuildSummaryStatsModule and BuildEventServiceModule's
        // `afterCommand`s needs to be assumed. See b/253394502.
        //
        // Stopping the profiler here leads to missing the afterCommand profiles of the other
        // modules in the profile, which is a compromise we are willing to make.
        match Profiler::instance().stop() {
            Ok(()) => profile.publish(build_tool_log_collection),
            Err(e) => return Some(format!("Error while writing profile file: {e}")),
        }
    }
    None
}

/// The dispatcher's `finally`: the profiler might still be running when an exception is thrown
/// before BuildCompleteEvent is emitted or BlazeModule#completeCommand() is called. So we still
/// need to try to stop the profiler here. Returns the error message to report, if any.
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:363 BlazeCommandDispatcher.execExclusively
pub fn stop_and_clear_current() -> Option<String> {
    let profiler_started_event = PROFILE_EVENT.lock().clone().unwrap_or_default();
    let mut error = None;
    let result =
        Profiler::instance()
            .stop()
            .and_then(|()| match profiler_started_event.get_profile() {
                // `getProfile() instanceof LocalInstrumentationOutput profile`.
                Some(profile) => match profile.as_ref() {
                    InstrumentationOutput::Local(profile) => profile.make_convenience_link(),
                    InstrumentationOutput::BuildEventArtifact(_)
                    | InstrumentationOutput::Redirected(_) => Ok(()),
                },
                None => Ok(()),
            });
    if let Err(e) = result {
        error = Some(format!("Error while writing profile file: {e}"));
    }
    Profiler::instance().clear();
    *PROFILE_EVENT.lock() = None;
    error
}

/// Implements automatic profile management: computes the path to write the profile for the
/// current command to, and does garbage collection for profiles from previous commands based on
/// the `--profiles_to_retain` flag. Returns the path this command's profile should be written to.
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:339 BlazeRuntime.manageProfiles
pub fn manage_profiles(dir: &Path, command_id: &str, retention_window: i32) -> io::Result<Path> {
    let prefix = "command-";
    let suffix = ".profile.gz";
    let mut old: Vec<(Path, i64)> = Vec::new();
    for dirent in dir.readdir(Symlinks::Follow)? {
        if dirent.get_name().starts_with(prefix) && dirent.get_name().ends_with(suffix) {
            let path = dir.get_child(dirent.get_name());
            let mtime = path.stat()?.get_last_modified_time();
            old.push((path, mtime));
        }
    }
    // old.sort(Comparator.comparingLong(PathAndMtime::mtime)): a stable sort.
    old.sort_by_key(|(_, mtime)| *mtime);
    let to_remove = (old.len() as i64 - retention_window as i64 + 1).max(0) as usize;
    for (path, _) in old.iter().take(to_remove) {
        path.delete()?;
    }
    let profile_name = format!("{prefix}{command_id}{suffix}");
    Ok(dir.get_child(&profile_name))
}

/// Whether the command records a profile (`tracerEnabled`).
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:363 BlazeCommandDispatcher.execExclusively
pub fn tracer_enabled(
    common_options: &CommonCommandOptions,
    command_name: &str,
    analyzes: bool,
) -> bool {
    use blaze_options::TriState;
    let mut tracer_enabled = false;
    if common_options.enable_tracer == TriState::YES {
        tracer_enabled = true;
    } else if common_options.enable_tracer == TriState::AUTO {
        let command_supports_profile = command_name == "query" || analyzes;
        tracer_enabled = command_supports_profile || common_options.profile_path.is_some();
    }
    tracer_enabled
}

/// Configure profiling based on the provided options.
///
/// `--redirect_local_instrumentation_output_writes` with a redirecting builder: Bazel has none;
/// it warns and writes locally, as here.
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:360 BlazeRuntime.initProfiler
pub fn init_profiler(
    tracer_enabled: bool,
    event_handler: &mut StoredEventHandler,
    options: &OptionsParser,
    env: &CommandEnvironment,
    exec_start_time_nanos: i64,
    wait_time_in_ms: i64,
    release_name: &str,
) -> ProfilerStartedEvent {
    let bep_options = options.get_options::<BuildEventProtocolOptions>();
    let command_options = options
        .get_options::<CommonCommandOptions>()
        .expect("CommonCommandOptions");
    let mut out: Option<Box<dyn io::Write + Send>> = None;
    let mut record_full_profiler_data = command_options.record_full_profiler_data;
    let mut profiled_tasks_builder = ProfilerTaskSet::empty();
    let mut format = Format::JSON_TRACE_FILE_FORMAT;
    let mut profile: Option<Arc<InstrumentationOutput>> = None;
    // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:1645 BlazeRuntime.getInstrumentationOutputFactory
    let factory = env
        .get_runtime()
        .get_instrumentation_output_factory()
        .clone();
    let output_env = InstrumentationOutputEnv::of(env);
    let result: io::Result<()> = (|| {
        if tracer_enabled {
            match &command_options.profile_path {
                None => {
                    let profile_name = "command.profile.gz";
                    format = Format::JSON_TRACE_FILE_COMPRESSED_FORMAT;
                    if bep_options
                        .as_ref()
                        .is_some_and(|o| o.streaming_log_file_uploads)
                    {
                        // newUploader(env, bepOptions.buildEventUploadStrategy): the local
                        // uploader at this point (see BuildEventArtifactInstrumentationOutput).
                        profile = Some(Arc::new(InstrumentationOutput::BuildEventArtifact(
                            factory.create_build_event_artifact_instrumentation_output(
                                profile_name,
                                Arc::new(
                                    blaze_bep::buildeventstream::LocalFilesArtifactUploader::new(),
                                ),
                            ),
                        )));
                    } else if command_options.redirect_local_instrumentation_output_writes {
                        profile = Some(Arc::new(factory.create_instrumentation_output(
                            profile_name,
                            &blaze_vfs::PathFragment::create(profile_name),
                            DestinationRelativeTo::OUTPUT_BASE,
                            &output_env,
                            &mut |m| event_handler.handle(HandlerEvent::warn(m)),
                            None,
                            None,
                        )));
                    } else {
                        let profile_path = manage_profiles(
                            env.get_output_base(),
                            env.get_command_id(),
                            command_options.profiles_to_retain,
                        )?;
                        profile = Some(Arc::new(InstrumentationOutput::Local(
                            factory.create_local_output_with_convenient_name(
                                profile_name,
                                profile_path,
                                /* convenience_name= */ profile_name,
                            ),
                        )));
                    }
                }
                Some(profile_path) => {
                    let profile_path = profile_path.get();
                    format = if profile_path.get_path_string().ends_with(".gz") {
                        Format::JSON_TRACE_FILE_COMPRESSED_FORMAT
                    } else {
                        Format::JSON_TRACE_FILE_FORMAT
                    };
                    profile = Some(Arc::new(factory.create_instrumentation_output(
                        if format == Format::JSON_TRACE_FILE_COMPRESSED_FORMAT {
                            "command.profile.gz"
                        } else {
                            "command.profile.json"
                        },
                        profile_path,
                        DestinationRelativeTo::WORKSPACE_OR_HOME,
                        &output_env,
                        &mut |m| event_handler.handle(HandlerEvent::warn(m)),
                        /* append= */ Some(false),
                        /* internal= */ Some(true),
                    )));
                }
            }
            out = Some(profile.as_ref().unwrap().create_output_stream()?);
            for profiler_task in ProfilerTask::VALUES {
                if !profiler_task.is_vfs()
                    // CRITICAL_PATH corresponds to writing the file.
                    && *profiler_task != ProfilerTask::CRITICAL_PATH
                    && *profiler_task != ProfilerTask::SKYFUNCTION
                {
                    profiled_tasks_builder.add(*profiler_task);
                }
            }
            for task in &command_options.additional_profile_tasks {
                use blaze_options::converters::JavaEnum;
                profiled_tasks_builder
                    .add(ProfilerTask::value_of(task.name()).expect("ProfilerTask constant"));
            }
            if command_options.record_full_profiler_data {
                for t in ProfilerTask::VALUES {
                    profiled_tasks_builder.add(*t);
                }
            }
        } else if command_options.always_profile_slow_operations {
            record_full_profiler_data = false;
            out = None;
            for profiler_task in ProfilerTask::VALUES {
                if profiler_task.collects_slowest_instances() {
                    profiled_tasks_builder.add(*profiler_task);
                }
            }
        }
        let profiled_tasks = profiled_tasks_builder;
        if !profiled_tasks.is_empty() {
            if command_options.slim_profile && command_options.include_primary_output {
                event_handler.handle(HandlerEvent::warn(
                    "Enabling both --slim_profile and \
                     --experimental_profile_include_primary_output: the \"out\" field \
                     will be omitted in merged actions.",
                ));
            }
            let profiler = Profiler::instance();
            let worker_process_metrics_collector =
                blaze_exec::worker::worker_process_metrics::WorkerProcessMetricsCollector::instance(
                );
            worker_process_metrics_collector.set_clock(Arc::new(blaze_events::JavaClock));

            // env.getLocalResourceManager() is the command's new resource manager and
            // env.getSkyframeExecutor().getEvaluator().getInMemoryGraph() the server's graph:
            // here the graph kept from the last command; the command's own are bound when it
            // creates them (see CollectLocalResourceUsage).
            crate::collect_local_resource_usage::set_command_resource_manager(None);
            crate::collect_local_resource_usage::set_skyframe_graph(
                env.get_blaze_workspace()
                    .get_incremental_state()
                    .kept_evaluator()
                    .map(|evaluator| evaluator.in_memory_graph_handle()),
            );
            let clock: Arc<dyn blaze_util::profiler::Clock> = Arc::new(ProfilerClock);
            profiler.start(
                profiled_tasks,
                out.take(),
                Some(format),
                env.get_output_base().get_path_string().to_string(),
                env.get_command_id().to_string(),
                record_full_profiler_data,
                clock.clone(),
                exec_start_time_nanos,
                command_options.slim_profile,
                command_options.include_primary_output,
                command_options.profile_include_target_label,
                command_options.profile_include_target_configuration,
                command_options.always_profile_slow_operations,
                Arc::new(CollectLocalResourceUsage::new(
                    worker_process_metrics_collector,
                    command_options.collect_worker_data_in_profiler,
                    command_options.collect_load_average_in_profiler,
                    command_options.collect_system_network_usage,
                    command_options.collect_resource_estimation,
                    command_options.collect_pressure_stall_indicators,
                    command_options.collect_skyframe_counts,
                    clock,
                )),
                release_name.to_string(),
            )?;
            // Instead of logEvent() we're calling the low level function to pass the timings we
            // took in the launcher. We're setting the INIT phase marker so that it follows
            // immediately the LAUNCH phase.
            let startup_time_nanos = command_options.startup_time * 1000000;
            let wait_time_nanos = wait_time_in_ms * 1000000;
            let client_start_time_nanos =
                exec_start_time_nanos - startup_time_nanos - wait_time_nanos;
            profiler.log_simple_task_duration(
                client_start_time_nanos,
                startup_time_nanos,
                ProfilerTask::PHASE,
                ProfilePhase::LAUNCH.description(),
            );
            if command_options.extract_data_time > 0 {
                profiler.log_simple_task_duration(
                    client_start_time_nanos,
                    command_options.extract_data_time * 1_000_000,
                    ProfilerTask::PHASE,
                    "Extracting Bazel binary",
                );
            }
            if command_options.wait_time > 0 {
                profiler.log_simple_task_duration(
                    client_start_time_nanos,
                    command_options.wait_time * 1_000_000,
                    ProfilerTask::PHASE,
                    "Blocking on busy Bazel server (in client)",
                );
            }
            if wait_time_in_ms > 0 {
                profiler.log_simple_task_duration(
                    client_start_time_nanos + startup_time_nanos,
                    wait_time_in_ms * 1_000_000,
                    ProfilerTask::PHASE,
                    "Blocking on busy Bazel server (in server)",
                );
            }
            profiler.log_simple_task_duration(
                exec_start_time_nanos,
                0,
                ProfilerTask::PHASE,
                ProfilePhase::INIT.description(),
            );
        }
        Ok(())
    })();
    if let Err(e) = result {
        event_handler.handle(HandlerEvent::error(format!(
            "Error while creating profile file: {e}"
        )));
        profile = None;
    }
    ProfilerStartedEvent { profile }
}
