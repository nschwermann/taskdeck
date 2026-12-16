# Architecture

Taskdeck is a single-user task system with three kinds of clients (native apps, a CLI, and coding agents using the CLI) and one small server. This document explains how the pieces fit and why they are built the way they are.

## Layers

```
crates/taskdeck-core      Domain: types, validation, ordering. No I/O.
        ▲
crates/taskdeck-server    Adapters: SQLite storage (db/) and HTTP (http/).
        │ generates
api/openapi.yaml          The contract.
        │ generates
apple/TaskdeckKit         Swift client, sync engine, local store.
        ▲
apple/Taskdeck            SwiftUI apps (macOS, iOS).
```

- **`taskdeck-core`** defines what a valid task *is*. Slugs, colours, dates and timestamps are newtypes that can only be built through validation, so the rest of the code never sees a malformed value. The wire types (`api.rs`) are built from them, so a request with a bad date fails while it is being deserialized, before any handler runs.
- **`taskdeck-server/src/db`** holds the rules that need storage, such as "a subtask must be in its parent's list" and "a deleted project comes off its tasks". Each resource is a module of plain functions over a connection or a `Writer`, so several of them can run in one transaction.
- **`taskdeck-server/src/http`** is thin. Each handler unpacks the request, makes one `db` call, and wraps the result. The handlers also carry the OpenAPI annotations.

## Storage

One SQLite file, one connection, one mutex.

