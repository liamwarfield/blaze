//! Port of the part of google-auth-library-oauth2-http that `--google_credentials` and
//! `--google_default_credentials` reach, at the version Bazel pins (1.24.1,
//! `maven_install.json`): `GoogleCredentials.fromStream` for a service-account key,
//! `GoogleCredentials.getApplicationDefault` (`DefaultCredentialsProvider`),
//! `ServiceAccountCredentials` with the OAuth 2.0 JWT-bearer token exchange, and the token cache
//! and refresh of `OAuth2Credentials`. The library has no source at the pin; this follows its
//! bytecode in the oracle's install base and the requests the oracle sends to a fake token
//! endpoint (`scripts/remote/gauth-probe`).
//!
//! The token request goes through google-http-client's `NetHttpTransport` in Java (an
//! `HttpURLConnection`); here a small HTTP/1.1 client writes the same request: the headers
//! google-http-client sets (`Accept-Encoding`, `User-Agent`, `Content-Type`) followed by the
//! ones `HttpURLConnection` adds (`Host`, `Accept`, `Connection`, `Content-Length`).

use std::io::{self, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use blaze_repo_fetch::authandtls::Headers;
use blaze_repo_fetch::downloader::socket_transport::{
    BodyStream, ResponseHead, body_framing, flush_retrying_interrupted_system_calls,
    read_response_head,
};
use blaze_repo_fetch::downloader::streams::InputStream;
use blaze_repo_fetch::errors::{IoException, IoExceptionKind};
use blaze_repo_fetch::uri::JavaUri;

use super::google_json;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConnection, StreamOwned};

/// `OAuth2Utils.TOKEN_SERVER_URI`: the token endpoint, and the audience of every assertion
/// (also when the key names another `token_uri`).
const TOKEN_SERVER_URI: &str = "https://oauth2.googleapis.com/token";
/// `ServiceAccountCredentials.GRANT_TYPE`.
const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";
/// `ServiceAccountCredentials.DEFAULT_LIFETIME_IN_SECONDS`.
const DEFAULT_LIFETIME_IN_SECONDS: i64 = 3600;
/// `OAuth2Credentials.DEFAULT_EXPIRATION_MARGIN` (3 minutes) and `DEFAULT_REFRESH_MARGIN`
/// (3 minutes 45 seconds).
const EXPIRATION_MARGIN_MILLIS: i64 = 3 * 60 * 1000;
const REFRESH_MARGIN_MILLIS: i64 = (3 * 60 + 45) * 1000;
/// `HttpRequest.USER_AGENT_SUFFIX` of google-http-client 1.44.2, as the oracle sends it.
const USER_AGENT: &str = "Google-HTTP-Java-Client/1.44.2 (gzip)";
/// `OAuth2Utils.TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES`.
const TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES: [i32; 4] = [500, 503, 408, 429];
/// `ServiceAccountCredentials.refreshAccessToken`: `setNumberOfRetries(3)` (default retries).
const NUMBER_OF_RETRIES: u32 = 3;
/// `HttpRequest`'s default connect and read timeouts (20 s).
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(20);
/// `ImpersonatedCredentials.DEFAULT_LIFETIME_IN_SECONDS`.
const IMPERSONATED_DEFAULT_LIFETIME_IN_SECONDS: i32 = 3600;
/// `ImpersonatedCredentials.CLOUD_PLATFORM_SCOPE`: the scope of the source credentials.
const CLOUD_PLATFORM_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
/// `System.getProperty("java.version")` of the JDK embedded in the pinned Bazel (the oracle's
/// `x-goog-api-client` header, `scripts/remote/gauth-probe` case `external`).
const EMBEDDED_JAVA_VERSION: &str = "25.0.2";
/// `google-auth-library.version` of the bundled library.
const AUTH_LIBRARY_VERSION: &str = "1.24.1";
/// `Credentials.GOOGLE_DEFAULT_UNIVERSE`.
const GOOGLE_DEFAULT_UNIVERSE: &str = "googleapis.com";
/// `HttpRequest.numRetries`' default.
const HTTP_REQUEST_DEFAULT_NUMBER_OF_RETRIES: u32 = 10;
/// `DefaultCredentialsProvider.CLOUDSDK_MISSING_CREDENTIALS`.
const CLOUDSDK_MISSING_CREDENTIALS: &str = "Your default credentials were not found. To set up Application Default Credentials for your environment, see https://cloud.google.com/docs/authentication/external/set-up-adc.";

fn io_exception(message: impl Into<String>) -> io::Error {
    crate::common::errors::io_exception(message.into())
}

/// `com.google.auth.oauth2.GoogleAuthException`: the `IOException` of a failed token request,
/// which says whether the request may be tried again (`Retryable.isRetryable()`). gRPC's call
/// credentials fail a call as UNAVAILABLE for a retryable one (`grpc::channel`). It displays
/// its message; `errors::java_to_string` gives its class name.
///
/// PORT: `getRetryCount()` has no reader on Bazel's paths (grpc-auth reads `isRetryable()`
/// only), so it is not kept.
// Java: com/google/auth/oauth2/GoogleAuthException.java GoogleAuthException (google-auth-library 1.24.1)
#[derive(Debug, Clone)]
pub struct GoogleAuthException {
    /// `getMessage()`.
    message: String,
    /// `isRetryable()`.
    retryable: bool,
}

impl GoogleAuthException {
    /// `createWithTokenEndpointResponseException(e, message)` for a response with status
    /// `status_code`: retryable when the status is one of
    /// `OAuth2Utils.TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES`. `message` is the caller's message,
    /// or the response exception's `toString()` where the caller gives none.
    // Java: com/google/auth/oauth2/GoogleAuthException.java:121 GoogleAuthException.createWithTokenEndpointResponseException (google-auth-library 1.24.1)
    pub fn create_with_token_endpoint_response_exception(
        status_code: i32,
        message: impl Into<String>,
    ) -> GoogleAuthException {
        GoogleAuthException {
            message: message.into(),
            retryable: TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES.contains(&status_code),
        }
    }

    /// `createWithTokenEndpointIOException(e, message)`: an I/O failure of the token request,
    /// always retryable. `message` as for a response exception.
    // Java: com/google/auth/oauth2/GoogleAuthException.java:158 GoogleAuthException.createWithTokenEndpointIOException (google-auth-library 1.24.1)
    pub fn create_with_token_endpoint_io_exception(
        message: impl Into<String>,
    ) -> GoogleAuthException {
        GoogleAuthException {
            message: message.into(),
            retryable: true,
        }
    }

    /// `isRetryable()`.
    pub fn is_retryable(&self) -> bool {
        self.retryable
    }

    /// `getMessage()`.
    pub fn get_message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for GoogleAuthException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GoogleAuthException {}

impl From<GoogleAuthException> for io::Error {
    fn from(e: GoogleAuthException) -> io::Error {
        io::Error::other(e)
    }
}

/// The message of an `IOException` a Java socket call would throw for `e`.
fn java_message(e: &io::Error) -> String {
    blaze_util::io::io_exception_message(e)
}

fn from_repo_fetch(e: IoException) -> io::Error {
    if e.kind == IoExceptionKind::SocketTimeoutException {
        io::Error::new(io::ErrorKind::TimedOut, e.get_message().to_string())
    } else {
        io::Error::other(e.get_message().to_string())
    }
}

fn current_time_millis() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// `(String) map.get(key)` of a map the library's parser filled: `None` for an absent key, the
/// `ClassCastException` (a runtime exception) for any other type, the null sentinel of a JSON
/// `null` included.
fn cast_string(
    map: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> io::Result<Option<String>> {
    match map.get(key) {
        None => Ok(None),
        Some(serde_json::Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(google_json::runtime_exception(
            google_json::CLASS_CAST_EXCEPTION,
            google_json::class_cast_message(other, "java.lang.String"),
        )),
    }
}

/// `(Map<String, Object>) map.get(key)`, as [`cast_string`].
fn cast_map(
    map: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> io::Result<Option<serde_json::Map<String, serde_json::Value>>> {
    match map.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Object(m)) => Ok(Some(m.clone())),
        Some(other) => Err(google_json::runtime_exception(
            google_json::CLASS_CAST_EXCEPTION,
            google_json::class_cast_message(other, "java.util.Map"),
        )),
    }
}

/// `JsonObjectParser.parseAndClose(content, charset, GenericData.class)` (`response.parseAs`,
/// `parseJson` of an error response): the object, or what the library's parser throws (an
/// `IOException` of Gson, or a runtime exception of `JsonParser`).
fn parse_library_json(content: &[u8]) -> io::Result<serde_json::Map<String, serde_json::Value>> {
    let entries =
        google_json::parse_generic_json(content).map_err(google_json::ParseError::into_io_error)?;
    Ok(entries
        .iter()
        .map(|(key, value)| (key.clone(), value.to_serde()))
        .collect())
}

/// A Java `IllegalArgumentException` (or another runtime exception) with this message.
fn illegal_argument(message: impl Into<String>) -> io::Error {
    google_json::runtime_exception(google_json::ILLEGAL_ARGUMENT_EXCEPTION, message)
}

/// The error of a shared refresh, for one of its waiters: a runtime exception stays one.
fn shared_error(e: &Arc<io::Error>) -> io::Error {
    if let Some(runtime) = google_json::as_runtime_exception(e) {
        io::Error::other(google_json::JavaRuntimeException {
            class: runtime.class,
            message: runtime.message.clone(),
        })
    } else {
        crate::common::errors::shared(e)
    }
}

/// `GoogleCredentials.fromStream(stream)`: the credentials a JSON key describes.
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.fromStream
pub fn from_stream(json: &[u8]) -> io::Result<Arc<GoogleCredentials>> {
    // JsonObjectParser.parseAndClose(stream, UTF_8, GenericJson.class)
    let entries =
        google_json::parse_generic_json(json).map_err(google_json::ParseError::into_io_error)?;
    let object: serde_json::Map<String, serde_json::Value> = entries
        .iter()
        .map(|(key, value)| (key.clone(), value.to_serde()))
        .collect();
    let object = &object;
    // String fileType = (String) fileContents.get("type")
    let Some(file_type) = cast_string(object, "type")? else {
        return Err(io_exception(
            "Error reading credentials from stream, 'type' field not specified.",
        ));
    };
    match file_type.as_str() {
        "authorized_user" => GoogleCredentials::user_from_json(object),
        "service_account" => GoogleCredentials::service_account_from_json(object),
        "impersonated_service_account" => GoogleCredentials::impersonated_from_json(object),
        "external_account" => GoogleCredentials::external_account_from_json(object, &entries),
        "external_account_authorized_user" => {
            GoogleCredentials::external_account_authorized_user_from_json(object)
        }
        "gdch_service_account" => GoogleCredentials::gdch_from_json(object),
        other => Err(io_exception(format!(
            "Error reading credentials from stream, 'type' value '{other}' not recognized. Valid values are 'authorized_user', 'service_account', 'gdch_service_account', 'external_account', 'external_account_authorized_user', 'impersonated_service_account'."
        ))),
    }
}

/// `GoogleCredentials.getApplicationDefault()`: `DefaultCredentialsProvider.getDefaultCredentials`
/// of the class's static provider.
///
/// Reads the server's environment and its system property `user.home`
/// ([`get_well_known_credentials_file`]), as the Java library reads its process's. The
/// credentials found are kept for the life of the process (`cachedCredentials`, under the
/// provider's lock); a failure is not kept. So a server looks once: the oracle pings the metadata
/// server once for two commands and reuses a Cloud Shell token (`scripts/remote/gauth-probe`
/// cases `gce` and `cloudshell`).
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.getApplicationDefault
// Java: com/google/auth/oauth2/DefaultCredentialsProvider.java DefaultCredentialsProvider.getDefaultCredentials
pub fn get_application_default() -> io::Result<Arc<GoogleCredentials>> {
    static CACHED_CREDENTIALS: Mutex<Option<Arc<GoogleCredentials>>> = Mutex::new(None);
    let mut cached = CACHED_CREDENTIALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cached.is_none() {
        *cached = Some(default_credentials_found()?);
    }
    Ok(cached.as_ref().expect("set above").clone())
}

/// `getDefaultCredentialsUnsynchronized`: the credentials found, with the quota project of the
/// environment applied.
// Java: com/google/auth/oauth2/DefaultCredentialsProvider.java DefaultCredentialsProvider.getDefaultCredentialsUnsynchronized
fn default_credentials_found() -> io::Result<Arc<GoogleCredentials>> {
    let credentials = default_credentials_unsynchronized()?;
    // GOOGLE_CLOUD_QUOTA_PROJECT, when set and not blank, gives the credentials found a quota
    // project (`createWithQuotaProject`).
    if let Ok(quota_from_env) = std::env::var("GOOGLE_CLOUD_QUOTA_PROJECT")
        && !quota_from_env.trim().is_empty()
    {
        return Ok(credentials.create_with_quota_project(&quota_from_env));
    }
    Ok(credentials)
}

/// `GoogleAuthUtils.getWellKnownCredentialsFile(provider)`: `application_default_credentials.json`
/// in `$CLOUDSDK_CONFIG`, else in `.config/gcloud` under the system property `user.home`
/// (GoogleAuthUtils.java:76).
///
/// [`blaze_optdefs::common::options_utils::user_home`] reads the property: a `-Duser.home` flag
/// of the server first (the JVM lets a flag replace it), else the JVM's own value. The property
/// is an internal string; the path's bytes are its ISO-8859-1 encoding, as `java.io.File`
/// encodes a path with `sun.jnu.encoding` in Bazel's server.
// Java: com/google/auth/oauth2/GoogleAuthUtils.java:67 GoogleAuthUtils.getWellKnownCredentialsFile (google-auth-library 1.24.1)
pub fn get_well_known_credentials_file() -> std::path::PathBuf {
    let cloud_config_path = match std::env::var("CLOUDSDK_CONFIG") {
        Ok(dir) => std::path::PathBuf::from(dir),
        // getOsName().indexOf("windows") < 0: user.home/.config/gcloud
        Err(_) => {
            let user_home = blaze_optdefs::common::options_utils::user_home();
            std::path::PathBuf::from(
                blaze_util::string_encoding::internal_to_platform(&user_home).into_owned(),
            )
            .join(".config")
            .join("gcloud")
        }
    };
    cloud_config_path.join("application_default_credentials.json")
}

/// The credentials `getDefaultCredentialsUnsynchronized` finds, before the quota project of the
/// environment.
fn default_credentials_unsynchronized() -> io::Result<Arc<GoogleCredentials>> {
    const CREDENTIAL_ENV_VAR: &str = "GOOGLE_APPLICATION_CREDENTIALS";
    // First try the environment variable
    if let Ok(credentials_path) = std::env::var(CREDENTIAL_ENV_VAR)
        && !credentials_path.is_empty()
    {
        let read = || -> io::Result<Arc<GoogleCredentials>> {
            let path = std::path::Path::new(&credentials_path);
            if !path.exists() {
                // Path will be put in the message from the catch block below
                return Err(io_exception("File does not exist."));
            }
            from_stream(&std::fs::read(path)?)
        };
        return read().map_err(|e| {
            // catch (IOException e): a runtime exception goes through as it is.
            if google_json::is_runtime_exception(&e) {
                return e;
            }
            io_exception(format!(
                "Error reading credential file from environment variable {CREDENTIAL_ENV_VAR}, value '{credentials_path}': {}",
                java_message(&e)
            ))
        });
    }
    // Then try the well-known file
    let well_known_file = get_well_known_credentials_file();
    if well_known_file.is_file() {
        return std::fs::read(&well_known_file)
            .and_then(|bytes| from_stream(&bytes))
            .map_err(|e| {
                if google_json::is_runtime_exception(&e) {
                    return e;
                }
                io_exception(format!(
                    "Error reading credential file from location {}: {}",
                    well_known_file.display(),
                    java_message(&e)
                ))
            });
    }
    // PORT: App Engine (`runningOnAppEngine` looks for the App Engine API class, which a Bazel
    // server never has) is not tried.
    // Then try Cloud Shell. This must be done BEFORE checking Compute Engine, as Cloud Shell
    // runs on GCE VMs.
    // tryGetCloudShellCredentials: CloudShellCredentials.create(Integer.parseInt(port)).
    // Java: com/google/auth/oauth2/DefaultCredentialsProvider.java DefaultCredentialsProvider.tryGetCloudShellCredentials
    if let Ok(port) = std::env::var("DEVSHELL_CLIENT_PORT") {
        let auth_port: u16 = port.trim().parse().map_err(|_| {
            io_exception(format!(
                "NumberFormatException: For input string: \"{port}\""
            ))
        })?;
        return Ok(GoogleCredentials::new(Kind::CloudShell { auth_port }, None));
    }
    // Then try Compute Engine and GAE 8 standard environment
    // Java: com/google/auth/oauth2/DefaultCredentialsProvider.java DefaultCredentialsProvider.tryGetComputeCredentials
    if is_on_gce() {
        return Ok(GoogleCredentials::new(Kind::ComputeEngine, None));
    }
    Err(io_exception(CLOUDSDK_MISSING_CREDENTIALS))
}

/// The header `request.getHeaders().set("Metadata-Flavor", "Google")` sends. `HttpHeaders` is a
/// case-insensitive `GenericData`: a name that is not one of its declared fields is stored lower
/// case, and that is the name on the wire (the oracle's request, `scripts/remote/gauth-probe` case
/// `gce`, has `metadata-flavor: Google`).
// Java: com/google/api/client/util/GenericData.java GenericData.set
const METADATA_FLAVOR: &str = "metadata-flavor";

/// `ComputeEngineCredentials.isOnGce(transportFactory, provider)`.
// Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.isOnGce
fn is_on_gce() -> bool {
    let no_gce_check = std::env::var("NO_GCE_CHECK").unwrap_or_default();
    // Boolean.parseBoolean
    if no_gce_check.eq_ignore_ascii_case("true") {
        return false;
    }
    // A failure is logged at FINE ("Failed to detect whether running on Google Compute
    // Engine."), below what the server log records.
    ping_compute_engine_metadata() || check_static_gce_detection()
}

/// `pingComputeEngineMetadata`: three GETs of the metadata server (500 ms connect timeout,
/// `Metadata-Flavor: Google`); on GCE it answers with that header. A timeout is ignored, any
/// other I/O error logged.
// Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.pingComputeEngineMetadata
fn ping_compute_engine_metadata() -> bool {
    // getMetadataServerUrl: "http://" + GCE_METADATA_HOST, else "http://metadata.google.internal"
    let url = match std::env::var("GCE_METADATA_HOST") {
        Ok(host) => format!("http://{host}"),
        Err(_) => "http://metadata.google.internal".to_string(),
    };
    let Ok(url) = JavaUri::create(&url) else {
        return false;
    };
    for _ in 1..=3 {
        match http_request(
            "GET",
            &url,
            &[(METADATA_FLAVOR.to_string(), "Google".to_string())],
            None,
            Duration::from_millis(500),
        ) {
            // headersContainValue(response.getHeaders(), "Metadata-Flavor", "Google"); a
            // non-success status throws HttpResponseException (an IOException) in Java.
            Ok((head, _)) if (200..300).contains(&head.code) => {
                return head
                    .header_values("metadata-flavor")
                    .iter()
                    .any(|v| v == "Google");
            }
            // An HttpResponseException or another IOException is logged at FINE ("Encountered an
            // unexpected exception when checking if running on Google Compute Engine using
            // Metadata Service ping."), below what the server log records; a timeout is not.
            Ok(_) | Err(_) => {}
        }
    }
    false
}

/// `checkStaticGceDetection`: on Linux, whether `/sys/class/dmi/id/product_name` starts with
/// "Google".
// Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.checkStaticGceDetection
fn check_static_gce_detection() -> bool {
    match std::fs::read_to_string("/sys/class/dmi/id/product_name") {
        // checkProductNameOnLinux: readLine().trim().startsWith("Google")
        Ok(content) => content
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .starts_with("Google"),
        Err(_) => false,
    }
}

/// The token a refresh produced (`AccessToken`): its value and expiry in milliseconds.
#[derive(Clone)]
struct AccessToken {
    token_value: String,
    expiration_time_millis: Option<i64>,
}

/// Not Java's `AccessToken.toString()` (which prints the token): the value is redacted, so that
/// no `{:?}` can put a token in a log or a message.
impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessToken")
            .field("token_value", &"<redacted>")
            .field("expiration_time_millis", &self.expiration_time_millis)
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CacheState {
    Fresh,
    Stale,
    Expired,
}

/// `OAuth2Credentials.RefreshTask`: one refresh, run by the caller that created it; the others
/// wait for its outcome.
struct RefreshTask {
    started: AtomicBool,
    outcome: Mutex<Option<Result<(), Arc<io::Error>>>>,
    done: Condvar,
}

impl RefreshTask {
    fn wait(&self) -> Result<(), Arc<io::Error>> {
        let mut outcome = self.outcome.lock().unwrap();
        loop {
            if let Some(outcome) = &*outcome {
                return outcome.clone();
            }
            outcome = self.done.wait(outcome).unwrap();
        }
    }
}

struct TokenState {
    /// `value`: the last token (`OAuthValue`).
    value: Option<AccessToken>,
    /// `refreshTask`.
    refresh_task: Option<Arc<RefreshTask>>,
}

/// The account behind a `GoogleCredentials`: which subclass it is and what it refreshes with.
#[derive(Clone)]
enum Kind {
    /// `ServiceAccountCredentials`: the OAuth 2.0 token of a service account, obtained with a
    /// signed JWT assertion.
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials
    ServiceAccount {
        client_email: String,
        private_key: Arc<ring::rsa::KeyPair>,
        private_key_id: String,
        token_server_uri: JavaUri,
        /// `GoogleCredentials.universeDomain`: the key's `universe_domain`, or `googleapis.com`
        /// when it has none (or a blank one).
        universe_domain: String,
    },
    /// `UserCredentials`: an OAuth 2.0 refresh token (what `gcloud auth application-default
    /// login` writes).
    // Java: com/google/auth/oauth2/UserCredentials.java UserCredentials
    User {
        client_id: String,
        client_secret: String,
        refresh_token: String,
        token_server_uri: JavaUri,
    },
    /// `ComputeEngineCredentials`: the token of the VM's default service account, from the
    /// metadata server.
    // Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials
    ComputeEngine,
    /// `CloudShellCredentials`: the token Cloud Shell's local credential port hands out.
    // Java: com/google/auth/oauth2/CloudShellCredentials.java CloudShellCredentials
    CloudShell { auth_port: u16 },
    /// `ImpersonatedCredentials`: a token of `target_principal`, from the IAM Credentials API,
    /// requested with the token of the source credentials (`GoogleCredentials.source_credentials`).
    // Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials
    Impersonated {
        target_principal: String,
        delegates: Vec<String>,
        lifetime: i32,
        /// `iamEndpointOverride`: the key file's `service_account_impersonation_url`.
        iam_endpoint_override: Option<String>,
    },
    /// `IdentityPoolCredentials` (an `ExternalAccountCredentials`): a subject token from a file
    /// or a URL, exchanged at the STS token URL, then impersonated when the file names a service
    /// account.
    // Java: com/google/auth/oauth2/IdentityPoolCredentials.java IdentityPoolCredentials
    External(Arc<ExternalAccount>),
    /// `ExternalAccountAuthorizedUserCredentials`: a refresh token of a workforce identity,
    /// exchanged at `token_url` with the client's id and secret (HTTP basic authentication).
    /// The refresh token is replaced by the one a response brings (`this.refreshToken = ...`).
    // Java: com/google/auth/oauth2/ExternalAccountAuthorizedUserCredentials.java ExternalAccountAuthorizedUserCredentials
    ExternalAccountAuthorizedUser {
        client_id: Option<String>,
        client_secret: Option<String>,
        token_url: Option<String>,
        refresh_token: Arc<Mutex<Option<String>>>,
    },
    /// `GdchCredentials`: a service identity of Google Distributed Cloud Hosted. Its token
    /// request needs an API audience (`createWithGdchAudience`), which Bazel never gives, so a
    /// refresh is the `NullPointerException` of the missing audience.
    // Java: com/google/auth/oauth2/GdchCredentials.java GdchCredentials
    Gdch,
}

/// The fields of an `ExternalAccountCredentials` of the identity-pool kind.
// Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials
#[derive(Clone)]
struct ExternalAccount {
    audience: String,
    subject_token_type: String,
    token_url: String,
    credential_source: ExternalCredentialSource,
    service_account_impersonation_url: Option<String>,
    workforce_pool_user_project: Option<String>,
    /// `ServiceAccountImpersonationOptions.lifetime`.
    impersonation_lifetime: i32,
    /// The value of `x-goog-api-client` (`ExternalAccountMetricsHandler`), fixed when the file is
    /// read: the copies made from these credentials keep their handler.
    metrics_header: String,
}

/// The subclass of `ExternalAccountCredentials` and its credential source.
#[derive(Clone)]
enum ExternalCredentialSource {
    /// `IdentityPoolCredentials`.
    IdentityPool(IdentityPoolCredentialSource),
    /// `AwsCredentials` (with its `InternalAwsSecurityCredentialsSupplier`).
    Aws(AwsCredentialSource),
    /// `PluggableAuthCredentials` (with its `PluggableAuthHandler`).
    Executable(PluggableAuthCredentialSource),
}

/// `PluggableAuthCredentialSource`: the command, its timeout and the output file.
// Java: com/google/auth/oauth2/PluggableAuthCredentialSource.java PluggableAuthCredentialSource
#[derive(Clone)]
struct PluggableAuthCredentialSource {
    command: Option<String>,
    timeout_ms: i32,
    output_file: Option<String>,
}

/// `AwsCredentialSource`: the metadata URLs and the GetCallerIdentity URL to sign.
// Java: com/google/auth/oauth2/AwsCredentialSource.java AwsCredentialSource
#[derive(Clone)]
struct AwsCredentialSource {
    region_url: Option<String>,
    url: Option<String>,
    /// `regional_cred_verification_url` (`{region}` replaced when signing).
    regional_credential_verification_url: Option<String>,
    imdsv2_session_token_url: Option<String>,
}

/// `IdentityPoolCredentialSource`: where the subject token is and how it is written.
// Java: com/google/auth/oauth2/IdentityPoolCredentialSource.java IdentityPoolCredentialSource
#[derive(Clone)]
struct IdentityPoolCredentialSource {
    location: SubjectTokenLocation,
    /// `subjectTokenFieldName`: `None` for the text format.
    subject_token_field_name: Option<String>,
}

#[derive(Clone)]
enum SubjectTokenLocation {
    File(String),
    /// The URL and the headers of the request (`credentialSource.headers`: the `HashMap`'s
    /// entries, in its iteration order, with the values as parsed).
    Url(String, Vec<(String, google_json::JavaJson)>),
}

/// A `GoogleCredentials` (`OAuth2Credentials`): an account, its scopes and quota project, and the
/// cache of its access token.
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials
pub struct GoogleCredentials {
    kind: Kind,
    scopes: Vec<String>,
    /// `quotaProjectId`: sent as `x-goog-user-project` (`getAdditionalHeaders`).
    quota_project_id: Option<String>,
    /// `ImpersonatedCredentials.sourceCredentials` (`None` for the other kinds). A field of the
    /// instance: the first refresh replaces it with a scoped copy (`refreshAccessToken`).
    source_credentials: Mutex<Option<Arc<GoogleCredentials>>>,
    /// `ServiceAccountCredentials.selfSignedJwtCredentialsWithScope`: made on first use.
    self_signed_jwt_credentials_with_scope: Mutex<Option<Arc<JwtCredentials>>>,
    state: Mutex<TokenState>,
}

impl GoogleCredentials {
    fn new(kind: Kind, quota_project_id: Option<String>) -> Arc<GoogleCredentials> {
        GoogleCredentials::with(kind, Vec::new(), quota_project_id, None)
    }

    /// The credentials the builders make: no token yet.
    fn with(
        kind: Kind,
        scopes: Vec<String>,
        quota_project_id: Option<String>,
        source_credentials: Option<Arc<GoogleCredentials>>,
    ) -> Arc<GoogleCredentials> {
        Arc::new(GoogleCredentials {
            kind,
            scopes,
            quota_project_id,
            source_credentials: Mutex::new(source_credentials),
            self_signed_jwt_credentials_with_scope: Mutex::new(None),
            state: Mutex::new(TokenState {
                value: None,
                refresh_task: None,
            }),
        })
    }

    /// `ExternalAccountCredentials.fromJson(json, transportFactory)` for an identity-pool
    /// credential source (a file or a URL), then the checks of the constructors
    /// (`ExternalAccountCredentials(Builder)`, `IdentityPoolCredentials(Builder)`).
    ///
    /// A value of the wrong JSON type is the `ClassCastException` of its cast; the checks of the
    /// constructors throw `IllegalArgumentException` / `NullPointerException`, runtime exceptions.
    // Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.fromJson
    /// `raw` is the file's object as the library's parser gave it (the credential source's
    /// header values keep their Java types and number texts).
    fn external_account_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
        raw: &[(String, google_json::JavaJson)],
    ) -> io::Result<Arc<GoogleCredentials>> {
        let optional_string = cast_string;
        let optional_map = cast_map;
        let audience = optional_string(json, "audience")?;
        let subject_token_type = optional_string(json, "subject_token_type")?;
        let token_url = optional_string(json, "token_url")?;
        let credential_source = optional_map(json, "credential_source")?;
        let service_account_impersonation_url =
            optional_string(json, "service_account_impersonation_url")?;
        let _token_info_url = optional_string(json, "token_info_url")?;
        let _client_id = optional_string(json, "client_id")?;
        let _client_secret = optional_string(json, "client_secret")?;
        let quota_project_id = optional_string(json, "quota_project_id")?;
        let workforce_pool_user_project = optional_string(json, "workforce_pool_user_project")?;
        let universe_domain = optional_string(json, "universe_domain")?;
        let impersonation =
            optional_map(json, "service_account_impersonation")?.unwrap_or_default();
        let Some(credential_source) = credential_source else {
            // isAwsCredential(null): credentialSource.containsKey(...)
            return Err(google_json::runtime_exception(
                google_json::NULL_POINTER_EXCEPTION,
                "Cannot invoke \"java.util.Map.containsKey(Object)\" because \"credentialSource\" is null",
            ));
        };
        // isAwsCredential / isPluggableAuthCredential
        let is_aws = credential_source.contains_key("environment_id")
            && cast_string(&credential_source, "environment_id")?
                .is_some_and(|environment_id| environment_id.starts_with("aws"));
        let is_executable = !is_aws && credential_source.contains_key("executable");
        let (credential_source, workforce_pool_user_project) = if is_executable {
            (
                ExternalCredentialSource::Executable(pluggable_auth_credential_source(
                    &credential_source,
                )?),
                workforce_pool_user_project,
            )
        } else if is_aws {
            // AwsCredentials.newBuilder()...: no workforce pool user project is set.
            (
                ExternalCredentialSource::Aws(aws_credential_source(&credential_source)?),
                None,
            )
        } else {
            (
                ExternalCredentialSource::IdentityPool(identity_pool_credential_source(
                    &credential_source,
                    raw.iter()
                        .rev()
                        .find(|(key, _)| key == "credential_source")
                        .and_then(|(_, value)| match value {
                            google_json::JavaJson::Object(entries) => Some(entries.as_slice()),
                            _ => None,
                        }),
                )?),
                workforce_pool_user_project,
            )
        };
        // ExternalAccountCredentials(Builder): checkNotNull(audience), checkNotNull(subjectTokenType)
        // (a NullPointerException without a message).
        let (Some(audience), Some(subject_token_type)) = (audience, subject_token_type) else {
            return Err(google_json::runtime_exception_without_message(
                google_json::NULL_POINTER_EXCEPTION,
            ));
        };
        // GoogleCredentials(Builder): a blank universe domain is the default one.
        let universe_domain = universe_domain
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "googleapis.com".to_string());
        let token_url = token_url.unwrap_or_else(|| {
            "https://sts.{UNIVERSE_DOMAIN}/v1/token".replace("{UNIVERSE_DOMAIN}", &universe_domain)
        });
        let (impersonation_lifetime, custom_token_lifetime_requested) =
            service_account_impersonation_options(&impersonation)?;
        if workforce_pool_user_project.is_some() && !is_workforce_pool_configuration(&audience) {
            return Err(illegal_argument(
                "The workforce_pool_user_project parameter should only be provided for a Workforce Pool configuration.",
            ));
        }
        if !is_valid_url(&token_url) {
            return Err(illegal_argument("The provided token URL is invalid."));
        }
        if let Some(url) = &service_account_impersonation_url
            && !is_valid_url(url)
        {
            return Err(illegal_argument(
                "The provided service account impersonation URL is invalid.",
            ));
        }
        // ExternalAccountMetricsHandler.getExternalAccountMetricsHeader: "%s %s %s/%s %s/%s %s/%s"
        // of MetricsUtils.getLanguageAndAuthLibraryVersions() ("gl-java/" + the JVM's
        // java.version + " auth/" + the library's version), the section, the source type and the
        // two flags.
        let metrics_header = format!(
            "gl-java/{EMBEDDED_JAVA_VERSION} auth/{AUTH_LIBRARY_VERSION} google-byoid-sdk source/{} sa-impersonation/{} config-lifetime/{}",
            match &credential_source {
                ExternalCredentialSource::IdentityPool(source) => match source.location {
                    SubjectTokenLocation::File(_) => "file",
                    SubjectTokenLocation::Url(..) => "url",
                },
                // AWS_METRICS_HEADER_VALUE
                ExternalCredentialSource::Aws(_) => "aws",
                // PLUGGABLE_AUTH_METRICS_HEADER_VALUE
                ExternalCredentialSource::Executable(_) => "executable",
            },
            service_account_impersonation_url.is_some(),
            custom_token_lifetime_requested
        );
        Ok(GoogleCredentials::with(
            Kind::External(Arc::new(ExternalAccount {
                audience,
                subject_token_type,
                token_url,
                credential_source,
                service_account_impersonation_url,
                workforce_pool_user_project,
                impersonation_lifetime,
                metrics_header,
            })),
            // scopes == null || scopes.isEmpty(): cloud-platform
            vec![CLOUD_PLATFORM_SCOPE.to_string()],
            quota_project_id,
            None,
        ))
    }

