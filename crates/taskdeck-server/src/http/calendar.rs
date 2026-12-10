//! `/v1/calendar`: connecting Google Calendar, and reading its events.
//!
//! Any token can start connecting, because Google decides: the person signs in
//! and approves there, and the callback takes only an allowed account.
//! Disconnecting and choosing calendars have no such step, so they take a
//! device token.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use taskdeck_core::api::{
    AgendaQuery, CalendarEvent, CalendarInfo, CalendarStatus, ConnectUrl, ReadCalendars,
};

use super::{ApiJson, ApiQuery, AppState, AuthedActor};
use crate::db::blocks;
use crate::db::tokens::{Actor, TokenKind};
use crate::error::{AppError, AppResult};
use crate::gcal::GoogleCalendar;
use crate::openapi::{BadGateway, BadRequest, Conflict, Forbidden, Invalid};

fn calendar(app: &AppState) -> AppResult<&Arc<GoogleCalendar>> {
    app.calendar.as_ref().ok_or_else(|| {
        AppError::Conflict(
            "Google Calendar needs the server's Google sign-in: set TASKDECK_GOOGLE_CLIENT_ID, \
             TASKDECK_GOOGLE_CLIENT_SECRET, TASKDECK_PUBLIC_URL and TASKDECK_OAUTH_ALLOWED_EMAILS"
                .into(),
        )
    })
}

fn device_only(actor: &Actor) -> AppResult<()> {
    if actor.kind == TokenKind::Agent {
        return Err(AppError::Forbidden(
            "only a device token can disconnect Google Calendar or choose its calendars".into(),
        ));
    }
    Ok(())
}

/// Whether Google Calendar is connected, which calendars are read, and how
/// writing blocks to it last went.
#[utoipa::path(get, operation_id = "getCalendarStatus", path = "/v1/calendar", tag = "calendar",
    responses((status = 200, body = CalendarStatus)))]
pub async fn status(State(app): State<AppState>) -> AppResult<ApiJson<CalendarStatus>> {
    app.db.read(crate::db::calendar::status).map(ApiJson)
}

/// Starts connecting Google Calendar: open the returned URL in a browser and
/// approve. The server then reads the chosen calendars' events (the primary
/// one at first) and writes time blocks to a calendar of its own named
/// "Taskdeck": protected blocks as busy, others as free. Only an account
/// allowed to sign in to the server can approve. Connecting again replaces
/// the account.
#[utoipa::path(post, operation_id = "connectCalendar", path = "/v1/calendar/connect", tag = "calendar",
    responses((status = 200, body = ConnectUrl), (status = 409, response = Conflict)))]
pub async fn connect(State(app): State<AppState>) -> AppResult<ApiJson<ConnectUrl>> {
    calendar(&app)?;
    let oauth = app
        .oauth
        .as_ref()
        .ok_or_else(|| AppError::Conflict("the server's Google sign-in isn't configured".into()))?;
    Ok(ApiJson(ConnectUrl {
        url: oauth.calendar_connect_url(),
    }))
}

/// Disconnects Google Calendar and revokes the server's access. The
/// "Taskdeck" calendar and the blocks already on it stay in Google Calendar.
#[utoipa::path(delete, operation_id = "disconnectCalendar", path = "/v1/calendar", tag = "calendar",
    responses((status = 204, description = "Disconnected"), (status = 403, response = Forbidden), (status = 409, response = Conflict)))]
pub async fn disconnect(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
) -> AppResult<StatusCode> {
    device_only(&actor)?;
    calendar(&app)?.disconnect().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The connected account's calendars, marking the ones whose events are read
/// and the one blocks are written to.
#[utoipa::path(get, operation_id = "listCalendars", path = "/v1/calendar/calendars", tag = "calendar",
    responses((status = 200, body = [CalendarInfo]), (status = 409, response = Conflict), (status = 502, response = BadGateway)))]
pub async fn calendars(State(app): State<AppState>) -> AppResult<ApiJson<Vec<CalendarInfo>>> {
    calendar(&app)?.calendars().await.map(ApiJson)
}

/// Chooses which calendars' events are read, replacing the list. The
/// "Taskdeck" calendar is never read: its events are the blocks.
#[utoipa::path(put, operation_id = "setReadCalendars", path = "/v1/calendar/read", tag = "calendar", request_body = ReadCalendars,
    responses(
        (status = 200, body = CalendarStatus),
        (status = 400, response = BadRequest),
        (status = 403, response = Forbidden),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
    ))]
pub async fn set_read(
    State(app): State<AppState>,
    AuthedActor(actor): AuthedActor,
    ApiJson(input): ApiJson<ReadCalendars>,
) -> AppResult<ApiJson<CalendarStatus>> {
    device_only(&actor)?;
    calendar(&app)?.set_read(input.calendar_ids).map(ApiJson)
}

/// The events on the calendars read, from `from` to `to` (local days, at
/// most 62 days apart; defaults to today), by start. Repeating events come
/// as their occurrences; declined and cancelled ones are left out.
#[utoipa::path(get, operation_id = "listCalendarEvents", path = "/v1/calendar/events", tag = "calendar", params(AgendaQuery),
    responses(
        (status = 200, body = [CalendarEvent]),
        (status = 400, response = BadRequest),
        (status = 409, response = Conflict),
        (status = 422, response = Invalid),
        (status = 502, response = BadGateway),
    ))]
pub async fn events(
    State(app): State<AppState>,
    ApiQuery(query): ApiQuery<AgendaQuery>,
) -> AppResult<ApiJson<Vec<CalendarEvent>>> {
    let calendar = calendar(&app)?;
    if !app.db.read(crate::db::calendar::status)?.connected {
        return Err(AppError::Conflict(
            "Google Calendar isn't connected: run `taskdeck calendar connect`".into(),
        ));
    }
    let (from, to) = blocks::agenda_range(&query, app.db.today())?;
    calendar.events(from, to).await.map(ApiJson)
}
