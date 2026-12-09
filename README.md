# Taskdeck

A self-hosted task system for one person and their coding agents. A tiny Rust server keeps the tasks. Native apps (macOS now, iOS next) let you work with them, and a CLI lets agents read and write them under their own identity. One click hands a task to a Claude agent in [Herdr](https://herdr.dev).

> **Status:** early. The server (milestone 1) is done and deployed with off-site backups; the CLI, the Mac app and the iOS app are in progress. See [the roadmap](#roadmap).

## Why

Most task apps keep tasks in a shape agents can't use well: tags crammed into notes, no record of who changed what, an API built for something else. Taskdeck treats agents as first-class users. They get their own tokens, every change records its author, and the API has a single OpenAPI contract that the apps are generated from. It is also cheap to run: the whole server idles in about **1.3 MiB of RAM**.

## Architecture

```mermaid
flowchart LR
    subgraph Clients
        mac["Taskdeck for macOS<br/>(SwiftUI)"]
        ios["Taskdeck for iOS<br/>(SwiftUI)"]
        cli["taskdeck CLI<br/>(people and agents)"]
    end
    kit["TaskdeckKit<br/>generated client · sync · local store"]
    server["taskdeck-server<br/>Rust · axum · SQLite"]
    spec[("api/openapi.yaml")]

    mac --> kit
    ios --> kit
    kit -- "HTTPS + bearer token" --> server
    cli -- "HTTPS + bearer token" --> server
    server -. generates .-> spec
    spec -. generates .-> kit
```

| Part | Path | What it is |
| --- | --- | --- |
| `taskdeck-core` | [`crates/taskdeck-core`](crates/taskdeck-core) | Domain types and rules with no I/O: validated slugs, dates and colours, sibling ordering, and the API's wire types. |
| `taskdeck-server` | [`crates/taskdeck-server`](crates/taskdeck-server) | The HTTP API over one SQLite file, plus token management and off-site backups. |
| OpenAPI contract | [`api/openapi.yaml`](api/openapi.yaml) | Generated from the server's code. A test fails if it drifts. |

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

### Backups and restore

```sh
taskdeck-server backup now       # snapshot immediately
taskdeck-server backup list      # oldest first
taskdeck-server backup restore   # newest snapshot into TASKDECK_DB; add a key to pick one,
                                 # and --force to replace an existing database (stop the server first)
```

If the database file is missing when `serve` starts and backups are configured, the newest snapshot is restored automatically, so losing a volume costs at most one backup interval of changes.

### Deploying to Railway

1. Create a service from this repository. Railway builds the `Dockerfile`.
2. Add a volume mounted at `/data`.
3. Set the health check path to `/healthz`. Leave App Sleeping off: the server idles at about 1.4 MiB, so sleeping saves almost nothing, and it would pause the backup timer.
4. Set the `TASKDECK_BACKUP_*` variables above.
5. Create tokens over SSH: `railway ssh -- /taskdeck-server token create mac`.

### Tokens

```sh
taskdeck-server token create mac                 # a device token
taskdeck-server token create claude --kind agent # an agent token
taskdeck-server token list
taskdeck-server token revoke mac
```

Each token's name is recorded as the actor on everything it does, so a task's history shows whether you or an agent made a change. Only a SHA-256 hash of each secret is stored.

## The API at a glance

All endpoints except `/healthz` need `Authorization: Bearer <token>`. Errors are [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457) problem details. The full contract is [api/openapi.yaml](api/openapi.yaml).

| | |
| --- | --- |
| `GET/POST /v1/tasks`, `GET/PATCH/DELETE /v1/tasks/{id}` | Tasks and subtasks. Filter by list, status, project, category, tag or due date. |
| `POST /v1/tasks/{id}/complete` · `/reopen` · `/move` | Status changes and placement. The server assigns positions. |
| `GET/POST /v1/tasks/{id}/events` | A task's history, and client events such as `agent_launched`. |
| `/v1/lists`, `/v1/projects`, `/v1/categories` | The same CRUD shape. |
| `GET /v1/changes?since=<cursor>` | Everything written since the cursor, deletions included. This is how apps stay in sync. |

## Memory

Measured with `docker stats` on the release image (arm64, SQLite page cache capped at 1 MiB):

| State | RAM |
| --- | --- |
| Idle after start | 1.3 MiB |
| After creating 500 tasks | 2.2 MiB |
| After 300 full-list reads and a full sync of those 500 tasks | 2.0 MiB |
| Backups on: idle, then just after an upload to R2 | 1.9 MiB, then 2.2 MiB |

The memory stays this low by design. One OS thread runs everything, and one SQLite connection with a small, fixed page cache does all the I/O. There are no sidecars, and backups run inside the process.

## Development

```sh
cargo test --workspace                                  # unit and API tests
cargo clippy --workspace --all-targets -- -D warnings  # lints (pedantic)
cargo fmt --all
cargo run -p taskdeck-server -- openapi > api/openapi.yaml  # after changing the API
```

## Roadmap

1. ✅ **Server core:** schema, CRUD, sync feed, tokens, OpenAPI, tests, container.
2. **CLI and agent skill:** `taskdeck` for the terminal and for agents. ✅ Backups to S3-compatible storage and the Railway deploy are done.
3. **TaskdeckKit and the Mac app:** a generated Swift client, a sync engine with a local store, and the main window.
4. **Launch agent:** hand a task to Claude in its project's Herdr workspace.
5. **Menu bar, settings and reminders** on macOS.
6. **iOS app.**

## License

[MIT](LICENSE)
