//! AST → canonical Markdown (Phase 1 spec §5.2).

use super::ast::{Block, Document, Footnote, Inline, List, ListItem, Marks, Paragraph, Size};
use super::parse::{MAX_LIST_START, is_blank, parse_body, push_text};
use super::{frontmatter, href};
use std::collections::{HashMap, HashSet};

pub fn serialize(doc: &Document) -> String {
    serialize_report(doc).0
}

/// Also reports whether bold or italic had to be simplified somewhere
/// because CommonMark can't express it (see `emit_checked`).
pub fn serialize_report(doc: &Document) -> (String, bool) {
    let doc = normalize(doc);
    let numbers = footnote_numbers(&doc);
    let mut w = Writer {
        numbers: &numbers,
        simplified: false,
    };
    let mut parts: Vec<String> = doc.blocks.iter().map(|b| w.block(b)).collect();
    let has_notes = !doc.footnotes.is_empty();
    for (i, block) in doc.blocks.iter().enumerate() {
        let followed = i + 1 < doc.blocks.len() || has_notes;
        if matches!(block, Block::Raw { .. }) && followed && runs_to_end(&parts[i]) {
            parts[i] = close_fence(&parts[i]);
        }
    }
    // Raw text can be read back as part of the block before it, such as
    // indented text after a list. An empty comment keeps them apart.
    for i in (1..parts.len()).rev() {
        let raw = |b: &Block| matches!(b, Block::Raw { .. });
        if (raw(&doc.blocks[i]) || raw(&doc.blocks[i - 1])) && absorbs(&parts[i - 1], &parts[i]) {
            parts.insert(i, SEPARATOR.to_string());
        }
    }
    // A final raw block that still runs to the end would swallow the definitions.
    let tail = match (doc.blocks.last(), parts.last()) {
        (Some(Block::Raw { .. }), Some(last)) if has_notes && runs_to_end(last) => parts.pop(),
        _ => None,
    };
    let mut notes: Vec<&Footnote> = doc.footnotes.iter().collect();
    notes.sort_by_key(|f| numbers[&f.id]);
    for note in notes {
        let content = w.checked(&note.inlines);
        let label = format!("[^{}]:", numbers[&note.id]);
        parts.push(if content.is_empty() {
            label
        } else {
            format!("{label} {}", indent_continuation(&content, "    "))
        });
    }
    parts.extend(tail);
    let front = frontmatter::serialize(&doc.meta);
    let body = parts.join("\n\n");
    // A body that opens with `---` … `---` would read back as front matter,
    // and one that opens with U+FEFF would lose it as a byte-order mark.
    let front = if front.is_empty()
        && (body.starts_with('\u{feff}')
            || frontmatter::split(&body)
                .yaml
                .is_some_and(|y| frontmatter::parse(y).is_some()))
    {
        "---\n---\n".to_string()
    } else {
        front
    };
    let out = match (front.is_empty(), body.is_empty()) {
        (_, true) => front,
        (true, false) => format!("{body}\n"),
        (false, false) => format!("{front}\n{body}\n"),
    };
    (out, w.simplified)
}

/// True if raw text such as an unclosed code fence would absorb whatever follows it.
fn runs_to_end(raw: &str) -> bool {
    let (blocks, _) = parse_body(&format!("{raw}\n\nx"));
    !matches!(blocks.last(), Some(Block::Paragraph(p)) if p.inlines == [Inline::plain("x")])
}

const SEPARATOR: &str = "<!-- -->";

/// True if `prev` reads back differently once `next` follows it.
fn absorbs(prev: &str, next: &str) -> bool {
    // Compare all blocks: `prev` alone may be only a footnote definition, with none.
    let mut apart = parse_body(prev).0;
    apart.extend(parse_body(next).0);
    parse_body(&format!("{prev}\n\n{next}")).0 != apart
}

/// Adds the closing fence to an unclosed fenced code block; other text is unchanged.
fn close_fence(raw: &str) -> String {
    let first = raw.lines().next().unwrap_or("").trim_start_matches(' ');
    let fence: String = match first.chars().next() {
        Some(c @ ('`' | '~')) => first.chars().take_while(|&x| x == c).collect(),
        _ => return raw.to_string(),
    };
    if fence.len() < 3 {
        return raw.to_string();
    }
    format!("{raw}\n{fence}")
}

// ---- Normalization (the only intended changes, §5.2 rule 7 and §4.5) ----

/// Applies every normalization the serializer makes, so `parse(serialize(d)) ≅ normalize(d)`.
pub fn normalize(doc: &Document) -> Document {
    let mut seen = HashSet::new();
    let footnotes_in: Vec<&Footnote> = doc
        .footnotes
        .iter()
        .filter(|f| seen.insert(f.id.clone()))
        .collect();
    let fids: HashSet<String> = seen;
    let blocks: Vec<Block> = doc
        .blocks
        .iter()
        .filter_map(|b| normalize_block(b, &fids))
        .collect();
    let footnotes = footnotes_in
        .into_iter()
        .map(|f| Footnote {
            id: f.id.clone(),
            inlines: normalize_inlines(&f.inlines, &fids, false),
        })
        .collect();
    Document {
        meta: doc.meta.clone(),
        blocks: merge_lists(blocks),
        footnotes,
    }
}

fn merge_lists(blocks: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let (Some(Block::List(prev)), Block::List(next)) = (out.last_mut(), &block)
            && prev.ordered == next.ordered
        {
            prev.items.extend(next.items.iter().cloned());
            if prev.ordered {
                prev.start = clamp_start(prev.start, prev.items.len());
            }
            continue;
        }
        out.push(block);
    }
    out
}

