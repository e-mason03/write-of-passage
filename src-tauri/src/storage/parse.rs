//! Markdown → AST (Phase 1 spec §5.1).

use super::ast::{
    Block, Document, Footnote, Inline, Link, List, ListItem, Marks, Meta, Paragraph, Size,
};
use super::{frontmatter, href};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Deepest list nesting the format allows (§4.5).
pub const MAX_LIST_DEPTH: usize = 4;
pub const MAX_LIST_START: u64 = 999_999_999;

type Ev<'a> = (Event<'a>, Range<usize>);

/// Marks a block the closed format can't represent; it's kept as `Raw`.
#[derive(Debug)]
struct Unsupported;

type Res<T> = Result<T, Unsupported>;

pub fn options() -> Options {
    Options::ENABLE_FOOTNOTES | Options::ENABLE_TASKLISTS
}

/// LF line endings, no byte-order mark, and NUL read as U+FFFD as CommonMark
/// does, so raw text keeps what the next parse would see.
pub fn normalize_source(source: &str) -> Cow<'_, str> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.contains(['\r', '\0']) {
        Cow::Owned(
            source
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\0', "\u{fffd}"),
        )
    } else {
        Cow::Borrowed(source)
    }
}

/// Blank as CommonMark means it: only spaces, tabs and line breaks.
/// Rust's `trim` also strips characters such as U+000B, which are text here.
pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(is_blank_char)
}

fn is_blank_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

pub fn parse(source: &str) -> Document {
    let text = normalize_source(source);
    let sp = frontmatter::split(&text);
    let (meta, body) = match sp.yaml.and_then(frontmatter::parse) {
        Some(meta) => (meta, &text[sp.body_start..]),
        None => (Meta::default(), &text[..]),
    };
    let (blocks, footnotes) = parse_body(body);
    Document {
        meta,
        blocks,
        footnotes,
    }
}

/// One top-level block: indices into the event list and its source range.
struct Top {
    first: usize,
    last: usize,
    range: Range<usize>,
}

fn top_level(events: &[Ev]) -> Vec<Top> {
    let mut tops = Vec::new();
    let mut depth = 0usize;
    let mut first = 0;
    for (i, (ev, range)) in events.iter().enumerate() {
        match ev {
            Event::Start(_) => {
                if depth == 0 {
                    first = i;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    tops.push(Top {
                        first,
                        last: i,
                        range: events[first].1.clone(),
                    });
                }
            }
            _ if depth == 0 => tops.push(Top {
                first: i,
                last: i,
                range: range.clone(),
            }),
            _ => {}
        }
    }
    tops
}