    /// `ExternalAccountAuthorizedUserCredentials.fromJson(json, transportFactory)`, then the
    /// constructor's check (`Preconditions.checkState`: an `IllegalStateException`). `audience`,
    /// `token_info_url`, `revoke_url` and `universe_domain` are read and not used by a refresh.
    // Java: com/google/auth/oauth2/ExternalAccountAuthorizedUserCredentials.java ExternalAccountAuthorizedUserCredentials.fromJson
    fn external_account_authorized_user_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let _audience = cast_string(json, "audience")?;
        let refresh_token = cast_string(json, "refresh_token")?;
        let token_url = cast_string(json, "token_url")?;
        let _token_info_url = cast_string(json, "token_info_url")?;
        let _revoke_url = cast_string(json, "revoke_url")?;
        let client_id = cast_string(json, "client_id")?;
        let client_secret = cast_string(json, "client_secret")?;
        let quota_project_id = cast_string(json, "quota_project_id")?;
        let _universe_domain = cast_string(json, "universe_domain")?;
        // getAccessToken() == null (the file gives none) && !canRefresh()
        if !can_refresh_external_account_authorized_user(
            client_id.as_deref(),
            client_secret.as_deref(),
            token_url.as_deref(),
            refresh_token.as_deref(),
        ) {
            return Err(google_json::runtime_exception(
                google_json::ILLEGAL_STATE_EXCEPTION,
                "ExternalAccountAuthorizedUserCredentials must be initialized with an access token or fields to enable refresh: ('refresh_token', 'token_url', 'client_id', 'client_secret').",
            ));
        }
        Ok(GoogleCredentials::new(
            Kind::ExternalAccountAuthorizedUser {
                client_id,
                client_secret,
                token_url,
                refresh_token: Arc::new(Mutex::new(refresh_token)),
            },
            quota_project_id,
        ))
    }

    /// `GdchCredentials.fromJson(json)`: first the transport of `ca_cert_path`
    /// (`TransportFactoryForGdch`, which reads the certificates now), then the fields
    /// (`validateField`: present and not empty), the format version, the token URI and the
    /// private key.
    // Java: com/google/auth/oauth2/GdchCredentials.java GdchCredentials.fromJson
    fn gdch_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let ca_cert_path = cast_string(json, "ca_cert_path")?;
        gdch_transport_factory(ca_cert_path.as_deref())?;
        let validate_field = |key: &str| -> io::Result<String> {
            match cast_string(json, key)? {
                Some(value) if !value.is_empty() => Ok(value),
                _ => Err(io_exception(format!(
                    "Error reading GDCH service account credential from JSON, {key} is misconfigured."
                ))),
            }
        };
        let format_version = validate_field("format_version")?;
        let _project_id = validate_field("project")?;
        let _private_key_id = validate_field("private_key_id")?;
        let private_key_pkcs8 = validate_field("private_key")?;
        let _service_identity_name = validate_field("name")?;
        let token_server_uri = validate_field("token_uri")?;
        let _ca_cert_path = cast_string(json, "ca_cert_path")?;
        // SUPPORTED_FORMAT_VERSION
        if format_version != "1" {
            return Err(io_exception("Only format version 1 is supported."));
        }
        if JavaUri::create(&token_server_uri).is_err() {
            return Err(io_exception(
                "Token server URI specified in 'token_uri' could not be parsed.",
            ));
        }
        // fromPkcs8: OAuth2Utils.privateKeyFromPkcs8
        private_key_from_pkcs8(&private_key_pkcs8)?;
        Ok(GoogleCredentials::new(Kind::Gdch, None))
    }

    /// The current `sourceCredentials` (what `toBuilder()` copies).
    fn current_source(&self) -> Option<Arc<GoogleCredentials>> {
        self.source_credentials.lock().unwrap().clone()
    }

    /// `getAccessToken()`: the token held, if any.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.getAccessToken
    fn access_token(&self) -> Option<AccessToken> {
        self.state.lock().unwrap().value.clone()
    }

    /// `ImpersonatedCredentials.fromJson(json, transportFactory)`: the source credentials (a
    /// user or a service account), the target principal taken from
    /// `service_account_impersonation_url`, the delegates and the quota project; no scopes and a
    /// lifetime of 3600 s. A value of the wrong type, or no URL or source, is a
    /// `CredentialFormatException` ("An invalid input stream was provided.").
    // Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials.fromJson
    fn impersonated_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        use serde_json::Value;
        let invalid = || io_exception("An invalid input stream was provided.");
        // (String) map.get(key): absent is null; any other type (JSON null included, which the
        // parser stores as a sentinel object) is a ClassCastException.
        let optional_string = |map: &serde_json::Map<String, Value>, key: &str| match map.get(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(invalid()),
        };
        let service_account_impersonation_url =
            optional_string(json, "service_account_impersonation_url")?;
        let delegates = match json.get("delegates") {
            None => None,
            // PORT: Java keeps the parsed list unchecked (a non-string element fails later);
            // here it is refused at once as the invalid stream.
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                    .collect::<io::Result<Vec<String>>>()?,
            ),
            Some(_) => return Err(invalid()),
        };
        let Some(Value::Object(source_credentials_json)) = json.get("source_credentials") else {
            return Err(invalid());
        };
        let source_credentials_type = optional_string(source_credentials_json, "type")?;
        let quota_project_id = optional_string(json, "quota_project_id")?;
        let target_principal = service_account_impersonation_url
            .as_deref()
            .and_then(extract_target_principal)
            .ok_or_else(invalid)?;
        let source_credentials = match source_credentials_type.as_deref() {
            Some("authorized_user") => GoogleCredentials::user_from_json(source_credentials_json)?,
            Some("service_account") => {
                GoogleCredentials::service_account_from_json(source_credentials_json)?
            }
            other => {
                return Err(io_exception(format!(
                    "A credential of type {} is not supported as source credential for impersonation.",
                    other.unwrap_or("null")
                )));
            }
        };
        Ok(GoogleCredentials::with(
            Kind::Impersonated {
                target_principal,
                // the constructor: a null list becomes an empty one
                delegates: delegates.unwrap_or_default(),
                lifetime: IMPERSONATED_DEFAULT_LIFETIME_IN_SECONDS,
                iam_endpoint_override: service_account_impersonation_url,
            },
            Vec::new(),
            quota_project_id,
            Some(source_credentials),
        ))
    }

    /// `UserCredentials.fromJson(json, transportFactory)`. The token server is the default
    /// one: the method reads no `token_uri` (`setTokenServerUri(null)`).
    // Java: com/google/auth/oauth2/UserCredentials.java UserCredentials.fromJson
    fn user_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let client_id = cast_string(json, "client_id")?;
        let client_secret = cast_string(json, "client_secret")?;
        let refresh_token = cast_string(json, "refresh_token")?;
        let quota_project_id = cast_string(json, "quota_project_id")?;
        let (Some(client_id), Some(client_secret), Some(refresh_token)) =
            (client_id, client_secret, refresh_token)
        else {
            return Err(io_exception(
                "Error reading user credential from JSON,  expecting 'client_id', 'client_secret' and 'refresh_token'.",
            ));
        };
        Ok(GoogleCredentials::new(
            Kind::User {
                client_id,
                client_secret,
                refresh_token,
                token_server_uri: JavaUri::create(TOKEN_SERVER_URI).expect("a valid URI"),
            },
            quota_project_id,
        ))
    }

    /// `ServiceAccountCredentials.fromJson(json, transportFactory)`.
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.fromJson
    fn service_account_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let client_id = cast_string(json, "client_id")?;
        let client_email = cast_string(json, "client_email")?;
        let private_key_pkcs8 = cast_string(json, "private_key")?;
        let private_key_id = cast_string(json, "private_key_id")?;
        let _project_id = cast_string(json, "project_id")?;
        let token_server_uri = cast_string(json, "token_uri")?;
        let quota_project_id = cast_string(json, "quota_project_id")?;
        // GoogleCredentials(Builder): a null or blank universe domain is the default one.
        let universe_domain = cast_string(json, "universe_domain")?
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| GOOGLE_DEFAULT_UNIVERSE.to_string());
        let token_server_uri = match token_server_uri {
            Some(uri) => JavaUri::create(&uri).map_err(|_| {
                io_exception("Token server URI specified in 'token_uri' could not be parsed.")
            })?,
            None => JavaUri::create(TOKEN_SERVER_URI).expect("a valid URI"),
        };
        let (Some(_client_id), Some(client_email), Some(private_key_pkcs8), Some(private_key_id)) =
            (client_id, client_email, private_key_pkcs8, private_key_id)
        else {
            return Err(io_exception(
                "Error reading service account credential from JSON, expecting  'client_id', 'client_email', 'private_key' and 'private_key_id'.",
            ));
        };
        let private_key = private_key_from_pkcs8(&private_key_pkcs8)?;
        Ok(GoogleCredentials::new(
            Kind::ServiceAccount {
                client_email,
                private_key,
                private_key_id,
                token_server_uri,
                universe_domain,
            },
            quota_project_id,
        ))
    }

    /// `createScoped(scopes)`: a service account, a Compute Engine account or an impersonated
    /// account with these scopes (and no cached token; the impersonated copy keeps the current
    /// source credentials, as `toBuilder()` does); the other kinds need no scopes
    /// (`GoogleCredentials.createScoped` returns `this`).
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.createScoped
    // Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.createScoped
    // Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials.createScoped
    // Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.createScoped
    pub fn create_scoped(self: &Arc<Self>, scopes: &[String]) -> Arc<GoogleCredentials> {
        match self.kind {
            Kind::ServiceAccount { .. } | Kind::ComputeEngine | Kind::Impersonated { .. } => {
                GoogleCredentials::with(
                    self.kind.clone(),
                    scopes.to_vec(),
                    self.quota_project_id.clone(),
                    self.current_source(),
                )
            }
            // IdentityPoolCredentials.createScoped: a copy with these scopes, which the
            // constructor makes cloud-platform when there are none.
            Kind::External(_) => GoogleCredentials::with(
                self.kind.clone(),
                if scopes.is_empty() {
                    vec![CLOUD_PLATFORM_SCOPE.to_string()]
                } else {
                    scopes.to_vec()
                },
                self.quota_project_id.clone(),
                None,
            ),
            Kind::User { .. }
            | Kind::CloudShell { .. }
            | Kind::ExternalAccountAuthorizedUser { .. }
            | Kind::Gdch => self.clone(),
        }
    }

    /// `createWithQuotaProject(quotaProject)`.
    // Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.createWithQuotaProject
    fn create_with_quota_project(self: &Arc<Self>, quota_project: &str) -> Arc<GoogleCredentials> {
        // toBuilder().build(): a new instance with the fields as they are now.
        let kind = match &self.kind {
            Kind::ExternalAccountAuthorizedUser {
                client_id,
                client_secret,
                token_url,
                refresh_token,
            } => Kind::ExternalAccountAuthorizedUser {
                client_id: client_id.clone(),
                client_secret: client_secret.clone(),
                token_url: token_url.clone(),
                refresh_token: Arc::new(Mutex::new(refresh_token.lock().unwrap().clone())),
            },
            other => other.clone(),
        };
        GoogleCredentials::with(
            kind,
            self.scopes.clone(),
            Some(quota_project.to_string()),
            self.current_source(),
        )
    }

    /// `createAssertion(jsonFactory, currentTime)`: the signed JWT of the token request.
    ///
    /// The header and the payload are written as google-http-client's JSON writer writes them:
    /// the declared keys of `JsonWebSignature.Header` / `JsonWebToken.Payload` in alphabetical
    /// order, then the keys put by name (`scope`).
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.createAssertion
    fn create_assertion(
        &self,
        client_email: &str,
        private_key: &ring::rsa::KeyPair,
        private_key_id: &str,
        current_time_millis: i64,
    ) -> io::Result<String> {
        use base64::Engine as _;
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let json_string = |s: &str| serde_json::to_string(s).expect("a string serializes");
        let header = format!(
            "{{\"alg\":\"RS256\",\"kid\":{},\"typ\":\"JWT\"}}",
            json_string(private_key_id)
        );
        let iat = current_time_millis / 1000;
        let exp = iat + DEFAULT_LIFETIME_IN_SECONDS;
        // payload.setAudience(OAuth2Utils.TOKEN_SERVER_URI) ... payload.put("scope", ...)
        let payload = format!(
            "{{\"aud\":{},\"exp\":{exp},\"iat\":{iat},\"iss\":{},\"scope\":{}}}",
            json_string(TOKEN_SERVER_URI),
            json_string(client_email),
            json_string(&self.scopes.join(" "))
        );
        // JsonWebSignature.signUsingRsaSha256
        let content = format!("{}.{}", b64(header.as_bytes()), b64(payload.as_bytes()));
        let mut signature = vec![0u8; private_key.public().modulus_len()];
        private_key
            .sign(
                &ring::signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                content.as_bytes(),
                &mut signature,
            )
            .map_err(|_| {
                io_exception("Error signing service account access token request with private key.")
            })?;
        Ok(format!("{content}.{}", b64(&signature)))
    }

    /// `refreshAccessToken()` of the credentials' class.
    fn refresh_access_token(&self) -> io::Result<AccessToken> {
        match &self.kind {
            Kind::ServiceAccount {
                client_email,
                private_key,
                private_key_id,
                token_server_uri,
                universe_domain: _,
            } => self.refresh_service_account(
                client_email,
                private_key,
                private_key_id,
                token_server_uri,
            ),
            Kind::User {
                client_id,
                client_secret,
                refresh_token,
                token_server_uri,
            } => refresh_user(client_id, client_secret, refresh_token, token_server_uri),
            Kind::ComputeEngine => self.refresh_compute_engine(),
            Kind::CloudShell { auth_port } => refresh_cloud_shell(*auth_port),
            Kind::Impersonated {
                target_principal,
                delegates,
                lifetime,
                iam_endpoint_override,
            } => self.refresh_impersonated(
                target_principal,
                delegates,
                *lifetime,
                iam_endpoint_override.as_deref(),
            ),
            Kind::External(account) => self.refresh_external(account),
            // checkNotNull(this.apiAudience, ...): Bazel never calls createWithGdchAudience.
            // So the token request's failures (GoogleAuthExceptions at GdchCredentials.java:219
            // and :221 (google-auth-library 1.24.1)) cannot be reached: the refresh fails before it.
            // Java: com/google/auth/oauth2/GdchCredentials.java GdchCredentials.refreshAccessToken
            Kind::Gdch => Err(google_json::runtime_exception(
                google_json::NULL_POINTER_EXCEPTION,
                "Audience are not configured for GDCH service account. Specify the audience by calling createWithGDCHAudience.",
            )),
            Kind::ExternalAccountAuthorizedUser {
                client_id,
                client_secret,
                token_url,
                refresh_token,
            } => refresh_external_account_authorized_user(
                client_id.as_deref(),
                client_secret.as_deref(),
                token_url.as_deref(),
                refresh_token,
            ),
        }
    }

    /// `IdentityPoolCredentials.refreshAccessToken()`: the subject token, exchanged at the token
    /// URL (`exchangeExternalCredentialForAccessToken`); with a service account to impersonate,
    /// the exchange is made by an `ImpersonatedCredentials` whose source is a copy of these
    /// credentials without the impersonation URL (built anew for each refresh).
    // Java: com/google/auth/oauth2/IdentityPoolCredentials.java IdentityPoolCredentials.refreshAccessToken
    // Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.exchangeExternalCredentialForAccessToken
    fn refresh_external(&self, account: &ExternalAccount) -> io::Result<AccessToken> {
        let subject_token = match &account.credential_source {
            ExternalCredentialSource::IdentityPool(source) => retrieve_subject_token(source)?,
            // AwsCredentials.retrieveSubjectToken
            ExternalCredentialSource::Aws(source) => {
                retrieve_aws_subject_token(source, &account.audience, None, &getenv)?
            }
            // PluggableAuthCredentials.retrieveSubjectToken
            ExternalCredentialSource::Executable(source) => {
                retrieve_executable_subject_token(source, account, &getenv)?
            }
        };
        if let Some(url) = &account.service_account_impersonation_url {
            // buildImpersonatedCredentials
            let source = GoogleCredentials::with(
                Kind::External(Arc::new(ExternalAccount {
                    service_account_impersonation_url: None,
                    ..account.clone()
                })),
                self.scopes.clone(),
                self.quota_project_id.clone(),
                None,
            );
            let target_principal = extract_target_principal(url).ok_or_else(|| {
                io_exception(
                    "Unable to determine target principal from service account impersonation URL.",
                )
            })?;
            let impersonated = GoogleCredentials::with(
                Kind::Impersonated {
                    target_principal,
                    delegates: Vec::new(),
                    lifetime: account.impersonation_lifetime,
                    iam_endpoint_override: Some(url.clone()),
                },
                self.scopes.clone(),
                None,
                Some(source),
            );
            return impersonated.refresh_access_token();
        }
        // StsRequestHandler.buildTokenRequest: a GenericData, written in the order set.
        let mut form: Vec<(&str, String)> = vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token_type", account.subject_token_type.clone()),
            ("subject_token", subject_token),
        ];
        if !self.scopes.is_empty() {
            form.push(("scope", self.scopes.join(" ")));
        }
        form.push((
            "requested_token_type",
            "urn:ietf:params:oauth:token-type:access_token".to_string(),
        ));
        if !account.audience.is_empty() {
            form.push(("audience", account.audience.clone()));
        }
        if let Some(user_project) = &account.workforce_pool_user_project {
            // new GenericJson().put("userProject", ...).toString()
            form.push((
                "options",
                format!(
                    "{{\"userProject\":{}}}",
                    serde_json::to_string(user_project).expect("a string serializes")
                ),
            ));
        }
        let body = form
            .iter()
            .map(|(k, v)| format!("{}={}", escape_uri(k), escape_uri(v)))
            .collect::<Vec<_>>()
            .join("&");
        let token_url =
            JavaUri::create(&account.token_url).map_err(|e| io_exception(e.to_string()))?;
        let headers = [
            (
                "x-goog-api-client".to_string(),
                account.metrics_header.clone(),
            ),
            (
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
            ),
        ];
        let (head, content) = http_request(
            "POST",
            &token_url,
            &headers,
            Some(body.as_bytes()),
            DEFAULT_TIMEOUT,
        )?;
        if !(200..300).contains(&head.code) {
            return Err(oauth_exception_from_response(&content));
        }
        sts_token_exchange_response(&content)
    }

    /// `ImpersonatedCredentials.refreshAccessToken()`: refreshes the source credentials (scoped
    /// to cloud-platform the first time), then POSTs `{"delegates", "scope", "lifetime"}` to the
    /// IAM Credentials endpoint with the source's request metadata (`HttpCredentialsAdapter`).
    /// A 401 refreshes the source and retries (`HttpCredentialsAdapter.handleResponse`, at most
    /// `HttpRequest`'s 10 retries); any other failure of the call is "Error requesting access
    /// token".
    // Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials.refreshAccessToken
    fn refresh_impersonated(
        &self,
        target_principal: &str,
        delegates: &[String],
        lifetime: i32,
        iam_endpoint_override: Option<&str>,
    ) -> io::Result<AccessToken> {
        let source = {
            let mut slot = self.source_credentials.lock().unwrap();
            let current = slot
                .clone()
                .expect("an impersonated credential has source credentials");
            if current.access_token().is_none() {
                let scoped = current.create_scoped(&[CLOUD_PLATFORM_SCOPE.to_string()]);
                *slot = Some(scoped.clone());
                scoped
            } else {
                current
            }
        };
        // sourceCredentials.refreshIfExpired(): IOException("Unable to refresh
        // sourceCredentials", e), whose message is its own.
        if source.request_metadata().is_err() {
            return Err(io_exception("Unable to refresh sourceCredentials"));
        }
        let url = match iam_endpoint_override {
            Some(url) => url.to_string(),
            None => format!(
                "https://iamcredentials.googleapis.com/v1/projects/-/serviceAccounts/{target_principal}:generateAccessToken"
            ),
        };
        let url = JavaUri::create(&url).map_err(|e| io_exception(e.to_string()))?;
        // JsonHttpContent of ImmutableMap.of("delegates", delegates, "scope", scopes,
        // "lifetime", lifetime + "s"), written by GsonFactory.
        // PORT: serde_json escapes strings as Gson's JsonWriter does, except U+2028/U+2029,
        // which Gson writes as \u2028/\u2029.
        let body = format!(
            "{{\"delegates\":{},\"scope\":{},\"lifetime\":{}}}",
            serde_json::to_string(delegates).expect("strings serialize"),
            serde_json::to_string(&self.scopes).expect("strings serialize"),
            serde_json::to_string(&format!("{lifetime}s")).expect("a string serializes")
        );
        let request_failed = || io_exception("Error requesting access token");
        let mut retries = HTTP_REQUEST_DEFAULT_NUMBER_OF_RETRIES;
        let content = loop {
            // HttpCredentialsAdapter.initialize: the source's request metadata as headers (an
            // IOException here is not wrapped), then the content's type.
            let mut headers: Vec<(String, String)> = Vec::new();
            for (name, values) in source.request_metadata_for_uri(Some(&url))? {
                for value in values {
                    headers.push((name.clone(), value));
                }
            }
            headers.push((
                "Content-Type".to_string(),
                "application/json; charset=UTF-8".to_string(),
            ));
            match http_request(
                "POST",
                &url,
                &headers,
                Some(body.as_bytes()),
                DEFAULT_TIMEOUT,
            ) {
                Ok((head, content)) if (200..300).contains(&head.code) => break content,
                Ok((head, _)) => {
                    if retries > 0 && adapter_handles_response(&head) {
                        // credentials.refresh(); a failure is logged at SEVERE and ends the
                        // retries.
                        match crate::authandtls::Credentials::refresh(&*source) {
                            Ok(()) => {
                                retries -= 1;
                                continue;
                            }
                            Err(e) => blaze_util::server_logger::severe(
                                "com.google.auth.http.HttpCredentialsAdapter",
                                "handleResponse",
                                "unable to refresh token",
                                Some(&java_exception_to_string(&e)),
                            ),
                        }
                    }
                    return Err(request_failed());
                }
                Err(_) => return Err(request_failed()),
            }
        };
        // response.parseAs(GenericData.class)
        let response = serde_json::Value::Object(parse_library_json(&content)?);
        let validate_string = |key: &str, error_prefix: &str| -> io::Result<String> {
            match response.get(key) {
                None => Err(io_exception(format!(
                    "{error_prefix}Expected value {key} not found."
                ))),
                Some(serde_json::Value::String(s)) => Ok(s.clone()),
                Some(_) => Err(io_exception(format!(
                    "{error_prefix}Expected string value {key} of wrong type."
                ))),
            }
        };
        let access_token = validate_string("accessToken", "Expected to find an accessToken")?;
        let expire_time = validate_string("expireTime", "Expected to find an expireTime")?;
        let expiration_time_millis = parse_rfc3339_seconds(&expire_time).ok_or_else(|| {
            io_exception(format!(
                "Error parsing expireTime: Unparseable date: \"{expire_time}\""
            ))
        })?;
        Ok(AccessToken {
            token_value: access_token,
            expiration_time_millis: Some(expiration_time_millis),
        })
    }

    /// `ServiceAccountCredentials.refreshAccessToken()`: POSTs the assertion to the token
    /// server.
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.refreshAccessToken
    fn refresh_service_account(
        &self,
        client_email: &str,
        private_key: &ring::rsa::KeyPair,
        private_key_id: &str,
        token_server_uri: &JavaUri,
    ) -> io::Result<AccessToken> {
        let assertion = self.create_assertion(
            client_email,
            private_key,
            private_key_id,
            current_time_millis(),
        )?;
        // UrlEncodedContent of {grant_type, assertion}
        let body = format!(
            "grant_type={}&assertion={}",
            escape_uri(GRANT_TYPE),
            escape_uri(&assertion)
        );
        let headers = [(
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
        )];
        let error_message = |cause: &str| {
            format!("Error getting access token for service account: {cause}, iss: {client_email}")
        };
        // ExponentialBackOff(initial 1000 ms, randomization 0.1, multiplier 2) for both the
        // retryable statuses and I/O errors, at most `NUMBER_OF_RETRIES` retries.
        let mut back_off = ExponentialBackOff::new();
        let mut retries = NUMBER_OF_RETRIES;
        let (head, content) = loop {
            match http_request(
                "POST",
                token_server_uri,
                &headers,
                Some(body.as_bytes()),
                DEFAULT_TIMEOUT,
            ) {
                Ok((head, content)) if (200..300).contains(&head.code) => break (head, content),
                Ok((head, content)) => {
                    if retries > 0
                        && TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES.contains(&head.code)
                        && back_off.sleep()
                    {
                        retries -= 1;
                        continue;
                    }
                    let message =
                        http_response_exception_message(&head, &content, "POST", token_server_uri);
                    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java:534 ServiceAccountCredentials.refreshAccessToken (google-auth-library 1.24.1)
                    return Err(
                        GoogleAuthException::create_with_token_endpoint_response_exception(
                            head.code,
                            error_message(&message),
                        )
                        .into(),
                    );
                }
                Err(e) => {
                    if retries > 0 && back_off.sleep() {
                        retries -= 1;
                        continue;
                    }
                    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java:536 ServiceAccountCredentials.refreshAccessToken (google-auth-library 1.24.1)
                    return Err(
                        GoogleAuthException::create_with_token_endpoint_io_exception(
                            error_message(&java_message(&e)),
                        )
                        .into(),
                    );
                }
            }
        };
        let _ = head;
        parse_token_response(&content)
    }

    /// `ComputeEngineCredentials.refreshAccessToken()`: GETs the token of the default service
    /// account from the metadata server.
    // Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.refreshAccessToken
    fn refresh_compute_engine(&self) -> io::Result<AccessToken> {
        // createTokenUrlWithScopes: getTokenServerEncodedUrl(), with `scopes` (joined by ',')
        // as a query parameter when there are scopes.
        let mut url = format!(
            "{}/computeMetadata/v1/instance/service-accounts/default/token",
            metadata_server_url()
        );
        if !self.scopes.is_empty() {
            url.push_str("?scopes=");
            url.push_str(&escape_uri_query(&self.scopes.join(",")));
        }
        let url = JavaUri::create(&url).map_err(|e| io_exception(e.to_string()))?;
        // getMetadataResponse: Metadata-Flavor: Google; no exception for an error status.
        let (head, content) = match http_request(
            "GET",
            &url,
            &[(METADATA_FLAVOR.to_string(), "Google".to_string())],
            None,
            DEFAULT_TIMEOUT,
        ) {
            Ok(response) => response,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // UnknownHostException
                return Err(io_exception(
                    "ComputeEngineCredentials cannot find the metadata server. This is likely because code is not running on Google Compute Engine.",
                ));
            }
            Err(e) => return Err(e),
        };
        if head.code == 503 {
            // GoogleAuthException.createWithTokenEndpointResponseException(new
            // HttpResponseException(response)): its message is the cause's toString().
            // Java: com/google/auth/oauth2/ComputeEngineCredentials.java:357 ComputeEngineCredentials.refreshAccessToken (google-auth-library 1.24.1)
            return Err(
                GoogleAuthException::create_with_token_endpoint_response_exception(
                    head.code,
                    format!(
                        "com.google.api.client.http.HttpResponseException: {}",
                        http_response_exception_message(&head, &content, "GET", &url)
                    ),
                )
                .into(),
            );
        }
        if head.code == 404 {
            return Err(io_exception(format!(
                "Error code {} trying to get security access token from Compute Engine metadata for the default service account. This may be because the virtual machine instance does not have permission scopes specified. It is possible to skip checking for Compute Engine metadata by specifying the environment  variable NO_GCE_CHECK=true.",
                head.code
            )));
        }
        if head.code != 200 {
            return Err(io_exception(format!(
                "Unexpected Error code {} trying to get security access token from Compute Engine metadata for the default service account: {}",
                head.code,
                String::from_utf8_lossy(&content)
            )));
        }
        if content.is_empty() {
            // Mainly for testing
            return Err(io_exception(
                "Empty content from metadata token server request.",
            ));
        }
        parse_token_response(&content)
    }
}

