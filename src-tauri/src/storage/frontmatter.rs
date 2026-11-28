//! YAML front matter: split, parse and canonical output (Phase 1 spec §4.2).

use super::ast::{ExtraKey, Meta};
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::TScalarStyle;
use yaml_rust2::{Yaml, YamlLoader};

/// Known keys, in the order they're written.
pub const KNOWN_KEYS: [&str; 6] = ["id", "title", "font", "size", "created", "last_device"];

/// The front matter block at the start of a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Split<'a> {
    /// The YAML between the delimiters, if the file has a valid front matter block.
    pub yaml: Option<&'a str>,
    /// Byte offset of the YAML inside the source.
    pub yaml_start: usize,
    /// Byte offset where the Markdown body starts.
    pub body_start: usize,
}

/// Finds a `---` … `---` (or `...`) block at the very start of `source`.
pub fn split(source: &str) -> Split<'_> {
    let none = Split {
        yaml: None,
        yaml_start: 0,
        body_start: 0,
    };
    let Some(first_end) = source.find('\n') else {
        return none;
    };
    if source[..first_end].trim_end() != "---" {
        return none;
    }
    let yaml_start = first_end + 1;
    let mut pos = yaml_start;
    while pos <= source.len() {
        let end = source[pos..].find('\n').map_or(source.len(), |i| pos + i);
        let line = source[pos..end].trim_end();
        if line == "---" || line == "..." {
            let body_start = (end + 1).min(source.len());
            return Split {
                yaml: Some(&source[yaml_start..pos]),
                yaml_start,
                body_start,
            };
        }
        if end == source.len() {
            break;
        }
        pos = end + 1;
    }
    none
}

/// yaml-rust2 numbers lines from 1.
const LINE_BASE: usize = 1;

/// One top-level `key: value` entry and the lines it spans.
struct Segment {
    key: String,
    first_line: usize,
    /// The value's scalar text and whether it was a plain (unquoted) scalar.
    scalar: Option<(String, bool)>,
}

/// Top-level entries of a YAML mapping, or `None` if the YAML isn't a valid mapping.
fn segments(yaml: &str) -> Option<Vec<Segment>> {
    let mut parser = Parser::new_from_str(yaml);
    let mut next = || parser.next_token().ok();
    let (Event::StreamStart, _) = next()? else {
        return None;
    };
    match next()?.0 {
        Event::StreamEnd => return Some(Vec::new()),
        Event::DocumentStart => {}
        _ => return None,
    }
    match next()?.0 {
        Event::MappingStart(..) => {}
        // An empty document, or one holding only comments.
        Event::Scalar(ref s, TScalarStyle::Plain, ..) if s.is_empty() => {
            return Some(Vec::new());
        }
        _ => return None,
    }
    let mut out = Vec::new();
    loop {
        let (event, marker) = next()?;
        let key = match event {
            Event::MappingEnd => break,
            Event::Scalar(key, ..) => key,
            _ => return None,
        };
        let (value, _) = next()?;
        let scalar = match value {
            Event::Scalar(v, style, ..) => Some((v, style == TScalarStyle::Plain)),
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                skip_node(&mut next)?;
                None
            }
            Event::Alias(..) => None,
            _ => return None,
        };
        out.push(Segment {
            key,
            first_line: marker.line(),
            scalar,
        });
    }
    match next()?.0 {
        Event::DocumentEnd => {}
        _ => return None,
    }
    match next()?.0 {
        Event::StreamEnd => Some(out),
        _ => None,
    }
}

fn skip_node(
    next: &mut impl FnMut() -> Option<(Event, yaml_rust2::scanner::Marker)>,
) -> Option<()> {
    let mut depth = 1;
    while depth > 0 {
        match next()?.0 {
            Event::MappingStart(..) | Event::SequenceStart(..) => depth += 1,
            Event::MappingEnd | Event::SequenceEnd => depth -= 1,
            Event::StreamEnd => return None,
            _ => {}
        }
    }
    Some(())
}

/// The source text of each segment, by line. Lines before the first key join the first segment.
fn segment_sources(yaml: &str, segs: &[Segment]) -> Vec<String> {
    let lines: Vec<&str> = yaml.split_inclusive('\n').collect();
    segs.iter()
        .enumerate()
        .map(|(i, seg)| {
            let from = if i == 0 {
                0
            } else {
                seg.first_line - LINE_BASE
            };
            let to = segs
                .get(i + 1)
                .map_or(lines.len(), |n| n.first_line - LINE_BASE)
                .min(lines.len());
            let text: String = lines[from.min(to)..to].concat();
            text.replace('\r', "").trim_end().to_string()
        })
        .collect()
}

