//! OAuth 2.1 for the MCP endpoint, with Google as the way people sign in.
//!
//! MCP clients such as Claude find this server through the metadata at
//! `/.well-known/…`, identify themselves with a Client ID Metadata Document
//! ([`cimd`]), and get tokens through the usual authorization-code flow with
//! PKCE:
//!
//! 1. `GET /oauth/authorize` checks the client and shows a consent page.
//! 2. Approving it (`POST /oauth/authorize`) sends the browser to Google.
//! 3. `GET /oauth/google/callback` checks the Google account is one of
//!    `TASKDECK_OAUTH_ALLOWED_EMAILS`, then returns a one-time code to the
//!    client.
//! 4. `POST /oauth/token` exchanges the code, and later refresh tokens, for
//!    tokens that work only on `/mcp` ([`crate::db::oauth`]).
//!
//! A sign-in in progress keeps no server state: the consent form and Google's
//! `state` carry the request, sealed with a key made at startup. Nobody can
//! fill memory by starting sign-ins, and a restart just means starting again.
//! Only issued codes (after an allowed person signed in) are held, briefly.

pub mod cimd;
pub mod google;
mod pages;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::rejection::FormRejection;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use ureq::Agent;

use crate::db::oauth::{self as grants, IssuedTokens, NewGrant, Refresh};
use crate::db::tokens::{hash, random_secret};
use crate::http::AppState;

/// The one scope this server grants: everything the MCP tools can do.
pub const SCOPE: &str = "tasks";

/// The clients allowed when `TASKDECK_OAUTH_CLIENTS` isn't set: Claude's
/// apps and Claude Code.
pub const DEFAULT_CLIENTS: &[&str] = &[
    "https://claude.ai/oauth/mcp-oauth-client-metadata",
    "https://claude.ai/oauth/claude-code-client-metadata",
];

/// How long a person has to finish signing in.
const SIGN_IN_TTL_SECS: i64 = 600;
/// How long a client has to exchange its code.
const CODE_TTL: Duration = Duration::from_secs(60);
/// The most unexchanged codes kept at once. Codes exist only after an allowed
/// person signed in, so this is generous.
const MAX_CODES: usize = 32;
/// How long a fetched client metadata document is reused.
const DOCUMENT_TTL: Duration = Duration::from_secs(600);
/// The most client documents cached at once.
const MAX_DOCUMENTS: usize = 16;
/// The most client documents fetched at the same time. More waiting sign-ins
/// are turned away rather than queued, so a flood can't pile up threads.
const MAX_FETCHES: usize = 2;
/// The longest client `state` accepted. It travels inside Google's `state`.
const MAX_STATE_LEN: usize = 512;
/// The largest client metadata document accepted.
const MAX_DOCUMENT_BYTES: u64 = 16 * 1024;
/// How long outbound calls (client documents, Google) may take. Claude allows
/// an authorization server ten seconds.
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(8);

/// Which MCP clients may sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clients {
    /// Only these client ids (metadata document URLs).
    Only(Vec<String>),
    /// Any client with a metadata document on a public HTTPS host.
    Any,
}

impl Clients {
    fn allows(&self, client_id: &str) -> bool {
        match self {
            Self::Only(ids) => ids.iter().any(|id| id == client_id),
            Self::Any => true,
        }
    }
}

/// OAuth settings, from the environment.
#[derive(Clone)]
pub struct OAuthConfig {
    /// The server's public origin, such as `https://tasks.example.com`.
    pub public_url: String,
    /// The Google OAuth client id.
    pub google_client_id: String,
    /// The Google OAuth client secret.
    pub google_client_secret: String,
    /// The Google accounts (lowercase emails) that may sign in.
    pub allowed_emails: Vec<String>,
    /// The MCP clients that may sign in.
    pub clients: Clients,
}

// By hand, so the client secret never reaches a log.
impl std::fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthConfig")
            .field("public_url", &self.public_url)
            .field("google_client_id", &self.google_client_id)
            .field("google_client_secret", &"<redacted>")
            .field("allowed_emails", &self.allowed_emails)
            .field("clients", &self.clients)
            .finish()
    }
}

