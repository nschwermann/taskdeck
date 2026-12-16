//! `/v1/tasks`

use axum::extract::State;
use axum::http::StatusCode;
use serde_json::Value;
use taskdeck_core::api::{
    MoveTask, NewTask, NewTaskEvent, Occurrence, Task, TaskEvent, TaskPatch, TaskQuery, TaskStatus,
};

use super::{ApiJson, ApiPath, ApiQuery, AppState, AuthedActor, Created, OptionalJson};
use crate::db::tokens::TokenKind;
use crate::db::{events, lists, tasks, templates};
use crate::error::{AppError, AppResult};
use crate::openapi::{BadRequest, Conflict, Invalid, NotFound};

/// Tasks matching the filters, in display order: by list, each top-level task
/// followed by its subtasks.
#[utoipa::path(get, operation_id = "listTasks", path = "/v1/tasks", tag = "tasks", params(TaskQuery),
    responses((status = 200, body = [Task]), (status = 400, response = BadRequest)))]
pub async fn all(
    State(app): State<AppState>,
    ApiQuery(query): ApiQuery<TaskQuery>,
) -> AppResult<ApiJson<Vec<Task>>> {
    templates::catch_up(&app.db);
    app.db.read(|conn| tasks::list(conn, &query)).map(ApiJson)
}

/// One task.
#[utoipa::path(get, operation_id = "getTask", path = "/v1/tasks/{id}", tag = "tasks",
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 200, body = Task), (status = 404, response = NotFound)))]
pub async fn get(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<ApiJson<Task>> {
    app.db.read(|conn| tasks::get(conn, &id)).map(ApiJson)
}

/// Creates a task. A top-level task goes first in its list; a subtask goes
/// last under its parent. When the server has a curator, a task created with a
/// device token is then tidied in the background: dates and urgency in the
/// title move into fields, and it may be filed under an existing project,
/// category or tag. The change arrives through `/v1/changes` like any other.
#[utoipa::path(post, operation_id = "createTask", path = "/v1/tasks", tag = "tasks", request_body = NewTask,
    responses(
        (status = 201, body = Task),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn create(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiJson(input): ApiJson<NewTask>,
) -> AppResult<Created<Task>> {
    // Imports and agents send structured tasks; people type in a hurry. A
    // template's tasks are never curated.
    let curate = actor.kind == TokenKind::Device && input.external_id.is_none();
    let task = app.db.write(|w| tasks::create(w, &actor.name, input))?;
    if curate
        && let Some(curator) = &app.curator
        && !app.db.read(|conn| lists::get(conn, &task.list_id))?.template
    {
        curator.submit(task.id.clone());
    }
    Ok(Created(task))
}

/// Changes some of a task's fields. Absent fields are left alone, and `null`
/// clears a nullable field.
#[utoipa::path(patch, operation_id = "updateTask", path = "/v1/tasks/{id}", tag = "tasks", request_body = TaskPatch,
    params(("id" = String, Path, description = "The task's id")),
    responses(
        (status = 200, body = Task),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn update(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<TaskPatch>,
) -> AppResult<ApiJson<Task>> {
    app.db
        .write(|w| tasks::update(w, &actor.name, &id, patch))
        .map(ApiJson)
}

/// Deletes a task and its subtasks.
#[utoipa::path(delete, operation_id = "deleteTask", path = "/v1/tasks/{id}", tag = "tasks",
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound)))]
pub async fn delete(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
) -> AppResult<StatusCode> {
    app.db.write(|w| tasks::delete(w, &actor.name, &id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks a task done. Completing a done task changes nothing.
///
/// A repeating task stays open and moves to its next occurrence instead: the
/// first after both its due date and today, or for an `after done` rule, that
/// long after today. Its reminder and subtasks move with it, and its subtasks
/// reopen. When the rule has no occurrence left, the task is closed. Send the
/// `occurrence` you saw to make a retry (or a second device) harmless.
#[utoipa::path(post, operation_id = "completeTask", path = "/v1/tasks/{id}/complete", tag = "tasks",
    request_body = Occurrence,
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 200, body = Task), (status = 400, response = BadRequest), (status = 404, response = NotFound)))]
pub async fn complete(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    OptionalJson(body): OptionalJson<Occurrence>,
) -> AppResult<ApiJson<Task>> {
    app.db
        .write(|w| tasks::set_status(w, &actor.name, &id, TaskStatus::Done, body.occurrence.as_ref()))
        .map(ApiJson)
}

