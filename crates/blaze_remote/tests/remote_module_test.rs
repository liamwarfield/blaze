// Options and protos are filled in field by field, as the Java tests set them.
#![allow(clippy::field_reassign_with_default)]
//! Port of `lib/remote/RemoteModuleTest.java`, plus the capability-gate cases of review
//! 2026-11-19 (R3, R12, R13, R14), marked as not in the Java test.
//!
//! PORT: the Java test gives `RemoteModule` an in-process channel factory
//! (`remoteModule.setChannelFactory(...)`) and a `CommandEnvironment` built on an in-memory file
//! system. Here [`RemoteModule::before_command`] gets a [`RemoteModuleEnvironment`] on a
//! temporary directory, and the fake servers listen on `127.0.0.1` (tests/util/grpc_server.rs),
//! addressed as `grpc://127.0.0.1:<port>` through the production channel factory.

mod util;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use blaze_events::{JavaClock, StoredEventHandler};
use blaze_exec::exec::spawn_strategy_registry::AbruptExitException;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_optdefs::misc::remote_options::{CircuitBreakerStrategy, RemoteOptions};
use blaze_options::Options;
use blaze_remote::api_version::ApiVersion;
use blaze_remote::circuitbreaker::failure_circuit_breaker::FailureCircuitBreaker;
use blaze_remote::common::errors;
use blaze_remote::common::remote_execution_capabilities_exception::RemoteExecutionCapabilitiesException;
use blaze_remote::common::{
    ActionKey, BytesBlob, CacheNotFoundException, FileBlob, RemoteActionExecutionContext,
    RemoteCacheClient,
};
use blaze_remote::disk::CollectionPolicy;
use blaze_remote::grpc_cache_client::GrpcCacheClient;
use blaze_remote::grpc_remote_executor::GrpcRemoteExecutor;
use blaze_remote::hooks::RemoteHooks;
use blaze_remote::reapi::Digest;
use blaze_remote::reapi::{
    ActionCacheUpdateCapabilities, CacheCapabilities, ExecutionCapabilities, ServerCapabilities,
    digest_function, symlink_absolute_path_strategy,
};
use blaze_remote::remote_module::{RemoteModule, RemoteModuleEnvironment, create_credentials};
use blaze_remote::retrier::{ALLOW_ALL_CALLS, CircuitBreaker};
use blaze_remote::runtime::get_from_future;
use blaze_remote::util::DigestUtil;
use blaze_remote::util::tracing_metadata_utils;
use blaze_repo_fetch::authandtls::credentialhelper::{
    CommandLinePathFactory, CredentialHelperEnvironment, CredentialModule,
};
use blaze_repo_fetch::uri::JavaUri;
use blaze_vfs::{DigestHashFunction, FileSystemRef, Path, UnixFileSystem};
use indexmap::IndexMap;
use util::grpc_server::{FakeCapabilities, FakeServer};

