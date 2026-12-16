# Taskdeck

A self-hosted task system for one person and their coding agents. A tiny Rust server keeps the tasks. Native apps for macOS and iOS let you work with them, a CLI lets agents read and write them under their own identity, and an MCP endpoint lets AI assistants such as Claude do the same. Next up: one click to hand a task to a Claude agent in [Herdr](https://herdr.dev).

> **Status:** early. The server is deployed with off-site backups. The CLI and agent skill work, and the first Mac and iOS apps sync, edit and fire reminders. An MCP endpoint lets assistants such as Claude in. Launch agent and polish come next. See [the roadmap](#roadmap).

## Why

Most task apps keep tasks in a shape agents can't use well: tags crammed into notes, no record of who changed what, an API built for something else. Taskdeck treats agents as first-class users. They get their own tokens, every change records its author, and the API has a single OpenAPI contract that the apps are generated from. It is also cheap to run: the whole server idles in under **2 MiB of RAM**.

## Architecture

```mermaid
flowchart LR
    subgraph Clients
        mac["Taskdeck for macOS<br/>(SwiftUI)"]
        ios["Taskdeck for iOS<br/>(SwiftUI)"]
        cli["taskdeck CLI<br/>(people and agents)"]
        assistant["AI assistants<br/>(MCP clients)"]
    end
    kit["TaskdeckKit<br/>generated client · sync · local store"]
    server["taskdeck-server<br/>Rust · axum · SQLite"]
    spec[("api/openapi.yaml")]

    mac --> kit
    ios --> kit
    kit -- "HTTPS + bearer token" --> server
    cli -- "HTTPS + bearer token" --> server
    assistant -- "MCP + OAuth" --> server
    server -. "sign in" .-> google["Google"]
    server -. generates .-> spec
    spec -. generates .-> kit
    server -. "optional: tidy new tasks" .-> claude["Claude API"]
```

| Part | Path | What it is |
| --- | --- | --- |
| `taskdeck-core` | [`crates/taskdeck-core`](crates/taskdeck-core) | Domain types and rules with no I/O: validated slugs, dates and colours, sibling ordering, and the API's wire types. |
| `taskdeck-server` | [`crates/taskdeck-server`](crates/taskdeck-server) | The HTTP API over one SQLite file, plus an MCP endpoint with OAuth sign-in, token management, off-site backups and an optional curator that has Claude tidy new tasks and propose a plan for a day. |
| `taskdeck-cli` | [`crates/taskdeck-cli`](crates/taskdeck-cli) | The `taskdeck` command, for people and agents. |
| OpenAPI contract | [`api/openapi.yaml`](api/openapi.yaml) | Generated from the server's code. A test fails if it drifts. The MCP tools ([`api/mcp-tools.json`](api/mcp-tools.json)) are generated from it the same way. |
| TaskdeckKit | [`apple/TaskdeckKit`](apple/TaskdeckKit) | Swift package: the client generated from the contract at build time, the sync engine, the local store and app state. |
| Apps | [`apple/Taskdeck`](apple/Taskdeck) | SwiftUI apps for macOS (with a menu bar extra) and iOS, sharing most of their views. |
| Agent skill | [`skills/taskdeck`](skills/taskdeck) | Teaches a coding agent to manage your to-dos with the CLI. |

More detail is in [docs/architecture.md](docs/architecture.md).

## Quick start

You need Rust 1.88 or later.

```sh
# Run the server on :8080 with ./taskdeck.db
cargo run -p taskdeck-server

# In another shell, create a token (the secret is printed once)
TOKEN=$(cargo run -q -p taskdeck-server -- token create laptop)

curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"title": "Try Taskdeck", "due_date": "2026-12-24"}' \
     localhost:8080/v1/tasks
curl -s -H "Authorization: Bearer $TOKEN" localhost:8080/v1/tasks
```

Or run the container (5.4 MB: a single static binary on busybox):

```sh
docker build -t taskdeck-server .
docker run -p 8080:8080 -v taskdeck-data:/data taskdeck-server
docker exec <container> /taskdeck-server token create laptop
```

### Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `TASKDECK_DB` | `taskdeck.db` (`/data/taskdeck.db` in the image) | The SQLite file. Created and migrated on start. |
| `TASKDECK_ADDR` | — | The address to listen on, e.g. `127.0.0.1:9000`. |
| `PORT` | `8080` | Used when `TASKDECK_ADDR` is unset; hosts such as Railway set it. Listens on `[::]`. |
| `TASKDECK_LOG` | `info` | Log level: `error`, `warn`, `info`, `debug` or `trace`. |
| `TASKDECK_TIME_ZONE` | `UTC` | Your IANA time zone, such as `America/Chicago`. It decides what "today" means for repeating tasks, routines and the agenda, keeps a repeating task's reminder at the same clock time across daylight-saving changes, and is what the curator and MCP clients read dates in. |

Backups to an S3-compatible bucket (Cloudflare R2, AWS S3, MinIO…) turn on when `TASKDECK_BACKUP_BUCKET` is set:

| Variable | Default | Meaning |
| --- | --- | --- |
| `TASKDECK_BACKUP_BUCKET` | — | The bucket. Setting it turns backups on. |
| `TASKDECK_BACKUP_ENDPOINT` | — | The S3 endpoint, e.g. `https://<account>.r2.cloudflarestorage.com`. |
| `TASKDECK_BACKUP_ACCESS_KEY_ID`, `TASKDECK_BACKUP_SECRET_ACCESS_KEY` | — | A key that can read, write, list and delete in that bucket. Scope it to the one bucket. |
| `TASKDECK_BACKUP_REGION` | `auto` | The signing region (`auto` suits R2). |
| `TASKDECK_BACKUP_PREFIX` | `taskdeck/` | Prepended to every snapshot's key. |
| `TASKDECK_BACKUP_INTERVAL_SECS` | `3600` | How often to check for changes. A snapshot is taken only if something changed. |
| `TASKDECK_BACKUP_KEEP` | `168` | How many snapshots to keep (a week of hourly ones). |

The curator turns on when `TASKDECK_CURATOR_API_KEY` is set. A few seconds after you add a task from the app, it asks Claude to move dates, times and urgency out of the title into fields ("call plumber tmrw 9am urgent" becomes "Call plumber", due tomorrow at 09:00, priority 3). "Remind me" sets a reminder: at the time you name, or else at the due time, or 09:00 on the due date. "Every Sunday" or "each month on the 1st" becomes a repeat rule, starting on the first matching day if you named no date. It also shortens the title, files the task under a project or category you already have, turns typed `#hashtags` into tags, and moves a task out of the default list into another list it plainly belongs in ("milk" into Shopping). It only fills in what you left empty, and it never creates projects, categories or lists. It leaves template lists alone: a task added to one isn't tidied, and nothing is moved into one. A task you edit before it answers is left alone. Tasks from agent tokens and imports are skipped, since they arrive structured. Each tidy-up shows in the task's history as the actor `curator`, with the title it replaced.

| Variable | Default | Meaning |
| --- | --- | --- |
| `TASKDECK_CURATOR_API_KEY` | — | An Anthropic API key. Setting it turns the curator on. |
| `TASKDECK_CURATOR_MODEL` | `claude-sonnet-5-5` | The Claude model to ask. |
| `TASKDECK_CURATOR_DAILY_LIMIT` | `200` | The most tasks a day it sends to Claude; the rest stay as typed. A guard against a leaked token running up the bill. |
| `TASKDECK_PLAN_DAILY_LIMIT` | `50` | The most days a day it plans (see below); past that, planning answers 429 until tomorrow. |
| `TASKDECK_TIME_ZONE` | `UTC` | The same setting as above, so "tomorrow" means your tomorrow. |

The same key turns on **planning a day**. Ask for a day (`POST /v1/plan`, with optional guidance such as "deep work in the morning, gym at 5") and Claude proposes blocks of time for your tasks, around that day's meetings and the blocks you already have, plus a later day for each task that won't fit. It looks at what's overdue or due that day first, then what's due in the next week and what's undated in the inbox, uses each task's length or a 30 to 60 minute guess, and assumes 09:00 to 18:00 unless you say otherwise. It only proposes: nothing changes until you accept blocks or moves in the app. The server checks every entry (real open tasks only, inside the day, not in the past) before you see it.

### Backups and restore

```sh
taskdeck-server backup now       # snapshot immediately
taskdeck-server backup list      # oldest first
taskdeck-server backup restore   # newest snapshot into TASKDECK_DB; add a key to pick one,
                                 # and --force to replace an existing database (stop the server first)
```

If the database file is missing when `serve` starts and backups are configured, the newest snapshot is restored automatically, so losing a volume costs at most one backup interval of changes.

Snapshots are plain SQLite files, not encrypted by Taskdeck, so keep the bucket private and rely on the provider's encryption at rest. They include token hashes, never token secrets.

### Deploying to Railway

1. Create a service from this repository. Railway builds the `Dockerfile`.
2. Add a volume mounted at `/data`, and set `RAILWAY_RUN_UID=0`: Railway mounts volumes owned by root, and the image otherwise runs unprivileged.
3. Set the health check path to `/healthz`. Leave App Sleeping off: the server idles under 2 MiB, so sleeping saves almost nothing, and it would pause the backup timer.
4. Set the `TASKDECK_BACKUP_*` variables above, and the curator's if you want it.
5. Create tokens over SSH: `railway ssh -- /taskdeck-server token create mac`.

### Tokens

```sh
taskdeck-server token create mac                 # a device token
taskdeck-server token create claude --kind agent # an agent token
taskdeck-server token list
taskdeck-server token revoke mac
```

Each token's name is recorded as the actor on everything it does, so a task's history shows whether you or an agent made a change. Only a SHA-256 hash of each secret is stored.

### MCP for AI assistants

`/mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server, so an assistant such as Claude can work with your tasks directly. It has twenty-two tools: list, get, create, update, complete, skip, reopen, move and delete tasks, see a task's history, list, create and update lists (templates and routines included), apply a template to a day, list your projects and categories, read the agenda for some days (with your Google Calendar events, when connected), and list, create, update, skip a day of and delete time blocks. Changes are recorded under the client's name.

Clients sign in with OAuth, and you sign in with Google. To turn it on:

1. In the [Google Cloud console](https://console.cloud.google.com/apis/credentials), create an OAuth client of type **Web application** with the redirect URI `https://<your server>/oauth/google/callback`. Its consent screen needs only the `email` scope.
2. Set the variables below and redeploy.
3. In Claude, add a custom connector with the URL `https://<your server>/mcp`. Claude finds the sign-in on its own: you approve Claude on Taskdeck's consent page, then sign in with Google. Claude Code works the same way: `claude mcp add --transport http taskdeck https://<your server>/mcp`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `TASKDECK_GOOGLE_CLIENT_ID` | — | The Google OAuth client id. Setting it turns OAuth on. |
| `TASKDECK_GOOGLE_CLIENT_SECRET` | — | Its secret. |
| `TASKDECK_PUBLIC_URL` | — | The server's public origin, e.g. `https://tasks.example.com`. Tokens are issued for `<this>/mcp`. |
| `TASKDECK_OAUTH_ALLOWED_EMAILS` | — | The Google accounts that may approve clients, comma-separated. |
| `TASKDECK_OAUTH_CLIENTS` | Claude and Claude Code | The MCP clients that may sign in: their metadata document URLs, comma-separated, or `*` for any. |

```sh
taskdeck-server oauth list            # clients you've approved
taskdeck-server oauth revoke 0193ab12 # sign one out (its id, or the first few characters)
```

Without OAuth, `/mcp` still accepts an API token as `Authorization: Bearer <token>`, for clients that let you set a header.

### Google Calendar

With Google Calendar connected, the agenda shows your events next to your time blocks, and each block is written to a calendar of Taskdeck's own named "Taskdeck". A protected block (one for a High-priority task, unless you say otherwise) shows you as busy; any other block shows you as free, so a booking page can still offer that time. When a meeting lands on a block, the agenda marks the clash, and you or an assistant move the block.

It uses the Google OAuth client from the MCP setup above, so set that up first. Then, once:

1. In the Google Cloud project that owns the OAuth client, enable the **Google Calendar API**.
2. On the consent screen's **Data Access** page, add the scopes `calendar.app.created`, `calendar.calendarlist.readonly` and `calendar.events.readonly`.
3. If your consent screen's **Audience** is Internal (a Google Workspace app), skip this. If it's External, set the publishing status to **In production**. In "Testing", Google expires the server's access after seven days. An unverified app works for its owner; Google just shows a warning screen while you connect.
4. In the app, open **Settings → Calendar**, click **Connect Google Calendar** and approve in the browser. The server reads your primary calendar at first; turn others on in the same place. (Or from a terminal: `taskdeck calendar connect`, `ls` and `read <name>`.)
5. If you take bookings, open your booking page's settings in Google Calendar and have it check the "Taskdeck" calendar for conflicts, so protected blocks can't be booked over.

Each event carries its join link when it has one: Google Meet's, a conferencing add-on's (Zoom's, say), or else a link in its location or description to a known video service: Zoom, Teams, Webex, Whereby, Around, Comeet, Jitsi, GoTo, Chime, BlueJeans or Skype. Only `https` links to those services are taken from free text. Events also carry their location, their description as plain text (Google's formatting turned into lines) and their guests with each one's answer, so the apps can show an event's details. These are passed through, never stored. The server reads events when asked (and keeps them for a minute), and writes blocks a couple of seconds after any change, plus every quarter hour to catch up after a failure. Past blocks stay on the calendar as a record. `taskdeck calendar status` shows the last write and any problem; `taskdeck calendar disconnect` revokes the server's access and leaves the "Taskdeck" calendar in place.

## The `taskdeck` CLI

`taskdeck` reads and writes tasks from a terminal. It is built for people and for coding agents, and every command takes `--json`, which prints the API's own objects.

```sh
cargo install --path crates/taskdeck-cli --locked     # or --root ~/.local
```

**Configure** the server and a token. Tokens are never read from files.

- The URL comes from `TASKDECK_URL`, or from `url = "https://tasks.example.com"` in `~/.config/taskdeck/config.toml` (or under `$XDG_CONFIG_HOME`).
- The token comes from `TASKDECK_TOKEN`, or on macOS from the login Keychain (service `taskdeck`, account `cli`). To store one without putting it on a command line:

  ```sh
  read -rs T && printf 'add-generic-password -U -s taskdeck -a cli -w %s\n' "$T" | security -i; unset T
  ```

Create the token on the server with `taskdeck-server token create <name> --kind agent`, or `--kind device` for a person.

```sh
taskdeck ls                                  # open tasks, grouped by list
taskdeck ls --due today                      # due today or overdue; also overdue, upcoming, tomorrow, YYYY-MM-DD
taskdeck add "Renew passport" --due 2026-12-24 --time 09:30 -p 2 --project home -t errand
taskdeck add "Call the bank" --remind "2026-12-09 08:00" --notes "About the wire fee"
taskdeck show 7c2e91ab                       # short id: the last 8 characters of the id
taskdeck add "Dentist" --due 2026-12-14 --time 15:00 --remind-before 30m
taskdeck add "Read the RFC" --minutes 45                  # how long it should take; --no-minutes on edit clears it
taskdeck edit 7c2e91ab --due tomorrow --add-tag waiting   # --no-due, --no-remind, … clear a field
taskdeck done 7c2e91ab                       # also reopen, rm
taskdeck lists | projects | categories

taskdeck add "Water plants" --due today --repeat "every 3 days after done"
taskdeck edit 7c2e91ab --repeat "every month on last fri"   # --no-repeat stops it
taskdeck skip 7c2e91ab                       # move a repeating task on without doing it

taskdeck block add 7c2e91ab --on tomorrow --start 09:00 --length 3h --repeat "every weekday"
taskdeck block add --title Focus --start 14:00 --length 90m --protect
taskdeck block ls                            # also block edit, block rm, block skip <id> <date>
taskdeck agenda                              # today: blocks and calendar events by time, then what's due
taskdeck agenda tomorrow --days 7
taskdeck plan tomorrow -g "deep work in the morning, gym at 5"   # Claude proposes blocks and moves; changes nothing
taskdeck calendar connect                    # also calendar status, ls, read <name> [--off], disconnect

taskdeck list add Packing --template         # a template: tasks to copy, never due themselves
taskdeck add Passport --list Packing --minutes 5
taskdeck apply packing --date 2027-01-03 --at 18:00 # copy its open tasks onto a day, with time blocks
taskdeck list edit Morning --template --repeat "every weekday" --at 07:00   # a routine
taskdeck templates                           # templates, and when each routine runs next
```

**Repeating tasks.** `--repeat` takes a phrase: `every day`, `every 3 days`, `every weekday`, `every 2 weeks on mon,fri`, `every month on day 15`, `every month on last day`, `every month on 2nd tue`, `every year on dec 24`. Add `after done` to count from when you finish (`every 2 weeks after done`) and `until 2027-06-01` to end it. A repeating task stays one task: `done` moves its due date to the next occurrence (the first after both the old due date and today), carries its reminder and subtasks along, and the history keeps every completion. A rule that has run out closes the task.

**Templates** are lists of tasks to copy rather than to do: a morning routine, a packing list, a weekly review. Build one from ordinary tasks and subtasks, mark the list as a template, and `apply` it to a day: its open tasks are copied in order, with their open subtasks, into the inbox (or `--list`), due that day. A task's own due time is kept, its length (`--minutes`), labels and a relative reminder come along, and its repeat rule doesn't. With `--at`, each copy without a due time also gets a time block, one after another, as long as its length or 30 minutes, until midnight. A template's tasks are never due: they stay out of `ls --due`, the agenda and the curator.

**Routines** are templates that repeat (`--repeat`, the same phrases as tasks, without `after done`). On each day the rule names, the server applies the routine to the inbox by itself (laying out blocks from `--at`, if set) and deletes the previous runs' copies that are still open, so yesterday's unfinished routine doesn't pile up as overdue. It runs when a device, the CLI or an assistant next reads tasks that day; days nobody asked are skipped, not back-filled.

**Time blocks** are when you'll work on something, separate from when it's due. A block has a day, a local start time and a length, and either belongs to a task or stands alone with a title. A task can have many blocks, and a block can repeat: "3 hours every weekday until it's done" is one repeating block, and it ends on its own when the task is done. Blocks for high-priority tasks are *protected* unless you say `--no-protect`; protection is what a calendar sync will use to mark the time busy.

Short ids are the *end* of the id, because a UUIDv7 starts with its timestamp. Any unambiguous start or end of 4 or more characters works.

### Agent skill

[`skills/taskdeck/SKILL.md`](skills/taskdeck/SKILL.md) teaches a coding agent to manage your to-dos with the CLI. Install it for Claude Code with:

```sh
ln -s "$PWD/skills/taskdeck" ~/.claude/skills/taskdeck
```

## The apps

Native SwiftUI apps for macOS 15+ and iOS 18+, built on [TaskdeckKit](apple/TaskdeckKit). They keep a full local copy, so they open instantly, then pull `GET /v1/changes` on launch, when they come to the front, and every minute while they're there. Edits show at once and roll back with a banner if the server refuses them.

- **Views:** Today, Tomorrow, This Week and Upcoming show overdue tasks first, then each day with its meetings and time blocks in a card that folds away, and the tasks due. Click a task or a meeting to open it in a window over the page: a task's title, notes and subtasks beside its dates and details, or a meeting's time, place, guests, description and Join button. Upcoming runs eight weeks ahead, with a week strip to jump to a day and an Add Task button on every day; anything later is listed at the end. There is also each list in its own order with subtasks under their parents, and one view per project and category. Swipe a task (two fingers on a Mac's trackpad) to complete it, push it to tomorrow, send it back to the backlog with no date, reschedule it or set time aside; Reschedule offers later today, tomorrow, the weekend, next week or any date and time.
- **Calendar (Mac):** a month of days, or a day or week on an hour grid with your meetings, time blocks and tasks due at a time, and a red line at the time now. Drag a block or a timed task to another time, or in the week to another day; drag a block's bottom edge to change its length; drag across an empty stretch to set time aside there. One day of a repeating block moves on its own. A panel beside it lists a list's tasks, the overdue ones or the undated ones to drag onto the grid: the task gets a block as long as its length (or an hour), and an undated or overdue one becomes due that day. Dropping on a day's top row makes a task due that day. In the month, drop a task on a day to make it due then, and double-click a day to open it. Meetings stay where Google Calendar has them. Tasks also drop onto Today, Tomorrow or a list in the sidebar, and onto a day in Upcoming.
- **Templates and routines:** the sidebar's Templates section holds outlines of tasks (a task's length is set in its details). Add one to today or tomorrow from its view, or drag it onto the calendar to copy its tasks there, laid out from that time. Give it a repeat rule and a start time to make it a routine, which the server runs by itself.
- **Quick add:** type `Pay rent tomorrow at 9am !2 #proj/home #bills` or `Water the plants every sunday` and the date, time, repeat, priority, project and tag are filled in. What's recognised is highlighted as you type, and chips under the field pick the list and show the date, which you can clear. A lone weekday or time only counts after "on", "by", "due" or "at", or at the end of the line, so "Call Monday Properties" stays a title. The `@fri` and `@09:30` shorthands still work. With the curator on, anything quick add misses is tidied on the server, and the app pulls the result a few seconds after you add it.
- **Reminders** are local notifications, rescheduled on each device after every sync, so they fire with the app closed. A task with a due time is reminded at that time unless you pick otherwise: none, 5 minutes to a day before, or a fixed time. A reminder set relative to the due time moves with it; a task with only a date has no reminder unless you add one.
- **Sync status:** a line under the sidebar (in the bottom toolbar on iPhone) says "Saving…", "Synced just now" or "Offline", so you can see a change reach the server.
- **Time blocks:** set time aside for a task (from its menu or its details) or for a day (the button by the date). A new block starts in the first free gap between your meetings. Click one to change, skip or delete it. A lock means protected time, and a block with a meeting booked over it says which one. Blocks and events are fetched from the server, so they need a connection the first time; the last answer stays up while offline.
- **Google Calendar:** connect it, choose which calendars are read and disconnect in Settings. Clicking an event opens it in Google Calendar.
- **Dictation:** say a task and pause; it's added when you stop talking, and the curator turns "remind me to call Sam at 5 tomorrow" into a dated task with a reminder. Recognition runs on the device when it can. On the Mac a global hotkey (⌃⌥Space by default, changeable in Settings) opens a floating panel over whatever you're doing. On iPhone a Home Screen or Lock Screen widget, a Control Center control or the Action button opens the app listening. Both have a mic button by quick add, and Siri can add one without opening the app: "Add a task in Taskdeck".
- **Plan my day (Mac):** Today, Tomorrow and the calendar have a button that asks AI to lay out the day around your meetings. It proposes time blocks and tasks to move to a later day, laid out on the day, and changes nothing until you apply them. Before then you can rework it: drag a block to a new time, drop it on another block to swap the two, drag its bottom edge to change its length, or drag it to Not Today or Unplanned to take it off the day. Tasks due that day that didn't make the plan wait under Unplanned, ready to drag in. It plans either with the server's Claude API key or with Claude Code on your Mac, using your own sign-in; Claude Code can also read a notes folder you pick in Settings › Planning, read-only, for context such as your goals and daily notes.
- **macOS:** ⌘N for a new task, ⌘R to sync, Esc to close a task, and a menu bar extra. Its title shows what's on now or starting within 15 minutes ("Standup · in 8 min"); it opens with that meeting and a Join button when it has a video link, then quick add, then the week: each day's meetings and time blocks still to come, and its tasks, overdue first.

Build them with [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`):

```sh
cd apple
cp Config/Local.example.xcconfig Config/Local.xcconfig   # your team and bundle id prefix
make install-mac                                         # Release build into /Applications
make install-ios DEVICE="My iPhone"                      # needs a team; see `xcrun devicectl list devices`
```

Without a team the Mac app is signed to run locally and keeps its token in the login keychain. Sign in with your server's address and a `--kind device` token. More in [apple/README.md](apple/README.md).

## The API at a glance

All endpoints except `/healthz` need `Authorization: Bearer <token>`. Errors are [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457) problem details. The full contract is [api/openapi.yaml](api/openapi.yaml).

| | |
| --- | --- |
| `GET/POST /v1/tasks`, `GET/PATCH/DELETE /v1/tasks/{id}` | Tasks and subtasks. Filter by list, status, project, category, tag or due date. |
| `POST /v1/tasks/{id}/complete` · `/reopen` · `/skip` · `/move` | Status changes and placement. The server assigns positions. A repeating task moves to its next due date instead of closing. |
| `GET/POST /v1/tasks/{id}/events` | A task's history, and client events such as `agent_launched`. |
| `/v1/lists`, `/v1/projects`, `/v1/categories`, `/v1/blocks` | The same CRUD shape. A list can be a `template`, and a template with a `recurrence` is a routine. `POST /v1/blocks/{id}/skip` drops one day of a repeating block. |
| `POST /v1/lists/{id}/apply` | Copies a template's open tasks onto a `date`, into the inbox or `list_id`, with time blocks from `start` if given. Returns the new `tasks` and `blocks`. |
| `GET /v1/agenda?from=&to=` | The plan for up to 63 days: each block occurrence, what's due, what's overdue and, with Google Calendar connected, your events and the blocks they clash with. |
| `/v1/calendar` | Google Calendar: `GET` the status, `POST /connect` for the URL to approve, `GET /calendars`, `PUT /read` to pick calendars, `GET /events` (with location, description and guests), `DELETE` to disconnect. |
| `GET/POST /v1/plan` | Planning a day: `GET` says whether the server can (`available`); `POST` with a `date` and optional `guidance` returns Claude's proposal: `blocks` of time, and tasks to `defer`. Writes nothing. 503 without a Claude key, 429 at the daily limit, 502 if Claude fails. |
| `GET /v1/changes?since=<cursor>` | Everything written since the cursor, deletions included. This is how apps stay in sync. |

## Memory

Measured with `docker stats` on the release image (arm64, SQLite page cache capped at 1 MiB):

| State | RAM |
| --- | --- |
| Idle after start (curator off; it adds about 0.2 MiB) | 1.3 MiB |
| After creating 500 tasks | 2.2 MiB |
| After 300 full-list reads and a full sync of those 500 tasks | 2.0 MiB |
| Backups on: idle, then just after an upload to R2 | 1.9 MiB, then 2.2 MiB |
| With MCP: idle | 1.4 MiB |
| With MCP: after 100 creates and 100 full-list reads (600 tasks) over `/mcp` | 2.6 MiB |
| With scheduling: idle | 1.4 MiB |
| With scheduling: after 300 tasks, 100 repeating blocks and 50 month-long agendas | 2.3 MiB |
| With Google Calendar: idle, Google client configured (the block writer waiting) | 1.4–1.7 MiB, the same as without |
| With templates and routines: idle | 1.6 MiB (1.57 MiB before them, within the noise) |
| With templates and routines: after a routine of 10 tasks ran, and 60 reads | 1.6–1.9 MiB |
| With day planning and event details: idle, Claude key set | 1.2–1.4 MiB (1.25–1.28 MiB before them; the process's own memory is the same to 4 KB) |
| With day planning: after a planning call to the Claude API | 1.9 MiB, back to one thread |

The memory stays this low by design. One OS thread runs everything, and one SQLite connection with a small, fixed page cache does all the I/O. There are no sidecars, and backups run inside the process.

## Development

```sh
cargo test --workspace                                  # unit and API tests
cargo clippy --workspace --all-targets -- -D warnings  # lints (pedantic)
cargo fmt --all
cargo run -p taskdeck-server -- openapi > api/openapi.yaml  # after changing the API,
cargo run -p taskdeck-server -- mcp-tools > api/mcp-tools.json  # and then the MCP tools
make -C apple test                                      # TaskdeckKit (Swift)
```

## Roadmap

1. ✅ **Server core:** schema, CRUD, sync feed, tokens, OpenAPI, tests, container.
2. ✅ **CLI, agent skill and deploy:** `taskdeck` for the terminal and for agents, backups to S3-compatible storage, and the Railway deploy.
3. ✅ **TaskdeckKit and the Mac app:** the generated Swift client, the sync engine and local store, and the main window.
4. ✅ **Remote MCP server:** an `/mcp` endpoint, so AI assistants such as Claude can read and edit tasks over the Model Context Protocol. Clients sign in with OAuth, and the server hands the login itself to Google.
5. **Scheduling:** repeating tasks, time blocks, the agenda and Google Calendar (your events in the agenda, blocks written to a Taskdeck calendar, busy when protected and free otherwise) are in the server, the CLI, MCP and the apps. So are templates and routines, task lengths and join links on events, and the Mac app has a day and week calendar with drag and drop. Next: the calendar on iPhone, and a month view.
6. **Launch agent:** hand a task to Claude in its project's Herdr workspace.
7. **Menu bar, settings and reminders** on macOS. The menu bar extra shows what's on now or next with a Join button, and the week's meetings and tasks; Settings and local reminders are in.
8. **iOS app.** A first version shares the Mac app's views and has a dictation widget and control; background refresh is next.

## Security

What the server trusts, what the curator may change, and the known limits are in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
