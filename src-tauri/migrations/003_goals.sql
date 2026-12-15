-- Goals (Phase 4 spec §2.4). A cache rebuilt from the logs in .wop/log/.
CREATE TABLE daily_stats (
  date TEXT NOT NULL,              -- local YYYY-MM-DD
  project_id TEXT NOT NULL,
  doc_id TEXT NOT NULL DEFAULT '', -- '' for manual entries (NULL would defeat the primary key)
  source TEXT NOT NULL,            -- editor | external | manual
  added INTEGER NOT NULL,
  removed INTEGER NOT NULL,
  PRIMARY KEY (date, project_id, doc_id, source)
);
CREATE TABLE publications (
  id TEXT PRIMARY KEY, date TEXT NOT NULL, ts TEXT NOT NULL, project_id TEXT NOT NULL,
  kind TEXT NOT NULL,              -- manual | target
  target_id TEXT, title TEXT, url TEXT,
  draft INTEGER NOT NULL DEFAULT 0 -- counted only with goals.count_drafts
);
CREATE INDEX publications_date ON publications(date);
CREATE TABLE goals (
  id TEXT PRIMARY KEY, definition TEXT,  -- JSON; NULL for a goal deleted before it was seen
  set_ts TEXT NOT NULL, set_device TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE log_cursor (device_id TEXT PRIMARY KEY, byte_offset INTEGER NOT NULL);
-- Manual entries, for the Entries list and for undoing one when it's revoked.
CREATE TABLE manual_entries (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL,  -- words | publication
  ts TEXT NOT NULL, date TEXT NOT NULL, project_id TEXT NOT NULL,
  delta INTEGER, title TEXT, url TEXT, note TEXT NOT NULL DEFAULT ''
);
-- Revoked event ids, so a revoke read before its entry still applies.
CREATE TABLE revoked (event_id TEXT PRIMARY KEY);
