//! `/v1/lists`

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{Applied, ApplyTemplate, List, ListPatch, NewList};

use super::{ApiJson, ApiPath, AppState, AuthedActor, Created};
use crate::db::{lists, templates};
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

/// Creates a list at the end: an ordinary list, a template, or a routine (a
/// template with a repeat rule, which applies itself to the inbox on the days
/// the rule names).
#[utoipa::path(post, operation_id = "createList", path = "/v1/lists", tag = "lists", request_body = NewList,
    responses((status = 201, body = List), (status = 400, response = BadRequest), (status = 422, response = Invalid)))]
pub async fn create(
    State(app): State<AppState>,
    ApiJson(input): ApiJson<NewList>,
) -> AppResult<Created<List>> {
    app.db.write(|w| lists::create_new(w, input)).map(Created)
}

/// Renames a list, marks or unmarks it as a template, or sets its routine:
/// the repeat rule and the time its blocks start. A routine runs on the
/// first day its new rule names from today.
#[utoipa::path(patch, operation_id = "updateList", path = "/v1/lists/{id}", tag = "lists", request_body = ListPatch,
    params(("id" = String, Path, description = "The list's id")),
    responses(
        (status = 200, body = List),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn update(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<ListPatch>,
) -> AppResult<ApiJson<List>> {
    app.db.write(|w| lists::update(w, &id, patch)).map(ApiJson)
}

/// Copies a template's open tasks onto a day: each top-level task in order,
/// with its open subtasks, due on `date` (at the task's own due time, if it
/// has one), into the inbox or `list_id`. Title, notes, priority, length,
/// labels, tags and a reminder relative to the due time are copied; the
/// repeat rule isn't. With `start`, a time block is laid out for each copy
/// without a due time, one after another, until midnight.
#[utoipa::path(post, operation_id = "applyTemplate", path = "/v1/lists/{id}/apply", tag = "lists",
    request_body = ApplyTemplate,
    params(("id" = String, Path, description = "The template list's id")),
    responses(
        (status = 201, body = Applied),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn apply(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<ApplyTemplate>,
) -> AppResult<Created<Applied>> {
    app.db
        .write(|w| templates::apply(w, &actor.name, &id, &input))
        .map(Created)
}

/// Deletes a list and every task in it. The last list that isn't a template
/// can't be deleted.
#[utoipa::path(delete, operation_id = "deleteList", path = "/v1/lists/{id}", tag = "lists",
    params(("id" = String, Path, description = "The list's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound), (status = 409, response = Conflict)))]
pub async fn delete(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<StatusCode> {
    app.db.write(|w| lists::delete(w, &id))?;
    Ok(StatusCode::NO_CONTENT)
}