/// `new PluggableAuthCredentialSource(credentialSourceMap)`.
// Java: com/google/auth/oauth2/PluggableAuthCredentialSource.java PluggableAuthCredentialSource.<init>
fn pluggable_auth_credential_source(
    map: &serde_json::Map<String, serde_json::Value>,
) -> io::Result<PluggableAuthCredentialSource> {
    if !map.contains_key("executable") {
        return Err(illegal_argument(
            "Invalid credential source for PluggableAuth credentials.",
        ));
    }
    let Some(executable) = cast_map(map, "executable")? else {
        unreachable!("the key is in the map")
    };
    if !executable.contains_key("command") {
        return Err(illegal_argument(
            "The PluggableAuthCredentialSource is missing the required 'command' field.",
        ));
    }
    let timeout_ms = match executable.get("timeout_millis") {
        None => 30 * 1000,
        // A JSON number is a BigDecimal: intValue().
        Some(serde_json::Value::Number(n)) => match n.as_i64() {
            Some(i) => i as i32,
            None => (n.as_f64().unwrap_or(0.0).trunc() as i64) as i32,
        },
        // Integer.parseInt((String) timeout)
        Some(serde_json::Value::String(s)) => s.parse::<i32>().map_err(|_| {
            google_json::runtime_exception(
                google_json::NUMBER_FORMAT_EXCEPTION,
                format!("For input string: \"{s}\""),
            )
        })?,
        Some(other) => {
            return Err(google_json::runtime_exception(
                google_json::CLASS_CAST_EXCEPTION,
                google_json::class_cast_message(other, "java.lang.String"),
            ));
        }
    };
    if !(5 * 1000..=120 * 1000).contains(&timeout_ms) {
        return Err(illegal_argument(
            "The executable timeout must be between 5000 and 120000 milliseconds.",
        ));
    }
    Ok(PluggableAuthCredentialSource {
        command: cast_string(&executable, "command")?,
        timeout_ms,
        output_file: cast_string(&executable, "output_file")?,
    })
}

/// `PluggableAuthException(errorCode, errorDescription)`: an `IOException` whose message is
/// "Error code <code>: <description>".
// Java: com/google/auth/oauth2/PluggableAuthException.java PluggableAuthException.getMessage
fn pluggable_auth_exception(code: &str, description: &str) -> io::Error {
    io::Error::other(PluggableAuthException {
        message: format!("Error code {code}: {description}"),
    })
}

#[derive(Debug)]
struct PluggableAuthException {
    message: String,
}

impl std::fmt::Display for PluggableAuthException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PluggableAuthException {}

fn is_pluggable_auth_exception(e: &io::Error) -> bool {
    e.get_ref()
        .is_some_and(|inner| inner.downcast_ref::<PluggableAuthException>().is_some())
}

/// `ExecutableResponse`: what the executable (or the output file) said.
// Java: com/google/auth/oauth2/ExecutableResponse.java ExecutableResponse
struct ExecutableResponse {
    version: i32,
    success: bool,
    expiration_time: Option<i64>,
    subject_token: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
}

impl ExecutableResponse {
    // Java: com/google/auth/oauth2/ExecutableResponse.java ExecutableResponse.<init>
    fn new(json: &serde_json::Map<String, serde_json::Value>) -> io::Result<ExecutableResponse> {
        use serde_json::Value;
        let invalid = |description: &str| {
            pluggable_auth_exception("INVALID_EXECUTABLE_RESPONSE", description)
        };
        if !json.contains_key("version") {
            return Err(invalid(
                "The executable response is missing the `version` field.",
            ));
        }
        if !json.contains_key("success") {
            return Err(invalid(
                "The executable response is missing the `success` field.",
            ));
        }
        let cce = |value: &Value, target: &str| {
            google_json::runtime_exception(
                google_json::CLASS_CAST_EXCEPTION,
                google_json::class_cast_message(value, target),
            )
        };
        let nfe = |s: &str| {
            google_json::runtime_exception(
                google_json::NUMBER_FORMAT_EXCEPTION,
                format!("For input string: \"{s}\""),
            )
        };
        // parseIntField: a String (Integer.parseInt), a BigDecimal (intValue), else (int).
        let version = match &json["version"] {
            Value::String(s) => s.parse::<i32>().map_err(|_| nfe(s))?,
            Value::Number(n) => match n.as_i64() {
                Some(i) => i as i32,
                None => (n.as_f64().unwrap_or(0.0).trunc() as i64) as i32,
            },
            other => return Err(cce(other, "java.lang.Integer")),
        };
        // (boolean) json.get("success")
        let success = match &json["success"] {
            Value::Bool(b) => *b,
            other => return Err(cce(other, "java.lang.Boolean")),
        };
        let mut response = ExecutableResponse {
            version,
            success,
            expiration_time: None,
            subject_token: None,
            error_code: None,
            error_message: None,
        };
        if success {
            if !json.contains_key("token_type") {
                return Err(invalid(
                    "The executable response is missing the `token_type` field.",
                ));
            }
            let token_type = cast_string(json, "token_type")?;
            if let Some(value) = json.get("expiration_time") {
                // parseLongField
                response.expiration_time = Some(match value {
                    Value::String(s) => s.parse::<i64>().map_err(|_| nfe(s))?,
                    Value::Number(n) => match n.as_i64() {
                        Some(i) => i,
                        None => n.as_f64().unwrap_or(0.0).trunc() as i64,
                    },
                    other => return Err(cce(other, "java.lang.Long")),
                });
            }
            let subject_token =
                if token_type.as_deref() == Some("urn:ietf:params:oauth:token-type:saml2") {
                    cast_string(json, "saml_response")?
                } else {
                    cast_string(json, "id_token")?
                };
            if subject_token.as_deref().is_none_or(str::is_empty) {
                return Err(invalid(
                    "The executable response does not contain a valid token.",
                ));
            }
            response.subject_token = subject_token;
        } else {
            response.error_code = cast_string(json, "code")?;
            response.error_message = cast_string(json, "message")?;
            if response.error_code.as_deref().is_none_or(str::is_empty)
                || response.error_message.as_deref().is_none_or(str::is_empty)
            {
                return Err(invalid(
                    "The executable response must contain `error` and `message` fields when unsuccessful.",
                ));
            }
        }
        Ok(response)
    }

    /// `isExpired()`: an expiration time not after now (in seconds).
    fn is_expired(&self) -> bool {
        self.expiration_time
            .is_some_and(|t| t <= current_time_millis().div_euclid(1000))
    }
}

/// `ExecutableResponse` of a JSON text (`JSON_FACTORY.createJsonParser(...)
/// .parseAndClose(GenericJson.class)`), with what fails told apart: the reader's
/// `MalformedJsonException`, the parser's runtime exceptions, and the response's own errors.
fn executable_response_of(content: &[u8]) -> Result<ExecutableResponse, (io::Error, String)> {
    match google_json::parse_generic_json(content) {
        Ok(entries) => {
            let json: serde_json::Map<String, serde_json::Value> = entries
                .iter()
                .map(|(k, v)| (k.clone(), v.to_serde()))
                .collect();
            ExecutableResponse::new(&json).map_err(|e| {
                let to_string = java_throwable_to_string(&e);
                (e, to_string)
            })
        }
        Err(google_json::ParseError::Io(message)) => {
            let to_string = format!("com.google.gson.stream.MalformedJsonException: {message}");
            Err((io_exception(message), to_string))
        }
        Err(other) => {
            let e = other.into_io_error();
            let to_string = java_throwable_to_string(&e);
            Err((e, to_string))
        }
    }
}

/// `Throwable.toString()` of an error this file made: its class and message.
fn java_throwable_to_string(e: &io::Error) -> String {
    if let Some(runtime) = google_json::as_runtime_exception(e) {
        return runtime.to_java_string();
    }
    if is_pluggable_auth_exception(e) {
        return format!("com.google.auth.oauth2.PluggableAuthException: {e}");
    }
    format!("java.io.IOException: {e}")
}

/// `PluggableAuthCredentials.retrieveSubjectToken()` and
/// `PluggableAuthHandler.retrieveTokenFromExecutable(options)`: allowed only with
/// `GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES=1`; a valid response of the output file, else the
/// executable's (run with the `GOOGLE_EXTERNAL_ACCOUNT_*` variables, stderr into stdout, within
/// its timeout); then the checks of the response.
// Java: com/google/auth/oauth2/PluggableAuthCredentials.java PluggableAuthCredentials.retrieveSubjectToken
// Java: com/google/auth/oauth2/PluggableAuthHandler.java PluggableAuthHandler.retrieveTokenFromExecutable
fn retrieve_executable_subject_token(
    source: &PluggableAuthCredentialSource,
    account: &ExternalAccount,
    getenv: &dyn Fn(&str) -> Option<String>,
) -> io::Result<String> {
    let output_file = source.output_file.as_deref().filter(|f| !f.is_empty());
    let mut environment: Vec<(String, String)> = vec![
        (
            "GOOGLE_EXTERNAL_ACCOUNT_AUDIENCE".to_string(),
            account.audience.clone(),
        ),
        (
            "GOOGLE_EXTERNAL_ACCOUNT_TOKEN_TYPE".to_string(),
            account.subject_token_type.clone(),
        ),
        (
            "GOOGLE_EXTERNAL_ACCOUNT_INTERACTIVE".to_string(),
            "0".to_string(),
        ),
    ];
    // getServiceAccountEmail(): the target principal of the impersonation URL.
    if let Some(email) = account
        .service_account_impersonation_url
        .as_deref()
        .filter(|u| !u.is_empty())
        .and_then(extract_target_principal)
    {
        environment.push((
            "GOOGLE_EXTERNAL_ACCOUNT_IMPERSONATED_EMAIL".to_string(),
            email,
        ));
    }
    if let Some(file) = output_file {
        environment.push((
            "GOOGLE_EXTERNAL_ACCOUNT_OUTPUT_FILE".to_string(),
            file.to_string(),
        ));
    }
    if getenv("GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").as_deref() != Some("1") {
        return Err(pluggable_auth_exception(
            "PLUGGABLE_AUTH_DISABLED",
            "Pluggable Auth executables need to be explicitly allowed to run by setting the GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES environment variable to 1.",
        ));
    }
    let response = match cached_executable_response(output_file)? {
        Some(response) => response,
        None => executable_response(source, &environment)?,
    };
    if output_file.is_some() && response.success && response.expiration_time.is_none() {
        return Err(pluggable_auth_exception(
            "INVALID_EXECUTABLE_RESPONSE",
            "The executable response must contain the `expiration_time` field for successful responses when an output_file has been specified in the configuration.",
        ));
    }
    // EXECUTABLE_SUPPORTED_MAX_VERSION
    if response.version > 1 {
        return Err(pluggable_auth_exception(
            "UNSUPPORTED_VERSION",
            "The version of the executable response is not supported. The maximum version currently supported is 1.",
        ));
    }
    if !response.success {
        return Err(pluggable_auth_exception(
            response.error_code.as_deref().unwrap_or(""),
            response.error_message.as_deref().unwrap_or(""),
        ));
    }
    if response.is_expired() {
        return Err(pluggable_auth_exception(
            "INVALID_RESPONSE",
            "The executable response is expired.",
        ));
    }
    Ok(response.subject_token.unwrap_or_default())
}

/// `getCachedExecutableResponse(options)`: the output file's response when the file has content
/// and the response is valid (successful, not expired); any failure is `INVALID_OUTPUT_FILE`
/// with the failure's `toString()`.
// Java: com/google/auth/oauth2/PluggableAuthHandler.java PluggableAuthHandler.getCachedExecutableResponse
fn cached_executable_response(output_file: Option<&str>) -> io::Result<Option<ExecutableResponse>> {
    let Some(path) = output_file else {
        return Ok(None);
    };
    let invalid = |to_string: String| {
        pluggable_auth_exception(
            "INVALID_OUTPUT_FILE",
            &format!(
                "The output_file specified contains an invalid or malformed response.{to_string}"
            ),
        )
    };
    let metadata = std::fs::metadata(path);
    // outputFile.isFile() && outputFile.length() > 0
    if !metadata.as_ref().is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Ok(None);
    }
    let content = std::fs::read(path).map_err(|e| {
        invalid(format!(
            "java.io.FileNotFoundException: {path} ({})",
            java_message(&e)
        ))
    })?;
    let response = executable_response_of(&content).map_err(|(_, to_string)| invalid(to_string))?;
    // isValid()
    if response.success && !response.is_expired() {
        Ok(Some(response))
    } else {
        Ok(None)
    }
}

/// `getExecutableResponse(options)`: runs the command (split on single spaces), with the
/// variables added to the server's environment and stderr into stdout; the output's lines are
/// joined with `\n` and trimmed. A command that cannot start is the `IOException` of
/// `ProcessBuilder.start`; a timeout, an exit code other than 0 and an output that is not JSON
/// are `PluggableAuthException`s, and so is an interrupt of the wait; the process is destroyed
/// (SIGTERM) after it, without waiting for it.
// Java: com/google/auth/oauth2/PluggableAuthHandler.java:182 PluggableAuthHandler.getExecutableResponse
// (google-auth-library 1.24.1)
fn executable_response(
    source: &PluggableAuthCredentialSource,
    environment: &[(String, String)],
) -> io::Result<ExecutableResponse> {
    use blaze_util::concurrent::future_task::{FutureGetError, FutureTask};
    let command = source.command.clone().unwrap_or_default();
    // Splitter.on(" ").splitToList(command): empty pieces are kept.
    let components: Vec<String> = command.split(' ').map(str::to_string).collect();
    // PluggableAuthHandler.java:186-193: a ProcessBuilder over the components, its environment()
    // with the variables put in, redirectErrorStream(true). The input stays ProcessBuilder's
    // default pipe, which the library never writes or closes: it stays open while the process
    // runs.
    let mut process_builder =
        blaze_shell::java_process::JavaProcessBuilder::with_process_environment();
    process_builder.command(components);
    for (key, value) in environment {
        process_builder.environment_put(key, value);
    }
    process_builder.redirect_error_stream(true);
    // PluggableAuthHandler.java:196: processBuilder.start(), before the try, so its IOException
    // goes up as it is.
    let process = process_builder.start()?;
    let mut input = process
        .get_input_stream()
        .expect("the output of a process started with a pipe");
    // PluggableAuthHandler.java:199-216: the output is read on a single-thread executor while
    // the process runs; `submit` gives the task's future (a FutureTask).
    let output = FutureTask::new(Box::new(move || -> Result<String, Arc<io::Error>> {
        // BufferedReader.readLine (lines end at \n, \r or \r\n), each followed by
        // System.lineSeparator(), then trim()
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes).map_err(Arc::new)?;
        let decoded = String::from_utf8_lossy(&bytes).into_owned();
        let mut text = String::new();
        let mut rest = decoded.as_str();
        while !rest.is_empty() {
            let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
            text.push_str(&rest[..end]);
            text.push('\n');
            rest = &rest[end..];
            if rest.starts_with("\r\n") {
                rest = &rest[2..];
            } else if !rest.is_empty() {
                rest = &rest[1..];
            }
        }
        Ok(text.trim_matches(|c: char| c <= ' ').to_string())
    }));
    let runner = Arc::clone(&output);
    std::thread::spawn(move || runner.run());
    // `catch (InterruptedException | ExecutionException e)`: destroy, then INTERRUPTED with the
    // exception's toString() (records ~/.cache/blaze/work/remote-9/jdk-process-wait/record.txt,
    // sha256 4062b5b08afec65d2d5781cff24ce5997c58fae169111a56c6868825a329ff50: the `procwait`
    // lines for waitFor's InterruptedException, the `execexc` lines for the ExecutionException;
    // the library's text: scripts/remote/pluggable-auth-probe case `interrupt`, record
    // ~/.cache/blaze/work/remote-9/pluggable-auth-probe/record.txt, sha256
    // c1535ec85c433468d89cad7e99b1e291a971f4f808d44bc3f53e88a06e4c168a, line 1; that no child
    // process is left once INTERRUPTED is thrown: case `afterint`, record
    // ~/.cache/blaze/work/remote-9/pluggable-auth-probe-afterint/record.txt, sha256
    // f1e14977bc7bf2d369ecf1a420d934d2fa70442eb8a9c476553906ae77a97af8, line 1).
    let interrupted = |process: &blaze_shell::java_process::JavaProcess, e: &str| {
        process.destroy();
        pluggable_auth_exception(
            "INTERRUPTED",
            &format!("The execution was interrupted: {e}."),
        )
    };
    // PluggableAuthHandler.java:219: process.waitFor(options.getExecutableTimeoutMs(),
    // TimeUnit.MILLISECONDS).
    let finished = match process.wait_for_millis(i64::from(source.timeout_ms)) {
        Ok(finished) => finished,
        Err(e) => return Err(interrupted(&process, &e.to_string())),
    };
    // The PluggableAuthExceptions below are IOExceptions: the catch destroys the process and
    // rethrows them. TIMEOUT_EXCEEDED's text: scripts/remote/pluggable-auth-probe case `timeout`,
    // record ~/.cache/blaze/work/remote-9/pluggable-auth-probe-timeout/record.txt, sha256
    // 0f7ebe7af885633e4e41bfb91896c133293f77615aa3e35ec3b777a40929d90f, line 1.
    if !finished {
        process.destroy();
        return Err(pluggable_auth_exception(
            "TIMEOUT_EXCEEDED",
            "The executable failed to finish within the timeout specified.",
        ));
    }
    let exit_code = process.exit_value();
    if exit_code != 0 {
        process.destroy();
        return Err(pluggable_auth_exception(
            "EXIT_CODE",
            &format!("The executable failed with exit code {exit_code}."),
        ));
    }
    // PluggableAuthHandler.java:231: future.get(). An interrupt of the waiting thread ends the
    // wait (the flag cleared) even while a child of the executable keeps the output open, and
    // the reader's IOException is the cause of an ExecutionException; the catch at :252-258
    // takes both.
    let executable_output = match output.get() {
        Ok(Ok(text)) => text,
        Ok(Err(e)) => {
            return Err(interrupted(
                &process,
                &format!(
                    "java.util.concurrent.ExecutionException: {}",
                    crate::common::errors::java_to_string(&e)
                ),
            ));
        }
        Err(FutureGetError::Interrupted(e)) => return Err(interrupted(&process, &e.to_string())),
        Err(FutureGetError::Execution(_)) => {
            panic!("the reader of the executable's output panicked")
        }
        Err(FutureGetError::Cancellation) => unreachable!("nothing cancels the reader's future"),
    };
    let response = match executable_response_of(executable_output.as_bytes()) {
        Ok(response) => response,
        // A PluggableAuthException of ExecutableResponse goes up as it is; another
        // IOException is INVALID_RESPONSE; a runtime exception goes up (and leaves the process
        // as it is).
        Err((e, _)) if google_json::is_runtime_exception(&e) => return Err(e),
        Err((e, _)) if is_pluggable_auth_exception(&e) => {
            process.destroy();
            return Err(e);
        }
        Err(_) => {
            process.destroy();
            return Err(pluggable_auth_exception(
                "INVALID_RESPONSE",
                &format!("The executable returned an invalid response: {executable_output}."),
            ));
        }
    };
    // PluggableAuthHandler.java:260: process.destroy() after success.
    process.destroy();
    Ok(response)
}

/// `new AwsCredentialSource(credentialSourceMap)`.
// Java: com/google/auth/oauth2/AwsCredentialSource.java AwsCredentialSource.<init>
fn aws_credential_source(
    map: &serde_json::Map<String, serde_json::Value>,
) -> io::Result<AwsCredentialSource> {
    if !map.contains_key("regional_cred_verification_url") {
        return Err(illegal_argument(
            "A regional_cred_verification_url representing the GetCallerIdentity action URL must be specified.",
        ));
    }
    let environment_id = cast_string(map, "environment_id")?.unwrap_or_default();
    // Pattern.compile("(aws)([\\d]+)").matcher(environmentId).matches()
    let Some(version) = environment_id
        .strip_prefix("aws")
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()))
    else {
        return Err(illegal_argument("Invalid AWS environment ID."));
    };
    // Integer.parseInt(matcher.group(2)): a NumberFormatException (an IllegalArgumentException)
    // beyond an int.
    let version: i32 = version.parse().map_err(|_| {
        google_json::runtime_exception(
            google_json::NUMBER_FORMAT_EXCEPTION,
            format!("For input string: \"{version}\""),
        )
    })?;
    if version != 1 {
        return Err(illegal_argument(format!(
            "AWS version {version} is not supported in the current build."
        )));
    }
    let region_url = cast_string(map, "region_url")?;
    let url = cast_string(map, "url")?;
    let regional_credential_verification_url = cast_string(map, "regional_cred_verification_url")?;
    let imdsv2_session_token_url = if map.contains_key("imdsv2_session_token_url") {
        cast_string(map, "imdsv2_session_token_url")?
    } else {
        None
    };
    Ok(AwsCredentialSource {
        region_url,
        url,
        regional_credential_verification_url,
        imdsv2_session_token_url,
    })
}

/// The process's environment variable `name` (`SystemEnvironmentProvider.getEnv`), `None` when
/// unset; the AWS functions take the lookup as Java takes an `EnvironmentProvider`.
fn getenv(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// `AwsCredentials.retrieveSubjectToken()`: the region and the security credentials
/// (`InternalAwsSecurityCredentialsSupplier`: the environment, else the metadata server), a
/// SigV4 signature of `POST <regional_cred_verification_url>` with the header
/// `x-goog-cloud-target-resource: <audience>`, written as the JSON token STS expects and
/// URL-encoded. `x_amz_date` stands for the clock (tests give the oracle's).
// Java: com/google/auth/oauth2/AwsCredentials.java AwsCredentials.retrieveSubjectToken
fn retrieve_aws_subject_token(
    source: &AwsCredentialSource,
    audience: &str,
    x_amz_date: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> io::Result<String> {
    let region = aws_region(source, env)?;
    let (access_key_id, secret_access_key, session_token) = aws_security_credentials(source, env)?;
    let Some(verification_url) = &source.regional_credential_verification_url else {
        unreachable!("AwsCredentialSource requires regional_cred_verification_url")
    };
    let url = verification_url.replace("{region}", &region);
    let x_amz_date = match x_amz_date {
        Some(date) => date.to_string(),
        None => aws_x_amz_date(current_time_millis()),
    };
    let signature = aws_sign(
        access_key_id.as_deref(),
        secret_access_key.as_deref(),
        session_token.as_deref(),
        &url,
        &region,
        audience,
        &x_amz_date,
    )?;
    Ok(aws_subject_token(&signature, &url, audience))
}

/// `AwsDates.generateXAmzDate()`: `yyyyMMdd'T'HHmmss'Z'` in UTC.
// Java: com/google/auth/oauth2/AwsDates.java AwsDates.generateXAmzDate
fn aws_x_amz_date(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    // civil_from_days (proleptic Gregorian)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        second_of_day / 3600,
        second_of_day % 3600 / 60,
        second_of_day % 60
    )
}

/// `InternalAwsSecurityCredentialsSupplier.getRegion`: `AWS_REGION`, else
/// `AWS_DEFAULT_REGION`, else the metadata server's zone without its last character.
// Java: com/google/auth/oauth2/InternalAwsSecurityCredentialsSupplier.java InternalAwsSecurityCredentialsSupplier.getRegion
fn aws_region(
    source: &AwsCredentialSource,
    getenv: &dyn Fn(&str) -> Option<String>,
) -> io::Result<String> {
    let non_blank = |name: &str| getenv(name).filter(|v| !v.trim().is_empty());
    // canRetrieveRegionFromEnvironment()
    if non_blank("AWS_REGION").is_some() || non_blank("AWS_DEFAULT_REGION").is_some() {
        if let Some(region) = non_blank("AWS_REGION") {
            return Ok(region);
        }
        return Ok(getenv("AWS_DEFAULT_REGION").unwrap_or_default());
    }
    let headers = aws_metadata_request_headers(source)?;
    let Some(region_url) = source.region_url.as_deref().filter(|u| !u.is_empty()) else {
        return Err(io_exception(
            "Unable to determine the AWS region. The credential source does not contain the region URL.",
        ));
    };
    let region = aws_retrieve_resource(region_url, "region", "GET", &headers)?;
    // region.substring(0, region.length() - 1)
    let units: Vec<u16> = region.encode_utf16().collect();
    if units.is_empty() {
        return Err(google_json::runtime_exception(
            google_json::STRING_INDEX_OUT_OF_BOUNDS_EXCEPTION,
            "begin 0, end -1, length 0",
        ));
    }
    Ok(String::from_utf16_lossy(&units[..units.len() - 1]))
}

/// `InternalAwsSecurityCredentialsSupplier.getCredentials`: `AWS_ACCESS_KEY_ID`,
/// `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`, else the role's credentials from the
/// metadata server (`AccessKeyId`, `SecretAccessKey`, `Token`).
// Java: com/google/auth/oauth2/InternalAwsSecurityCredentialsSupplier.java InternalAwsSecurityCredentialsSupplier.getCredentials
fn aws_security_credentials(
    source: &AwsCredentialSource,
    getenv: &dyn Fn(&str) -> Option<String>,
) -> io::Result<(Option<String>, Option<String>, Option<String>)> {
    let non_blank = |name: &str| getenv(name).filter(|v| !v.trim().is_empty());
    // canRetrieveSecurityCredentialsFromEnvironment()
    if non_blank("AWS_ACCESS_KEY_ID").is_some() && non_blank("AWS_SECRET_ACCESS_KEY").is_some() {
        return Ok((
            getenv("AWS_ACCESS_KEY_ID"),
            getenv("AWS_SECRET_ACCESS_KEY"),
            getenv("AWS_SESSION_TOKEN"),
        ));
    }
    let headers = aws_metadata_request_headers(source)?;
    let Some(url) = source.url.as_deref().filter(|u| !u.is_empty()) else {
        return Err(io_exception(
            "Unable to determine the AWS IAM role name. The credential source does not contain the url field.",
        ));
    };
    let role_name = aws_retrieve_resource(url, "IAM role", "GET", &headers)?;
    let credentials = aws_retrieve_resource(
        &format!("{url}/{role_name}"),
        "credentials",
        "GET",
        &headers,
    )?;
    // JSON_FACTORY.createJsonParser(awsCredentials).parseAndClose(GenericJson.class)
    let json = parse_library_json(credentials.as_bytes())?;
    Ok((
        cast_string(&json, "AccessKeyId")?,
        cast_string(&json, "SecretAccessKey")?,
        cast_string(&json, "Token")?,
    ))
}

/// `createMetadataRequestHeaders`: with an IMDSv2 session token URL, the token PUT there (with
/// `x-aws-ec2-metadata-token-ttl-seconds: 300`) as `x-aws-ec2-metadata-token`.
// Java: com/google/auth/oauth2/InternalAwsSecurityCredentialsSupplier.java InternalAwsSecurityCredentialsSupplier.createMetadataRequestHeaders
fn aws_metadata_request_headers(source: &AwsCredentialSource) -> io::Result<Vec<(String, String)>> {
    let Some(token_url) = &source.imdsv2_session_token_url else {
        return Ok(Vec::new());
    };
    let token = aws_retrieve_resource(
        token_url,
        "Session Token",
        "PUT",
        &[(
            "x-aws-ec2-metadata-token-ttl-seconds".to_string(),
            "300".to_string(),
        )],
    )?;
    Ok(vec![("x-aws-ec2-metadata-token".to_string(), token)])
}

/// `retrieveResource(url, resourceName, method, headers, null)`: the response as a string; any
/// `IOException` (an error status included) is "Failed to retrieve AWS <resource>.".
// Java: com/google/auth/oauth2/InternalAwsSecurityCredentialsSupplier.java InternalAwsSecurityCredentialsSupplier.retrieveResource
fn aws_retrieve_resource(
    url: &str,
    resource_name: &str,
    method: &str,
    headers: &[(String, String)],
) -> io::Result<String> {
    let failed = || io_exception(format!("Failed to retrieve AWS {resource_name}."));
    let url = JavaUri::create(url).map_err(|_| failed())?;
    // requestHeaders.set(name, value): names HttpHeaders does not declare go lower case.
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.to_lowercase(), value.clone()))
        .collect();
    // No content (the IMDSv2 PUT too): no body and no Content-Length, as the oracle sends it
    // (`scripts/remote/gauth-probe` case `external-aws-imds`).
    let (head, content) =
        http_request(method, &url, &headers, None, DEFAULT_TIMEOUT).map_err(|_| failed())?;
    if !(200..300).contains(&head.code) {
        return Err(failed());
    }
    // response.parseAsString()
    // PORT: the body is read as UTF-8 (lossy); Java decodes with the content type's charset,
    // ISO-8859-1 when it names none.
    Ok(String::from_utf8_lossy(&content).into_owned())
}

