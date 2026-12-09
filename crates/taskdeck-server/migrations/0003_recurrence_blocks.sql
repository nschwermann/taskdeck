-- Repeating tasks and time blocks. Additive only: existing rows are untouched.

-- A repeat rule in its canonical text, such as `every week on mon,wed`. Only a
-- top-level task with a due date can repeat; completing it moves the due date.
ALTER TABLE tasks ADD COLUMN recurrence TEXT
    CHECK (recurrence IS NULL OR (due_date IS NOT NULL AND parent_id IS NULL));

-- Time set aside to work, in local wall-clock time like a due time. A block
-- may belong to a task or stand alone with a title, and may repeat; a
-- repeating block's end lives in its rule (`… until YYYY-MM-DD`).
CREATE TABLE blocks (
    id         TEXT PRIMARY KEY,
    task_id    TEXT REFERENCES tasks (id),
    title      TEXT NOT NULL DEFAULT '',
    date       TEXT NOT NULL,
    start      TEXT NOT NULL,
    minutes    INTEGER NOT NULL CHECK (minutes BETWEEN 5 AND 1440),
    protected  INTEGER CHECK (protected IS NULL OR protected IN (0, 1)),
    recurrence TEXT,
    exceptions TEXT NOT NULL DEFAULT '[]', -- a JSON array of skipped dates
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    rev        INTEGER NOT NULL,
    CHECK (task_id IS NOT NULL OR title <> '')
);
CREATE INDEX blocks_rev ON blocks (rev);
CREATE INDEX blocks_task ON blocks (task_id) WHERE deleted_at IS NULL;
CREATE INDEX blocks_date ON blocks (date) WHERE deleted_at IS NULL;
