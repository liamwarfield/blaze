//! Integration and test seams of `lib/remote`: what the command's setup passes in (the
//! Skyframe graph's delete) and what tests and the replay tool put in place of Java's mocks and
//! of a spawn's action file system. A `None` field is Java's own behaviour; for
//! `remote_output_injector` that is the `checkState` of `RemoteExecutionService.downloadOutputs`
//! (see [`RemoteHooks::inject_remote_file`]).

use std::io;
use std::sync::Arc;
use std::time::SystemTime;

use blaze_vfs::PathFragment;

/// The part of `RemoteActionFileSystem` that `RemoteExecutionService.downloadOutputs` writes
/// to: the metadata of an output that is not downloaded (or is only kept in memory) is injected
/// into the action file system, so that the output metadata store reports a remote file.
// Java: com/google/devtools/build/lib/remote/RemoteActionFileSystem.java:308 RemoteActionFileSystem.injectRemoteFile
pub trait RemoteOutputInjector: Send + Sync {
    /// `injectRemoteFile(path, digest, size, expirationTime, inMemoryOutput)`; `path` is the
    /// absolute path of the output under the exec root.
    fn inject_remote_file(
        &self,
        path: &PathFragment,
        digest: Vec<u8>,
        size: i64,
        expiration_time: SystemTime,
        in_memory_output: bool,
    ) -> io::Result<()>;
}

/// The hooks of one build.
#[derive(Clone, Default)]
pub struct RemoteHooks {
    /// Test seam: where `downloadOutputs` injects the outputs it does not download when the
    /// spawn's context has no `RemoteActionFileSystem` (unit tests, the replay tool). `None`:
    /// Java's `checkState` (every spawn of a command has its action's file system).
    pub remote_output_injector: Option<Arc<dyn RemoteOutputInjector>>,
    /// `env.getSkyframeExecutor().getEvaluator()` as `RemoteOutputChecker
    /// .maybeInvalidateSkyframeValues` uses it: `memoizingEvaluator.delete(predicate)` over the
    /// server's graph, the predicate taking the key's function name. `None`: no graph is kept
    /// (nothing to delete).
    #[allow(clippy::type_complexity)]
    pub skyframe_delete_by_function_name:
        Option<Arc<dyn Fn(Arc<dyn Fn(&str) -> bool + Send + Sync>) + Send + Sync>>,
    /// `env.getEventBus()` as `RemoteActionContextProvider.getRemoteExecutionService` uses it:
    /// `register(remoteExecutionService)`, once, where the service is created. `None`: no
    /// command event bus (the replay tool, unit tests); the service is then on no bus.
    #[allow(clippy::type_complexity)]
    pub register_event_subscriber:
        Option<Arc<dyn Fn(Arc<dyn blaze_events::EventBus>) + Send + Sync>>,
    /// `RemoteModule.setChannelFactory(channelFactory)` (`@VisibleForTesting`): the factory of
    /// the module's gRPC channels. `None`: the module's own (`GoogleAuthUtils.newChannel`).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1428 RemoteModule.setChannelFactory
    pub channel_factory: Option<Arc<dyn ChannelFactory>>,
    /// Test seam: the answer of `Mockito.doAnswer(...).when(remoteExecutionService)
    /// .uploadOutputs(any(), any(), any(), any())` (`RemoteSpawnCacheTest`), which receives
    /// `onUploadComplete` and uploads nothing. `None`: the real method.
    pub upload_outputs_answer: Option<Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>>,
    /// Test seam: an answer of `Mockito.doAnswer(...).when(remoteExecutionService)
    /// .waitForAndReuseOutputs(any(), any())` that ends in `invocation.callRealMethod()`: it runs
    /// first, with the action's spawn. `None`: the real method only.
    #[allow(clippy::type_complexity)]
    pub before_wait_for_and_reuse_outputs:
        Option<Arc<dyn Fn(&dyn blaze_exec::actions::Spawn) + Send + Sync>>,
    /// Test seam: the answer of `Mockito.doThrow(...).when(remoteExecutionService)
    /// .uploadInputsIfNotPresent(any(), anyBoolean())` (`RemoteSpawnRunnerTest`), called instead
    /// of the real method. `None`: the real method.
    #[allow(clippy::type_complexity)]
    pub upload_inputs_if_not_present_answer: Option<
        Arc<
            dyn Fn() -> Result<(), blaze_exec::exec::action_execution_context::SpawnCacheError>
                + Send
                + Sync,
        >,
    >,
}

/// A factory interface for creating a managed channel.
// Java: com/google/devtools/build/lib/remote/ChannelFactory.java:24 ChannelFactory
pub trait ChannelFactory: Send + Sync {
    // Java: com/google/devtools/build/lib/remote/ChannelFactory.java:25 ChannelFactory.newChannel
    fn new_channel(
        &self,
        target: &str,
        proxy: Option<&str>,
        options: &blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions,
        interceptors: Option<Vec<Arc<dyn crate::grpc::channel::ClientInterceptor>>>,
        service_config: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> io::Result<crate::authandtls::google_auth_utils::ManagedChannel>;
}

/// `RemoteModule.channelFactory`'s default: `GoogleAuthUtils.newChannel(...)`.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:162 RemoteModule.channelFactory
pub struct GoogleChannelFactory;

impl ChannelFactory for GoogleChannelFactory {
    fn new_channel(
        &self,
        target: &str,
        proxy: Option<&str>,
        options: &blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions,
        interceptors: Option<Vec<Arc<dyn crate::grpc::channel::ClientInterceptor>>>,
        service_config: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> io::Result<crate::authandtls::google_auth_utils::ManagedChannel> {
        crate::authandtls::google_auth_utils::new_channel(
            target,
            proxy,
            options,
            interceptors,
            service_config,
        )
    }
}

impl RemoteHooks {
    /// No hook provided.
    pub fn new() -> RemoteHooks {
        RemoteHooks::default()
    }

    /// `remoteActionFileSystem.injectRemoteFile(...)`.
    pub fn inject_remote_file(
        &self,
        path: &PathFragment,
        digest: Vec<u8>,
        size: i64,
        expiration_time: SystemTime,
        in_memory_output: bool,
    ) -> io::Result<()> {
        match &self.remote_output_injector {
            Some(injector) => {
                injector.inject_remote_file(path, digest, size, expiration_time, in_memory_output)
            }
            // The spawn has no `RemoteActionFileSystem` (and no injector stands for one):
            // `checkState(actionFileSystem instanceof RemoteActionFileSystem, "expected the
            // ActionFileSystem to be a RemoteActionFileSystem")`.
            // Java: com/google/devtools/build/lib/remote/RemoteExecutionService.java:1238 RemoteExecutionService.downloadOutputs
            None => panic!(
                "IllegalStateException: expected the ActionFileSystem to be a RemoteActionFileSystem"
            ),
        }
    }
}
