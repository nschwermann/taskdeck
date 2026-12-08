//! `/v1/categories`

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{Category, CategoryPatch, NewCategory};

use super::{ApiJson, ApiPath, AppState, Created};
use crate::db::categories;
use crate::error::AppResult;
use crate::openapi::{BadRequest, Conflict, Invalid, NotFound};

/// Every category, by slug.
#[utoipa::path(get, operation_id = "listCategories", path = "/v1/categories", tag = "categories",
    responses((status = 200, body = [Category])))]
pub async fn all(State(app): State<AppState>) -> AppResult<ApiJson<Vec<Category>>> {
    app.db.read(categories::all).map(ApiJson)
}

/// One category.
#[utoipa::path(get, operation_id = "getCategory", path = "/v1/categories/{id}", tag = "categories",
    params(("id" = String, Path, description = "The category's id")),
    responses((status = 200, body = Category), (status = 404, response = NotFound)))]
pub async fn get(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<ApiJson<Category>> {
    app.db.read(|conn| categories::get(conn, &id)).map(ApiJson)
}

/// Creates a category.
#[utoipa::path(post, operation_id = "createCategory", path = "/v1/categories", tag = "categories", request_body = NewCategory,
    responses(
        (status = 201, body = Category),
        (status = 400, response = BadRequest),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn create(
    State(app): State<AppState>,
    ApiJson(input): ApiJson<NewCategory>,
) -> AppResult<Created<Category>> {
    app.db.write(|w| categories::create(w, input)).map(Created)
}

/// Changes some of a category's fields.
#[utoipa::path(patch, operation_id = "updateCategory", path = "/v1/categories/{id}", tag = "categories", request_body = CategoryPatch,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, body = Category),
        (status = 404, response = NotFound),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn update(
    State(app): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiJson(patch): ApiJson<CategoryPatch>,
) -> AppResult<ApiJson<Category>> {
    app.db.write(|w| categories::update(w, &id, patch)).map(ApiJson)
}

/// Deletes a category and takes it off every task that had it.
#[utoipa::path(delete, operation_id = "deleteCategory", path = "/v1/categories/{id}", tag = "categories",
    params(("id" = String, Path, description = "The category's id")),
    responses((status = 204, description = "Deleted"), (status = 404, response = NotFound)))]
pub async fn delete(State(app): State<AppState>, ApiPath(id): ApiPath<String>) -> AppResult<StatusCode> {
    app.db.write(|w| categories::delete(w, &id))?;
    Ok(StatusCode::NO_CONTENT)
}