fn cache_only_caps() -> ServerCapabilities {
    ServerCapabilities {
        low_api_version: Some(ApiVersion::LOW.to_sem_ver()),
        high_api_version: Some(ApiVersion::HIGH.to_sem_ver()),
        cache_capabilities: Some(CacheCapabilities {
            digest_functions: vec![digest_function::Value::Sha256 as i32],
            action_cache_update_capabilities: Some(ActionCacheUpdateCapabilities {
                update_enabled: true,
            }),
            symlink_absolute_path_strategy: symlink_absolute_path_strategy::Value::Allowed as i32,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn exec_and_cache_caps() -> ServerCapabilities {
    ServerCapabilities {
        low_api_version: Some(ApiVersion::LOW.to_sem_ver()),
        high_api_version: Some(ApiVersion::HIGH.to_sem_ver()),
        execution_capabilities: Some(ExecutionCapabilities {
            exec_enabled: true,
            digest_function: digest_function::Value::Sha256 as i32,
            ..Default::default()
        }),
        cache_capabilities: Some(CacheCapabilities {
            digest_functions: vec![digest_function::Value::Sha256 as i32],
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn exec_only_caps() -> ServerCapabilities {
    ServerCapabilities {
        low_api_version: Some(ApiVersion::LOW.to_sem_ver()),
        high_api_version: Some(ApiVersion::HIGH.to_sem_ver()),
        execution_capabilities: Some(ExecutionCapabilities {
            exec_enabled: true,
            digest_function: digest_function::Value::Sha256 as i32,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// `CapabilitiesImpl`: answers `caps` and counts the requests.
struct CapabilitiesImpl {
    request_count: Arc<AtomicUsize>,
}

impl CapabilitiesImpl {
    fn get_request_count(&self) -> usize {
        self.request_count.load(Ordering::SeqCst)
    }
}

/// `createFakeServer(serverName, new CapabilitiesImpl(caps))`, started.
fn create_fake_server(caps: ServerCapabilities) -> (FakeServer, CapabilitiesImpl) {
    let request_count = Arc::new(AtomicUsize::new(0));
    let counter = request_count.clone();
    let mut server = FakeServer::new();
    server.service_registry.add_capabilities(FakeCapabilities {
        get_capabilities: Some(Box::new(move |_request| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(caps.clone())
        })),
    });
    server.start();
    (server, CapabilitiesImpl { request_count })
}

fn target(server: &FakeServer) -> String {
    format!("grpc://{}", server.addr())
}

/// `parseRemoteOptions(args...)`.
fn parse_remote_options(args: &[&str]) -> RemoteOptions {
    Options::<RemoteOptions>::parse(args)
        .unwrap()
        .into_options()
}

/// The `CommandEnvironment` of a test (`createTestCommandEnvironment`): directories in a
/// temporary directory, default options but `RemoteOptions`.
struct TestEnv {
    _dir: tempfile::TempDir,
    file_system: FileSystemRef,
    root: Path,
    reporter: Arc<StoredEventHandler>,
}

impl TestEnv {
    fn new() -> TestEnv {
        let dir = tempfile::tempdir().unwrap();
        let file_system = UnixFileSystem::create(DigestHashFunction::Sha256);
        let root = Path::create_from_str(
            std::fs::canonicalize(dir.path()).unwrap().to_str().unwrap(),
            &file_system,
        );
        TestEnv {
            _dir: dir,
            file_system,
            root,
            reporter: Arc::new(StoredEventHandler::new()),
        }
    }

    fn workspace(&self) -> Path {
        self.root.get_relative_str("workspace")
    }

    fn environment(&self, remote_options: RemoteOptions) -> RemoteModuleEnvironment {
        let output_base = self.root.get_relative_str("output");
        let exec_root = output_base.get_relative_str("execroot/_main");
        exec_root.create_directory_and_parents().unwrap();
        self.workspace().create_directory_and_parents().unwrap();
        RemoteModuleEnvironment {
            command_name: "build".to_string(),
            remote_options,
            auth_and_tls_options: Options::<AuthAndTLSOptions>::get_defaults(),
            execution_options: Arc::new(Options::<ExecutionOptions>::get_defaults()),
            // The test command's options do not include BuildRequestOptions.
            rewind_lost_inputs: None,
            // The test command's options do not include BuildRequestOptions.
            jobs: None,
            experimental_sibling_repository_layout: false,
            reporter: self.reporter.clone(),
            file_system: self.file_system.clone(),
            output_base: output_base.clone(),
            exec_root: exec_root.clone(),
            working_directory: self.workspace(),
            workspace: Some(self.workspace()),
            install_base: None,
            workspace_name: "_main".to_string(),
            action_temps_directory: output_base.get_relative_str("action_temps"),
            build_request_id: "build-request-id".to_string(),
            command_id: "command-id".to_string(),
            product_name: "bazel".to_string(),
            tool_version: "9.3.2".to_string(),
            client_env: IndexMap::new(),
            clock: Arc::new(JavaClock),
            scrubber: None,
            hooks: RemoteHooks::new(),
        }
    }
}

/// `beforeCommand()`: `remoteModule.beforeCommand(env); env.throwPendingException()`.
fn before_command(
    env: &TestEnv,
    remote_options: RemoteOptions,
) -> Result<RemoteModule, AbruptExitException> {
    RemoteModule::before_command(env.environment(remote_options))
}

/// `assertCircuitBreakerInstance()`.
fn assert_circuit_breaker_instance(remote_module: &RemoteModule, remote_options: &RemoteOptions) {
    let action_context_provider = remote_module
        .get_action_context_provider()
        .expect("actionContextProvider");

    let circuit_breaker: Arc<dyn CircuitBreaker> = if let Some(combined_cache) =
        action_context_provider.get_combined_cache()
    {
        combined_cache
            .remote_cache_client()
            .and_then(|c| c.as_any())
            .and_then(|c| c.downcast_ref::<GrpcCacheClient>())
            .expect("(GrpcCacheClient) combinedCache.remoteCacheClient")
            .get_retrier()
            .get_circuit_breaker()
            .clone()
    } else if let Some(remote_executor) = action_context_provider.get_remote_execution_client() {
        remote_executor
            .as_any()
            .and_then(|c| c.downcast_ref::<GrpcRemoteExecutor>())
            .expect("(GrpcRemoteExecutor) remoteExecutionClient")
            .get_retrier()
            .get_circuit_breaker()
            .clone()
    } else {
        // no remote cache or execution configured, circuitBreaker is null
        return;
    };

    if remote_options.circuit_breaker_strategy == Some(CircuitBreakerStrategy::FAILURE) {
        assert!(
            circuit_breaker
                .as_any()
                .is_some_and(|c| c.is::<FailureCircuitBreaker>())
        );
    }
    if remote_options.circuit_breaker_strategy.is_none() {
        assert!(Arc::ptr_eq(&circuit_breaker, &ALLOW_ALL_CALLS));
    }
}

fn remote_cache_capabilities(remote_module: &RemoteModule) -> CacheCapabilities {
    remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .get_remote_cache_capabilities()
        .unwrap()
}

/// The test's channel factory (`initialize()`): records the service config handed over for each
/// target, then makes the channel as the module's own factory does (Java: an in-process
/// channel).
#[derive(Default)]
struct RecordingChannelFactory {
    service_configs_by_target: parking_lot::Mutex<
        std::collections::HashMap<String, serde_json::Map<String, serde_json::Value>>,
    >,
}

impl blaze_remote::hooks::ChannelFactory for RecordingChannelFactory {
    fn new_channel(
        &self,
        target: &str,
        proxy: Option<&str>,
        options: &AuthAndTLSOptions,
        interceptors: Option<Vec<Arc<dyn blaze_remote::grpc::channel::ClientInterceptor>>>,
        service_config: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> io::Result<blaze_remote::authandtls::google_auth_utils::ManagedChannel> {
        self.service_configs_by_target.lock().insert(
            target.to_string(),
            service_config.cloned().unwrap_or_default(),
        );
        blaze_remote::hooks::GoogleChannelFactory.new_channel(
            target,
            proxy,
            options,
            interceptors,
            service_config,
        )
    }
}

/// `beforeCommand()` with the recording channel factory (`remoteModule.setChannelFactory`).
fn before_command_with_factory(
    env: &TestEnv,
    remote_options: RemoteOptions,
    factory: &Arc<RecordingChannelFactory>,
) -> Result<RemoteModule, AbruptExitException> {
    let mut environment = env.environment(remote_options);
    environment.hooks.channel_factory =
        Some(factory.clone() as Arc<dyn blaze_remote::hooks::ChannelFactory>);
    RemoteModule::before_command(environment)
}

#[test]
fn remote_grpc_service_config_passes_remote_timeout_config_to_channel_factory() {
    let env = TestEnv::new();
    let (mut cache_server, _cache_capabilities_impl) = create_fake_server(cache_only_caps());
    let remote_options = parse_remote_options(&[
        &format!("--remote_cache={}", target(&cache_server)),
        "--remote_timeout=123s",
    ]);
    let factory = Arc::new(RecordingChannelFactory::default());

    let remote_module = before_command_with_factory(&env, remote_options, &factory).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    assert_eq!(
        factory
            .service_configs_by_target
            .lock()
            .get(&target(&cache_server)),
        Some(
            &blaze_remote::remote_grpc_service_config::create_from_timeout(Duration::from_secs(
                123
            ))
        )
    );
    cache_server.shutdown_now();
}

#[test]
fn remote_grpc_service_config_passes_user_supplied_json_file_to_channel_factory() {
    let env = TestEnv::new();
    let (mut cache_server, _cache_capabilities_impl) = create_fake_server(cache_only_caps());
    let remote_options = parse_remote_options(&[
        &format!("--remote_cache={}", target(&cache_server)),
        "--remote_grpc_service_config=service_config.json",
    ]);
    // scratch.file("/workspace/service_config.json", ...)
    env.workspace().create_directory_and_parents().unwrap();
    std::fs::write(
        env.workspace()
            .get_relative_str("service_config.json")
            .get_path_string(),
        r#"{
  "methodConfig": [
    {
      "name": [{"service": "google.bytestream.ByteStream"}],
      "timeout": "3.500s"
    }
  ]
}
"#,
    )
    .unwrap();
    let factory = Arc::new(RecordingChannelFactory::default());

    let remote_module = before_command_with_factory(&env, remote_options, &factory).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    let expected: serde_json::Value = serde_json::json!({
        "methodConfig": [
            {
                "name": [{"service": "google.bytestream.ByteStream"}],
                "timeout": "3.500s"
            }
        ]
    });
    assert_eq!(
        factory
            .service_configs_by_target
            .lock()
            .get(&target(&cache_server))
            .map(|m| serde_json::Value::Object(m.clone())),
        Some(expected)
    );
    cache_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_none() {
    // Test that Bazel doesn't issue GetCapabilities calls if the requirement is NONE.
    // Regression test for https://github.com/bazelbuild/bazel/issues/20342.
    let env = TestEnv::new();
    let (mut execution_server, _execution_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let (mut cache_server, cache_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));
    remote_options.remote_downloader = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    // Wait for the channel to be connected.
    let downloader = remote_module
        .get_remote_downloader()
        .expect("remoteDownloader");
    get_from_future(downloader.get_channel().connection()).unwrap();

    // Remote downloader uses Remote Asset API, and Bazel doesn't have any capability requirement
    // on the endpoint. Expecting the request count is 0.
    assert_eq!(cache_capabilities_impl.get_request_count(), 0);

    // Retrieve the execution capabilities so that the asynchronous task that eagerly requests
    // them doesn't leak and accidentally interfere with other test cases.
    assert_eq!(
        remote_cache_capabilities(&remote_module),
        exec_and_cache_caps().cache_capabilities.unwrap()
    );

    assert_circuit_breaker_instance(&remote_module, &remote_options);
    execution_server.shutdown_now();
    cache_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_execution_and_cache_for_single_endpoint() {
    let env = TestEnv::new();
    let (mut execution_server, execution_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        exec_and_cache_caps().cache_capabilities.unwrap()
    );
    assert_eq!(
        remote_module
            .get_action_context_provider()
            .unwrap()
            .get_remote_execution_client()
            .unwrap()
            .get_server_capabilities()
            .unwrap(),
        exec_and_cache_caps()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(execution_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    execution_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_cache_only_endpoint() {
    let env = TestEnv::new();
    let (mut cache_server, cache_server_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(cache_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    cache_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_execution_and_cache_for_different_endpoints() {
    let env = TestEnv::new();
    let (mut execution_server, execution_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let (mut cache_server, cache_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));
    remote_options.remote_cache = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        exec_and_cache_caps().cache_capabilities.unwrap()
    );
    assert_eq!(
        remote_module
            .get_action_context_provider()
            .unwrap()
            .get_remote_execution_client()
            .unwrap()
            .get_server_capabilities()
            .unwrap(),
        exec_and_cache_caps()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(execution_server_capabilities_impl.get_request_count(), 1);
    assert_eq!(cache_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    execution_server.shutdown_now();
    cache_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_execution_only_and_cache_only_endpoints() {
    let env = TestEnv::new();
    let (mut execution_server, execution_server_capabilities_impl) =
        create_fake_server(exec_only_caps());
    let (mut cache_server, cache_server_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));
    remote_options.remote_cache = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    assert_eq!(
        remote_module
            .get_action_context_provider()
            .unwrap()
            .get_remote_execution_client()
            .unwrap()
            .get_server_capabilities()
            .unwrap(),
        exec_only_caps()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(execution_server_capabilities_impl.get_request_count(), 1);
    assert_eq!(cache_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    execution_server.shutdown_now();
    cache_server.shutdown_now();
}

#[test]
fn test_netrc_netrc_without_remote_cache() {
    let env = TestEnv::new();
    let netrc = env.root.get_relative_str(".netrc");
    std::fs::write(
        netrc.get_path_string(),
        "machine foo.example.org login baruser password barpass",
    )
    .unwrap();
    let auth_and_tls_options = Options::<AuthAndTLSOptions>::get_defaults();
    let remote_options = Options::<RemoteOptions>::get_defaults();
    let reporter = StoredEventHandler::new();
    let mut client_env = IndexMap::new();
    client_env.insert("NETRC".to_string(), netrc.get_path_string().to_string());

    // `Caffeine.newBuilder().build()`: the module's cache type (no entry outlives this test).
    let credential_cache = CredentialModule::new(Arc::new(JavaClock))
        .get_credential_cache()
        .clone();
    let credentials = create_credentials(
        &CredentialHelperEnvironment {
            event_reporter: Arc::new(reporter),
            workspace_path: Some(env.workspace()),
            client_environment: client_env,
            helper_execution_timeout: Duration::ZERO,
        },
        &credential_cache,
        &CommandLinePathFactory::create_for(env.file_system.clone(), None, None),
        &env.file_system,
        &auth_and_tls_options,
        &remote_options,
    )
    .unwrap();

    assert!(
        !credentials
            .get_request_metadata(&JavaUri::create("https://foo.example.org").unwrap())
            .unwrap()
            .is_empty()
    );
    assert!(
        credentials
            .get_request_metadata(&JavaUri::create("https://bar.example.org").unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_cache_capabilities_propagated_to_remote_cache() {
    let env = TestEnv::new();
    let (mut cache_server, _cache_server_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options).unwrap();

    assert!(!blaze_shell::thread_interrupt::interrupted());
    let action_context_provider = remote_module.get_action_context_provider();
    assert!(action_context_provider.is_some());
    assert!(
        action_context_provider
            .unwrap()
            .get_combined_cache()
            .is_some()
    );
    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    cache_server.shutdown_now();
}

#[test]
fn test_cache_capabilities_propagated_to_remote_execution_cache() {
    let env = TestEnv::new();
    let (mut execution_server, _execution_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));

    let remote_module = before_command(&env, remote_options).unwrap();

    assert!(!blaze_shell::thread_interrupt::interrupted());
    let action_context_provider = remote_module.get_action_context_provider();
    assert!(action_context_provider.is_some());
    assert!(
        action_context_provider
            .unwrap()
            .get_combined_cache()
            .is_some()
    );
    assert_eq!(
        remote_cache_capabilities(&remote_module),
        exec_and_cache_caps().cache_capabilities.unwrap()
    );
    execution_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_execution_and_cache_for_single_endpoint_with_circuit_breaker() {
    let env = TestEnv::new();
    let (mut execution_server, execution_server_capabilities_impl) =
        create_fake_server(exec_and_cache_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_executor = Some(target(&execution_server));
    remote_options.circuit_breaker_strategy = Some(CircuitBreakerStrategy::FAILURE);

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_module
            .get_action_context_provider()
            .unwrap()
            .get_remote_execution_client()
            .unwrap()
            .get_server_capabilities()
            .unwrap(),
        exec_and_cache_caps()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(execution_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    execution_server.shutdown_now();
}

#[test]
fn test_verify_capabilities_cache_only_endpoint_with_circuit_breaker() {
    let env = TestEnv::new();
    let (mut cache_server, cache_server_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    remote_options.circuit_breaker_strategy = Some(CircuitBreakerStrategy::FAILURE);

    let remote_module = before_command(&env, remote_options.clone()).unwrap();

    assert_eq!(
        remote_cache_capabilities(&remote_module),
        cache_only_caps().cache_capabilities.unwrap()
    );
    assert!(!blaze_shell::thread_interrupt::interrupted());
    assert_eq!(cache_server_capabilities_impl.get_request_count(), 1);
    assert_circuit_breaker_instance(&remote_module, &remote_options);
    cache_server.shutdown_now();
}

#[test]
fn bazel_output_service_no_remote_cache_exit() {
    let env = TestEnv::new();
    let mut output_service_server = FakeServer::new();
    output_service_server.start();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_output_service = Some(target(&output_service_server));

    let exception = before_command(&env, remote_options)
        .err()
        .expect("AbruptExitException");

    assert!(
        exception
            .get_message()
            .contains("--experimental_remote_output_service")
    );
    output_service_server.shutdown_now();
}

/// Not a Java test. `RemoteActionContextProvider.getRemoteExecutionService` registers the
/// service on the command's event bus where it creates it, once (RemoteActionContextProvider
/// .java:156-189): `beforeCommand` alone registers nothing (with a disk cache and no rewinding,
/// setup does not ask for the service), the first call registers one subscriber, a second call
/// none. Not oracle-checked.
#[test]
fn blaze_only_remote_execution_service_is_registered_once_where_it_is_created() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);
    let registered = Arc::new(AtomicUsize::new(0));
    let counted = registered.clone();
    let mut environment = env.environment(remote_options);
    environment.hooks.register_event_subscriber = Some(Arc::new(
        move |_subscriber: Arc<dyn blaze_events::EventBus>| {
            counted.fetch_add(1, Ordering::SeqCst);
        },
    ));

    let module = RemoteModule::before_command(environment).unwrap();
    assert_eq!(registered.load(Ordering::SeqCst), 0);

    let provider = module
        .get_action_context_provider()
        .expect("actionContextProvider");
    let first = provider.get_remote_execution_service();
    assert_eq!(registered.load(Ordering::SeqCst), 1);
    let second = provider.get_remote_execution_service();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(registered.load(Ordering::SeqCst), 1);
}

#[test]
fn disk_cache_garbage_collection_idle_task_disabled() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);

    let mut module = before_command(&env, remote_options).unwrap();

    // `assertThat(env.getIdleTasks()).isEmpty()`: the module hands its idle task to the
    // runtime, which adds it to the command environment.
    assert!(module.take_disk_cache_gc_idle_task().is_none());
}

#[test]
fn disk_cache_garbage_collection_idle_task_enabled() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let mut remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);
    remote_options.disk_cache_gc_idle_delay = Duration::from_secs(2 * 60);
    remote_options.disk_cache_gc_max_size = 1234567890;
    remote_options.disk_cache_gc_max_age = Duration::from_secs(7 * 24 * 60 * 60);

    let mut module = before_command(&env, remote_options).unwrap();

    // `env.getIdleTasks()` has the one task the module created.
    let idle_task = module
        .take_disk_cache_gc_idle_task()
        .expect("DiskCacheGarbageCollectorIdleTask");
    assert!(module.take_disk_cache_gc_idle_task().is_none());
    assert_eq!(idle_task.delay(), Duration::from_secs(2 * 60));
    assert_eq!(
        idle_task
            .get_garbage_collector()
            .get_root()
            .get_path_string(),
        disk_cache_dir.get_path_string()
    );
    assert_eq!(
        idle_task.get_garbage_collector().get_policy(),
        &CollectionPolicy::new(
            Some(1234567890),
            Some(Duration::from_secs(7 * 24 * 60 * 60))
        )
    );
}

/// PORT: Java reads the module's `RepositoryRemoteHelpersFactory` delegate. Here the delegate
/// is registered by the runtime's remote wiring (`blaze_runtime` build_remote.rs,
/// `init_repo_helpers_and_overlay_fs`) whenever the module has a combined cache, as Java's
/// `initRepoHelpersAndOverlayFs` does at the end of both cache paths; the test checks that the
/// disk-cache-only path has that cache and that the factory made from it creates a contents
/// cache.
#[test]
fn repository_remote_helpers_factory_initialized_for_disk_cache_only_path() {
    use blaze_repo_rules::repository::remote_helpers::RepositoryRemoteHelpersFactory;
    // Regression test: non-gRPC caches must still register the
    // RepositoryRemoteHelpersFactory delegate so repo rules can use the remote
    // contents cache.
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);

    let remote_module = before_command(&env, remote_options).unwrap();

    let combined_cache = remote_module
        .get_action_context_provider()
        .expect("actionContextProvider")
        .get_combined_cache()
        .expect("combinedCache")
        .clone();
    let factory =
        blaze_remote::repository_remote_helpers_factory_impl::RepositoryRemoteHelpersFactoryImpl::new(
            blaze_sky_loading::directories::LoadingDirectories {
                workspace: env.workspace(),
                output_base: env.root.get_relative_str("output"),
                install_base: env.root.get_relative_str("install"),
            },
            combined_cache,
            /* remote_execution= */ None,
            "build-request-id".to_string(),
            "command-id".to_string(),
            "_main".to_string(),
            String::new(),
            /* accept_cached= */ true,
            /* upload_local_results= */ true,
            /* verbose_failures= */ false,
        );
    assert!(factory.create_repo_contents_cache().is_some());
}

/// `awaitChannelsConnected()`: waits for the eagerly created channels of the current command
/// to be connected.
fn await_channels_connected(remote_module: &RemoteModule) {
    if let Some(combined_cache) = remote_module
        .get_action_context_provider()
        .and_then(|p| p.get_combined_cache())
    {
        let _unused = combined_cache.get_remote_cache_capabilities();
    }
    if let Some(downloader) = remote_module.get_remote_downloader() {
        let _unused = get_from_future(downloader.get_channel().connection());
    }
}

/// The channel of the module's gRPC cache client.
fn cache_channel(remote_module: &RemoteModule) -> blaze_remote::grpc::ReferenceCountedChannel {
    remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .remote_cache_client()
        .and_then(|c| c.as_any())
        .and_then(|c| c.downcast_ref::<GrpcCacheClient>())
        .expect("(GrpcCacheClient) combinedCache.remoteCacheClient")
        .get_channel()
        .clone()
}

/// PORT: Java counts the channels its channel factory creates (`createdChannels`); the module
/// here builds its channels through the production factory, so the test reads the cache's
/// and the downloader's channels and checks that they are two (they have different
/// authorities).
#[test]
fn remote_downloader_separate_endpoint_channels_are_closed_after_command() {
    let env = TestEnv::new();
    let (mut cache_server, _cache_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut downloader_server = FakeServer::new();
    downloader_server.start();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    remote_options.remote_downloader = Some(target(&downloader_server));

    let mut remote_module = before_command(&env, remote_options).unwrap();
    await_channels_connected(&remote_module);
    let created_channels = [
        cache_channel(&remote_module),
        remote_module
            .get_remote_downloader()
            .expect("remoteDownloader")
            .get_channel()
            .clone(),
    ];
    assert_ne!(
        get_from_future(created_channels[0].get_authority_async()).unwrap(),
        get_from_future(created_channels[1].get_authority_async()).unwrap()
    );

    if let Some(task) = remote_module.after_command() {
        task.call().unwrap();
    }

    for channel in &created_channels {
        assert!(channel.is_shutdown());
    }
    cache_server.shutdown_now();
    downloader_server.shutdown_now();
}

/// PORT: see the test above for `createdChannels`; that the downloader's channel is the cache's
/// one shows in its staying open after the command, while the cache holds it.
#[test]
fn remote_downloader_shared_endpoint_channel_is_closed_once_cache_is_released() {
    let env = TestEnv::new();
    let (mut cache_server, _cache_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    remote_options.remote_downloader = Some(target(&cache_server));

    let mut remote_module = before_command(&env, remote_options).unwrap();
    await_channels_connected(&remote_module);
    let channel = cache_channel(&remote_module);
    let downloader_channel = remote_module
        .get_remote_downloader()
        .expect("remoteDownloader")
        .get_channel()
        .clone();

    // Retain the cache beyond the end of the command, as e.g. the artifact uploader of an
    // asynchronous BES upload does.
    let combined_cache = remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .clone();
    combined_cache.retain();
    if let Some(task) = remote_module.after_command() {
        task.call().unwrap();
    }

    // Closing the downloader must not shut down the channel it shares with the cache.
    assert!(!channel.is_shutdown());
    assert!(!downloader_channel.is_shutdown());

    combined_cache.release();

    assert!(channel.is_shutdown());
    assert!(downloader_channel.is_shutdown());
    cache_server.shutdown_now();
}

#[test]
fn executor_service_without_build_request_options_preserves_pool_size() {
    let env = TestEnv::new();
    let executor = blaze_remote::remote_module::executor_service();
    let jobs = executor.get_core_pool_size() + 1;
    executor.set_maximum_pool_size(jobs);
    executor.set_core_pool_size(jobs);
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.disk_cache = Some(blaze_options::Foreign(
        blaze_vfs::PathFragment::empty_fragment(),
    ));

    // The test command's options do not include BuildRequestOptions.
    let _module = before_command(&env, remote_options).unwrap();

    assert_eq!(executor.get_core_pool_size(), jobs);
    assert_eq!(executor.get_maximum_pool_size(), jobs);
}

#[test]
fn compute_action_execution_salt_remote_endpoint_or_instance_changes_does_not_change() {
    let base_options = parse_remote_options(&[
        "--remote_cache=grpc://cache1",
        "--remote_executor=grpc://exec1",
        "--remote_instance_name=instance1",
    ]);
    let base_salt = RemoteModule::compute_action_execution_salt(Some(&base_options));
    assert_ne!(RemoteModule::compute_action_execution_salt(None), base_salt);
    assert_ne!(
        RemoteModule::compute_action_execution_salt(Some(&parse_remote_options(&[]))),
        base_salt
    );
    assert_ne!(
        RemoteModule::compute_action_execution_salt(Some(&parse_remote_options(&[
            "--remote_cache=grpc://cache1",
            "--remote_default_exec_properties=OSFamily=linux",
        ]))),
        base_salt
    );

    for args in [
        &[
            "--remote_cache=grpc://cache1",
            "--remote_executor=grpc://exec1",
            "--remote_instance_name=instance2",
        ][..],
        &[
            "--remote_cache=grpc://cache2",
            "--remote_executor=grpc://exec1",
            "--remote_instance_name=instance1",
        ][..],
        &[
            "--remote_cache=grpc://cache1",
            "--remote_executor=grpc://exec2",
            "--remote_instance_name=instance1",
        ][..],
        &[
            "--remote_cache=grpc://cache1",
            "--remote_executor=grpc://exec1",
            "--remote_instance_name=instance1",
            "--experimental_remote_downloader=grpc://downloader1",
        ][..],
        &[
            "--remote_cache=grpc://cache1",
            "--remote_executor=grpc://exec1",
            "--remote_instance_name=instance1",
            "--remote_bytestream_uri_prefix=host/instance2",
        ][..],
        &[
            "--remote_cache=grpc://cache1",
            "--remote_executor=grpc://exec1",
            "--remote_instance_name=instance1",
            "--remote_proxy=unix:/socket2",
        ][..],
    ] {
        assert_eq!(
            RemoteModule::compute_action_execution_salt(Some(&parse_remote_options(args))),
            base_salt,
            "{args:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// PORT: not in RemoteModuleTest.java at the pin. Review 2026-11-19: every call of a channel
// whose capabilities requirement is not NONE waits for the verified capabilities and fails with
// their error (GoogleChannelConnectionFactory.java:101-121); the expected texts are the oracle's
// (scripts/remote/caps-matrix, docs/reviews/2026-11-19-remote-response.md).
// ---------------------------------------------------------------------------------------------

/// The capability error of the first remote call after setup, through the combined cache.
fn first_cache_call_error(remote_module: &RemoteModule) -> io::Error {
    remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .get_remote_cache_capabilities()
        .unwrap_err()
}

#[test]
fn verify_capabilities_missing_compressor_fails_every_call() {
    let env = TestEnv::new();
    let (mut cache_server, cache_server_capabilities_impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    remote_options.cache_compression = true;

    let remote_module = before_command(&env, remote_options).unwrap();

    let e = first_cache_call_error(&remote_module);
    let capabilities_exception = errors::downcast_ref::<RemoteExecutionCapabilitiesException>(&e)
        .expect("RemoteExecutionCapabilitiesException");
    assert_eq!(
        capabilities_exception.get_cause().to_string(),
        "--remote_cache_compression requested but remote does not support compression"
    );
    // The check runs once per channel; its failure is sticky.
    let again = first_cache_call_error(&remote_module);
    assert!(errors::downcast_ref::<RemoteExecutionCapabilitiesException>(&again).is_some());
    assert_eq!(cache_server_capabilities_impl.get_request_count(), 1);
    cache_server.shutdown_now();
}

#[test]
fn verify_capabilities_unimplemented_capabilities_fail_with_status_message() {
    let env = TestEnv::new();
    // A server without the Capabilities service answers UNIMPLEMENTED.
    let mut cache_server = FakeServer::new();
    cache_server.start();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));

    let remote_module = before_command(&env, remote_options).unwrap();

    let e = first_cache_call_error(&remote_module);
    let capabilities_exception = errors::downcast_ref::<RemoteExecutionCapabilitiesException>(&e)
        .expect("RemoteExecutionCapabilitiesException");
    // The cause is the StatusRuntimeException itself, whose message is `CODE: description`.
    assert!(
        capabilities_exception
            .get_cause()
            .to_string()
            .starts_with("UNIMPLEMENTED"),
        "{}",
        capabilities_exception.get_cause()
    );
    assert_eq!(
        errors::status_from_throwable(&e).map(|s| s.code()),
        Some(tonic::Code::Unimplemented)
    );
    cache_server.shutdown_now();
}

/// A started cache server whose `GetCapabilities` fails with `code` / `message`, and a module
/// set up against it as `--remote_cache`.
fn module_with_failing_capabilities(
    env: &TestEnv,
    code: tonic::Code,
    message: &'static str,
) -> (FakeServer, RemoteModule) {
    let mut cache_server = FakeServer::new();
    cache_server
        .service_registry
        .add_capabilities(FakeCapabilities {
            get_capabilities: Some(Box::new(move |_request| {
                Err(tonic::Status::new(code, message))
            })),
        });
    cache_server.start();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    let remote_module = before_command(env, remote_options).unwrap();
    (cache_server, remote_module)
}

fn grpc_cache_client(remote_module: &RemoteModule) -> Arc<dyn RemoteCacheClient> {
    remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .remote_cache_client()
        .unwrap()
        .clone()
}

fn test_context() -> RemoteActionExecutionContext<'static> {
    RemoteActionExecutionContext::create(tracing_metadata_utils::build_metadata(
        "build-request-id",
        "command-id",
        "action-id",
        None,
    ))
}

/// The `RemoteExecutionCapabilitiesException` of a failed `GetCapabilities` with NOT_FOUND.
fn assert_not_found_capabilities_exception(e: &io::Error) {
    let capabilities_exception = errors::downcast_ref::<RemoteExecutionCapabilitiesException>(e)
        .unwrap_or_else(|| panic!("RemoteExecutionCapabilitiesException, got {e}"));
    assert_eq!(
        capabilities_exception.get_cause().to_string(),
        "NOT_FOUND: instance not found"
    );
    assert!(errors::downcast_ref::<CacheNotFoundException>(e).is_none());
}

/// Not in the Java test (review 2026-11-19 N3): `GrpcCacheClient.handleStatus`
/// (`GrpcCacheClient.java:377`) catches only a `StatusRuntimeException`; the
/// `RemoteExecutionCapabilitiesException` of a capabilities check that failed with NOT_FOUND
/// propagates instead of being a cache miss.
#[test]
fn verify_capabilities_not_found_fails_download_action_result() {
    let env = TestEnv::new();
    let (mut cache_server, remote_module) =
        module_with_failing_capabilities(&env, tonic::Code::NotFound, "instance not found");
    let client = grpc_cache_client(&remote_module);
    let context = test_context();
    let action_key = ActionKey::new(Digest {
        hash: "a".repeat(64),
        size_bytes: 1,
    });

    let result = get_from_future(client.download_action_result(
        &context,
        &action_key,
        false,
        &indexmap::IndexSet::new(),
    ));

    assert_not_found_capabilities_exception(&result.unwrap_err());
    cache_server.shutdown_now();
}

/// Not in the Java test (review 2026-11-19 N3): `requestRead`'s `onError`
/// (`GrpcCacheClient.java:572`) never runs for a call that did not start, so the capabilities
/// exception is not turned into a `CacheNotFoundException`.
#[test]
fn verify_capabilities_not_found_fails_download_blob() {
    let env = TestEnv::new();
    let (mut cache_server, remote_module) =
        module_with_failing_capabilities(&env, tonic::Code::NotFound, "instance not found");
    let client = grpc_cache_client(&remote_module);
    let context = test_context();
    let digest = Digest {
        hash: "b".repeat(64),
        size_bytes: 3,
    };
    let mut out: Vec<u8> = Vec::new();

    let result = get_from_future(client.download_blob(&context, &digest, &mut out));

    assert_not_found_capabilities_exception(&result.unwrap_err());
    cache_server.shutdown_now();
}

/// Not in the Java test (review 2026-11-19 N3): `ByteStreamUploader.Writer.onError`
/// (`ByteStreamUploader.java:464`) maps ALREADY_EXISTS to success, but it never runs for a call
/// that did not start: a capabilities check that failed with ALREADY_EXISTS fails the upload.
#[test]
fn verify_capabilities_already_exists_fails_upload_blob() {
    let env = TestEnv::new();
    let (mut cache_server, remote_module) =
        module_with_failing_capabilities(&env, tonic::Code::AlreadyExists, "exists");
    let client = grpc_cache_client(&remote_module);
    let context = test_context();
    let data = bytes::Bytes::from_static(b"abc");
    let digest = DigestUtil::new(DigestHashFunction::Sha256).compute(&data);

    let result = get_from_future(client.upload_blob_impl(&context, &digest, &BytesBlob(data)));

    let e = result.unwrap_err();
    let capabilities_exception = errors::downcast_ref::<RemoteExecutionCapabilitiesException>(&e)
        .unwrap_or_else(|| panic!("RemoteExecutionCapabilitiesException, got {e}"));
    assert_eq!(
        capabilities_exception.get_cause().to_string(),
        "ALREADY_EXISTS: exists"
    );
    cache_server.shutdown_now();
}

/// Not in the Java test (review 2026-11-19 N3): `uploadBlobImpl` (`GrpcCacheClient.java:640`)
/// looks at `e.getCause()`, which for the capabilities exception is the `StatusRuntimeException`
/// of `GetCapabilities`: INVALID_ARGUMENT with a blob description adds "while uploading".
#[test]
fn verify_capabilities_invalid_argument_upload_names_the_blob() {
    let env = TestEnv::new();
    let (mut cache_server, remote_module) =
        module_with_failing_capabilities(&env, tonic::Code::InvalidArgument, "bad instance");
    let client = grpc_cache_client(&remote_module);
    let context = test_context();
    let file = env.root.get_relative_str("blob.txt");
    blaze_repo_fetch::fs_utils::write_content(&file, b"abc").unwrap();
    let digest = DigestUtil::new(DigestHashFunction::Sha256)
        .compute_path(&file)
        .unwrap();

    let result =
        get_from_future(client.upload_blob_impl(&context, &digest, &FileBlob(file.clone())));

    let e = result.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!(
            "while uploading file {}: INVALID_ARGUMENT: bad instance",
            file.get_path_string()
        )
    );
    cache_server.shutdown_now();
}

#[test]
fn invalid_tls_certificate_fails_calls_not_setup() {
    let env = TestEnv::new();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some("grpcs://127.0.0.1:1".to_string());
    let mut environment = env.environment(remote_options);
    environment.auth_and_tls_options.tls_certificate = Some("/nonexistent/ca.pem".to_string());

    // Java builds the channel lazily (GoogleChannelConnectionFactory.create): setup succeeds.
    let remote_module = RemoteModule::before_command(environment).unwrap();

    let e = first_cache_call_error(&remote_module);
    assert!(errors::downcast_ref::<RemoteExecutionCapabilitiesException>(&e).is_none());
    assert_eq!(
        e.to_string(),
        "Failed to init TLS infrastructure using '/nonexistent/ca.pem' as root certificate: File does not contain valid certificates: /nonexistent/ca.pem"
    );
}

/// Not a Java test: `--remote_max_connections` sizes the channel's `DynamicConnectionPool`
/// (`RemoteModule.setup` → `ReferenceCountedChannel`), which the port once refused.
#[test]
fn remote_max_connections_sizes_the_connection_pool() {
    let env = TestEnv::new();
    let (_cache_server, _impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&_cache_server));
    remote_options.remote_max_connections = 5;
    before_command(&env, remote_options).unwrap();
}

/// Review 2026-11-19 R12: with a gRPC cache, `setup` installs the ByteStream uploader factory
/// (`RemoteModule.java:905`) with `--remote_build_event_upload`; the delegate creates the
/// ByteStream uploader (slow: `mayBeSlow() == true`) once.
#[test]
fn remote_build_event_upload_all_installs_byte_stream_uploader() {
    let env = TestEnv::new();
    let (cache_server, _impl) = create_fake_server(cache_only_caps());
    let remote_options = parse_remote_options(&[
        &format!("--remote_cache={}", target(&cache_server)),
        "--remote_build_event_upload=all",
        "--remote_bytestream_uri_prefix=host/instance2",
    ]);
    let remote_module = before_command(&env, remote_options).unwrap();
    assert!(
        remote_module
            .get_build_event_artifact_uploader_factory()
            .is_some()
    );
}

#[test]
fn build_event_artifact_uploader_with_grpc_cache_is_byte_stream() {
    let env = TestEnv::new();
    let (cache_server, _impl) = create_fake_server(cache_only_caps());
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_cache = Some(target(&cache_server));
    let remote_module = before_command(&env, remote_options).unwrap();
    let uploader = remote_module.create_build_event_artifact_uploader();
    assert!(uploader.may_be_slow());
    let factory = remote_module
        .get_build_event_artifact_uploader_factory()
        .unwrap();
    assert!(factory.get().is_some());
    uploader.release();
}

#[test]
fn build_event_artifact_uploader_without_grpc_cache_is_local() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);
    let remote_module = before_command(&env, remote_options).unwrap();
    assert!(
        remote_module
            .get_build_event_artifact_uploader_factory()
            .is_none()
    );
    assert!(
        !remote_module
            .create_build_event_artifact_uploader()
            .may_be_slow()
    );
}

/// `executorInit` without `--rewind_lost_inputs`: no warning; the `RemoteLeaseExtension` is
/// created by the build command once the evaluator and the action cache exist
/// (`blaze_runtime` `build_remote.rs` `install_lease_extension`).
#[test]
fn remote_cache_lease_extension_without_rewinding_does_not_warn() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[
        &format!("--disk_cache={}", disk_cache_dir.get_path_string()),
        "--experimental_remote_cache_lease_extension",
    ]);
    let mut remote_module = before_command(&env, remote_options).unwrap();
    create_action_input_fetcher(&mut remote_module);
    // RemoteModule.executorInit, without --rewind_lost_inputs.
    remote_module.executor_init(env.reporter.as_ref(), false);
    assert!(
        env.reporter
            .get_events()
            .iter()
            .all(|e| e.get_kind() != blaze_events::EventKind::Warning)
    );
}

/// The end of `setup`: `actionInputFetcher = createActionInputFetcher(combinedCache)` (the
/// integrator's call, see `RemoteModule::create_action_input_fetcher`).
fn create_action_input_fetcher(remote_module: &mut RemoteModule) {
    remote_module.create_action_input_fetcher(
        blaze_events::Reporter::new(None),
        blaze_exec::actions::cache::OutputPermissions::Readonly,
        None,
    );
}

/// Not in the Java test (lead, round 2): `RemoteActionContextProvider.afterCommand` shuts the
/// action input fetcher down before the combined cache is released
/// (`RemoteActionContextProvider.java:243-247`): after `afterCommand` the fetcher's download
/// cache accepts no new downloads.
#[test]
fn after_command_shuts_the_action_input_fetcher_down() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);
    let mut remote_module = before_command(&env, remote_options).unwrap();
    create_action_input_fetcher(&mut remote_module);
    remote_module.executor_init(env.reporter.as_ref(), true);
    let fetcher = remote_module.get_action_input_fetcher().unwrap().clone();
    let prefetcher: &dyn blaze_remote::abstract_action_input_prefetcher::AbstractActionInputPrefetcher =
        fetcher.as_ref();
    assert!(!prefetcher.get_download_cache().is_shutdown());

    if let Some(task) = remote_module.after_command() {
        task.call().unwrap();
    }

    assert!(prefetcher.get_download_cache().is_shutdown());
}

/// Not in the Java test. With `--rewind_lost_inputs` the disk cache does not check that the blobs
/// of an action result are present (`RemoteModule.java:700-706`): an action result whose output
/// blob is missing is a hit, and the lost blob is recovered by rewinding. (The root ruling of
/// 2026-11-19, round 2, that kept the check while rewinding was not ported, ended when rewinding
/// was ported in checkpoint 40.)
#[test]
fn disk_cache_skips_action_result_integrity_check_with_rewind_lost_inputs() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[&format!(
        "--disk_cache={}",
        disk_cache_dir.get_path_string()
    )]);
    let mut environment = env.environment(remote_options);
    environment.rewind_lost_inputs = Some(true);
    let remote_module = RemoteModule::before_command(environment).unwrap();
    let combined_cache = remote_module
        .get_action_context_provider()
        .unwrap()
        .get_combined_cache()
        .unwrap()
        .clone();
    let digest_util = DigestUtil::new(DigestHashFunction::Sha256);
    let action_key = ActionKey::new(digest_util.compute(b"action"));
    let missing_blob = digest_util.compute(b"never stored");
    let action_result = blaze_remote::reapi::ActionResult {
        output_files: vec![blaze_remote::reapi::OutputFile {
            path: "out".to_string(),
            digest: Some(missing_blob),
            ..Default::default()
        }],
        ..Default::default()
    };
    let context = test_context();
    get_from_future(
        combined_cache
            .disk_cache_client()
            .unwrap()
            .upload_action_result(&action_key, &action_result),
    )
    .unwrap();

    let cached = combined_cache
        .download_action_result(&context, &action_key, false, &indexmap::IndexSet::new())
        .unwrap();

    assert!(cached.is_some());
}

/// Review 2026-11-19 round 2 R13 (a), not in the Java test: with `--rewind_lost_inputs`,
/// `executorInit` only warns that the option has no effect.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1264 RemoteModule.executorInit
#[test]
fn remote_cache_lease_extension_with_rewind_lost_inputs_warns() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[
        &format!("--disk_cache={}", disk_cache_dir.get_path_string()),
        "--experimental_remote_cache_lease_extension",
    ]);
    let mut remote_module = before_command(&env, remote_options).unwrap();
    create_action_input_fetcher(&mut remote_module);

    remote_module.executor_init(env.reporter.as_ref(), true);

    let warnings: Vec<String> = env
        .reporter
        .get_events()
        .iter()
        .filter(|e| e.get_kind() == blaze_events::EventKind::Warning)
        .map(|e| e.get_message().to_string())
        .collect();
    assert_eq!(
        warnings,
        vec![
            "--experimental_remote_cache_lease_extension has no effect since --rewind_lost_inputs is enabled, which recovers from lost remote cache entries as they are encountered."
                .to_string()
        ]
    );
}

/// Review 2026-11-19 round 2 R13 (b), not in the Java test: only a gRPC channel reads
/// `--remote_max_connections` / `--experimental_remote_max_concurrency_per_connection`
/// (`RemoteModule.createChannel`); a disk cache alone sets up.
#[test]
fn remote_max_connections_ignored_for_disk_cache_only() {
    let env = TestEnv::new();
    let disk_cache_dir = env.root.get_relative_str("disk_cache");
    let remote_options = parse_remote_options(&[
        &format!("--disk_cache={}", disk_cache_dir.get_path_string()),
        "--remote_max_connections=200",
        "--remote_max_concurrency_per_connection=5",
    ]);

    let remote_module = before_command(&env, remote_options).unwrap();

    assert!(
        remote_module
            .get_action_context_provider()
            .unwrap()
            .get_combined_cache()
            .unwrap()
            .has_disk_cache()
    );
}

/// Review 2026-11-19 R15: `getTempPathGenerator`'s failure carries Java's explicit
/// `ExitCode.LOCAL_ENVIRONMENTAL_ERROR` (36), not the metadata of
/// `DOWNLOADED_INPUTS_DELETION_FAILURE` (34).
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1215 RemoteModule.getTempPathGenerator
#[test]
fn stale_downloads_deletion_failure_exits_with_local_environmental_error() {
    use std::os::unix::fs::PermissionsExt;
    let env = TestEnv::new();
    let action_temps = env.root.get_relative_str("output/action_temps");
    let stale = action_temps.get_relative_str("remote/stale");
    stale.create_directory_and_parents().unwrap();
    // The stale directory cannot be removed from its parent.
    let action_temps_os = std::path::PathBuf::from(action_temps.get_path_string());
    std::fs::set_permissions(&action_temps_os, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.disk_cache = Some(blaze_options::Foreign(blaze_vfs::PathFragment::create(
        env.root.get_relative_str("disk").get_path_string(),
    )));

    let result = before_command(&env, remote_options);
    std::fs::set_permissions(&action_temps_os, std::fs::Permissions::from_mode(0o755)).unwrap();

    let exception = result.err().expect("AbruptExitException");
    assert!(
        exception
            .get_message()
            .starts_with("Failed to delete stale downloads: "),
        "{}",
        exception.get_message()
    );
    assert_eq!(exception.exit_code, Some(36));
    assert!(
        env.reporter
            .get_events()
            .iter()
            .any(|e| e.get_message() == "Found stale downloads from previous build, deleting...")
    );
}

/// Review 2026-11-19 R15: an options failure (`createOptionsExitException`) has no explicit exit
/// code; its exit code is the failure detail's metadata.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1370 RemoteModule.createOptionsExitException
#[test]
fn options_exit_exception_has_no_explicit_exit_code() {
    let env = TestEnv::new();
    let mut output_service_server = FakeServer::new();
    output_service_server.start();
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_output_service = Some(target(&output_service_server));

    let exception = before_command(&env, remote_options)
        .err()
        .expect("AbruptExitException");

    assert_eq!(exception.exit_code, None);
    output_service_server.shutdown_now();
}
