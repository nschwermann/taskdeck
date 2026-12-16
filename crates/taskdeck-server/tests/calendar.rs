//! Google Calendar, end to end, against a fake Google.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::civil::Date;
use serde_json::{Value, json};
use support::{TestApp, id};
use taskdeck_server::db::tokens::TokenKind;
use taskdeck_server::gcal::GoogleCalendar;
use taskdeck_server::gcal::google::{
    AccessToken, Attendee, CalendarEntry, ConferenceData, EntryPoint, Event, EventTime, Google, GoogleError,
    Grant,
};
use taskdeck_server::oauth::{Clients, OAuth, OAuthConfig, Upstream};

const PUBLIC: &str = "https://tasks.example.com";

struct NoUpstream;

impl Upstream for NoUpstream {
    fn client_document(&self, _: &str) -> Result<String, String> {
        Err("offline".into())
    }
    fn google_id_token(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("offline".into())
    }
}

/// Google, in memory: one primary calendar, the events put on it, and every
/// write made to the Taskdeck calendar.
#[derive(Default)]
struct FakeGoogle {
    state: Mutex<Fake>,
}

#[derive(Default)]
struct Fake {
    calendars: Vec<CalendarEntry>,
    events: HashMap<String, Vec<Event>>,
    /// The Taskdeck calendar's events, by id.
    written: HashMap<String, Value>,
    /// Every write: `insert <id>`, `update <id>`, `delete <id>`.
    writes: Vec<String>,
    refused: bool,
}

impl FakeGoogle {
    fn new() -> Arc<Self> {
        let fake = Self::default();
        fake.state.lock().unwrap().calendars.push(CalendarEntry {
            id: "me@example.com".into(),
            summary: "Me".into(),
            summary_override: None,
            primary: true,
            background_color: Some("#9fe1e7".into()),
        });
        Arc::new(fake)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.state.lock().unwrap()
    }

    fn id_token(email: &str) -> String {
        let claims = json!({
            "iss": "https://accounts.google.com",
            "aud": "google-client",
            "exp": jiff::Timestamp::now().as_second() + 300,
            "email": email,
            "email_verified": true,
        });
        let encode = |v: &Value| URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.sig", encode(&json!({"alg": "RS256"})), encode(&claims))
    }
}

impl Google for FakeGoogle {
    fn exchange(&self, code: &str, _verifier: &str, redirect_uri: &str) -> Result<Grant, GoogleError> {
        assert_eq!(redirect_uri, format!("{PUBLIC}/oauth/google/callback"));
        Ok(Grant {
            refresh_token: Some("refresh".into()),
            access_token: "access".into(),
            // Already stale, so every call goes through a refresh.
            expires_in: 0,
            id_token: Some(Self::id_token(&format!("{code}@example.com"))),
        })
    }

    fn refresh(&self, refresh_token: &str) -> Result<AccessToken, GoogleError> {
        assert_eq!(refresh_token, "refresh");
        if self.lock().refused {
            return Err(GoogleError::Unauthorized);
        }
        Ok(AccessToken {
            access_token: "access".into(),
            expires_in: 0,
        })
    }

    fn revoke(&self, _token: &str) -> Result<(), GoogleError> {
        Ok(())
    }

    fn calendars(&self, _access: &str) -> Result<Vec<CalendarEntry>, GoogleError> {
        Ok(self.lock().calendars.clone())
    }

    fn events(
        &self,
        _access: &str,
        calendar_id: &str,
        _from: &str,
        _to: &str,
    ) -> Result<Vec<Event>, GoogleError> {
        Ok(self.lock().events.get(calendar_id).cloned().unwrap_or_default())
    }

    fn create_calendar(&self, _access: &str, name: &str, time_zone: &str) -> Result<String, GoogleError> {
        assert_eq!(time_zone, "America/Chicago");
        let mut fake = self.lock();
        fake.calendars.push(CalendarEntry {
            id: "taskdeck-calendar".into(),
            summary: name.into(),
            summary_override: None,
            primary: false,
            background_color: None,
        });
        Ok("taskdeck-calendar".into())
    }

