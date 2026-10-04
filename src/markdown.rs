//! The Markdown subset Sticky Pad draws inline while editing.
//!
//! Sticky Pad stores plain Markdown, and the note file is always the source of
//! truth. gpui-kit 0.7.0's `Textarea` paints one flat string with no per-range
//! styling, so the pad edits through the code editor's run highlighter instead:
//! this module finds the marker byte ranges to fade and the content byte ranges
//! to style, all in source offsets. The highlighter turns these into
//! [`gpui::HighlightStyle`] runs; nothing here knows about gpui.
//!
//! Supported, and nothing else:
//!
//! | Format | Source |
//! |---|---|
//! | bullet list | `- `, `* `, `+ `, or `1. ` at the line start |
//! | heading | one to six `#` at the line start, then a space |
//! | bold | `**text**` |
//! | italic | `*text*` or `_text_` |
//! | highlight | `==text==` |
//! | strikethrough | `~~text~~` |
//! | underline | `<u>text</u>` |
//!
//! Every other byte renders as itself. A marker with no partner stays literal,
//! so the inline view can never hide text the note file holds.

use std::ops::Range;

/// One inline format this module recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Highlight,
    Strikethrough,
    Heading,
}

/// The markup found in one source string.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    /// Content byte ranges to style, in source order.
    pub content: Vec<(Range<usize>, Mark)>,
    /// Block and inline marker byte ranges to fade, in source order.
    pub markers: Vec<Range<usize>>,
}

/// Find every marker and formatted content range in `source`.
pub fn parse(source: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        parse_line(line, offset, &mut parsed);
        offset += line.len();
    }
    parsed
}

/// Parse one line, which may or may not end in `\n`, starting at `base`.
fn parse_line(line: &str, base: usize, parsed: &mut Parsed) {
    let text = line.strip_suffix('\n').unwrap_or(line);

    if let Some(marker_len) = heading_marker(text) {
        parsed.markers.push(base..base + marker_len - 1);
        parsed
            .content
            .push((base + marker_len..base + text.len(), Mark::Heading));
        parse_inline(&text[marker_len..], base + marker_len, parsed);
        return;
    }

    if let Some(marker_len) = list_marker(text) {
        parsed.markers.push(base..base + marker_len);
        parse_inline(&text[marker_len..], base + marker_len, parsed);
        return;
    }

    parse_inline(text, base, parsed);
}

/// The bytes a heading marker occupies, `#`s plus the space, if the line starts
/// with one. At most six `#` count, matching Markdown.
fn heading_marker(text: &str) -> Option<usize> {
    let hashes = text.bytes().take_while(|b| *b == b'#').count().min(6);
    (hashes > 0 && text[hashes..].starts_with(' ')).then_some(hashes + 1)
}

/// The bytes a list marker occupies, if the line starts with one.
fn list_marker(text: &str) -> Option<usize> {
    if text.starts_with("- ") || text.starts_with("* ") || text.starts_with("+ ") {
        return Some(2);
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && text[digits..].starts_with(". ")).then_some(digits + 2)
}

/// An open inline marker waiting for its partner.
struct Open {
    mark: Mark,
    /// Source offset just past the opening marker.
    content_start: usize,
    /// Source range of the opening marker.
    marker: Range<usize>,
}

