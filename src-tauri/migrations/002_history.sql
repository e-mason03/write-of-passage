-- Version history index (Phase 3 spec §2.1). Rebuilt from .wop/history/.
CREATE TABLE history (
  doc_id     TEXT NOT NULL,
  taken_at   TEXT NOT NULL,
  reason     TEXT NOT NULL,
  name       TEXT,
  word_count INTEGER NOT NULL,
  size_bytes INTEGER NOT NULL,
  PRIMARY KEY (doc_id, taken_at)
);