pub(crate) fn parse_body(body: &str) -> (Vec<Block>, Vec<Footnote>) {
    let events: Vec<Ev> = Parser::new_ext(body, options())
        .into_offset_iter()
        .collect();
    let tops = top_level(&events);

    // Footnote definitions first: a block referring to one that's Raw must be Raw too.
    let mut defs: Vec<(usize, String, Res<Vec<String>>)> = Vec::new();
    let mut seen = HashSet::new();
    for (ti, top) in tops.iter().enumerate() {
        if let Event::Start(Tag::FootnoteDefinition(label)) = &events[top.first].0 {
            let mut key = footnote_key(label);
            // References go to the first definition; later ones become unreferenced footnotes.
            let mut n = 1;
            while !seen.insert(key.clone()) {
                n += 1;
                key = format!("{}~{n}", footnote_key(label));
            }
            let shape = footnote_shape(body, &events[top.first..=top.last], top.range.clone());
            defs.push((ti, key, shape));
        }
    }
    let mut supported: HashMap<String, bool> = HashMap::new();
    for (_, key, shape) in &defs {
        supported.entry(key.clone()).or_insert(shape.is_ok());
    }
    loop {
        let mut changed = false;
        for (_, key, shape) in &defs {
            let Ok(refs) = shape else { continue };
            if supported[key] && refs.iter().any(|r| supported.get(r) != Some(&true)) {
                supported.insert(key.clone(), false);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut footnotes = Vec::new();
    let mut footnote_tops = HashSet::new();
    let mut first_def = HashSet::new();
    for (ti, key, shape) in &defs {
        if shape.is_ok() && supported[key] && first_def.insert(key.clone()) {
            let top = &tops[*ti];
            let inner = &events[top.first + 1..top.last];
            let inlines = match inner.first() {
                Some((Event::Start(Tag::Paragraph), _)) => &inner[1..inner.len() - 1],
                _ => inner,
            };
            let mut ctx = Ctx::resolving(body, &supported);
            if let Ok(inlines) = map_inlines(inlines, &mut ctx) {
                footnotes.push(Footnote {
                    id: key.clone(),
                    inlines,
                });
                footnote_tops.insert(*ti);
            }
        }
    }

    let mut blocks = Vec::new();
    let mut covered_to = 0;
    for (ti, top) in tops.iter().enumerate() {
        let range = line_start(body, top.range.start)..top.range.end;
        push_gap(body, covered_to..range.start, &mut blocks);
        covered_to = covered_to.max(range.end);
        if footnote_tops.contains(&ti) {
            continue;
        }
        let evs = &events[top.first..=top.last];
        let mut ctx = Ctx::resolving(body, &supported);
        let block = map_block(body, evs, &mut ctx).unwrap_or_else(|_| raw(body, range));
        blocks.push(block);
    }
    push_gap(body, covered_to..body.len(), &mut blocks);
    (merge_lists(blocks), footnotes)
}

fn footnote_key(label: &str) -> String {
    label.to_lowercase()
}

/// Checks a footnote definition's structure and returns the labels it refers to.
fn footnote_shape(body: &str, evs: &[Ev], range: Range<usize>) -> Res<Vec<String>> {
    let inner = &evs[1..evs.len() - 1];
    let inlines = match inner.first() {
        Some((Event::Start(Tag::Paragraph), _)) => {
            let end = inner
                .iter()
                .position(|(e, _)| matches!(e, Event::End(TagEnd::Paragraph)))
                .ok_or(Unsupported)?;
            if end != inner.len() - 1 {
                return Err(Unsupported);
            }
            &inner[1..end]
        }
        _ => inner,
    };
    // The label prefix `[^x]:` isn't covered by events; check only after it.
    let label_end = body[range.clone()].find("]:").ok_or(Unsupported)? + 2;
    check_gaps(body, range.start + label_end..range.end, inner, "")?;
    let mut ctx = Ctx::collecting(body);
    map_inlines(inlines, &mut ctx)?;
    Ok(ctx.refs)
}

fn raw(body: &str, range: Range<usize>) -> Block {
    Block::Raw {
        text: super::serialize::trim_trailing_blank_lines(&body[range]).to_string(),
    }
}

/// Moves `pos` back to the start of its line if only spaces and tabs precede it.
fn line_start(body: &str, pos: usize) -> usize {
    let before = &body[..pos];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    if before[start..].chars().all(|c| c == ' ' || c == '\t') {
        start
    } else {
        pos
    }
}

/// Keeps source that no block covers (such as link reference definitions) as `Raw`.
fn push_gap(body: &str, gap: Range<usize>, blocks: &mut Vec<Block>) {
    if gap.start >= gap.end {
        return;
    }
    let text = &body[gap.clone()];
    let Some(first) = text.find(|c: char| !is_blank_char(c)) else {
        return;
    };
    let last = text.rfind(|c: char| !is_blank_char(c)).unwrap_or(first);
    let from = text[..first].rfind('\n').map_or(0, |i| i + 1);
    let to = text[last..].find('\n').map_or(text.len(), |i| last + i);
    // One block per run of non-blank lines, as each would be on its own.
    let mut chunk: Vec<&str> = Vec::new();
    for line in text[from..to].split('\n').chain(std::iter::once("")) {
        if is_blank(line) {
            if !chunk.is_empty() {
                blocks.push(Block::Raw {
                    text: chunk.join("\n"),
                });
                chunk.clear();
            }
        } else {
            chunk.push(line);
        }
    }
}

/// Every byte of `range` not covered by an inline event must be whitespace,
/// a backslash (escapes) or one of `syntax` (block markers).
fn check_gaps(body: &str, range: Range<usize>, evs: &[Ev], syntax: &str) -> Res<()> {
    let mut covered: Vec<Range<usize>> = Vec::new();
    let mut inline_depth = 0usize;
    for (ev, r) in evs {
        match ev {
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Link { .. } | Tag::Image { .. }) => {
                if inline_depth == 0 {
                    covered.push(r.clone());
                }
                inline_depth += 1;
            }
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link | TagEnd::Image) => {
                inline_depth -= 1;
            }
            Event::Start(_) | Event::End(_) => {}
            _ if inline_depth == 0 => covered.push(r.clone()),
            _ => {}
        }
    }
    covered.sort_by_key(|r| r.start);
    let mut pos = range.start;
    let ok = |s: &str| {
        s.chars()
            .all(|c| c.is_whitespace() || c == '\\' || syntax.contains(c))
    };
    for r in covered {
        if r.start > pos && !ok(&body[pos..r.start.min(range.end)]) {
            return Err(Unsupported);
        }
        pos = pos.max(r.end);
    }
    if pos < range.end && !ok(&body[pos..range.end]) {
        return Err(Unsupported);
    }
    Ok(())
}

fn map_block(body: &str, evs: &[Ev], ctx: &mut Ctx) -> Res<Block> {
    let (start, range) = &evs[0];
    let inner = if evs.len() >= 2 {
        &evs[1..evs.len() - 1]
    } else {
        &[]
    };
    match start {
        Event::Start(Tag::Paragraph) => {
            check_gaps(body, range.clone(), inner, "")?;
            Ok(Block::Paragraph(Paragraph {
                inlines: map_inlines(inner, ctx)?,
            }))
        }
        Event::Start(Tag::Heading {
            level,
            id: None,
            classes,
            attrs,
        }) if classes.is_empty() && attrs.is_empty() => {
            let level = *level as u8;
            if level > 3 || !body[range.clone()].trim_start().starts_with('#') {
                return Err(Unsupported);
            }
            check_gaps(body, range.clone(), inner, "#")?;
            Ok(Block::Heading {
                level,
                inlines: map_inlines(inner, ctx)?,
            })
        }
        Event::Start(Tag::BlockQuote(None)) => {
            check_gaps(body, range.clone(), inner, ">")?;
            map_quote(body, inner, ctx)
        }
        Event::Start(Tag::List(first)) => {
            check_gaps(body, range.clone(), inner, "-*+.)0123456789")?;
            Ok(Block::List(map_list(*first, inner, 1, ctx)?))
        }
        _ => Err(Unsupported),
    }
}

/// Splits `evs` into consecutive child blocks (Start..End or single events).
fn children<'e, 'a>(evs: &'e [Ev<'a>]) -> Vec<&'e [Ev<'a>]> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut first = 0;
    for (i, (ev, _)) in evs.iter().enumerate() {
        match ev {
            Event::Start(_) => {
                if depth == 0 {
                    first = i;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    out.push(&evs[first..=i]);
                }
            }
            _ if depth == 0 => out.push(&evs[i..=i]),
            _ => {}
        }
    }
    out
}

