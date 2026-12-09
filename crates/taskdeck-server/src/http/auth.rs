//! Bearer-token authentication for `/v1` and `/mcp`.

use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::AppState;
use crate::db::oauth as grants;
use crate::db::tokens::{self, Actor};
use crate::error::AppError;

fn bearer(request: &Request) -> Option<&str> {
    request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
}

/// Like [`require_token`], for `/mcp`: accepts an API token or an OAuth
/// access token issued for `/mcp`. A request without one gets a 401 whose
/// `WWW-Authenticate` header points to the OAuth metadata, which is how MCP
/// clients discover how to sign in.
pub async fn require_mcp_token(State(app): State<AppState>, mut request: Request, next: Next) -> Response {
    let secret = bearer(&request).map(str::to_owned);
    let actor = match &secret {
        None => Ok(None),
        Some(secret) if secret.starts_with(grants::ACCESS_PREFIX) => match &app.oauth {
            Some(oauth) => app
                .db
                .read(|conn| grants::authenticate(conn, secret, &oauth.resource())),
            None => Ok(None),
        },
        Some(secret) => app.db.read(|conn| tokens::authenticate(conn, secret)),
    };
    match actor {
        Ok(Some(actor)) => {
            request.extensions_mut().insert(actor);
            next.run(request).await
        }
        Ok(None) => {
            let mut response = AppError::Unauthorized.into_response();
            if let Some(oauth) = &app.oauth {
                response
                    .headers_mut()
                    .insert(WWW_AUTHENTICATE, oauth.challenge(secret.is_some()));
            }
            response
        }
        Err(e) => e.into_response(),
    }
}

/// Rejects requests without a valid `Authorization: Bearer <token>` header,
/// and attaches the token's [`Actor`] to the ones it lets through.
pub async fn require_token(
    State(app): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let secret = bearer(&request).ok_or(AppError::Unauthorized)?;
    let actor = app
        .db
        .read(|conn| tokens::authenticate(conn, secret))?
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