fn normalize_block(block: &Block, fids: &HashSet<String>) -> Option<Block> {
    match block {
        Block::Paragraph(p) => {
            let inlines = normalize_inlines(&p.inlines, fids, false);
            (!inlines.is_empty()).then_some(Block::Paragraph(Paragraph { inlines }))
        }
        Block::Heading { level, inlines } => Some(Block::Heading {
            level: (*level).clamp(1, 3),
            inlines: normalize_inlines(inlines, fids, true),
        }),
        Block::BlockQuote {
            blocks,
            attribution,
        } => {
            let mut paragraphs: Vec<Paragraph> = blocks
                .iter()
                .map(|p| Paragraph {
                    inlines: normalize_inlines(&p.inlines, fids, false),
                })
                .filter(|p| !p.inlines.is_empty())
                .collect();
            let mut attribution = attribution
                .as_ref()
                .map(|a| normalize_inlines(a, fids, false))
                .filter(|a| !a.is_empty());
            if paragraphs.is_empty() {
                // A quote needs a paragraph; an attribution alone becomes one.
                let attr = attribution.take()?;
                let mut inlines = vec![Inline::plain("— ")];
                inlines.extend(attr);
                paragraphs.push(Paragraph {
                    inlines: normalize_inlines(&inlines, fids, false),
                });
            }
            Some(Block::BlockQuote {
                blocks: paragraphs,
                attribution,
            })
        }
        Block::List(list) => normalize_list(list, fids).map(Block::List),
        Block::Raw { text } => {
            let text = trim_trailing_blank_lines(text);
            let first_content = text
                .split_inclusive('\n')
                .take_while(|l| is_blank(l))
                .map(str::len)
                .sum::<usize>();
            let text = &text[first_content..];
            (!is_blank(text)).then(|| Block::Raw {
                text: text.to_string(),
            })
        }
    }
}

pub(crate) fn trim_trailing_blank_lines(text: &str) -> &str {
    let mut text = text.trim_end_matches('\n');
    while let Some(i) = text.rfind('\n') {
        if !is_blank(&text[i + 1..]) {
            break;
        }
        text = text[..i].trim_end_matches('\n');
    }
    if is_blank(text) { "" } else { text }
}

fn clamp_start(start: u32, items: usize) -> u32 {
    let max = MAX_LIST_START.saturating_sub(items.saturating_sub(1) as u64) as u32;
    start.min(max)
}

fn normalize_list(list: &List, fids: &HashSet<String>) -> Option<List> {
    let mut items: Vec<ListItem> = Vec::new();
    for item in &list.items {
        let inlines = normalize_inlines(&item.inlines, fids, false);
        let sublist = item.sublist.as_ref().and_then(|s| normalize_list(s, fids));
        match (inlines.is_empty(), sublist) {
            // An item needs text; an empty one hands its sublist's items up a level.
            (true, Some(sub)) => items.extend(sub.items),
            (true, None) => {}
            (false, sublist) => items.push(ListItem { inlines, sublist }),
        }
    }
    if items.is_empty() {
        return None;
    }
    let start = if list.ordered {
        clamp_start(list.start, items.len())
    } else {
        1
    };
    Some(List {
        ordered: list.ordered,
        start,
        items,
    })
}

/// One character, hard break or footnote reference. Working per character keeps
/// the boundary rules simple.
#[derive(Clone, Debug, PartialEq)]
enum Unit {
    Char(char, Marks),
    Break,
    Ref(String),
}

fn units(inlines: &[Inline]) -> Vec<Unit> {
    let mut out = Vec::new();
    for x in inlines {
        match x {
            Inline::Text { text, marks } => {
                out.extend(text.chars().map(|c| Unit::Char(c, marks.clone())))
            }
            Inline::HardBreak => out.push(Unit::Break),
            Inline::FootnoteRef { id } => out.push(Unit::Ref(id.clone())),
        }
    }
    out
}

fn from_units(units: &[Unit]) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4];
    for u in units {
        match u {
            Unit::Char(c, m) => push_text(&mut out, c.encode_utf8(&mut buf), m.clone()),
            Unit::Break => out.push(Inline::HardBreak),
            Unit::Ref(id) => out.push(Inline::FootnoteRef { id: id.clone() }),
        }
    }
    out
}

fn is_space(u: &Unit) -> bool {
    matches!(u, Unit::Char(' ' | '\t', _))
}

pub(crate) fn normalize_inlines(
    inlines: &[Inline],
    fids: &HashSet<String>,
    heading: bool,
) -> Vec<Inline> {
    let mut us: Vec<Unit> = Vec::new();
    for u in units(inlines) {
        match u {
            Unit::Char(c, mut m) => {
                if m.link.as_ref().is_some_and(|l| !href::is_valid(&l.href)) {
                    m.link = None;
                }
                let c = match c {
                    '\n' | '\r' => ' ',
                    '\0' => '\u{FFFD}',
                    c => c,
                };
                us.push(Unit::Char(c, m));
            }
            Unit::Break if heading => us.push(Unit::Char(' ', Marks::default())),
            Unit::Ref(ref id) if !fids.contains(id) => {}
            u => us.push(u),
        }
    }
    move_refs_past_brackets(&mut us);
    trim_units(&mut us);
    for bold in [true, false] {
        for (from, to) in stretches(&us, bold) {
            let mut a = from;
            while a < to && is_ws(&us[a]) {
                set_mark(&mut us[a], bold, false);
                a += 1;
            }
            let mut b = to;
            while b > a && is_ws(&us[b - 1]) {
                set_mark(&mut us[b - 1], bold, false);
                b -= 1;
            }
        }
    }
    from_units(&us)
}