    fn insert_event(&self, _access: &str, calendar_id: &str, event: &Value) -> Result<(), GoogleError> {
        assert_eq!(calendar_id, "taskdeck-calendar");
        let mut fake = self.lock();
        let id = event["id"].as_str().unwrap().to_owned();
        if fake.written.contains_key(&id) {
            return Err(GoogleError::Conflict);
        }
        fake.writes.push(format!("insert {id}"));
        fake.written.insert(id, event.clone());
        Ok(())
    }

    fn update_event(
        &self,
        _access: &str,
        _calendar_id: &str,
        event_id: &str,
        event: &Value,
    ) -> Result<(), GoogleError> {
        let mut fake = self.lock();
        if !fake.written.contains_key(event_id) {
            return Err(GoogleError::NotFound);
        }
        fake.writes.push(format!("update {event_id}"));
        fake.written.insert(event_id.to_owned(), event.clone());
        Ok(())
    }

    fn delete_event(&self, _access: &str, _calendar_id: &str, event_id: &str) -> Result<(), GoogleError> {
        let mut fake = self.lock();
        fake.writes.push(format!("delete {event_id}"));
        fake.written
            .remove(event_id)
            .map(drop)
            .ok_or(GoogleError::NotFound)
    }
}

fn app(google: &Arc<FakeGoogle>) -> TestApp {
    let google = Arc::clone(google);
    let zone = jiff::tz::TimeZone::get("America/Chicago").unwrap();
    TestApp::with_zone(zone, move |state| {
        let config = OAuthConfig {
            public_url: PUBLIC.into(),
            google_client_id: "google-client".into(),
            google_client_secret: "google-secret".into(),
            allowed_emails: vec!["me@example.com".into()],
            clients: Clients::Only(Vec::new()),
        };
        let calendar = GoogleCalendar::new(Arc::clone(&state.db), google);
        state
            .with_oauth(OAuth::new(config, Arc::new(NoUpstream)))
            .with_calendar(calendar)
    })
}

fn calendar(app: &TestApp) -> Arc<GoogleCalendar> {
    Arc::clone(app.state.calendar.as_ref().unwrap())
}

/// The `state` in the URL the connect endpoint hands out.
fn state_of(url: &str) -> String {
    let query = url.split_once('?').unwrap().1;
    serde_urlencoded::from_str::<Vec<(String, String)>>(query)
        .unwrap()
        .into_iter()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
}

