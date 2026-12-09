-- Google Calendar: one connected account, and the events time blocks are
-- written to. Additive only: existing rows are untouched.

-- The connected account, if any. One row at most (id is always 1). The refresh
-- token is useless without the OAuth client secret, which lives only in the
-- server's environment.
CREATE TABLE google_calendar (
    id                   INTEGER PRIMARY KEY CHECK (id = 1),
    email                TEXT NOT NULL,
    refresh_token        TEXT NOT NULL,
    taskdeck_calendar_id TEXT NOT NULL,
    read_calendar_ids    TEXT NOT NULL DEFAULT '[]', -- a JSON array of calendar ids
    connected_at         TEXT NOT NULL,
    last_sync_at         TEXT,
    last_error           TEXT
);

-- The Google event a block is written as, and a hash of what was written, so
-- an unchanged block costs no call. Writing these never bumps `rev`.
ALTER TABLE blocks ADD COLUMN gcal_event_id TEXT;
ALTER TABLE blocks ADD COLUMN gcal_hash TEXT;
