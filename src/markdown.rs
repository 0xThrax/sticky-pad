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
//! | bullet list | `- `, `* `, `+ `, `1. `, or `1) `, after optional leading spaces or a tab |
//! | task list | `- [ ] ` and `- [x] `, the checked body struck through |
//! | heading | one to six `#` at the line start, then a space |
//! | fenced code | a line of three or more backticks, to the closing fence |
//! | bold | `**text**` or `__text__` |
//! | italic | `*text*` or `_text_` at a word boundary |
//! | highlight | `==text==` at a word boundary |
//! | strikethrough | `~~text~~` at a word boundary |
//! | underline | `<u>text</u>` |
//! | code | `` `text` ``, drawn as a tinted span |
//!
//! Link and autolink destinations (`[label](url)`, `<scheme:...>`) are skipped
//! whole, so the punctuation inside a URL is never read as a marker. A
//! backslash escapes the next marker byte, so `\*x\*` stays literal.
//!
//! Every other byte renders as itself. A marker with no partner stays literal,
//! so the inline view can never hide text the note file holds. An open code
//! fence never closes on its own: it runs to the end of the note rather than
//! reverting the lines under it to formatted text.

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
    /// The subset of [`Self::markers`] that are list or task markers, indent
    /// included. Unlike the inline delimiters and heading hashes, these stay
    /// faded but visible even off the caret's block: a marker drawn fully
    /// transparent leaves an indent with no bullet glyph, because the editor
    /// cannot substitute a rendered `\u{2022}`.
    pub list_markers: Vec<Range<usize>>,
}

/// Find every marker and formatted content range in `source`.
///
/// Lines inside a fenced code block produce nothing: a fence marker is not a
/// heading, its body is not parsed for inline formatting, and no list marker is
/// reported there. An open fence with no close keeps the block open to the end
/// of the note.
pub fn parse(source: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut fence: Option<usize> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let text = line.strip_suffix('\n').unwrap_or(line);
        let inside = fence.is_some();
        step_fence(&mut fence, text);
        // Skip the opening fence, the body, and the closing fence: only a line
        // that both starts and ends outside a fence is parsed.
        if !inside && fence.is_none() {
            parse_line(line, offset, &mut parsed);
        }
        offset += line.len();
    }
    parsed
}

/// Whether the line that starts at `line_start` in `source` sits inside a
/// fenced code block opened earlier and not yet closed.
pub fn in_fence(source: &str, line_start: usize) -> bool {
    let mut fence: Option<usize> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        if offset >= line_start {
            break;
        }
        step_fence(&mut fence, line.strip_suffix('\n').unwrap_or(line));
        offset += line.len();
    }
    fence.is_some()
}

/// Move an open-fence state (`Some(backtick count)`) past one line.
pub(crate) fn step_fence(fence: &mut Option<usize>, text: &str) {
    match *fence {
        Some(len) => {
            if fence_close(text, len) {
                *fence = None;
            }
        }
        None => {
            if let Some(len) = fence_open(text) {
                *fence = Some(len);
            }
        }
    }
}

/// The source byte ranges of the blocks that `selection` touches.
///
/// A block is one heading, one paragraph (a run of consecutive plain lines), or
/// one list item; a blank line and a fenced-code line each stand alone. The pad
/// shares this with the highlighter so a marker is drawn only while the caret or
/// selection is in the same block: a collapsed caret touches its own block, and
/// a selection touches every block it covers. Wrapped visual lines belong to the
/// logical line that produced them, so a wrapped paragraph stays one block.
pub fn blocks_touched(source: &str, selection: &Range<usize>) -> Vec<Range<usize>> {
    let blocks = blocks(source);
    let mut touched = Vec::new();
    if selection.is_empty() {
        let at = selection.start.min(source.len());
        for block in &blocks {
            if block.start <= at && at < block.end {
                touched.push(block.clone());
                return touched;
            }
        }
        // The caret is after the last line's newline: reveal the last block.
        if let Some(last) = blocks.last() {
            touched.push(last.clone());
        }
    } else {
        for block in &blocks {
            if block.start < selection.end && selection.start < block.end {
                touched.push(block.clone());
            }
        }
    }
    touched
}

