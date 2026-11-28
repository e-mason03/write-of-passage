//! Golden files in tests/fixtures/markdown: each `input.md` serializes to
//! `expected.md` (P3: expected files are already canonical; P4: raw text is kept).
//! Set UPDATE_GOLDEN=1 to write missing or changed expected files.

use std::fs;
use std::path::PathBuf;
use wop_lib::storage::ast::Block;
use wop_lib::storage::parse::parse;
use wop_lib::storage::serialize::serialize;

fn cases() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/markdown");
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

#[test]
fn golden_files() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let dirs = cases();
    assert!(
        dirs.len() >= 40,
        "the spec asks for at least 40 golden pairs"
    );
    let mut failures = Vec::new();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let input = fs::read_to_string(dir.join("input.md")).unwrap();
        let doc = parse(&input);
        let output = serialize(&doc);

        for block in &doc.blocks {
            if let Block::Raw { text } = block {
                assert!(
                    output.contains(text.as_str()),
                    "{name}: raw text lost: {text:?}"
                );
            }
        }

        let expected_path = dir.join("expected.md");
        if update {
            fs::write(&expected_path, &output).unwrap();
        }
        let expected = fs::read_to_string(&expected_path).unwrap_or_default();
        if output != expected {
            failures.push(format!("{name}: output differs from expected.md\n{output}"));
            continue;
        }
        if serialize(&parse(&expected)) != expected {
            failures.push(format!("{name}: expected.md isn't canonical (P3)"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