/// Connects the Google account `who@example.com`, returning the callback's
/// status.
async fn connect_as(app: &TestApp, who: &str) -> StatusCode {
    let url = app.post("/v1/calendar/connect", json!({})).await["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(url.contains("calendar.app.created"), "{url}");
    let state = serde_urlencoded::to_string([("state", state_of(&url)), ("code", who.to_owned())]).unwrap();
    let (status, _) = app
        .send_as(
            None,
            Method::GET,
            &format!("/oauth/google/callback?{state}"),
            None,
        )
        .await;
    status
}

async fn today(app: &TestApp) -> Date {
    app.get("/v1/agenda").await["today"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

fn plus(day: Date, days: i64) -> String {
    day.checked_add(jiff::Span::new().days(days)).unwrap().to_string()
}

#[tokio::test]
async fn connecting_makes_the_taskdeck_calendar_and_reads_the_primary_one() {
    let google = FakeGoogle::new();
    let app = app(&google);
    assert_eq!(app.get("/v1/calendar").await["connected"], false);

    assert_eq!(connect_as(&app, "me").await, StatusCode::OK);
    let status = app.get("/v1/calendar").await;
    assert_eq!(status["connected"], true);
    assert_eq!(status["email"], "me@example.com");
    assert_eq!(status["taskdeck_calendar_id"], "taskdeck-calendar");
    assert_eq!(status["read_calendar_ids"], json!(["me@example.com"]));

    // Connecting again finds the calendar instead of making a second one.
    assert_eq!(connect_as(&app, "me").await, StatusCode::OK);
    assert_eq!(google.lock().calendars.len(), 2);

    let calendars = app.get("/v1/calendar/calendars").await;
    assert_eq!(calendars[0]["primary"], true);
    assert_eq!(calendars[0]["read"], true);
    assert_eq!(calendars[1]["taskdeck"], true);

    // Choosing calendars leaves out the Taskdeck one.
    let (status, body) = app
        .send(
            Method::PUT,
            "/v1/calendar/read",
            Some(json!({ "calendar_ids": ["me@example.com", "taskdeck-calendar", "other"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["read_calendar_ids"], json!(["me@example.com", "other"]));

    let (status, _) = app.send(Method::DELETE, "/v1/calendar", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/v1/calendar").await["connected"], false);
}

#[tokio::test]
async fn only_an_allowed_account_can_connect_and_only_a_device_can_change_it() {
    let google = FakeGoogle::new();
    let app = app(&google);
    assert_eq!(connect_as(&app, "stranger").await, StatusCode::FORBIDDEN);
    assert_eq!(app.get("/v1/calendar").await["connected"], false);

    let agent = app.token("claude", TokenKind::Agent);
    let (status, _) = app
        .send_as(Some(&agent), Method::POST, "/v1/calendar/connect", None)
        .await;
    assert_eq!(status, StatusCode::OK, "Google checks who approves");
    let (status, _) = app
        .send_as(Some(&agent), Method::DELETE, "/v1/calendar", None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let read = json!({ "calendar_ids": ["other"] });
    let (status, _) = app
        .send_as(Some(&agent), Method::PUT, "/v1/calendar/read", Some(read))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Starting a connection needs some token.
    let (status, _) = app
        .send_as(None, Method::POST, "/v1/calendar/connect", None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A forged or stale state is refused.
    let (status, _) = app
        .send_as(
            None,
            Method::GET,
            "/oauth/google/callback?code=me&state=forged",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn events_join_the_agenda_and_busy_ones_clash_with_blocks() {
    let google = FakeGoogle::new();
    let app = app(&google);
    // Not connected: no events, no error.
    let agenda = app.get("/v1/agenda").await;
    assert_eq!(agenda["events"], json!([]));
    assert!(agenda.get("calendar_error").is_none());

    connect_as(&app, "me").await;
    let day = plus(today(&app).await, 1);
    let timed = |id: &str, from: &str, to: &str| Event {
        id: id.into(),
        summary: Some(format!("Meeting {id}")),
        // 15:00 and 16:00 UTC are 9:00 and 10:00 in Chicago in winter and
        // 10:00 and 11:00 in summer; the block below covers both.
        start: EventTime {
            date: None,
            date_time: Some(format!("{day}T{from}:00Z")),
        },
        end: EventTime {
            date: None,
            date_time: Some(format!("{day}T{to}:00Z")),
        },
        ..Event::default()
    };
    google.lock().events.insert(
        "me@example.com".into(),
        vec![
            timed("busy", "15:00", "16:00"),
            Event {
                transparency: Some("transparent".into()),
                ..timed("free", "15:00", "16:00")
            },
            Event {
                attendees: vec![Attendee {
                    is_self: true,
                    response_status: Some("declined".into()),
                    ..Attendee::default()
                }],
                ..timed("declined", "15:00", "16:00")
            },
            timed("later", "22:00", "23:00"),
        ],
    );
    let block = app
        .post(
            "/v1/blocks",
            json!({ "title": "Focus", "date": day, "start": "08:30", "minutes": 180 }),
        )
        .await;

    let agenda = app.get(&format!("/v1/agenda?from={day}&to={day}")).await;
    let ids: Vec<&str> = agenda["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["busy", "free", "later"], "declined events are left out");
    assert_eq!(agenda["events"][0]["calendar_name"], "Me");
    assert_eq!(agenda["events"][1]["busy"], false);
    assert_eq!(agenda["blocks"][0]["block_id"], block["id"]);
    assert_eq!(
        agenda["blocks"][0]["clashes"],
        json!(["busy"]),
        "only busy events clash"
    );

    let events = app.get(&format!("/v1/calendar/events?from={day}&to={day}")).await;
    assert_eq!(events.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn blocks_are_written_as_their_protection_says_and_only_when_changed() {
    let google = FakeGoogle::new();
    let app = app(&google);
    connect_as(&app, "me").await;
    let calendar = calendar(&app);
    let day = plus(today(&app).await, 1);
    let task = app
        .task(json!({ "title": "Write the report", "due_date": day }))
        .await;
    let block = id(&app
        .post(
            "/v1/blocks",
            json!({ "task_id": task, "date": day, "start": "09:00", "minutes": 90 }),
        )
        .await);
    let event_id = block.replace('-', "");

    calendar.reconcile().await;
    {
        let fake = google.lock();
        assert_eq!(fake.writes, [format!("insert {event_id}")]);
        let event = &fake.written[&event_id];
        assert_eq!(event["summary"], "Write the report");
        assert_eq!(
            event["transparency"], "transparent",
            "an ordinary task's block leaves you free"
        );
        assert_eq!(event["start"]["dateTime"], format!("{day}T09:00:00"));
        assert_eq!(event["end"]["dateTime"], format!("{day}T10:30:00"));
        assert_eq!(event["start"]["timeZone"], "America/Chicago");
    }
    assert!(app.get("/v1/calendar").await["last_sync_at"].is_string());

    // Nothing changed, nothing written.
    calendar.reconcile().await;
    assert_eq!(google.lock().writes.len(), 1);

    // A high-priority task protects its block's time.
    app.patch(&format!("/v1/tasks/{task}"), json!({ "priority": 3 }))
        .await;
    calendar.reconcile().await;
    {
        let fake = google.lock();
        assert_eq!(fake.writes.last().unwrap(), &format!("update {event_id}"));
        assert_eq!(fake.written[&event_id]["transparency"], "opaque");
    }

    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/blocks/{block}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    calendar.reconcile().await;
    assert_eq!(
        google.lock().writes.last().unwrap(),
        &format!("delete {event_id}")
    );
    assert_eq!(google.lock().written.len(), 0);
    calendar.reconcile().await;
    assert_eq!(google.lock().writes.len(), 3, "a deleted block is deleted once");
}

#[tokio::test]
async fn repeating_blocks_carry_their_rule_and_skipped_days() {
    let google = FakeGoogle::new();
    let app = app(&google);
    connect_as(&app, "me").await;
    let calendar = calendar(&app);
    // Sunday 6 January 2030: the series starts on Monday the 7th.
    let block = id(&app
        .post(
            "/v1/blocks",
            json!({ "title": "Deep work", "date": "2030-01-06", "start": "13:00", "minutes": 120,
                    "recurrence": "every weekday until 2030-01-31" }),
        )
        .await);
    app.post(
        &format!("/v1/blocks/{block}/skip"),
        json!({ "date": "2030-01-08" }),
    )
    .await;
    calendar.reconcile().await;
    let fake = google.lock();
    let event = &fake.written[&block.replace('-', "")];
    assert_eq!(
        event["recurrence"],
        json!([
            "RRULE:FREQ=WEEKLY;WKST=MO;BYDAY=MO,TU,WE,TH,FR;UNTIL=20300201T055959Z",
            "EXDATE;TZID=America/Chicago:20300108T130000",
        ])
    );
}

#[tokio::test]
async fn a_refused_refresh_asks_for_a_new_connection() {
    let google = FakeGoogle::new();
    let app = app(&google);
    connect_as(&app, "me").await;
    let day = plus(today(&app).await, 1);
    app.post(
        "/v1/blocks",
        json!({ "title": "Focus", "date": day, "start": "09:00", "minutes": 60 }),
    )
    .await;
    google.lock().refused = true;
    calendar(&app).reconcile().await;
    assert_eq!(app.get("/v1/calendar").await["last_error"], "reconnect needed");
    assert_eq!(google.lock().writes, Vec::<String>::new());

    // The agenda still answers, saying why the events are missing.
    let agenda = app.get("/v1/agenda").await;
    assert!(agenda["calendar_error"].as_str().unwrap().contains("connect"));

    // Connecting again clears it.
    google.lock().refused = false;
    connect_as(&app, "me").await;
    assert!(app.get("/v1/calendar").await["last_error"].is_null());
}

#[tokio::test]
async fn without_googles_client_the_calendar_says_how_to_set_it_up() {
    let app = TestApp::new();
    let (status, body) = app.send(Method::POST, "/v1/calendar/connect", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("TASKDECK_GOOGLE_CLIENT_ID")
    );
    assert_eq!(app.get("/v1/calendar").await["connected"], false);
    assert_eq!(app.get("/v1/agenda").await["events"], json!([]));
}

#[tokio::test]
async fn events_carry_a_join_link_from_google_or_a_known_meeting_host() {
    let google = FakeGoogle::new();
    let app = app(&google);
    connect_as(&app, "me").await;
    let day = plus(today(&app).await, 1);
    let at = |id: &str| Event {
        id: id.into(),
        summary: Some(format!("Call {id}")),
        start: EventTime {
            date: None,
            date_time: Some(format!("{day}T16:00:00Z")),
        },
        end: EventTime {
            date: None,
            date_time: Some(format!("{day}T16:30:00Z")),
        },
        ..Event::default()
    };
    google.lock().events.insert(
        "me@example.com".into(),
        vec![
            Event {
                hangout_link: Some("https://meet.google.com/abc-defg-hij".into()),
                ..at("meet")
            },
            Event {
                conference_data: Some(ConferenceData {
                    entry_points: vec![
                        EntryPoint {
                            entry_point_type: Some("phone".into()),
                            uri: Some("tel:+1-555-0100".into()),
                        },
                        EntryPoint {
                            entry_point_type: Some("video".into()),
                            uri: Some("https://acme.zoom.us/j/42".into()),
                        },
                    ],
                }),
                ..at("addon")
            },
            Event {
                location: Some("Room 2".into()),
                description: Some(
                    "Notes: https://docs.example.com/x <br>Join: https://acme.webex.com/meet/me".into(),
                ),
                ..at("described")
            },
            Event {
                description: Some("Join at https://example.com/zoom.us/j/1 or http://zoom.us/j/2".into()),
                ..at("untrusted")
            },
        ],
    );

    let agenda = app.get(&format!("/v1/agenda?from={day}&to={day}")).await;
    let links: Vec<(&str, &Value)> = agenda["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["id"].as_str().unwrap(), &e["join_url"]))
        .collect();
    assert_eq!(
        links,
        [
            ("addon", &json!("https://acme.zoom.us/j/42")),
            ("described", &json!("https://acme.webex.com/meet/me")),
            ("meet", &json!("https://meet.google.com/abc-defg-hij")),
            ("untrusted", &Value::Null),
        ],
        "events at the same time come by id"
    );
    // The details come along as text: the description without its markup.
    let described = &agenda["events"][1];
    assert_eq!(described["location"], "Room 2");
    assert_eq!(
        described["description"],
        "Notes: https://docs.example.com/x\nJoin: https://acme.webex.com/meet/me"
    );
    assert_eq!(described["attendees"], json!([]));
    assert_eq!(agenda["events"][0]["description"], Value::Null);
}

#[tokio::test]
async fn events_carry_their_guests_and_details() {
    let google = FakeGoogle::new();
    let app = app(&google);
    connect_as(&app, "me").await;
    let day = plus(today(&app).await, 1);
    let guest = |email: &str, response: &str| Attendee {
        email: Some(email.into()),
        response_status: Some(response.into()),
        ..Attendee::default()
    };
    google.lock().events.insert(
        "me@example.com".into(),
        vec![Event {
            id: "review".into(),
            summary: Some("Design review".into()),
            start: EventTime {
                date: None,
                date_time: Some(format!("{day}T16:00:00Z")),
            },
            end: EventTime {
                date: None,
                date_time: Some(format!("{day}T17:00:00Z")),
            },
            location: Some("  HQ, room 4\n".into()),
            description: Some(
                "<p>Bring <b>sketches</b> &amp; notes.</p><ul><li>One</li><li>Two</li></ul>".into(),
            ),
            attendees: vec![
                guest("ann@example.com", "tentative"),
                Attendee {
                    resource: true,
                    ..guest("room-4@resource.example.com", "accepted")
                },
                Attendee {
                    is_self: true,
                    ..guest("me@example.com", "needsAction")
                },
                Attendee {
                    organizer: true,
                    display_name: Some("Bo".into()),
                    ..guest("bo@example.com", "accepted")
                },
            ],
            ..Event::default()
        }],
    );

    let events = app.get(&format!("/v1/calendar/events?from={day}&to={day}")).await;
    let event = &events[0];
    assert_eq!(event["location"], "HQ, room 4");
    assert_eq!(event["description"], "Bring sketches & notes.\n\n• One\n• Two");
    assert_eq!(
        event["attendees"],
        json!([
            { "name": "Bo", "email": "bo@example.com", "response": "accepted", "is_self": false, "is_organizer": true },
            { "name": null, "email": "me@example.com", "response": "needsAction", "is_self": true, "is_organizer": false },
            { "name": null, "email": "ann@example.com", "response": "tentative", "is_self": false, "is_organizer": false },
        ])
    );
}
