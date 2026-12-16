//! Google Calendar: the person's events in the agenda, and time blocks
//! written to a calendar of Taskdeck's own.
//!
//! * **Connecting** reuses the server's Google OAuth client and its redirect
//!   URI; [`crate::oauth`] runs the browser side and hands the tokens to
//!   [`GoogleCalendar::connected`]. The refresh token is kept in the database
//!   (useless without the client secret); access tokens only in memory.
//! * **Reading** asks Google for the events of the calendars the person
//!   picked, on demand, and keeps the answer in memory for a minute so
//!   polling clients don't each cost a call. Events carry their details
//!   (location, the description as plain text, guests; see [`text`]), which
//!   are relayed and never written to the database.
//! * **Writing**: the server is the only writer of the "Taskdeck" calendar.
//!   [`GoogleCalendar::reconcile`] works out the event each current block
//!   should be, and writes the ones whose hash changed. It runs a couple of
//!   seconds after any change (the database says when) and every quarter
//!   hour, which retries failures.

pub mod google;
pub mod join;
pub mod text;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taskdeck_core::api::{Agenda, AgendaQuery, CalendarEvent, CalendarInfo, CalendarStatus};
use taskdeck_core::{DueDate, DueTime};
use tokio::sync::Notify;

use self::google::{Event, Google, GoogleError, Grant};
use crate::db::calendar::{self as accounts, Account, RECONNECT_NEEDED};
use crate::db::{Db, blocks};
use crate::error::{AppError, AppResult};

/// The name of the calendar blocks are written to.
pub const CALENDAR_NAME: &str = "Taskdeck";

/// How long fetched events are reused.
const CACHE_TTL: Duration = Duration::from_secs(60);
/// The most date ranges whose events are kept.
const MAX_CACHED: usize = 4;
/// How long after a change blocks are written, so a burst of edits costs one pass.
const DEBOUNCE: Duration = Duration::from_secs(2);
/// How often blocks are written regardless, retrying anything that failed.
const TICK: Duration = Duration::from_secs(15 * 60);
/// The most calendars read at once.
pub const MAX_READ_CALENDARS: usize = 25;

/// Fetched events for one range of days.
struct Cached {
    from: Date,
    to: Date,
    fetched: Instant,
    events: Vec<CalendarEvent>,
}

