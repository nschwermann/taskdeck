//! `/v1/lists`

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{List, ListPatch, NewList};

use super::{ApiJson, ApiPath, AppState, Created};
use crate::db::lists;
use crate::error::AppResult;
use crate::openapi::{BadRequest, Conflict, Invalid, NotFound};

/// Every list, in order.
#[utoipa::path(get, operation_id = "listLists", path = "/v1/lists", tag = "lists",
    responses((status = 200, body = [List])))]
pub async fn all(State(app): State<AppState>) -> AppResult<ApiJson<Vec<List>>> {
    app.db.read(lists::all).map(ApiJson)
}

/// One list.
#[utoipa::path(get, operation_id = "getList", path = "/v1/lists/{id}", tag = "lists",
    params(("id" = String, Path, description = "The list's id")),
    responses((status = 200, body = List), (status = 404, response = NotFound)))]
pub async fn get(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<ApiJson<List>> {
    app.db.read(|conn| lists::get(conn, &id)).map(ApiJson)
}

/// Creates a list at the end.
#[utoipa::path(post, operation_id = "createList", path = "/v1/lists", tag = "lists", request_body = NewList,
    responses((status = 201, body = List), (status = 400, response = BadRequest), (status = 422, response = Invalid)))]
pub async fn create(
    State(app): State<AppState>,
    ApiJson(input): ApiJson<NewList>,
) -> AppResult<Created<List>> {
    app.db.write(|w| lists::create(w, &input.name)).map(Created)
}

/// Renames a list.
#[utoipa::path(patch, operation_id = "updateList", path = "/v1/lists/{id}", tag = "lists", request_body = ListPatch,
    params(("id" = String, Path, description = "The list's id")),
    responses((status = 200, body = List), (status = 404, response = NotFound), (status = 422, response = Invalid)))]
pub async fn update(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<ListPatch>,
) -> AppResult<ApiJson<List>> {
    app.db.write(|w| lists::update(w, &id, patch)).map(ApiJson)
}

/// Deletes a list and every task in it. The last list can't be deleted.
#[utoipa::path(delete, operation_id = "deleteList", path = "/v1/lists/{id}", tag = "lists",
    params(("id" = String, Path, description = "The list's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound), (status = 409, response = Conflict)))]
pub async fn delete(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<StatusCode> {
    app.db.write(|w| lists::delete(w, &id))?;
    Ok(StatusCode::NO_CONTENT)
}
