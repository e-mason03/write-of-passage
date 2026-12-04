//! What the library tells later phases about writing.

pub use crate::goals::event::Source;
use std::sync::Arc;

/// A document's text changed through a real write: a save from the editor or
/// a restore in place (`Editor`), or an edit the watcher found (`External`).
/// Goals record the words added and removed here (Phase 4 §2.2).
#[derive(Debug, Clone, Copy)]
pub struct Activity<'a> {
    pub doc_id: &'a str,
    /// The document's project at the time of writing.
    pub project_id: &'a str,
    pub old_text: &'a str,
    pub new_text: &'a str,
    pub source: Source,
}

pub type ActivitySink = Arc<dyn Fn(&Activity) + Send + Sync>;
