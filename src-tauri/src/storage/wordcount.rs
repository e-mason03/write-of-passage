//! Word and character counts (Phase 1 spec §8). Mirrored in `src/storage/wordcount.ts`.

use super::ast::{Block, Document, Inline, List};
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Counts {
    pub words: u32,
    pub chars: u32,
}

impl std::ops::AddAssign for Counts {
    fn add_assign(&mut self, other: Counts) {
        self.words += other.words;
        self.chars += other.chars;
    }
}

pub fn count_text(text: &str) -> Counts {
    Counts {
        words: text.unicode_words().count() as u32,
        chars: text
            .graphemes(true)
            .filter(|g| *g != "\n" && *g != "\r\n" && *g != "\r")
            .count() as u32,
    }
}

/// Counts inline content. A link whose text is its own URL counts as one word.
pub fn count_inlines(inlines: &[Inline]) -> Counts {
    let mut total = Counts::default();
    let mut chunk = String::new();
    let mut i = 0;
    while i < inlines.len() {
        match &inlines[i] {
            Inline::Text { marks, .. } if marks.link.is_some() => {
                let href = &marks.link.as_ref().unwrap().href;
                let j = i + inlines[i..]
                    .iter()
                    .take_while(|x| matches!(x, Inline::Text { marks: m, .. } if m.link.as_ref().map(|l| &l.href) == Some(href)))
                    .count();
                let text: String = inlines[i..j].iter().map(text_of).collect();
                if is_own_url(href, &text) {
                    total += count_text(&chunk);
                    chunk.clear();
                    total += Counts {
                        words: 1,
                        chars: count_text(&text).chars,
                    };
                } else {
                    chunk.push_str(&text);
                }
                i = j;
            }
            x => {
                chunk.push_str(text_of(x));
                i += 1;
            }
        }
    }
    total += count_text(&chunk);
    total
}

fn is_own_url(href: &str, text: &str) -> bool {
    text == href || href.strip_prefix("mailto:") == Some(text)
}

/// Hard breaks and footnote references separate words but add no characters.
fn text_of(x: &Inline) -> &str {
    match x {
        Inline::Text { text, .. } => text,
        Inline::HardBreak | Inline::FootnoteRef { .. } => "\n",
    }
}

pub fn count_document(doc: &Document) -> Counts {
    let mut total = Counts::default();
    each_piece(doc, &mut |piece| {
        total += match piece {
            Piece::Inlines(inlines) => count_inlines(inlines),
            Piece::Raw(text) => count_text(text),
        }
    });
    total
}

/// Plain text of the whole document, one block per line, for search and stats.
pub fn plain_text(doc: &Document) -> String {
    let mut lines: Vec<String> = Vec::new();
    each_piece(doc, &mut |piece| {
        lines.push(match piece {
            Piece::Inlines(inlines) => inlines.iter().map(text_of).collect(),
            Piece::Raw(text) => text.to_string(),
        })
    });
    lines.join("\n")
}

enum Piece<'a> {
    Inlines(&'a [Inline]),
    Raw(&'a str),
}

fn each_piece<'a>(doc: &'a Document, f: &mut dyn FnMut(Piece<'a>)) {
    fn list<'a>(l: &'a List, f: &mut dyn FnMut(Piece<'a>)) {
        for item in &l.items {
            f(Piece::Inlines(&item.inlines));
            if let Some(s) = &item.sublist {
                list(s, f);
            }
        }
    }
    for block in &doc.blocks {
        match block {
            Block::Paragraph(p) => f(Piece::Inlines(&p.inlines)),
            Block::Heading { inlines, .. } => f(Piece::Inlines(inlines)),
            Block::BlockQuote {
                blocks,
                attribution,
            } => {
                for p in blocks {
                    f(Piece::Inlines(&p.inlines));
                }
                if let Some(a) = attribution {
                    f(Piece::Inlines(a));
                }
            }
            Block::List(l) => list(l, f),
            Block::Raw { text } => f(Piece::Raw(text)),
        }
    }
    for note in &doc.footnotes {
        f(Piece::Inlines(&note.inlines));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ast::{Footnote, Meta};
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Fixture {
        name: String,
        text: Option<String>,
        blocks: Option<Vec<Block>>,
        #[serde(default)]
        footnotes: Vec<Footnote>,
        words: u32,
        chars: u32,
    }

    #[test]
    fn matches_the_shared_fixtures() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/fixtures/wordcount.json"
        );
        let fixtures: Vec<Fixture> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(fixtures.len() >= 20);
        for f in fixtures {
            let got = match (f.text, f.blocks) {
                (Some(text), None) => count_text(&text),
                (None, Some(blocks)) => count_document(&Document {
                    meta: Meta::default(),
                    blocks,
                    footnotes: f.footnotes,
                }),
                _ => panic!("{}: give `text` or `blocks`", f.name),
            };
            assert_eq!(
                got,
                Counts {
                    words: f.words,
                    chars: f.chars
                },
                "{}",
                f.name
            );
        }
    }

    #[test]
    fn plain_text_has_one_line_per_block() {
        let doc = crate::storage::parse::parse("# T\n\nA **b**[^1]\\\nc\n\n[^1]: N\n");
        assert_eq!(plain_text(&doc), "T\nA b\n\nc\nN");
    }
}