/// What `AwsRequestSigner.sign()` gives: the canonical headers (in the order of their
/// `HashMap`) and the `Authorization` header.
struct AwsRequestSignature {
    canonical_headers: Vec<(String, String)>,
    authorization_header: String,
}

/// `AwsRequestSigner.newBuilder(credentials, "POST", url, region).setAdditionalHeaders(
/// {x-goog-cloud-target-resource: audience}).build().sign()`: AWS Signature Version 4 of the
/// request with an empty payload.
// Java: com/google/auth/oauth2/AwsRequestSigner.java AwsRequestSigner.sign
fn aws_sign(
    access_key_id: Option<&str>,
    secret_access_key: Option<&str>,
    session_token: Option<&str>,
    url: &str,
    region: &str,
    audience: &str,
    x_amz_date: &str,
) -> io::Result<AwsRequestSignature> {
    use ring::{digest, hmac};
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    // URI.create(url).normalize()
    let uri = JavaUri::create(url).map_err(|e| illegal_argument(e.to_string()))?;
    // normalize(): an opaque URI or an empty path is kept; the path otherwise normalized.
    let raw_path = match uri.get_raw_path() {
        Some(path) if !uri.is_opaque() && !path.is_empty() => java_uri_normalize_path(path),
        other => other.unwrap_or("").to_string(),
    };
    let host = uri.get_host().unwrap_or("").to_string();
    // getCanonicalHeaders: a HashMap (host, x-amz-date, x-amz-security-token, the additional
    // headers lower case), iterated in its order.
    let mut map = blaze_util::java_hash_map::JavaHashMap::new();
    let mut values: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut put = |key: &str, value: &str| {
        map.put(key.to_string(), String::new());
        values.insert(key.to_string(), value.to_string());
    };
    put("host", &host);
    put("x-amz-date", x_amz_date);
    if let Some(token) = session_token.filter(|t| !t.is_empty()) {
        put("x-amz-security-token", token);
    }
    put("x-goog-cloud-target-resource", audience);
    // AwsRequestSignature.Builder.setCanonicalHeaders and getCanonicalHeaders each copy the
    // map (`new HashMap<>(map)`), which sizes the table for its entries: the order the subject
    // token lists them in is the second copy's.
    let copied = blaze_util::java_hash_map::JavaHashMap::from_entries(&map.into_entries());
    let copied = blaze_util::java_hash_map::JavaHashMap::from_entries(&copied.into_entries());
    let canonical_headers: Vec<(String, String)> = copied
        .into_entries()
        .into_iter()
        .map(|(key, _)| {
            let value = values[&key].clone();
            (key, value)
        })
        .collect();
    let mut sorted_header_names: Vec<String> = canonical_headers
        .iter()
        .map(|(k, _)| k.to_lowercase())
        .collect();
    sorted_header_names.sort();
    // createCanonicalRequestHash
    let mut canonical_request = String::from("POST\n");
    canonical_request.push_str(if raw_path.is_empty() { "/" } else { &raw_path });
    canonical_request.push('\n');
    canonical_request.push_str(uri.get_raw_query().unwrap_or(""));
    canonical_request.push('\n');
    for name in &sorted_header_names {
        let value = canonical_headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or("null");
        canonical_request.push_str(&format!("{name}:{value}\n"));
    }
    canonical_request.push('\n');
    canonical_request.push_str(&sorted_header_names.join(";"));
    canonical_request.push('\n');
    canonical_request.push_str(&hex(digest::digest(&digest::SHA256, b"").as_ref()));
    let canonical_request_hash =
        hex(digest::digest(&digest::SHA256, canonical_request.as_bytes()).as_ref());
    // The service is the host's first label.
    let service_name = host.split('.').next().unwrap_or("");
    let formatted_date = &x_amz_date[..8.min(x_amz_date.len())];
    let credential_scope = format!("{formatted_date}/{region}/{service_name}/aws4_request");
    let string_to_sign =
        format!("AWS4-HMAC-SHA256\n{x_amz_date}\n{credential_scope}\n{canonical_request_hash}");
    // calculateAwsV4Signature
    // PORT: a null secret (no AWS_SECRET_ACCESS_KEY and none from the metadata server) is a
    // NullPointerException in Java; "null" is concatenated here as Java's "AWS4" + null would.
    let sign = |key: &[u8], value: &[u8]| -> Vec<u8> {
        hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), value)
            .as_ref()
            .to_vec()
    };
    let secret = format!("AWS4{}", secret_access_key.unwrap_or("null"));
    let k_date = sign(secret.as_bytes(), formatted_date.as_bytes());
    let k_region = sign(&k_date, region.as_bytes());
    let k_service = sign(&k_region, service_name.as_bytes());
    let k_signing = sign(&k_service, b"aws4_request");
    let signature = hex(&sign(&k_signing, string_to_sign.as_bytes()));
    let authorization_header = format!(
        "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={}, Signature={signature}",
        access_key_id.unwrap_or("null"),
        sorted_header_names.join(";")
    );
    Ok(AwsRequestSignature {
        canonical_headers,
        authorization_header,
    })
}

