//! Google's side: the OAuth token endpoint and the Calendar API, behind the
//! [`Google`] trait so tests can stand in for it. Every call blocks; the
//! server makes them on a blocking thread.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use ureq::Agent;

use crate::oauth::google::{AUTHORIZE_URL, TOKEN_URL};

/// What the server asks Google for: who the person is, a calendar of its
/// own to write blocks to, and read access to their calendar list and events.
pub const SCOPES: &str = "openid email \
    https://www.googleapis.com/auth/calendar.app.created \
    https://www.googleapis.com/auth/calendar.calendarlist.readonly \
    https://www.googleapis.com/auth/calendar.events.readonly";

const API: &str = "https://www.googleapis.com/calendar/v3";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";

/// How long one call to Google may take.
const TIMEOUT: Duration = Duration::from_secs(15);
/// The largest answer read from Google.
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
/// The most pages of a list followed.
const MAX_PAGES: usize = 20;

/// The URL that sends the browser to Google to connect a calendar. `prompt=
/// consent` makes Google hand out a refresh token even on a second connect.
pub fn authorize_url(client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String {
    let query = serde_urlencoded::to_string([
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("scope", SCOPES),
        ("state", state),
        ("code_challenge", code_challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ])
    .expect("strings always encode");
    format!("{AUTHORIZE_URL}?{query}")
}

/// What went wrong talking to Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoogleError {
    /// The access token is no good (401), or the refresh token was revoked
    /// or has expired (`invalid_grant`).
    Unauthorized,
    /// The calendar or event is gone (404 or 410).
    NotFound,
    /// An event with that id already exists (409).
    Conflict,
    /// Anything else: the network, a 5xx, a quota.
    Other(String),
}

impl std::fmt::Display for GoogleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("Google refused the connection"),
            Self::NotFound => f.write_str("not found at Google"),
            Self::Conflict => f.write_str("already exists at Google"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

/// Tokens from exchanging an authorization code.
#[derive(Clone, Deserialize)]
pub struct Grant {
    /// The long-lived token, sent because of `access_type=offline`.
    pub refresh_token: Option<String>,
    /// A short-lived token for API calls.
    pub access_token: String,
    /// How many seconds `access_token` lasts.
    pub expires_in: u64,
    /// Says who signed in.
    pub id_token: Option<String>,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grant")
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

/// A short-lived token from a refresh.
#[derive(Clone, Deserialize)]
pub struct AccessToken {
    /// The token.
    pub access_token: String,
    /// How many seconds it lasts.
    pub expires_in: u64,
}

impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessToken")
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

/// One entry of the person's calendar list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEntry {
    /// The calendar's id.
    pub id: String,
    /// Its name.
    #[serde(default)]
    pub summary: String,
    /// The name the person gave it, if they renamed it.
    pub summary_override: Option<String>,
    /// Whether it's the account's main calendar.
    #[serde(default)]
    pub primary: bool,
    /// Its colour, as `#rrggbb`.
    pub background_color: Option<String>,
}

impl CalendarEntry {
    /// The name the person sees.
    pub fn name(&self) -> &str {
        self.summary_override.as_deref().unwrap_or(&self.summary)
    }
}

/// An event as Google lists it (only the fields asked for).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// The event's id.
    pub id: String,
    /// `confirmed`, `tentative` or `cancelled`.
    pub status: Option<String>,
    /// The title; absent for some private events.
    pub summary: Option<String>,
    /// When it starts.
    #[serde(default)]
    pub start: EventTime,
    /// When it ends.
    #[serde(default)]
    pub end: EventTime,
    /// `transparent` when it doesn't show the person as busy.
    pub transparency: Option<String>,
    /// Who's invited, with the person's own answer marked `self`.
    #[serde(default)]
    pub attendees: Vec<Attendee>,
    /// The event on the web.
    pub html_link: Option<String>,
    /// `default`, `outOfOffice`, `focusTime`, `workingLocation`, …
    pub event_type: Option<String>,
    /// The Google Meet link Google attached, if any.
    pub hangout_link: Option<String>,
    /// The call Meet or a conferencing add-on attached, if any.
    pub conference_data: Option<ConferenceData>,
    /// Where it is: a room, an address, or a meeting link.
    pub location: Option<String>,
    /// The event's notes, often HTML. Searched for a meeting link, and
    /// passed on as plain text (see [`super::text`]).
    pub description: Option<String>,
}

/// The video call attached to an event (only the fields asked for).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConferenceData {
    /// The ways to join: `video`, `phone`, `sip` or `more`.
    #[serde(default)]
    pub entry_points: Vec<EntryPoint>,
}