/// Top-level block byte ranges of `source`, in source order.
pub(crate) fn blocks(source: &str) -> Vec<Range<usize>> {
    let mut blocks: Vec<Range<usize>> = Vec::new();
    let mut paragraph: Option<Range<usize>> = None;
    let mut fence: Option<usize> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let span = offset..offset + line.len();
        offset += line.len();
        let text = line.strip_suffix('\n').unwrap_or(line);
        let inside = fence.is_some();
        step_fence(&mut fence, text);
        let fenced = inside || fence.is_some();
        let plain = !fenced
            && heading_marker(text).is_none()
            && list_prefix(text).is_none()
            && !text.trim().is_empty();
        if plain {
            paragraph = Some(match paragraph {
                Some(run) => run.start..span.end,
                None => span,
            });
        } else {
            if let Some(run) = paragraph.take() {
                blocks.push(run);
            }
            blocks.push(span);
        }
    }
    if let Some(run) = paragraph {
        blocks.push(run);
    }
    blocks
}

/// The backtick count of an opening code fence at the start of `text`, if any.
/// A fence opens on three or more backticks after optional whitespace.
///
/// A backtick fence's info string cannot hold a backtick, as in CommonMark, so
/// a line like ```` ```npm install``` ```` is inline code, not a fence.
fn fence_open(text: &str) -> Option<usize> {
    let trimmed = text.trim_start();
    let ticks = trimmed.bytes().take_while(|b| *b == b'`').count();
    (ticks >= 3 && !trimmed[ticks..].contains('`')).then_some(ticks)
}

