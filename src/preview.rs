//! The read-only preview pane: a small Markdown subset renderer.
//!
//! Sticky Pad stores plain Markdown, and the note file is always the source of truth.
//! gpui-kit 0.7.0's `Textarea` paints one flat string with no per-range
//! styling, so the formatted view is drawn from a second element instead.
//!
//! Supported, and nothing else:
//!
//! | Format | Source |
//! |---|---|
//! | bullet list | `- `, `* `, `+ `, or `1. ` at the line start |
//! | bold | `**text**` |
//! | highlight | `==text==` |
//! | underline | `<u>text</u>` |
//!
//! Every other byte renders as itself. A marker with no partner stays literal,
//! so the preview can never hide text the note file holds.

use std::ops::Range;

/// One inline format, as painted on a preview line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Highlight,
    Underline,
}

/// A preview line: the text to draw and the byte ranges to decorate.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Leading spaces of the source line, kept as a left margin.
    pub indent: usize,
    /// Text with every recognized marker stripped.
    pub text: String,
    /// Byte ranges into `text`, sorted and non-overlapping.
    pub marks: Vec<(Range<usize>, Mark)>,
}

/// Left margin per leading space, in pixels.
pub const INDENT_PX: f32 = 8.;

/// The glyph drawn for an unordered list item.
pub const BULLET: char = '\u{2022}';

/// Render `body` into preview lines.
pub fn parse(body: &str) -> Vec<Line> {
    body.lines().map(parse_line).collect()
}

fn parse_line(raw: &str) -> Line {
    let indent = raw.len() - raw.trim_start_matches([' ', '\t']).len();
    let rest = &raw[indent..];
    let (consumed, marker) = list_marker(rest).unwrap_or((0, String::new()));
    let (mut text, mut marks) = inline(&rest[consumed..]);
    if !marker.is_empty() {
        // The marker goes in front of every mark, so shift them along.
        marks = marks
            .into_iter()
            .map(|(range, mark)| {
                (marker.len() + range.start..marker.len() + range.end, mark)
            })
            .collect();
        text.insert_str(0, &marker);
    }
    Line {
        indent,
        text,
        marks,
    }
}

