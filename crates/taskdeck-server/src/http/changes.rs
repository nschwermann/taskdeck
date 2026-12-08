//! `/v1/changes`

use axum::extract::State;
use taskdeck_core::api::{Changes, ChangesQuery};

use super::{ApiJson, ApiQuery, AppState};
use crate::db::changes;
use crate::error::AppResult;
use crate::openapi::BadRequest;

/// Every list, task, project and category written since `since`, deleted rows
/// included. Clients keep a local copy in sync by calling this with the
/// previous response's `cursor`.
#[utoipa::path(get, operation_id = "getChanges", path = "/v1/changes", tag = "sync", params(ChangesQuery),
    responses((status = 200, body = Changes), (status = 400, response = BadRequest)))]
pub async fn since(
    State(app): State<AppState>,
    ApiQuery(query): ApiQuery<ChangesQuery>,
) -> AppResult<ApiJson<Changes>> {
    app.db
        .read(|conn| changes::since(conn, query.since.unwrap_or(0)))
        .map(ApiJson)
}
