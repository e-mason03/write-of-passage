//! Round-trip properties P1, P2 and P4 (Phase 1 spec §5.3) and the link safety rule.
//! Set PROPTEST_CASES to change the number of cases (default 10,000).

use proptest::prelude::*;
use wop_lib::storage::ast::*;
use wop_lib::storage::href;
use wop_lib::storage::parse::parse;
use wop_lib::storage::serialize::{canonical, normalize, serialize, serialize_report};

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000)
}

const HREFS: &[&str] = &[
    "https://example.com",
    "https://example.com/a b",
    "https://example.com/(a)",
    "https://example.com/a)",
    "https://x.com/?q=1&r=2#frag",
    "http://例え.jp/パス",
    "https://x.com/%E2%9C%93",
    "https://x.com/a\\b",
    "https://x.com/<a>",
    "https://x.com/*a*_b_",
    "mailto:me@example.com",
    "mailto:a&b@example.com",
];

const FOOTNOTE_IDS: &[&str] = &["a", "b", "c"];

const RAW: &[&str] = &[
    "```\ncode *x*\n\n```",
    "~~~\nfenced\n~~~",
    "<div>\nhi\n</div>",
    "![img](https://x.com/a.png)",
    "[rel](../notes.md)",
    "#### Deep",
    "Setext\n===",
    "[ref]: https://x.com",
    "one\ntwo",
    "> > nested",
    "| a | b |\n|---|---|",
    "***",
];

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "[a-zA-Z]{1,8}",
        2 => "[0-9]{1,4}",
        2 => prop::sample::select(vec![
            "*", "_", "**", "[", "]", "<", ">", "&", "&copy;", "\\", "`", "#", "-", "+", "=", "|",
            "~", "!", "(", ")", "{", "}", "{.size-lg}", "]{.size-sm}", ".", ",", ":", "—", "— ", "“", "”",
            "’", "'", "\"", "1.", "2)", "[^1]", "https://x.com", "@", "^",
        ])
        .prop_map(String::from),
        1 => prop::sample::select(vec!["é", "中文", "😀", "ß", "ﬁ", "\u{a0}", "\t"]).prop_map(String::from),
    ]
}

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec((word(), prop::bool::weighted(0.7)), 1..6).prop_map(|parts| {
        parts
            .into_iter()
            .map(|(w, space)| if space { format!("{w} ") } else { w })
            .collect()
    })
}

fn marks() -> impl Strategy<Value = Marks> {
    (
        prop::bool::weighted(0.25),
        prop::bool::weighted(0.25),
        prop::sample::select(vec![
            Size::Normal,
            Size::Normal,
            Size::Normal,
            Size::Small,
            Size::Large,
            Size::XLarge,
        ]),
        prop::option::weighted(0.2, prop::sample::select(HREFS)),
    )
        .prop_map(|(bold, italic, size, link)| Marks {
            bold,
            italic,
            size,
            link: link.map(|h| Link {
                href: h.to_string(),
            }),
        })
}

fn inline() -> impl Strategy<Value = Inline> {
    prop_oneof![
        8 => (text(), marks()).prop_map(|(text, marks)| Inline::Text { text, marks }),
        // A link whose text is its own URL, written as an autolink.
        1 => prop::sample::select(HREFS).prop_map(|h| {
            let text = h.strip_prefix("mailto:").unwrap_or(h).to_string();
            Inline::text(text, Marks::link(h))
        }),
        1 => Just(Inline::HardBreak),
        1 => prop::sample::select(FOOTNOTE_IDS).prop_map(|id| Inline::FootnoteRef { id: id.into() }),
    ]
}

fn inlines() -> impl Strategy<Value = Vec<Inline>> {
    prop::collection::vec(inline(), 0..7)
}

