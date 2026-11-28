-- The index is a cache rebuilt from the library files (Phase 1 spec §7.4).
CREATE TABLE nodes (
  id           TEXT PRIMARY KEY,
  kind         TEXT NOT NULL CHECK (kind IN ('project', 'folder', 'document')),
  parent_id    TEXT REFERENCES nodes(id),
  project_id   TEXT NOT NULL,
  name         TEXT NOT NULL,
  rel_path     TEXT NOT NULL UNIQUE,
  sort_index   INTEGER NOT NULL,
  word_count   INTEGER,
  char_count   INTEGER,
  created      TEXT,
  mtime_ns     INTEGER NOT NULL,
  size_bytes   INTEGER NOT NULL,
  content_hash TEXT,
  trashed_at   TEXT
);
CREATE INDEX nodes_parent ON nodes(parent_id, sort_index);

CREATE VIRTUAL TABLE doc_text USING fts5(
  id UNINDEXED, title, body,
  tokenize = 'unicode61 remove_diacritics 2'
);

-- `id` is unindexed in doc_text, so rows are found through their rowid.
CREATE TABLE doc_rowid (
  id        TEXT PRIMARY KEY,
  fts_rowid INTEGER NOT NULL
);

CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