/// One way to join a call.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryPoint {
    /// `video`, `phone`, `sip` or `more`.
    pub entry_point_type: Option<String>,
    /// The link or number.
    pub uri: Option<String>,
}

/// The start or end of an event: a `date` for all-day events, else a `dateTime`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventTime {
    /// `YYYY-MM-DD`, for an all-day event.
    pub date: Option<String>,
    /// An RFC 3339 instant.
    pub date_time: Option<String>,
}

/// Someone invited to an event.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attendee {
    /// Whether this is the calendar's owner.
    #[serde(default, rename = "self")]
    pub is_self: bool,
    /// `accepted`, `declined`, `tentative` or `needsAction`.
    pub response_status: Option<String>,
    /// Their email address.
    pub email: Option<String>,
    /// Their name, if Google knows it.
    pub display_name: Option<String>,
    /// Whether they organised the event.
    #[serde(default)]
    pub organizer: bool,
    /// Whether this is a meeting room or other resource rather than a person.
    #[serde(default)]
    pub resource: bool,
}

/// Google, as the server uses it. [`HttpGoogle`] in production.
pub trait Google: Send + Sync + 'static {
    /// Exchanges an authorization code (with its PKCE verifier) for tokens.
    fn exchange(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<Grant, GoogleError>;
    /// Gets a fresh access token.
    fn refresh(&self, refresh_token: &str) -> Result<AccessToken, GoogleError>;
    /// Revokes a token and the access it grants.
    fn revoke(&self, token: &str) -> Result<(), GoogleError>;
    /// The person's calendar list.
    fn calendars(&self, access: &str) -> Result<Vec<CalendarEntry>, GoogleError>;
    /// The events on `calendar_id` between two RFC 3339 instants, repeating
    /// events expanded into their occurrences.
    fn events(
        &self,
        access: &str,
        calendar_id: &str,
        from: &str,
        to: &str,
    ) -> Result<Vec<Event>, GoogleError>;
    /// Creates a secondary calendar and returns its id.
    fn create_calendar(&self, access: &str, name: &str, time_zone: &str) -> Result<String, GoogleError>;
    /// Adds an event with the id `event.id`, failing with
    /// [`GoogleError::Conflict`] when that id is taken.
    fn insert_event(&self, access: &str, calendar_id: &str, event: &Value) -> Result<(), GoogleError>;
    /// Replaces an event with `event`.
    fn update_event(
        &self,
        access: &str,
        calendar_id: &str,
        event_id: &str,
        event: &Value,
    ) -> Result<(), GoogleError>;
    /// Deletes an event.
    fn delete_event(&self, access: &str, calendar_id: &str, event_id: &str) -> Result<(), GoogleError>;
}

/// The real thing, over HTTPS.
pub struct HttpGoogle {
    agent: Agent,
    client_id: String,
    client_secret: String,
}

impl HttpGoogle {
    /// Talks to Google as the OAuth client `client_id`.
    pub fn new(client_id: &str, client_secret: &str) -> Self {
        Self {
            agent: taskdeck_core::https::agent(TIMEOUT, crate::USER_AGENT),
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
        }
    }

