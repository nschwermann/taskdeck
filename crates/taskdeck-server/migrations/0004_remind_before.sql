-- Reminders relative to the due time. Additive only: existing rows keep their
-- fixed reminders.

-- Minutes before the due time that the reminder goes off; `remind_at` is kept
-- in step with it. Only a task with a due time can have one.
ALTER TABLE tasks ADD COLUMN remind_before INTEGER
    CHECK (remind_before IS NULL OR (remind_before BETWEEN 0 AND 40320 AND due_time IS NOT NULL));