const ATTRIBUTION_PREFIX: &str = "— ";

fn map_quote(body: &str, inner: &[Ev], ctx: &mut Ctx) -> Res<Block> {
    let mut paragraphs = Vec::new();
    let kids = children(inner);
    let mut attribution = None;
    for (i, kid) in kids.iter().enumerate() {
        let (Event::Start(Tag::Paragraph), range) = &kid[0] else {
            return Err(Unsupported);
        };
        let content = &kid[1..kid.len() - 1];
        let mut inlines = map_inlines(content, ctx)?;
        let is_last = i == kids.len() - 1;
        if is_last && body[range.clone()].starts_with(ATTRIBUTION_PREFIX) {
            strip_attribution_prefix(&mut inlines);
            if !inlines.is_empty() {
                attribution = Some(inlines);
                continue;
            }
        }
        paragraphs.push(Paragraph { inlines });
    }
    if paragraphs.is_empty() {
        return Err(Unsupported);
    }
    Ok(Block::BlockQuote {
        blocks: paragraphs,
        attribution,
    })
}

fn strip_attribution_prefix(inlines: &mut Vec<Inline>) {
    if let Some(Inline::Text { text, .. }) = inlines.first_mut() {
        let rest = text
            .strip_prefix(ATTRIBUTION_PREFIX)
            .unwrap_or(text)
            .trim_start_matches([' ', '\t'])
            .to_string();
        if rest.is_empty() {
            inlines.remove(0);
        } else {
            *text = rest;
        }
    }
}

fn map_list(first: Option<u64>, inner: &[Ev], depth: usize, ctx: &mut Ctx) -> Res<List> {
    if depth > MAX_LIST_DEPTH {
        return Err(Unsupported);
    }
    let start = match first {
        Some(n) if n > MAX_LIST_START => return Err(Unsupported),
        Some(n) => n as u32,
        None => 1,
    };
    let mut items = Vec::new();
    for kid in children(inner) {
        let (Event::Start(Tag::Item), _) = &kid[0] else {
            return Err(Unsupported);
        };
        items.push(map_item(&kid[1..kid.len() - 1], depth, ctx)?);
    }
    Ok(List {
        ordered: first.is_some(),
        start,
        items,
    })
}