impl OAuthConfig {
    /// Reads the settings. `None` if `TASKDECK_GOOGLE_CLIENT_ID` isn't set,
    /// which leaves OAuth off.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_lookup(|name| std::env::var(name).ok().filter(|value| !value.trim().is_empty()))
    }

    /// Reads the settings through `var`, which returns a variable's value.
    pub fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let Some(google_client_id) = var("TASKDECK_GOOGLE_CLIENT_ID") else {
            return Ok(None);
        };
        let required = |name: &str| var(name).ok_or_else(|| format!("OAuth is on, so {name} must be set"));
        let public_url = public_url(&required("TASKDECK_PUBLIC_URL")?)?;
        let google_client_secret = required("TASKDECK_GOOGLE_CLIENT_SECRET")?;
        let list = |text: &str| -> Vec<String> {
            text.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let allowed_emails: Vec<String> = list(&required("TASKDECK_OAUTH_ALLOWED_EMAILS")?)
            .into_iter()
            .map(|email| email.to_ascii_lowercase())
            .collect();
        if allowed_emails.is_empty() || allowed_emails.iter().any(|email| !email.contains('@')) {
            return Err(
                "TASKDECK_OAUTH_ALLOWED_EMAILS must be a comma-separated list of email addresses".into(),
            );
        }
        let clients = match var("TASKDECK_OAUTH_CLIENTS").as_deref().map(str::trim) {
            None => Clients::Only(DEFAULT_CLIENTS.iter().map(|&id| id.to_owned()).collect()),
            Some("*") => Clients::Any,
            Some(text) => {
                let ids = list(text);
                for id in &ids {
                    cimd::check_client_id(id).map_err(|e| format!("TASKDECK_OAUTH_CLIENTS: `{id}`: {e}"))?;
                }
                Clients::Only(ids)
            }
        };
        Ok(Some(Self {
            public_url,
            google_client_id,
            google_client_secret,
            allowed_emails,
            clients,
        }))
    }
}

/// Checks the public URL is an origin (no path), HTTPS unless it's loopback,
/// and writes it the way browsers write an `Origin`: lowercase, without the
/// default port.
fn public_url(text: &str) -> Result<String, String> {
    let url = text.trim().trim_end_matches('/');
    let invalid = || {
        format!(
            "TASKDECK_PUBLIC_URL must be the server's https origin with no path, such as https://tasks.example.com; got `{url}`"
        )
    };
    let uri: Uri = url.parse().map_err(|_| invalid())?;
    let host = uri.host().ok_or_else(invalid)?.to_ascii_lowercase();
    let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    let scheme = uri.scheme_str().map(str::to_ascii_lowercase);
    let default_port = match scheme.as_deref() {
        Some("https") => 443,
        Some("http") if loopback => 80,
        _ => return Err(invalid()),
    };
    let bare = uri
        .path_and_query()
        .is_none_or(|pq| pq.as_str().is_empty() || pq.as_str() == "/");
    if !bare || uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err(invalid());
    }
    let scheme = scheme.expect("matched above");
    Ok(match uri.port_u16() {
        Some(port) if port != default_port => format!("{scheme}://{host}:{port}"),
        _ => format!("{scheme}://{host}"),
    })
}

/// The outside services a sign-in talks to. [`HttpUpstream`] in production;
/// tests substitute their own. Both calls block.
pub trait Upstream: Send + Sync + 'static {
    /// Fetches the client metadata document at `url`.
    fn client_document(&self, url: &str) -> Result<String, String>;
    /// Exchanges a Google authorization code for an ID token.
    fn google_id_token(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<String, String>;
}

/// The real thing, over HTTPS.
pub struct HttpUpstream {
    agent: Agent,
    client_id: String,
    client_secret: String,
}

impl HttpUpstream {
    /// Talks to Google as the client in `config`.
    pub fn new(config: &OAuthConfig) -> Self {
        Self {
            agent: taskdeck_core::https::agent(UPSTREAM_TIMEOUT, crate::USER_AGENT),
            client_id: config.google_client_id.clone(),
            client_secret: config.google_client_secret.clone(),
        }
    }
}

impl Upstream for HttpUpstream {
    fn client_document(&self, url: &str) -> Result<String, String> {
        let mut response = self
            .agent
            .get(url)
            .config()
            .max_redirects(0)
            .build()
            .header("Accept", "application/json")
            .call()
            .map_err(|e| e.to_string())?;
        if response.status() != StatusCode::OK {
            return Err(format!("it answered {}", response.status()));
        }
        response
            .body_mut()
            .with_config()
            .limit(MAX_DOCUMENT_BYTES)
            .read_to_string()
            .map_err(|e| e.to_string())
    }

