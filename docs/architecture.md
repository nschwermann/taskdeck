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
- as `actor` on every entry in `task_events`, which logs created, updated (with the changed fields), moved, completed, reopened, deleted, and client-reported events such as `agent_launched`.

The curator's edits are recorded under the actor `curator`. When it rewrites a title, its `updated` event also keeps the old one as `title_was`.

## Memory budget

The server is meant to run on a metered host where RAM is the main cost, so these choices are deliberate:

| Choice | Why |
| --- | --- |
| A `current_thread` Tokio runtime | One OS thread. Each extra worker would cost a stack and allocator arenas. |
| Synchronous SQLite calls in handlers | A query on one person's data takes microseconds, and a blocking pool would add threads. |
| A 1 MiB SQLite page cache, no mmap | Caps the biggest consumer of memory. |
| A static musl binary on `busybox` | No runtime libraries or daemons; a 5.4 MB image. Busybox adds only `sh`, which hosts such as `railway ssh` need to run admin commands. |
| Backups in-process | A sidecar such as Litestream would roughly double resident memory. |
| Hand-written SigV4 over `ureq` + `rustls`/`ring` | An AWS SDK would pull in a second async stack. The client is built only when a backup runs. |
| The curator over the same `ureq` client | One queue and one task on the existing runtime. A request borrows a blocking thread only while it is in flight, so an idle curator costs almost nothing. The time zone database is compiled in (about 400 KB of binary, not RAM), since the image has no `/usr/share/zoneinfo`. |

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

- **Which tasks:** `POST /v1/tasks` from a `device` token, without an `external_id`, queues the new task's id after the create commits. Agents and imports send structured tasks, so they are skipped. The queue holds 64 ids. If it is full, the task stays as typed.
- **The request:** one Claude Messages API call per task ([`claude.rs`](../crates/taskdeck-server/src/curator/claude.rs)). It sends the task, the date and time it was added in `TASKDECK_TIME_ZONE`, and the existing lists, projects, categories and tags. The reply is constrained by structured outputs to a fixed JSON schema in which every field is nullable. Effort is `low`, since this is extraction, not reasoning. The system prompt and schema never change, so they can be cached.
- **Nothing is trusted:** [`plan`](../crates/taskdeck-server/src/curator/mod.rs) keeps only valid values that fill something empty. A date or time goes in only if the task has none, a priority only if it is 0, a project or category only if it already exists, a tag only if it is in use or the person typed it as a `#hashtag`, and notes are appended, never replaced. Claude gives a reminder as a local date and time; the server works out the instant in `TASKDECK_TIME_ZONE` (with no time, the due time if the reminder is on the due date, else 09:00) and keeps it only if it is still ahead and the task had none. A task moves to another list only if it landed in the default (first) list and isn't a subtask, so a task added to a particular list stays where it was put. The move is recorded as its own `moved` event.
- **Races:** the change is applied in one write transaction, and only if the task's `rev` is unchanged and it is still open. Edits made while Claude was answering win.
- **Clients** see the change through `/v1/changes` like any other edit. TaskdeckKit pulls twice in the 12 seconds after an add, so the tidied task appears almost at once.

Tests cover `plan`'s rules, the reply parsing, and the whole path through the router with a scripted model in place of Claude.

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
