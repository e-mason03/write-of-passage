//! Writing goals (Phase 4 spec): activity is recorded in per-device event
//! logs, cached in the index, and evaluated per period.

pub mod batch;
pub mod diff;
pub mod eval;
pub mod event;
pub mod log;
pub mod periods;
pub mod reminder;
pub mod service;
pub mod stats;