fn is_ws(u: &Unit) -> bool {
    matches!(u, Unit::Char(c, _) if c.is_whitespace())
}

/// `[^1][a](u)` and `[^1][a]{.size-lg}` read as a reference link, losing the footnote,
/// so a reference right before a link or size span moves to just after it.
fn move_refs_past_brackets(us: &mut Vec<Unit>) {
    let bracketed =
        |u: &Unit| matches!(u, Unit::Char(_, m) if m.link.is_some() || m.size != Size::Normal);
    let mut i = 0;
    while i + 1 < us.len() {
        if matches!(us[i], Unit::Ref(_)) && bracketed(&us[i + 1]) {
            let mut j = i + 1;
            while j + 1 < us.len() && same_outer(&us[j], &us[j + 1]) {
                j += 1;
            }
            let r = us.remove(i);
            us.insert(j, r);
            // A reference just before this one may now face the same segment.
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
}

/// Trims spaces and tabs at both ends and around hard breaks, and drops
/// hard breaks at either end (CommonMark ignores them).
fn trim_units(us: &mut Vec<Unit>) {
    let mut out: Vec<Unit> = Vec::with_capacity(us.len());
    for u in us.drain(..) {
        match u {
            Unit::Break => {
                while out.last().is_some_and(is_space) {
                    out.pop();
                }
                if !out.is_empty() {
                    out.push(Unit::Break);
                }
            }
            u if is_space(&u) && matches!(out.last(), None | Some(Unit::Break)) => {}
            u => out.push(u),
        }
    }
    while matches!(out.last(), Some(Unit::Break)) || out.last().is_some_and(is_space) {
        out.pop();
    }
    *us = out;
}

fn has_mark(u: &Unit, bold: bool) -> bool {
    matches!(u, Unit::Char(_, m) if if bold { m.bold } else { m.italic })
}

fn set_mark(u: &mut Unit, bold: bool, on: bool) {
    if let Unit::Char(_, m) = u {
        if bold {
            m.bold = on;
        } else {
            m.italic = on;
        }
    }
}

/// Same link and size: the containers bold and italic nest inside (§5.2 rule 1).
fn same_outer(a: &Unit, b: &Unit) -> bool {
    match (a, b) {
        (Unit::Char(_, x), Unit::Char(_, y)) => x.link == y.link && x.size == y.size,
        _ => false,
    }
}

/// Maximal ranges where the mark is set, split wherever link or size changes.
fn stretches(us: &[Unit], bold: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < us.len() {
        if !has_mark(&us[i], bold) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < us.len() && has_mark(&us[i], bold) && same_outer(&us[i - 1], &us[i]) {
            i += 1;
        }
        out.push((start, i));
    }
    out
}

/// Delimiter segments: ranges of characters with the same link and size.
fn segments(us: &[Unit]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < us.len() {
        if !matches!(us[i], Unit::Char(..)) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < us.len() && same_outer(&us[i - 1], &us[i]) {
            i += 1;
        }
        out.push((start, i));
    }
    out
}

// ---- Footnote numbering (§5.2 rule 4) ----

fn collect_refs(inlines: &[Inline], out: &mut Vec<String>) {
    for x in inlines {
        if let Inline::FootnoteRef { id } = x {
            out.push(id.clone());
        }
    }
}

fn block_refs(block: &Block, out: &mut Vec<String>) {
    fn list_refs(list: &List, out: &mut Vec<String>) {
        for item in &list.items {
            collect_refs(&item.inlines, out);
            if let Some(s) = &item.sublist {
                list_refs(s, out);
            }
        }
    }
    match block {
        Block::Paragraph(p) => collect_refs(&p.inlines, out),
        Block::Heading { inlines, .. } => collect_refs(inlines, out),
        Block::BlockQuote {
            blocks,
            attribution,
        } => {
            for p in blocks {
                collect_refs(&p.inlines, out);
            }
            if let Some(a) = attribution {
                collect_refs(a, out);
            }
        }
        Block::List(l) => list_refs(l, out),
        Block::Raw { .. } => {}
    }
}

/// Labels used by footnote definitions kept as raw text, which numbering must avoid.
/// Any line can start one, after up to three spaces; taking a label too many only skips a number.
fn raw_labels(doc: &Document) -> HashSet<String> {
    doc.blocks
        .iter()
        .filter_map(|b| match b {
            Block::Raw { text } => Some(text.lines()),
            _ => None,
        })
        .flatten()
        .filter_map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            let rest = line[indent.min(3)..].strip_prefix("[^")?;
            Some(rest[..rest.find("]:")?].to_lowercase())
        })
        .collect()
}

/// Numbers footnotes `1..n` in order of first reference, then unreferenced ones.
pub fn footnote_numbers(doc: &Document) -> HashMap<String, u32> {
    let known: HashMap<&str, &Footnote> =
        doc.footnotes.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut order: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = Vec::new();
    for b in &doc.blocks {
        block_refs(b, &mut queue);
    }
    let mut i = 0;
    while i < queue.len() {
        let id = queue[i].clone();
        i += 1;
        if known.contains_key(id.as_str()) && seen.insert(id.clone()) {
            collect_refs(&known[id.as_str()].inlines, &mut queue);
            order.push(id);
        }
    }
    for f in &doc.footnotes {
        if seen.insert(f.id.clone()) {
            order.push(f.id.clone());
        }
    }
    let taken = raw_labels(doc);
    let mut n = 0u32;
    order
        .into_iter()
        .map(|id| {
            n += 1;
            while taken.contains(&n.to_string()) {
                n += 1;
            }
            (id, n)
        })
        .collect()
}

