//! The HTTP layer: routing, authentication, extractors and handlers.
//!
//! Handlers are thin. Each one unpacks the request, calls one function in
//! [`crate::db`] inside [`Db::read`] or [`Db::write`], and wraps the result.
//! The rules live in `db`, and the types in `taskdeck_core::api`.
//!
//! `/mcp` (see [`crate::mcp`]) and, when OAuth is configured, the OAuth
//! endpoints (see [`crate::oauth`]) sit beside `/v1`.
//!
//! Handlers call SQLite synchronously on the runtime's only thread. For one
//! person's data a query takes microseconds, so that beats handing it to a
//! blocking thread pool, which would cost memory for no gain.

mod auth;
pub mod blocks;
pub mod calendar;
pub mod categories;
pub mod changes;
pub mod lists;
pub mod plan;
pub mod projects;
pub mod tasks;

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use self::auth::AuthedActor;
use crate::curator::Curator;
use crate::db::Db;
use crate::error::AppError;
use crate::gcal::GoogleCalendar;
use crate::mcp::TaskdeckMcp;
use crate::oauth::{self, OAuth};
use crate::planner::Planner;

/// What every handler can reach.
#[derive(Clone)]
pub struct AppState {
    /// The database.
    pub db: Arc<Db>,
    /// Tidies new tasks from devices, if it's on.
    pub curator: Option<Curator>,
    /// Proposes plans for a day, when a Claude API key is set.
    pub planner: Option<Arc<Planner>>,
    /// Signs MCP clients in, if it's configured.
    pub oauth: Option<Arc<OAuth>>,
    /// Reads the person's Google Calendar and writes blocks to it, when the
    /// server's Google client is configured.
    pub calendar: Option<Arc<GoogleCalendar>>,
    /// The person's IANA time zone, if known, for the MCP tools' instructions.
    pub time_zone: Option<String>,
}

impl AppState {
    /// Wraps a database for sharing across requests.
    pub fn new(db: Db) -> Self {
        Self {
            db: Arc::new(db),
            curator: None,
            planner: None,
            oauth: None,
            calendar: None,
            time_zone: None,
        }
    }

    /// Reads and writes Google Calendar through `calendar`.
    #[must_use]
    pub fn with_calendar(self, calendar: Arc<GoogleCalendar>) -> Self {
        Self {
            calendar: Some(calendar),
            ..self
        }
    }

    /// Hands new tasks from devices to `curator`.
    #[must_use]
    pub fn with_curator(self, curator: Curator) -> Self {
        Self {
            curator: Some(curator),
            ..self
        }
    }

    /// Plans days with `planner`.
    #[must_use]
    pub fn with_planner(self, planner: Planner) -> Self {
        Self {
            planner: Some(Arc::new(planner)),
            ..self
        }
    }

    /// Lets MCP clients sign in through `oauth`.
    #[must_use]
    pub fn with_oauth(self, oauth: OAuth) -> Self {
        Self {
            oauth: Some(Arc::new(oauth)),
            ..self
        }
    }

    /// Tells MCP clients the person's time zone.
    #[must_use]
    pub fn with_time_zone(self, zone: impl Into<String>) -> Self {
        Self {
            time_zone: Some(zone.into()),
            ..self
        }
    }
}

/// The largest request body the API accepts.
const MAX_BODY_BYTES: usize = 128 * 1024;

/// The largest form the OAuth endpoints accept.
const MAX_FORM_BYTES: usize = 16 * 1024;