fn list(depth: u32) -> BoxedStrategy<List> {
    let item = if depth >= 4 {
        inlines()
            .prop_map(|inlines| ListItem {
                inlines,
                sublist: None,
            })
            .boxed()
    } else {
        (inlines(), prop::option::weighted(0.3, list(depth + 1)))
            .prop_map(|(inlines, sublist)| ListItem { inlines, sublist })
            .boxed()
    };
    (
        any::<bool>(),
        prop_oneof![0u32..12, Just(999_999_998u32)],
        prop::collection::vec(item, 1..4),
    )
        .prop_map(|(ordered, start, items)| List {
            ordered,
            start: if ordered { start } else { 1 },
            items,
        })
        .boxed()
}

fn block() -> impl Strategy<Value = Block> {
    prop_oneof![
        5 => inlines().prop_map(|inlines| Block::Paragraph(Paragraph { inlines })),
        1 => (1u8..=3, inlines()).prop_map(|(level, inlines)| Block::Heading { level, inlines }),
        1 => (
            prop::collection::vec(inlines().prop_map(|inlines| Paragraph { inlines }), 0..3),
            prop::option::of(inlines()),
        )
            .prop_map(|(blocks, attribution)| Block::BlockQuote { blocks, attribution }),
        2 => list(1).prop_map(Block::List),
        1 => prop::sample::select(RAW).prop_map(|t| Block::Raw { text: t.to_string() }),
    ]
}

fn document() -> impl Strategy<Value = Document> {
    (
        prop::collection::vec(block(), 0..6),
        prop::collection::vec((prop::sample::select(FOOTNOTE_IDS), inlines()), 0..3),
        prop::option::of("[a-zA-Z0-9 :#\"'-]{0,20}"),
    )
        .prop_map(|(blocks, notes, title)| Document {
            meta: Meta {
                id: Some("7c1e9a52-0000-4000-8000-000000000000".into()),
                title,
                ..Default::default()
            },
            blocks,
            footnotes: notes
                .into_iter()
                .map(|(id, inlines)| Footnote {
                    id: id.into(),
                    inlines,
                })
                .collect(),
        })
}

/// Plain text, for checking that words survive when emphasis had to be simplified.
fn words(doc: &Document) -> String {
    fn push(inlines: &[Inline], out: &mut String) {
        for x in inlines {
            match x {
                Inline::Text { text, .. } => out.push_str(text),
                Inline::HardBreak => out.push('\n'),
                Inline::FootnoteRef { id } => out.push_str(&format!("[{id}]")),
            }
        }
        out.push('\n');
    }
    fn list(l: &List, out: &mut String) {
        for i in &l.items {
            push(&i.inlines, out);
            if let Some(s) = &i.sublist {
                list(s, out);
            }
        }
    }
    let mut out = String::new();
    for b in &doc.blocks {
        match b {
            Block::Paragraph(p) => push(&p.inlines, &mut out),
            Block::Heading { inlines, .. } => push(inlines, &mut out),
            Block::BlockQuote {
                blocks,
                attribution,
            } => {
                blocks.iter().for_each(|p| push(&p.inlines, &mut out));
                if let Some(a) = attribution {
                    push(a, &mut out);
                }
            }
            Block::List(l) => list(l, &mut out),
            Block::Raw { text } => out.push_str(text),
        }
    }
    for f in &doc.footnotes {
        push(&f.inlines, &mut out);
    }
    out
}

fn links(doc: &Document) -> Vec<String> {
    fn of(inlines: &[Inline], out: &mut Vec<String>) {
        for x in inlines {
            if let Inline::Text {
                marks: Marks { link: Some(l), .. },
                ..
            } = x
            {
                out.push(l.href.clone());
            }
        }
    }
    fn list(l: &List, out: &mut Vec<String>) {
        for i in &l.items {
            of(&i.inlines, out);
            if let Some(s) = &i.sublist {
                list(s, out);
            }
        }
    }
    let mut out = Vec::new();
    for b in &doc.blocks {
        match b {
            Block::Paragraph(p) => of(&p.inlines, &mut out),
            Block::Heading { inlines, .. } => of(inlines, &mut out),
            Block::BlockQuote {
                blocks,
                attribution,
            } => {
                blocks.iter().for_each(|p| of(&p.inlines, &mut out));
                if let Some(a) = attribution {
                    of(a, &mut out);
                }
            }
            Block::List(l) => list(l, &mut out),
            Block::Raw { .. } => {}
        }
    }
    for f in &doc.footnotes {
        of(&f.inlines, &mut out);
    }
    out
}