    fn google_id_token(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<String, String> {
        let mut response = self
            .agent
            .post(google::TOKEN_URL)
            .send_form([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("redirect_uri", redirect_uri),
                ("code_verifier", verifier),
            ])
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let text = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        let body: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| format!("Google answered {status} with something other than JSON"))?;
        if !status.is_success() {
            let error = body["error"].as_str().unwrap_or("unknown error");
            return Err(format!("Google answered {status}: {error}"));
        }
        body["id_token"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Google's answer has no id_token".to_owned())
    }
}

/// A sign-in in progress, carried sealed in the consent form and then in
/// Google's `state`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignIn {
    client_id: String,
    client_name: String,
    redirect_uri: String,
    state: Option<String>,
    code_challenge: String,
    /// Set on approval: the hash of the cookie given to the approving browser.
    browser: Option<String>,
    /// Set on approval: derives the PKCE verifier used with Google.
    nonce: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Sealed<T> {
    exp: i64,
    data: T,
}

/// An authorization code waiting to be exchanged.
struct IssuedCode {
    client_id: String,
    client_name: String,
    redirect_uri: String,
    code_challenge: String,
    subject: String,
    expires: Instant,
}

/// The OAuth server: settings, outside services, the sealing key, issued codes
/// and cached client documents.
pub struct OAuth {
    config: OAuthConfig,
    upstream: Arc<dyn Upstream>,
    key: [u8; 32],
    codes: Mutex<HashMap<String, IssuedCode>>,
    documents: Mutex<HashMap<String, (cimd::Client, Instant)>>,
    fetches: Semaphore,
}

impl OAuth {
    /// An OAuth server with these settings, talking to `upstream`.
    pub fn new(config: OAuthConfig, upstream: Arc<dyn Upstream>) -> Self {
        let mut key = [0_u8; 32];
        getrandom::fill(&mut key).expect("the OS random source is available");
        Self {
            config,
            upstream,
            key,
            codes: Mutex::new(HashMap::new()),
            documents: Mutex::new(HashMap::new()),
            fetches: Semaphore::new(MAX_FETCHES),
        }
    }

    /// The MCP endpoint's URL: the audience of every token issued here.
    pub fn resource(&self) -> String {
        format!("{}/mcp", self.config.public_url)
    }

    fn issuer(&self) -> &str {
        &self.config.public_url
    }

    fn google_redirect_uri(&self) -> String {
        format!("{}/oauth/google/callback", self.config.public_url)
    }

    /// The `WWW-Authenticate` value for a request to `/mcp` without a valid
    /// token, pointing the client at the resource metadata.
    pub fn challenge(&self, token_was_given: bool) -> HeaderValue {
        let error = if token_was_given {
            r#"error="invalid_token", "#
        } else {
            ""
        };
        let value = format!(
            r#"Bearer {error}resource_metadata="{}/.well-known/oauth-protected-resource/mcp", scope="{SCOPE}""#,
            self.config.public_url
        );
        HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("Bearer"))
    }

    fn mac(&self, purpose: &str, payload: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(purpose.as_bytes());
        mac.update(b".");
        mac.update(payload.as_bytes());
        mac
    }

    /// `data`, signed for `purpose` and good for `ttl_secs`.
    fn seal<T: Serialize>(&self, purpose: &str, data: T, ttl_secs: i64) -> String {
        let exp = jiff::Timestamp::now().as_second() + ttl_secs;
        let json = serde_json::to_vec(&Sealed { exp, data }).expect("sign-ins always serialize");
        let payload = URL_SAFE_NO_PAD.encode(json);
        let tag = URL_SAFE_NO_PAD.encode(self.mac(purpose, &payload).finalize().into_bytes());
        format!("{payload}.{tag}")
    }

    /// What [`OAuth::seal`] sealed for `purpose`, if it's genuine and current.
    fn open<T: DeserializeOwned>(&self, purpose: &str, sealed: &str) -> Option<T> {
        let (payload, tag) = sealed.split_once('.')?;
        let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
        self.mac(purpose, payload).verify_slice(&tag).ok()?;
        let sealed: Sealed<T> = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        (sealed.exp > jiff::Timestamp::now().as_second()).then_some(sealed.data)
    }

    /// The PKCE verifier used with Google for the sign-in with `nonce`.
    fn google_verifier(&self, nonce: &str) -> String {
        URL_SAFE_NO_PAD.encode(self.mac("google-pkce", nonce).finalize().into_bytes())
    }

    fn https(&self) -> bool {
        self.config.public_url.starts_with("https://")
    }

