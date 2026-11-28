//! Opening a library, loading each document and closing it without edits leaves
//! every file byte-identical, even non-canonical ones (Phase 1 spec §5.3, §11).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use wop_lib::storage::scan::hash;
use wop_lib::storage::service::Library;

const FIXTURE_ID: &str = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";

#[test]
fn unedited_documents_are_never_rewritten() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/markdown");
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    wop_lib::library::create(root).unwrap();
    fs::create_dir(root.join("Golden")).unwrap();

    let mut originals = Vec::new();
    for entry in fs::read_dir(&fixtures).unwrap().flatten() {
        // The fixtures share one id; give each copy its own so the scan has no
        // reason to touch any of them.
        let input = fs::read_to_string(entry.path().join("input.md"))
            .unwrap()
            .replace(FIXTURE_ID, &uuid::Uuid::new_v4().to_string())
            .into_bytes();
        let name = format!("{}.md", entry.file_name().to_string_lossy());
        fs::write(root.join("Golden").join(&name), &input).unwrap();
        originals.push((name, hash(&input)));
    }
    assert!(originals.len() >= 40);

    let lib = Library::open(root, "device", Arc::new(|_| {})).unwrap();
    lib.refresh().unwrap();
    let docs = lib.tree().unwrap()[0].children.clone();
    assert_eq!(docs.len(), originals.len());
    for doc in docs {
        let loaded = lib.doc_load(&doc.id).unwrap();
        let saved = lib
            .doc_save(&doc.id, loaded.meta, loaded.ast, &loaded.hash, false)
            .unwrap();
        assert!(!saved.written);
    }
    // A second scan, as after a restart, must not write either.
    lib.refresh().unwrap();
    for (name, before) in originals {
        let after = hash(&fs::read(root.join("Golden").join(&name)).unwrap());
        assert_eq!(after, before, "{name} changed");
    }
}