/// `AwsCredentials.buildSubjectToken(signature)`: `{"headers":[{"key":...,"value":...},...],
/// "method":"POST","url":...}` (the canonical headers in their order, then `Authorization` and
/// `x-goog-cloud-target-resource`), written by Gson and `URLEncoder.encode(..., "UTF-8")`.
// Java: com/google/auth/oauth2/AwsCredentials.java AwsCredentials.buildSubjectToken
fn aws_subject_token(signature: &AwsRequestSignature, url: &str, audience: &str) -> String {
    let mut headers: Vec<(String, String)> = signature.canonical_headers.clone();
    headers.push((
        "Authorization".to_string(),
        signature.authorization_header.clone(),
    ));
    headers.push((
        "x-goog-cloud-target-resource".to_string(),
        audience.to_string(),
    ));
    let header_list = headers
        .iter()
        .map(|(k, v)| {
            format!(
                "{{\"key\":{},\"value\":{}}}",
                gson_string(k),
                gson_string(v)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let token = format!(
        "{{\"headers\":[{header_list}],\"method\":\"POST\",\"url\":{}}}",
        gson_string(url)
    );
    url_encoder_encode(&token)
}

/// A string as Gson's `JsonWriter` writes it (not HTML-safe): `"` and `\` escaped, the control
/// characters as `\t \b \n \r \f` or `\u00XX`, U+2028 and U+2029 as `\u2028` / `\u2029`.
// Java: com/google/gson/stream/JsonWriter.java JsonWriter.string
fn gson_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `java.net.URI.normalize(String)`: a path without empty segments (`//`), without `.`
/// segments and without `..` segments that follow a segment other than `..`; a trailing slash
/// is kept; a relative result whose first segment holds a `:` gets a leading `.` segment.
// Java: java/net/URI.java:2568 URI.normalize
// Java: java/net/URI.java:2324 URI.needsNormalization
// Java: java/net/URI.java:2381 URI.split
// Java: java/net/URI.java:2430 URI.join
// Java: java/net/URI.java:2473 URI.removeDots
// Java: java/net/URI.java:2530 URI.maybeAddLeadingDot
fn java_uri_normalize_path(ps: &str) -> String {
    let chars: Vec<char> = ps.chars().collect();
    // needsNormalization
    let ns = {
        let mut normal = true;
        let mut ns = 0usize;
        let end = chars.len() as isize - 1;
        let mut p: isize = 0;
        while p <= end && chars[p as usize] == '/' {
            p += 1;
        }
        if p > 1 {
            normal = false;
        }
        while p <= end {
            let at = |i: isize| chars[i as usize];
            if at(p) == '.'
                && (p == end
                    || at(p + 1) == '/'
                    || (at(p + 1) == '.' && (p + 1 == end || at(p + 2) == '/')))
            {
                normal = false;
            }
            ns += 1;
            while p <= end {
                let c = at(p);
                p += 1;
                if c != '/' {
                    continue;
                }
                while p <= end && at(p) == '/' {
                    normal = false;
                    p += 1;
                }
                break;
            }
        }
        if normal {
            return ps.to_string();
        }
        ns
    };
    let mut path = chars;
    let end = path.len() as isize - 1;
    // split
    let mut segs: Vec<isize> = vec![0; ns];
    {
        let mut p: isize = 0;
        let mut i = 0;
        while p <= end && path[p as usize] == '/' {
            path[p as usize] = '\0';
            p += 1;
        }
        while p <= end {
            segs[i] = p;
            i += 1;
            p += 1;
            while p <= end {
                let c = path[p as usize];
                p += 1;
                if c != '/' {
                    continue;
                }
                path[(p - 1) as usize] = '\0';
                while p <= end && path[p as usize] == '/' {
                    path[p as usize] = '\0';
                    p += 1;
                }
                break;
            }
        }
        assert_eq!(i, ns, "InternalError");
    }
    // removeDots
    {
        let at = |path: &[char], i: isize| path[i as usize];
        let mut i = 0usize;
        while i < ns {
            let mut dots = 0;
            loop {
                let p = segs[i];
                if at(&path, p) == '.' {
                    if p == end || at(&path, p + 1) == '\0' {
                        dots = 1;
                        break;
                    } else if at(&path, p + 1) == '.' && (p + 1 == end || at(&path, p + 2) == '\0')
                    {
                        dots = 2;
                        break;
                    }
                }
                i += 1;
                if i >= ns {
                    break;
                }
            }
            if i >= ns || dots == 0 {
                break;
            }
            if dots == 1 {
                segs[i] = -1;
            } else {
                let mut j = i as isize - 1;
                while j >= 0 && segs[j as usize] == -1 {
                    j -= 1;
                }
                if j >= 0 {
                    let q = segs[j as usize];
                    let is_dot_dot =
                        at(&path, q) == '.' && at(&path, q + 1) == '.' && at(&path, q + 2) == '\0';
                    if !is_dot_dot {
                        segs[i] = -1;
                        segs[j as usize] = -1;
                    }
                }
            }
            i += 1;
        }
    }
    // maybeAddLeadingDot
    if path[0] != '\0' {
        let mut f = 0;
        while f < ns && segs[f] < 0 {
            f += 1;
        }
        if f < ns && f != 0 {
            let mut p = segs[f] as usize;
            while p < path.len() && path[p] != ':' && path[p] != '\0' {
                p += 1;
            }
            if p < path.len() && path[p] != '\0' {
                path[0] = '.';
                path[1] = '\0';
                segs[0] = 0;
            }
        }
    }
    // join
    let mut p: isize = 0;
    if path[0] == '\0' {
        path[0] = '/';
        p = 1;
    }
    for &q0 in &segs {
        let mut q = q0;
        if q == -1 {
            continue;
        }
        if p == q {
            while p <= end && path[p as usize] != '\0' {
                p += 1;
            }
            if p <= end {
                path[p as usize] = '/';
                p += 1;
            }
        } else if p < q {
            while q <= end && path[q as usize] != '\0' {
                path[p as usize] = path[q as usize];
                p += 1;
                q += 1;
            }
            if q <= end {
                path[p as usize] = '/';
                p += 1;
            }
        } else {
            panic!("InternalError");
        }
    }
    path[..p as usize].iter().collect()
}

/// `URLEncoder.encode(s, "UTF-8")`: letters, digits and `.-*_` kept, a space as `+`, every
/// other byte of the UTF-8 encoding as `%XX`.
// Java: java/net/URLEncoder.java URLEncoder.encode
fn url_encoder_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `IdentityPoolCredentialSource(credentialSourceMap)`.
// Java: com/google/auth/oauth2/IdentityPoolCredentialSource.java IdentityPoolCredentialSource.<init>
///
/// `raw` is the credential source as the library's parser gave it, for the header values.
fn identity_pool_credential_source(
    map: &serde_json::Map<String, serde_json::Value>,
    raw: Option<&[(String, google_json::JavaJson)]>,
) -> io::Result<IdentityPoolCredentialSource> {
    if map.contains_key("file") && map.contains_key("url") {
        return Err(illegal_argument(
            "Only one credential source type can be set, either file or url.",
        ));
    }
    let is_file = map.contains_key("file");
    // (String) map.get("file") / map.get("url"): null when the value is not there
    let location = if is_file {
        cast_string(map, "file")?
    } else if map.contains_key("url") {
        cast_string(map, "url")?
    } else {
        return Err(illegal_argument(
            "Missing credential source file location or URL. At least one must be specified.",
        ));
    };
    let Some(location) = location else {
        unreachable!("the key is in the map")
    };
    // (Map<String, String>) map.get("headers"): an unchecked cast, so the values keep the types
    // the parser gave them; `if (headersMap != null && !headersMap.isEmpty())`, `headers = new
    // HashMap<>(); headers.putAll(headersMap)`.
    let mut headers = Vec::new();
    if cast_map(map, "headers")?.is_some_and(|h| !h.is_empty()) {
        let raw_headers = raw
            .and_then(|entries| entries.iter().rev().find(|(key, _)| key == "headers"))
            .map(|(_, value)| value);
        if let Some(google_json::JavaJson::Object(entries)) = raw_headers {
            use blaze_util::java_hash_map::{JavaHashTable, JavaStringKey};
            let mut hash_map: JavaHashTable<JavaStringKey, google_json::JavaJson> =
                JavaHashTable::new();
            hash_map.presize_for_put_all(entries.len());
            for (name, value) in entries {
                hash_map.put(JavaStringKey(name.clone()), value.clone());
            }
            headers = hash_map
                .iter()
                .map(|(name, value)| (name.0.clone(), value.clone()))
                .collect();
        }
    }
    let mut subject_token_field_name = None;
    if let Some(format) = cast_map(map, "format")?
        && format.contains_key("type")
    {
        let format_type = cast_string(&format, "type")?;
        match format_type.as_deref().map(str::to_lowercase).as_deref() {
            Some("json") => {
                if !format.contains_key("subject_token_field_name") {
                    return Err(illegal_argument(
                        "When specifying a JSON credential type, the subject_token_field_name must be set.",
                    ));
                }
                subject_token_field_name = cast_string(&format, "subject_token_field_name")?;
            }
            Some("text") => {}
            _ => {
                return Err(illegal_argument(format!(
                    "Invalid credential source format type: {}.",
                    format_type.as_deref().unwrap_or("null")
                )));
            }
        }
    }
    Ok(IdentityPoolCredentialSource {
        location: if is_file {
            SubjectTokenLocation::File(location)
        } else {
            SubjectTokenLocation::Url(location, headers)
        },
        subject_token_field_name,
    })
}

/// `ServiceAccountImpersonationOptions(map)`: the lifetime of the impersonated token (3600 s
/// unless `token_lifetime_seconds` is given, then 600 to 43200 s) and whether it was given.
// Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.ServiceAccountImpersonationOptions.<init>
fn service_account_impersonation_options(
    map: &serde_json::Map<String, serde_json::Value>,
) -> io::Result<(i32, bool)> {
    use serde_json::Value;
    let Some(value) = map.get("token_lifetime_seconds") else {
        return Ok((3600, false));
    };
    let unparseable = || {
        illegal_argument(
            "Value of \"token_lifetime_seconds\" field could not be parsed into an integer.",
        )
    };
    let lifetime = match value {
        // A JSON number is a BigDecimal: intValue() keeps the low 32 bits of the integer part.
        // PORT: a number outside i64 is read through f64 here.
        Value::Number(n) => match n.as_i64() {
            Some(i) => i as i32,
            None => (n.as_f64().unwrap_or(0.0).trunc() as i64) as i32,
        },
        Value::String(s) => s.parse::<i32>().map_err(|_| unparseable())?,
        // Integer.parseInt((String) value): the cast's ClassCastException is not caught.
        other => {
            return Err(google_json::runtime_exception(
                google_json::CLASS_CAST_EXCEPTION,
                google_json::class_cast_message(other, "java.lang.String"),
            ));
        }
    };
    if !(600..=43200).contains(&lifetime) {
        return Err(illegal_argument(
            "The \"token_lifetime_seconds\" field must be between 600 and 43200 seconds.",
        ));
    }
    Ok((lifetime, true))
}

/// `isWorkforcePoolConfiguration()`: the audience matches
/// `^//iam.googleapis.com/locations/.+/workforcePools/.+/providers/.+$` (`matches()`, so the
/// whole audience). Java's `.` matches anything but a line terminator (LF, CR, U+0085,
/// U+2028, U+2029), written out here for the regex crate.
// Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.isWorkforcePoolConfiguration
fn is_workforce_pool_configuration(audience: &str) -> bool {
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    PATTERN
        .get_or_init(|| {
            let any = r"[^\n\r\x{85}\x{2028}\x{2029}]";
            regex::Regex::new(&format!(
                "^//iam{any}googleapis{any}com/locations/{any}+/workforcePools/{any}+/providers/{any}+$"
            ))
            .expect("a valid pattern")
        })
        .is_match(audience)
}

/// `ExternalAccountCredentials.isValidUrl(url)`: an absolute `https` URL with a host.
// Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.isValidUrl
fn is_valid_url(url: &str) -> bool {
    match JavaUri::create(url) {
        Ok(uri) => {
            uri.get_scheme()
                .is_some_and(|s| s.eq_ignore_ascii_case("https"))
                && uri.get_host().is_some()
        }
        Err(_) => false,
    }
}

/// `IdentityPoolSubjectTokenSupplier.getSubjectToken(context)` of the file or URL supplier.
// Java: com/google/auth/oauth2/FileIdentityPoolSubjectTokenSupplier.java FileIdentityPoolSubjectTokenSupplier.getSubjectToken
// Java: com/google/auth/oauth2/UrlIdentityPoolSubjectTokenSupplier.java UrlIdentityPoolSubjectTokenSupplier.getSubjectToken
fn retrieve_subject_token(source: &IdentityPoolCredentialSource) -> io::Result<String> {
    match &source.location {
        SubjectTokenLocation::File(location) => {
            if !std::path::Path::new(location).exists() {
                return Err(io_exception(format!(
                    "Invalid credential location. The file at {location} does not exist."
                )));
            }
            // Every IOException of reading and parsing is rethrown with one message; a runtime
            // exception (the parser's, the cast's) is not caught.
            std::fs::read(location)
                .and_then(|content| parse_subject_token(&content, source))
                .map_err(|e| {
                    if google_json::is_runtime_exception(&e) {
                        e
                    } else {
                        io_exception(
                            "Error when attempting to read the subject token from the credential file.",
                        )
                    }
                })
        }
        SubjectTokenLocation::Url(url, request_headers) => {
            // `headers.putAll(credentialSource.headers)` runs before the `try`: its runtime
            // exceptions are not caught.
            let headers = url_source_headers(request_headers)?;
            let fetch = || -> io::Result<String> {
                let url = JavaUri::create(url).map_err(|e| io_exception(e.to_string()))?;
                let (head, content) = http_request_with_client_headers(
                    "GET",
                    &url,
                    headers.clone(),
                    None,
                    DEFAULT_TIMEOUT,
                )?;
                if !(200..300).contains(&head.code) {
                    return Err(io_exception(http_response_exception_message(
                        &head, &content, "GET", &url,
                    )));
                }
                parse_subject_token(&content, source)
            };
            fetch().map_err(|e| {
                if google_json::is_runtime_exception(&e) {
                    return e;
                }
                io_exception(format!(
                    "Error getting subject token from metadata server: {}",
                    java_message(&e)
                ))
            })
        }
    }
}

/// `FileIdentityPoolSubjectTokenSupplier.parseToken(stream, source)`: the whole text (UTF-8),
/// or the named field of a JSON object.
// Java: com/google/auth/oauth2/FileIdentityPoolSubjectTokenSupplier.java FileIdentityPoolSubjectTokenSupplier.parseToken
fn parse_subject_token(
    content: &[u8],
    source: &IdentityPoolCredentialSource,
) -> io::Result<String> {
    let Some(field) = &source.subject_token_field_name else {
        // CharStreams.toString(new BufferedReader(new InputStreamReader(stream, UTF_8)))
        return Ok(String::from_utf8_lossy(content).into_owned());
    };
    // new JsonObjectParser(JSON_FACTORY).parseAndClose(stream, UTF_8, GenericJson.class)
    let json = parse_library_json(content)?;
    match json.get(field) {
        None => Err(io_exception(
            "Invalid subject token field name. No subject token was found.",
        )),
        Some(serde_json::Value::String(s)) => Ok(s.clone()),
        // (String) fileContents.get(subjectTokenFieldName)
        Some(other) => Err(google_json::runtime_exception(
            google_json::CLASS_CAST_EXCEPTION,
            google_json::class_cast_message(other, "java.lang.String"),
        )),
    }
}

/// A field `HttpHeaders` declares (its `@Key` fields): the header name, the Java field name, and
/// whether a setter of the field takes a `String` (`setAge` and `setContentLength` take a
/// `Long`; `warning` has no setter). Every field is a `java.util.List`.
// Java: com/google/api/client/http/HttpHeaders.java HttpHeaders
struct DeclaredHeader {
    key: &'static str,
    field: &'static str,
    string_setter: bool,
}

const DECLARED_HEADERS: [DeclaredHeader; 27] = [
    DeclaredHeader {
        key: "Accept",
        field: "accept",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Accept-Encoding",
        field: "acceptEncoding",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Authorization",
        field: "authorization",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Cache-Control",
        field: "cacheControl",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Content-Encoding",
        field: "contentEncoding",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Content-Length",
        field: "contentLength",
        string_setter: false,
    },
    DeclaredHeader {
        key: "Content-MD5",
        field: "contentMD5",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Content-Range",
        field: "contentRange",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Content-Type",
        field: "contentType",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Cookie",
        field: "cookie",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Date",
        field: "date",
        string_setter: true,
    },
    DeclaredHeader {
        key: "ETag",
        field: "etag",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Expires",
        field: "expires",
        string_setter: true,
    },
    DeclaredHeader {
        key: "If-Modified-Since",
        field: "ifModifiedSince",
        string_setter: true,
    },
    DeclaredHeader {
        key: "If-Match",
        field: "ifMatch",
        string_setter: true,
    },
    DeclaredHeader {
        key: "If-None-Match",
        field: "ifNoneMatch",
        string_setter: true,
    },
    DeclaredHeader {
        key: "If-Unmodified-Since",
        field: "ifUnmodifiedSince",
        string_setter: true,
    },
    DeclaredHeader {
        key: "If-Range",
        field: "ifRange",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Last-Modified",
        field: "lastModified",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Location",
        field: "location",
        string_setter: true,
    },
    DeclaredHeader {
        key: "MIME-Version",
        field: "mimeVersion",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Range",
        field: "range",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Retry-After",
        field: "retryAfter",
        string_setter: true,
    },
    DeclaredHeader {
        key: "User-Agent",
        field: "userAgent",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Warning",
        field: "warning",
        string_setter: false,
    },
    DeclaredHeader {
        key: "WWW-Authenticate",
        field: "authenticate",
        string_setter: true,
    },
    DeclaredHeader {
        key: "Age",
        field: "age",
        string_setter: false,
    },
];

/// The Java class of a parsed JSON value (`getClass().getName()`).
fn java_class_of(value: &google_json::JavaJson) -> &'static str {
    use google_json::JavaJson;
    match value {
        JavaJson::String(_) => "java.lang.String",
        JavaJson::Number(_) => "java.math.BigDecimal",
        JavaJson::Boolean(_) => "java.lang.Boolean",
        JavaJson::Array(_) => "java.util.ArrayList",
        JavaJson::Object(_) => "com.google.api.client.util.ArrayMap",
        JavaJson::Null => "java.lang.Object",
    }
}

/// `new BigDecimal(text).toString()`: the unscaled value and the scale of the JSON number's
/// text, printed plainly when the scale is not negative and the adjusted exponent is at least
/// -6, else in scientific notation.
// Java: java/math/BigDecimal.java BigDecimal.<init>(String)
// Java: java/math/BigDecimal.java BigDecimal.layoutChars
fn big_decimal_to_string(text: &str) -> String {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(i) => (&rest[..i], rest[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (rest, 0),
    };
    let (int_part, frac_part) = match mantissa.find('.') {
        Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
        None => (mantissa, ""),
    };
    let scale = frac_part.len() as i64 - exponent;
    let digits = format!("{int_part}{frac_part}");
    let coeff = digits.trim_start_matches('0');
    let coeff = if coeff.is_empty() { "0" } else { coeff };
    let sign = if negative && coeff != "0" { "-" } else { "" };
    let adjusted = -scale + (coeff.len() as i64 - 1);
    if scale == 0 {
        return format!("{sign}{coeff}");
    }
    if scale > 0 && adjusted >= -6 {
        let len = coeff.len() as i64;
        if len > scale {
            let point = (len - scale) as usize;
            return format!("{sign}{}.{}", &coeff[..point], &coeff[point..]);
        }
        return format!("{sign}0.{}{coeff}", "0".repeat((scale - len) as usize));
    }
    let mut out = format!("{sign}{}", &coeff[..1]);
    if coeff.len() > 1 {
        out.push('.');
        out.push_str(&coeff[1..]);
    }
    if adjusted != 0 {
        out.push('E');
        if adjusted > 0 {
            out.push('+');
        }
        out.push_str(&adjusted.to_string());
    }
    out
}

/// `String.valueOf(value)` of a parsed JSON value: a `BigDecimal`'s text, `Boolean.toString`,
/// `AbstractCollection.toString` of a list (`[a, b]`), `AbstractMap.toString` of an `ArrayMap`
/// (`{k=v}`), and `Object.toString` of the null sentinel.
///
/// The null sentinel is `Data.nullOf(Object.class)`, one `new Object()` per JVM, whose
/// `toString()` is `java.lang.Object@` and its identity hash code in hex: a value Java does not
/// fix; here it is a hash fixed for the life of the process.
// Java: java/lang/String.java String.valueOf
// Java: java/util/AbstractCollection.java AbstractCollection.toString
// Java: java/util/AbstractMap.java AbstractMap.toString
fn java_to_string_of(value: &google_json::JavaJson) -> String {
    use google_json::JavaJson;
    match value {
        JavaJson::String(s) => s.clone(),
        JavaJson::Number(text) => big_decimal_to_string(text),
        JavaJson::Boolean(b) => b.to_string(),
        JavaJson::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(java_to_string_of)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        JavaJson::Object(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(k, v)| format!("{k}={}", java_to_string_of(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        JavaJson::Null => {
            static NULL_OBJECT_HASH: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
            let hash = NULL_OBJECT_HASH.get_or_init(|| {
                // A non-zero 31-bit value, as identity hash codes are.
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos() ^ std::process::id());
                (seed & 0x7fff_ffff).max(1)
            });
            format!("java.lang.Object@{hash:x}")
        }
    }
}

/// The headers `HttpHeaders` sends for the URL credential source's request (before
/// `HttpRequest.execute` adds the `User-Agent` suffix): `new HttpHeaders()` (`Accept-Encoding:
/// gzip`), then `headers.putAll(credentialSource.headers)` in the `HashMap`'s order. A name it
/// declares (case-insensitively) goes to its field: through the field's `String` setter for a
/// string (a one-element list), else straight into the `List` field, which takes only a list
/// (`Field.set` throws `IllegalArgumentException` for any other value); any other name is
/// stored lower case, with its value as parsed.
///
/// Returns the declared fields (`@Key` name, the list) in the order of their lower-case names,
/// and the other headers in insertion order, as `HttpHeaders.entrySet()` iterates them.
// Java: com/google/auth/oauth2/UrlIdentityPoolSubjectTokenSupplier.java UrlIdentityPoolSubjectTokenSupplier.getSubjectToken
// Java: com/google/api/client/util/GenericData.java:115 GenericData.set
// Java: com/google/api/client/util/FieldInfo.java:226 FieldInfo.setValue
// Java: com/google/api/client/util/FieldInfo.java:265 FieldInfo.setFieldValue
// Java: jdk/internal/reflect/FieldAccessorImpl.java FieldAccessorImpl.getSetMessage
fn url_source_headers(
    headers: &[(String, google_json::JavaJson)],
) -> io::Result<HttpHeadersValues> {
    use google_json::JavaJson;
    let mut values = HttpHeadersValues::default();
    // acceptEncoding = new ArrayList<String>(Collections.singleton("gzip"))
    values.declared.insert(
        "accept-encoding".to_string(),
        vec![JavaJson::String("gzip".to_string())],
    );
    for (name, value) in headers {
        // ClassInfo.getFieldInfo: name.toLowerCase(Locale.US)
        let lower = name.to_lowercase();
        let declared = DECLARED_HEADERS
            .iter()
            .find(|d| d.key.to_lowercase() == lower);
        match declared {
            Some(declared) => {
                let list = match value {
                    JavaJson::String(_) if declared.string_setter => vec![value.clone()],
                    // setAuthorization(List<String>) or Field.set: the list as parsed.
                    JavaJson::Array(items) => items.clone(),
                    other => {
                        return Err(google_json::runtime_exception(
                            google_json::ILLEGAL_ARGUMENT_EXCEPTION,
                            format!(
                                "Can not set java.util.List field com.google.api.client.http.HttpHeaders.{} to {}",
                                declared.field,
                                java_class_of(other)
                            ),
                        ));
                    }
                };
                values.declared.insert(lower, list);
            }
            None => match values.unknown.iter_mut().find(|(n, _)| *n == lower) {
                // ArrayMap.put: a key keeps its place.
                Some(entry) => entry.1 = value.clone(),
                None => values.unknown.push((lower, value.clone())),
            },
        }
    }
    Ok(values)
}

/// The values of an `HttpHeaders`: the declared fields that are set, by lower-case name, and
/// the other headers (lower-case names) in insertion order.
#[derive(Clone, Default)]
struct HttpHeadersValues {
    /// `ClassInfo.names`: sorted (`String.compareTo`; the names are ASCII).
    declared: std::collections::BTreeMap<String, Vec<google_json::JavaJson>>,
    unknown: Vec<(String, google_json::JavaJson)>,
}

impl HttpHeadersValues {
    /// `HttpRequest.execute`'s `User-Agent`: `headers.getUserAgent()` (the first element of the
    /// field's list, cast to `String`), then the library's suffix appended, or the suffix alone.
    // Java: com/google/api/client/http/HttpRequest.java:913 HttpRequest.execute
    // Java: com/google/api/client/http/HttpHeaders.java:991 HttpHeaders.getFirstHeaderValue
    fn add_user_agent(&mut self) -> io::Result<()> {
        use google_json::JavaJson;
        let user_agent = match self.declared.get("user-agent") {
            None => USER_AGENT.to_string(),
            Some(list) => match list.first() {
                // ArrayList.get(0) of an empty list
                None => {
                    return Err(google_json::runtime_exception(
                        google_json::INDEX_OUT_OF_BOUNDS_EXCEPTION,
                        "Index 0 out of bounds for length 0",
                    ));
                }
                Some(JavaJson::String(original)) => format!("{original} {USER_AGENT}"),
                Some(other) => {
                    return Err(google_json::runtime_exception(
                        google_json::CLASS_CAST_EXCEPTION,
                        google_json::class_cast_message_of(other, "java.lang.String"),
                    ));
                }
            },
        };
        self.declared
            .insert("user-agent".to_string(), vec![JavaJson::String(user_agent)]);
        Ok(())
    }

    /// `HttpHeaders.serializeHeaders`: the declared fields under their `@Key` names, then the
    /// other headers; a list gives one header per element; the null sentinel is skipped; every
    /// value is `toString()`.
    // Java: com/google/api/client/http/HttpHeaders.java:896 HttpHeaders.serializeHeaders
    // Java: com/google/api/client/http/HttpHeaders.java:826 HttpHeaders.addHeader
    fn serialize(&self) -> Vec<(String, String)> {
        use google_json::JavaJson;
        let mut out = Vec::new();
        let mut add = |name: &str, value: &JavaJson| {
            if !matches!(value, JavaJson::Null) {
                out.push((name.to_string(), java_to_string_of(value)));
            }
        };
        for (lower, list) in &self.declared {
            let key = DECLARED_HEADERS
                .iter()
                .find(|d| d.key.to_lowercase() == *lower)
                .map_or(lower.as_str(), |d| d.key);
            for value in list {
                add(key, value);
            }
        }
        for (name, value) in &self.unknown {
            match value {
                JavaJson::Array(items) => {
                    for item in items {
                        add(name, item);
                    }
                }
                other => add(name, other),
            }
        }
        out
    }
}

/// `OAuthException.createFromHttpResponseException(e)`: the error response's `error`,
/// `error_description` and `error_uri`, as "Error code <error>[: <description>][ - <uri>]".
// Java: com/google/auth/oauth2/OAuthException.java OAuthException.createFromHttpResponseException
// Java: com/google/auth/oauth2/OAuthException.java OAuthException.getMessage
fn oauth_exception_from_response(content: &[u8]) -> io::Error {
    let build = || -> io::Result<String> {
        // JSON_FACTORY.createJsonParser(e.getContent()).parseAndClose(GenericJson.class)
        let json = parse_library_json(content)?;
        // (String) json.get(...)
        let error = cast_string(&json, "error")?;
        let description = cast_string(&json, "error_description")?;
        let uri = cast_string(&json, "error_uri")?;
        let mut message = format!("Error code {}", error.as_deref().unwrap_or("null"));
        if let Some(description) = description {
            message.push_str(": ");
            message.push_str(&description);
        }
        if let Some(uri) = uri {
            message.push_str(" - ");
            message.push_str(&uri);
        }
        Ok(message)
    };
    match build() {
        Ok(message) => io_exception(message),
        Err(e) => e,
    }
}

/// `StsRequestHandler.buildResponse(responseData)`: the access token, which expires
/// `expires_in` seconds from now (never without it).
// Java: com/google/auth/oauth2/StsRequestHandler.java StsRequestHandler.buildResponse
fn sts_token_exchange_response(content: &[u8]) -> io::Result<AccessToken> {
    const PREFIX: &str = "Error parsing token response.";
    // response.parseAs(GenericData.class)
    let response = serde_json::Value::Object(parse_library_json(content)?);
    let validate_string = |key: &str| -> io::Result<String> {
        match response.get(key) {
            None => Err(io_exception(format!(
                "{PREFIX}Expected value {key} not found."
            ))),
            Some(serde_json::Value::String(s)) => Ok(s.clone()),
            Some(_) => Err(io_exception(format!(
                "{PREFIX}Expected string value {key} of wrong type."
            ))),
        }
    };
    let access_token = validate_string("access_token")?;
    validate_string("issued_token_type")?;
    validate_string("token_type")?;
    let expires_in = match response.get("expires_in") {
        None => None,
        // OAuth2Utils.validateLong: a JSON number (BigDecimal.longValueExact).
        // PORT: a number with a fraction or outside a long throws ArithmeticException in Java;
        // here it is the wrong type.
        Some(serde_json::Value::Number(n)) if n.as_i64().is_some() => n.as_i64(),
        Some(_) => {
            return Err(io_exception(format!(
                "{PREFIX}Expected long value expires_in of wrong type."
            )));
        }
    };
    if response.get("refresh_token").is_some() {
        validate_string("refresh_token")?;
    }
    if response.get("scope").is_some() {
        validate_string("scope")?;
    }
    Ok(AccessToken {
        token_value: access_token,
        expiration_time_millis: expires_in.map(|s| current_time_millis() + s * 1000),
    })
}

/// `ImpersonatedCredentials.extractTargetPrincipal(url)`: the text between the last `/` and
/// `:generateAccessToken`; `None` where Java throws IllegalArgumentException ("Unable to
/// determine target principal from service account impersonation URL.").
// Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials.extractTargetPrincipal
fn extract_target_principal(service_account_impersonation_url: &str) -> Option<String> {
    let url = service_account_impersonation_url;
    let start = url.rfind('/')?;
    let end = url.find(":generateAccessToken")?;
    if start < end {
        Some(url[start + 1..end].to_string())
    } else {
        None
    }
}

/// `HttpCredentialsAdapter.handleResponse`'s test: a `WWW-Authenticate` value that starts with
/// `Bearer` decides (does it match `\s*error\s*="?invalid_token"?`); without one, a 401 does.
// Java: com/google/auth/http/HttpCredentialsAdapter.java HttpCredentialsAdapter.handleResponse
fn adapter_handles_response(head: &ResponseHead) -> bool {
    for authenticate in head.header_values("www-authenticate") {
        if authenticate.starts_with("Bearer") {
            return invalid_token_error(&authenticate);
        }
    }
    head.code == 401
}

/// `Pattern.compile("\\s*error\\s*=\\s*\"?invalid_token\"?").matcher(s).find()`.
fn invalid_token_error(s: &str) -> bool {
    // `\s*` before `error` matches the empty string, so a match is `error`, optional white
    // space, `=`, optional white space, an optional `"`, `invalid_token`.
    let is_space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r');
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(i) = s[from..].find("error") {
        let mut j = from + i + "error".len();
        while j < bytes.len() && is_space(bytes[j]) {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'=' {
            j += 1;
            while j < bytes.len() && is_space(bytes[j]) {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                j += 1;
            }
            if s[j..].starts_with("invalid_token") {
                return true;
            }
        }
        from = from + i + 1;
    }
    false
}

/// `new SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ssX").parse(s)` in milliseconds since the epoch;
/// `None` where it throws ParseException. The format is lenient: a field out of range rolls
/// over into the next one (month 13 is January of the next year), and text after the zone is
/// ignored. The zone (`X`) is `Z`, `±hh`, `±hhmm` or `±hh:mm`.
// Java: com/google/auth/oauth2/ImpersonatedCredentials.java ImpersonatedCredentials.refreshAccessToken
fn parse_rfc3339_seconds(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    let mut pos = 0usize;
    let number = |pos: &mut usize| -> Option<i64> {
        let start = *pos;
        while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
            *pos += 1;
        }
        if *pos == start {
            return None;
        }
        s[start..*pos].parse::<i64>().ok()
    };
    let literal = |pos: &mut usize, c: u8| -> Option<()> {
        if *pos < bytes.len() && bytes[*pos] == c {
            *pos += 1;
            Some(())
        } else {
            None
        }
    };
    let year = number(&mut pos)?;
    literal(&mut pos, b'-')?;
    let month = number(&mut pos)?;
    literal(&mut pos, b'-')?;
    let day = number(&mut pos)?;
    literal(&mut pos, b'T')?;
    let hour = number(&mut pos)?;
    literal(&mut pos, b':')?;
    let minute = number(&mut pos)?;
    literal(&mut pos, b':')?;
    let second = number(&mut pos)?;
    let offset_seconds = match bytes.get(pos)? {
        b'Z' => 0,
        sign @ (b'+' | b'-') => {
            let rest = &bytes[pos + 1..];
            let digit = |i: usize| -> Option<i64> {
                rest.get(i)
                    .filter(|b| b.is_ascii_digit())
                    .map(|b| i64::from(b - b'0'))
            };
            let hours = digit(0)? * 10 + digit(1)?;
            let minutes = if rest.get(2) == Some(&b':') {
                digit(3)? * 10 + digit(4)?
            } else if let (Some(a), Some(b)) = (digit(2), digit(3)) {
                a * 10 + b
            } else {
                0
            };
            if hours > 23 || minutes > 59 {
                return None;
            }
            let offset = hours * 3600 + minutes * 60;
            if *sign == b'-' { -offset } else { offset }
        }
        _ => return None,
    };
    // GregorianCalendar, lenient: months roll into years, the rest into days and seconds.
    let months = year * 12 + (month - 1);
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    let days = days_from_civil(year, month) + (day - 1);
    Some((days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds) * 1000)
}

/// Days from 1970-01-01 to the first day of `month` (1 to 12) of `year`, proleptic Gregorian.
fn days_from_civil(year: i64, month: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `new TransportFactoryForGdch(caCertPath)` (`setTransport`): with a path, the certificates
/// of the file (`NetHttpTransport.Builder.trustCertificatesFromStream`). A file that cannot be
/// read is "Error reading certificate file from CA cert path, ..."; certificates that cannot be
/// parsed (`GeneralSecurityException`) are "Error initiating transport with certificate
/// stream.". An empty file holds no certificates and is accepted.
// Java: com/google/auth/oauth2/GdchCredentials.java GdchCredentials.TransportFactoryForGdch.setTransport
fn gdch_transport_factory(ca_cert_path: Option<&str>) -> io::Result<()> {
    let Some(path) = ca_cert_path.filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    // GdchCredentials.readStream(new File(caCertPath)): a FileInputStream
    let content = std::fs::read(path).map_err(|e| {
        // FileNotFoundException("<path> (<reason>)")
        io_exception(format!(
            "Error reading certificate file from CA cert path, value '{path}': {path} ({})",
            java_message(&e)
        ))
    })?;
    // CertificateFactory.getInstance("X.509").generateCertificates(stream); a
    // GeneralSecurityException (its CertificateException) is rethrown as an IOException.
    if super::certificate_factory::generate_certificates(&content).is_ok() {
        return Ok(());
    }
    Err(io_exception(
        "Error initiating transport with certificate stream.",
    ))
}

/// `canRefresh()`: the refresh token, the token URL, the client id and secret, none blank.
// Java: com/google/auth/oauth2/ExternalAccountAuthorizedUserCredentials.java ExternalAccountAuthorizedUserCredentials.canRefresh
fn can_refresh_external_account_authorized_user(
    client_id: Option<&str>,
    client_secret: Option<&str>,
    token_url: Option<&str>,
    refresh_token: Option<&str>,
) -> bool {
    [refresh_token, token_url, client_id, client_secret]
        .iter()
        .all(|v| v.is_some_and(|v| !v.trim().is_empty()))
}

/// `ExternalAccountAuthorizedUserCredentials.refreshAccessToken()`: POSTs
/// `grant_type=refresh_token&refresh_token=...` to the token URL with
/// `Authorization: Basic base64(client_id:client_secret)`; an error status is an
/// `OAuthException`; a non-blank `refresh_token` in the answer replaces the one held.
// Java: com/google/auth/oauth2/ExternalAccountAuthorizedUserCredentials.java ExternalAccountAuthorizedUserCredentials.refreshAccessToken
fn refresh_external_account_authorized_user(
    client_id: Option<&str>,
    client_secret: Option<&str>,
    token_url: Option<&str>,
    refresh_token: &Mutex<Option<String>>,
) -> io::Result<AccessToken> {
    use base64::Engine as _;
    let current_refresh_token = refresh_token.lock().unwrap().clone();
    let (Some(client_id), Some(client_secret), Some(token_url), Some(current_refresh_token)) = (
        client_id,
        client_secret,
        token_url,
        current_refresh_token.as_deref(),
    ) else {
        return Err(google_json::runtime_exception(
            google_json::ILLEGAL_STATE_EXCEPTION,
            "Unable to refresh ExternalAccountAuthorizedUserCredentials. All of 'refresh_token','token_url', 'client_id', 'client_secret' are required to refresh.",
        ));
    };
    if !can_refresh_external_account_authorized_user(
        Some(client_id),
        Some(client_secret),
        Some(token_url),
        Some(current_refresh_token),
    ) {
        return Err(google_json::runtime_exception(
            google_json::ILLEGAL_STATE_EXCEPTION,
            "Unable to refresh ExternalAccountAuthorizedUserCredentials. All of 'refresh_token','token_url', 'client_id', 'client_secret' are required to refresh.",
        ));
    }
    // buildRefreshRequest(): UrlEncodedContent of {grant_type, refresh_token}
    let body = format!(
        "grant_type=refresh_token&refresh_token={}",
        escape_uri(current_refresh_token)
    );
    let url = JavaUri::create(token_url).map_err(|e| io_exception(e.to_string()))?;
    let basic = base64::engine::general_purpose::STANDARD
        .encode(format!("{client_id}:{client_secret}").as_bytes());
    let headers = [
        ("Authorization".to_string(), format!("Basic {basic}")),
        (
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
        ),
    ];
    let (head, content) = http_request(
        "POST",
        &url,
        &headers,
        Some(body.as_bytes()),
        DEFAULT_TIMEOUT,
    )?;
    if !(200..300).contains(&head.code) {
        return Err(oauth_exception_from_response(&content));
    }
    // response.parseAs(GenericData.class), validateString / validateInt32 /
    // validateOptionalString with "Error parsing token refresh response. "
    let token = parse_token_response(&content)?;
    let response = parse_library_json(&content)?;
    match response.get("refresh_token") {
        None => {}
        Some(serde_json::Value::String(new_refresh_token)) => {
            if !new_refresh_token.trim().is_empty() {
                *refresh_token.lock().unwrap() = Some(new_refresh_token.clone());
            }
        }
        Some(_) => {
            return Err(io_exception(
                "Error parsing token refresh response. Expected string value refresh_token of wrong type.",
            ));
        }
    }
    Ok(token)
}

/// `UserCredentials.refreshAccessToken()` (`doRefreshAccessToken`): POSTs the refresh token to
/// the token server. No retries (no handlers are set); a failure is a `GoogleAuthException` made
/// from its cause alone, whose message is the cause's `toString()`.
// Java: com/google/auth/oauth2/UserCredentials.java UserCredentials.doRefreshAccessToken
fn refresh_user(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
    token_server_uri: &JavaUri,
) -> io::Result<AccessToken> {
    // UrlEncodedContent of {client_id, client_secret, refresh_token, grant_type}
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        escape_uri(client_id),
        escape_uri(client_secret),
        escape_uri(refresh_token)
    );
    let headers = [(
        "Content-Type".to_string(),
        "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
    )];
    match http_request(
        "POST",
        token_server_uri,
        &headers,
        Some(body.as_bytes()),
        DEFAULT_TIMEOUT,
    ) {
        Ok((head, content)) if (200..300).contains(&head.code) => parse_token_response(&content),
        // Java: com/google/auth/oauth2/UserCredentials.java:273 UserCredentials.doRefreshAccessToken (google-auth-library 1.24.1)
        Ok((head, content)) => Err(
            GoogleAuthException::create_with_token_endpoint_response_exception(
                head.code,
                format!(
                    "com.google.api.client.http.HttpResponseException: {}",
                    http_response_exception_message(&head, &content, "POST", token_server_uri)
                ),
            )
            .into(),
        ),
        // Java: com/google/auth/oauth2/UserCredentials.java:275 UserCredentials.doRefreshAccessToken (google-auth-library 1.24.1)
        Err(e) => Err(
            GoogleAuthException::create_with_token_endpoint_io_exception(java_exception_to_string(
                &e,
            ))
            .into(),
        ),
    }
}

/// `CloudShellCredentials.refreshAccessToken()`: writes `2\n[]\n` to `localhost:<port>`, skips
/// the first line of the answer and takes element 2 of the JSON array after it; the token has no
/// expiry.
// Java: com/google/auth/oauth2/CloudShellCredentials.java CloudShellCredentials.refreshAccessToken
fn refresh_cloud_shell(auth_port: u16) -> io::Result<AccessToken> {
    use std::io::BufRead;
    let address = ("localhost", auth_port)
        .to_socket_addrs()?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "localhost"))?;
    let mut socket = TcpStream::connect(address)?;
    // READ_TIMEOUT_MS
    socket.set_read_timeout(Some(Duration::from_millis(5000)))?;
    socket.write_all(b"2\n[]\n")?;
    let mut input = BufReader::new(socket);
    let mut first_line = String::new();
    input.read_line(&mut first_line)?;
    let mut rest = Vec::new();
    input.read_to_end(&mut rest)?;
    let array: Vec<serde_json::Value> =
        serde_json::from_slice(&rest).map_err(|e| io_exception(e.to_string()))?;
    let token = match array.get(2) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => {
            return Err(io_exception(
                "IndexOutOfBoundsException: Index 2 out of bounds for length 2",
            ));
        }
    };
    Ok(AccessToken {
        token_value: token,
        expiration_time_millis: None,
    })
}

/// `HttpResponseException`'s message: `<code> <reason>`, a line with the request's method and
/// URL, then the response content when there is any.
// Java: com/google/api/client/http/HttpResponseException.java HttpResponseException.computeMessageBuffer
fn http_response_exception_message(
    head: &ResponseHead,
    content: &[u8],
    method: &str,
    url: &JavaUri,
) -> String {
    let mut message = head.code.to_string();
    if !head.message.is_empty() {
        message.push(' ');
        message.push_str(&head.message);
    }
    message.push('\n');
    message.push_str(method);
    message.push(' ');
    message.push_str(url.as_str());
    if !content.is_empty() {
        message.push('\n');
        message.push_str(&String::from_utf8_lossy(content));
    }
    message
}

/// `Throwable.toString()` of the `IOException` a Java socket call would throw for `e`.
fn java_exception_to_string(e: &io::Error) -> String {
    let class_name = match e.kind() {
        io::ErrorKind::ConnectionRefused => "java.net.ConnectException",
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "java.net.SocketTimeoutException",
        io::ErrorKind::NotFound => "java.net.UnknownHostException",
        _ => "java.io.IOException",
    };
    format!("{class_name}: {}", java_message(e))
}

/// `getMetadataServerUrl()`: `http://` and `GCE_METADATA_HOST`, else the default host.
// Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.getMetadataServerUrl
fn metadata_server_url() -> String {
    match std::env::var("GCE_METADATA_HOST") {
        Ok(host) => format!("http://{host}"),
        Err(_) => "http://metadata.google.internal".to_string(),
    }
}

/// `CharEscapers.escapeUriQuery`: what `GenericUrl` writes for a query parameter value.
fn escape_uri_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z'
            | b'A'..=b'Z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')'
            | b'@'
            | b':'
            | b'$'
            | b','
            | b';'
            | b'/'
            | b'?' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The token response of an OAuth 2.0 endpoint: `access_token` (`validateString`) and
/// `expires_in` (`validateInt32`); the token expires `expires_in` seconds from now.
// Java: com/google/auth/oauth2/OAuth2Utils.java OAuth2Utils.validateString
fn parse_token_response(content: &[u8]) -> io::Result<AccessToken> {
    // response.parseAs(GenericData.class)
    let response = serde_json::Value::Object(parse_library_json(content)?);
    // OAuth2Utils.validateString / validateInt32
    let access_token = match response.get("access_token") {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(_) => {
            return Err(io_exception(
                "Error parsing token refresh response. Expected string value access_token of wrong type.",
            ));
        }
        None => {
            return Err(io_exception(
                "Error parsing token refresh response. Expected value access_token not found.",
            ));
        }
    };
    let expires_in = match response.get("expires_in") {
        Some(serde_json::Value::Number(n)) if n.as_i64().is_some() => n.as_i64().unwrap() as i32,
        Some(serde_json::Value::String(s)) if s.parse::<i32>().is_ok() => s.parse().unwrap(),
        Some(_) => {
            return Err(io_exception(
                "Error parsing token refresh response. Expected integer value expires_in of wrong type.",
            ));
        }
        None => {
            return Err(io_exception(
                "Error parsing token refresh response. Expected value expires_in not found.",
            ));
        }
    };
    let expires_at_milliseconds = current_time_millis() + i64::from(expires_in) * 1000;
    Ok(AccessToken {
        token_value: access_token,
        expiration_time_millis: Some(expires_at_milliseconds),
    })
}

impl GoogleCredentials {
    /// `getState()`.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.getState
    fn get_state(state: &TokenState) -> CacheState {
        let Some(value) = &state.value else {
            return CacheState::Expired;
        };
        let Some(expiration) = value.expiration_time_millis else {
            return CacheState::Fresh;
        };
        let remaining = expiration - current_time_millis();
        if remaining <= EXPIRATION_MARGIN_MILLIS {
            return CacheState::Expired;
        }
        if remaining <= REFRESH_MARGIN_MILLIS {
            return CacheState::Stale;
        }
        CacheState::Fresh
    }

    /// `getOrCreateRefreshTask()`: the ongoing refresh, or a new one (`true`).
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.getOrCreateRefreshTask
    fn get_or_create_refresh_task(state: &mut TokenState) -> (Arc<RefreshTask>, bool) {
        if let Some(task) = &state.refresh_task {
            return (task.clone(), false);
        }
        let task = Arc::new(RefreshTask {
            started: AtomicBool::new(false),
            outcome: Mutex::new(None),
            done: Condvar::new(),
        });
        state.refresh_task = Some(task.clone());
        (task, true)
    }

    /// `AsyncRefreshResult.executeIfNew(directExecutor())`: runs the refresh on this thread;
    /// `RefreshTaskListener` stores the token and clears the task.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.AsyncRefreshResult.executeIfNew
    fn run_refresh(&self, task: &Arc<RefreshTask>) {
        if task.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let refreshed = self.refresh_access_token();
        let outcome = {
            let mut state = self.state.lock().unwrap();
            let outcome = match refreshed {
                Ok(token) => {
                    state.value = Some(token);
                    Ok(())
                }
                Err(e) => Err(Arc::new(e)),
            };
            if state
                .refresh_task
                .as_ref()
                .is_some_and(|t| Arc::ptr_eq(t, task))
            {
                state.refresh_task = None;
            }
            outcome
        };
        *task.outcome.lock().unwrap() = Some(outcome);
        task.done.notify_all();
    }

    /// `OAuthValue.create(token, getAdditionalHeaders())`: `Authorization`, then the quota
    /// project (`x-goog-user-project`).
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.OAuthValue.create
    // Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.getAdditionalHeaders
    fn metadata(&self, token: &AccessToken) -> Headers {
        let mut headers = Headers::new();
        headers.insert(
            "Authorization".to_string(),
            vec![format!("Bearer {}", token.token_value)],
        );
        if let Some(quota_project_id) = &self.quota_project_id {
            headers.insert(
                "x-goog-user-project".to_string(),
                vec![quota_project_id.clone()],
            );
        }
        headers
    }

    /// `getRequestMetadata(uri)`: `asyncFetch(directExecutor())`, unwrapped.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.getRequestMetadata
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.asyncFetch
    fn request_metadata(&self) -> io::Result<Headers> {
        let task = {
            let mut state = self.state.lock().unwrap();
            if Self::get_state(&state) == CacheState::Fresh {
                return Ok(self.metadata(state.value.as_ref().expect("a fresh token")));
            }
            Self::get_or_create_refresh_task(&mut state)
        };
        let (task, is_new) = task;
        if is_new {
            self.run_refresh(&task);
        }
        {
            let state = self.state.lock().unwrap();
            if Self::get_state(&state) != CacheState::Expired
                && let Some(value) = &state.value
            {
                return Ok(self.metadata(value));
            }
        }
        task.wait().map_err(|e| shared_error(&e))?;
        let state = self.state.lock().unwrap();
        match &state.value {
            Some(value) => Ok(self.metadata(value)),
            None => Err(io_exception(
                "IllegalStateException: Credentials expired, but there is no task to refresh",
            )),
        }
    }
}

impl GoogleCredentials {
    /// `getRequestMetadata(uri)` of the credentials' class: what Bazel's callers use, the HTTP
    /// cache and the downloader directly and gRPC through `CredentialHelperCredentials` (whose
    /// asynchronous `getRequestMetadata` is `Credentials.blockingGetToCallback`, so the
    /// synchronous one of the fallback credentials).
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.getRequestMetadata
    // Java: com/google/auth/oauth2/ExternalAccountCredentials.java ExternalAccountCredentials.getRequestMetadata
    fn request_metadata_for_uri(&self, uri: Option<&JavaUri>) -> io::Result<Headers> {
        match &self.kind {
            Kind::ServiceAccount {
                client_email,
                private_key,
                private_key_id,
                universe_domain,
                ..
            } => {
                // createScopedRequired(): no scopes (and no default scopes, which nothing here
                // sets).
                let create_scoped_required = self.scopes.is_empty();
                if create_scoped_required && uri.is_none() {
                    return Err(io_exception(
                        "Scopes and uri are not configured for service account. Specify the scopes by calling createScoped or passing scopes to constructor or providing uri to getRequestMetadata.",
                    ));
                }
                // isDefaultUniverseDomain(): getRequestMetadataForGdu takes the token exchange
                // when there are scopes (useJwtAccessWithScope is false: nothing sets it) and no
                // domain-wide delegation (no service account user: fromJson sets none);
                // getRequestMetadataForNonGdu always takes the self-signed JWT.
                if universe_domain == GOOGLE_DEFAULT_UNIVERSE && !create_scoped_required {
                    return self.request_metadata();
                }
                // getRequestMetadataWithSelfSignedJwt
                let jwt_credentials = if !create_scoped_required {
                    let mut cached = self.self_signed_jwt_credentials_with_scope.lock().unwrap();
                    cached
                        .get_or_insert_with(|| {
                            Arc::new(self.create_self_signed_jwt_credentials(
                                client_email,
                                private_key,
                                private_key_id,
                                None,
                            ))
                        })
                        .clone()
                } else {
                    Arc::new(self.create_self_signed_jwt_credentials(
                        client_email,
                        private_key,
                        private_key_id,
                        uri,
                    ))
                };
                let metadata = jwt_credentials.get_request_metadata()?;
                Ok(add_quota_project_id_to_request_metadata(
                    self.quota_project_id.as_deref(),
                    metadata,
                ))
            }
            // ExternalAccountCredentials: super.getRequestMetadata(uri), then the quota project.
            Kind::External(_) => Ok(add_quota_project_id_to_request_metadata(
                self.quota_project_id.as_deref(),
                self.request_metadata()?,
            )),
            // OAuth2Credentials.getRequestMetadata(uri)
            _ => self.request_metadata(),
        }
    }

    /// `createSelfSignedJwtCredentials(uri)`: claims with the account as issuer and subject, and
    /// either the scopes (no URI) or the audience `getUriForSelfSignedJWT(uri)`.
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.createSelfSignedJwtCredentials
    fn create_self_signed_jwt_credentials(
        &self,
        client_email: &str,
        private_key: &Arc<ring::rsa::KeyPair>,
        private_key_id: &str,
        uri: Option<&JavaUri>,
    ) -> JwtCredentials {
        let (audience, scope) = match uri {
            // scopes, else the default scopes (none here), joined by ' '
            None => (None, Some(self.scopes.join(" "))),
            Some(uri) => (Some(uri_for_self_signed_jwt(uri)), None),
        };
        JwtCredentials {
            private_key: private_key.clone(),
            private_key_id: private_key_id.to_string(),
            claims: JwtClaims {
                audience,
                issuer: client_email.to_string(),
                subject: client_email.to_string(),
                scope,
            },
            state: Mutex::new(None),
        }
    }
}

/// `ServiceAccountCredentials.getUriForSelfSignedJWT(uri)`: `scheme://host/` (no port, path,
/// query or fragment), or the URI itself when it has no scheme or no host.
// Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.getUriForSelfSignedJWT
fn uri_for_self_signed_jwt(uri: &JavaUri) -> String {
    match (uri.get_scheme(), uri.get_host()) {
        // new URI(scheme, host, "/", null).toString()
        (Some(scheme), Some(host)) => format!("{scheme}://{host}/"),
        _ => uri.to_string(),
    }
}

/// `GoogleCredentials.addQuotaProjectIdToRequestMetadata(quotaProjectId, requestMetadata)`: a
/// `new HashMap<>(requestMetadata)` with `x-goog-user-project` put when there is a quota project
/// and the header is not there yet, so the headers come in the `HashMap`'s order.
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.addQuotaProjectIdToRequestMetadata
fn add_quota_project_id_to_request_metadata(
    quota_project_id: Option<&str>,
    request_metadata: Headers,
) -> Headers {
    const QUOTA_PROJECT_ID_HEADER_KEY: &str = "x-goog-user-project";
    let mut values: std::collections::HashMap<String, Vec<String>> = request_metadata
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let entries: Vec<(String, String)> = request_metadata
        .keys()
        .map(|k| (k.clone(), String::new()))
        .collect();
    let mut map = blaze_util::java_hash_map::JavaHashMap::from_entries(&entries);
    if let Some(quota_project_id) = quota_project_id
        && !request_metadata.contains_key(QUOTA_PROJECT_ID_HEADER_KEY)
    {
        map.put(QUOTA_PROJECT_ID_HEADER_KEY.to_string(), String::new());
        values.insert(
            QUOTA_PROJECT_ID_HEADER_KEY.to_string(),
            vec![quota_project_id.to_string()],
        );
    }
    map.into_entries()
        .into_iter()
        .map(|(key, _)| {
            let value = values.remove(&key).unwrap_or_default();
            (key, value)
        })
        .collect()
}

/// `JwtClaims`: what a self-signed JWT says (`additionalClaims` holds only `scope` here).
// Java: com/google/auth/oauth2/JwtClaims.java JwtClaims
#[derive(Clone, Debug, PartialEq, Eq)]
struct JwtClaims {
    audience: Option<String>,
    issuer: String,
    subject: String,
    scope: Option<String>,
}

/// `JwtCredentials`: a JWT signed with the account's key, valid one hour
/// (`lifeSpanSeconds`), signed again once less than five minutes (`CLOCK_SKEW`) of it remain.
// Java: com/google/auth/oauth2/JwtCredentials.java JwtCredentials
struct JwtCredentials {
    private_key: Arc<ring::rsa::KeyPair>,
    private_key_id: String,
    claims: JwtClaims,
    /// `jwt` and `expiryInSeconds`, under `lock`.
    state: Mutex<Option<(String, i64)>>,
}

/// The key and the JWT are not printed.
impl std::fmt::Debug for JwtCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtCredentials")
            .field("private_key", &"<redacted>")
            .field("private_key_id", &self.private_key_id)
            .field("claims", &self.claims)
            .field("jwt", &"<redacted>")
            .finish()
    }
}