fn is_null(scalar: &str, plain: bool) -> bool {
    plain && matches!(scalar, "" | "~" | "null" | "Null" | "NULL")
}

/// Parses front matter YAML into `Meta`. `None` if it isn't a valid mapping.
pub fn parse(yaml: &str) -> Option<Meta> {
    let segs = segments(yaml)?;
    let sources = segment_sources(yaml, &segs);
    let mut meta = Meta::default();
    for (seg, source) in segs.iter().zip(sources) {
        let text = seg
            .scalar
            .as_ref()
            .filter(|(v, plain)| !is_null(v, *plain))
            .map(|(v, _)| v.clone());
        let taken = match seg.key.as_str() {
            "id" => set_once(&mut meta.id, text),
            "title" => set_once(&mut meta.title, text),
            "font" => set_once(&mut meta.font, text),
            "created" => set_once(&mut meta.created, text),
            "last_device" => set_once(&mut meta.last_device, text),
            "size" => {
                let n = seg
                    .scalar
                    .as_ref()
                    .filter(|(_, plain)| *plain)
                    .and_then(|(v, _)| v.parse::<u32>().ok());
                set_once(&mut meta.size, n)
            }
            _ => false,
        };
        if !taken {
            meta.extra.push(ExtraKey {
                key: seg.key.clone(),
                source,
            });
        }
    }
    Some(meta)
}

fn set_once<T>(slot: &mut Option<T>, value: Option<T>) -> bool {
    if slot.is_some() || value.is_none() {
        return false;
    }
    *slot = value;
    true
}

