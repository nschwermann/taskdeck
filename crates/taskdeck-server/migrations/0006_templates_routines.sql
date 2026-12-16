-- Task length, template lists and routines. Additive only: existing rows are
-- untouched (every list stays an ordinary one).

-- How long a task should take, in minutes: an estimate, and the length of
-- the time block a template lays out for it.
ALTER TABLE tasks ADD COLUMN minutes INTEGER
    CHECK (minutes IS NULL OR minutes BETWEEN 5 AND 1440);

-- The routine (a template list) whose run made the task. A later run deletes
-- the copies still open and overdue.
ALTER TABLE tasks ADD COLUMN routine_id TEXT REFERENCES lists (id);
CREATE INDEX tasks_routine ON tasks (routine_id) WHERE routine_id IS NOT NULL AND deleted_at IS NULL;

-- A template list holds tasks to copy onto a day rather than to do.
ALTER TABLE lists ADD COLUMN template INTEGER NOT NULL DEFAULT 0 CHECK (template IN (0, 1));

-- A template with a repeat rule is a routine. `next_run` is the next day it
-- applies itself, rolled forward like a repeating task's due date, and
-- `last_run` the last day it did, so a changed rule can't run twice in a day.
-- `start_time` is where its time blocks start.
ALTER TABLE lists ADD COLUMN recurrence TEXT CHECK (recurrence IS NULL OR template = 1);
ALTER TABLE lists ADD COLUMN start_time TEXT CHECK (start_time IS NULL OR template = 1);
ALTER TABLE lists ADD COLUMN next_run TEXT CHECK (next_run IS NULL OR recurrence IS NOT NULL);
ALTER TABLE lists ADD COLUMN last_run TEXT;
CREATE INDEX lists_next_run ON lists (next_run) WHERE next_run IS NOT NULL AND deleted_at IS NULL;