/// Walk one line's inline markers with a small stack, so nested runs such as
/// `**bold _italic_**` close in the right order. An opener with no partner is
/// left alone: its bytes stay unstyled and literal.
fn parse_inline(text: &str, base: usize, parsed: &mut Parsed) {
    let mut stack: Vec<Open> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with("</u>") {
            if stack
                .last()
                .is_some_and(|open| open.mark == Mark::Underline)
            {
                close(&mut stack, base + i, 4, parsed);
            }
            i += 4;
            continue;
        }
        if text[i..].starts_with("<u>") {
            stack.push(Open {
                mark: Mark::Underline,
                content_start: base + i + 3,
                marker: base + i..base + i + 3,
            });
            i += 3;
            continue;
        }
        if let Some((mark, len)) = symmetric(&text[i..]) {
            if stack.last().is_some_and(|open| open.mark == mark) {
                close(&mut stack, base + i, len, parsed);
            } else {
                stack.push(Open {
                    mark,
                    content_start: base + i + len,
                    marker: base + i..base + i + len,
                });
            }
            i += len;
            continue;
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Pop the matching opener and record its content and both markers.
fn close(stack: &mut Vec<Open>, close_start: usize, close_len: usize, parsed: &mut Parsed) {
    let open = stack
        .pop()
        .expect("close is only called with a match on top");
    if open.content_start < close_start {
        parsed
            .content
            .push((open.content_start..close_start, open.mark));
    }
    parsed.markers.push(open.marker);
    parsed.markers.push(close_start..close_start + close_len);
}

/// A symmetric open/close token at the front of `text`, longest first so `**`
/// wins over `*`.
fn symmetric(text: &str) -> Option<(Mark, usize)> {
    const TOKENS: [(&str, Mark); 5] = [
        ("**", Mark::Bold),
        ("~~", Mark::Strikethrough),
        ("==", Mark::Highlight),
        ("*", Mark::Italic),
        ("_", Mark::Italic),
    ];
    TOKENS
        .iter()
        .find(|(token, _)| text.starts_with(token))
        .map(|(token, mark)| (*mark, token.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks_of(source: &str) -> Vec<(Range<usize>, Mark)> {
        parse(source).content
    }

    fn markers_of(source: &str) -> Vec<Range<usize>> {
        parse(source).markers
    }

    #[test]
    fn plain_text_has_no_marks() {
        assert_eq!(marks_of("just a note"), Vec::new());
        assert_eq!(markers_of("just a note"), Vec::<Range<usize>>::new());
    }

    #[test]
    fn bold_content_and_markers_are_found() {
        let source = "buy **milk** today";
        assert_eq!(marks_of(source), vec![(6..10, Mark::Bold)]);
        assert_eq!(markers_of(source), vec![4..6, 10..12]);
        assert_eq!(&source[6..10], "milk");
    }

    #[test]
    fn italic_reads_both_markers() {
        assert_eq!(marks_of("an _aside_ here"), vec![(4..9, Mark::Italic)]);
        assert_eq!(marks_of("an *aside* here"), vec![(4..9, Mark::Italic)]);
    }

    #[test]
    fn highlight_underline_and_strikethrough_are_found() {
        assert_eq!(marks_of("==now=="), vec![(2..5, Mark::Highlight)]);
        assert_eq!(marks_of("<u>sub</u>"), vec![(3..6, Mark::Underline)]);
        assert_eq!(marks_of("~~gone~~"), vec![(2..6, Mark::Strikethrough)]);
    }

    #[test]
    fn nested_runs_close_in_order() {
        let source = "**bold _italic_**";
        let marks = marks_of(source);
        assert_eq!(
            marks,
            vec![(8..14, Mark::Italic), (2..15, Mark::Bold)],
            "inner italic closes before the outer bold"
        );
    }

    #[test]
    fn unmatched_markers_stay_literal() {
        for source in ["2 ** 3", "a == b", "**unclosed", "<u>dangling", "_open"] {
            let parsed = parse(source);
            // No content is styled, and no marker bytes are faded.
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
    }

    #[test]
    fn an_empty_run_is_not_a_format() {
        assert!(parse("a **** b").content.is_empty());
        assert!(parse("a ==== b").content.is_empty());
        assert!(parse("a <u></u> b").content.is_empty());
    }

    #[test]
    fn heading_marks_the_line_and_fades_the_hashes() {
        let source = "# Title";
        assert_eq!(marks_of(source), vec![(2..7, Mark::Heading)]);
        assert_eq!(markers_of(source), vec![0..1]);
    }

    #[test]
    fn a_hash_without_a_space_is_plain() {
        assert!(parse("#hashtag").content.is_empty());
        assert!(parse("#hashtag").markers.is_empty());
    }

    #[test]
    fn list_markers_are_faded_and_do_not_ask_for_italic() {
        for source in ["- milk", "* milk", "+ milk", "3. milk"] {
            let parsed = parse(source);
            assert!(
                parsed.content.is_empty(),
                "a bullet body is plain text: {source:?}"
            );
            assert_eq!(parsed.markers.len(), 1, "source was {source:?}");
        }
        assert_eq!(markers_of("- milk"), vec![0..2]);
        assert_eq!(markers_of("3. milk"), vec![0..3]);
    }

    #[test]
    fn a_bullet_body_can_still_be_bold() {
        let source = "- **milk**";
        assert_eq!(marks_of(source), vec![(4..8, Mark::Bold)]);
        assert_eq!(markers_of(source), vec![0..2, 2..4, 8..10]);
    }

    #[test]
    fn offsets_are_absolute_across_lines() {
        let source = "one\ntwo **three**\n";
        // "two " is 4 bytes past the first newline-free prefix "one\n" (4).
        assert_eq!(marks_of(source), vec![(10..15, Mark::Bold)]);
    }

    #[test]
    fn multi_byte_text_keeps_its_boundaries() {
        let source = "caf\u{e9} **cr\u{e8}me**";
        let marks = marks_of(source);
        assert_eq!(marks.len(), 1);
        let (range, mark) = &marks[0];
        assert_eq!(*mark, Mark::Bold);
        assert_eq!(&source[range.clone()], "cr\u{e8}me");
    }

    #[test]
    fn blank_lines_produce_nothing() {
        assert_eq!(parse("one\n\ntwo\n"), Parsed::default());
    }
}