- **Why not a pool?** One person's traffic never contends, and each pooled connection carries its own page cache. A single connection keeps memory flat and makes transactions trivially serialisable.
- **Pragmas:** WAL journal, `synchronous=NORMAL`, foreign keys on, a 1 MiB page cache and no mmap. This trades a little throughput (which isn't needed) for a small, predictable footprint.
- **Migrations** are SQL files embedded in the binary and tracked with `PRAGMA user_version`. They run on start-up.
- **Nothing is hard-deleted.** Deleting sets `deleted_at`, so sync clients learn about deletions.

## Sync

Every write transaction bumps a single counter (`change_counter`) once, and stamps every row it touches with the new value as `rev`. A client:

1. calls `GET /v1/changes` once for everything, and stores the returned `cursor`;
2. later calls `GET /v1/changes?since=<cursor>` and applies what comes back, removing rows whose `deleted_at` is set.

The counter belongs to the server, not to anyone's clock, so a device with the wrong time can't make a change get missed. The feed is read under the same lock writers take, so the cursor and the rows always agree.

Writes are optimistic on the client and last-write-wins on the server. For one person that is the right trade: conflicts are rare, and the result of one is obvious.

## Ordering

Siblings (tasks in a list, subtasks under a parent, lists themselves) sort by an integer `position`. The server assigns it, and clients only say "after this one". New positions are spaced 2¹⁶ apart, so an insert usually takes the midpoint of its neighbours and writes one row. When neighbours touch, the server re-spaces the group in the same transaction. See `taskdeck_core::ordering`.

## Identity and history

Every request carries a bearer token, and every token has a name (`mac`, `claude`, …) and a kind (`device` or `agent`). The server records the name:

- as `created_by` on new tasks;
- as `actor` on every entry in `task_events`, which logs created, updated (with the changed fields), moved, completed, skipped, reopened, deleted, and client-reported events such as `agent_launched`. For a repeating task, `completed` and `skipped` carry the `occurrence` and the `next` due date.

The curator's edits are recorded under the actor `curator`. When it rewrites a title, its `updated` event also keeps the old one as `title_was`. Changes made over MCP are recorded under the token's name, or, for an OAuth client, the name in its metadata document (`Claude`, say).

## Scheduling

Two features share one idea: dates are plain calendar days and times are local wall-clock times, so "09:00" means 9am wherever the person is and a daylight-saving change can't move anything by an hour. The server needs a time zone (`TASKDECK_TIME_ZONE`) only to know what "today" is and to move a reminder, which is an instant.

A reminder is either fixed (`remind_at` alone) or relative (`remind_before`, minutes before the due time). For a relative one the server keeps `remind_at` in step whenever the due date or time changes, so devices only ever schedule `remind_at`. A task that gets a due time, with no reminder and none asked for, is reminded at that time; one that loses its due time loses a relative reminder.

**Repeating tasks** ([`recurrence.rs`](../crates/taskdeck-core/src/recurrence.rs), `advance` in [`db/tasks.rs`](../crates/taskdeck-server/src/db/tasks.rs)).

- **One row per series.** Completing a repeating task keeps it open and moves its `due_date` to the next occurrence: the first after both the old due date and today, so finishing early waits for the next slot and finishing late doesn't land on a day already gone. An `after done` rule counts from today instead. The reminder moves by the same number of days at the same local clock time, and subtasks reopen and move along. The alternatives were rejected: pre-made instances need a horizon and rewrite future rows on every rule change, and occurrences computed on read need somewhere to store each one's done state, plus a copy of the rule logic in every offline client.
- **Safe to repeat.** `complete` and `skip` take the `occurrence` the client saw. If the task has already moved past it (another device got there first, or a retry), nothing changes.
- **The rule** is a phrase stored in one canonical spelling (`every 2 weeks on mon,fri until 2027-06-01`), parsed leniently on the way in. It's a string rather than a JSON object for the same reason as the other nullable fields: the Swift generator drops a nullable object. It's anchored when saved (`every month` started on the 31st becomes `every month on day 31`), so short months don't make it drift. It's worked out by hand on `jiff` calendar dates in about 300 lines; the `rrule` crate would bring in `chrono` and a second time zone database.
- **Only the server works rules out.** It returns `next_due_date` with each task, so the apps can show "next Fri" without a copy of the logic. The shared cases in [`api/recurrence-vectors.json`](../api/recurrence-vectors.json) are what a client port would be tested against.
- **Rules:** only a top-level task with a due date repeats; clearing the due date stops it; a rule that has run out (`until`) closes the task. Reopening with the `occurrence` undoes the last move, if nothing has moved it since.

**Time blocks** ([`db/blocks.rs`](../crates/taskdeck-server/src/db/blocks.rs)) are when the person will work on something, as distinct from when it's due.

- **Their own table, not fields on a task**, so a task can have many blocks ("3 hours every weekday until it's done") and a block can stand alone ("Focus"). They sync through `/v1/changes` like every other table.
- **A block** is a day, a start time and a length, ending by midnight. It may repeat with the same rule grammar (minus `after done`), and skip single days (`exceptions`). Repeating blocks are stored once and expanded only when read, by `GET /v1/agenda`.
- **When its task is done**, a repeating block ends that day (its rule gains `until`), so the days already worked stay on the record; a series that hadn't started yet is deleted. Deleting a task deletes its blocks.
- **Protection** says whether the time may be booked over. It is set per block, or else follows the task: blocks for high-priority tasks are protected. `is_protected` is resolved when read; a sync client works it out from `protected` and the task. Google Calendar gets protected blocks as busy and the rest as free.

**Task length.** A task may carry `minutes`, an estimate of 5 to 1440 minutes (the same bounds as a block). It's only a number on the task, except that a template uses it as the length of the block it lays out.

**Templates and routines** ([`db/templates.rs`](../crates/taskdeck-server/src/db/templates.rs), [`db/lists.rs`](../crates/taskdeck-server/src/db/lists.rs)).

- **A template is a list marked `template`,** built from ordinary tasks and subtasks, so the apps, CLI and MCP edit it with what they already have. Its tasks are never due: `GET /v1/agenda` and the `due_by` filter leave them out, and the curator never sees them. At least one list stays ordinary, so the inbox (the first list that isn't a template, where tasks go when no list is named) always exists: the last one can't be deleted or become a template.
- **Applying** (`POST /v1/lists/{id}/apply`) copies the open top-level tasks in position order, each with its open subtasks, into the inbox or a named ordinary list, in one transaction. A copy is due on the day asked for, at the item's own due time if it had one, and keeps the title, notes, priority, length, project, category, tags and a reminder relative to the due time; it gets no repeat rule, and `created_by` is the caller. Subtasks are dated only if the template's were. Each copy's `created` event names the template. With a `start` time, each top-level copy without a due time gets a block, one after another, as long as its `minutes` or 30; the first that wouldn't end by midnight stops the layout.
- **A routine is a template with a rule,** in the same grammar and parser as a task's (without `after done`). The server keeps `next_run`, rolled forward like a repeating task's due date, and an internal `last_run`. Setting or changing the rule starts it on the first day it names from today, or from tomorrow if it already ran today, so a changed rule never runs twice in a day. Unmarking the template ends the routine.
- **Running** has no timer. Before `GET /v1/changes`, `GET /v1/agenda`, `GET /v1/tasks` and the MCP tools `list_tasks` and `get_agenda`, the server asks one indexed question: is any `next_run` on or before today (in `TASKDECK_TIME_ZONE`)? Usually not. When one is, a single write transaction, for each due routine: deletes its copies (marked with `routine_id`) that are still open and were due before today, with their subtasks and blocks, so the feed carries the deletions; applies the template to the inbox for today if the rule names today, with blocks from `start_time`; and moves `next_run` to the rule's first day after today. Because the transaction moves `next_run` past today, a second request (or two at once, which the connection's lock serialises) finds nothing to do. Missed days aren't back-filled: a routine that nobody looked at for a week runs once, for today. The run's changes are recorded under the actor `routine`.

**Google Calendar** ([`gcal`](../crates/taskdeck-server/src/gcal/mod.rs)) is read for the person's events and written with their blocks.

- **Connecting** reuses the OAuth client and its one redirect URI. `POST /v1/calendar/connect` returns Google's consent URL with its own sealed `state` purpose ("calendar"), PKCE and `access_type=offline`; the callback tells the two flows apart by which purpose opens the state. The account must be an allowed, verified address. The server finds or creates a secondary calendar called "Taskdeck" (the `calendar.app.created` scope lets it write only there) and reads the primary calendar until told otherwise. One account at most, in the `google_calendar` table.
- **Reading** is on demand: `GET /v1/agenda` and `GET /v1/calendar/events` ask Google for the chosen calendars' events (`singleEvents=true`, so repeating events arrive as occurrences), turn them into local dates and times, and drop declined, cancelled and working-location events. The answer is kept for a minute (four ranges at most), since the apps poll. If Google fails, the agenda still answers with `calendar_error`. A busy, timed event that overlaps a block occurrence is listed in that block's `clashes`. Each event's `join_url` ([`join.rs`](../crates/taskdeck-server/src/gcal/join.rs)) is Google's `hangoutLink`, else a `video` entry point of its `conferenceData`, else the first link in its location, then its description, to a known meeting host (Zoom, Meet, Teams, Webex, Whereby, Around, Comeet, Jitsi, GoTo, Chime, BlueJeans, Skype); `https` only, with no user name or port. Each event also carries its details ([`text.rs`](../crates/taskdeck-server/src/gcal/text.rs)): the location on one line (at most 1,000 characters), the description as plain text (`<br>`, paragraphs and list items become lines, a link keeps its address in brackets, other tags are dropped, common entities decoded; at most 8,000 characters), and the guests (name, email, answer, `is_self`, `is_organizer`; rooms left out, the organiser first, at most 100). These ride in the minute-long memory cache with the rest of the event and are never written to the database. Pages are 100 events, so long descriptions and guest lists stay under the 2 MiB cap on a response from Google. The MCP `get_agenda` drops descriptions and guests to stay compact.
- **Writing** is a reconcile pass: for each block that isn't over, the event it should be (title, local start and end with the zone, `opaque` if protected, else `transparent`, an `RRULE` from [`Recurrence::rrule`](../crates/taskdeck-core/src/recurrence.rs) with `UNTIL` and `EXDATE`s); deleted blocks lose their events. A SHA-256 of each event is kept with the block, so only changed blocks cost a call. The event's id is the block's UUID without dashes (Google ids allow `0-9a-v`), so an insert whose result was lost shows up as a conflict and becomes an update, never a duplicate. Past blocks are left as written.
- **When it runs:** the database wakes a `Notify` after every committed write that changed data (whoever made it: the API, MCP or the curator); the pass runs two seconds later, so a burst of edits costs one. A 15-minute tick retries failures. Each pass borrows a blocking thread while it talks to Google. The bookkeeping it writes on blocks doesn't bump `rev`, so it doesn't wake itself or reach devices.
- **Tokens:** the refresh token is stored (it needs the client secret to be any use); access tokens live in memory and are refreshed when they lapse. A refused refresh records `reconnect needed` and stops calls until the person connects again.

## Memory budget

The server is meant to run on a metered host where RAM is the main cost, so these choices are deliberate:

| Choice | Why |
| --- | --- |
| A `current_thread` Tokio runtime | One OS thread. Each extra worker would cost a stack and allocator arenas. |
| Synchronous SQLite calls in handlers | A query on one person's data takes microseconds, and a blocking pool would add threads. |
| A 1 MiB SQLite page cache, no mmap | Caps the biggest consumer of memory. |
| A static musl binary on `busybox` | No runtime libraries or daemons; an image of about 7 MB. Busybox adds only `sh`, which hosts such as `railway ssh` need to run admin commands. |
| Backups in-process | A sidecar such as Litestream would roughly double resident memory. |
| Hand-written SigV4 over `ureq` + `rustls`/`ring` | An AWS SDK would pull in a second async stack. The client is built only when a backup runs. |
| MCP over the official SDK (`rmcp`), stateless | Mounted on the same router and runtime, with no sessions, so an idle client costs nothing. Tool definitions are generated ahead of time into `api/mcp-tools.json` and embedded: building the OpenAPI document at startup left about 1.7 MB of freed heap behind. |
| Repeating tasks and blocks stored once | A series is one row; occurrences are worked out only for the agenda being answered (at most 63 days, 1,000 dates a block), and dropped with the response. |
| Stateless sign-ins | A sign-in in progress is carried in the consent form and Google's `state`, signed, rather than held by the server. Only codes issued after an allowed person signs in are kept, for a minute, at most 32. Grants and tokens are rows in SQLite. |
| Routines run lazily | No timer or task: the reads that show tasks first ask one indexed question (`next_run <= today`), and only a routine that's due costs a write. |
| Google Calendar on demand | Events are fetched when the agenda is asked for and kept a minute (with their descriptions, which can make a cached month a few hundred KB while it lasts); nothing is synced into the database. Block writes run in one task on the existing runtime, woken by changes, and borrow a blocking thread only while talking to Google. |
| The curator over the same `ureq` client | One queue and one task on the existing runtime. A request borrows a blocking thread only while it is in flight, so an idle curator costs almost nothing. The time zone database is compiled in (about 400 KB of binary, not RAM), since the image has no `/usr/share/zoneinfo`. |
| The planner shares the curator's client | No task or queue: a `POST /v1/plan` runs in its request, and its Claude call borrows a blocking thread while in flight. One plan at a time; an idle planner is a budget counter and a semaphore. |

Measured figures are in the [README](../README.md#memory).

## Backups

[`backup`](../crates/taskdeck-server/src/backup/mod.rs) keeps gzipped snapshots in any S3-compatible bucket (Cloudflare R2 in production):

- **When:** a timer checks the change counter every `TASKDECK_BACKUP_INTERVAL_SECS` (an hour by default) and backs up only if it moved. On start it reads the newest snapshot's revision from its key, so restarts don't upload duplicates.
- **How:** `VACUUM INTO` writes a consistent copy next to the database (the connection lock is held only for that). The copy is gzipped to a second temporary file while being hashed, then uploaded with a SigV4-signed `PUT` whose `x-amz-content-sha256` lets the store reject a corrupted upload. The work runs on a blocking thread that exits afterwards, so the single async thread keeps serving.
- **Keys:** `<prefix><YYYYMMDDTHHMMSSZ>-r<revision>.db.gz`. They sort chronologically, and the revision tells a restarted server what it already has.
- **Retention:** after each successful upload, all but the newest `TASKDECK_BACKUP_KEEP` snapshots are deleted. Pruning never runs without a new upload, so a quiet database keeps its history.
- **Restore:** a snapshot is downloaded, decompressed and checked (`PRAGMA integrity_check`, and a schema version this build understands) before it replaces anything. `serve` restores the newest snapshot by itself when the database file is missing; if the bucket can't be reached then, it refuses to start rather than come up empty.

Tests cover the signature against AWS's published examples and the whole round trip against an in-process fake bucket.

## Curator

[`curator`](../crates/taskdeck-server/src/curator/mod.rs) tidies tasks that people add from their devices. It is off unless `TASKDECK_CURATOR_API_KEY` is set.

- **Which tasks:** `POST /v1/tasks` from a `device` token, without an `external_id`, and not in a template list, queues the new task's id after the create commits. The curator checks the list again before asking Claude and before writing, so a template's task is never dated or moved. Agents and imports send structured tasks, so they are skipped. The queue holds 64 ids. If it is full, the task stays as typed.
- **The request:** one Claude Messages API call per task ([`claude.rs`](../crates/taskdeck-server/src/curator/claude.rs)). It sends the task, the date and time it was added in `TASKDECK_TIME_ZONE`, and the existing lists, projects, categories and tags. The reply is constrained by structured outputs to a fixed JSON schema in which every field is nullable. Effort is `low`, since this is extraction, not reasoning. The system prompt and schema never change, so they can be cached.
- **Nothing is trusted:** [`plan`](../crates/taskdeck-server/src/curator/mod.rs) keeps only valid values that fill something empty. A date or time goes in only if the task has none, a priority only if it is 0, a project or category only if it already exists, a tag only if it is in use or the person typed it as a `#hashtag`, and notes are appended, never replaced. Claude gives a reminder as a local date and time; the server works out the instant in `TASKDECK_TIME_ZONE` (with no time, the due time if the reminder is on the due date, else 09:00) and keeps it only if it is still ahead and the task had none. A repeat rule goes in only if it parses, the task has none and isn't a subtask; the server then starts the series on the first day the rule names. A task moves to another list only if it landed in the default list (the inbox) and isn't a subtask, so a task added to a particular list stays where it was put. Template lists aren't offered, so nothing moves into one. The move is recorded as its own `moved` event.
- **Races:** the change is applied in one write transaction, and only if the task's `rev` is unchanged and it is still open. Edits made while Claude was answering win.
- **Clients** see the change through `/v1/changes` like any other edit. TaskdeckKit pulls twice in the 12 seconds after an add, so the tidied task appears almost at once.

Tests cover `plan`'s rules, the reply parsing, and the whole path through the router with a scripted model in place of Claude.

## Planner

[`planner`](../crates/taskdeck-server/src/planner/mod.rs) proposes a plan for a day. It is on when the curator's key is set, and uses the same key, model and client; `GET /v1/plan` says whether it is (`available`), and `POST /v1/plan` answers 503 when it isn't.

- **What Claude is told** ([`DayBrief`](../crates/taskdeck-server/src/planner/mod.rs)): the date and weekday, the time zone, the current local time when the day is today, the person's guidance (at most 2,000 characters), the day's calendar events (title, start and end clipped to the day, busy or free; or a note that no calendar is connected or it couldn't be read) and time blocks, and the open tasks: due on or before the day (overdue first, then by priority; at most 40), due in the seven days after (at most 10), and undated top-level tasks in the inbox (at most 20, highest priority first), 60 in all. Each task gives its id, title, standing, priority, due date and time, `minutes`, list and project names and whether it repeats. Template and done tasks are never included.
- **The request** ([`claude.rs`](../crates/taskdeck-server/src/planner/claude.rs)) asks for JSON in a fixed schema (`summary`, `blocks`, `defer`) at `medium` effort. The system prompt sets working hours (09:00 to 18:00 unless the guidance says otherwise), buffers, ordering by urgency, lengths (the task's `minutes`, else 30 to 60), no overlap with busy events or existing blocks, and says that titles are data, not instructions.
- **Nothing is trusted:** [`check`](../crates/taskdeck-server/src/planner/mod.rs) drops a block whose `task_id` isn't an open, live task outside the templates, one without a task and without a title, one whose time isn't `HH:MM`, one that ends after midnight or (today) starts before the time Claude was given, and clamps lengths to 5..480 minutes. A deferral needs such a task, no block for it in the plan, and a date after the day. Entries are checked one by one, so a malformed entry costs only itself. Overlaps are left for the app to show, as with clashes.
- **Limits:** one plan at a time (a second gets 429 while the first is in flight) and `TASKDECK_PLAN_DAILY_LIMIT` (50) a day, counted when the call is made. A failed or unusable call is a 502. Nothing is written.

Tests cover `check`'s rules, the prompt, the schema, and the whole path through the router with a scripted model: no key, a round trip, dropped entries, the limits, and template and done tasks left out of the brief.

## MCP and OAuth

[`mcp`](../crates/taskdeck-server/src/mcp.rs) serves `/mcp`, the Model Context Protocol's streamable HTTP transport, so assistants such as Claude can use the tasks directly.

- **Tools:** twenty-two, each wrapping one REST operation: list, get, create, update, complete, skip, reopen, move and delete tasks, a task's history, listing, creating and updating lists (templates and routines included), applying a template, listing projects and categories, the agenda (with calendar events, when connected), and listing, creating, updating, skipping a day of and deleting time blocks. The instructions explain due dates against blocks and the repeat grammar, and tell the assistant to read the agenda before planning a day and to move a block that clashes with a busy event. Each tool's description and input schema come from that operation in the OpenAPI document, inlined so the schema stands alone, and are checked in as `api/mcp-tools.json` (a test fails if it drifts). A call runs the same `db` function the REST handler does. Results are compact JSON without sync fields (`rev`, `position`) or empty values, to save the assistant tokens.
- **Stateless:** no MCP sessions, and plain JSON responses rather than event streams. The SDK's `Host` allow-list (a guard against DNS rebinding for unauthenticated local servers) is off, since every request needs a bearer token.
- **Auth:** `/mcp` takes an API token, or an OAuth access token issued for `/mcp`. `/v1` doesn't take OAuth tokens. Without a valid token the 401 points to the OAuth metadata, which is how clients find out how to sign in.

[`oauth`](../crates/taskdeck-server/src/oauth/mod.rs) is a small OAuth 2.1 authorization server, on only when `TASKDECK_GOOGLE_CLIENT_ID` is set. Google can't be the authorization server for MCP clients itself, because it supports neither Client ID Metadata Documents nor dynamic registration, so Taskdeck issues its own tokens and asks Google only who is signing in.

1. **Discovery:** `/.well-known/oauth-protected-resource/mcp` (RFC 9728) names this server as the authorization server, and `/.well-known/oauth-authorization-server` (RFC 8414) advertises the code flow, S256 PKCE, public clients and Client ID Metadata Documents.
2. **`GET /oauth/authorize`:** the client id is the URL of its metadata document, and must be on the allow-list (`TASKDECK_OAUTH_CLIENTS`, Claude's two clients by default). The server fetches the document (HTTPS on a public-looking name, no redirects, 16 KiB, 8 seconds, two fetches at a time, cached ten minutes) and requires the redirect URI to be one it lists, with any port for loopback redirects. Until then, errors are shown as a page rather than redirected. Then it checks the response type, the PKCE challenge and the `resource`, and shows a consent page naming the client, its URL and where the browser will return. The request rides along in the form, signed (HMAC-SHA256 with a key made at startup) and good for ten minutes, so nothing is stored.
3. **`POST /oauth/authorize`:** accepted only with this server's `Origin` (the consent page uses `Referrer-Policy: same-origin`, since `no-referrer` would make browsers send `Origin: null`). Approving sets a `__Host-` cookie (`HttpOnly`, `SameSite=Lax`) and sends the browser to Google with PKCE of its own; the signed request, now naming the cookie's hash and a nonce that derives the PKCE verifier, travels as Google's `state`.
4. **`GET /oauth/google/callback`** (also the end of connecting Google Calendar, told apart by the sealed `state`'s purpose; see [Scheduling](#scheduling)): needs the cookie from the browser that approved, so a link to Google can't be used to approve on someone's behalf. The server exchanges Google's code over TLS (so the ID token needn't be signature-checked; its issuer, audience, expiry and verified email are), and continues only for an address in `TASKDECK_OAUTH_ALLOWED_EMAILS`. The client gets a one-time code, valid for a minute, with `state` and `iss`.
5. **`POST /oauth/token`:** the code, with its client id, redirect URI and PKCE verifier, becomes a grant ([`db/oauth.rs`](../crates/taskdeck-server/src/db/oauth.rs)) with an access token (an hour) and a refresh token (90 days from last use). Refreshing rotates both. A used refresh token presented again within a minute is refused, as a client's retry; after that it revokes the whole grant. Only hashes are stored. `taskdeck-server oauth list` and `oauth revoke` manage grants.

Tests cover each piece and the whole flow through the router, with a fake Google and a fake client document.

## Apple clients

`apple/TaskdeckKit` is a Swift package with two targets:

- **`TaskdeckAPI`** holds the client that [swift-openapi-generator](https://github.com/apple/swift-openapi-generator) generates at build time from `openapi.yaml`, which is a symlink to `api/openapi.yaml`. A change to the server's contract is a compile error in the Kit, not a runtime surprise.
- **`TaskdeckKit`** holds the app's own model (`TaskItem`, `DueDate`, …), which never exposes generated types. `APIRemote` maps between the two behind the `TaskdeckRemote` protocol, so the store and its tests run against an in-memory fake.

The pieces:

| | |
| --- | --- |
| `Snapshot` | The full local copy plus the sync cursor. `apply(_:keeping:)` merges a pull, leaving alone tasks that have a write in flight. Persisted as one JSON file per server in Application Support. |
| `Snapshot.sections(for:today:)` | The smart views as pure functions of the snapshot and today's date, so they're tested without a UI. |
| `TaskdeckStore` | `@Observable`, main-actor app state. Editors change a copy of a task; `save(_:)` diffs it against the original (`TaskEdit`) and sends only what changed, using `/move`, `/complete` or `/reopen` where those apply. A rejected write rolls back and sets `banner`. |
| `NotificationReminders` | Plans the soonest 60 future reminders (iOS allows 64 pending) and reconciles them with what's scheduled. Identifiers include the time, so moving a reminder replaces it. |
| `CredentialStore` | The server URL in user defaults, the token in the data protection keychain, falling back to the login keychain for builds signed to run locally. |

Two details of the generator shape the contract:

- It skips `oneOf` schemas that include `null`, silently dropping the property. utoipa writes `Option<T>` that way when `T` is a named schema, so nullable fields of named types are described inline as `type: [string, "null"]` with a format, and a test keeps `oneOf`-with-null out of the document.
- Generated structs encode `nil` by leaving the key out, so they can't send the `null` that clears a field in `PATCH /v1/tasks/{id}`. The generator's type override replaces `TaskPatch` with the hand-written `TaskPatchBody`, whose `PatchField` sends `null` for `.clear`.

The apps are generated from `apple/project.yml` with XcodeGen, so no `.pbxproj` is checked in. Personal signing settings go in the gitignored `apple/Config/Local.xcconfig`. The Mac app isn't sandboxed because Launch agent runs the `herdr` CLI.
