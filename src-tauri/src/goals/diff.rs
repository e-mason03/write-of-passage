//! Words added and removed between two saves (Phase 4 spec §2.1).

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

/// A rewrite of a huge document could take Myers a long time; past this the
/// diff is less minimal, but `added − removed` still equals the change in length.
const DEADLINE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WordDiff {
    pub added: u32,
    pub removed: u32,
}

impl WordDiff {
    pub fn is_empty(self) -> bool {
        self.added == 0 && self.removed == 0
    }
}

/// Splits both texts with the shared word rule (Phase 1 §8) and diffs the
/// word sequences. A replaced word is one removed and one added.
pub fn word_diff(old: &str, new: &str) -> WordDiff {
    let old: Vec<&str> = old.unicode_words().collect();
    let new: Vec<&str> = new.unicode_words().collect();
    let ops = capture_diff_slices_deadline(
        Algorithm::Myers,
        &old,
        &new,
        Some(Instant::now() + DEADLINE),
    );
    let mut d = WordDiff::default();
    for op in ops {
        match op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete { old_len, .. } => d.removed += old_len as u32,
            DiffOp::Insert { new_len, .. } => d.added += new_len as u32,
            DiffOp::Replace {
                old_len, new_len, ..
            } => {
                d.removed += old_len as u32;
                d.added += new_len as u32;
            }
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(old: &str, new: &str) -> (u32, u32) {
        let d = word_diff(old, new);
        (d.added, d.removed)
    }

    #[test]
    fn typing_at_the_end_adds() {
        assert_eq!(diff("One two", "One two three four"), (2, 0));
        assert_eq!(diff("", "A whole new sentence."), (4, 0));
    }

    #[test]
    fn inserting_in_the_middle_adds() {
        assert_eq!(diff("The cat sat", "The black cat sat"), (1, 0));
    }

    #[test]
    fn deleting_removes() {
        assert_eq!(diff("The black cat sat", "The cat sat"), (0, 1));
        assert_eq!(diff("Gone entirely", ""), (0, 2));
    }

    #[test]
    fn replacing_a_word_is_one_removed_and_one_added() {
        assert_eq!(diff("The cat sat", "The dog sat"), (1, 1));
    }

    #[test]
    fn moving_a_paragraph_counts_as_removed_plus_added() {
        let a = "First paragraph here.\nSecond one follows.\nThird closes.";
        let b = "Second one follows.\nFirst paragraph here.\nThird closes.";
        let (added, removed) = diff(a, b);
        assert_eq!(added, removed);
        assert_eq!(added, 3);
    }

    #[test]
    fn formatting_and_punctuation_only_changes_nothing() {
        assert!(word_diff("Hello, world", "Hello — world!").is_empty());
        assert!(word_diff("same text", "same\n\ntext").is_empty());
    }

    #[test]
    fn net_always_matches_the_change_in_length() {
        let old = "a b c d e f g h i j ".repeat(50);
        let new = "j i h g f e d c b a k ".repeat(40);
        let d = word_diff(&old, &new);
        assert_eq!(i64::from(d.added) - i64::from(d.removed), 440 - 500);
    }
}