/// Writes `meta` as a front matter block, or nothing if it's empty.
pub fn serialize(meta: &Meta) -> String {
    let size = meta.size.map(|s| s.to_string());
    let mut lines: Vec<String> = [
        ("id", meta.id.as_deref().map(scalar)),
        ("title", meta.title.as_deref().map(scalar)),
        ("font", meta.font.as_deref().map(scalar)),
        ("size", size),
        ("created", meta.created.as_deref().map(scalar)),
        ("last_device", meta.last_device.as_deref().map(scalar)),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|v| format!("{key}: {v}")))
    .collect();
    for extra in &meta.extra {
        if is_set(meta, &extra.key) {
            continue;
        }
        let source = extra.source.trim_end();
        if !source.is_empty() {
            lines.push(source.to_string());
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::from("---\n");
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str("---\n");
    out
}

fn is_set(meta: &Meta, key: &str) -> bool {
    match key {
        "id" => meta.id.is_some(),
        "title" => meta.title.is_some(),
        "font" => meta.font.is_some(),
        "size" => meta.size.is_some(),
        "created" => meta.created.is_some(),
        "last_device" => meta.last_device.is_some(),
        _ => false,
    }
}

/// A YAML scalar that reads back as exactly `value`: plain when that works, else double-quoted.
pub fn scalar(value: &str) -> String {
    let reads_back = |candidate: &str| {
        YamlLoader::load_from_str(&format!("k: {candidate}\n"))
            .ok()
            .and_then(|docs| docs.into_iter().next())
            .is_some_and(|doc| doc["k"] == Yaml::String(value.to_string()))
    };
    let plain_ok = !value.is_empty()
        && value.trim() == value
        && !value.chars().any(|c| c.is_control())
        && !value.starts_with([
            '\'', '"', '#', '-', '?', ':', '[', '{', '!', '&', '*', '|', '>', '%', '@', '`', ',',
        ])
        && !value.contains(" #")
        && !value.contains(": ")
        && !value.ends_with(':');
    if plain_ok && reads_back(value) {
        return value.to_string();
    }
    let mut quoted = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => quoted.push_str(&format!("\\u{:04X}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Sets the `id` in a file's front matter, changing nothing else (spec §7.3).
pub fn set_id(source: &str, id: &str) -> String {
    set_key(source, "id", id)
}

/// Sets the `title` in a file's front matter, changing nothing else (Phase 2 §4.2).
pub fn set_title(source: &str, title: &str) -> String {
    set_key(source, "title", title)
}

/// Replaces `key`'s entry, or inserts it after the known keys that come before it.
fn set_key(source: &str, key: &str, value: &str) -> String {
    let (bom, rest) = match source.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", source),
    };
    let line = format!("{key}: {}\n", scalar(value));
    let sp = split(rest);
    let segs = sp.yaml.and_then(segments);
    let (Some(yaml), Some(segs)) = (sp.yaml, segs) else {
        return format!("{bom}---\n{line}---\n\n{rest}");
    };
    let lines: Vec<&str> = yaml.split_inclusive('\n').collect();
    let start_of = |i: usize| -> usize {
        segs.get(i)
            .map_or(lines.len(), |s| s.first_line - LINE_BASE)
            .min(lines.len())
    };
    let mut out = String::with_capacity(source.len() + line.len());
    out.push_str(bom);
    out.push_str(&rest[..sp.yaml_start]);
    match segs.iter().position(|s| s.key == key) {
        None => {
            let earlier: Vec<&str> = KNOWN_KEYS
                .iter()
                .take_while(|k| **k != key)
                .copied()
                .collect();
            let at = segs
                .iter()
                .rposition(|s| earlier.contains(&s.key.as_str()))
                .map_or(0, |i| start_of(i + 1));
            out.push_str(&lines[..at].concat());
            out.push_str(&line);
            out.push_str(&lines[at..].concat());
        }
        Some(i) => {
            out.push_str(&lines[..start_of(i)].concat());
            out.push_str(&line);
            out.push_str(&lines[start_of(i + 1)..].concat());
        }
    }
    out.push_str(&rest[sp.yaml_start + yaml.len()..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta_of(yaml: &str) -> Meta {
        parse(yaml).expect("valid front matter")
    }

    #[test]
    fn splits_front_matter_from_the_body() {
        let src = "---\nid: a\n---\n\nBody\n";
        let sp = split(src);
        assert_eq!(sp.yaml, Some("id: a\n"));
        assert_eq!(&src[sp.body_start..], "\nBody\n");
    }

    #[test]
    fn accepts_dots_as_the_closing_delimiter() {
        assert_eq!(split("---\nid: a\n...\nx").yaml, Some("id: a\n"));
    }

    #[test]
    fn no_front_matter_without_both_delimiters() {
        assert_eq!(split("# Title\n").yaml, None);
        assert_eq!(split("---\nid: a\n").yaml, None);
        assert_eq!(split("--- x\nid: a\n---\n").yaml, None);
        assert_eq!(split("").yaml, None);
    }

    #[test]
    fn empty_front_matter_is_valid() {
        let sp = split("---\n---\nx");
        assert_eq!(sp.yaml, Some(""));
        assert_eq!(parse("").unwrap(), Meta::default());
    }

    #[test]
    fn reads_known_keys() {
        let m = meta_of(
            "id: 7c1e\ntitle: On Walking\nfont: literata\nsize: 18\ncreated: 2026-11-27T16:40:00-06:00\nlast_device: 3f0b\n",
        );
        assert_eq!(m.id.as_deref(), Some("7c1e"));
        assert_eq!(m.title.as_deref(), Some("On Walking"));
        assert_eq!(m.font.as_deref(), Some("literata"));
        assert_eq!(m.size, Some(18));
        assert_eq!(m.created.as_deref(), Some("2026-11-27T16:40:00-06:00"));
        assert_eq!(m.last_device.as_deref(), Some("3f0b"));
        assert!(m.extra.is_empty());
    }

    #[test]
    fn keeps_unknown_keys_as_source_in_order() {
        let m = meta_of("tags:\n  - a\n  - b\nid: x\nmood: calm # note\n");
        assert_eq!(m.id.as_deref(), Some("x"));
        assert_eq!(
            m.extra,
            vec![
                ExtraKey {
                    key: "tags".into(),
                    source: "tags:\n  - a\n  - b".into()
                },
                ExtraKey {
                    key: "mood".into(),
                    source: "mood: calm # note".into()
                },
            ]
        );
    }

    #[test]
    fn keeps_invalid_known_values_as_they_are() {
        let m = meta_of("size: big\ntitle:\n  - a\nfont: comic-sans\n");
        assert_eq!(m.size, None);
        assert_eq!(m.title, None);
        assert_eq!(m.font.as_deref(), Some("comic-sans"));
        let keys: Vec<_> = m.extra.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["size", "title"]);
        assert_eq!(
            serialize(&m),
            "---\nfont: comic-sans\nsize: big\ntitle:\n  - a\n---\n"
        );
    }

    #[test]
    fn quoted_numbers_in_size_are_invalid() {
        assert_eq!(meta_of("size: \"18\"\n").size, None);
    }

    #[test]
    fn rejects_yaml_that_isnt_a_mapping() {
        assert!(parse("- a\n- b\n").is_none());
        assert!(parse("just text\n").is_none());
        assert!(parse("a: [1,\n").is_none());
    }

    #[test]
    fn writes_known_keys_in_order_then_extras() {
        let m = meta_of("mood: calm\nsize: 18\ntitle: T\nid: x\n");
        assert_eq!(
            serialize(&m),
            "---\nid: x\ntitle: T\nsize: 18\nmood: calm\n---\n"
        );
    }

    #[test]
    fn writes_nothing_for_empty_meta() {
        assert_eq!(serialize(&Meta::default()), "");
    }

    #[test]
    fn quotes_scalars_only_when_needed() {
        assert_eq!(scalar("On Walking"), "On Walking");
        assert_eq!(
            scalar("2026-11-27T16:40:00-06:00"),
            "2026-11-27T16:40:00-06:00"
        );
        assert_eq!(scalar("1984"), "\"1984\"");
        assert_eq!(scalar("true"), "\"true\"");
        assert_eq!(scalar("null"), "\"null\"");
        assert_eq!(scalar("Note: this"), "\"Note: this\"");
        assert_eq!(scalar("- list"), "\"- list\"");
        assert_eq!(scalar(" padded"), "\" padded\"");
        assert_eq!(scalar("say \"hi\""), "say \"hi\"");
        assert_eq!(scalar("\"hi\""), "\"\\\"hi\\\"\"");
        assert_eq!(scalar("a # b"), "\"a # b\"");
        assert_eq!(scalar(""), "\"\"");
        assert_eq!(scalar("Ünïcødé — ok"), "Ünïcødé — ok");
    }

    #[test]
    fn titles_round_trip_through_quoting() {
        for title in [
            "1984",
            "a: b",
            "#hash",
            "x\ty",
            "'single'",
            "back\\slash",
            "~",
            "[x]",
        ] {
            let m = Meta {
                title: Some(title.into()),
                ..Default::default()
            };
            let out = serialize(&m);
            let sp = split(&out);
            assert_eq!(
                parse(sp.yaml.unwrap()).unwrap().title.as_deref(),
                Some(title),
                "{out}"
            );
        }
    }

    #[test]
    fn duplicate_known_keys_keep_the_first() {
        let m = meta_of("id: a\nid: b\n");
        assert_eq!(m.id.as_deref(), Some("a"));
        assert_eq!(m.extra.len(), 1);
        assert_eq!(serialize(&m), "---\nid: a\n---\n");
    }

    #[test]
    fn set_id_inserts_a_line_and_keeps_everything_else() {
        let src = "---\ntitle: T # keep me\ntags: [a]\n---\nBody  \n";
        assert_eq!(
            set_id(src, "abc"),
            "---\nid: abc\ntitle: T # keep me\ntags: [a]\n---\nBody  \n"
        );
    }

    #[test]
    fn set_id_creates_front_matter() {
        assert_eq!(set_id("Body\n", "abc"), "---\nid: abc\n---\n\nBody\n");
        assert_eq!(set_id("", "abc"), "---\nid: abc\n---\n\n");
    }

    #[test]
    fn set_id_replaces_an_existing_id() {
        let src = "---\ntitle: T\nid: old\nfont: inter\n---\nx";
        assert_eq!(
            set_id(src, "new"),
            "---\ntitle: T\nid: new\nfont: inter\n---\nx"
        );
    }

    #[test]
    fn set_id_keeps_a_byte_order_mark_first() {
        assert_eq!(set_id("\u{feff}x", "a"), "\u{feff}---\nid: a\n---\n\nx");
    }

    #[test]
    fn set_title_replaces_only_the_title_line() {
        let src = "---\nid: a\ntitle: Old # c\ntags: [a]\n---\n* not canonical  \n";
        assert_eq!(
            set_title(src, "New: name"),
            "---\nid: a\ntitle: \"New: name\"\ntags: [a]\n---\n* not canonical  \n"
        );
    }

    #[test]
    fn set_title_goes_after_the_id_when_missing() {
        let src = "---\nid: a\nfont: inter\n---\nx\n";
        assert_eq!(
            set_title(src, "T"),
            "---\nid: a\ntitle: T\nfont: inter\n---\nx\n"
        );
        assert_eq!(
            set_title("---\nfont: inter\n---\nx", "T"),
            "---\ntitle: T\nfont: inter\n---\nx"
        );
        assert_eq!(set_title("x\n", "T"), "---\ntitle: T\n---\n\nx\n");
    }

    #[test]
    fn set_title_reads_back() {
        for title in [
            "Plain",
            "With: colon",
            "# hash",
            "  spaced  ",
            "Ünïcode — dash",
        ] {
            let out = set_title("---\nid: a\n---\nBody\n", title);
            let yaml = split(&out).yaml.unwrap();
            assert_eq!(meta_of(yaml).title.as_deref(), Some(title), "{title:?}");
        }
    }
}
