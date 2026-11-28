//! Rebuild budget (Phase 1 spec §7.5): 2,000 documents of about 2,000 words
//! rebuild in under 3 seconds. Run in release mode:
//! `cargo test --release --test storage_budget -- --ignored`

use std::sync::Arc;
use std::time::{Duration, Instant};
use wop_lib::storage::service::Library;

const WORDS: &[&str] = &[
    "the", "walk", "began", "early", "morning", "light", "river", "stone", "quiet", "path",
    "between", "fields", "where", "nothing", "moved", "except", "wind", "café", "naïve", "über",
];

fn document(n: usize) -> String {
    let mut out =
        format!("---\ntitle: Document {n}\nfont: literata\nsize: 18\n---\n\n# Chapter {n}\n\n");
    let mut words = 0;
    let mut i = n;
    while words < 2000 {
        let mut para = Vec::new();
        for _ in 0..60 {
            i = i.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let w = WORDS[(i >> 8) % WORDS.len()];
            para.push(match (i >> 16) % 25 {
                0 => format!("**{w}**"),
                1 => format!("*{w}*"),
                2 => format!("[{w}](https://example.com/{w})"),
                3 => format!("[{w}]{{.size-lg}}"),
                _ => w.to_string(),
            });
        }
        words += para.len();
        out.push_str(&para.join(" "));
        out.push_str(".[^1]\n\n");
    }
    out.push_str("[^1]: A note.\n");
    out
}

#[test]
#[ignore]
fn rebuild_of_2000_documents_takes_under_3_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    wop_lib::library::create(root).unwrap();
    for p in 0..20 {
        let project = root.join(format!("Project {p}"));
        std::fs::create_dir(&project).unwrap();
        for d in 0..100 {
            std::fs::write(project.join(format!("Doc {d}.md")), document(p * 100 + d)).unwrap();
        }
    }
    let lib = Library::open(root, "device", Arc::new(|_| {})).unwrap();
    // The first scan also writes an id into every file.
    lib.refresh().unwrap();

    let start = Instant::now();
    let rebuilt = lib.rebuild().unwrap();
    let elapsed = start.elapsed();
    eprintln!("rebuilt {} documents in {elapsed:?}", rebuilt.documents);
    assert_eq!(rebuilt.documents, 2000);
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
}