/// Builds the whole application: `/healthz`, the authenticated `/v1` API and
/// `/mcp`, and the OAuth endpoints if OAuth is configured.
pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/lists", get(lists::all).post(lists::create))
        .route(
            "/lists/{id}",
            get(lists::get).patch(lists::update).delete(lists::delete),
        )
        .route("/lists/{id}/apply", post(lists::apply))
        .route("/tasks", get(tasks::all).post(tasks::create))
        .route(
            "/tasks/{id}",
            get(tasks::get).patch(tasks::update).delete(tasks::delete),
        )
        .route("/tasks/{id}/complete", post(tasks::complete))
        .route("/tasks/{id}/reopen", post(tasks::reopen))
        .route("/tasks/{id}/skip", post(tasks::skip))
        .route("/tasks/{id}/move", post(tasks::move_task))
        .route("/tasks/{id}/events", get(tasks::events).post(tasks::record_event))
        .route("/projects", get(projects::all).post(projects::create))
        .route(
            "/projects/{id}",
            get(projects::get)
                .patch(projects::update)
                .delete(projects::delete),
        )
        .route("/categories", get(categories::all).post(categories::create))
        .route(
            "/categories/{id}",
            get(categories::get)
                .patch(categories::update)
                .delete(categories::delete),
        )
        .route("/blocks", get(blocks::all).post(blocks::create))
        .route(
            "/blocks/{id}",
            get(blocks::get).patch(blocks::update).delete(blocks::delete),
        )
        .route("/blocks/{id}/skip", post(blocks::skip))
        .route("/agenda", get(blocks::agenda))
        .route("/calendar", get(calendar::status).delete(calendar::disconnect))
        .route("/calendar/connect", post(calendar::connect))
        .route("/calendar/calendars", get(calendar::calendars))
        .route("/calendar/read", put(calendar::set_read))
        .route("/calendar/events", get(calendar::events))
        .route("/plan", get(plan::status).post(plan::plan))
        .route("/changes", get(changes::since))
        // The largest valid body (a task with 20,000 characters of notes) is
        // well under this; axum's default would allow 2 MiB.
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_token));

    let mcp = TaskdeckMcp::new(Arc::clone(&state.db), state.time_zone.as_deref())
        .with_calendar(state.calendar.clone());
    let mcp = Router::new()
        .route_service("/mcp", mcp.service())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_mcp_token,
        ));

    let mut app = Router::new()
        .route("/healthz", get(health))
        .nest("/v1", v1)
        .merge(mcp);
    if state.oauth.is_some() {
        let sign_in = Router::new()
            .route(
                "/.well-known/oauth-protected-resource",
                get(oauth::resource_metadata),
            )
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                get(oauth::resource_metadata),
            )
            .route(
                "/.well-known/oauth-authorization-server",
                get(oauth::server_metadata),
            )
            .route("/oauth/authorize", get(oauth::authorize).post(oauth::decide))
            .route("/oauth/google/callback", get(oauth::google_callback))
            .route("/oauth/token", post(oauth::token))
            .layer(DefaultBodyLimit::max(MAX_FORM_BYTES));
        app = app.merge(sign_in);
    }
    app.fallback(|| async { AppError::NotFound("route") })
        .layer(middleware::from_fn(log_request))
        .with_state(state)
}

/// Reports that the server is up and its database answers.
#[utoipa::path(
    get,
    operation_id = "health",
    path = "/healthz",
    tag = "meta",
    security(()),
    responses((status = 200, description = "The server is up and its database answers", body = String)),
)]
pub async fn health(State(app): State<AppState>) -> Result<&'static str, AppError> {
    app.db
        .read(|conn| Ok(conn.query_row("SELECT 1", [], |_| Ok(()))?))?;
    Ok("ok")
}

/// Logs one line per request: method, path, status and duration.
async fn log_request(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    let status = response.status().as_u16();
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    if path != "/healthz" {
        tracing::info!(%method, %path, status, elapsed_ms = format!("{elapsed_ms:.1}"), "request");
    }
    response
}

/// A JSON body or response whose parse errors become problem details.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(AppError))]
pub struct ApiJson<T>(pub T);

impl<T: Serialize> IntoResponse for ApiJson<T> {
    fn into_response(self) -> Response {
        Json(self.0).into_response()
    }
}

/// A JSON body that may be left out: an empty body (or `null`) reads as
/// `T::default()`.
/// Lets an endpoint gain optional fields without breaking clients that send
/// no body at all.
pub struct OptionalJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Default> FromRequest<S> for OptionalJson<T> {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = axum::body::Bytes::from_request(request, state)
            .await
            .map_err(|rejection| AppError::BadRequest(rejection.body_text()))?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self(T::default()));
        }
        serde_json::from_slice::<Option<T>>(&bytes)
            .map(|body| Self(body.unwrap_or_default()))
            .map_err(|e| AppError::BadRequest(format!("Failed to deserialize the JSON body: {e}")))
    }
}

/// A query string whose parse errors become problem details.
#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(AppError))]
pub struct ApiQuery<T>(pub T);

/// A path parameter whose parse errors become problem details.
#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(AppError))]
pub struct ApiPath<T>(pub T);

/// The response to a successful create: `201 Created` with the new resource.
pub struct Created<T>(pub T);

impl<T: Serialize> IntoResponse for Created<T> {
    fn into_response(self) -> Response {
        (StatusCode::CREATED, Json(self.0)).into_response()
    }
}
