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
//! | bullet list | `- `, `* `, `+ `, or `1. `, after optional leading spaces |
//! | task list | `- [ ] ` and `- [x] `, the checked body struck through |
//! | heading | one to six `#` at the line start, then a space |
//! | bold | `**text**` |
//! | italic | `*text*` or `_text_` at a word boundary |
//! | highlight | `==text==` |
//! | strikethrough | `~~text~~` |
//! | underline | `<u>text</u>` |
//! | code | `` `text` ``, drawn as a tinted span |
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
    /// A `` `code span` `` body, drawn with a light tint.
    Code,
    /// The body of a checked task `- [x] `, drawn muted and struck through.
    Done,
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
        if checked_task(&text[..marker_len]) {
            parsed
                .content
                .push((base + marker_len..base + text.len(), Mark::Done));
        }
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

/// The bytes a list marker occupies, leading spaces included, if the line
/// starts with one.
fn list_marker(text: &str) -> Option<usize> {
    list_prefix(text).map(|(indent, marker, _)| indent.len() + marker.len())
}

/// Split a list item into its leading indent, its marker, and the marker the
/// next line should start with.
///
/// The marker is the whole token the line opens with, such as `- `, `3. `,
/// `- [ ] `, or `- [x] `. The next marker continues the list: a bullet repeats,
/// a number counts up, and a checked task becomes unchecked. Leading spaces are
/// skipped, so an indented bullet is still recognized. Returns `None` when the
/// line is not a list item.
pub fn list_prefix(line: &str) -> Option<(String, String, String)> {
    let indent_len = line.bytes().take_while(|b| *b == b' ').count();
    let indent = line[..indent_len].to_string();
    let rest = &line[indent_len..];

    for bullet in ["- ", "* ", "+ "] {
        let Some(after) = rest.strip_prefix(bullet) else {
            continue;
        };
        if after.starts_with("[ ] ") {
            let marker = format!("{bullet}[ ] ");
            return Some((indent, marker.clone(), marker));
        }
        if after.starts_with("[x] ") || after.starts_with("[X] ") {
            let marker = format!("{bullet}{}", &after[..4]);
            let next = format!("{bullet}[ ] ");
            return Some((indent, marker, next));
        }
        return Some((indent, bullet.to_string(), bullet.to_string()));
    }

    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && rest[digits..].starts_with(". ") {
        let marker = rest[..digits + 2].to_string();
        let number: u64 = rest[..digits].parse().unwrap_or(0);
        return Some((indent, marker, format!("{}. ", number.saturating_add(1))));
    }
    None
}

/// Whether a list marker carries a checked task box.
fn checked_task(marker: &str) -> bool {
    marker.ends_with("[x] ") || marker.ends_with("[X] ")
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
///
/// A backtick span is copied out whole, before any delimiter inside it is read,
/// so `` `my_var_name` `` keeps its underscores. `_` and `*` only format at a
/// word boundary, so `my_var_name`, URLs, and `2 * 3 * 4` stay literal.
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
        if text[i..].starts_with('`') {
            if let Some(offset) = text[i + 1..].find('`') {
                let close_at = i + 1 + offset;
                if close_at > i + 1 {
                    parsed
                        .content
                        .push((base + i + 1..base + close_at, Mark::Code));
                }
                parsed.markers.push(base + i..base + i + 1);
                parsed.markers.push(base + close_at..base + close_at + 1);
                i = close_at + 1;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some((mark, len)) = symmetric(&text[i..]) {
            let token = &text[i..i + len];
            let prev = text[..i].chars().next_back();
            let next = text[i + len..].chars().next();
            let closes = delimiter_closes(token, prev, next);
            if closes && stack.last().is_some_and(|open| open.mark == mark) {
                close(&mut stack, base + i, len, parsed);
            } else if delimiter_opens(token, prev, next) {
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

/// Whether a word character (letter, digit, or underscore) sits at a boundary.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether a delimiter token may open a run, from the characters around it.
///
/// `_` needs a word boundary so identifiers stay literal. `*` (and `**`) needs
/// a non-space after it, so `2 * 3` keeps its asterisks. Every other token is
/// always allowed to open.
fn delimiter_opens(token: &str, prev: Option<char>, next: Option<char>) -> bool {
    match token {
        "_" => !prev.is_some_and(is_word) && next.is_some_and(|c| !c.is_whitespace()),
        "*" | "**" => next.is_some_and(|c| !c.is_whitespace()),
        _ => true,
    }
}

/// Whether a delimiter token may close a run, the mirror of [`delimiter_opens`].
fn delimiter_closes(token: &str, prev: Option<char>, next: Option<char>) -> bool {
    match token {
        "_" => !next.is_some_and(is_word) && prev.is_some_and(|c| !c.is_whitespace()),
        "*" | "**" => prev.is_some_and(|c| !c.is_whitespace()),
        _ => true,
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

    #[test]
    fn code_spans_are_tinted_and_hide_their_inner_markers() {
        let source = "`my_var_name`";
        assert_eq!(marks_of(source), vec![(1..12, Mark::Code)]);
        assert_eq!(markers_of(source), vec![0..1, 12..13]);
        assert_eq!(&source[1..12], "my_var_name");
    }

    #[test]
    fn an_unclosed_backtick_stays_literal() {
        assert!(parse("`open").content.is_empty());
        assert!(parse("`open").markers.is_empty());
    }

    #[test]
    fn underscore_emphasis_needs_a_word_boundary() {
        for source in ["my_var_name", "a_b_c", "see https://x.com/a_b_c"] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
        assert_eq!(marks_of("_ital_ ok"), vec![(1..5, Mark::Italic)]);
    }

    #[test]
    fn asterisk_emphasis_needs_non_space_neighbours() {
        for source in ["2 * 3 * 4", "a * b", "5 * 6"] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
        assert_eq!(marks_of("*ital* ok"), vec![(1..5, Mark::Italic)]);
    }

    #[test]
    fn an_indented_bullet_is_still_a_bullet() {
        let parsed = parse("  - sub item");
        assert!(parsed.content.is_empty());
        assert_eq!(parsed.markers, vec![0..4]);
        assert_eq!(marks_of("  - **sub**"), vec![(6..9, Mark::Bold)]);
    }

    #[test]
    fn task_markers_draw_a_checkbox() {
        let open = parse("- [ ] buy milk");
        assert!(open.content.is_empty(), "an unchecked box is not styled");
        assert_eq!(open.markers, vec![0..6]);

        let done = parse("- [x] buy milk");
        assert_eq!(done.markers, vec![0..6]);
        assert_eq!(done.content, vec![(6..14, Mark::Done)]);
    }

    #[test]
    fn list_prefix_reports_indent_marker_and_next() {
        assert_eq!(
            list_prefix("- milk"),
            Some(("".into(), "- ".into(), "- ".into()))
        );
        assert_eq!(
            list_prefix("3. x"),
            Some(("".into(), "3. ".into(), "4. ".into()))
        );
        assert_eq!(
            list_prefix("- [x] x"),
            Some(("".into(), "- [x] ".into(), "- [ ] ".into()))
        );
        assert_eq!(
            list_prefix("- [ ] x"),
            Some(("".into(), "- [ ] ".into(), "- [ ] ".into()))
        );
        assert_eq!(
            list_prefix("  * sub"),
            Some(("  ".into(), "* ".into(), "* ".into()))
        );
        assert_eq!(list_prefix("plain line"), None);
        assert_eq!(list_prefix("# heading"), None);
    }
}
