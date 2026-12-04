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
    BodyStream, ResponseHead, body_framing, read_response_head,
};
use blaze_repo_fetch::downloader::streams::InputStream;
use blaze_repo_fetch::errors::{IoException, IoExceptionKind};
use blaze_repo_fetch::uri::JavaUri;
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
/// `DefaultCredentialsProvider.CLOUDSDK_MISSING_CREDENTIALS`.
const CLOUDSDK_MISSING_CREDENTIALS: &str = "Your default credentials were not found. To set up Application Default Credentials for your environment, see https://cloud.google.com/docs/authentication/external/set-up-adc.";

fn io_exception(message: impl Into<String>) -> io::Error {
    crate::common::errors::io_exception(message.into())
}

/// The message of an `IOException` a Java socket call would throw for `e`.
fn java_message(e: &io::Error) -> String {
    let message = e.to_string();
    match message.find(" (os error ") {
        Some(i) => message[..i].to_string(),
        None => message,
    }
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

/// `GoogleCredentials.fromStream(stream)`: the credentials a JSON key describes.
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.fromStream
pub fn from_stream(json: &[u8]) -> io::Result<Arc<GoogleCredentials>> {
    // JsonObjectParser.parseAndClose(stream, UTF_8, GenericJson.class)
    // PORT: a malformed file fails with serde_json's message, where Java's JSON parser has its
    // own.
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| io_exception(e.to_string()))?;
    let object = value.as_object().ok_or_else(|| {
        io_exception("Error reading credentials from stream, 'type' field not specified.")
    })?;
    let Some(file_type) = object.get("type").and_then(|t| t.as_str()) else {
        return Err(io_exception(
            "Error reading credentials from stream, 'type' field not specified.",
        ));
    };
    match file_type {
        "authorized_user" => GoogleCredentials::user_from_json(object),
        "service_account" => GoogleCredentials::service_account_from_json(object),
        "gdch_service_account"
        | "external_account"
        | "external_account_authorized_user"
        | "impersonated_service_account" => blaze_util::unported!(
            "GoogleCredentials.fromStream",
            "credentials of type '{}' (service_account and authorized_user are ported)",
            file_type
        ),
        other => Err(io_exception(format!(
            "Error reading credentials from stream, 'type' value '{other}' not recognized. Valid values are 'authorized_user', 'service_account', 'gdch_service_account', 'external_account', 'external_account_authorized_user', 'impersonated_service_account'."
        ))),
    }
}

