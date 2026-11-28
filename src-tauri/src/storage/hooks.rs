//! Hooks later phases fill in.

/// Runs after every real write of a document, and after an outside edit the
/// watcher picks up. Phase 4 records words added and removed here.
pub fn on_document_saved(_old_text: &str, _new_text: &str) {}