    /// The cookie's name. Over HTTPS the `__Host-` prefix stops a sibling
    /// subdomain from planting it.
    fn cookie_name(&self) -> &'static str {
        if self.https() {
            "__Host-taskdeck_oauth"
        } else {
            "taskdeck_oauth"
        }
    }

    fn codes(&self) -> std::sync::MutexGuard<'_, HashMap<String, IssuedCode>> {
        self.codes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The client's metadata, from the cache or fetched. Errors are for the
    /// person reading the page; details go to the log.
    async fn client(&self, client_id: &str) -> Result<cimd::Client, String> {
        let cached = {
            let mut documents = self
                .documents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = Instant::now();
            documents.retain(|_, (_, fetched)| now.duration_since(*fetched) < DOCUMENT_TTL);
            documents.get(client_id).map(|(client, _)| client.clone())
        };
        if let Some(client) = cached {
            return Ok(client);
        }
        let Ok(_permit) = self.fetches.try_acquire() else {
            return Err("The server is busy. Try again in a moment.".into());
        };
        let upstream = Arc::clone(&self.upstream);
        let url = client_id.to_owned();
        let fetched = tokio::task::spawn_blocking(move || upstream.client_document(&url))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        let client = fetched.and_then(|body| cimd::parse_document(client_id, &body));
        match client {
            Ok(client) => {
                let mut documents = self
                    .documents
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if documents.len() < MAX_DOCUMENTS {
                    documents.insert(client_id.to_owned(), (client.clone(), Instant::now()));
                }
                Ok(client)
            }
            Err(message) => {
                tracing::warn!(%client_id, %message, "client metadata rejected");
                Err("Couldn't load the client's metadata.".into())
            }
        }
    }
}

/// `S256(verifier)`, as PKCE defines it.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Whether `value` is a well-formed PKCE verifier or S256 challenge:
/// 43 to 128 unreserved characters.
fn pkce_shaped(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

fn oauth(app: &AppState) -> &OAuth {
    app.oauth
        .as_deref()
        .expect("OAuth routes are only mounted when OAuth is configured")
}

// --- Discovery ---------------------------------------------------------------

/// `GET /.well-known/oauth-protected-resource[/mcp]` (RFC 9728).
pub async fn resource_metadata(State(app): State<AppState>) -> Response {
    let oauth = oauth(&app);
    Json(json!({
        "resource": oauth.resource(),
        "resource_name": "Taskdeck",
        "authorization_servers": [oauth.issuer()],
        "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"],
    }))
    .into_response()
}

/// `GET /.well-known/oauth-authorization-server` (RFC 8414).
pub async fn server_metadata(State(app): State<AppState>) -> Response {
    let oauth = oauth(&app);
    let base = oauth.issuer();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [SCOPE, "offline_access"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    }))
    .into_response()
}

// --- Authorization -----------------------------------------------------------

/// The query of `GET /oauth/authorize`.
#[derive(Debug, Deserialize)]
pub struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    resource: Option<String>,
}

/// Sends the browser back to the client with `params` and the issuer.
fn back_to_client(redirect_uri: &str, params: &[(&str, &str)], issuer: &str) -> Response {
    let mut all: Vec<(&str, &str)> = params.to_vec();
    all.push(("iss", issuer));
    let query = serde_urlencoded::to_string(&all).expect("strings always encode");
    let separator = if redirect_uri.contains('?') { '&' } else { '?' };
    see_other(&format!("{redirect_uri}{separator}{query}"))
}