fn map_item(content: &[Ev], depth: usize, ctx: &mut Ctx) -> Res<ListItem> {
    // Inline content (tight) or one paragraph (loose), then at most one list.
    let list_at = content.iter().position(|(e, _)| {
        matches!(
            e,
            Event::Start(Tag::List(_) | Tag::Paragraph)
                | Event::Start(Tag::BlockQuote(_) | Tag::CodeBlock(_) | Tag::Heading { .. })
                | Event::Start(Tag::HtmlBlock)
                | Event::Rule
        )
    });
    let (head, tail) = content.split_at(list_at.unwrap_or(content.len()));
    let mut inline_evs = head;
    let mut rest = tail;
    if inline_evs.is_empty()
        && let Some((Event::Start(Tag::Paragraph), _)) = rest.first()
    {
        let kids = children(rest);
        inline_evs = &kids[0][1..kids[0].len() - 1];
        rest = &rest[kids[0].len()..];
    }
    let inlines = map_inlines(inline_evs, ctx)?;
    let kids = children(rest);
    let sublist = match kids.as_slice() {
        [] => None,
        [list] => match &list[0].0 {
            Event::Start(Tag::List(first)) => {
                Some(map_list(*first, &list[1..list.len() - 1], depth + 1, ctx)?)
            }
            _ => return Err(Unsupported),
        },
        _ => return Err(Unsupported),
    };
    if inlines.is_empty() {
        return Err(Unsupported);
    }
    Ok(ListItem { inlines, sublist })
}

/// Joins adjacent top-level lists of the same kind (§4.5).
fn merge_lists(blocks: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let (Some(Block::List(prev)), Block::List(next)) = (out.last_mut(), &block)
            && prev.ordered == next.ordered
        {
            prev.items.extend(next.items.iter().cloned());
            continue;
        }
        out.push(block);
    }
    out
}

// ---- Inline layer ----

struct Ctx<'b> {
    body: &'b str,
    /// Footnote labels and whether each is supported; `None` while collecting.
    footnotes: Option<&'b HashMap<String, bool>>,
    refs: Vec<String>,
}

impl<'b> Ctx<'b> {
    fn collecting(body: &'b str) -> Self {
        Ctx {
            body,
            footnotes: None,
            refs: Vec::new(),
        }
    }