/// `GoogleCredentials.getApplicationDefault()`: `DefaultCredentialsProvider.getDefaultCredentials`.
///
/// Reads the server's environment and `user.home`, as the Java library does (its process's).
// Java: com/google/auth/oauth2/DefaultCredentialsProvider.java DefaultCredentialsProvider.getDefaultCredentialsUnsynchronized
pub fn get_application_default() -> io::Result<Arc<GoogleCredentials>> {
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
            io_exception(format!(
                "Error reading credential file from environment variable {CREDENTIAL_ENV_VAR}, value '{credentials_path}': {}",
                java_message(&e)
            ))
        });
    }
    // Then try the well-known file
    let well_known_file = {
        let cloud_config_path = match std::env::var("CLOUDSDK_CONFIG") {
            Ok(dir) => std::path::PathBuf::from(dir),
            // getOsName().indexOf("windows") < 0: user.home/.config/gcloud
            Err(_) => std::path::PathBuf::from(blaze_optdefs::common::options_utils::user_home())
                .join(".config")
                .join("gcloud"),
        };
        cloud_config_path.join("application_default_credentials.json")
    };
    if well_known_file.is_file() {
        return std::fs::read(&well_known_file)
            .and_then(|bytes| from_stream(&bytes))
            .map_err(|e| {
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
            &[("Metadata-Flavor".to_string(), "Google".to_string())],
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
#[derive(Clone, Debug)]
struct AccessToken {
    token_value: String,
    expiration_time_millis: Option<i64>,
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
}

/// A `GoogleCredentials` (`OAuth2Credentials`): an account, its scopes and quota project, and the
/// cache of its access token.
// Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials
pub struct GoogleCredentials {
    kind: Kind,
    scopes: Vec<String>,
    /// `quotaProjectId`: sent as `x-goog-user-project` (`getAdditionalHeaders`).
    quota_project_id: Option<String>,
    state: Mutex<TokenState>,
}

impl GoogleCredentials {
    fn new(kind: Kind, quota_project_id: Option<String>) -> Arc<GoogleCredentials> {
        Arc::new(GoogleCredentials {
            kind,
            scopes: Vec::new(),
            quota_project_id,
            state: Mutex::new(TokenState {
                value: None,
                refresh_task: None,
            }),
        })
    }

    /// `UserCredentials.fromJson(json, transportFactory)`. The token server is the default
    /// one: the method reads no `token_uri` (`setTokenServerUri(null)`).
    // Java: com/google/auth/oauth2/UserCredentials.java UserCredentials.fromJson
    fn user_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let string = |key: &str| json.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let (Some(client_id), Some(client_secret), Some(refresh_token)) = (
            string("client_id"),
            string("client_secret"),
            string("refresh_token"),
        ) else {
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
            string("quota_project_id"),
        ))
    }

    /// `ServiceAccountCredentials.fromJson(json, transportFactory)`.
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.fromJson
    fn service_account_from_json(
        json: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<Arc<GoogleCredentials>> {
        let string = |key: &str| json.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let client_id = string("client_id");
        let client_email = string("client_email");
        let private_key_pkcs8 = string("private_key");
        let private_key_id = string("private_key_id");
        let token_server_uri = string("token_uri");
        let (Some(_client_id), Some(client_email), Some(private_key_pkcs8), Some(private_key_id)) =
            (client_id, client_email, private_key_pkcs8, private_key_id)
        else {
            return Err(io_exception(
                "Error reading service account credential from JSON, expecting  'client_id', 'client_email', 'private_key' and 'private_key_id'.",
            ));
        };
        let token_server_uri = match token_server_uri {
            Some(uri) => JavaUri::create(&uri).map_err(|_| {
                io_exception("Token server URI specified in 'token_uri' could not be parsed.")
            })?,
            None => JavaUri::create(TOKEN_SERVER_URI).expect("a valid URI"),
        };
        let quota_project_id = json
            .get("quota_project_id")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let private_key = private_key_from_pkcs8(&private_key_pkcs8)?;
        Ok(GoogleCredentials::new(
            Kind::ServiceAccount {
                client_email,
                private_key,
                private_key_id,
                token_server_uri,
            },
            quota_project_id,
        ))
    }

    /// `createScoped(scopes)`: a service account or a Compute Engine account with these scopes
    /// (and no cached token); the other kinds need no scopes (`GoogleCredentials.createScoped`
    /// returns `this`).
    // Java: com/google/auth/oauth2/ServiceAccountCredentials.java ServiceAccountCredentials.createScoped
    // Java: com/google/auth/oauth2/ComputeEngineCredentials.java ComputeEngineCredentials.createScoped
    // Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.createScoped
    pub fn create_scoped(self: &Arc<Self>, scopes: &[String]) -> Arc<GoogleCredentials> {
        match self.kind {
            Kind::ServiceAccount { .. } | Kind::ComputeEngine => {
                let copy = GoogleCredentials::new(self.kind.clone(), self.quota_project_id.clone());
                Arc::new(GoogleCredentials {
                    kind: copy.kind.clone(),
                    scopes: scopes.to_vec(),
                    quota_project_id: copy.quota_project_id.clone(),
                    state: Mutex::new(TokenState {
                        value: None,
                        refresh_task: None,
                    }),
                })
            }
            Kind::User { .. } | Kind::CloudShell { .. } => self.clone(),
        }
    }

    /// `createWithQuotaProject(quotaProject)`.
    // Java: com/google/auth/oauth2/GoogleCredentials.java GoogleCredentials.createWithQuotaProject
    fn create_with_quota_project(self: &Arc<Self>, quota_project: &str) -> Arc<GoogleCredentials> {
        Arc::new(GoogleCredentials {
            kind: self.kind.clone(),
            scopes: self.scopes.clone(),
            quota_project_id: Some(quota_project.to_string()),
            state: Mutex::new(TokenState {
                value: None,
                refresh_task: None,
            }),
        })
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
        }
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
                    return Err(io_exception(error_message(&message)));
                }
                Err(e) => {
                    if retries > 0 && back_off.sleep() {
                        retries -= 1;
                        continue;
                    }
                    return Err(io_exception(error_message(&java_message(&e))));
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
            &[("Metadata-Flavor".to_string(), "Google".to_string())],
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
            return Err(io_exception(format!(
                "com.google.api.client.http.HttpResponseException: {}",
                http_response_exception_message(&head, &content, "GET", &url)
            )));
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
        Ok((head, content)) => Err(io_exception(format!(
            "com.google.api.client.http.HttpResponseException: {}",
            http_response_exception_message(&head, &content, "POST", token_server_uri)
        ))),
        Err(e) => Err(io_exception(java_exception_to_string(&e))),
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
    let response: serde_json::Value = serde_json::from_slice(content)
        .map_err(|_| io_exception("Error parsing token refresh response. "))?;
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
        task.wait().map_err(|e| crate::common::errors::shared(&e))?;
        let state = self.state.lock().unwrap();
        match &state.value {
            Some(value) => Ok(self.metadata(value)),
            None => Err(io_exception(
                "IllegalStateException: Credentials expired, but there is no task to refresh",
            )),
        }
    }
}

impl blaze_repo_fetch::authandtls::Credentials for GoogleCredentials {
    fn get_request_metadata(&self, _uri: &JavaUri) -> Result<Headers, IoException> {
        self.request_metadata()
            .map_err(|e| IoException::of(IoExceptionKind::IOException, e.to_string()))
    }
}

impl crate::authandtls::Credentials for GoogleCredentials {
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
        task.wait().map_err(|e| crate::common::errors::shared(&e))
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
    let scheme = url.get_scheme().unwrap_or("http").to_ascii_lowercase();
    let host = url.get_host().unwrap_or("").to_string();
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = if url.get_port() == -1 {
        default_port
    } else {
        url.get_port() as u16
    };
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| io::Error::new(io::ErrorKind::NotFound, format!("{host}: {e}")))?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, host.clone()))?;
    let tcp = TcpStream::connect_timeout(&address, connect_timeout)?;
    tcp.set_read_timeout(Some(DEFAULT_TIMEOUT))?;
    tcp.set_write_timeout(Some(DEFAULT_TIMEOUT))?;
    let mut conn = if scheme == "https" {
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
    let mut request = format!("{method} {target} HTTP/1.1\r\n");
    request.push_str("Accept-Encoding: gzip\r\n");
    request.push_str(&format!("User-Agent: {USER_AGENT}\r\n"));
    for (name, value) in extra_headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!("Host: {host_header}\r\n"));
    request.push_str("Accept: */*\r\n");
    request.push_str("Connection: keep-alive\r\n");
    if let Some(body) = body {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    conn.write_all(request.as_bytes())?;
    if let Some(body) = body {
        conn.write_all(body)?;
    }
    conn.flush()?;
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