fn see_other(location: &str) -> Response {
    match HeaderValue::from_str(location) {
        Ok(location) => {
            let mut response = StatusCode::SEE_OTHER.into_response();
            response.headers_mut().insert(header::LOCATION, location);
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(_) => pages::error(StatusCode::BAD_REQUEST, "The redirect address is not valid."),
    }
}

fn client_error(
    redirect_uri: &str,
    state: Option<&str>,
    error: &str,
    description: &str,
    issuer: &str,
) -> Response {
    let mut params = vec![("error", error), ("error_description", description)];
    if let Some(state) = state {
        params.push(("state", state));
    }
    back_to_client(redirect_uri, &params, issuer)
}

/// `GET /oauth/authorize`: checks the client and its request, then asks the
/// person to approve.
///
/// Until the client is known to be allowed and the redirect URI is one it
/// registered, errors are shown here rather than sent back, so this can't be
/// used to bounce a browser anywhere.
pub async fn authorize(State(app): State<AppState>, Query(query): Query<AuthorizeQuery>) -> Response {
    let oauth = oauth(&app);
    let (Some(client_id), Some(redirect_uri)) = (query.client_id, query.redirect_uri) else {
        return pages::error(
            StatusCode::BAD_REQUEST,
            "The sign-in link has no client_id or redirect_uri.",
        );
    };
    if !oauth.config.clients.allows(&client_id) {
        tracing::warn!(%client_id, "a client that isn't allowed tried to sign in");
        return pages::error(
            StatusCode::FORBIDDEN,
            "This app isn't allowed to connect to this server.",
        );
    }
    if let Err(message) = cimd::check_client_id(&client_id) {
        return pages::error(StatusCode::BAD_REQUEST, &message);
    }
    let client = match oauth.client(&client_id).await {
        Ok(client) => client,
        Err(message) => return pages::error(StatusCode::BAD_GATEWAY, &message),
    };
    if !cimd::redirect_allowed(&client, &redirect_uri) {
        return pages::error(
            StatusCode::BAD_REQUEST,
            "The client didn't register that redirect_uri.",
        );
    }

    // From here on, errors go back to the client.
    let state = query.state.as_deref();
    let fail = |error: &str, description: &str| {
        client_error(&redirect_uri, state, error, description, oauth.issuer())
    };
    if state.is_some_and(|s| s.len() > MAX_STATE_LEN) {
        return fail("invalid_request", "state is too long");
    }
    if query.response_type.as_deref() != Some("code") {
        return fail("unsupported_response_type", "only the code flow is supported");
    }
    let challenge = query.code_challenge.unwrap_or_default();
    if query.code_challenge_method.as_deref() != Some("S256") || !pkce_shaped(&challenge) {
        return fail("invalid_request", "PKCE with S256 is required");
    }
    if query.resource.as_ref().is_some_and(|r| *r != oauth.resource()) {
        return fail(
            "invalid_target",
            "this server issues tokens only for its /mcp endpoint",
        );
    }

    let sign_in = SignIn {
        client_id: client.id.clone(),
        client_name: client.name.clone(),
        redirect_uri: redirect_uri.clone(),
        state: query.state.clone(),
        code_challenge: challenge,
        browser: None,
        nonce: None,
    };
    pages::consent(&pages::Consent {
        client_name: &client.name,
        client_id: &client.id,
        redirect_host: &cimd::redirect_host(&redirect_uri),
        loopback_only: client.loopback_only(),
        request: &oauth.seal("consent", sign_in, SIGN_IN_TTL_SECS),
    })
}

/// The consent form.
#[derive(Debug, Deserialize)]
pub struct DecisionForm {
    request: String,
    decision: String,
}

/// `POST /oauth/authorize`: the person approved or cancelled.
///
/// Only the consent page itself can submit this: the browser's `Origin` must
/// be this server. Approving sets a cookie that the Google callback checks,
/// so a sign-in can only finish in the browser that approved it.
pub async fn decide(
    State(app): State<AppState>,
    headers: HeaderMap,
    form: Result<Form<DecisionForm>, FormRejection>,
) -> Response {
    let oauth = oauth(&app);
    let same_origin = headers
        .get(header::ORIGIN)
        .and_then(|origin| origin.to_str().ok())
        .is_some_and(|origin| origin == oauth.config.public_url);
    if !same_origin {
        return pages::error(
            StatusCode::FORBIDDEN,
            "This request didn't come from the consent page.",
        );
    }
    let Ok(Form(form)) = form else {
        return pages::error(StatusCode::BAD_REQUEST, "The form was incomplete.");
    };
    let Some(mut sign_in) = oauth.open::<SignIn>("consent", &form.request) else {
        return pages::error(StatusCode::BAD_REQUEST, "This sign-in has expired.");
    };
    if form.decision != "approve" {
        return client_error(
            &sign_in.redirect_uri,
            sign_in.state.as_deref(),
            "access_denied",
            "the person cancelled",
            oauth.issuer(),
        );
    }
    let browser = random_secret("");
    let nonce = random_secret("");
    let challenge = pkce_challenge(&oauth.google_verifier(&nonce));
    sign_in.browser = Some(hash(&browser));
    sign_in.nonce = Some(nonce);
    let google = google::authorize_url(
        &oauth.config.google_client_id,
        &oauth.google_redirect_uri(),
        &oauth.seal("google", sign_in, SIGN_IN_TTL_SECS),
        &challenge,
    );
    let mut response = see_other(&google);
    let secure = if oauth.https() { "; Secure" } else { "" };
    let cookie = format!(
        "{}={browser}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SIGN_IN_TTL_SECS}{secure}",
        oauth.cookie_name()
    );
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).expect("the cookie is ASCII"),
    );
    response
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

/// The query Google sends back.
#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// A Google Calendar connection in progress, carried sealed in Google's
/// `state` under its own purpose, so the one redirect URI serves both flows.
#[derive(Debug, Serialize, Deserialize)]
struct CalendarConnect {
    /// Derives the PKCE verifier used with Google.
    nonce: String,
}

impl OAuth {
    /// Where to send the person to connect Google Calendar: Google's consent
    /// screen for the calendar scopes, coming back to the usual callback.
    pub fn calendar_connect_url(&self) -> String {
        let nonce = random_secret("");
        let challenge = pkce_challenge(&self.google_verifier(&nonce));
        crate::gcal::google::authorize_url(
            &self.config.google_client_id,
            &self.google_redirect_uri(),
            &self.seal("calendar", CalendarConnect { nonce }, SIGN_IN_TTL_SECS),
            &challenge,
        )
    }
}

