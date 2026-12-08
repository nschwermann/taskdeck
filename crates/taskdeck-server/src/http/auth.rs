//! Bearer-token authentication for `/v1`.

use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;

use super::AppState;
use crate::db::tokens::{self, Actor};
use crate::error::AppError;

/// Rejects requests without a valid `Authorization: Bearer <token>` header,
/// and attaches the token's [`Actor`] to the ones it lets through.
pub async fn require_token(
    State(app): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let secret = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(AppError::Unauthorized)?;
    let actor = app
        .db
        .read(|conn| tokens::authenticate(conn, secret.trim()))?
        .ok_or(AppError::Unauthorized)?;
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

/// The actor of an authenticated request, for handlers to record who did what.
pub struct AuthedActor(pub Actor);

impl<S: Send + Sync> FromRequestParts<S> for AuthedActor {
    type Rejection = AppError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let actor = parts.extensions.get::<Actor>().cloned();
        std::future::ready(actor.map(Self).ok_or(AppError::Unauthorized))
    }
}