    fn read(response: ureq::http::Response<ureq::Body>) -> Result<Value, GoogleError> {
        let status = response.status().as_u16();
        let mut response = response;
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_string()
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        let body: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).map_err(|_| {
                GoogleError::Other(format!("Google answered {status} with something other than JSON"))
            })?
        };
        match status {
            200..=299 => Ok(body),
            401 => Err(GoogleError::Unauthorized),
            400 if body["error"] == "invalid_grant" => Err(GoogleError::Unauthorized),
            404 | 410 => Err(GoogleError::NotFound),
            409 => Err(GoogleError::Conflict),
            _ => {
                let message = body["error"]["message"]
                    .as_str()
                    .or_else(|| body["error"].as_str())
                    .unwrap_or("unknown error");
                Err(GoogleError::Other(format!("Google answered {status}: {message}")))
            }
        }
    }

    fn get(&self, access: &str, url: &str) -> Result<Value, GoogleError> {
        let response = self
            .agent
            .get(url)
            .header("Authorization", &format!("Bearer {access}"))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        Self::read(response)
    }

    fn send(&self, method: &str, access: &str, url: &str, body: &Value) -> Result<Value, GoogleError> {
        let bytes = serde_json::to_vec(body).expect("JSON always serializes");
        let request = match method {
            "POST" => self.agent.post(url),
            "PUT" => self.agent.put(url),
            other => unreachable!("no {other} requests carry a body here"),
        };
        let response = request
            .header("Authorization", &format!("Bearer {access}"))
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send(&bytes[..])
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        Self::read(response)
    }

    fn token(&self, form: &[(&str, &str)]) -> Result<Value, GoogleError> {
        let response = self
            .agent
            .post(TOKEN_URL)
            .send_form(form.iter().copied())
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        Self::read(response)
    }

    /// Follows `nextPageToken` through every page of a list.
    fn pages(&self, access: &str, url: &str) -> Result<Vec<Value>, GoogleError> {
        let mut items = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let page_url = match &page_token {
                Some(token) => format!(
                    "{url}&{}",
                    serde_urlencoded::to_string([("pageToken", token)]).expect("strings always encode")
                ),
                None => url.to_owned(),
            };
            let page = self.get(access, &page_url)?;
            if let Some(list) = page["items"].as_array() {
                items.extend(list.iter().cloned());
            }
            match page["nextPageToken"].as_str() {
                Some(token) => page_token = Some(token.to_owned()),
                None => return Ok(items),
            }
        }
        Ok(items)
    }
}