/// Marks a done task open again.
///
/// For a repeating task that is still open, sending the `occurrence` it was
/// completed (or skipped) from moves it back there, if that was the last
/// thing to move it.
#[utoipa::path(post, operation_id = "reopenTask", path = "/v1/tasks/{id}/reopen", tag = "tasks",
    request_body = Occurrence,
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 200, body = Task), (status = 400, response = BadRequest), (status = 404, response = NotFound)))]
pub async fn reopen(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    OptionalJson(body): OptionalJson<Occurrence>,
) -> AppResult<ApiJson<Task>> {
    app.db
        .write(|w| tasks::set_status(w, &actor.name, &id, TaskStatus::Open, body.occurrence.as_ref()))
        .map(ApiJson)
}

/// Skips the current occurrence of a repeating task: it moves to the next one
/// as if completed, but the history records a skip. Send the `occurrence`
/// you saw to make a retry harmless.
#[utoipa::path(post, operation_id = "skipTask", path = "/v1/tasks/{id}/skip", tag = "tasks",
    request_body = Occurrence,
    params(("id" = String, Path, description = "The task's id")),
    responses(
        (status = 200, body = Task),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn skip(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    OptionalJson(body): OptionalJson<Occurrence>,
) -> AppResult<ApiJson<Task>> {
    app.db
        .write(|w| tasks::skip(w, &actor.name, &id, body.occurrence.as_ref()))
        .map(ApiJson)
}

/// Moves a task to another list, under another parent, or after another
/// sibling. Subtasks follow their parent to a new list.
#[utoipa::path(post, operation_id = "moveTask", path = "/v1/tasks/{id}/move", tag = "tasks", request_body = MoveTask,
    params(("id" = String, Path, description = "The task's id")),
    responses(
        (status = 200, body = Task),
        (status = 400, response = BadRequest),
        (status = 404, response = NotFound),
        (status = 422, response = Invalid),
    ))]
pub async fn move_task(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<MoveTask>,
) -> AppResult<ApiJson<Task>> {
    app.db
        .write(|w| tasks::move_to(w, &actor.name, &id, &input))
        .map(ApiJson)
}

/// A task's history, oldest first.
#[utoipa::path(get, operation_id = "listTaskEvents", path = "/v1/tasks/{id}/events", tag = "tasks",
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 200, body = [TaskEvent]), (status = 404, response = NotFound)))]
pub async fn events(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
) -> AppResult<ApiJson<Vec<TaskEvent>>> {
    app.db
        .read(|conn| {
            // Deleted tasks keep their history, but the API only serves live ones.
            tasks::get(conn, &id)?;
            events::for_task(conn, &id)
        })
        .map(ApiJson)
}

/// The most JSON a client event may carry. Events are kept forever, so they
/// hold small facts (which agent, which workspace), not documents.
const MAX_EVENT_DATA_BYTES: usize = 4096;

/// Records something a client did with a task, such as launching an agent on it.
#[utoipa::path(post, operation_id = "recordTaskEvent", path = "/v1/tasks/{id}/events", tag = "tasks", request_body = NewTaskEvent,
    params(("id" = String, Path, description = "The task's id")),
    responses((status = 201, body = TaskEvent), (status = 400, response = BadRequest), (status = 404, response = NotFound)))]
pub async fn record_event(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<NewTaskEvent>,
) -> AppResult<Created<TaskEvent>> {
    app.db
        .write(|w| {
            tasks::get(w.conn(), &id)?;
            let data = input.data.unwrap_or(Value::Null);
            if data.to_string().len() > MAX_EVENT_DATA_BYTES {
                return Err(AppError::BadRequest(format!(
                    "event data must be at most {MAX_EVENT_DATA_BYTES} bytes of JSON"
                )));
            }
            events::record(w, &id, input.kind.into(), &actor.name, data)
        })
        .map(Created)
}
