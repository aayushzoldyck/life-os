
-- When each task was completed: UTC, same format as created_at.
-- NULL while the task is pending (and again after `task undo`).
--
-- Manual reverse (back up lifeos.db first):
--   ALTER TABLE tasks DROP COLUMN completed_at; PRAGMA user_version = 3;

ALTER TABLE tasks ADD COLUMN completed_at TEXT;

-- Backfill for tasks completed before this column existed.
--
-- Until now, completing a task was the only change LifeOS ever made to an
-- existing task, and it set updated_at at that moment (completing again left
-- it unchanged). So for completed tasks, updated_at is the best available
-- record of when they were completed. It is exact unless the database was
-- edited by other means, but it is inferred rather than separately recorded.
-- Pending tasks keep completed_at = NULL.
UPDATE tasks
SET completed_at = updated_at
WHERE completed = 1;