/// Whether `text` closes a fence opened with `open` backticks: at least as many
/// backticks after optional whitespace, and nothing but whitespace after them.
fn fence_close(text: &str, open: usize) -> bool {
    let trimmed = text.trim_start();
    let ticks = trimmed.bytes().take_while(|b| *b == b'`').count();
    ticks >= open && trimmed[ticks..].trim().is_empty()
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
        parsed.list_markers.push(base..base + marker_len);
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
pub fn heading_marker(text: &str) -> Option<usize> {
    let hashes = text.bytes().take_while(|b| *b == b'#').count().min(6);
    (hashes > 0 && text[hashes..].starts_with(' ')).then_some(hashes + 1)
}

/// The bytes a list marker occupies, leading whitespace included, if the line
/// starts with one.
fn list_marker(text: &str) -> Option<usize> {
    list_prefix(text).map(|(indent, marker, _)| indent.len() + marker.len())
}

/// The list marker for the line that starts at `line_start` in `source`, or
/// `None` when that line sits inside a fenced code block.
///
/// [`list_prefix`] reads one line, so it cannot know the block it belongs to;
/// this entry point carries the fence state the editor needs when Enter would
/// otherwise continue a list inside a fence.
pub fn list_prefix_at(source: &str, line_start: usize) -> Option<(String, String, String)> {
    if in_fence(source, line_start) {
        return None;
    }
    let line = source[line_start..].split('\n').next().unwrap_or_default();
    list_prefix(line)
}

/// Split a list item into its leading indent, its marker, and the marker the
/// next line should start with.
///
/// The marker is the whole token the line opens with, such as `- `, `3. `,
/// `3) `, `- [ ] `, or `- [x] `. The next marker continues the list: a bullet
/// repeats, a number counts up and keeps its `. ` or `) ` separator, and a
/// checked task becomes unchecked. Leading spaces and tabs are skipped, so an
/// indented or tab-indented bullet is still recognized. Returns `None` when the
/// line is not a list item.
pub fn list_prefix(line: &str) -> Option<(String, String, String)> {
    let indent_len = line
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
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
    if digits > 0 && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
        let marker = rest[..digits + 2].to_string();
        let separator = &rest[digits..digits + 1];
        let number: u64 = rest[..digits].parse().unwrap_or(0);
        return Some((
            indent,
            marker,
            format!("{}{separator} ", number.saturating_add(1)),
        ));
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
/// so `` `my_var_name` `` keeps its underscores. A link destination and an
/// autolink are skipped whole for the same reason, and a backslash escapes the
/// marker after it. `_`, `*`, `==`, `~~`, and `__` only format at a word
/// boundary, so `my_var_name`, URLs, and `2 * 3 * 4` stay literal.
fn parse_inline(text: &str, base: usize, parsed: &mut Parsed) {
    let mut stack: Vec<Open> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        // A backslash keeps the next marker literal, so `\*x\*` is not italic.
        if text[i..].starts_with('\\')
            && let Some(c) = text[i + 1..].chars().next()
            && is_escaped_marker(c)
        {
            i += 1 + c.len_utf8();
            continue;
        }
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
        // An autolink `<scheme:...>` or `<user@host>` is one opaque span.
        if text[i..].starts_with('<')
            && let Some(len) = autolink_len(&text[i..])
        {
            i += len;
            continue;
        }
        // A link destination `](url)` is opaque; the label before it is parsed
        // as ordinary text.
        if text[i..].starts_with(']')
            && text[i + 1..].starts_with('(')
            && let Some(close) = link_destination_end(&text[i + 1..])
        {
            i += 1 + close + 1;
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

/// Whether a backslash before `c` escapes it from inline parsing.
fn is_escaped_marker(c: char) -> bool {
    matches!(
        c,
        '*' | '_' | '`' | '~' | '=' | '<' | '>' | '[' | ']' | '(' | ')' | '\\'
    )
}

/// The byte length of an autolink at the start of `text` (`<scheme:...>` or
/// `<user@host>`), both angle brackets included, or `None` when `text` does not
/// open one. The tag `u` in `<u>text</u>` has neither `:` nor `@`, so it stays
/// the underline marker.
fn autolink_len(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('<')?;
    let end = rest.find('>')?;
    let inner = &rest[..end];
    if inner.is_empty() || inner.chars().any(char::is_whitespace) {
        return None;
    }
    (inner.contains(':') || inner.contains('@')).then_some(1 + end + 1)
}

/// The byte offset of the `)` that closes a link destination starting at the
/// `(` that opens `text`, counting balanced parentheses inside the URL.
fn link_destination_end(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (ix, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(ix);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether a word character (letter, digit, or underscore) sits at a boundary.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether a delimiter token may open a run, from the characters around it.
///
/// `_`, `__`, `==`, and `~~` need a word boundary so identifiers,
/// comparisons, and arithmetic stay literal. `*` (and `**`) needs a non-space
/// after it, so `2 * 3` keeps its asterisks. Every other token is always
/// allowed to open.
fn delimiter_opens(token: &str, prev: Option<char>, next: Option<char>) -> bool {
    match token {
        "_" | "__" | "==" | "~~" => {
            !prev.is_some_and(is_word) && next.is_some_and(|c| !c.is_whitespace())
        }
        "*" | "**" => next.is_some_and(|c| !c.is_whitespace()),
        _ => true,
    }
}

/// Whether a delimiter token may close a run, the mirror of [`delimiter_opens`].
fn delimiter_closes(token: &str, prev: Option<char>, next: Option<char>) -> bool {
    match token {
        "_" | "__" | "==" | "~~" => {
            !next.is_some_and(is_word) && prev.is_some_and(|c| !c.is_whitespace())
        }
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
/// and `__` win over `*` and `_`.
fn symmetric(text: &str) -> Option<(Mark, usize)> {
    const TOKENS: [(&str, Mark); 6] = [
        ("**", Mark::Bold),
        ("__", Mark::Bold),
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
    fn a_backtick_line_with_a_closing_run_is_inline_code_not_a_fence() {
        let source = "```npm install```\n- **buy milk**\n";
        assert!(!in_fence(source, source.find("- ").unwrap()));
        assert!(
            marks_of(source).iter().any(|(_, mark)| *mark == Mark::Bold),
            "the next line still gets its bold"
        );
        assert!(
            in_fence("```rust\nlet x = 1;\n", 8),
            "a real fence still opens"
        );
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

    #[test]
    fn probe_code_fence_contents_are_not_formatted() {
        let source = "```\n# comment\n_x_ and **bold**\n- item\n```\n";
        let parsed = parse(source);
        assert!(
            parsed.content.is_empty(),
            "a fence body is literal text: {parsed:?}"
        );
        assert!(
            parsed.markers.is_empty(),
            "no marker, heading, or list byte is faded in a fence: {parsed:?}"
        );
    }

    #[test]
    fn probe_parsing_resumes_after_a_closed_fence() {
        let source = "```\ncode\n```\n**bold**\n";
        assert_eq!(marks_of(source), vec![(15..19, Mark::Bold)]);
        assert_eq!(markers_of(source), vec![13..15, 19..21]);
    }

    #[test]
    fn probe_unterminated_fence_keeps_the_block_open() {
        let source = "```\n# title\nnot _italic_\n";
        let parsed = parse(source);
        assert!(parsed.content.is_empty(), "source was {source:?}");
        assert!(parsed.markers.is_empty(), "source was {source:?}");
    }

    #[test]
    fn probe_list_prefix_is_none_inside_a_fence() {
        // `- item` on line 2 is fenced; `- real` on line 4 is not.
        let source = "```\n- item\n```\n- real\n";
        assert_eq!(list_prefix_at(source, 4), None, "bullet inside a fence");
        assert_eq!(
            list_prefix_at(source, 15),
            Some(("".into(), "- ".into(), "- ".into())),
            "bullet after the fence still continues"
        );
    }

    #[test]
    fn probe_comparisons_and_arithmetic_stay_literal() {
        for source in ["a == b and c == d", "x ~~ y ~~ z", "2 == 3", "10 ~~ 4"] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
        assert_eq!(marks_of("==now=="), vec![(2..5, Mark::Highlight)]);
        assert_eq!(marks_of("~~gone~~"), vec![(2..6, Mark::Strikethrough)]);
    }

    #[test]
    fn probe_link_and_autolink_urls_are_not_parsed() {
        for source in [
            "[label](https://a.com/_x_)",
            "<https://a.com/_x_>",
            "see [label](https://a.com/_x_) ok",
        ] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
        // The label before the destination is still parsed for formatting.
        assert_eq!(marks_of("[**b**](u)"), vec![(3..4, Mark::Bold)]);
    }

    #[test]
    fn probe_double_underscore_is_strong() {
        assert_eq!(marks_of("__strong__"), vec![(2..8, Mark::Bold)]);
        assert_eq!(markers_of("__strong__"), vec![0..2, 8..10]);
    }

    #[test]
    fn probe_stacked_emphasis_stays_literal() {
        for source in ["***both***", "**bold *italic**"] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
    }

    #[test]
    fn probe_backslash_escapes_keep_markers_literal() {
        for source in [
            "\\*not italic\\*",
            "\\_not italic\\_",
            "\\`not code\\`",
            "\\==not highlight\\==",
            "\\~~not strike~~",
        ] {
            let parsed = parse(source);
            assert!(parsed.content.is_empty(), "source was {source:?}");
            assert!(parsed.markers.is_empty(), "source was {source:?}");
        }
        // An escaped opener does not pair with a later real closer.
        assert_eq!(marks_of("\\*x\\* *y*"), vec![(7..8, Mark::Italic)]);
    }

    #[test]
    fn probe_tab_indent_and_paren_number_are_lists() {
        assert_eq!(
            list_prefix("\t- item"),
            Some(("\t".into(), "- ".into(), "- ".into()))
        );
        assert_eq!(
            list_prefix("1) item"),
            Some(("".into(), "1) ".into(), "2) ".into()))
        );
        assert_eq!(
            list_prefix("\t2) item"),
            Some(("\t".into(), "2) ".into(), "3) ".into()))
        );
        assert_eq!(
            list_prefix("3. x"),
            Some(("".into(), "3. ".into(), "4. ".into())),
            "the dot form still counts up"
        );
        // A number with no separator space is not a list.
        assert_eq!(list_prefix("1)item"), None);
        assert_eq!(list_prefix("not a list"), None);
    }

    #[test]
    fn list_markers_are_also_reported_as_the_always_visible_subset() {
        let bullet = parse("- **milk**");
        assert!(bullet.list_markers.contains(&(0..2)));
        assert!(bullet.markers.contains(&(0..2)));
        // The inline delimiters of the same line are not list markers.
        assert!(!bullet.list_markers.contains(&(2..4)));
        let task = parse("- [x] done");
        assert_eq!(task.list_markers, vec![0..6]);
        // A heading hash is a marker, but never a list marker.
        let heading = parse("# Title");
        assert_eq!(heading.markers, vec![0..1]);
        assert!(heading.list_markers.is_empty());
    }

    #[test]
    fn probe_blocks_split_headings_paragraphs_and_lists() {
        let source = "# Title\npara one\nstill one\n- item\n\npara two\n";
        assert_eq!(
            blocks(source),
            vec![0..8, 8..27, 27..34, 34..35, 35..44],
            "a heading, one two-line paragraph, a list item, a blank, and a paragraph"
        );
    }

    #[test]
    fn probe_blocks_touched_expands_a_caret_and_spans_a_selection() {
        let source = "a\nb\n\n- c\n";
        assert_eq!(
            blocks_touched(source, &(1..1)),
            vec![0..4],
            "a caret in a paragraph touches its two lines"
        );
        assert_eq!(
            blocks_touched(source, &(6..6)),
            vec![5..9],
            "a caret in a list item touches only that line"
        );
        assert_eq!(
            blocks_touched(source, &(1..6)),
            vec![0..4, 4..5, 5..9],
            "a selection touches every block it covers"
        );
        // A fence line stands alone and its contents are never parsed.
        let fenced = "```\n- not a list\n```\n- real\n";
        assert_eq!(
            blocks_touched(fenced, &(0..0)),
            vec![0..4],
            "a caret on the opening fence touches only that fence line"
        );
        assert_eq!(
            blocks_touched(fenced, &(23..23)),
            vec![21..28],
            "the line after the closing fence is a real list item"
        );
    }
}
