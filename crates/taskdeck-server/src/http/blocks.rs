//! `/v1/blocks` and `/v1/agenda`

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{Agenda, AgendaQuery, Block, BlockPatch, BlockQuery, NewBlock, SkipBlock};

use super::{ApiJson, ApiPath, ApiQuery, AppState, AuthedActor, Created};
use crate::db::{blocks, templates};
use crate::error::AppResult;
use crate::openapi::{BadRequest, Invalid, NotFound};

/// Time blocks, by first day and start time. A repeating block appears once;
/// `GET /v1/agenda` lists each day it happens on.
#[utoipa::path(get, operation_id = "listBlocks", path = "/v1/blocks", tag = "blocks", params(BlockQuery),
    responses((status = 200, body = [Block]), (status = 400, response = BadRequest)))]
pub async fn all(
    State(app): State<AppState>,
    ApiQuery(query): ApiQuery<BlockQuery>,
) -> AppResult<ApiJson<Vec<Block>>> {
    app.db.read(|conn| blocks::list(conn, &query)).map(ApiJson)
}

/// One time block.
#[utoipa::path(get, operation_id = "getBlock", path = "/v1/blocks/{id}", tag = "blocks",
    params(("id" = String, Path, description = "The block's id")),
    responses((status = 200, body = Block), (status = 404, response = NotFound)))]
pub async fn get(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<ApiJson<Block>> {
    app.db.read(|conn| blocks::get(conn, &id)).map(ApiJson)
}

/// Sets time aside: for a task, or free-standing with a title such as
/// "Focus". Times are local wall-clock, like a due time, and a block ends by
/// midnight. A repeating block of a task ends when the task is done.
#[utoipa::path(post, operation_id = "createBlock", path = "/v1/blocks", tag = "blocks", request_body = NewBlock,
    responses(
        (status = 201, body = Block),
        (status = 400, response = BadRequest),
        (status = 422, response = Invalid),
    ))]
pub async fn create(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiJson(input): ApiJson<NewBlock>,
) -> AppResult<Created<Block>> {
    app.db
        .write(|w| blocks::create(w, &actor.name, input))
        .map(Created)
}

/// Changes some of a block's fields. A repeating block's `date` is its first
/// day, and moves to the first day its rule names: send `recurrence` too to
/// change which days it repeats on.
#[utoipa::path(patch, operation_id = "updateBlock", path = "/v1/blocks/{id}", tag = "blocks", request_body = BlockPatch,
    params(("id" = String, Path, description = "The block's id")),
    responses(
        (status = 200, body = Block),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn update(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<BlockPatch>,
) -> AppResult<ApiJson<Block>> {
    app.db.write(|w| blocks::update(w, &id, patch)).map(ApiJson)
}

/// Deletes a block, every day of it if it repeats. To drop one day of a
/// repeating block, skip it instead.
#[utoipa::path(delete, operation_id = "deleteBlock", path = "/v1/blocks/{id}", tag = "blocks",
    params(("id" = String, Path, description = "The block's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound)))]
pub async fn delete(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<StatusCode> {
    app.db.write(|w| blocks::delete(w, &id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Skips one day of a repeating block, keeping the rest.
#[utoipa::path(post, operation_id = "skipBlock", path = "/v1/blocks/{id}/skip", tag = "blocks", request_body = SkipBlock,
    params(("id" = String, Path, description = "The block's id")),
    responses(
        (status = 200, body = Block),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn skip(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<SkipBlock>,
) -> AppResult<ApiJson<Block>> {
    app.db.write(|w| blocks::skip(w, &id, &input.date)).map(ApiJson)
}

/// The plan for one or more days: every time block on them (repeating ones
/// expanded), the open tasks due, and, when the days include today, the open
/// tasks overdue from before them. Defaults to today in the server's time zone.
/// With Google Calendar connected it also has the person's events, and each
/// block lists the busy events that overlap it (`clashes`); if Google can't
/// be read, `calendar_error` says why and `events` is empty.
#[utoipa::path(get, operation_id = "getAgenda", path = "/v1/agenda", tag = "blocks", params(AgendaQuery),
    responses((status = 200, body = Agenda), (status = 400, response = BadRequest), (status = 422, response = Invalid)))]
pub async fn agenda(
    State(app): State<AppState>,
    ApiQuery(query): ApiQuery<AgendaQuery>,
) -> AppResult<ApiJson<Agenda>> {
    templates::catch_up(&app.db);
    crate::gcal::agenda(&app.db, app.calendar.as_ref(), &query)
        .await
        .map(ApiJson)
}