impl Google for HttpGoogle {
    fn exchange(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<Grant, GoogleError> {
        let body = self.token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ])?;
        serde_json::from_value(body).map_err(|e| GoogleError::Other(format!("Google's tokens: {e}")))
    }

    fn refresh(&self, refresh_token: &str) -> Result<AccessToken, GoogleError> {
        let body = self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
        ])?;
        serde_json::from_value(body).map_err(|e| GoogleError::Other(format!("Google's token: {e}")))
    }

    fn revoke(&self, token: &str) -> Result<(), GoogleError> {
        let response = self
            .agent
            .post(REVOKE_URL)
            .send_form([("token", token)])
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        Self::read(response).map(drop)
    }

    fn calendars(&self, access: &str) -> Result<Vec<CalendarEntry>, GoogleError> {
        let url = format!(
            "{API}/users/me/calendarList?maxResults=250&fields={}",
            "items(id,summary,summaryOverride,primary,backgroundColor),nextPageToken"
        );
        self.pages(access, &url)?
            .into_iter()
            .map(|item| {
                serde_json::from_value(item).map_err(|e| GoogleError::Other(format!("a calendar: {e}")))
            })
            .collect()
    }

    fn events(
        &self,
        access: &str,
        calendar_id: &str,
        from: &str,
        to: &str,
    ) -> Result<Vec<Event>, GoogleError> {
        let query = serde_urlencoded::to_string([
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("timeMin", from),
            ("timeMax", to),
            // Small pages, so long descriptions and guest lists stay well
            // under `MAX_RESPONSE_BYTES`.
            ("maxResults", "100"),
            (
                "fields",
                "items(id,status,summary,start(date,dateTime),end(date,dateTime),transparency,\
                 attendees(self,responseStatus,email,displayName,organizer,resource),htmlLink,eventType,hangoutLink,\
                 conferenceData(entryPoints(entryPointType,uri)),location,description),nextPageToken",
            ),
        ])
        .expect("strings always encode");
        let url = format!("{API}/calendars/{}/events?{query}", segment(calendar_id));
        self.pages(access, &url)?
            .into_iter()
            .map(|item| {
                serde_json::from_value(item).map_err(|e| GoogleError::Other(format!("an event: {e}")))
            })
            .collect()
    }

    fn create_calendar(&self, access: &str, name: &str, time_zone: &str) -> Result<String, GoogleError> {
        let body = serde_json::json!({
            "summary": name,
            "description": "Time blocks from Taskdeck. Taskdeck rewrites this calendar; edit blocks there.",
            "timeZone": time_zone,
        });
        let created = self.send("POST", access, &format!("{API}/calendars"), &body)?;
        created["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| GoogleError::Other("Google's new calendar has no id".into()))
    }

    fn insert_event(&self, access: &str, calendar_id: &str, event: &Value) -> Result<(), GoogleError> {
        let url = format!("{API}/calendars/{}/events?fields=id", segment(calendar_id));
        self.send("POST", access, &url, event).map(drop)
    }

    fn update_event(
        &self,
        access: &str,
        calendar_id: &str,
        event_id: &str,
        event: &Value,
    ) -> Result<(), GoogleError> {
        let url = format!(
            "{API}/calendars/{}/events/{}?fields=id",
            segment(calendar_id),
            segment(event_id)
        );
        self.send("PUT", access, &url, event).map(drop)
    }

    fn delete_event(&self, access: &str, calendar_id: &str, event_id: &str) -> Result<(), GoogleError> {
        let url = format!(
            "{API}/calendars/{}/events/{}",
            segment(calendar_id),
            segment(event_id)
        );
        let response = self
            .agent
            .delete(&url)
            .header("Authorization", &format!("Bearer {access}"))
            .call()
            .map_err(|e| GoogleError::Other(e.to_string()))?;
        Self::read(response).map(drop)
    }
}

/// Percent-encodes one path segment. Calendar ids hold `@` and `#`.
fn segment(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_connect_url_asks_for_offline_calendar_access() {
        let url = authorize_url(
            "cid",
            "https://tasks.example.com/oauth/google/callback",
            "st",
            "ch",
        );
        assert!(url.starts_with(AUTHORIZE_URL));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("prompt=consent"));
        assert!(url.contains("calendar.app.created"));
        assert!(url.contains("code_challenge_method=S256"));
    }

    #[test]
    fn calendar_ids_are_escaped_in_paths() {
        assert_eq!(
            segment("en.usa#holiday@group.v.calendar.google.com"),
            "en.usa%23holiday%40group.v.calendar.google.com"
        );
    }

    #[test]
    fn events_read_googles_fields() {
        let event: Event = serde_json::from_value(serde_json::json!({
            "id": "e1",
            "summary": "Standup",
            "start": { "dateTime": "2026-12-10T09:00:00-06:00" },
            "end": { "dateTime": "2026-12-10T09:15:00-06:00" },
            "attendees": [{ "self": true, "responseStatus": "declined" }],
            "eventType": "default",
        }))
        .unwrap();
        assert_eq!(
            event.start.date_time.as_deref(),
            Some("2026-12-10T09:00:00-06:00")
        );
        assert!(event.attendees[0].is_self);
    }
}