fn markdownish() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            4 => "[a-z ]{1,6}",
            3 => prop::sample::select(vec![
                "\n", "\n\n", "*", "**", "_", "[", "]", "(", ")", "<", ">", "!", "#", "# ", "> ", "- ",
                "1. ", "   ", "\\", "\\\n", "  \n", "&", "&#x2014;", "— ", "`", "{.size-lg}", "]{.size-xl}",
                "[^1]", "[^1]: ", "https://x.com", "javascript:", "JaVaScRiPt:", "&#106;", "mailto:a@b.c",
                "---\n", "---", "\t", "|", "~~~", "    ", "- [ ] ", "@", "\u{feff}", "\0",
            ])
            .prop_map(String::from),
        ],
        0..40,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

    #[test]
    fn p1_serializing_is_stable(doc in document()) {
        let once = serialize(&doc);
        let twice = serialize(&parse(&once));
        prop_assert_eq!(twice, once);
    }

    #[test]
    fn p2_parsing_the_output_gives_the_document_back(doc in document()) {
        let (md, simplified) = serialize_report(&doc);
        let back = canonical(&parse(&md));
        let want = canonical(&doc);
        if simplified {
            prop_assert_eq!(words(&back), words(&want), "{}", md);
        } else {
            prop_assert_eq!(back, want, "{}", md);
        }
    }

    #[test]
    fn normalizing_is_idempotent(doc in document()) {
        let once = normalize(&doc);
        prop_assert_eq!(normalize(&once), once);
    }

    #[test]
    fn p4_raw_text_is_kept(doc in document()) {
        let md = serialize(&doc);
        for b in normalize(&doc).blocks {
            if let Block::Raw { text } = b {
                prop_assert!(md.contains(&text), "{:?} not in {:?}", text, md);
            }
        }
    }

    #[test]
    fn any_input_parses_stably_and_safely(src in markdownish()) {
        let doc = parse(&src);
        for h in links(&doc) {
            prop_assert!(href::is_valid(&h));
            let scheme = h.split(':').next().unwrap().to_ascii_lowercase();
            prop_assert!(["http", "https", "mailto"].contains(&scheme.as_str()), "{}", h);
        }
        let once = serialize(&doc);
        prop_assert_eq!(serialize(&parse(&once)), once);
    }
}

/// Found by the weekly fuzz job: a BOM that isn't first in the file.
#[test]
fn a_byte_order_mark_after_the_start_stays_stable() {
    for src in [
        "\n\u{feff}",
        "\n\n\u{feff}a",
        "\u{feff}\n\u{feff}",
        "  \u{feff}",
    ] {
        let once = serialize(&parse(src));
        assert_eq!(serialize(&parse(&once)), once, "{src:?}");
    }
}

/// Found by the weekly fuzz job: CommonMark reads NUL as U+FFFD.
#[test]
fn a_nul_byte_stays_stable() {
    for src in ["\u{b}\0\r\u{b}", "\0", "a\0b", "    \0", "<div>\0</div>"] {
        let once = serialize(&parse(src));
        assert_eq!(serialize(&parse(&once)), once, "{src:?}");
    }
}

/// Found by the weekly property run: a separator came and went.
#[test]
fn a_raw_footnote_definition_before_a_reference_stays_stable() {
    let src = "[^1]: a[^1]\\\n   [^1]: >\n[^1]";
    let once = serialize(&parse(src));
    assert_eq!(parse(&once).footnotes.len(), 1, "{once:?}");
    assert_eq!(serialize(&parse(&once)), once, "{src:?}");
}

/// Found alongside it: a separator was added again on every pass.
#[test]
fn a_raw_duplicate_definition_gets_one_separator() {
    let src = "[^1]: #\n[^1]: a[^1]\n\na";
    let once = serialize(&parse(src));
    assert_eq!(once.matches("<!-- -->").count(), 1, "{once:?}");
    assert_eq!(serialize(&parse(&once)), once, "{src:?}");
}