    fn resolving(body: &'b str, footnotes: &'b HashMap<String, bool>) -> Self {
        Ctx {
            body,
            footnotes: Some(footnotes),
            refs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
enum Tok {
    Text {
        text: String,
        range: Range<usize>,
        size: Size,
    },
    Open(Container, usize),
    Close(Container),
    HardBreak,
    FootnoteRef(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Container {
    Emphasis,
    Strong,
    Link(String),
}

fn map_inlines(evs: &[Ev], ctx: &mut Ctx) -> Res<Vec<Inline>> {
    let mut toks = tokens(evs, ctx)?;
    apply_size_spans(&mut toks, ctx.body)?;
    Ok(flatten(&toks))
}

fn tokens(evs: &[Ev], ctx: &mut Ctx) -> Res<Vec<Tok>> {
    let mut toks = Vec::with_capacity(evs.len());
    let mut next_id = 1;
    for (ev, range) in evs {
        let tok = match ev {
            Event::Text(t) => Tok::Text {
                text: t.to_string(),
                range: range.clone(),
                size: Size::Normal,
            },
            Event::HardBreak => Tok::HardBreak,
            Event::FootnoteReference(label) => {
                let key = footnote_key(label);
                match ctx.footnotes {
                    None => ctx.refs.push(key.clone()),
                    Some(map) if map.get(&key) == Some(&true) => {}
                    Some(_) => return Err(Unsupported),
                }
                Tok::FootnoteRef(key)
            }
            Event::Start(Tag::Emphasis) => Tok::Open(Container::Emphasis, next_id),
            Event::Start(Tag::Strong) => Tok::Open(Container::Strong, next_id),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            }) => {
                if !title.is_empty() {
                    return Err(Unsupported);
                }
                let href = match link_type {
                    LinkType::Inline | LinkType::Autolink => dest_url.to_string(),
                    LinkType::Email => format!("mailto:{dest_url}"),
                    _ => return Err(Unsupported),
                };
                if !href::is_valid(&href) {
                    return Err(Unsupported);
                }
                Tok::Open(Container::Link(href), next_id)
            }
            Event::End(TagEnd::Emphasis) => Tok::Close(Container::Emphasis),
            Event::End(TagEnd::Strong) => Tok::Close(Container::Strong),
            Event::End(TagEnd::Link) => Tok::Close(Container::Link(String::new())),
            _ => return Err(Unsupported),
        };
        if matches!(tok, Tok::Open(..)) {
            next_id += 1;
        }
        toks.push(tok);
    }
    // A link must contain some text.
    let mut link_text: Option<bool> = None;
    for tok in &toks {
        match tok {
            Tok::Open(Container::Link(_), _) => link_text = Some(false),
            Tok::Close(Container::Link(_)) => {
                if link_text != Some(true) {
                    return Err(Unsupported);
                }
                link_text = None;
            }
            Tok::Text { text, .. } if !text.is_empty() => {
                if let Some(seen) = link_text.as_mut() {
                    *seen = true;
                }
            }
            _ => {}
        }
    }
    Ok(toks)
}

/// True if the byte at `pos` is preceded by an odd number of backslashes.
fn escaped(body: &str, pos: usize) -> bool {
    body.as_bytes()[..pos]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

fn is_bracket(body: &str, tok: &Tok, bracket: &str) -> bool {
    matches!(tok, Tok::Text { text, range, .. }
        if text == bracket && &body[range.clone()] == bracket && !escaped(body, range.start))
}

/// Applies `[…]{.size-x}` spans (§5.1 step 3).
fn apply_size_spans(toks: &mut Vec<Tok>, body: &str) -> Res<()> {
    let mut containers: Vec<usize> = vec![0];
    let mut openers: Vec<(usize, usize)> = Vec::new();
    let mut remove = HashSet::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(_, id) => containers.push(*id),
            Tok::Close(_) => {
                containers.pop();
            }
            t if is_bracket(body, t, "[") => openers.push((i, *containers.last().unwrap())),
            t if is_bracket(body, t, "]") => {
                let here = *containers.last().unwrap();
                let Tok::Text { range, .. } = t else {
                    unreachable!()
                };
                let close_end = range.end;
                let attr = match toks.get(i + 1) {
                    Some(Tok::Text { range: next, .. })
                        if next.start == close_end && body[next.clone()].starts_with('{') =>
                    {
                        let src = &body[next.clone()];
                        let end = src.find('}').ok_or(Unsupported)?;
                        Some(src[1..end].to_string())
                    }
                    _ => None,
                };
                match attr {
                    None => {
                        if openers.last().is_some_and(|(_, c)| *c == here) {
                            openers.pop();
                        }
                    }
                    Some(attr) => {
                        let size = attr
                            .strip_prefix('.')
                            .and_then(Size::from_class)
                            .ok_or(Unsupported)?;
                        let (open, c) = openers.pop().ok_or(Unsupported)?;
                        if c != here {
                            return Err(Unsupported);
                        }
                        for tok in &mut toks[open + 1..i] {
                            if let Tok::Text { size: s, .. } = tok {
                                if *s != Size::Normal {
                                    return Err(Unsupported);
                                }
                                *s = size;
                            }
                        }
                        if !toks[open + 1..i]
                            .iter()
                            .any(|t| matches!(t, Tok::Text { text, .. } if !text.is_empty()))
                        {
                            return Err(Unsupported);
                        }
                        remove.insert(open);
                        remove.insert(i);
                        let skip = attr.len() + 2;
                        if let Some(Tok::Text { text, range, .. }) = toks.get_mut(i + 1) {
                            text.drain(..skip);
                            range.start += skip;
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let mut idx = 0;
    toks.retain(|_| {
        let keep = !remove.contains(&idx);
        idx += 1;
        keep
    });
    Ok(())
}

fn flatten(toks: &[Tok]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let (mut strong, mut emph) = (0usize, 0usize);
    let mut link: Vec<String> = Vec::new();
    for tok in toks {
        match tok {
            Tok::Open(Container::Strong, _) => strong += 1,
            Tok::Open(Container::Emphasis, _) => emph += 1,
            Tok::Open(Container::Link(h), _) => link.push(h.clone()),
            Tok::Close(Container::Strong) => strong -= 1,
            Tok::Close(Container::Emphasis) => emph -= 1,
            Tok::Close(Container::Link(_)) => {
                link.pop();
            }
            Tok::HardBreak => out.push(Inline::HardBreak),
            Tok::FootnoteRef(id) => out.push(Inline::FootnoteRef { id: id.clone() }),
            Tok::Text { text, size, .. } => {
                if text.is_empty() {
                    continue;
                }
                let marks = Marks {
                    bold: strong > 0,
                    italic: emph > 0,
                    size: *size,
                    link: link.last().map(|h| Link { href: h.clone() }),
                };
                push_text(&mut out, text, marks);
            }
        }
    }
    out
}

/// Appends text, merging with the previous run when the marks match.
pub(crate) fn push_text(out: &mut Vec<Inline>, text: &str, marks: Marks) {
    if let Some(Inline::Text {
        text: prev,
        marks: pm,
    }) = out.last_mut()
        && *pm == marks
    {
        prev.push_str(text);
        return;
    }
    out.push(Inline::Text {
        text: text.to_string(),
        marks,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(src: &str) -> Vec<Block> {
        parse(src).blocks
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

    fn is_raw(b: &Block, text: &str) -> bool {
        matches!(b, Block::Raw { text: t } if t == text)
    }

    #[test]
    fn paragraphs_and_headings() {
        assert_eq!(
            body("# One\n\n## Two\n\n### Three\n\nText\n"),
            vec![
                Block::Heading {
                    level: 1,
                    inlines: vec![t("One")]
                },
                Block::Heading {
                    level: 2,
                    inlines: vec![t("Two")]
                },
                Block::Heading {
                    level: 3,
                    inlines: vec![t("Three")]
                },
                para(vec![t("Text")]),
            ]
        );
    }

    #[test]
    fn unsupported_blocks_are_raw_byte_for_byte() {
        let src = "#### Four\n\nSetext\n===\n\n```\ncode\n```\n\n    indented\n\n<div>x</div>\n\n---\n\n| a | b |\n|---|---|\n";
        let blocks = body(src);
        let raws: Vec<_> = blocks
            .iter()
            .map(|b| match b {
                Block::Raw { text } => text.as_str(),
                _ => panic!("{b:?}"),
            })
            .collect();
        assert_eq!(
            raws,
            [
                "#### Four",
                "Setext\n===",
                "```\ncode\n```",
                "    indented",
                "<div>x</div>",
                "---",
                "| a | b |\n|---|---|"
            ]
        );
    }

    #[test]
    fn soft_line_breaks_make_a_paragraph_raw() {
        assert!(is_raw(&body("one\ntwo\n")[0], "one\ntwo"));
    }

    #[test]
    fn marks_flatten_into_runs() {
        assert_eq!(
            body("a **b *c*** d")[0],
            para(vec![
                t("a "),
                tm("b ", Marks::bold()),
                tm(
                    "c",
                    Marks {
                        bold: true,
                        italic: true,
                        ..Default::default()
                    }
                ),
                t(" d"),
            ])
        );
    }

    #[test]
    fn underscores_and_nested_emphasis_flatten() {
        assert_eq!(
            body("_a_ __b__ *a *b* c*")[0],
            para(vec![
                tm("a", Marks::italic()),
                t(" "),
                tm("b", Marks::bold()),
                t(" "),
                tm("a b c", Marks::italic()),
            ])
        );
    }

    #[test]
    fn size_spans() {
        assert_eq!(
            body("a [big **b**]{.size-xl} [s]{.size-sm}")[0],
            para(vec![
                t("a "),
                tm("big ", Marks::sized(Size::XLarge)),
                tm(
                    "b",
                    Marks {
                        bold: true,
                        size: Size::XLarge,
                        ..Default::default()
                    }
                ),
                t(" "),
                tm("s", Marks::sized(Size::Small)),
            ])
        );
    }

    #[test]
    fn escaped_brackets_are_not_spans() {
        assert_eq!(body("\\[x\\]{.size-lg}")[0], para(vec![t("[x]{.size-lg}")]));
        assert_eq!(
            body("a\\\\[b]{.size-sm}")[0],
            para(vec![t("a\\"), tm("b", Marks::sized(Size::Small))])
        );
    }

    #[test]
    fn invalid_spans_make_the_paragraph_raw() {
        for src in [
            "[x]{.size-md}",
            "[x]{.big}",
            "[x]{#id}",
            "x]{.size-lg}",
            "[[a]{.size-sm}]{.size-lg}",
            "[a **b]{.size-lg} c**",
            "[]{.size-lg}",
        ] {
            assert!(is_raw(&body(src)[0], src), "{src}");
        }
    }

    #[test]
    fn plain_brackets_stay_text() {
        assert_eq!(body("a [b] c [d")[0], para(vec![t("a [b] c [d")]));
    }

    #[test]
    fn links() {
        assert_eq!(
            body("[a](https://x.com) <https://y.com> <me@z.com> <mailto:me@z.com>")[0],
            para(vec![
                tm("a", Marks::link("https://x.com")),
                t(" "),
                tm("https://y.com", Marks::link("https://y.com")),
                t(" "),
                tm("me@z.com", Marks::link("mailto:me@z.com")),
                t(" "),
                tm("mailto:me@z.com", Marks::link("mailto:me@z.com")),
            ])
        );
    }

    #[test]
    fn touching_links_with_the_same_href_merge() {
        let u = "https://x.com";
        assert_eq!(
            body(&format!("[a]({u})[b]({u})"))[0],
            para(vec![tm("ab", Marks::link(u))])
        );
        assert_eq!(
            body(&format!("[a]({u})[[b]({u})]{{.size-lg}}"))[0],
            para(vec![
                tm("a", Marks::link(u)),
                tm(
                    "b",
                    Marks {
                        size: Size::Large,
                        ..Marks::link(u)
                    }
                ),
            ])
        );
    }

    #[test]
    fn unsupported_links_make_the_paragraph_raw() {
        for src in [
            "[see](../notes.md)",
            "[top](#intro)",
            "[x](javascript:alert(1))",
            "[x](JaVaScRiPt:alert(1))",
            "[x](&#106;avascript:alert(1))",
            "[x](file:///etc/passwd)",
            "[t](https://x.com \"Title\")",
            "[](https://x.com)",
            "![alt](https://x.com/a.png)",
            "[x][ref]\n\n[ref]: https://x.com",
        ] {
            assert!(matches!(body(src)[0], Block::Raw { .. }), "{src}");
        }
    }

    #[test]
    fn link_reference_definitions_are_kept_by_the_gap_check() {
        let blocks = body("Para one\n\n[ref]: https://x.com\n\nPara two\n");
        assert_eq!(blocks.len(), 3);
        assert!(is_raw(&blocks[1], "[ref]: https://x.com"));
        let two = body("[a]: https://x.com\n\n[b]: https://y.com\n");
        assert!(is_raw(&two[0], "[a]: https://x.com") && is_raw(&two[1], "[b]: https://y.com"));
    }

    #[test]
    fn definitions_inside_quotes_and_lists_make_them_raw() {
        assert!(matches!(
            body("> a\n>\n> [r]: https://x.com\n")[0],
            Block::Raw { .. }
        ));
        assert!(matches!(
            body("- a\n\n  [r]: https://x.com\n")[0],
            Block::Raw { .. }
        ));
    }

    #[test]
    fn quotes_and_attributions() {
        assert_eq!(
            body("> a\n>\n> b\n>\n> — *Name*\n")[0],
            Block::BlockQuote {
                blocks: vec![
                    Paragraph {
                        inlines: vec![t("a")]
                    },
                    Paragraph {
                        inlines: vec![t("b")]
                    },
                ],
                attribution: Some(vec![tm("Name", Marks::italic())]),
            }
        );
    }

    #[test]
    fn an_escaped_dash_is_not_an_attribution() {
        assert_eq!(
            body("> a\n>\n> &#x2014; b\n")[0],
            Block::BlockQuote {
                blocks: vec![
                    Paragraph {
                        inlines: vec![t("a")]
                    },
                    Paragraph {
                        inlines: vec![t("— b")]
                    },
                ],
                attribution: None,
            }
        );
    }

    #[test]
    fn unsupported_quotes_are_raw() {
        for src in ["> — Name", "> - a", "> > nested", "> # h"] {
            assert!(is_raw(&body(src)[0], src), "{src}");
        }
    }

    #[test]
    fn footnotes() {
        let doc = parse("A[^n] b[^2].\n\n[^2]: Two.\n\n[^N]: *One*\\\n    more\n");
        assert_eq!(
            doc.blocks,
            vec![para(vec![
                t("A"),
                Inline::FootnoteRef { id: "n".into() },
                t(" b"),
                Inline::FootnoteRef { id: "2".into() },
                t("."),
            ])]
        );
        assert_eq!(
            doc.footnotes,
            vec![
                Footnote {
                    id: "2".into(),
                    inlines: vec![t("Two.")]
                },
                Footnote {
                    id: "n".into(),
                    inlines: vec![tm("One", Marks::italic()), Inline::HardBreak, t("more")],
                },
            ]
        );
    }

    #[test]
    fn multi_paragraph_footnotes_are_raw_and_so_are_their_references() {
        let doc = parse("A[^1]\n\nB\n\n[^1]: one\n\n    two\n");
        assert!(doc.footnotes.is_empty());
        assert!(is_raw(&doc.blocks[0], "A[^1]"));
        assert_eq!(doc.blocks[1], para(vec![t("B")]));
        assert!(is_raw(&doc.blocks[2], "[^1]: one\n\n    two"));
    }

    #[test]
    fn duplicate_footnote_definitions_become_unreferenced_footnotes() {
        let doc = parse("A[^1]\n\n[^1]: one\n\n[^1]: two\n");
        assert_eq!(
            doc.blocks,
            vec![para(vec![t("A"), Inline::FootnoteRef { id: "1".into() }])]
        );
        assert_eq!(
            doc.footnotes,
            vec![
                Footnote {
                    id: "1".into(),
                    inlines: vec![t("one")]
                },
                Footnote {
                    id: "1~2".into(),
                    inlines: vec![t("two")]
                },
            ]
        );
    }

    #[test]
    fn empty_footnotes_are_kept() {
        let doc = parse("A[^1]\n\n[^1]:\n");
        assert_eq!(
            doc.footnotes,
            vec![Footnote {
                id: "1".into(),
                inlines: vec![]
            }]
        );
    }

    #[test]
    fn hard_breaks() {
        assert_eq!(
            body("a\\\nb  \nc")[0],
            para(vec![
                t("a"),
                Inline::HardBreak,
                t("b"),
                Inline::HardBreak,
                t("c")
            ])
        );
    }

    #[test]
    fn entities_and_escapes_decode() {
        assert_eq!(body("&copy; \\* \\&amp;")[0], para(vec![t("© * &amp;")]));
    }

    fn item(inlines: Vec<Inline>, sublist: Option<List>) -> ListItem {
        ListItem { inlines, sublist }
    }

    #[test]
    fn lists() {
        assert_eq!(
            body("7. a\n8. b\n   - c\n     1. d\n")[0],
            Block::List(List {
                ordered: true,
                start: 7,
                items: vec![
                    item(vec![t("a")], None),
                    item(
                        vec![t("b")],
                        Some(List {
                            ordered: false,
                            start: 1,
                            items: vec![item(
                                vec![t("c")],
                                Some(List {
                                    ordered: true,
                                    start: 1,
                                    items: vec![item(vec![t("d")], None)],
                                })
                            )],
                        })
                    ),
                ],
            })
        );
    }

    #[test]
    fn loose_lists_and_other_markers_are_read() {
        let expected = Block::List(List {
            ordered: false,
            start: 1,
            items: vec![item(vec![t("a")], None), item(vec![t("b")], None)],
        });
        assert_eq!(body("- a\n\n- b\n")[0], expected);
        assert_eq!(body("* a\n+ b\n"), vec![expected.clone()]);
        assert_eq!(
            body("1) a\n1) b\n")[0],
            Block::List(List {
                ordered: true,
                start: 1,
                items: vec![item(vec![t("a")], None), item(vec![t("b")], None)],
            })
        );
    }

    #[test]
    fn unsupported_lists_are_raw() {
        for src in [
            "- a\n\n  b",
            "- # h",
            "- > q",
            "- a\n  - b\n\n  c",
            "- [ ] task",
            "- [x] done",
            "-",
            "-\n  - b",
            "- a\n  - b\n    - c\n      - d\n        - e",
        ] {
            assert!(is_raw(&body(src)[0], src), "{src}");
        }
    }

    #[test]
    fn four_levels_are_allowed() {
        assert!(matches!(
            body("- a\n  - b\n    - c\n      - d")[0],
            Block::List(_)
        ));
    }

    #[test]
    fn crlf_and_bom_are_normalized() {
        let doc = parse("\u{feff}---\r\nid: a\r\n---\r\n\r\nHi\r\n");
        assert_eq!(doc.meta.id.as_deref(), Some("a"));
        assert_eq!(doc.blocks, vec![para(vec![t("Hi")])]);
    }

    #[test]
    fn invalid_front_matter_is_kept_in_the_body() {
        let doc = parse("---\nkey: [unclosed\n---\nHi\n");
        assert_eq!(doc.meta, Meta::default());
        assert!(matches!(doc.blocks[0], Block::Raw { .. }));
    }
}
