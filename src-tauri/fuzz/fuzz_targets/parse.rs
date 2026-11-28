//! `parse` must never panic, and P1 must hold for whatever it produces
//! (Phase 1 spec §10). Run with `cargo +nightly fuzz run parse` from src-tauri.
#![no_main]

use libfuzzer_sys::fuzz_target;
use wop_lib::storage::parse::parse;
use wop_lib::storage::serialize::serialize;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let once = serialize(&parse(&text));
    assert_eq!(serialize(&parse(&once)), once);
});