/// `JwtCredentials.LIFE_SPAN_SECS` of the builder's default (`TimeUnit.HOURS.toSeconds(1)`).
const JWT_LIFE_SPAN_SECONDS: i64 = 3600;
/// `JwtCredentials.CLOCK_SKEW` (`TimeUnit.MINUTES.toSeconds(5)`).
const JWT_CLOCK_SKEW_SECONDS: i64 = 5 * 60;

impl JwtCredentials {
    /// `getRequestMetadata(uri)`: `Authorization: Bearer <jwt>`, signing a new JWT first when
    /// `shouldRefresh()`.
    // Java: com/google/auth/oauth2/JwtCredentials.java JwtCredentials.getRequestMetadata
    fn get_request_metadata(&self) -> io::Result<Headers> {
        let mut state = self.state.lock().unwrap();
        // shouldRefresh(): no JWT yet, or now (in seconds) past its expiry less the skew
        let now_seconds = current_time_millis() / 1000;
        let should_refresh = match &*state {
            None => true,
            Some((_, expiry)) => now_seconds > expiry - JWT_CLOCK_SKEW_SECONDS,
        };
        if should_refresh {
            *state = Some(self.sign(current_time_millis())?);
        }
        let (jwt, _) = state.as_ref().expect("signed above");
        let mut headers = Headers::new();
        headers.insert("Authorization".to_string(), vec![format!("Bearer {jwt}")]);
        Ok(headers)
    }

    /// `refresh()`: the JWT of `claims` issued now, and its expiry in seconds. The payload is
    /// written as google-http-client writes a `JsonWebToken.Payload`: its declared keys in the
    /// order of their names (`aud`, `exp`, `iat`, `iss`, `sub`), then the additional claims.
    // Java: com/google/auth/oauth2/JwtCredentials.java JwtCredentials.refresh
    fn sign(&self, current_time_millis: i64) -> io::Result<(String, i64)> {
        use base64::Engine as _;
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let json_string = |s: &str| serde_json::to_string(s).expect("a string serializes");
        let header = format!(
            "{{\"alg\":\"RS256\",\"kid\":{},\"typ\":\"JWT\"}}",
            json_string(&self.private_key_id)
        );
        let iat = current_time_millis / 1000;
        let exp = iat + JWT_LIFE_SPAN_SECONDS;
        let mut payload = String::from("{");
        if let Some(audience) = &self.claims.audience {
            payload.push_str(&format!("\"aud\":{},", json_string(audience)));
        }
        payload.push_str(&format!(
            "\"exp\":{exp},\"iat\":{iat},\"iss\":{},\"sub\":{}",
            json_string(&self.claims.issuer),
            json_string(&self.claims.subject)
        ));
        if let Some(scope) = &self.claims.scope {
            payload.push_str(&format!(",\"scope\":{}", json_string(scope)));
        }
        payload.push('}');
        let content = format!("{}.{}", b64(header.as_bytes()), b64(payload.as_bytes()));
        let mut signature = vec![0u8; self.private_key.public().modulus_len()];
        self.private_key
            .sign(
                &ring::signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                content.as_bytes(),
                &mut signature,
            )
            .map_err(|_| {
                io_exception("Error signing service account JWT access header with private key.")
            })?;
        Ok((format!("{content}.{}", b64(&signature)), exp))
    }
}

impl blaze_repo_fetch::authandtls::Credentials for GoogleCredentials {
    fn get_request_metadata(&self, uri: &JavaUri) -> Result<Headers, IoException> {
        self.request_metadata_for_uri(Some(uri))
            .map_err(|e| IoException::of(IoExceptionKind::IOException, e.to_string()))
    }
}

impl crate::authandtls::Credentials for GoogleCredentials {
    /// `getRequestMetadata(uri)` as grpc-auth calls it: a `GoogleAuthException` and an unchecked
    /// exception (the `NullPointerException` of a GDCH refresh; the oracle's gRPC log names that
    /// class, record `transport-probe-oracle-1223-gdch.out`) reach the call credentials as
    /// thrown; any other failure as `get_request_metadata` gives it.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.getRequestMetadata
    fn get_request_metadata_as_thrown(&self, uri: &JavaUri) -> io::Result<Headers> {
        self.request_metadata_for_uri(Some(uri)).map_err(|e| {
            match crate::common::errors::downcast_ref::<GoogleAuthException>(&e) {
                Some(thrown) => thrown.clone().into(),
                None if google_json::is_runtime_exception(&e) => e,
                None => {
                    io::Error::other(IoException::of(IoExceptionKind::IOException, e.to_string()))
                }
            }
        })
    }

    fn get_request_metadata_checked(
        &self,
        uri: &JavaUri,
    ) -> Result<Headers, crate::authandtls::RequestMetadataError> {
        self.request_metadata_for_uri(Some(uri)).map_err(|e| {
            if let Some(runtime) = google_json::as_runtime_exception(&e) {
                crate::authandtls::RequestMetadataError::Runtime(runtime.to_java_string())
            } else {
                crate::authandtls::RequestMetadataError::Io(IoException::of(
                    IoExceptionKind::IOException,
                    e.to_string(),
                ))
            }
        })
    }

    /// `refresh()`: a new token now.
    // Java: com/google/auth/oauth2/OAuth2Credentials.java OAuth2Credentials.refresh
    fn refresh(&self) -> io::Result<()> {
        let (task, is_new) = {
            let mut state = self.state.lock().unwrap();
            Self::get_or_create_refresh_task(&mut state)
        };
        if is_new {
            self.run_refresh(&task);
        }
        task.wait().map_err(|e| shared_error(&e))
    }
}

/// `OAuth2Utils.privateKeyFromPkcs8(privateKeyPkcs8)`.
///
/// PORT: the key is parsed by `ring`, which takes RSA keys of 2048 to 8192 bits; a key Java's
/// `KeyFactory` accepts outside that range fails here with the message of an invalid key spec.
// Java: com/google/auth/oauth2/OAuth2Utils.java OAuth2Utils.privateKeyFromPkcs8
fn private_key_from_pkcs8(private_key_pkcs8: &str) -> io::Result<Arc<ring::rsa::KeyPair>> {
    // PemReader.readFirstSectionAndClose(reader, "PRIVATE KEY")
    use tokio_rustls::rustls::pki_types::pem::{PemObject, SectionKind};
    let der = <(SectionKind, Vec<u8>) as PemObject>::pem_slice_iter(private_key_pkcs8.as_bytes())
        .filter_map(Result::ok)
        .find(|(kind, _)| *kind == SectionKind::PrivateKey)
        .map(|(_, der)| der);
    let Some(der) = der else {
        return Err(io_exception("Invalid PKCS#8 data."));
    };
    ring::rsa::KeyPair::from_pkcs8(&der)
        .map(Arc::new)
        .map_err(|_| io_exception("Unexpected exception reading PKCS#8 data"))
}

/// `CharEscapers.escapeUri`: letters, digits and `-_.*` as they are, a space as `+`, every other
/// byte of the UTF-8 encoding as `%XX`.
fn escape_uri(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// google-http-client's `ExponentialBackOff` with the token request's settings.
struct ExponentialBackOff {
    current_interval_millis: f64,
    start: std::time::Instant,
}

impl ExponentialBackOff {
    const INITIAL_INTERVAL_MILLIS: f64 = 1000.0;
    const RANDOMIZATION_FACTOR: f64 = 0.1;
    const MULTIPLIER: f64 = 2.0;
    /// `DEFAULT_MAX_INTERVAL_MILLIS` (1 minute) and `DEFAULT_MAX_ELAPSED_TIME_MILLIS` (15 minutes).
    const MAX_INTERVAL_MILLIS: f64 = 60_000.0;
    const MAX_ELAPSED_TIME_MILLIS: u128 = 900_000;

    fn new() -> ExponentialBackOff {
        ExponentialBackOff {
            current_interval_millis: Self::INITIAL_INTERVAL_MILLIS,
            start: std::time::Instant::now(),
        }
    }

    /// `BackOffUtils.next(sleeper, backOff)`: sleeps the next interval; `false` (STOP) once the
    /// elapsed time is over the maximum.
    fn sleep(&mut self) -> bool {
        if self.start.elapsed().as_millis() > Self::MAX_ELAPSED_TIME_MILLIS {
            return false;
        }
        // getRandomValueFromInterval(randomizationFactor, Math.random(), currentIntervalMillis)
        let delta = Self::RANDOMIZATION_FACTOR * self.current_interval_millis;
        let min = self.current_interval_millis - delta;
        let max = self.current_interval_millis + delta;
        let mut random = [0u8; 8];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random);
        let unit = (u64::from_le_bytes(random) >> 11) as f64 / (1u64 << 53) as f64;
        let millis = (min + unit * (max - min + 1.0)) as u64;
        // incrementCurrentInterval
        self.current_interval_millis =
            if self.current_interval_millis >= Self::MAX_INTERVAL_MILLIS / Self::MULTIPLIER {
                Self::MAX_INTERVAL_MILLIS
            } else {
                self.current_interval_millis * Self::MULTIPLIER
            };
        std::thread::sleep(Duration::from_millis(millis));
        true
    }
}

/// A connection of the small HTTP client.
enum Conn {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

/// One request as google-http-client's `NetHttpTransport` (an `HttpURLConnection`) sends it:
/// the request line, `Accept-Encoding: gzip`, `User-Agent`, `extra_headers`, then `Host`,
/// `Accept: */*`, `Connection: keep-alive` and, with a body, `Content-Length`. Returns the
/// response head and the (gunzipped) body. `connect_timeout` bounds the connect; reads have
/// the default 20 s timeout.
fn http_request(
    method: &str,
    url: &JavaUri,
    extra_headers: &[(String, String)],
    body: Option<&[u8]>,
    connect_timeout: Duration,
) -> io::Result<(ResponseHead, Vec<u8>)> {
    let (conn, target, host_header) = http_connect(url, connect_timeout)?;
    // HttpHeaders.serializeHeaders writes the declared header fields in the order of their names
    // (`Accept-Encoding`, `Authorization`, `User-Agent`), then the headers set by a name it does
    // not declare, in the order set; NetHttpRequest adds `Content-Type` after them. The oracle's
    // request of an `impersonated_service_account` key (`scripts/remote/gauth-probe` case
    // `impersonated`) has `Authorization` between `Accept-Encoding` and `User-Agent`.
    // Java: com/google/api/client/http/HttpHeaders.java HttpHeaders.serializeHeaders
    let is_authorization = |name: &str| name.eq_ignore_ascii_case("Authorization");
    let mut header_lines: Vec<(String, String)> =
        vec![("Accept-Encoding".to_string(), "gzip".to_string())];
    header_lines.extend(
        extra_headers
            .iter()
            .filter(|(n, _)| is_authorization(n))
            .cloned(),
    );
    header_lines.push(("User-Agent".to_string(), USER_AGENT.to_string()));
    header_lines.extend(
        extra_headers
            .iter()
            .filter(|(n, _)| !is_authorization(n))
            .cloned(),
    );
    send_http_request(conn, method, &target, &host_header, header_lines, body)
}

/// Connects to the URL's host (TLS for `https`): the connection, the request target and the
/// `Host` header's value.
fn http_connect(url: &JavaUri, connect_timeout: Duration) -> io::Result<(Conn, String, String)> {
    let scheme = url.get_scheme().unwrap_or("http").to_ascii_lowercase();
    let host = url.get_host().unwrap_or("").to_string();
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = if url.get_port() == -1 {
        default_port
    } else {
        url.get_port() as u16
    };
    // InetAddress.getByName(host): the first address in the JDK's order, which puts IPv4
    // addresses first (java.net.preferIPv6Addresses is false: Bazel does not set it), so
    // `localhost` is 127.0.0.1 even where the resolver lists ::1 first.
    // Java: java/net/InetAddress.java InetAddress.getByName
    let addresses: Vec<std::net::SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| io::Error::new(io::ErrorKind::NotFound, format!("{host}: {e}")))?
        .collect();
    let address = addresses
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addresses.first())
        .copied()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, host.clone()))?;
    let tcp = TcpStream::connect_timeout(&address, connect_timeout)?;
    tcp.set_read_timeout(Some(DEFAULT_TIMEOUT))?;
    tcp.set_write_timeout(Some(DEFAULT_TIMEOUT))?;
    let conn = if scheme == "https" {
        let config = crate::authandtls::google_auth_utils::default_tls_client_config(&host)
            .map_err(io::Error::other)?;
        let server_name = ServerName::try_from(host.clone()).map_err(io::Error::other)?;
        let client =
            ClientConnection::new(Arc::new(config), server_name).map_err(io::Error::other)?;
        Conn::Tls(Box::new(StreamOwned::new(client, tcp)))
    } else {
        Conn::Plain(tcp)
    };
    let mut target = url
        .get_raw_path()
        .filter(|p| !p.is_empty())
        .unwrap_or("/")
        .to_string();
    if let Some(query) = url.get_raw_query() {
        target.push('?');
        target.push_str(query);
    }
    let host_header = if port == default_port {
        host.clone()
    } else {
        format!("{host}:{port}")
    };
    Ok((conn, target, host_header))
}

/// `http_request` with the headers of an `HttpHeaders` the caller filled
/// ([`url_source_headers`]): `execute` adds the `User-Agent` suffix and serializes them.
// Java: com/google/api/client/http/HttpRequest.java:913 HttpRequest.execute
fn http_request_with_client_headers(
    method: &str,
    url: &JavaUri,
    mut headers: HttpHeadersValues,
    body: Option<&[u8]>,
    connect_timeout: Duration,
) -> io::Result<(ResponseHead, Vec<u8>)> {
    headers.add_user_agent()?;
    let header_lines = headers.serialize();
    // NetHttpRequest.addHeader → HttpURLConnection.addRequestProperty runs before the connection
    // is made: its IllegalArgumentException comes first.
    for (name, value) in &header_lines {
        check_message_header(name, value)?;
    }
    let (conn, target, host_header) = http_connect(url, connect_timeout)?;
    send_http_request(conn, method, &target, &host_header, header_lines, body)
}

/// `HttpURLConnection.checkMessageHeader(key, value)`: no LF or ':' in the name; an LF in the
/// value only when a space or a tab follows it.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:542 HttpURLConnection.checkMessageHeader
fn check_message_header(key: &str, value: &str) -> io::Result<()> {
    if key.contains('\n') || key.contains(':') {
        return Err(illegal_argument(format!(
            "Illegal character(s) in message header field: {key}"
        )));
    }
    let bytes = value.as_bytes();
    let mut index = value.find('\n');
    while let Some(i) = index {
        let next = i + 1;
        if next < bytes.len() && (bytes[next] == b' ' || bytes[next] == b'\t') {
            index = value[next..].find('\n').map(|j| next + j);
            continue;
        }
        return Err(illegal_argument(format!(
            "Illegal character(s) in message header value: {value}"
        )));
    }
    Ok(())
}

