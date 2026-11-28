//! The document model shared with the editor (Phase 1 spec §3).
//!
//! `src/storage/ast.ts` is generated from these types by the `bindings` test.

use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
pub struct Document {
    pub meta: Meta,
    pub blocks: Vec<Block>,
    pub footnotes: Vec<Footnote>,
}

/// A document without its front matter, as the editor loads and saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
pub struct DocBody {
    pub blocks: Vec<Block>,
    pub footnotes: Vec<Footnote>,
}

/// Front matter. Values that don't fit a known key's type are kept in `extra`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
pub struct Meta {
    pub id: Option<String>,
    pub title: Option<String>,
    pub font: Option<String>,
    pub size: Option<u32>,
    pub created: Option<String>,
    pub last_device: Option<String>,
    pub extra: Vec<ExtraKey>,
}

/// A front matter entry kept as its YAML source (`key: value`, possibly several lines).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct ExtraKey {
    pub key: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Paragraph(Paragraph),
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    BlockQuote {
        blocks: Vec<Paragraph>,
        attribution: Option<Vec<Inline>>,
    },
    List(List),
    Raw {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
pub struct Paragraph {
    pub inlines: Vec<Inline>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct List {
    pub ordered: bool,
    /// 1 for bulleted lists.
    pub start: u32,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct ListItem {
    pub inlines: Vec<Inline>,
    pub sublist: Option<List>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inline {
    Text { text: String, marks: Marks },
    HardBreak,
    FootnoteRef { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub size: Size,
    pub link: Option<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    #[default]
    Normal,
    Large,
    XLarge,
}

impl Size {
    /// The class in `[text]{.size-…}`; `None` for normal.
    pub fn class(self) -> Option<&'static str> {
        match self {
            Size::Small => Some("size-sm"),
            Size::Normal => None,
            Size::Large => Some("size-lg"),
            Size::XLarge => Some("size-xl"),
        }
    }

    pub fn from_class(class: &str) -> Option<Size> {
        match class {
            "size-sm" => Some(Size::Small),
            "size-lg" => Some(Size::Large),
            "size-xl" => Some(Size::XLarge),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Link {
    pub href: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Footnote {
    pub id: String,
    pub inlines: Vec<Inline>,
}

impl Inline {
    pub fn text(text: impl Into<String>, marks: Marks) -> Self {
        Inline::Text {
            text: text.into(),
            marks,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self::text(text, Marks::default())
    }
}

impl Marks {
    pub fn bold() -> Self {
        Marks {
            bold: true,
            ..Default::default()
        }
    }

    pub fn italic() -> Self {
        Marks {
            italic: true,
            ..Default::default()
        }
    }

    pub fn link(href: impl Into<String>) -> Self {
        Marks {
            link: Some(Link { href: href.into() }),
            ..Default::default()
        }
    }

    pub fn sized(size: Size) -> Self {
        Marks {
            size,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod bindings {
    use super::*;
    use std::path::Path;

    const TS_PATH: &str = "../src/storage/ast.ts";

    fn generate() -> String {
        let cfg = ts_rs::Config::new().with_large_int("number");
        let decls = [
            Document::decl(&cfg),
            DocBody::decl(&cfg),
            Meta::decl(&cfg),
            ExtraKey::decl(&cfg),
            Block::decl(&cfg),
            Paragraph::decl(&cfg),
            List::decl(&cfg),
            ListItem::decl(&cfg),
            Inline::decl(&cfg),
            Marks::decl(&cfg),
            Size::decl(&cfg),
            Link::decl(&cfg),
            Footnote::decl(&cfg),
        ];
        let mut out = String::from(
            "// Generated from src-tauri/src/storage/ast.rs by `UPDATE_BINDINGS=1 cargo test bindings`. Don't edit.\n\n",
        );
        for decl in decls {
            out.push_str("export ");
            out.push_str(&decl);
            out.push_str("\n\n");
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }

    /// Fails when `ast.ts` is out of date. Set `UPDATE_BINDINGS=1` to rewrite it.
    #[test]
    fn typescript_bindings_are_up_to_date() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(TS_PATH);
        let expected = generate();
        if std::env::var_os("UPDATE_BINDINGS").is_some() {
            std::fs::write(&path, &expected).unwrap();
        }
        let actual = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            actual == expected,
            "src/storage/ast.ts is stale; run `UPDATE_BINDINGS=1 cargo test bindings`"
        );
    }
}
