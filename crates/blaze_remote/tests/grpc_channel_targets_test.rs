//! The targets `GoogleAuthUtils.newChannel` connects to: a Unix domain socket (`unix:<path>`,
//! and `--remote_proxy=unix:<path>`), and a `dns:` name resolver target.
//!
//! Not in the Java tests (`GoogleAuthUtilsTest` makes no connection); the behaviour is
//! grpc-java's (`NettyChannelBuilder.forAddress(DomainSocketAddress)`,
//! `DnsNameResolverProvider`), read from the oracle's own classes, and the oracle probe
//! `scripts/remote/targets-probe`.

mod util;

use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_remote::authandtls::google_auth_utils::new_channel;
use blaze_remote::grpc::ReferenceCountedChannel;
use blaze_remote::reapi::{GetCapabilitiesRequest, ServerCapabilities};
use util::grpc_server::{FakeCapabilities, ServiceRegistry, start_server, start_unix_server};

fn capabilities_service() -> ServiceRegistry {
    let mut services = ServiceRegistry::new();
    services.add_capabilities(FakeCapabilities {
        get_capabilities: Some(Box::new(
            |_request: tonic::Request<GetCapabilitiesRequest>| -> Result<ServerCapabilities, tonic::Status> {
                Ok(ServerCapabilities::default())
            },
        )),
    });
    services
}

/// `GetCapabilities` over a channel `new_channel(target, proxy)` built.
fn get_capabilities(
    target: &str,
    proxy: Option<&str>,
) -> (String, Result<ServerCapabilities, tonic::Status>) {
    let managed = new_channel(target, proxy, &AuthAndTLSOptions::default(), None, None).unwrap();
    let authority = managed.authority.clone();
    let channel = ReferenceCountedChannel::new(
        managed.channel,
        &managed.authority,
        managed.tls,
        managed.interceptors,
        managed.max_inbound_message_size,
        None,
    );
    let result = blaze_remote::runtime::block_on(
        channel.unary::<GetCapabilitiesRequest, ServerCapabilities>(
            blaze_remote::grpc::methods::GET_CAPABILITIES,
            GetCapabilitiesRequest::default(),
            blaze_remote::grpc::CallOptions::new(),
        ),
    );
    (authority, result)
}

fn socket_path(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join("server.sock")
}

/// `unix:<path>`: the channel connects to the socket; its authority is the socket's path
/// (`DomainSocketAddress.toString()`).
#[test]
fn unix_socket_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket_path(&dir);
    let _server = start_unix_server(capabilities_service(), &path);
    let (authority, result) = get_capabilities(&format!("unix:{}", path.display()), None);
    result.unwrap();
    assert_eq!(authority, path.display().to_string());
}

/// `--remote_proxy=unix:<path>`: the channel connects to the socket; its authority is the target
/// (`overrideAuthority(targetUrl)`).
#[test]
fn unix_socket_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket_path(&dir);
    let _server = start_unix_server(capabilities_service(), &path);
    let (authority, result) = get_capabilities(
        "grpc://noexist.invalid",
        Some(&format!("unix:{}", path.display())),
    );
    result.unwrap();
    assert_eq!(authority, "noexist.invalid");
}

/// A socket that does not exist: UNAVAILABLE "io exception", caused by the
/// `FileNotFoundException` of Netty's `Errors.newConnectException0` for `ENOENT`, whose message
/// is null (the oracle: "Failed to query remote execution capabilities: null").
#[test]
fn unix_socket_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket_path(&dir);
    let (_, result) = get_capabilities(&format!("unix:{}", path.display()), None);
    let status = result.unwrap_err();
    assert_eq!(status.code(), tonic::Code::Unavailable);
    let cause = blaze_remote::grpc::channel::transport_io_cause(&status).unwrap();
    assert_eq!(cause.to_string(), "null");
}

/// A socket file nobody listens on: `AnnotatedConnectException` `connect(..) failed:
/// Connection refused: <path>`.
#[test]
fn unix_socket_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket_path(&dir);
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let (_, result) = get_capabilities(&format!("unix:{}", path.display()), None);
    let status = result.unwrap_err();
    assert_eq!(status.code(), tonic::Code::Unavailable);
    let cause = blaze_remote::grpc::channel::transport_io_cause(&status).unwrap();
    assert_eq!(
        cause.to_string(),
        format!("connect(..) failed: Connection refused: {}", path.display())
    );
}

/// `dns:///<host>:<port>` and `dns://<dns server>/<host>:<port>`: the name is the path without
/// its '/'; the DNS server is not used (`DnsNameResolver`).
#[test]
fn dns_target() {
    let (addr, _server) = start_server(capabilities_service());
    let (authority, result) = get_capabilities(&format!("grpc://dns:///{addr}"), None);
    result.unwrap();
    assert_eq!(authority, addr.to_string());
    let (_, result) = get_capabilities(&format!("grpc://dns://192.0.2.1/{addr}"), None);
    result.unwrap();
}