/// `HttpURLConnection.isRestrictedHeader(key, value)` (`sun.net.http.allowRestrictedHeaders`
/// is not set): a restricted header the caller adds is dropped silently.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:470 HttpURLConnection.isRestrictedHeader
fn is_restricted_header(key: &str, value: &str) -> bool {
    const RESTRICTED: [&str; 11] = [
        "access-control-request-headers",
        "access-control-request-method",
        "connection",
        "content-length",
        "content-transfer-encoding",
        "host",
        "keep-alive",
        "origin",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    let key = key.to_lowercase();
    if RESTRICTED.contains(&key.as_str()) || key == "via" {
        // `Connection` is let through when its value is `close`.
        return !(key == "connection" && value.eq_ignore_ascii_case("close"));
    }
    key.starts_with("sec-")
}

/// Writes the request and reads the response: the caller's headers (`addRequestProperty`,
/// restricted ones dropped), then what `HttpURLConnection.writeRequests` adds when not set
/// (`Host`, `Accept`, `Connection`; names compared case-insensitively).
// Java: sun/net/www/protocol/http/HttpURLConnection.java:2983 HttpURLConnection.addRequestProperty
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.writeRequests
fn send_http_request(
    mut conn: Conn,
    method: &str,
    target: &str,
    host_header: &str,
    header_lines: Vec<(String, String)>,
    body: Option<&[u8]>,
) -> io::Result<(ResponseHead, Vec<u8>)> {
    let header_lines: Vec<(String, String)> = header_lines
        .into_iter()
        .filter(|(name, value)| !is_restricted_header(name, value))
        .collect();
    let is_set = |name: &str| {
        header_lines
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(name))
    };
    let mut request = format!("{method} {target} HTTP/1.1\r\n");
    for (name, value) in &header_lines {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    if !is_set("Host") {
        request.push_str(&format!("Host: {host_header}\r\n"));
    }
    if !is_set("Accept") {
        request.push_str("Accept: */*\r\n");
    }
    if !is_set("Connection") {
        request.push_str("Connection: keep-alive\r\n");
    }
    if let Some(body) = body {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    conn.write_all(request.as_bytes())?;
    if let Some(body) = body {
        conn.write_all(body)?;
    }
    // The socket has a send timeout (`http_connect`); this call site retries a flush that fails
    // with an interrupted system call.
    flush_retrying_interrupted_system_calls(&mut conn)?;
    let mut reader = BufReader::new(conn);
    let head = read_response_head(&mut reader).map_err(from_repo_fetch)?;
    let framing = body_framing(&head);
    let mut stream = BodyStream::new(reader, framing);
    let mut content = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = stream.read(&mut buf).map_err(from_repo_fetch)?;
        if n == 0 {
            break;
        }
        content.extend_from_slice(&buf[..n]);
    }
    if head
        .header("content-encoding")
        .is_some_and(|e| e.trim().eq_ignore_ascii_case("gzip"))
    {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&content[..]).read_to_end(&mut decoded)?;
        content = decoded;
    }
    Ok((head, content))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `IOException.getMessage()` of a refused connection: the strerror text of ECONNREFUSED
    /// (the JDK's `Net.connect`: "Connection refused").
    #[test]
    fn java_message_of_an_os_error_is_its_strerror_text() {
        assert_eq!(
            java_message(&io::Error::from_raw_os_error(111)),
            "Connection refused"
        );
    }

    /// An external account with an executable source running `script` (written to `dir`).
    fn executable_account(
        dir: &std::path::Path,
        script: &str,
        output_file: Option<&std::path::Path>,
    ) -> (PluggableAuthCredentialSource, ExternalAccount) {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("exec.sh");
        std::fs::write(&path, format!("#!/bin/bash\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let source = PluggableAuthCredentialSource {
            command: Some(format!("{} probe-arg", path.display())),
            timeout_ms: 5000,
            output_file: output_file.map(|p| p.display().to_string()),
        };
        let account = ExternalAccount {
            audience: PROBE_AUDIENCE.to_string(),
            subject_token_type: "urn:ietf:params:oauth:token-type:jwt".to_string(),
            token_url: "https://sts.googleapis.com/v1/token".to_string(),
            credential_source: ExternalCredentialSource::Executable(source.clone()),
            service_account_impersonation_url: None,
            workforce_pool_user_project: None,
            impersonation_lifetime: 3600,
            metrics_header: String::new(),
        };
        (source, account)
    }

    /// Not in the Java tests (review finding GC-4): the executable's stdin is a pipe that the
    /// parent keeps open and never writes (ProcessBuilder's default `Redirect.PIPE`), so a read
    /// of it waits (here until `read -t 1` times out, exit status above 128) instead of seeing
    /// the server's stdin.
    #[test]
    fn executable_stdin_is_an_open_pipe() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let log = dir.path().join("log");
        let (source, account) = executable_account(
            dir.path(),
            &format!(
                "read -t 1 line; echo \"read=$? stdin=$(readlink /proc/self/fd/0 | cut -d: -f1)\" > {}\necho '{{\"version\":1,\"success\":true,\"token_type\":\"urn:ietf:params:oauth:token-type:jwt\",\"id_token\":\"t\"}}'",
                log.display()
            ),
            None,
        );
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed).unwrap(),
            "t"
        );
        let logged = std::fs::read_to_string(&log).unwrap();
        let status: i32 = logged
            .trim()
            .strip_prefix("read=")
            .and_then(|r| r.split(' ').next())
            .unwrap()
            .parse()
            .unwrap();
        assert!(status > 128, "{logged}");
        assert!(logged.trim().ends_with("stdin=pipe"), "{logged}");
    }

    /// Not in the Java tests: a command that cannot start fails with `ProcessBuilder.start`'s
    /// IOException, unwrapped, with the text the oracle prints (record
    /// ~/.cache/blaze/work/remote-9/gauth-probe-oracle-1223-execstart.out, sha256
    /// 012e996e6c74adaca71a09262c3d3604b8938031f9b8e9758bd9c651427b619a, cases
    /// external-exec-missing and external-exec-noexec, `<base>` being the case's directory).
    #[test]
    fn blaze_only_executable_that_cannot_start_fails_with_the_start_exception() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let (mut source, mut account) = executable_account(dir.path(), "exit 0", None);
        let missing = dir.path().join("no-such-exec");
        source.command = Some(format!("{} probe-arg", missing.display()));
        account.credential_source = ExternalCredentialSource::Executable(source.clone());
        let e = retrieve_executable_subject_token(&source, &account, &allowed).unwrap_err();
        assert_eq!(
            e.to_string(),
            format!(
                "Cannot run program \"{}\": Exec failed, error: 2 (No such file or directory) ",
                missing.display()
            )
        );
        let (source, account) = executable_account(dir.path(), "exit 0", None);
        let script = dir.path().join("exec.sh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = retrieve_executable_subject_token(&source, &account, &allowed).unwrap_err();
        assert_eq!(
            e.to_string(),
            format!(
                "Cannot run program \"{}\": Exec failed, error: 13 (Permission denied) ",
                script.display()
            )
        );
    }

    /// Not in the Java tests: an interrupt of the thread waiting for the executable
    /// (`process.waitFor(timeout)`, PluggableAuthHandler.java:219) is the INTERRUPTED failure
    /// with the InterruptedException's toString(), and the wait clears the interrupt (record
    /// ~/.cache/blaze/work/remote-9/jdk-process-wait/record.txt, sha256
    /// 4062b5b08afec65d2d5781cff24ce5997c58fae169111a56c6868825a329ff50, the `procwait` lines).
    /// The library's text and the cleared flag: scripts/remote/pluggable-auth-probe, case
    /// `interrupt`, record ~/.cache/blaze/work/remote-9/pluggable-auth-probe/record.txt, sha256
    /// c1535ec85c433468d89cad7e99b1e291a971f4f808d44bc3f53e88a06e4c168a, line 1.
    #[test]
    fn blaze_only_interrupt_while_waiting_for_the_executable_is_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let (source, account) = executable_account(dir.path(), "sleep 30", None);
        let thread = blaze_shell::thread_interrupt::ThreadInterrupt::current();
        let interrupter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            thread.interrupt();
        });
        let started = std::time::Instant::now();
        let e = retrieve_executable_subject_token(&source, &account, &allowed).unwrap_err();
        interrupter.join().unwrap();
        assert_eq!(
            e.to_string(),
            "Error code INTERRUPTED: The execution was interrupted: java.lang.InterruptedException."
        );
        // Well before the executable's timeout (5000 ms).
        assert!(
            started.elapsed() < Duration::from_millis(4000),
            "{:?}",
            started.elapsed()
        );
        assert!(!blaze_shell::thread_interrupt::is_current_interrupted());
    }

    /// Not in the Java tests (review 61 G1): an interrupt of the thread waiting for the output
    /// after the executable exited with 0 (`future.get()`, PluggableAuthHandler.java:231) ends
    /// the wait although a child of the executable keeps the output open: INTERRUPTED
    /// (:252-258) with the InterruptedException's toString() (JDK 25.0.1
    /// java/util/concurrent/FutureTask.java:457 FutureTask.awaitDone), and the wait clears the
    /// interrupt. The text is the one the same catch gives for an interrupt of waitFor
    /// (scripts/remote/pluggable-auth-probe case `interrupt`, record
    /// ~/.cache/blaze/work/remote-9/pluggable-auth-probe/record.txt, sha256
    /// c1535ec85c433468d89cad7e99b1e291a971f4f808d44bc3f53e88a06e4c168a, line 1); this wait is
    /// not oracle-checked. The interrupt comes once the executable has been reaped: only the
    /// waiting thread reaps it (`JavaProcess::has_exited`, which `wait_for_millis` calls after
    /// its interruptible wait and then returns at once), so the interrupt can reach only the
    /// wait for the output, not waitFor (:219).
    #[test]
    fn blaze_only_interrupt_while_reading_the_output_is_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let exec_pid_file = dir.path().join("exec-pid");
        let pid_file = dir.path().join("child-pid");
        // The child inherits the output pipe and outlives the executable, which exits with 0.
        let (source, account) = executable_account(
            dir.path(),
            &format!(
                "echo $$ > {}\nsleep 10 &\necho $! > {}\nexit 0",
                exec_pid_file.display(),
                pid_file.display()
            ),
            None,
        );
        let thread = blaze_shell::thread_interrupt::ThreadInterrupt::current();
        let interrupter = std::thread::spawn(move || -> bool {
            // The executable's /proc entry goes when it is reaped (a zombie keeps it until then).
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let reaped = loop {
                let pid = std::fs::read_to_string(&exec_pid_file).unwrap_or_default();
                let pid = pid.trim();
                if !pid.is_empty() && !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                    break true;
                }
                if std::time::Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            thread.interrupt();
            reaped
        });
        let started = std::time::Instant::now();
        let e = retrieve_executable_subject_token(&source, &account, &allowed).unwrap_err();
        let elapsed = started.elapsed();
        let reaped = interrupter.join().unwrap();
        // The child is not the library's to stop (destroy() signals the executable alone); the
        // test stops it.
        if let Ok(pid) = std::fs::read_to_string(&pid_file)
            .unwrap_or_default()
            .trim()
            .parse()
        {
            // SAFETY: kill(2) on the pid of the child this test started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        assert!(reaped, "the executable was not reaped within 5 s");
        assert_eq!(
            e.to_string(),
            "Error code INTERRUPTED: The execution was interrupted: java.lang.InterruptedException."
        );
        // Well before the child ends (10 s).
        assert!(elapsed < Duration::from_millis(4000), "{elapsed:?}");
        assert!(!blaze_shell::thread_interrupt::is_current_interrupted());
    }

    /// Not in the Java tests: an executable past its timeout is destroyed (SIGTERM,
    /// PluggableAuthHandler.java:238) and the failure is TIMEOUT_EXCEEDED. The library's text:
    /// scripts/remote/pluggable-auth-probe, case `timeout`, record
    /// ~/.cache/blaze/work/remote-9/pluggable-auth-probe-timeout/record.txt, sha256
    /// 0f7ebe7af885633e4e41bfb91896c133293f77615aa3e35ec3b777a40929d90f, line 1.
    #[test]
    fn blaze_only_executable_past_its_timeout_is_destroyed() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let pid_file = dir.path().join("pid");
        let (mut source, mut account) = executable_account(
            dir.path(),
            &format!("echo $$ > {}\nexec sleep 30", pid_file.display()),
            None,
        );
        source.timeout_ms = 500;
        account.credential_source = ExternalCredentialSource::Executable(source.clone());
        let e = retrieve_executable_subject_token(&source, &account, &allowed).unwrap_err();
        assert_eq!(
            e.to_string(),
            "Error code TIMEOUT_EXCEEDED: The executable failed to finish within the timeout specified."
        );
        let pid = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .to_string();
        // Gone, or a zombie not yet reaped.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(_) => break,
                Ok(stat)
                    if stat
                        .rsplit(')')
                        .next()
                        .unwrap()
                        .trim_start()
                        .starts_with('Z') =>
                {
                    break;
                }
                Ok(stat) => assert!(
                    std::time::Instant::now() < deadline,
                    "still running: {stat}"
                ),
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Not in the Java tests: the executable credential source, as the oracle runs it
    /// (`scripts/remote/gauth-probe` cases `external-exec` and `external-exec-fail`, compared on
    /// both sides): the variables it gets, its output, the cache of the output file and the
    /// failures with the library's texts.
    #[test]
    fn executable_source_runs_as_the_library_runs_it() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = |name: &str| {
            (name == "GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES").then(|| "1".to_string())
        };
        let log = dir.path().join("log");
        let (source, account) = executable_account(
            dir.path(),
            &format!(
                "{{ echo \"args: $*\"; env | grep ^GOOGLE_EXTERNAL_ACCOUNT_ | sort; }} > {}\necho '  {{\"version\":1,\"success\":true,\"token_type\":\"urn:ietf:params:oauth:token-type:jwt\",\"id_token\":\"exec-token\"}}'\necho ignored >&2",
                log.display()
            ),
            None,
        );
        // Not allowed.
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &|_| None)
                .unwrap_err()
                .to_string(),
            "Error code PLUGGABLE_AUTH_DISABLED: Pluggable Auth executables need to be explicitly allowed to run by setting the GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES environment variable to 1."
        );
        // stderr joins stdout after the JSON, which the parser does not read past.
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed).unwrap(),
            "exec-token"
        );
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            format!(
                "args: probe-arg\nGOOGLE_EXTERNAL_ACCOUNT_AUDIENCE={PROBE_AUDIENCE}\nGOOGLE_EXTERNAL_ACCOUNT_INTERACTIVE=0\nGOOGLE_EXTERNAL_ACCOUNT_TOKEN_TYPE=urn:ietf:params:oauth:token-type:jwt\n"
            )
        );
        // A failure answer, an exit code, an output that is not JSON.
        let (source, account) = executable_account(
            dir.path(),
            "echo '{\"version\":1,\"success\":false,\"code\":\"401\",\"message\":\"probe failure\"}'",
            None,
        );
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed)
                .unwrap_err()
                .to_string(),
            "Error code 401: probe failure"
        );
        let (source, account) = executable_account(dir.path(), "exit 3", None);
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed)
                .unwrap_err()
                .to_string(),
            "Error code EXIT_CODE: The executable failed with exit code 3."
        );
        let (source, account) = executable_account(dir.path(), "echo not json", None);
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed)
                .unwrap_err()
                .to_string(),
            "Error code INVALID_RESPONSE: The executable returned an invalid response: not json."
        );
        // A valid output file is used without running the executable (which would fail).
        let output = dir.path().join("out.json");
        let expiration = current_time_millis() / 1000 + 3600;
        std::fs::write(
            &output,
            format!(
                "{{\"version\":1,\"success\":true,\"token_type\":\"urn:ietf:params:oauth:token-type:jwt\",\"id_token\":\"cached-token\",\"expiration_time\":{expiration}}}"
            ),
        )
        .unwrap();
        let (source, account) = executable_account(dir.path(), "exit 9", Some(&output));
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed).unwrap(),
            "cached-token"
        );
        // A malformed output file.
        std::fs::write(&output, "{").unwrap();
        assert_eq!(
            retrieve_executable_subject_token(&source, &account, &allowed)
                .unwrap_err()
                .to_string(),
            "Error code INVALID_OUTPUT_FILE: The output_file specified contains an invalid or malformed response.java.lang.IllegalArgumentException: "
        );
    }

    /// Not in the Java tests: the subject token of an AWS credential source with the region and
    /// the security credentials in the environment, byte for byte the oracle's
    /// (`scripts/remote/gauth-probe` case `external-aws`, the STS request's `subject_token`)
    /// for the same `x-amz-date`: the canonical headers in Java's `HashMap` order, the SigV4
    /// signature, the JSON as Gson writes it and `URLEncoder.encode`.
    #[test]
    fn aws_subject_token_is_the_oracles() {
        const ORACLE: &str = "%7B%22headers%22%3A%5B%7B%22key%22%3A%22host%22%2C%22value%22%3A%22sts.us-east-1.amazonaws.com%22%7D%2C%7B%22key%22%3A%22x-amz-date%22%2C%22value%22%3A%2220261204T043749Z%22%7D%2C%7B%22key%22%3A%22x-amz-security-token%22%2C%22value%22%3A%22probe-aws-session%22%7D%2C%7B%22key%22%3A%22x-goog-cloud-target-resource%22%2C%22value%22%3A%22%2F%2Fiam.googleapis.com%2Fprojects%2F123456%2Flocations%2Fglobal%2FworkloadIdentityPools%2Fprobe-pool%2Fproviders%2Fprobe-provider%22%7D%2C%7B%22key%22%3A%22Authorization%22%2C%22value%22%3A%22AWS4-HMAC-SHA256+Credential%3DAKIDPROBE%2F20261204%2Fus-east-1%2Fsts%2Faws4_request%2C+SignedHeaders%3Dhost%3Bx-amz-date%3Bx-amz-security-token%3Bx-goog-cloud-target-resource%2C+Signature%3D57c1c6c3e7eb072c7d87ab457d5c1cbec5b1a9350aeb253283308cb20c79e2a0%22%7D%2C%7B%22key%22%3A%22x-goog-cloud-target-resource%22%2C%22value%22%3A%22%2F%2Fiam.googleapis.com%2Fprojects%2F123456%2Flocations%2Fglobal%2FworkloadIdentityPools%2Fprobe-pool%2Fproviders%2Fprobe-provider%22%7D%5D%2C%22method%22%3A%22POST%22%2C%22url%22%3A%22https%3A%2F%2Fsts.us-east-1.amazonaws.com%3FAction%3DGetCallerIdentity%26Version%3D2011-06-15%22%7D";
        let env = |name: &str| -> Option<String> {
            match name {
                "AWS_REGION" => Some("us-east-1".to_string()),
                "AWS_ACCESS_KEY_ID" => Some("AKIDPROBE".to_string()),
                "AWS_SECRET_ACCESS_KEY" => Some("probe-aws-secret".to_string()),
                "AWS_SESSION_TOKEN" => Some("probe-aws-session".to_string()),
                _ => None,
            }
        };
        let source = AwsCredentialSource {
            region_url: None,
            url: None,
            regional_credential_verification_url: Some(
                "https://sts.{region}.amazonaws.com?Action=GetCallerIdentity&Version=2011-06-15"
                    .to_string(),
            ),
            imdsv2_session_token_url: None,
        };
        let token =
            retrieve_aws_subject_token(&source, PROBE_AUDIENCE, Some("20261204T043749Z"), &env)
                .unwrap();
        assert_eq!(token, ORACLE);
        assert_eq!(aws_x_amz_date(1_796_359_069_000), "20261204T043749Z");
    }

    /// Not in the Java tests: `AwsCredentialSource`'s checks.
    #[test]
    fn aws_credential_source_refuses_what_the_library_refuses() {
        let source = |json: &str| {
            let map: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(json).unwrap();
            aws_credential_source(&map).err().map(|e| e.to_string())
        };
        assert_eq!(
            source(r#"{"environment_id": "aws1"}"#).as_deref(),
            Some(
                "A regional_cred_verification_url representing the GetCallerIdentity action URL must be specified."
            )
        );
        assert_eq!(
            source(r#"{"environment_id": "awsx", "regional_cred_verification_url": "u"}"#)
                .as_deref(),
            Some("Invalid AWS environment ID.")
        );
        assert_eq!(
            source(r#"{"environment_id": "aws2", "regional_cred_verification_url": "u"}"#)
                .as_deref(),
            Some("AWS version 2 is not supported in the current build.")
        );
        assert_eq!(
            source(r#"{"environment_id": "aws1", "regional_cred_verification_url": "u"}"#),
            None
        );
    }

    /// Not in the Java tests: `gdch_service_account` (`scripts/remote/gauth-probe` case `gdch`:
    /// the oracle crashes with this NullPointerException when its HTTP cache check asks for
    /// the request metadata).
    #[test]
    fn gdch_credentials_fail_as_the_library_does() {
        let Some(key) = service_account_key("") else {
            eprintln!("openssl is not available");
            return;
        };
        let sa: serde_json::Value = serde_json::from_str(&key).unwrap();
        let pem = sa["private_key"].as_str().unwrap();
        let gdch = |extra: &str| {
            format!(
                r#"{{"type": "gdch_service_account", "format_version": "1", "project": "p",
                    "private_key_id": "k", "private_key": {}, "name": "n",
                    "token_uri": "http://127.0.0.1:1/token"{extra}}}"#,
                serde_json::to_string(pem).unwrap()
            )
        };
        let credentials = from_stream(gdch("").as_bytes()).unwrap();
        let error = credentials
            .request_metadata_for_uri(Some(&JavaUri::create("http://127.0.0.1:2/").unwrap()))
            .unwrap_err();
        assert_eq!(
            (error.to_string(), google_json::is_runtime_exception(&error)),
            (
                "Audience are not configured for GDCH service account. Specify the audience by calling createWithGDCHAudience.".to_string(),
                true
            )
        );
        let error = |json: &str| from_stream(json.as_bytes()).err().unwrap().to_string();
        assert_eq!(
            error(r#"{"type": "gdch_service_account", "format_version": "1"}"#),
            "Error reading GDCH service account credential from JSON, project is misconfigured."
        );
        assert_eq!(
            error(&gdch("").replace(r#""format_version": "1""#, r#""format_version": "2""#)),
            "Only format version 1 is supported."
        );
        assert_eq!(
            error(&gdch(r#", "ca_cert_path": "/nonexistent/ca.pem""#)),
            "Error reading certificate file from CA cert path, value '/nonexistent/ca.pem': /nonexistent/ca.pem (No such file or directory)"
        );
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.pem");
        std::fs::write(&bad, "not a certificate").unwrap();
        assert_eq!(
            error(&gdch(&format!(r#", "ca_cert_path": "{}""#, bad.display()))),
            "Error initiating transport with certificate stream."
        );
    }

    /// Not in the Java tests: an external account file without an audience fails in the
    /// builder's `checkNotNull(audience)`, a `NullPointerException` without a message: its
    /// `toString()` is the class alone, its message concatenated "null".
    /// `GoogleAuthUtils.newGoogleCredentialsFromFile` reports it as "Failed to init auth
    /// credentials: null" (oracle record gauth-probe-oracle-1223-noaud, case external-noaud),
    /// which google_auth_utils_test
    /// `blaze_only_external_account_without_audience_fails_to_init_the_credentials` checks.
    #[test]
    fn blaze_only_external_account_without_audience_fails_without_a_message() {
        let json = r#"{"type": "external_account",
            "subject_token_type": "urn:ietf:params:oauth:token-type:jwt",
            "token_url": "https://127.0.0.1:1/token",
            "credential_source": {"file": "/nonexistent/subject-token"}}"#;
        let error = from_stream(json.as_bytes()).err().unwrap();
        let runtime = google_json::as_runtime_exception(&error).expect("a runtime exception");
        assert_eq!(
            (runtime.to_java_string(), runtime.message.clone()),
            ("java.lang.NullPointerException".to_string(), None)
        );
        assert_eq!(error.to_string(), "null");
    }

    /// Not in the Java tests: `external_account_authorized_user`. The request is the oracle's
    /// (`scripts/remote/gauth-probe` case `external-user`, compared there on both sides); a
    /// refresh token in the answer replaces the one held, so the next refresh sends it.
    #[test]
    fn external_account_authorized_user_refreshes_and_rotates_its_token() {
        let (port, server) = fake_server(vec![
            r#"{"access_token":"eau-1","expires_in":3600,"refresh_token":"rotated-token"}"#
                .to_string(),
            r#"{"access_token":"eau-2","expires_in":3600}"#.to_string(),
        ]);
        let json = format!(
            r#"{{"type": "external_account_authorized_user", "refresh_token": "probe-refresh-token",
                "token_url": "http://127.0.0.1:{port}/v1/oauthtoken", "client_id": "probe-client",
                "client_secret": "probe-secret", "quota_project_id": "eau-quota"}}"#
        );
        let credentials = from_stream(json.as_bytes()).unwrap();
        assert_eq!(
            credentials.refresh_access_token().unwrap().token_value,
            "eau-1"
        );
        assert_eq!(
            credentials.refresh_access_token().unwrap().token_value,
            "eau-2"
        );
        let requests = server.join().unwrap();
        let head = |body: &str| {
            vec![
                "POST /v1/oauthtoken HTTP/1.1".to_string(),
                "Accept-Encoding: gzip".to_string(),
                "Authorization: Basic cHJvYmUtY2xpZW50OnByb2JlLXNlY3JldA==".to_string(),
                "User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)".to_string(),
                "Content-Type: application/x-www-form-urlencoded; charset=UTF-8".to_string(),
                "Accept: */*".to_string(),
                "Connection: keep-alive".to_string(),
                format!("Content-Length: {}", body.len()),
            ]
        };
        let first = "grant_type=refresh_token&refresh_token=probe-refresh-token";
        let second = "grant_type=refresh_token&refresh_token=rotated-token";
        assert_eq!(
            requests,
            vec![
                (head(first), first.to_string()),
                (head(second), second.to_string())
            ]
        );
        // The constructor's check.
        let error = from_stream(
            br#"{"type": "external_account_authorized_user", "refresh_token": "r", "token_url": "http://x", "client_id": " "}"#,
        )
        .err()
        .unwrap();
        assert_eq!(
            (error.to_string(), google_json::is_runtime_exception(&error)),
            (
                "ExternalAccountAuthorizedUserCredentials must be initialized with an access token or fields to enable refresh: ('refresh_token', 'token_url', 'client_id', 'client_secret').".to_string(),
                true
            )
        );
    }

    /// GC-2, GC-3: the oracle's messages for bad key files (`scripts/remote/gauth-badkey-probe`,
    /// `~/.cache/blaze/work/remote-9/badkey-oracle*.txt`) after "Failed to init auth
    /// credentials: ", and whether each is a runtime exception (which
    /// `DefaultCredentialsProvider` does not wrap).
    #[test]
    fn from_stream_fails_with_the_librarys_texts() {
        const SEE: &str =
            "\nSee https://github.com/google/gson/blob/main/Troubleshooting.md#malformed-json";
        let cce = |class: &str| {
            format!(
                "class {class} cannot be cast to class java.lang.String ({class} and java.lang.String are in module java.base of loader 'bootstrap')"
            )
        };
        let not_recognized = |value: &str| {
            format!(
                "Error reading credentials from stream, 'type' value '{value}' not recognized. Valid values are 'authorized_user', 'service_account', 'gdch_service_account', 'external_account', 'external_account_authorized_user', 'impersonated_service_account'."
            )
        };
        let no_type = "Error reading credentials from stream, 'type' field not specified.";
        let npe = "Cannot invoke \"com.google.api.client.json.JsonToken.ordinal()\" because \"token\" is null";
        let rows: Vec<(&[u8], String, bool)> = vec![
            (b"[1]", String::new(), true),
            (b"1", String::new(), true),
            (b"null", no_type.to_string(), false),
            (b"", "no JSON input found".to_string(), true),
            (b"{", String::new(), true),
            (
                b"nonsense",
                format!("Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 1 path ${SEE}"),
                false,
            ),
            (
                br#"{"type":"service_account",}"#,
                format!("Expected name at line 1 column 28 path $.type{SEE}"),
                false,
            ),
            (b"{} {}", no_type.to_string(), false),
            (br#"{"a":1}"#, no_type.to_string(), false),
            (br#"{"type":1}"#, cce("java.math.BigDecimal"), true),
            (br#"{"type":true}"#, cce("java.lang.Boolean"), true),
            (br#"{"type":[]}"#, cce("java.util.ArrayList"), true),
            (
                br#"{"type":{}}"#,
                "class com.google.api.client.util.ArrayMap cannot be cast to class java.lang.String (com.google.api.client.util.ArrayMap is in unnamed module of loader 'app'; java.lang.String is in module java.base of loader 'bootstrap')".to_string(),
                true,
            ),
            (br#"{"type":null}"#, cce("java.lang.Object"), true),
            (br#"{"type":NULL}"#, cce("java.lang.Object"), true),
            (br#"{"type":"x"}"#, not_recognized("x"), false),
            (br#"{"type":"x""#, not_recognized("x"), false),
            (b"\xef\xbb\xbf{\"type\":\"x\"}", not_recognized("x"), false),
            (b"{\"type\":\"\xff\"}", not_recognized("\u{fffd}"), false),
            (br#"{"type":"#, npe.to_string(), true),
            (br#"{"a":1e9999999999}"#, "key a".to_string(), true),
            (
                br#"{"type":"external_account"}"#,
                "Cannot invoke \"java.util.Map.containsKey(Object)\" because \"credentialSource\" is null".to_string(),
                true,
            ),
            (
                br#"{"type":"service_account","client_id":"1","client_email":1,"private_key":"x","private_key_id":"k"}"#,
                cce("java.math.BigDecimal"),
                true,
            ),
        ];
        for (content, message, runtime) in rows {
            let Err(e) = from_stream(content) else {
                panic!("accepted {:?}", String::from_utf8_lossy(content));
            };
            assert_eq!(
                (e.to_string(), google_json::is_runtime_exception(&e)),
                (message, runtime),
                "{:?}",
                String::from_utf8_lossy(content)
            );
        }
    }

    /// A service-account key made for the test (a 2048-bit RSA key from `ring`'s test vectors
    /// is not at hand, so `openssl` makes one), with its token server on a closed local port: a
    /// token request fails the test.
    fn service_account_key(extra: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let pem = dir.path().join("key.pem");
        let status = std::process::Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
            ])
            .arg(&pem)
            .stderr(std::process::Stdio::null())
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
        let pem = std::fs::read_to_string(&pem).unwrap();
        Some(format!(
            r#"{{"type": "service_account", "project_id": "p", "private_key_id": "kid-1",
                "private_key": {}, "client_email": "sa@p.iam.gserviceaccount.com",
                "client_id": "1", "token_uri": "http://127.0.0.1:1/token"{extra}}}"#,
            serde_json::to_string(&pem).unwrap()
        ))
    }

    fn jwt_parts(header_value: &str) -> (String, serde_json::Value, String) {
        use base64::Engine as _;
        let jwt = header_value.strip_prefix("Bearer ").unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        let decode = |s: &str| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(s)
                .unwrap()
        };
        let payload = String::from_utf8(decode(parts[1])).unwrap();
        (
            String::from_utf8(decode(parts[0])).unwrap(),
            serde_json::from_str(&payload).unwrap(),
            payload,
        )
    }

    /// Not in the Java tests (GC-1): a service account without scopes signs its own JWT for the
    /// request's `scheme://host/` (`getRequestMetadataForGdu` → `getRequestMetadataWithSelfSignedJwt`),
    /// with no token request; the oracle's JWTs (`scripts/remote/gauth-probe` cases
    /// `sa-noscope`, `sa-noscope-grpc`) have these claims in this order.
    #[test]
    fn service_account_without_scopes_signs_a_jwt_for_the_uri() {
        let Some(key) = service_account_key("") else {
            eprintln!("openssl is not available");
            return;
        };
        let credentials = from_stream(key.as_bytes()).unwrap();
        let uri = JavaUri::create("https://cache.example:8443/build.bazel.Service?x=1").unwrap();
        let metadata = credentials.request_metadata_for_uri(Some(&uri)).unwrap();
        assert_eq!(metadata.keys().collect::<Vec<_>>(), vec!["Authorization"]);
        let (header, claims, payload) = jwt_parts(&metadata["Authorization"][0]);
        assert_eq!(header, r#"{"alg":"RS256","kid":"kid-1","typ":"JWT"}"#);
        let iat = claims["iat"].as_i64().unwrap();
        assert_eq!(claims["exp"].as_i64().unwrap() - iat, 3600);
        assert_eq!(
            payload,
            format!(
                r#"{{"aud":"https://cache.example/","exp":{},"iat":{iat},"iss":"sa@p.iam.gserviceaccount.com","sub":"sa@p.iam.gserviceaccount.com"}}"#,
                iat + 3600
            )
        );
        // No URI and no scopes: the library's error.
        assert_eq!(
            credentials
                .request_metadata_for_uri(None)
                .unwrap_err()
                .to_string(),
            "Scopes and uri are not configured for service account. Specify the scopes by calling createScoped or passing scopes to constructor or providing uri to getRequestMetadata."
        );
    }

    /// Not in the Java tests (GC-1): a key of another universe signs a JWT with the scopes as a
    /// claim and no audience, made once per credentials (`selfSignedJwtCredentialsWithScope`) and
    /// so the same JWT for every request; the quota project follows `Authorization` in the
    /// `HashMap` order Java gives (`[Authorization, x-goog-user-project]`).
    #[test]
    fn service_account_of_another_universe_reuses_its_scoped_jwt() {
        let Some(key) =
            service_account_key(r#", "universe_domain": "example.com", "quota_project_id": "q-1""#)
        else {
            eprintln!("openssl is not available");
            return;
        };
        let credentials = from_stream(key.as_bytes())
            .unwrap()
            .create_scoped(&[CLOUD_PLATFORM_SCOPE.to_string()]);
        let first = credentials
            .request_metadata_for_uri(Some(&JavaUri::create("http://127.0.0.1:9/").unwrap()))
            .unwrap();
        assert_eq!(
            first.keys().collect::<Vec<_>>(),
            vec!["Authorization", "x-goog-user-project"]
        );
        assert_eq!(first["x-goog-user-project"], vec!["q-1".to_string()]);
        let (_, claims, payload) = jwt_parts(&first["Authorization"][0]);
        let iat = claims["iat"].as_i64().unwrap();
        assert_eq!(
            payload,
            format!(
                r#"{{"exp":{},"iat":{iat},"iss":"sa@p.iam.gserviceaccount.com","sub":"sa@p.iam.gserviceaccount.com","scope":"https://www.googleapis.com/auth/cloud-platform"}}"#,
                iat + 3600
            )
        );
        std::thread::sleep(Duration::from_millis(1100));
        let second = credentials
            .request_metadata_for_uri(Some(&JavaUri::create("https://other.example/").unwrap()))
            .unwrap();
        assert_eq!(first["Authorization"], second["Authorization"]);
    }

    /// Not in the Java tests: `JwtCredentials.shouldRefresh()`, a new JWT once less than five
    /// minutes of the last one remain.
    #[test]
    fn jwt_credentials_sign_again_within_the_clock_skew() {
        let Some(key) = service_account_key("") else {
            eprintln!("openssl is not available");
            return;
        };
        let credentials = from_stream(key.as_bytes()).unwrap();
        let Kind::ServiceAccount { private_key, .. } = &credentials.kind else {
            panic!("not a service account");
        };
        let now = current_time_millis() / 1000;
        let jwt = |expiry: i64| JwtCredentials {
            private_key: private_key.clone(),
            private_key_id: "kid-1".to_string(),
            claims: JwtClaims {
                audience: Some("https://x/".to_string()),
                issuer: "i".to_string(),
                subject: "s".to_string(),
                scope: None,
            },
            state: Mutex::new(Some(("old".to_string(), expiry))),
        };
        let fresh = jwt(now + 301);
        assert_eq!(
            fresh.get_request_metadata().unwrap()["Authorization"],
            vec!["Bearer old".to_string()]
        );
        let stale = jwt(now + 299);
        assert_ne!(
            stale.get_request_metadata().unwrap()["Authorization"],
            vec!["Bearer old".to_string()]
        );
        // S4: no secret in a Debug.
        let text = format!("{stale:?} {:?}", credentials.access_token());
        assert!(!text.contains("old") && !text.contains("PRIVATE"), "{text}");
        let token = AccessToken {
            token_value: "secret-token".to_string(),
            expiration_time_millis: None,
        };
        assert!(!format!("{token:?}").contains("secret-token"));
    }

    /// A local HTTP server for the token tests: answers `answers.len()` requests in turn and
    /// returns each request's head lines (without `Host`, which names the fake) and body.
    fn fake_server(
        answers: Vec<String>,
    ) -> (u16, std::thread::JoinHandle<Vec<(Vec<String>, String)>>) {
        use std::io::{BufRead as _, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for answer in answers {
                let (socket, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
                let mut head = Vec::new();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim_end().to_string();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = value.parse().unwrap();
                    }
                    if !line.starts_with("Host: ") {
                        head.push(line);
                    }
                }
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                let mut socket = socket;
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=UTF-8\r\nContent-Length: {}\r\n\r\n",
                    answer.len()
                )
                .unwrap();
                socket.write_all(answer.as_bytes()).unwrap();
                requests.push((head, String::from_utf8(body).unwrap()));
            }
            requests
        });
        (port, handle)
    }

    const PROBE_AUDIENCE: &str = "//iam.googleapis.com/projects/123456/locations/global/workloadIdentityPools/probe-pool/providers/probe-provider";

    /// The `external_account` file of `scripts/remote/gauth-probe`'s external cases, read, then
    /// pointed at a local plain-HTTP fake: the library requires https URLs, which only the
    /// oracle's run can serve here (its JVM trusts the run's CA).
    fn external_credentials(
        credential_source: &str,
        extra: &str,
        port: u16,
    ) -> Arc<GoogleCredentials> {
        let json = format!(
            r#"{{"type": "external_account", "audience": "{PROBE_AUDIENCE}",
                "subject_token_type": "urn:ietf:params:oauth:token-type:jwt",
                "token_url": "https://localhost:1/v1/token",
                "credential_source": {{{credential_source}}},
                "quota_project_id": "ext-quota"{extra}}}"#
        );
        let credentials = from_stream(json.as_bytes()).unwrap();
        let Kind::External(account) = &credentials.kind else {
            panic!("not an external account");
        };
        let local =
            |url: &str| url.replace("https://localhost:1/", &format!("http://127.0.0.1:{port}/"));
        let account = ExternalAccount {
            token_url: local(&account.token_url),
            service_account_impersonation_url: account
                .service_account_impersonation_url
                .as_deref()
                .map(local),
            ..(**account).clone()
        };
        GoogleCredentials::with(
            Kind::External(Arc::new(account)),
            credentials.scopes.clone(),
            credentials.quota_project_id.clone(),
            None,
        )
    }

    const STS_ANSWER: &str = r#"{"access_token":"sts-1","issued_token_type":"urn:ietf:params:oauth:token-type:access_token","token_type":"Bearer","expires_in":3600}"#;

    fn sts_head(metrics: &str, body: &str) -> Vec<String> {
        vec![
            "POST /v1/token HTTP/1.1".to_string(),
            "Accept-Encoding: gzip".to_string(),
            "User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)".to_string(),
            format!("x-goog-api-client: gl-java/25.0.2 auth/1.24.1 google-byoid-sdk {metrics}"),
            "Content-Type: application/x-www-form-urlencoded; charset=UTF-8".to_string(),
            "Accept: */*".to_string(),
            "Connection: keep-alive".to_string(),
            format!("Content-Length: {}", body.len()),
        ]
    }

    fn sts_body(subject_token: &str) -> String {
        format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange&subject_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Ajwt&subject_token={subject_token}&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcloud-platform&requested_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Aaccess_token&audience=%2F%2Fiam.googleapis.com%2Fprojects%2F123456%2Flocations%2Fglobal%2FworkloadIdentityPools%2Fprobe-pool%2Fproviders%2Fprobe-provider"
        )
    }

    /// Not in the Java tests: the STS request of an `external_account` file with a text
    /// subject-token file, as the oracle sent it (`scripts/remote/gauth-probe` case `external`):
    /// the file's newline is part of the token.
    #[test]
    fn external_account_file_source_request_is_the_libraries() {
        let dir = tempfile::tempdir().unwrap();
        let token_file = dir.path().join("subject-token.txt");
        std::fs::write(&token_file, "probe-subject-token\n").unwrap();
        let (port, server) = fake_server(vec![STS_ANSWER.to_string()]);
        let credentials =
            external_credentials(&format!(r#""file": "{}""#, token_file.display()), "", port);
        let token = credentials.refresh_access_token().unwrap();
        assert_eq!(token.token_value, "sts-1");
        let requests = server.join().unwrap();
        let body = sts_body("probe-subject-token%0A");
        assert_eq!(
            requests,
            vec![(
                sts_head(
                    "source/file sa-impersonation/false config-lifetime/false",
                    &body
                ),
                body
            )]
        );
        assert_eq!(
            credentials.metadata(&token).get("x-goog-user-project"),
            Some(&vec!["ext-quota".to_string()])
        );
    }

    /// Not in the Java tests: a JSON subject-token file and a service account to impersonate
    /// (`scripts/remote/gauth-probe` case `external-imp`): the STS request, then the IAM call
    /// with the STS token and the file's quota project.
    #[test]
    fn external_account_impersonation_requests_are_the_libraries() {
        let dir = tempfile::tempdir().unwrap();
        let token_file = dir.path().join("subject-token.json");
        std::fs::write(
            &token_file,
            r#"{"id_token": "probe-json-subject-token", "other": 1}"#,
        )
        .unwrap();
        let (port, server) = fake_server(vec![
            STS_ANSWER.to_string(),
            r#"{"accessToken":"imp-1","expireTime":"2099-01-01T00:00:00Z"}"#.to_string(),
        ]);
        let credentials = external_credentials(
            &format!(
                r#""file": "{}", "format": {{"type": "json", "subject_token_field_name": "id_token"}}"#,
                token_file.display()
            ),
            r#", "service_account_impersonation_url": "https://localhost:1/v1/projects/-/serviceAccounts/target@probe-project.iam.gserviceaccount.com:generateAccessToken",
                "service_account_impersonation": {"token_lifetime_seconds": 1200}"#,
            port,
        );
        let token = credentials.refresh_access_token().unwrap();
        assert_eq!(token.token_value, "imp-1");
        let requests = server.join().unwrap();
        let body = sts_body("probe-json-subject-token");
        let iam_body = r#"{"delegates":[],"scope":["https://www.googleapis.com/auth/cloud-platform"],"lifetime":"1200s"}"#;
        assert_eq!(
            requests,
            vec![
                (
                    sts_head("source/file sa-impersonation/true config-lifetime/true", &body),
                    body
                ),
                (
                    vec![
                        "POST /v1/projects/-/serviceAccounts/target@probe-project.iam.gserviceaccount.com:generateAccessToken HTTP/1.1".to_string(),
                        "Accept-Encoding: gzip".to_string(),
                        "Authorization: Bearer sts-1".to_string(),
                        "User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)".to_string(),
                        "x-goog-user-project: ext-quota".to_string(),
                        "Content-Type: application/json; charset=UTF-8".to_string(),
                        "Accept: */*".to_string(),
                        "Connection: keep-alive".to_string(),
                        format!("Content-Length: {}", iam_body.len()),
                    ],
                    iam_body.to_string()
                ),
            ]
        );
    }

    /// Not in the Java tests: a URL credential source with a header
    /// (`scripts/remote/gauth-probe` case `external-url`): the GET with the header's name in
    /// lower case, then the STS request.
    #[test]
    fn external_account_url_source_requests_are_the_libraries() {
        let (port, server) = fake_server(vec![
            "url-subject-token".to_string(),
            STS_ANSWER.to_string(),
        ]);
        let credentials = external_credentials(
            r#""url": "http://127.0.0.1:1/subject", "headers": {"Metadata": "True"}"#,
            "",
            port,
        );
        // The URL of the source is not rewritten by external_credentials: point it here.
        let Kind::External(account) = &credentials.kind else {
            panic!("not an external account");
        };
        let mut account = (**account).clone();
        account.credential_source =
            ExternalCredentialSource::IdentityPool(IdentityPoolCredentialSource {
                location: SubjectTokenLocation::Url(
                    format!("http://127.0.0.1:{port}/subject"),
                    vec![(
                        "Metadata".to_string(),
                        google_json::JavaJson::String("True".to_string()),
                    )],
                ),
                subject_token_field_name: None,
            });
        let credentials = GoogleCredentials::with(
            Kind::External(Arc::new(account)),
            credentials.scopes.clone(),
            credentials.quota_project_id.clone(),
            None,
        );
        let token = credentials.refresh_access_token().unwrap();
        assert_eq!(token.token_value, "sts-1");
        let requests = server.join().unwrap();
        let body = sts_body("url-subject-token");
        assert_eq!(
            requests,
            vec![
                (
                    vec![
                        "GET /subject HTTP/1.1".to_string(),
                        "Accept-Encoding: gzip".to_string(),
                        "User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)".to_string(),
                        "metadata: True".to_string(),
                        "Accept: */*".to_string(),
                        "Connection: keep-alive".to_string(),
                    ],
                    String::new()
                ),
                (
                    sts_head(
                        "source/url sa-impersonation/false config-lifetime/false",
                        &body
                    ),
                    body
                ),
            ]
        );
    }

    /// Not in the Java tests: what the constructors refuse, with the library's text.
    #[test]
    fn external_account_from_json_refuses_what_the_library_refuses() {
        let error = |credential_source: &str, extra: &str, token_url: &str| {
            let json = format!(
                r#"{{"type": "external_account", "audience": "{PROBE_AUDIENCE}",
                    "subject_token_type": "urn:ietf:params:oauth:token-type:jwt",
                    "token_url": "{token_url}",
                    "credential_source": {{{credential_source}}}{extra}}}"#
            );
            match from_stream(json.as_bytes()) {
                Ok(_) => panic!("accepted {json}"),
                Err(e) => e.to_string(),
            }
        };
        let https = "https://sts.googleapis.com/v1/token";
        assert_eq!(
            error(r#""file": "/x""#, "", "http://127.0.0.1/v1/token"),
            "The provided token URL is invalid."
        );
        assert_eq!(
            error(r#""file": "/x", "url": "https://x""#, "", https),
            "Only one credential source type can be set, either file or url."
        );
        assert_eq!(
            error("", "", https),
            "Missing credential source file location or URL. At least one must be specified."
        );
        assert_eq!(
            error(r#""file": "/x", "format": {"type": "json"}"#, "", https),
            "When specifying a JSON credential type, the subject_token_field_name must be set."
        );
        assert_eq!(
            error(r#""file": "/x", "format": {"type": "xml"}"#, "", https),
            "Invalid credential source format type: xml."
        );
        assert_eq!(
            error(
                r#""file": "/x""#,
                r#", "service_account_impersonation": {"token_lifetime_seconds": 300}"#,
                https
            ),
            "The \"token_lifetime_seconds\" field must be between 600 and 43200 seconds."
        );
        assert_eq!(
            error(
                r#""file": "/x""#,
                r#", "service_account_impersonation": {"token_lifetime_seconds": "soon"}"#,
                https
            ),
            "Value of \"token_lifetime_seconds\" field could not be parsed into an integer."
        );
        assert_eq!(
            error(
                r#""file": "/x""#,
                r#", "workforce_pool_user_project": "p""#,
                https
            ),
            "The workforce_pool_user_project parameter should only be provided for a Workforce Pool configuration."
        );
        assert_eq!(
            error(
                r#""file": "/x""#,
                r#", "service_account_impersonation_url": "http://x/serviceAccounts/a:generateAccessToken""#,
                https
            ),
            "The provided service account impersonation URL is invalid."
        );
    }

    /// Not in the Java tests: the subject-token file errors, rethrown with one message.
    #[test]
    fn external_account_subject_token_file_errors() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.txt");
        let source = IdentityPoolCredentialSource {
            location: SubjectTokenLocation::File(missing.display().to_string()),
            subject_token_field_name: None,
        };
        assert_eq!(
            retrieve_subject_token(&source).unwrap_err().to_string(),
            format!(
                "Invalid credential location. The file at {} does not exist.",
                missing.display()
            )
        );
        let json = dir.path().join("token.json");
        std::fs::write(&json, r#"{"other": "x"}"#).unwrap();
        let source = IdentityPoolCredentialSource {
            location: SubjectTokenLocation::File(json.display().to_string()),
            subject_token_field_name: Some("id_token".to_string()),
        };
        assert_eq!(
            retrieve_subject_token(&source).unwrap_err().to_string(),
            "Error when attempting to read the subject token from the credential file."
        );
    }

    /// Not in the Java tests: `isWorkforcePoolConfiguration`, the STS error text and the
    /// `HashMap` order of the URL source's headers.
    #[test]
    fn external_account_helpers_follow_the_library() {
        assert!(is_workforce_pool_configuration(
            "//iam.googleapis.com/locations/global/workforcePools/pool/providers/provider"
        ));
        assert!(!is_workforce_pool_configuration(PROBE_AUDIENCE));
        assert_eq!(
            oauth_exception_from_response(
                br#"{"error":"invalid_grant","error_description":"bad token","error_uri":"https://x"}"#
            )
            .to_string(),
            "Error code invalid_grant: bad token - https://x"
        );
        assert_eq!(
            oauth_exception_from_response(br#"{"error":"invalid_request"}"#).to_string(),
            "Error code invalid_request"
        );
        // The names not declared by HttpHeaders are lower case, in the order given (the
        // HashMap's order is the credential source's, see identity_pool_credential_source).
        let pair = |k: &str| (k.to_string(), google_json::JavaJson::String(String::new()));
        let line = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(
            url_source_headers(&[pair("b"), pair("A")])
                .unwrap()
                .serialize(),
            vec![
                line("Accept-Encoding", "gzip"),
                line("b", ""),
                line("a", "")
            ]
        );
    }

    /// Not in the Java tests: the URL credential source's request with headers of every JSON
    /// type, names `HttpHeaders` declares and names `HttpURLConnection` restricts, as the
    /// oracle sends it (`scripts/remote/gauth-probe` case `external-url-hdr`, token endpoint's
    /// log): the declared fields sorted, the others lower case in the `HashMap`'s order, numbers
    /// as `BigDecimal.toString`, lists one header per element, nulls skipped, `Host` and
    /// `Sec-*` dropped, `Connection: close` kept, no default `Accept`.
    #[test]
    fn url_source_headers_as_the_library_and_the_jdk_send_them() {
        use std::io::BufRead as _;
        let source = br#"{"url": "http://127.0.0.1:1/subject", "headers": {"Metadata": "True", "X-Num": 1.50, "X-Exp": 1e-7, "X-Big": 12e2, "X-Arr": ["a", 2, true, null], "X-Obj": {"k": 1e3, "j": [1]}, "X-Null": null, "Accept": "text/plain", "Host": "evil", "Connection": "close", "Sec-Probe": "s", "User-Agent": "probe-ua", "If-Match": ["m1", "m2"], "x-bool": false}}"#;
        let raw = google_json::parse_generic_json(source).unwrap();
        let map: serde_json::Map<String, serde_json::Value> =
            raw.iter().map(|(k, v)| (k.clone(), v.to_serde())).collect();
        let credential_source = identity_pool_credential_source(&map, Some(&raw)).unwrap();
        let SubjectTokenLocation::Url(_, headers) = &credential_source.location else {
            panic!("a url source");
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                request.push_str(&line);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            request
        });
        let url = JavaUri::create(&format!("http://127.0.0.1:{port}/subject")).unwrap();
        let (head, content) = http_request_with_client_headers(
            "GET",
            &url,
            url_source_headers(headers).unwrap(),
            None,
            DEFAULT_TIMEOUT,
        )
        .unwrap();
        assert_eq!((head.code, content.as_slice()), (200, &b"ok"[..]));
        assert_eq!(
            server.join().unwrap(),
            format!(
                "GET /subject HTTP/1.1\r\n\
                 Accept: text/plain\r\n\
                 Accept-Encoding: gzip\r\n\
                 If-Match: m1\r\n\
                 If-Match: m2\r\n\
                 User-Agent: probe-ua Google-HTTP-Java-Client/1.44.2 (gzip)\r\n\
                 x-arr: a\r\n\
                 x-arr: 2\r\n\
                 x-arr: true\r\n\
                 x-exp: 1E-7\r\n\
                 x-big: 1.2E+3\r\n\
                 metadata: True\r\n\
                 connection: close\r\n\
                 x-obj: {{k=1E+3, j=[1]}}\r\n\
                 x-bool: false\r\n\
                 x-num: 1.50\r\n\
                 Host: 127.0.0.1:{port}\r\n"
            )
        );
    }

    /// Not in the Java tests: what the library throws for these headers before any connection,
    /// as the oracle crashes with them (`scripts/remote/gauth-probe` cases `external-url-iae`,
    /// `external-url-warn`, `external-url-uaempty`; `server/jvm.out`), and the class cast of a
    /// subject token field that is not a string (`external-file-cce`).
    #[test]
    fn url_source_headers_fail_as_the_library_fails() {
        use google_json::JavaJson;
        let fail = |name: &str, value: JavaJson| {
            let mut headers = url_source_headers(&[(name.to_string(), value)])?;
            headers.add_user_agent()
        };
        let message = |r: io::Result<()>| {
            let e = r.unwrap_err();
            let runtime = google_json::as_runtime_exception(&e).expect("a runtime exception");
            runtime.to_java_string()
        };
        assert_eq!(
            message(fail("Accept-Encoding", JavaJson::Number("5".to_string()))),
            "java.lang.IllegalArgumentException: Can not set java.util.List field com.google.api.client.http.HttpHeaders.acceptEncoding to java.math.BigDecimal"
        );
        assert_eq!(
            message(fail("Warning", JavaJson::String("w".to_string()))),
            "java.lang.IllegalArgumentException: Can not set java.util.List field com.google.api.client.http.HttpHeaders.warning to java.lang.String"
        );
        assert_eq!(
            message(fail("User-Agent", JavaJson::Array(Vec::new()))),
            "java.lang.IndexOutOfBoundsException: Index 0 out of bounds for length 0"
        );
        let source = IdentityPoolCredentialSource {
            location: SubjectTokenLocation::File(String::new()),
            subject_token_field_name: Some("id_token".to_string()),
        };
        assert_eq!(
            message(parse_subject_token(br#"{"id_token": 1}"#, &source).map(|_| ())),
            "java.lang.ClassCastException: class java.math.BigDecimal cannot be cast to class java.lang.String (java.math.BigDecimal and java.lang.String are in module java.base of loader 'bootstrap')"
        );
    }

    /// `URI.normalize()` of paths: the expected values are the JDK's
    /// (`URI.create("https://h" + path).normalize().getRawPath()`, and `new URI(null, null,
    /// path, null)` for the relative ones), run for these cases.
    #[test]
    fn java_uri_normalize_path_is_javas() {
        for (path, expected) in [
            ("/a/./b/../c", "/a/c"),
            ("//a//b/", "/a/b/"),
            ("/x//./y/..//z", "/x/z"),
            ("/../a", "/../a"),
            ("a/../b:c", "./b:c"),
            ("/a/b/..", "/a/"),
            ("/a/.", "/a/"),
            ("/a/b", "/a/b"),
            ("a/b/../../..", ".."),
            ("/", "/"),
        ] {
            assert_eq!(java_uri_normalize_path(path), expected, "{path}");
        }
    }

    #[test]
    fn big_decimal_to_string_is_javas() {
        for (text, expected) in [
            ("1.50", "1.50"),
            ("1e-7", "1E-7"),
            ("12e2", "1.2E+3"),
            ("1e3", "1E+3"),
            ("0.000001", "0.000001"),
            ("0.0000001", "1E-7"),
            ("-0.00", "0.00"),
            ("123", "123"),
            ("-12.5e1", "-125"),
            ("0e5", "0E+5"),
            ("1E+2", "1E+2"),
        ] {
            assert_eq!(big_decimal_to_string(text), expected, "{text}");
        }
    }

    #[test]
    fn escape_uri_matches_url_encoded_content() {
        assert_eq!(
            escape_uri("urn:ietf:params:oauth:grant-type:jwt-bearer"),
            "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"
        );
        assert_eq!(escape_uri("a b*c~"), "a+b*c%7E");
    }

    #[test]
    fn missing_fields_fail_with_the_library_message() {
        let e = from_stream(br#"{"type": "service_account", "client_id": "x"}"#)
            .err()
            .unwrap();
        assert_eq!(
            e.to_string(),
            "Error reading service account credential from JSON, expecting  'client_id', 'client_email', 'private_key' and 'private_key_id'."
        );
        let e = from_stream(br#"{"client_id": "x"}"#).err().unwrap();
        assert_eq!(
            e.to_string(),
            "Error reading credentials from stream, 'type' field not specified."
        );
    }

    /// Not in the Java tests: the token request of an `authorized_user` file, sent to a local
    /// endpoint. Its token server is fixed in the library (`https://oauth2.googleapis.com/token`),
    /// so Blaze's request cannot be pointed at a fake from outside; the oracle's request, captured
    /// through a local TLS proxy (`scripts/remote/gauth-probe` case `user`), is the expected value
    /// here: the same request line, headers (with the fake's `Host`) and form body.
    #[test]
    fn user_credentials_token_request_is_the_libraries() {
        use std::io::{BufRead as _, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut head = Vec::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end().to_string();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.parse().unwrap();
                }
                head.push(line);
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let payload = br#"{"access_token":"user-1","expires_in":3600,"token_type":"Bearer"}"#;
            let mut socket = socket;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=UTF-8\r\nContent-Length: {}\r\n\r\n",
                payload.len()
            )
            .unwrap();
            socket.write_all(payload).unwrap();
            (head, String::from_utf8(body).unwrap())
        });
        let token = refresh_user(
            "probe-client.apps.googleusercontent.com",
            "probe-secret",
            "probe-refresh-token",
            &JavaUri::create(&format!("http://127.0.0.1:{port}/token")).unwrap(),
        )
        .unwrap();
        assert_eq!(token.token_value, "user-1");
        let (head, body) = server.join().unwrap();
        assert_eq!(
            head,
            vec![
                "POST /token HTTP/1.1".to_string(),
                "Accept-Encoding: gzip".to_string(),
                "User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)".to_string(),
                "Content-Type: application/x-www-form-urlencoded; charset=UTF-8".to_string(),
                format!("Host: 127.0.0.1:{port}"),
                "Accept: */*".to_string(),
                "Connection: keep-alive".to_string(),
                format!("Content-Length: {}", body.len()),
            ]
        );
        assert_eq!(
            body,
            "client_id=probe-client.apps.googleusercontent.com&client_secret=probe-secret&refresh_token=probe-refresh-token&grant_type=refresh_token"
        );
    }

    /// Not in the Java tests: `extractTargetPrincipal`.
    #[test]
    fn extract_target_principal_takes_the_account_of_the_url() {
        assert_eq!(
            extract_target_principal(
                "https://iamcredentials.googleapis.com/v1/projects/-/serviceAccounts/sa@p.iam.gserviceaccount.com:generateAccessToken"
            )
            .as_deref(),
            Some("sa@p.iam.gserviceaccount.com")
        );
        assert_eq!(
            extract_target_principal("https://example.com/no-call"),
            None
        );
        assert_eq!(extract_target_principal(":generateAccessToken/x"), None);
    }

    /// Not in the Java tests: the `expireTime` format, lenient as `SimpleDateFormat` is.
    #[test]
    fn expire_time_is_parsed_as_simple_date_format_does() {
        // 2026-12-03T20:00:00Z
        assert_eq!(
            parse_rfc3339_seconds("2026-12-03T20:00:00Z"),
            Some(1_796_328_000_000)
        );
        assert_eq!(
            parse_rfc3339_seconds("2026-12-03T21:00:00+01:00"),
            Some(1_796_328_000_000)
        );
        assert_eq!(
            parse_rfc3339_seconds("2026-12-03T19:00:00-0100"),
            Some(1_796_328_000_000)
        );
        // Month 13 is January of the next year.
        assert_eq!(
            parse_rfc3339_seconds("2026-13-01T00:00:00Z"),
            parse_rfc3339_seconds("2027-01-01T00:00:00Z")
        );
        // Fractional seconds are not a zone.
        assert_eq!(parse_rfc3339_seconds("2026-12-03T20:00:00.5Z"), None);
        assert_eq!(parse_rfc3339_seconds("2026-12-03T20:00:00"), None);
    }

    /// Not in the Java tests: the `fromJson` errors.
    #[test]
    fn impersonated_from_json_refuses_what_the_library_refuses() {
        let error = |json: &str| match from_stream(json.as_bytes()) {
            Ok(_) => panic!("accepted {json}"),
            Err(e) => e.to_string(),
        };
        assert_eq!(
            error(
                r#"{"type":"impersonated_service_account","source_credentials":{"type":"authorized_user"}}"#
            ),
            "An invalid input stream was provided."
        );
        assert_eq!(
            error(
                r#"{"type":"impersonated_service_account","service_account_impersonation_url":"https://x/serviceAccounts/a:generateAccessToken","source_credentials":{"type":"external_account"}}"#
            ),
            "A credential of type external_account is not supported as source credential for impersonation."
        );
        assert_eq!(
            error(
                r#"{"type":"impersonated_service_account","service_account_impersonation_url":"https://x/serviceAccounts/a:generateAccessToken","source_credentials":{}}"#
            ),
            "A credential of type null is not supported as source credential for impersonation."
        );
        assert_eq!(
            error(
                r#"{"type":"impersonated_service_account","service_account_impersonation_url":"https://x/serviceAccounts/a:generateAccessToken","source_credentials":{"type":"authorized_user"}}"#
            ),
            "Error reading user credential from JSON,  expecting 'client_id', 'client_secret' and 'refresh_token'."
        );
    }

    /// Not in the Java tests: `HttpCredentialsAdapter`'s `invalid_token` pattern.
    #[test]
    fn invalid_token_error_matches_the_adapters_pattern() {
        assert!(invalid_token_error(r#"Bearer error="invalid_token""#));
        assert!(invalid_token_error("Bearer realm=x, error = invalid_token"));
        assert!(!invalid_token_error(r#"Bearer error="insufficient_scope""#));
        assert!(!invalid_token_error("Bearer realm=x"));
    }

    /// A token endpoint on 127.0.0.1 that answers every request with `status` and `body`, one
    /// request per connection (`Connection: close`), until the test ends; gives its port and
    /// the number of requests so far.
    fn status_token_server(
        status: &'static str,
        body: &'static str,
    ) -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{BufRead as _, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = count.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut socket) = socket else { return };
                let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = value.parse().unwrap();
                    }
                }
                let mut request_body = vec![0u8; length];
                let _ = reader.read_exact(&mut request_body);
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (port, count)
    }

    /// A service account (a key made for the test) whose token endpoint is `token_uri`, with
    /// the scope Bazel asks for by default, so that its metadata comes from a token request.
    fn scoped_service_account(token_uri: &str) -> Arc<GoogleCredentials> {
        let key = service_account_key("").expect("openssl makes the test's key");
        let key = key.replace("http://127.0.0.1:1/token", token_uri);
        from_stream(key.as_bytes())
            .unwrap()
            .create_scoped(&[CLOUD_PLATFORM_SCOPE.to_string()])
    }

    fn google_auth_exception(e: &io::Error) -> &GoogleAuthException {
        crate::common::errors::downcast_ref::<GoogleAuthException>(e)
            .expect("a GoogleAuthException")
    }

    /// Not in the Java tests: a token endpoint that answers 500 fails the refresh, after the
    /// library's three retries, with a retryable `GoogleAuthException`. The oracle's record
    /// `~/.cache/blaze/work/remote-9/cred-probe-oracle-1223.out` (case `token-500`): 4 POSTs
    /// per call, the call's status UNAVAILABLE (14), and the cause's `toString()` below (with
    /// that run's port and account).
    #[test]
    fn blaze_only_token_endpoint_500_is_a_retryable_google_auth_exception() {
        let (port, requests) =
            status_token_server("500 Internal Server Error", r#"{"error":"probe_failure"}"#);
        let credentials = scoped_service_account(&format!("http://127.0.0.1:{port}/token"));
        let e = credentials.refresh_access_token().err().unwrap();
        assert!(google_auth_exception(&e).is_retryable());
        assert_eq!(
            crate::common::errors::java_to_string(&e),
            format!(
                "com.google.auth.oauth2.GoogleAuthException: Error getting access token for service account: 500 Internal Server Error\nPOST http://127.0.0.1:{port}/token\n{{\"error\":\"probe_failure\"}}, iss: sa@p.iam.gserviceaccount.com"
            )
        );
        assert_eq!(requests.load(Ordering::SeqCst), 4);
    }

    /// Not in the Java tests: a 400 is not a status the library retries; the exception is a
    /// `GoogleAuthException` that is not retryable, and it reaches the gRPC side as thrown. The
    /// oracle's record `~/.cache/blaze/work/remote-9/cred-probe-oracle-1223-400.out` (case
    /// `token-400`): one POST, the call's status UNAUTHENTICATED (16), and the cause's
    /// `toString()` below (with that run's port and account).
    #[test]
    fn blaze_only_token_endpoint_400_is_a_google_auth_exception_not_retryable() {
        let (port, requests) =
            status_token_server("400 Bad Request", r#"{"error":"invalid_grant"}"#);
        let credentials = scoped_service_account(&format!("http://127.0.0.1:{port}/token"));
        let uri = JavaUri::create("http://127.0.0.1:1/build.bazel.Service").unwrap();
        let e = crate::authandtls::Credentials::get_request_metadata_as_thrown(&*credentials, &uri)
            .err()
            .unwrap();
        assert!(!google_auth_exception(&e).is_retryable());
        assert_eq!(
            crate::common::errors::java_to_string(&e),
            format!(
                "com.google.auth.oauth2.GoogleAuthException: Error getting access token for service account: 400 Bad Request\nPOST http://127.0.0.1:{port}/token\n{{\"error\":\"invalid_grant\"}}, iss: sa@p.iam.gserviceaccount.com"
            )
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }

    /// Not in the Java tests: a token endpoint nothing listens on fails the refresh, after the
    /// library's retries, with a retryable `GoogleAuthException`. The oracle's record
    /// `~/.cache/blaze/work/remote-9/cred-probe-oracle-1223.out` (case `token-closed`): the
    /// call's status UNAVAILABLE (14), and the cause's `toString()` below (with that run's
    /// account).
    #[test]
    fn blaze_only_token_endpoint_refused_is_a_retryable_google_auth_exception() {
        let credentials = scoped_service_account("http://127.0.0.1:1/token");
        let e = credentials.refresh_access_token().err().unwrap();
        assert!(google_auth_exception(&e).is_retryable());
        assert_eq!(
            crate::common::errors::java_to_string(&e),
            "com.google.auth.oauth2.GoogleAuthException: Error getting access token for service account: Connection refused, iss: sa@p.iam.gserviceaccount.com"
        );
    }

    #[test]
    fn a_private_key_that_is_not_pem_is_invalid_pkcs8() {
        let e = from_stream(
            br#"{"type": "service_account", "client_id": "1", "client_email": "a@b",
                 "private_key": "not a key", "private_key_id": "k"}"#,
        )
        .err()
        .unwrap();
        assert_eq!(e.to_string(), "Invalid PKCS#8 data.");
    }
}
