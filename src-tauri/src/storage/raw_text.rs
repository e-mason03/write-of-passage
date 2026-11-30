//! "Convert to paragraph" for raw blocks (Phase 2 spec §2.3): the text of a raw
//! block with its formatting stripped, one string per paragraph.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

pub fn raw_to_paragraphs(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_code = false;
    let flush = |current: &mut String, out: &mut Vec<String>| {
        let text = current.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push(text);
        }
        current.clear();
    };
    // Tables and strikethrough are Raw in the editor; recognize them here so their markup goes.
    let options = super::parse::options() | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Text(t) if in_code => {
                for line in t.lines() {
                    current.push_str(line);
                    flush(&mut current, &mut out);
                }
            }
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                current.push_str(&t)
            }
            Event::SoftBreak | Event::HardBreak => current.push(' '),
            Event::FootnoteReference(_) | Event::TaskListMarker(_) => {}
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut current, &mut out);
                in_code = true;
            }
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Start(Tag::TableCell) => current.push(' '),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableRow
                | TagEnd::TableHead
                | TagEnd::FootnoteDefinition,
            ) => flush(&mut current, &mut out),
            Event::Start(Tag::Item) => flush(&mut current, &mut out),
            _ => {}
        }
    }
    flush(&mut current, &mut out);
    if out.is_empty() {
        // Only HTML or a comment: keep the words rather than lose them.
        out = source
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_link_text_and_drops_the_link() {
        assert_eq!(
            raw_to_paragraphs("See [the notes](../notes.md) and *this*.\n"),
            ["See the notes and this."]
        );
    }

    #[test]
    fn one_paragraph_per_block_and_line_of_code() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n\n```\nfn x()\n  y\n```\n\n#### Deep\n";
        assert_eq!(
            raw_to_paragraphs(src),
            ["a b", "1 2", "fn x()", "y", "Deep"]
        );
    }

    #[test]
    fn joins_wrapped_lines() {
        assert_eq!(
            raw_to_paragraphs("A paragraph wrapped\nat eighty columns.\n"),
            ["A paragraph wrapped at eighty columns."]
        );
    }

    #[test]
    fn list_items_become_paragraphs() {
        assert_eq!(
            raw_to_paragraphs("- [ ] task one\n- [x] task two\n"),
            ["task one", "task two"]
        );
    }

    #[test]
    fn html_only_keeps_its_text() {
        assert_eq!(raw_to_paragraphs("<!-- a note -->\n"), ["<!-- a note -->"]);
    }
}