/// The rest of `GET /oauth/google/callback` when it finishes connecting
/// Google Calendar: exchange the code, check the account is an allowed one,
/// and hand the tokens to the calendar.
async fn calendar_callback(
    app: &AppState,
    oauth: &OAuth,
    connect: CalendarConnect,
    query: CallbackQuery,
) -> Response {
    const HEADING: &str = "Couldn't connect Google Calendar";
    let Some(calendar) = app.calendar.clone() else {
        return pages::calendar(
            StatusCode::NOT_FOUND,
            HEADING,
            "Google Calendar isn't set up on this server.",
        );
    };
    let Some(code) = query.code.filter(|_| query.error.is_none()) else {
        return pages::calendar(StatusCode::BAD_REQUEST, HEADING, "Connecting was cancelled.");
    };
    let google = calendar.google();
    let verifier = oauth.google_verifier(&connect.nonce);
    let redirect = oauth.google_redirect_uri();
    let exchanged = tokio::task::spawn_blocking(move || google.exchange(&code, &verifier, &redirect)).await;
    let grant = match exchanged {
        Ok(Ok(grant)) => grant,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "Google calendar code exchange failed");
            return pages::calendar(
                StatusCode::BAD_GATEWAY,
                HEADING,
                "Google didn't accept the connection. Try again.",
            );
        }
        Err(e) => {
            tracing::warn!(error = %e, "Google calendar code exchange failed");
            return pages::calendar(
                StatusCode::BAD_GATEWAY,
                HEADING,
                "Google didn't accept the connection. Try again.",
            );
        }
    };
    let now = jiff::Timestamp::now().as_second();
    let email = grant
        .id_token
        .as_deref()
        .ok_or_else(|| "Google's answer has no id_token".to_owned())
        .and_then(|token| google::verified_email(token, &oauth.config.google_client_id, now));
    let email = match email {
        Ok(email) => email,
        Err(message) => {
            tracing::warn!(%message, "Google ID token rejected while connecting a calendar");
            return pages::calendar(
                StatusCode::BAD_GATEWAY,
                HEADING,
                "Google's answer couldn't be checked. Try again.",
            );
        }
    };
    if !oauth.config.allowed_emails.contains(&email) {
        tracing::warn!(%email, "a Google account that isn't allowed tried to connect its calendar");
        return pages::calendar(
            StatusCode::FORBIDDEN,
            HEADING,
            "That Google account can't use this server.",
        );
    }
    match calendar.connected(email, grant).await {
        Ok(()) => pages::calendar(
            StatusCode::OK,
            "Google Calendar connected",
            "Taskdeck can now show your events and write time blocks to its own \"Taskdeck\" calendar. \
             You can close this tab.",
        ),
        Err(e) => pages::calendar(StatusCode::BAD_GATEWAY, HEADING, &e.to_string()),
    }
}

/// `GET /oauth/google/callback`: Google signed the person in (or didn't), or
/// finished connecting their calendar.
pub async fn google_callback(
    State(app): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let oauth = oauth(&app);
    if let Some(connect) = query
        .state
        .as_deref()
        .and_then(|state| oauth.open::<CalendarConnect>("calendar", state))
    {
        return calendar_callback(&app, oauth, connect, query).await;
    }
    let Some(sign_in) = query
        .state
        .as_deref()
        .and_then(|state| oauth.open::<SignIn>("google", state))
    else {
        return pages::error(StatusCode::BAD_REQUEST, "This sign-in has expired.");
    };
    let presented = cookie(&headers, oauth.cookie_name()).map(|value| hash(&value));
    let (Some(browser), Some(nonce)) = (&sign_in.browser, &sign_in.nonce) else {
        return pages::error(StatusCode::BAD_REQUEST, "This sign-in has expired.");
    };
    if presented.as_ref() != Some(browser) {
        return pages::error(
            StatusCode::FORBIDDEN,
            "This sign-in was approved in a different browser.",
        );
    }
    let fail = |error: &str, description: &str| {
        let mut response = client_error(
            &sign_in.redirect_uri,
            sign_in.state.as_deref(),
            error,
            description,
            oauth.issuer(),
        );
        clear_cookie(oauth, &mut response);
        response
    };
    let Some(code) = query.code.filter(|_| query.error.is_none()) else {
        return fail("access_denied", "Google sign-in was cancelled");
    };

    let upstream = Arc::clone(&oauth.upstream);
    let verifier = oauth.google_verifier(nonce);
    let redirect = oauth.google_redirect_uri();
    let exchanged =
        tokio::task::spawn_blocking(move || upstream.google_id_token(&code, &verifier, &redirect))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
    let id_token = match exchanged {
        Ok(token) => token,
        Err(message) => {
            tracing::warn!(%message, "Google code exchange failed");
            return fail("server_error", "signing in with Google failed");
        }
    };
    let now = jiff::Timestamp::now().as_second();
    let email = match google::verified_email(&id_token, &oauth.config.google_client_id, now) {
        Ok(email) => email,
        Err(message) => {
            tracing::warn!(%message, "Google ID token rejected");
            return fail("access_denied", "signing in with Google failed");
        }
    };
    if !oauth.config.allowed_emails.contains(&email) {
        tracing::warn!(%email, "a Google account that isn't allowed tried to sign in");
        return fail("access_denied", "that Google account can't use this server");
    }

    let code = random_secret("tdc_");
    {
        let mut codes = oauth.codes();
        let now = Instant::now();
        codes.retain(|_, c| c.expires > now);
        if codes.len() >= MAX_CODES {
            return fail(
                "temporarily_unavailable",
                "too many sign-ins at once; try again shortly",
            );
        }
        codes.insert(
            code.clone(),
            IssuedCode {
                client_id: sign_in.client_id.clone(),
                client_name: sign_in.client_name.clone(),
                redirect_uri: sign_in.redirect_uri.clone(),
                code_challenge: sign_in.code_challenge.clone(),
                subject: email,
                expires: now + CODE_TTL,
            },
        );
    }
    tracing::info!(client = %sign_in.client_name, "client approved");
    let mut params = vec![("code", code.as_str())];
    if let Some(state) = &sign_in.state {
        params.push(("state", state));
    }
    let mut response = back_to_client(&sign_in.redirect_uri, &params, oauth.issuer());
    clear_cookie(oauth, &mut response);
    response
}