/// The Google Calendar connection: reads events, writes blocks.
pub struct GoogleCalendar {
    db: Arc<Db>,
    google: Arc<dyn Google>,
    /// A short-lived access token and when to stop using it.
    access: Mutex<Option<(String, Instant)>>,
    cache: Mutex<Vec<Cached>>,
    changed: Arc<Notify>,
    /// One write pass at a time.
    syncing: tokio::sync::Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` on a blocking thread, so the runtime's one thread never waits on
/// the network.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Upstream(format!("the calendar call failed: {e}")))
}

fn upstream(error: &GoogleError) -> AppError {
    match error {
        GoogleError::Unauthorized => AppError::Upstream(
            "Google no longer accepts the connection: run `taskdeck calendar connect` again".into(),
        ),
        other => AppError::Upstream(format!("Google Calendar: {other}")),
    }
}

fn not_connected() -> AppError {
    AppError::Conflict("Google Calendar isn't connected: run `taskdeck calendar connect`".into())
}

impl GoogleCalendar {
    /// Reads and writes the calendar of whoever connects, through `google`.
    /// Watches `db` for changes to write.
    pub fn new(db: Arc<Db>, google: Arc<dyn Google>) -> Arc<Self> {
        let changed = Arc::new(Notify::new());
        db.on_change(Arc::clone(&changed));
        Arc::new(Self {
            db,
            google,
            access: Mutex::new(None),
            cache: Mutex::new(Vec::new()),
            changed,
            syncing: tokio::sync::Mutex::new(()),
        })
    }

    /// The Google client, for the sign-in flow's code exchange.
    pub fn google(&self) -> Arc<dyn Google> {
        Arc::clone(&self.google)
    }

    fn zone(&self) -> &TimeZone {
        self.db.time_zone()
    }

    fn zone_name(&self) -> String {
        self.zone().iana_name().unwrap_or("UTC").to_owned()
    }

    fn forget_tokens_and_cache(&self) {
        *lock(&self.access) = None;
        lock(&self.cache).clear();
    }

    // -----------------------------------------------------------------------
    // Access tokens

    /// A current access token, refreshing it if needed. A refused refresh
    /// marks the connection as needing to be made again.
    fn access_token(&self, account: &Account) -> Result<String, GoogleError> {
        if let Some((token, until)) = lock(&self.access).clone()
            && Instant::now() < until
        {
            return Ok(token);
        }
        match self.google.refresh(&account.refresh_token) {
            Ok(fresh) => {
                let lasts = Duration::from_secs(fresh.expires_in.saturating_sub(60));
                *lock(&self.access) = Some((fresh.access_token.clone(), Instant::now() + lasts));
                Ok(fresh.access_token)
            }
            Err(GoogleError::Unauthorized) => {
                self.mark_reconnect_needed();
                Err(GoogleError::Unauthorized)
            }
            Err(e) => Err(e),
        }
    }

    fn mark_reconnect_needed(&self) {
        tracing::warn!("Google refused the calendar connection; it must be made again");
        self.forget_tokens_and_cache();
        if let Err(e) = self.db.write(|w| accounts::record_sync(w, Err(RECONNECT_NEEDED))) {
            tracing::error!(error = %e, "recording the calendar error failed");
        }
    }

    /// Calls `f` with an access token, once more with a fresh one if Google
    /// says the first is no good.
    fn with_access<T>(
        &self,
        account: &Account,
        f: impl Fn(&str) -> Result<T, GoogleError>,
    ) -> Result<T, GoogleError> {
        let token = self.access_token(account)?;
        match f(&token) {
            Err(GoogleError::Unauthorized) => {
                *lock(&self.access) = None;
                let token = self.access_token(account)?;
                let result = f(&token);
                if matches!(result, Err(GoogleError::Unauthorized)) {
                    self.mark_reconnect_needed();
                }
                result
            }
            other => other,
        }
    }

    fn account(&self) -> AppResult<Account> {
        self.db.read(accounts::get)?.ok_or_else(not_connected)
    }

    // -----------------------------------------------------------------------
    // Connecting

    /// Finishes connecting `email`'s account with the tokens Google gave:
    /// finds or makes the Taskdeck calendar, and starts reading the primary
    /// calendar (or keeps the choice, when the same account connects again).
    pub async fn connected(self: &Arc<Self>, email: String, grant: Grant) -> AppResult<()> {
        let me = Arc::clone(self);
        blocking(move || me.finish_connect(&email, grant)).await??;
        self.changed.notify_one();
        Ok(())
    }

    fn finish_connect(&self, email: &str, grant: Grant) -> AppResult<()> {
        let refresh_token = grant.refresh_token.ok_or_else(|| {
            AppError::Upstream(
                "Google sent no refresh token. Remove Taskdeck's access in your Google account's \
                 security settings, then connect again."
                    .into(),
            )
        })?;
        let access = grant.access_token;
        let calendars = self.google.calendars(&access).map_err(|e| upstream(&e))?;
        let previous = self.db.read(accounts::get)?;
        let known = previous
            .as_ref()
            .map(|p| p.taskdeck_calendar_id.clone())
            .filter(|id| calendars.iter().any(|c| c.id == *id));
        let found = known.or_else(|| {
            calendars
                .iter()
                .find(|c| c.summary == CALENDAR_NAME && !c.primary)
                .map(|c| c.id.clone())
        });
        let taskdeck_id = match found {
            Some(id) => id,
            None => self
                .google
                .create_calendar(&access, CALENDAR_NAME, &self.zone_name())
                .map_err(|e| upstream(&e))?,
        };
        let read = previous.filter(|p| p.email == email).map_or_else(
            || {
                calendars
                    .iter()
                    .filter(|c| c.primary)
                    .map(|c| c.id.clone())
                    .collect()
            },
            |p| p.read_calendar_ids,
        );
        self.db
            .write(|w| accounts::connect(w, email, &refresh_token, &taskdeck_id, &read))?;
        self.forget_tokens_and_cache();
        *lock(&self.access) = Some((
            access,
            Instant::now() + Duration::from_secs(grant.expires_in.saturating_sub(60)),
        ));
        tracing::info!(%email, "Google Calendar connected");
        Ok(())
    }

    /// Forgets the account, revoking its token at Google if Google answers.
    /// The Taskdeck calendar and its events stay in Google Calendar.
    pub async fn disconnect(self: &Arc<Self>) -> AppResult<()> {
        let Some(account) = self.db.read(accounts::get)? else {
            return Ok(());
        };
        let google = Arc::clone(&self.google);
        let revoked = blocking(move || google.revoke(&account.refresh_token)).await?;
        if let Err(e) = revoked {
            tracing::warn!(error = %e, "revoking the Google token failed; forgetting it anyway");
        }
        self.db.write(accounts::disconnect)?;
        self.forget_tokens_and_cache();
        Ok(())
    }

    /// Whether an account is connected, and how syncing is going.
    pub fn status(&self) -> AppResult<CalendarStatus> {
        self.db.read(accounts::status)
    }

    /// The person's calendars, the ones read marked.
    pub async fn calendars(self: &Arc<Self>) -> AppResult<Vec<CalendarInfo>> {
        let account = self.account()?;
        let me = Arc::clone(self);
        let entries = blocking(move || {
            let account = me.account()?;
            me.with_access(&account, |token| me.google.calendars(token))
                .map_err(|e| upstream(&e))
        })
        .await??;
        let mut out: Vec<CalendarInfo> = entries
            .into_iter()
            .map(|entry| CalendarInfo {
                read: account.read_calendar_ids.contains(&entry.id),
                taskdeck: entry.id == account.taskdeck_calendar_id,
                name: entry.name().to_owned(),
                color: entry.background_color.clone(),
                primary: entry.primary,
                id: entry.id,
            })
            .collect();
        out.sort_by(|a, b| {
            (!a.primary, a.taskdeck, a.name.to_lowercase()).cmp(&(
                !b.primary,
                b.taskdeck,
                b.name.to_lowercase(),
            ))
        });
        Ok(out)
    }

    /// Reads these calendars' events from now on. The Taskdeck calendar is
    /// left out: its events are the blocks.
    pub fn set_read(&self, calendar_ids: Vec<String>) -> AppResult<CalendarStatus> {
        let account = self.account()?;
        let mut ids: Vec<String> = Vec::new();
        for id in calendar_ids {
            let id = id.trim().to_owned();
            if id.is_empty() || id.len() > 1024 {
                return Err(taskdeck_core::ValidationError::new(
                    "calendar_ids",
                    "each id must be 1 to 1024 characters",
                )
                .into());
            }
            if id != account.taskdeck_calendar_id && !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() > MAX_READ_CALENDARS {
            return Err(taskdeck_core::ValidationError::new(
                "calendar_ids",
                format!("at most {MAX_READ_CALENDARS} calendars"),
            )
            .into());
        }
        self.db.write(|w| accounts::set_read(w, &ids))?;
        lock(&self.cache).clear();
        self.status()
    }

    // -----------------------------------------------------------------------
    // Reading events

    /// The events from `from` to `to` (local days, both included) on the
    /// calendars the person reads, by start. Empty when not connected.
    pub async fn events(self: &Arc<Self>, from: Date, to: Date) -> AppResult<Vec<CalendarEvent>> {
        if self.db.read(accounts::get)?.is_none() {
            return Ok(Vec::new());
        }
        {
            let mut cache = lock(&self.cache);
            cache.retain(|c| c.fetched.elapsed() < CACHE_TTL);
            if let Some(hit) = cache.iter().find(|c| c.from == from && c.to == to) {
                return Ok(hit.events.clone());
            }
        }
        let me = Arc::clone(self);
        let events = blocking(move || me.fetch_events(from, to)).await??;
        let mut cache = lock(&self.cache);
        if cache.len() >= MAX_CACHED {
            cache.remove(0);
        }
        cache.push(Cached {
            from,
            to,
            fetched: Instant::now(),
            events: events.clone(),
        });
        Ok(events)
    }

    fn fetch_events(&self, from: Date, to: Date) -> AppResult<Vec<CalendarEvent>> {
        let Some(account) = self.db.read(accounts::get)? else {
            return Ok(Vec::new());
        };
        if account.needs_reconnect() {
            return Err(upstream(&GoogleError::Unauthorized));
        }
        let ids: Vec<&String> = account
            .read_calendar_ids
            .iter()
            .filter(|id| **id != account.taskdeck_calendar_id)
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let zone = self.zone();
        let instant = |day: Date| -> AppResult<String> {
            day.to_zoned(zone.clone())
                .map(|z| z.timestamp().to_string())
                .map_err(|e| AppError::BadRequest(format!("that day can't be read: {e}")))
        };
        let time_min = instant(from)?;
        let time_max = instant(to.tomorrow().unwrap_or(to))?;
        let calendars = self
            .with_access(&account, |token| self.google.calendars(token))
            .map_err(|e| upstream(&e))?;
        let mut events = Vec::new();
        for id in ids {
            let entry = calendars.iter().find(|c| c.id == *id);
            let listed = self.with_access(&account, |token| {
                self.google.events(token, id, &time_min, &time_max)
            });
            let listed = match listed {
                Ok(listed) => listed,
                // A calendar the person unsubscribed from: skip it.
                Err(GoogleError::NotFound) => continue,
                Err(e) => return Err(upstream(&e)),
            };
            for event in listed {
                if let Some(event) = convert(event, id, entry, zone) {
                    events.push(event);
                }
            }
        }
        events.sort_by(|a, b| {
            (&a.start_date, &a.start_time, &a.title).cmp(&(&b.start_date, &b.start_time, &b.title))
        });
        Ok(events)
    }

    // -----------------------------------------------------------------------
    // Writing blocks

    /// Writes every current block to the Taskdeck calendar as it should be,
    /// and deletes the events of deleted blocks. Only changed blocks cost a
    /// call. Errors are recorded in the account's `last_error`.
    pub async fn reconcile(self: &Arc<Self>) {
        let _one_at_a_time = self.syncing.lock().await;
        let me = Arc::clone(self);
        match blocking(move || me.reconcile_now()).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) | Err(e) => tracing::warn!(error = %e, "writing blocks to Google Calendar failed"),
        }
    }

    fn reconcile_now(&self) -> AppResult<()> {
        let Some(account) = self.db.read(accounts::get)? else {
            return Ok(());
        };
        if account.needs_reconnect() {
            return Ok(());
        }
        let today = self.db.today();
        let zone_name = self.zone_name();
        let calendar = account.taskdeck_calendar_id.clone();
        let mut failure: Option<String> = None;
        let mut wrote = false;
        for row in self.db.read(blocks::for_calendar)? {
            let block = &row.block;
            if block.deleted_at.is_some() {
                let Some(event_id) = &row.event_id else { continue };
                match self.with_access(&account, |t| self.google.delete_event(t, &calendar, event_id)) {
                    Ok(()) | Err(GoogleError::NotFound) => {
                        self.db
                            .write(|w| accounts::set_block_event(w, &block.id, None, None))?;
                        wrote = true;
                    }
                    Err(GoogleError::Unauthorized) => return Ok(()),
                    Err(e) => failure = Some(e.to_string()),
                }
                continue;
            }
            if blocks::last_day(block).is_some_and(|last| last < today) {
                // Over: what was written stays as a record.
                continue;
            }
            let body = event_body(&row, &zone_name, self.zone());
            let hash = crate::hex::encode(&Sha256::digest(body.to_string().as_bytes()));
            if row.event_id.is_some() && row.hash.as_deref() == Some(hash.as_str()) {
                continue;
            }
            let event_id = event_id(&block.id);
            // The event's id is the block's, so a write that was lost here
            // (inserted, but not recorded) shows up as a conflict, and an
            // event deleted in Google as not found.
            let written = self.with_access(&account, |t| {
                if row.event_id.is_some() {
                    match self.google.update_event(t, &calendar, &event_id, &body) {
                        Err(GoogleError::NotFound) => self.google.insert_event(t, &calendar, &body),
                        other => other,
                    }
                } else {
                    match self.google.insert_event(t, &calendar, &body) {
                        Err(GoogleError::Conflict) => {
                            self.google.update_event(t, &calendar, &event_id, &body)
                        }
                        other => other,
                    }
                }
            });
            match written {
                Ok(()) => {
                    self.db
                        .write(|w| accounts::set_block_event(w, &block.id, Some(&event_id), Some(&hash)))?;
                    wrote = true;
                }
                Err(GoogleError::Unauthorized) => return Ok(()),
                Err(e) => failure = Some(e.to_string()),
            }
        }
        if wrote || failure.is_some() || account.last_error.is_some() {
            self.db
                .write(|w| accounts::record_sync(w, failure.as_deref().map_or(Ok(()), Err)))?;
        }
        if wrote {
            tracing::info!("time blocks written to Google Calendar");
        }
        Ok(())
    }

    /// Writes blocks a moment after each change, and every quarter hour.
    /// Runs until the server stops.
    pub async fn run(self: Arc<Self>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = self.changed.notified() => tokio::time::sleep(DEBOUNCE).await,
                _ = tick.tick() => {}
            }
            self.reconcile().await;
        }
    }
}

/// The Google event id for a block: its UUID without dashes, which fits
/// Google's alphabet (`a`–`v`, digits), so writing a block twice can't make
/// two events.
fn event_id(block_id: &str) -> String {
    block_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The event a block should be: its time in the person's zone, busy only
/// when protected, repeating like the block, and without Google's own
/// reminders (Taskdeck has its own).
fn event_body(row: &blocks::CalendarBlock, zone_name: &str, zone: &TimeZone) -> Value {
    let block = &row.block;
    let title = if block.title.is_empty() {
        row.task_title.clone().unwrap_or_else(|| "Time block".to_owned())
    } else {
        block.title.clone()
    };
    let start = block.date.date().to_datetime(block.start.time());
    let end = start
        .checked_add(jiff::Span::new().minutes(i64::from(block.minutes)))
        .unwrap_or(start);
    let mut recurrence = Vec::new();
    if let Some(rule) = &block.recurrence
        && let Some(mut rrule) = rule.rrule(block.date.date())
    {
        if let Some(until) = rule.until() {
            let last = until.date().to_datetime(Time::constant(23, 59, 59, 0));
            if let Ok(zoned) = last.to_zoned(zone.clone()) {
                rrule.push_str(";UNTIL=");
                rrule.push_str(&zoned.timestamp().strftime("%Y%m%dT%H%M%SZ").to_string());
            }
        }
        recurrence.push(format!("RRULE:{rrule}"));
        if !block.exceptions.is_empty() {
            let days: Vec<String> = block
                .exceptions
                .iter()
                .map(|day| {
                    day.date()
                        .to_datetime(block.start.time())
                        .strftime("%Y%m%dT%H%M%S")
                        .to_string()
                })
                .collect();
            recurrence.push(format!("EXDATE;TZID={zone_name}:{}", days.join(",")));
        }
    }
    json!({
        "id": event_id(&block.id),
        "summary": title,
        "description": "Time set aside in Taskdeck. Taskdeck keeps this event up to date; change the block there.",
        "start": { "dateTime": start.to_string(), "timeZone": zone_name },
        "end": { "dateTime": end.to_string(), "timeZone": zone_name },
        "transparency": if block.is_protected { "opaque" } else { "transparent" },
        "recurrence": recurrence,
        "reminders": { "useDefault": false },
        "extendedProperties": { "private": { "taskdeckBlock": block.id } },
    })
}

/// An event as the API gives it, or `None` for one to leave out: cancelled,
/// declined, or a working-location marker.
fn convert(
    event: Event,
    calendar_id: &str,
    entry: Option<&google::CalendarEntry>,
    zone: &TimeZone,
) -> Option<CalendarEvent> {
    if event.status.as_deref() == Some("cancelled")
        || event.event_type.as_deref() == Some("workingLocation")
        || event
            .attendees
            .iter()
            .any(|a| a.is_self && a.response_status.as_deref() == Some("declined"))
    {
        return None;
    }
    let local = |text: &str| -> Option<(DueDate, DueTime)> {
        let at: jiff::Timestamp = text.parse().ok()?;
        let zoned = at.to_zoned(zone.clone());
        let time = DueTime::parse(&format!("{:02}:{:02}", zoned.hour(), zoned.minute())).ok()?;
        Some((DueDate::from_date(zoned.date()), time))
    };
    let (all_day, start_date, start_time, end_date, end_time) = match (
        &event.start.date_time,
        &event.end.date_time,
        &event.start.date,
        &event.end.date,
    ) {
        (Some(start), Some(end), _, _) => {
            let (start_date, start_time) = local(start)?;
            let (end_date, end_time) = local(end)?;
            (false, start_date, Some(start_time), end_date, Some(end_time))
        }
        (_, _, Some(start), Some(end)) => {
            let start = DueDate::parse(start).ok()?;
            // Google's end day is the day after the last.
            let end = DueDate::parse(end)
                .ok()?
                .date()
                .yesterday()
                .ok()?
                .max(start.date());
            (true, start, None, DueDate::from_date(end), None)
        }
        _ => return None,
    };
    let join_url = join::join_url(&event);
    Some(CalendarEvent {
        location: event.location.as_deref().and_then(text::location),
        description: event.description.as_deref().and_then(text::description),
        attendees: text::attendees(&event.attendees),
        id: event.id,
        calendar_id: calendar_id.to_owned(),
        calendar_name: entry.map_or_else(|| calendar_id.to_owned(), |e| e.name().to_owned()),
        color: entry.and_then(|e| e.background_color.clone()),
        title: event
            .summary
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Busy".to_owned()),
        all_day,
        start_date,
        start_time,
        end_date,
        end_time,
        busy: event.transparency.as_deref() != Some("transparent"),
        html_link: event.html_link,
        join_url,
    })
}

/// Marks each block occurrence with the busy, timed events that overlap it.
pub fn mark_clashes(agenda: &mut Agenda) {
    let spans: Vec<(&str, DateTime, DateTime)> = agenda
        .events
        .iter()
        .filter(|e| e.busy && !e.all_day)
        .filter_map(|e| {
            let start = e.start_date.date().to_datetime(e.start_time.as_ref()?.time());
            let end = e.end_date.date().to_datetime(e.end_time.as_ref()?.time());
            Some((e.id.as_str(), start, end))
        })
        .collect();
    for block in &mut agenda.blocks {
        let start = block.date.date().to_datetime(block.start.time());
        let Ok(end) = start.checked_add(jiff::Span::new().minutes(i64::from(block.minutes))) else {
            continue;
        };
        block.clashes = spans
            .iter()
            .filter(|(_, s, e)| *s < end && start < *e)
            .map(|(id, _, _)| (*id).to_owned())
            .collect();
    }
}

/// The agenda for `query`, with the person's calendar events and clashes
/// when Google Calendar is connected. If Google can't be read, the agenda
/// still answers, saying why in `calendar_error`.
pub async fn agenda(
    db: &Db,
    calendar: Option<&Arc<GoogleCalendar>>,
    query: &AgendaQuery,
) -> AppResult<Agenda> {
    let today = db.today();
    let mut agenda = db.read(|conn| blocks::agenda(conn, query, today))?;
    if let Some(calendar) = calendar {
        match calendar.events(agenda.from.date(), agenda.to.date()).await {
            Ok(events) => {
                agenda.events = events;
                mark_clashes(&mut agenda);
            }
            Err(e) => agenda.calendar_error = Some(e.to_string()),
        }
    }
    Ok(agenda)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcal::google::{Attendee, EventTime};

    fn chicago() -> TimeZone {
        TimeZone::get("America/Chicago").unwrap()
    }

    #[test]
    fn timed_events_are_local_and_all_day_ends_are_inclusive() {
        let timed = Event {
            id: "e".into(),
            summary: Some("Standup".into()),
            start: EventTime {
                date: None,
                date_time: Some("2026-12-10T15:00:00Z".into()),
            },
            end: EventTime {
                date: None,
                date_time: Some("2026-12-10T15:30:00Z".into()),
            },
            ..Event::default()
        };
        let event = convert(timed, "primary", None, &chicago()).unwrap();
        assert_eq!(event.start_time.unwrap().as_str(), "09:00");
        assert_eq!(event.end_time.unwrap().as_str(), "09:30");
        assert!(event.busy && !event.all_day);

        let all_day = Event {
            id: "a".into(),
            start: EventTime {
                date: Some("2026-12-24".into()),
                date_time: None,
            },
            end: EventTime {
                date: Some("2026-12-26".into()),
                date_time: None,
            },
            transparency: Some("transparent".into()),
            ..Event::default()
        };
        let event = convert(all_day, "primary", None, &chicago()).unwrap();
        assert_eq!(event.end_date.as_str(), "2026-12-25");
        assert_eq!(event.title, "Busy");
        assert!(!event.busy && event.all_day);
    }

    #[test]
    fn declined_cancelled_and_location_events_are_left_out() {
        let base = Event {
            id: "e".into(),
            start: EventTime {
                date: Some("2026-12-24".into()),
                date_time: None,
            },
            end: EventTime {
                date: Some("2026-12-25".into()),
                date_time: None,
            },
            ..Event::default()
        };
        let declined = Event {
            attendees: vec![Attendee {
                is_self: true,
                response_status: Some("declined".into()),
                ..Attendee::default()
            }],
            ..base.clone()
        };
        let cancelled = Event {
            status: Some("cancelled".into()),
            ..base.clone()
        };
        let location = Event {
            event_type: Some("workingLocation".into()),
            ..base.clone()
        };
        for event in [declined, cancelled, location] {
            assert!(convert(event, "c", None, &chicago()).is_none());
        }
        assert!(convert(base, "c", None, &chicago()).is_some());
    }

    #[test]
    fn event_ids_fit_googles_alphabet() {
        assert_eq!(event_id("01A2-59f0-7c"), "01a259f07c");
    }
}
