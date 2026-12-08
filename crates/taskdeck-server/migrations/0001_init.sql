-- Taskdeck schema, version 1.
--
-- Conventions:
--   * ids are UUIDv7 text; timestamps are RFC 3339 UTC text with milliseconds,
--     so they compare correctly as strings.
--   * Rows are never removed. Deleting sets `deleted_at`, so sync clients learn
--     about the deletion through GET /v1/changes.
--   * `rev` is the value of the global change counter at the row's last write.
--     Every write transaction bumps the counter once, and a client asks for
--     "everything with rev > my cursor".

CREATE TABLE change_counter (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT INTO change_counter (id, value) VALUES (1, 0);

CREATE TABLE lists (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    position   INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    rev        INTEGER NOT NULL
);
CREATE INDEX lists_rev ON lists (rev);

CREATE TABLE projects (
    id         TEXT PRIMARY KEY,
    slug       TEXT NOT NULL,
    name       TEXT NOT NULL,
    color      TEXT NOT NULL,
    archived   INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    rev        INTEGER NOT NULL
);
CREATE UNIQUE INDEX projects_slug ON projects (slug) WHERE deleted_at IS NULL;
CREATE INDEX projects_rev ON projects (rev);

CREATE TABLE categories (
    id         TEXT PRIMARY KEY,
    slug       TEXT NOT NULL,
    name       TEXT NOT NULL,
    color      TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    rev        INTEGER NOT NULL
);
CREATE UNIQUE INDEX categories_slug ON categories (slug) WHERE deleted_at IS NULL;
CREATE INDEX categories_rev ON categories (rev);

CREATE TABLE tasks (
    id           TEXT PRIMARY KEY,
    list_id      TEXT NOT NULL REFERENCES lists (id),
    parent_id    TEXT REFERENCES tasks (id),
    title        TEXT NOT NULL,
    notes        TEXT NOT NULL DEFAULT '',
    status       TEXT NOT NULL CHECK (status IN ('open', 'done')),
    due_date     TEXT,
    due_time     TEXT CHECK (due_time IS NULL OR due_date IS NOT NULL),
    remind_at    TEXT,
    priority     INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 3),
    category_id  TEXT REFERENCES categories (id),
    project_id   TEXT REFERENCES projects (id),
    tags         TEXT NOT NULL DEFAULT '[]', -- a JSON array of slugs
    position     INTEGER NOT NULL,
    completed_at TEXT,
    created_by   TEXT NOT NULL,
    external_id  TEXT,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    deleted_at   TEXT,
    rev          INTEGER NOT NULL
);
CREATE INDEX tasks_rev ON tasks (rev);
CREATE INDEX tasks_siblings ON tasks (list_id, parent_id, position) WHERE deleted_at IS NULL;
CREATE INDEX tasks_parent ON tasks (parent_id) WHERE parent_id IS NOT NULL;
-- Unique across deleted rows too, so a re-run import never resurrects a task
-- that was deleted after the first import.
CREATE UNIQUE INDEX tasks_external_id ON tasks (external_id) WHERE external_id IS NOT NULL;

CREATE TABLE task_events (
    id      TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks (id),
    kind    TEXT NOT NULL,
    actor   TEXT NOT NULL,
    at      TEXT NOT NULL,
    data    TEXT NOT NULL DEFAULT '{}' -- a JSON object
);
CREATE INDEX task_events_task ON task_events (task_id, at);

CREATE TABLE tokens (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('device', 'agent')),
    hash         TEXT NOT NULL UNIQUE, -- hex SHA-256 of the secret; the secret itself is never stored
    created_at   TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at   TEXT
);
CREATE UNIQUE INDEX tokens_active_name ON tokens (name) WHERE revoked_at IS NULL;
