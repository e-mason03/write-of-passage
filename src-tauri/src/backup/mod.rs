//! Scheduled library backups (Phase 3 spec §3–§6, §8).

pub mod encrypted;
pub mod files;
pub mod manifest;
pub mod restore;
pub mod rotation;
pub mod run;
pub mod service;
pub mod snapshot;
pub mod state;
pub mod systemd;
pub mod verify;