/// `normalize`, then footnote ids replaced by their numbers and footnotes in number order.
/// Two documents that serialize the same have the same canonical form.
pub fn canonical(doc: &Document) -> Document {
    let mut doc = normalize(doc);
    let numbers = footnote_numbers(&doc);
    let rename = |inlines: &mut Vec<Inline>| {
        for x in inlines {
            if let Inline::FootnoteRef { id } = x {
                *id = numbers[id.as_str()].to_string();
            }
        }
    };
    fn list_rename(list: &mut List, f: &dyn Fn(&mut Vec<Inline>)) {
        for item in &mut list.items {
            f(&mut item.inlines);
            if let Some(s) = &mut item.sublist {
                list_rename(s, f);
            }
        }
    }
    for b in &mut doc.blocks {
        match b {
            Block::Paragraph(p) => rename(&mut p.inlines),
            Block::Heading { inlines, .. } => rename(inlines),
            Block::BlockQuote {
                blocks,
                attribution,
            } => {
                for p in blocks {
                    rename(&mut p.inlines);
                }
                if let Some(a) = attribution {
                    rename(a);
                }
            }
            Block::List(l) => list_rename(l, &rename),
            Block::Raw { .. } => {}
        }
    }
    for f in &mut doc.footnotes {
        rename(&mut f.inlines);
        f.id = numbers[f.id.as_str()].to_string();
    }
    doc.footnotes
        .sort_by_key(|f| f.id.parse::<u32>().unwrap_or(u32::MAX));
    doc
}

// ---- Emission ----

struct Writer<'a> {
    numbers: &'a HashMap<String, u32>,
    simplified: bool,
}

impl Writer<'_> {
    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Paragraph(p) => self.checked(&p.inlines),
            Block::Heading { level, inlines } => {
                let hashes = "#".repeat(*level as usize);
                let content = escape_closing_hashes(self.checked(inlines));
                if content.is_empty() {
                    hashes
                } else {
                    format!("{hashes} {content}")
                }
            }
            Block::BlockQuote {
                blocks,
                attribution,
            } => {
                let mut paras: Vec<String> = blocks
                    .iter()
                    .map(|p| {
                        let content = self.checked(&p.inlines);
                        match content.strip_prefix('—') {
                            Some(rest) if rest.starts_with(' ') => format!("&#x2014;{rest}"),
                            _ => content,
                        }
                    })
                    .collect();
                if let Some(a) = attribution {
                    paras.push(format!("— {}", self.checked_with_prefix(a, "— ")));
                }
                paras
                    .iter()
                    .map(|p| prefix_lines(p, "> ", "> "))
                    .collect::<Vec<_>>()
                    .join("\n>\n")
            }
            Block::List(list) => self.list(list),
            Block::Raw { text } => text.clone(),
        }
    }

    fn list(&mut self, list: &List) -> String {
        let mut lines = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            let marker = if list.ordered {
                format!("{}. ", list.start as u64 + i as u64)
            } else {
                "- ".to_string()
            };
            let pad = " ".repeat(marker.len());
            let content = self.checked(&item.inlines);
            if content.is_empty() {
                lines.push(marker.trim_end().to_string());
            } else {
                lines.push(format!("{marker}{}", indent_continuation(&content, &pad)));
            }
            if let Some(sub) = &item.sublist {
                // Only a list starting at 1 can interrupt the item's text.
                if sub.ordered && sub.start != 1 && !content.is_empty() {
                    lines.push(String::new());
                }
                lines.push(prefix_lines(&self.list(sub), &pad, &pad));
            }
        }
        lines.join("\n")
    }

    fn checked(&mut self, inlines: &[Inline]) -> String {
        self.checked_with_prefix(inlines, "")
    }

    /// Emits inline content and checks that it parses back to the same runs.
    /// If it doesn't, simplifies bold and italic step by step until it does.
    fn checked_with_prefix(&mut self, inlines: &[Inline], prefix: &str) -> String {
        let line_start = prefix.is_empty();
        let first = emit(inlines, self.numbers, line_start);
        if inlines.is_empty() || reads_back(&first, inlines, prefix, self.numbers) {
            return first;
        }
        self.simplified = true;
        let mut us = units(inlines);
        move_boundary_punctuation(&mut us);
        let candidate = from_units(&us);
        let out = emit(&candidate, self.numbers, line_start);
        if reads_back(&out, &candidate, prefix, self.numbers) {
            return out;
        }
        for (from, to) in segments(&us) {
            for u in &mut us[from..to] {
                set_mark(u, true, false);
                set_mark(u, false, false);
            }
            let candidate = from_units(&us);
            let out = emit(&candidate, self.numbers, line_start);
            if reads_back(&out, &candidate, prefix, self.numbers) {
                return out;
            }
        }
        tracing::error!("inline content didn't round-trip even without emphasis");
        emit(&from_units(&us), self.numbers, line_start)
    }
}

/// Moves punctuation at the inside edge of bold or italic outside the mark when the
/// character outside is a letter or digit: CommonMark can't open or close emphasis there.
fn move_boundary_punctuation(us: &mut [Unit]) {
    let punct =
        |u: &Unit| matches!(u, Unit::Char(c, _) if !c.is_alphanumeric() && !c.is_whitespace());
    let word = |u: Option<&Unit>| matches!(u, Some(Unit::Char(c, _)) if c.is_alphanumeric());
    for bold in [true, false] {
        for (from, to) in stretches(us, bold) {
            let mut a = from;
            if word(from.checked_sub(1).map(|i| &us[i])) {
                while a < to && punct(&us[a]) {
                    set_mark(&mut us[a], bold, false);
                    a += 1;
                }
            }
            let mut b = to;
            if word(us.get(to)) {
                while b > a && punct(&us[b - 1]) {
                    set_mark(&mut us[b - 1], bold, false);
                    b -= 1;
                }
            }
        }
    }
}