fn clear_cookie(oauth: &OAuth, response: &mut Response) {
    let secure = if oauth.https() { "; Secure" } else { "" };
    let cookie = format!(
        "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}",
        oauth.cookie_name()
    );
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).expect("the cookie is ASCII"),
    );
}

// --- Tokens ------------------------------------------------------------------

/// The form of `POST /oauth/token`.
#[derive(Debug, Deserialize)]
pub struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    client_id: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    resource: Option<String>,
}

fn token_error(error: &str, description: &str) -> Response {
    let mut response = (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": error, "error_description": description })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn token_response(tokens: &IssuedTokens) -> Response {
    let mut response = Json(json!({
        "access_token": tokens.access_token,
        "token_type": "Bearer",
        "expires_in": tokens.expires_in,
        "refresh_token": tokens.refresh_token,
        "scope": tokens.scope,
    }))
    .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `POST /oauth/token`: exchanges a code or a refresh token for tokens.
pub async fn token(State(app): State<AppState>, form: Result<Form<TokenForm>, FormRejection>) -> Response {
    let oauth = oauth(&app);
    let Ok(Form(form)) = form else {
        return token_error("invalid_request", "send a form-encoded body");
    };
    if form.resource.as_ref().is_some_and(|r| *r != oauth.resource()) {
        return token_error(
            "invalid_target",
            "this server issues tokens only for its /mcp endpoint",
        );
    }
    match form.grant_type.as_deref() {
        Some("authorization_code") => exchange_code(&app, oauth, form),
        Some("refresh_token") => {
            let Some(refresh_token) = form.refresh_token else {
                return token_error("invalid_request", "refresh_token is required");
            };
            match app
                .db
                .write(|w| grants::refresh(w, &refresh_token, form.client_id.as_deref()))
            {
                Ok(Refresh::Issued(tokens)) => token_response(&tokens),
                Ok(Refresh::Invalid | Refresh::Reused) => token_error(
                    "invalid_grant",
                    "the refresh token is invalid, expired or revoked",
                ),
                Err(e) => e.into_response(),
            }
        }
        _ => token_error(
            "unsupported_grant_type",
            "use authorization_code or refresh_token",
        ),
    }
}

fn exchange_code(app: &AppState, oauth: &OAuth, form: TokenForm) -> Response {
    let (Some(code), Some(client_id), Some(redirect_uri), Some(verifier)) =
        (form.code, form.client_id, form.redirect_uri, form.code_verifier)
    else {
        return token_error(
            "invalid_request",
            "code, client_id, redirect_uri and code_verifier are required",
        );
    };
    // A code works once, whatever happens next.
    let issued = oauth.codes().remove(&code);
    let Some(issued) = issued.filter(|c| c.expires > Instant::now()) else {
        return token_error("invalid_grant", "the code is invalid, expired or already used");
    };
    if issued.client_id != client_id || issued.redirect_uri != redirect_uri {
        return token_error(
            "invalid_grant",
            "the code was issued to another client or redirect_uri",
        );
    }
    if !pkce_shaped(&verifier) || pkce_challenge(&verifier) != issued.code_challenge {
        return token_error("invalid_grant", "the code_verifier doesn't match");
    }
    let grant = NewGrant {
        client_id: issued.client_id,
        client_name: issued.client_name,
        subject: issued.subject,
        resource: oauth.resource(),
        scope: SCOPE.to_owned(),
    };
    match app.db.write(|w| grants::create_grant(w, &grant)) {
        Ok(tokens) => token_response(&tokens),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| vars.get(name).cloned()
    }

    const BASE: &[(&str, &str)] = &[
        ("TASKDECK_GOOGLE_CLIENT_ID", "cid"),
        ("TASKDECK_GOOGLE_CLIENT_SECRET", "secret"),
        ("TASKDECK_PUBLIC_URL", "https://Tasks.Example.com:443/"),
        (
            "TASKDECK_OAUTH_ALLOWED_EMAILS",
            " Me@Example.com , you@example.com",
        ),
    ];

    #[test]
    fn oauth_is_off_without_a_google_client() {
        assert!(OAuthConfig::from_lookup(lookup(&[])).unwrap().is_none());
    }

    #[test]
    fn reads_and_checks_the_settings() {
        let config = OAuthConfig::from_lookup(lookup(BASE)).unwrap().unwrap();
        assert_eq!(config.public_url, "https://tasks.example.com");
        assert_eq!(config.allowed_emails, ["me@example.com", "you@example.com"]);
        assert_eq!(
            config.clients,
            Clients::Only(DEFAULT_CLIENTS.iter().map(|&s| s.to_owned()).collect())
        );

        let missing = OAuthConfig::from_lookup(lookup(&[("TASKDECK_GOOGLE_CLIENT_ID", "cid")]));
        assert!(missing.unwrap_err().contains("TASKDECK_PUBLIC_URL"));
    }

    #[test]
    fn clients_can_be_listed_or_opened_up() {
        let with = |clients: &str| {
            let mut vars = BASE.to_vec();
            vars.push(("TASKDECK_OAUTH_CLIENTS", clients));
            OAuthConfig::from_lookup(lookup(&vars)).map(|c| c.unwrap().clients)
        };
        assert_eq!(with("*").unwrap(), Clients::Any);
        assert_eq!(
            with("https://a.example.com/c.json").unwrap(),
            Clients::Only(vec!["https://a.example.com/c.json".into()])
        );
        assert!(with("http://a.example.com/c.json").is_err());
    }

    #[test]
    fn the_public_url_must_be_an_https_origin() {
        assert_eq!(
            public_url("https://tasks.example.com").unwrap(),
            "https://tasks.example.com"
        );
        assert_eq!(
            public_url("HTTPS://TASKS.example.com:443").unwrap(),
            "https://tasks.example.com"
        );
        assert_eq!(
            public_url("https://tasks.example.com:8443").unwrap(),
            "https://tasks.example.com:8443"
        );
        assert_eq!(
            public_url("http://localhost:8080").unwrap(),
            "http://localhost:8080"
        );
        assert!(public_url("http://tasks.example.com").is_err());
        assert!(public_url("https://tasks.example.com/app").is_err());
        assert!(public_url("tasks.example.com").is_err());
    }

    #[test]
    fn pkce_matches_the_rfc_example() {
        // RFC 7636, appendix B.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(pkce_shaped("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        assert!(!pkce_shaped("short"));
        assert!(!pkce_shaped(&"a/".repeat(30)));
    }

    struct NoUpstream;
    impl Upstream for NoUpstream {
        fn client_document(&self, _: &str) -> Result<String, String> {
            Err("offline".into())
        }
        fn google_id_token(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("offline".into())
        }
    }

    #[test]
    fn sealed_requests_resist_tampering_and_expire() {
        let config = OAuthConfig::from_lookup(lookup(BASE)).unwrap().unwrap();
        let oauth = OAuth::new(config.clone(), Arc::new(NoUpstream));
        let sealed = oauth.seal("consent", "hello", 60);
        assert_eq!(oauth.open::<String>("consent", &sealed).as_deref(), Some("hello"));
        assert!(
            oauth.open::<String>("google", &sealed).is_none(),
            "bound to its purpose"
        );
        let (payload, tag) = sealed.split_once('.').unwrap();
        let forged = format!(
            "{}.{tag}",
            URL_SAFE_NO_PAD.encode(r#"{"exp":9999999999,"data":"evil"}"#)
        );
        assert!(oauth.open::<String>("consent", &forged).is_none());
        assert!(oauth.open::<String>("consent", &format!("{payload}.")).is_none());
        assert!(
            oauth
                .open::<String>("consent", &oauth.seal("consent", "old", -1))
                .is_none()
        );
        // Another server (or this one after a restart) has another key.
        let other = OAuth::new(config, Arc::new(NoUpstream));
        assert!(other.open::<String>("consent", &sealed).is_none());
    }
}
