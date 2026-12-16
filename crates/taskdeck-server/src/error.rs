//! The server's error type and how it becomes an HTTP response.

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use taskdeck_core::ValidationError;
use taskdeck_core::api::Problem;

/// Anything a request can fail with.
///
/// Every variant maps to one HTTP status and renders as RFC 9457 problem
/// details, so clients handle errors in one place.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// The input broke a domain rule.
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// The request body, path or query could not be parsed.
    #[error("{0}")]
    BadRequest(String),
    /// No live row has this id.
    #[error("{0} not found")]
    NotFound(&'static str),
    /// The request clashes with existing data, such as a duplicate slug.
    #[error("{0}")]
    Conflict(String),
    /// No valid token was presented.
    #[error("a valid bearer token is required")]
    Unauthorized,
    /// The token is valid but may not do this, such as an agent token
    /// connecting a Google account.
    #[error("{0}")]
    Forbidden(String),
    /// An outside service (Google, Claude) failed or refused.
    #[error("{0}")]
    Upstream(String),
    /// A limit was reached, such as the day's plans; try again later.
    #[error("{0}")]
    TooManyRequests(String),
    /// The server isn't set up for this, such as planning without a Claude
    /// API key.
    #[error("{0}")]
    Unavailable(String),
    /// The database failed. Details are logged, never sent to the client.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    /// Stored data could not be decoded. Details are logged, never sent.
    #[error("corrupt stored data: {0}")]
    Corrupt(String),
}

impl AppError {
    /// The HTTP status this error is reported with.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Database(_) | Self::Corrupt(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Turns a unique-constraint violation into a [`AppError::Conflict`] with
    /// `message`, and passes any other error through.
    pub fn on_unique_violation(err: rusqlite::Error, message: impl FnOnce() -> String) -> Self {
        match err {
            rusqlite::Error::SqliteFailure(e, _)
                if e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
            {
                Self::Conflict(message())
            }
            other => Self::Database(other),
        }
    }

    fn problem(&self) -> Problem {
        let status = self.status();
        let (detail, field) = match self {
            Self::Validation(e) => (Some(e.message.clone()), Some(e.field.to_owned())),
            Self::Database(_) | Self::Corrupt(_) => (None, None),
            other => (Some(other.to_string()), None),
        };
        Problem {
            kind: "about:blank".to_owned(),
            title: status.canonical_reason().unwrap_or("Error").to_owned(),
            status: status.as_u16(),
            detail,
            field,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if self.status().is_server_error() {
            tracing::error!(error = %self, "request failed");
        }
        let status = self.status();
        let body = serde_json::to_vec(&self.problem()).expect("Problem always serializes");
        let mut response = (status, body).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/problem+json"),
        );
        if matches!(self, Self::Unauthorized) {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        // Serde's message names the field and the rule it broke, which is what
        // a client needs to fix the request.
        Self::BadRequest(rejection.body_text())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

impl From<PathRejection> for AppError {
    fn from(rejection: PathRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

/// The result type of every handler and repository function.
pub type AppResult<T> = Result<T, AppError>;