fn reads_back(md: &str, expected: &[Inline], prefix: &str, numbers: &HashMap<String, u32>) -> bool {
    let mut src = format!("{prefix}{md}");
    let mut labels: Vec<u32> = numbers.values().copied().collect();
    labels.sort_unstable();
    for n in labels {
        src.push_str(&format!("\n\n[^{n}]: x"));
    }
    let (blocks, _) = parse_body(&src);
    let Some(Block::Paragraph(p)) = blocks.first() else {
        return false;
    };
    let mut got = p.inlines.clone();
    if !prefix.is_empty() {
        match got.first_mut() {
            Some(Inline::Text { text, marks })
                if *marks == Marks::default() && text.starts_with(prefix) =>
            {
                text.drain(..prefix.len());
                if text.is_empty() {
                    got.remove(0);
                }
            }
            _ => return false,
        }
    }
    let want: Vec<Inline> = expected
        .iter()
        .map(|x| match x {
            Inline::FootnoteRef { id } => Inline::FootnoteRef {
                id: numbers.get(id).map_or_else(String::new, |n| n.to_string()),
            },
            x => x.clone(),
        })
        .collect();
    got == want
}

fn prefix_lines(text: &str, first: &str, rest: &str) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, line)| {
            let p = if i == 0 { first } else { rest };
            if line.is_empty() {
                p.trim_end().to_string()
            } else {
                format!("{p}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn indent_continuation(text: &str, pad: &str) -> String {
    prefix_lines(text, "", pad)
}

/// `# foo #` would lose its last `#` as a closing sequence.
fn escape_closing_hashes(content: String) -> String {
    let trimmed = content.trim_end_matches('#');
    let run = content.len() - trimmed.len();
    if run == 0 || !(trimmed.is_empty() || trimmed.ends_with(' ')) {
        return content;
    }
    format!("{trimmed}{}", "\\#".repeat(run))
}

const ALWAYS_ESCAPED: &[char] = &['\\', '*', '_', '`', '[', ']', '<', '&'];
const LINE_START_ESCAPED: &[char] = &['#', '>', '-', '+', '=', '|', '~'];

fn escape_text(text: &str, at_line_start: bool, out: &mut String) {
    let digits = if at_line_start {
        text.bytes().take_while(u8::is_ascii_digit).count()
    } else {
        0
    };
    for (i, c) in text.char_indices() {
        let line_start_escape = at_line_start
            && ((i == 0 && LINE_START_ESCAPED.contains(&c))
                || (digits > 0 && i == digits && (c == '.' || c == ')')));
        if ALWAYS_ESCAPED.contains(&c) || line_start_escape {
            out.push('\\');
        }
        out.push(c);
    }
}

fn emit(inlines: &[Inline], numbers: &HashMap<String, u32>, line_start: bool) -> String {
    let mut e = Emitter {
        out: String::new(),
        line_start,
        after_ref: None,
    };
    let mut i = 0;
    while i < inlines.len() {
        match &inlines[i] {
            Inline::HardBreak => {
                e.after_ref = None;
                e.out.push_str("\\\n");
                e.line_start = true;
                i += 1;
            }
            Inline::FootnoteRef { id } => {
                e.open_bracket();
                let at_start = e.at_line_start();
                let n = numbers.get(id).copied().unwrap_or(0);
                e.out.push_str(&format!("[^{n}]"));
                // `[^1](x)` is a link, and `[^1]:` at a line start a definition.
                e.after_ref = Some(if at_start { "(:" } else { "(" });
                i += 1;
            }
            Inline::Text { marks, .. } => {
                let size = marks.size;
                let j = i + inlines[i..]
                    .iter()
                    .take_while(|x| matches!(x, Inline::Text { marks, .. } if marks.size == size))
                    .count();
                match size.class() {
                    Some(class) => {
                        e.open_bracket();
                        e.out.push('[');
                        e.links(&inlines[i..j]);
                        e.out.push_str(&format!("]{{.{class}}}"));
                    }
                    None => e.links(&inlines[i..j]),
                }
                i = j;
            }
        }
    }
    e.out
}

struct Emitter {
    out: String,
    /// Whether the content started a line (it does except after an attribution's dash).
    line_start: bool,
    /// Characters to escape if they come straight after a footnote reference.
    after_ref: Option<&'static str>,
}

impl Emitter {
    fn at_line_start(&self) -> bool {
        if self.out.is_empty() {
            self.line_start
        } else {
            self.out.ends_with('\n')
        }
    }

    fn ends_with_opening_bracket(&self) -> bool {
        let Some(before) = self.out.strip_suffix('[') else {
            return false;
        };
        before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 0
    }

    /// `!` before `[` would start an image.
    fn open_bracket(&mut self) {
        self.after_ref = None;
        if self.out.ends_with('!') {
            self.out.pop();
            self.out.push_str("\\!");
        }
    }

    fn links(&mut self, runs: &[Inline]) {
        let mut i = 0;
        while i < runs.len() {
            let link = text_marks(&runs[i]).link.clone();
            let j = i + runs[i..]
                .iter()
                .take_while(|x| text_marks(x).link == link)
                .count();
            match link {
                None => self.emphasis(&runs[i..j]),
                Some(l) => self.link(&l.href, &runs[i..j]),
            }
            i = j;
        }
    }

    fn link(&mut self, href: &str, runs: &[Inline]) {
        if let [Inline::Text { text, marks }] = runs
            && !marks.bold
            && !marks.italic
            && let Some(auto) = autolink(href, text)
        {
            self.out.push_str(&auto);
            return;
        }
        self.open_bracket();
        self.out.push('[');
        self.emphasis(runs);
        self.out.push_str("](");
        self.out.push_str(&destination(href));
        self.out.push(')');
    }

    /// Bold and italic, keeping open marks open and opening the longer-lasting one first.
    fn emphasis(&mut self, runs: &[Inline]) {
        let flags: Vec<(bool, bool)> = runs
            .iter()
            .map(|r| {
                let m = text_marks(r);
                (m.bold, m.italic)
            })
            .collect();
        let has = |k: usize, bold: bool| if bold { flags[k].0 } else { flags[k].1 };
        let reach = |k: usize, bold: bool| -> usize {
            (k..runs.len())
                .take_while(|&x| has(x, bold))
                .map(|x| run_text(&runs[x]).chars().count())
                .sum()
        };
        let delim = |bold: bool| if bold { "**" } else { "*" };
        let mut stack: Vec<bool> = Vec::new();
        for (k, run) in runs.iter().enumerate() {
            if let Some(pos) = stack.iter().position(|&m| !has(k, m)) {
                while stack.len() > pos {
                    let m = stack.pop().unwrap();
                    self.out.push_str(delim(m));
                }
            }
            let mut open: Vec<bool> = [true, false]
                .into_iter()
                .filter(|&m| has(k, m) && !stack.contains(&m))
                .collect();
            open.sort_by_key(|&m| std::cmp::Reverse((reach(k, m), m)));
            for m in open {
                self.out.push_str(delim(m));
                stack.push(m);
            }
            let at = self.at_line_start();
            let text = run_text(run);
            // `[^1]{.size-sm}` would read as a footnote reference.
            if text.starts_with('^') && self.ends_with_opening_bracket() {
                self.out.push('\\');
            }
            if let Some(chars) = self.after_ref.take()
                && text.starts_with(|c| chars.contains(c))
            {
                self.out.push('\\');
            }
            escape_text(text, at, &mut self.out);
        }
        while let Some(m) = stack.pop() {
            self.out.push_str(delim(m));
        }
    }
}

fn text_marks(x: &Inline) -> &Marks {
    match x {
        Inline::Text { marks, .. } => marks,
        _ => unreachable!("only text runs reach link and emphasis output"),
    }
}

fn run_text(x: &Inline) -> &str {
    match x {
        Inline::Text { text, .. } => text,
        _ => "",
    }
}

/// `<…>` when the text is the URL itself (§5.2 rule 5).
fn autolink(href: &str, text: &str) -> Option<String> {
    if href.contains([' ', '<', '>', '&', '\\']) || href.chars().any(char::is_control) {
        return None;
    }
    if text == href && uri_autolink(href) {
        return Some(format!("<{href}>"));
    }
    if href.strip_prefix("mailto:") == Some(text) && email_autolink(text) {
        return Some(format!("<{text}>"));
    }
    None
}

fn uri_autolink(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    (2..=32).contains(&scheme.len())
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// CommonMark's email autolink grammar.
fn email_autolink(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c));
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    local_ok && domain.split('.').all(label_ok)
}

/// A link destination, in angle brackets when it has spaces, `<`, `>` or unbalanced parentheses.
fn destination(href: &str) -> String {
    let mut depth = 0i32;
    let balanced = href.chars().all(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth >= 0
    }) && depth == 0;
    let plain = balanced && !href.contains([' ', '<', '>']);
    let mut out = String::with_capacity(href.len() + 2);
    if !plain {
        out.push('<');
    }
    for c in href.chars() {
        if c == '\\' || c == '&' || (!plain && (c == '<' || c == '>')) {
            out.push('\\');
        }
        out.push(c);
    }
    if !plain {
        out.push('>');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ast::{Link, Meta};
    use crate::storage::parse::parse;

    fn doc(blocks: Vec<Block>) -> Document {
        Document {
            meta: Meta::default(),
            blocks,
            footnotes: vec![],
        }
    }

    fn para(inlines: Vec<Inline>) -> Block {
        Block::Paragraph(Paragraph { inlines })
    }

    fn t(s: &str) -> Inline {
        Inline::plain(s)
    }

    fn tm(s: &str, marks: Marks) -> Inline {
        Inline::text(s, marks)
    }

    fn bi() -> Marks {
        Marks {
            bold: true,
            italic: true,
            ..Default::default()
        }
    }

    fn out(blocks: Vec<Block>) -> String {
        serialize(&doc(blocks))
    }

    #[test]
    fn marks_and_nesting_order() {
        let u = "https://x.com";
        let big_link_bold = Marks {
            bold: true,
            size: Size::Large,
            link: Some(Link { href: u.into() }),
            ..Default::default()
        };
        assert_eq!(
            out(vec![para(vec![
                tm("b", Marks::bold()),
                t(" "),
                tm("i", Marks::italic()),
                t(" "),
                tm("bi", bi()),
                t(" "),
                tm("word", big_link_bold),
            ])]),
            "**b** *i* ***bi*** [[**word**](https://x.com)]{.size-lg}\n"
        );
    }

    #[test]
    fn whitespace_moves_outside_marks() {
        assert_eq!(
            out(vec![para(vec![
                t("a"),
                tm(" word ", Marks::bold()),
                t("b")
            ])]),
            "a **word** b\n"
        );
    }

    #[test]
    fn escapes_text() {
        assert_eq!(
            out(vec![para(vec![t("a*b_c`d[e]f<g&h\\i &copy;")])]),
            "a\\*b\\_c\\`d\\[e\\]f\\<g\\&h\\\\i \\&copy;\n"
        );
    }

    #[test]
    fn escapes_line_starts() {
        for (text, expected) in [
            ("# x", "\\# x"),
            ("> x", "\\> x"),
            ("- x", "\\- x"),
            ("+ x", "\\+ x"),
            ("= x", "\\= x"),
            ("| x", "\\| x"),
            ("~~~", "\\~~~"),
            ("2026. A year", "2026\\. A year"),
            ("1) x", "1\\) x"),
            ("12 apples", "12 apples"),
            ("a # b", "a # b"),
        ] {
            assert_eq!(
                out(vec![para(vec![t(text)])]),
                format!("{expected}\n"),
                "{text}"
            );
        }
    }

    #[test]
    fn escapes_line_starts_after_hard_breaks() {
        assert_eq!(
            out(vec![para(vec![t("a"), Inline::HardBreak, t("- b")])]),
            "a\\\n\\- b\n"
        );
    }

    #[test]
    fn escapes_an_exclamation_mark_before_a_bracket() {
        assert_eq!(
            out(vec![para(vec![
                t("Wow!"),
                tm("x", Marks::sized(Size::Large))
            ])]),
            "Wow\\![x]{.size-lg}\n"
        );
    }

    #[test]
    fn headings_escape_a_closing_sequence() {
        let h = |s: &str| Block::Heading {
            level: 2,
            inlines: vec![t(s)],
        };
        assert_eq!(out(vec![h("C#")]), "## C#\n");
        assert_eq!(out(vec![h("Item #")]), "## Item \\#\n");
        assert_eq!(out(vec![h("#")]), "## \\#\n");
    }

    #[test]
    fn link_forms() {
        let l = |text: &str, href: &str| tm(text, Marks::link(href));
        let cases = [
            (l("a", "https://x.com/a"), "[a](https://x.com/a)"),
            (l("https://x.com/a", "https://x.com/a"), "<https://x.com/a>"),
            (l("me@x.com", "mailto:me@x.com"), "<me@x.com>"),
            (l("mailto:me@x.com", "mailto:me@x.com"), "<mailto:me@x.com>"),
            (l("a", "https://x.com/a b"), "[a](<https://x.com/a b>)"),
            (l("a", "https://x.com/(a)"), "[a](https://x.com/(a))"),
            (l("a", "https://x.com/a)"), "[a](<https://x.com/a)>)"),
            (
                l("a", "https://x.com/?a=1&b=2"),
                "[a](https://x.com/?a=1\\&b=2)",
            ),
            (
                l("https://x.com/?a&b", "https://x.com/?a&b"),
                "[https://x.com/?a\\&b](https://x.com/?a\\&b)",
            ),
            (l("a", "https://x.com/<a>"), "[a](<https://x.com/\\<a\\>>)"),
        ];
        for (inline, expected) in cases {
            assert_eq!(out(vec![para(vec![inline])]), format!("{expected}\n"));
        }
    }

    #[test]
    fn invalid_links_are_dropped_before_writing() {
        assert_eq!(
            out(vec![para(vec![tm(
                "x",
                Marks::link("javascript:alert(1)")
            )])]),
            "x\n"
        );
    }

    #[test]
    fn a_link_across_sizes_is_split_per_size() {
        let u = "https://x.com";
        let link = |size| Marks {
            size,
            ..Marks::link(u)
        };
        assert_eq!(
            out(vec![para(vec![
                tm("a", link(Size::Normal)),
                tm("b", link(Size::Large)),
                tm("c", link(Size::Normal)),
            ])]),
            "[a](https://x.com)[[b](https://x.com)]{.size-lg}[c](https://x.com)\n"
        );
    }

    #[test]
    fn footnotes_are_numbered_by_first_reference() {
        let d = Document {
            meta: Meta::default(),
            blocks: vec![para(vec![
                t("A"),
                Inline::FootnoteRef { id: "b".into() },
                t(" B"),
                Inline::FootnoteRef { id: "a".into() },
                Inline::FootnoteRef { id: "gone".into() },
            ])],
            footnotes: vec![
                Footnote {
                    id: "orphan".into(),
                    inlines: vec![t("O")],
                },
                Footnote {
                    id: "a".into(),
                    inlines: vec![t("One")],
                },
                Footnote {
                    id: "b".into(),
                    inlines: vec![t("Two"), Inline::HardBreak, t("more")],
                },
            ],
        };
        assert_eq!(
            serialize(&d),
            "A[^1] B[^2]\n\n[^1]: Two\\\n    more\n\n[^2]: One\n\n[^3]: O\n"
        );
    }

    #[test]
    fn quotes() {
        let q = Block::BlockQuote {
            blocks: vec![
                Paragraph {
                    inlines: vec![t("a"), Inline::HardBreak, t("b")],
                },
                Paragraph {
                    inlines: vec![t("— not an attribution")],
                },
            ],
            attribution: Some(vec![t("Name")]),
        };
        assert_eq!(
            out(vec![q]),
            "> a\\\n> b\n>\n> &#x2014; not an attribution\n>\n> — Name\n"
        );
    }

    #[test]
    fn a_quote_with_only_an_attribution_keeps_its_words() {
        let q = Block::BlockQuote {
            blocks: vec![],
            attribution: Some(vec![t("Name")]),
        };
        assert_eq!(out(vec![q]), "> &#x2014; Name\n");
    }

    #[test]
    fn lists() {
        let item = |s: &str, sub: Option<List>| ListItem {
            inlines: vec![t(s)],
            sublist: sub,
        };
        let l = Block::List(List {
            ordered: true,
            start: 9,
            items: vec![
                item("a", None),
                item(
                    "b",
                    Some(List {
                        ordered: false,
                        start: 5,
                        items: vec![item("2026. c", None)],
                    }),
                ),
            ],
        });
        assert_eq!(out(vec![l]), "9. a\n10. b\n    - 2026\\. c\n");
    }

    #[test]
    fn empty_paragraphs_and_items_are_dropped() {
        assert_eq!(
            out(vec![
                para(vec![t("  ")]),
                para(vec![]),
                Block::List(List {
                    ordered: false,
                    start: 1,
                    items: vec![ListItem {
                        inlines: vec![],
                        sublist: None
                    }],
                }),
                para(vec![t(" x ")]),
            ]),
            "x\n"
        );
    }

    #[test]
    fn lists_made_adjacent_by_a_dropped_paragraph_merge() {
        let list = || {
            Block::List(List {
                ordered: false,
                start: 1,
                items: vec![ListItem {
                    inlines: vec![t("a")],
                    sublist: None,
                }],
            })
        };
        assert_eq!(out(vec![list(), para(vec![]), list()]), "- a\n- a\n");
    }

    #[test]
    fn trims_whitespace_around_hard_breaks() {
        assert_eq!(
            out(vec![para(vec![
                Inline::HardBreak,
                t("a  "),
                Inline::HardBreak,
                t("  b"),
                Inline::HardBreak,
            ])]),
            "a\\\nb\n"
        );
    }

    #[test]
    fn front_matter_then_a_blank_line() {
        let d = Document {
            meta: Meta {
                id: Some("x".into()),
                ..Default::default()
            },
            blocks: vec![para(vec![t("Hi")])],
            footnotes: vec![],
        };
        assert_eq!(serialize(&d), "---\nid: x\n---\n\nHi\n");
    }

    #[test]
    fn a_caret_after_an_opening_bracket_is_escaped() {
        let d = Document {
            meta: Meta::default(),
            blocks: vec![para(vec![tm("^1", Marks::sized(Size::Small))])],
            footnotes: vec![Footnote {
                id: "a".into(),
                inlines: vec![],
            }],
        };
        assert_eq!(serialize(&d), "[\\^1]{.size-sm}\n\n[^1]:\n");
    }

    #[test]
    fn an_unclosed_fence_is_closed_when_something_follows() {
        let raw = |t: &str| Block::Raw { text: t.into() };
        assert_eq!(
            out(vec![raw("~~~\ncode"), para(vec![t("after")])]),
            "~~~\ncode\n~~~\n\nafter\n"
        );
        assert_eq!(out(vec![raw("~~~\ncode")]), "~~~\ncode\n");
    }

    #[test]
    fn indented_raw_text_after_a_list_stays_out_of_it() {
        let src = " - a\n\n  \\\n---\n";
        let md = serialize(&parse(src));
        assert_eq!(md, "- a\n\n<!-- -->\n\n  \\\n---\n");
        assert_eq!(serialize(&parse(&md)), md);
    }

    #[test]
    fn a_list_after_a_raw_list_stays_editable() {
        let md = serialize(&parse("- [ ] a\n* b\n"));
        assert_eq!(md, "- [ ] a\n\n<!-- -->\n\n- b\n");
        assert!(matches!(parse(&md).blocks.last(), Some(Block::List(_))));
        assert_eq!(serialize(&parse(&md)), md);
    }

    #[test]
    fn footnotes_go_before_a_final_raw_block_that_runs_to_the_end() {
        let d = Document {
            meta: Meta::default(),
            blocks: vec![
                para(vec![t("A"), Inline::FootnoteRef { id: "a".into() }]),
                Block::Raw {
                    text: "<!-- open".into(),
                },
            ],
            footnotes: vec![Footnote {
                id: "a".into(),
                inlines: vec![t("N")],
            }],
        };
        let md = serialize(&d);
        assert_eq!(md, "A[^1]\n\n[^1]: N\n\n<!-- open\n");
        assert_eq!(serialize(&parse(&md)), md);
    }

    #[test]
    fn a_body_that_looks_like_front_matter_gets_an_empty_one() {
        let raw = |t: &str| Block::Raw { text: t.into() };
        let md = out(vec![raw("---"), raw("---")]);
        assert_eq!(md, "---\n---\n\n---\n\n---\n");
        assert_eq!(serialize(&parse(&md)), md);
    }

    #[test]
    fn unrepresentable_emphasis_is_simplified_but_keeps_the_words() {
        let d = doc(vec![para(vec![tm("a.", Marks::bold()), t("b")])]);
        let (md, simplified) = serialize_report(&d);
        assert!(simplified);
        assert_eq!(md, "**a**.b\n");
        assert_eq!(serialize(&parse(&md)), md);
    }

    #[test]
    fn common_emphasis_needs_no_simplifying() {
        for inlines in [
            vec![t("un"), tm("believ", Marks::bold()), t("able")],
            vec![tm("Hello.", Marks::bold()), t(" Next")],
            vec![tm("a", Marks::bold()), tm("b", Marks::italic())],
            vec![tm("a", Marks::italic()), tm("b", Marks::bold())],
            vec![tm("a", bi()), tm("b", Marks::italic())],
            vec![tm("a", bi()), tm("b", Marks::bold())],
            vec![tm("a", Marks::italic()), tm("b", bi())],
            vec![tm("\"quoted\"", Marks::italic()), t(" text")],
        ] {
            let (md, simplified) = serialize_report(&doc(vec![para(inlines.clone())]));
            assert!(!simplified, "{md}");
            assert_eq!(parse(&md).blocks, vec![para(inlines)]);
        }
    }
}
