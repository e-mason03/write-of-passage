//! File and folder names from titles (Phase 1 spec §7.2).

use std::path::Path;

pub const MAX_NAME_BYTES: usize = 200;

/// A safe file or folder name for `name`, or `None` if it can't make one.
pub fn sanitize(name: &str) -> Option<String> {
    if name.chars().all(|c| matches!(c, '.' | '/' | ' ')) {
        return None;
    }
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '/' { '-' } else { c })
        .collect();
    let trimmed = cleaned.trim_start_matches(['.', ' ']);
    let mut end = trimmed.len().min(MAX_NAME_BYTES);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let out = &trimmed[..end];
    (!out.is_empty()).then(|| out.to_string())
}

/// `base + ext` in `dir`, or `base (2) + ext`, `base (3) + ext`, … if that's taken.
pub fn unique_name(dir: &Path, base: &str, ext: &str) -> String {
    unique_name_except(dir, base, ext, None)
}

/// Like `unique_name`, but the entry named `except` counts as free (the item being renamed).
pub fn unique_name_except(dir: &Path, base: &str, ext: &str, except: Option<&str>) -> String {
    let free = |name: &str| Some(name) == except || !dir.join(name).exists();
    let first = format!("{base}{ext}");
    if free(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{base} ({n}){ext}"))
        .find(|name| free(name))
        .expect("some suffix is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_names_made_only_of_dots_slashes_and_spaces() {
        for name in ["", ".", "..", " / ", "./. ", "///"] {
            assert_eq!(sanitize(name), None, "{name:?}");
        }
    }

    #[test]
    fn replaces_slashes_and_removes_control_characters() {
        assert_eq!(sanitize("a/b\u{7}c\n").as_deref(), Some("a-bc"));
    }

    #[test]
    fn removes_leading_dots_and_spaces() {
        assert_eq!(sanitize("  .wop").as_deref(), Some("wop"));
        assert_eq!(sanitize("..hidden").as_deref(), Some("hidden"));
        assert_eq!(sanitize("a.b.").as_deref(), Some("a.b."));
    }

    #[test]
    fn rejects_a_name_left_empty() {
        assert_eq!(sanitize("\u{1}\u{2}"), None);
    }

    #[test]
    fn cuts_to_200_bytes_on_a_character_boundary() {
        let name = "é".repeat(150);
        let out = sanitize(&name).unwrap();
        assert_eq!(out.len(), 200);
        assert!(out.chars().all(|c| c == 'é'));
        let odd = format!("a{}", "é".repeat(150));
        assert_eq!(sanitize(&odd).unwrap().len(), 199);
    }

    #[test]
    fn appends_a_number_when_taken() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_name(dir.path(), "Essay", ".md"), "Essay.md");
        std::fs::write(dir.path().join("Essay.md"), "").unwrap();
        std::fs::write(dir.path().join("Essay (2).md"), "").unwrap();
        assert_eq!(unique_name(dir.path(), "Essay", ".md"), "Essay (3).md");
    }

    #[test]
    fn the_item_being_renamed_doesnt_count_as_taken() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Essay.md"), "").unwrap();
        std::fs::write(dir.path().join("Essay (2).md"), "").unwrap();
        let name = unique_name_except(dir.path(), "Essay", ".md", Some("Essay (2).md"));
        assert_eq!(name, "Essay (2).md");
    }
}
