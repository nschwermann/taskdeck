//! `/v1/projects`

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{NewProject, Project, ProjectPatch};

use super::{ApiJson, ApiPath, AppState, Created};
use crate::db::projects;
use crate::error::AppResult;
use crate::openapi::{BadRequest, Conflict, Invalid, NotFound};

/// Every project, by slug. Archived projects are included.
#[utoipa::path(get, operation_id = "listProjects", path = "/v1/projects", tag = "projects",
    responses((status = 200, body = [Project])))]
pub async fn all(State(app): State<AppState>) -> AppResult<ApiJson<Vec<Project>>> {
    app.db.read(projects::all).map(ApiJson)
}

/// One project.
#[utoipa::path(get, operation_id = "getProject", path = "/v1/projects/{id}", tag = "projects",
    params(("id" = String, Path, description = "The project's id")),
    responses((status = 200, body = Project), (status = 404, response = NotFound)))]
pub async fn get(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<ApiJson<Project>> {
    app.db.read(|conn| projects::get(conn, &id)).map(ApiJson)
}

/// Creates a project.
#[utoipa::path(post, operation_id = "createProject", path = "/v1/projects", tag = "projects", request_body = NewProject,
    responses(
        (status = 201, body = Project),
        (status = 400, response = BadRequest),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn create(
    State(app): State<AppState>,
    ApiJson(input): ApiJson<NewProject>,
) -> AppResult<Created<Project>> {
    app.db.write(|w| projects::create(w, input)).map(Created)
}

/// Changes some of a project's fields.
#[utoipa::path(patch, operation_id = "updateProject", path = "/v1/projects/{id}", tag = "projects", request_body = ProjectPatch,
    params(("id" = String, Path, description = "The project's id")),
    responses(
        (status = 200, body = Project),
        (status = 404, response = NotFound),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn update(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<ProjectPatch>,
) -> AppResult<ApiJson<Project>> {
    app.db.write(|w| projects::update(w, &id, patch)).map(ApiJson)
}

/// Deletes a project and takes it off every task that had it.
#[utoipa::path(delete, operation_id = "deleteProject", path = "/v1/projects/{id}", tag = "projects",
    params(("id" = String, Path, description = "The project's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound)))]
pub async fn delete(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<StatusCode> {
    app.db.write(|w| projects::delete(w, &id))?;
    Ok(StatusCode::NO_CONTENT)
}