/// The list marker at the start of `line`.
///
/// Returns the bytes it consumes and the text to draw in their place, which
/// keeps the numbering the user wrote while normalizing `-`, `*`, and `+` to
/// one bullet.
fn list_marker(line: &str) -> Option<(usize, String)> {
    for unordered in ["- ", "* ", "+ "] {
        if line.starts_with(unordered) {
            return Some((2, format!("{BULLET} ")));
        }
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 && line[digits..].starts_with(". ") {
        return Some((digits + 2, line[..digits + 2].to_string()));
    }
    None
}

/// Strip inline markers from `line`, recording where each format applies.
fn inline(line: &str) -> (String, Vec<(Range<usize>, Mark)>) {
    const PAIRS: [(&str, &str, Mark); 3] = [
        ("**", "**", Mark::Bold),
        ("==", "==", Mark::Highlight),
        ("<u>", "</u>", Mark::Underline),
    ];

    let mut text = String::with_capacity(line.len());
    let mut marks = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let Some((open, close, mark)) = PAIRS
            .iter()
            .find(|(open, _, _)| rest.starts_with(open))
            .copied()
        else {
            // No marker here: take one whole character so a multi-byte glyph is
            // never split.
            let taken = rest
                .char_indices()
                .nth(1)
                .map_or(rest.len(), |(ix, _)| ix);
            text.push_str(&rest[..taken]);
            rest = &rest[taken..];
            continue;
        };
        let after = &rest[open.len()..];
        // An empty run is not a format, so `****` renders as four stars.
        let Some(end) = after.find(close).filter(|end| *end > 0) else {
            text.push_str(open);
            rest = after;
            continue;
        };
        let start = text.len();
        text.push_str(&after[..end]);
        marks.push((start..text.len(), mark));
        rest = &after[end + close.len()..];
    }
    (text, marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_of(body: &str) -> Line {
        parse(body).pop().unwrap()
    }

    /// The source with every marker this renderer claims taken out.
    fn strip_markers(source: &str) -> String {
        source
            .replace("**", "")
            .replace("==", "")
            .replace("<u>", "")
            .replace("</u>", "")
    }

    #[test]
    fn plain_text_passes_through_untouched() {
        assert_eq!(
            line_of("just a note"),
            Line {
                indent: 0,
                text: "just a note".into(),
                marks: vec![],
            }
        );
    }

    #[test]
    fn bold_is_stripped_and_marked() {
        let line = line_of("buy **milk** today");
        assert_eq!(line.text, "buy milk today");
        assert_eq!(line.marks, vec![(4..8, Mark::Bold)]);
    }

    #[test]
    fn highlight_is_stripped_and_marked() {
        let line = line_of("==now== later");
        assert_eq!(line.text, "now later");
        assert_eq!(line.marks, vec![(0..3, Mark::Highlight)]);
    }

    #[test]
    fn underline_is_stripped_and_marked() {
        let line = line_of("a <u>sub</u> b");
        assert_eq!(line.text, "a sub b");
        assert_eq!(line.marks, vec![(2..5, Mark::Underline)]);
    }

    #[test]
    fn marks_stay_sorted_and_disjoint_across_one_line() {
        let line = line_of("**a** ==b== <u>c</u> **d**");
        assert_eq!(line.text, "a b c d");
        assert_eq!(
            line.marks,
            vec![
                (0..1, Mark::Bold),
                (2..3, Mark::Highlight),
                (4..5, Mark::Underline),
                (6..7, Mark::Bold),
            ]
        );
    }

    #[test]
    fn bullet_marker_is_normalized() {
        for source in ["- milk", "* milk", "+ milk"] {
            let line = line_of(source);
            assert_eq!(
                line.text,
                format!("{BULLET} milk"),
                "source was {source:?}"
            );
            assert!(line.marks.is_empty());
        }
    }

    #[test]
    fn ordered_marker_keeps_its_number() {
        assert_eq!(line_of("1. milk").text, "1. milk");
        assert_eq!(line_of("12. milk").text, "12. milk");
    }

    #[test]
    fn a_dash_without_a_space_is_not_a_bullet() {
        assert_eq!(line_of("-5 degrees").text, "-5 degrees");
    }

    #[test]
    fn a_formatted_bullet_shifts_its_marks() {
        let line = line_of("- **milk**");
        // The bullet is three bytes plus a space, so the run moves by four.
        assert_eq!(line.text, format!("{BULLET} milk"));
        assert_eq!(line.marks, vec![(4..8, Mark::Bold)]);
        assert_eq!(&line.text[4..8], "milk");
    }

    #[test]
    fn nesting_keeps_the_leading_indent() {
        let line = line_of("  - milk");
        assert_eq!(line.indent, 2);
        assert_eq!(line.text, format!("{BULLET} milk"));
    }

    #[test]
    fn an_unmatched_marker_stays_literal() {
        for source in ["2 ** 3", "a == b", "**unclosed", "<u>dangling"] {
            assert_eq!(line_of(source).text, source, "source was {source:?}");
        }
    }

    #[test]
    fn an_empty_run_is_not_a_format() {
        assert_eq!(line_of("a **** b").text, "a **** b");
        assert_eq!(line_of("a ==== b").text, "a ==== b");
        assert_eq!(line_of("a <u></u> b").text, "a <u></u> b");
    }

    #[test]
    fn multi_byte_text_keeps_its_boundaries() {
        let line = line_of("caf\u{e9} **cr\u{e8}me**");
        assert_eq!(line.text, "caf\u{e9} cr\u{e8}me");
        let (range, mark) = line.marks.first().unwrap();
        assert_eq!(*mark, Mark::Bold);
        assert!(line.text.is_char_boundary(range.start));
        assert!(line.text.is_char_boundary(range.end));
        assert_eq!(&line.text[range.clone()], "cr\u{e8}me");
    }

    #[test]
    fn marks_inside_a_bullet_keep_their_own_text() {
        let line = line_of("- ==urgent== call");
        assert_eq!(line.text, format!("{BULLET} urgent call"));
        assert_eq!(line.marks, vec![(4..10, Mark::Highlight)]);
        assert_eq!(&line.text[4..10], "urgent");
    }

    #[test]
    fn blank_lines_survive_as_blank_lines() {
        let lines = parse("one\n\ntwo\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "");
        assert_eq!(lines[2].text, "two");
    }

    #[test]
    fn an_empty_note_has_no_lines() {
        assert!(parse("").is_empty());
    }

    #[test]
    fn each_marker_leaves_exactly_the_text_around_it() {
        let bullet = format!("{BULLET} ");
        assert_eq!(line_of("- **bread**").text, format!("{bullet}bread"));
        assert_eq!(line_of("2 **x**").text, "2 x");
        let nested = line_of("  - ==y==");
        assert_eq!(nested.text, format!("{bullet}y"));
        assert_eq!(nested.indent, 2, "the indent lives on the line, not the text");
        assert_eq!(line_of("- <u>z</u>!").text, format!("{bullet}z!"));
    }

    #[test]
    fn nothing_but_the_markers_is_dropped() {
        // Strip every inline marker this renderer claims from both sides. What
        // is left has to be identical, or the preview would hide note text.
        const SOURCES: [&str; 5] = [
            "a **b** c ==d== e <u>f</u> g",
            "buy **milk**, ==eggs==, and <u>ham</u>",
            "caf\u{e9} **cr\u{e8}me** \u{2713} ==\u{2265} 3==",
            "unmatched ** and == and <u> stay put",
            "**** and ==== and <u></u>",
        ];
        for source in SOURCES {
            let rendered: String = parse(source)
                .iter()
                .map(|line| format!("{}{}", " ".repeat(line.indent), line.text))
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(strip_markers(&rendered), strip_markers(source), "{source:?}");
        }
    }
}
