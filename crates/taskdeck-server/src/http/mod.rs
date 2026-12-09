//! The HTTP layer: routing, authentication, extractors and handlers.
//!
//! Handlers are thin. Each one unpacks the request, calls one function in
//! [`crate::db`] inside [`Db::read`] or [`Db::write`], and wraps the result.
//! The rules live in `db`, and the types in `taskdeck_core::api`.
//!
//! Handlers call SQLite synchronously on the runtime's only thread. For one
//! person's data a query takes microseconds, so that beats handing it to a
//! blocking thread pool, which would cost memory for no gain.

mod auth;
pub mod categories;
pub mod changes;
pub mod lists;
pub mod projects;
pub mod tasks;

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

pub use self::auth::AuthedActor;
use crate::curator::Curator;
use crate::db::Db;
use crate::error::AppError;

/// What every handler can reach.
#[derive(Clone)]
pub struct AppState {
    /// The database.
    pub db: Arc<Db>,
    /// Tidies new tasks from devices, if it's on.
    pub curator: Option<Curator>,
}

impl AppState {
    /// Wraps a database for sharing across requests.
    pub fn new(db: Db) -> Self {
        Self {
            db: Arc::new(db),
            curator: None,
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
}

/// The largest request body the API accepts.
const MAX_BODY_BYTES: usize = 128 * 1024;

/// Builds the whole application: `/healthz` plus the authenticated `/v1` API.
pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/lists", get(lists::all).post(lists::create))
        .route(
            "/lists/{id}",
            get(lists::get).patch(lists::update).delete(lists::delete),
        )
        .route("/tasks", get(tasks::all).post(tasks::create))
        .route(
            "/tasks/{id}",
            get(tasks::get).patch(tasks::update).delete(tasks::delete),
        )
        .route("/tasks/{id}/complete", post(tasks::complete))
        .route("/tasks/{id}/reopen", post(tasks::reopen))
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
        .route("/changes", get(changes::since))
        // The largest valid body (a task with 20,000 characters of notes) is
        // well under this; axum's default would allow 2 MiB.
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_token));

    Router::new()
        .route("/healthz", get(health))
        .nest("/v1", v1)
        .fallback(|| async { AppError::NotFound("route") })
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
