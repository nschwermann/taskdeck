//! `/v1/plan`: Claude proposes a plan for a day (see [`crate::planner`]).

use axum::extract::State;
use taskdeck_core::api::{DayPlan, PlanRequest, PlanStatus};

use super::{ApiJson, AppState};
use crate::error::{AppError, AppResult};
use crate::openapi::{BadRequest, ClaudeFailed, Invalid, TooManyRequests, Unavailable};

/// Whether the server can plan a day: it needs a Claude API key
/// (`TASKDECK_CURATOR_API_KEY`).
#[utoipa::path(get, operation_id = "getPlanStatus", path = "/v1/plan", tag = "plan",
    responses((status = 200, body = PlanStatus)))]
pub async fn status(State(app): State<AppState>) -> ApiJson<PlanStatus> {
    ApiJson(PlanStatus {
        available: app.planner.is_some(),
    })
}

/// Proposes a plan for a day: blocks of time for its tasks, placed around
/// its calendar events and existing time blocks, and the tasks that won't
/// fit with a later day for each. Claude reads the day's events and blocks,
/// the open tasks due on or before it (overdue first), due in the week
/// after, and undated in the inbox. Template and done tasks are left out.
/// Nothing is saved: create the blocks and move the tasks the person
/// accepts. Takes up to a minute or two; one plan is made at a time, and at
/// most `TASKDECK_PLAN_DAILY_LIMIT` (50) a day.
#[utoipa::path(post, operation_id = "planDay", path = "/v1/plan", tag = "plan", request_body = PlanRequest,
    responses(
        (status = 200, body = DayPlan),
        (status = 400, response = BadRequest),
        (status = 422, response = Invalid),
        (status = 429, response = TooManyRequests),
        (status = 502, response = ClaudeFailed),
        (status = 503, response = Unavailable),
    ))]
pub async fn plan(
    State(app): State<AppState>,
    ApiJson(request): ApiJson<PlanRequest>,
) -> AppResult<ApiJson<DayPlan>> {
    let planner = app.planner.as_ref().ok_or_else(|| {
        AppError::Unavailable("planning needs a Claude API key: set TASKDECK_CURATOR_API_KEY".into())
    })?;
    planner
        .plan(&app.db, app.calendar.as_ref(), request)
        .await
        .map(ApiJson)
}
