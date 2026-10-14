//! The sticky-note palette: pale paper yellow with dark ink on top.
//!
//! The pad is one window in one process, so these colors are the app's own
//! theme rather than a system-wide change. [`apply`] edits the global `Theme`
//! once at startup so the kit's `Textarea` picks up the same ink, caret, and
//! selection the pad itself paints.

use gpui_kit::Hsla;
use gpui_kit::component::Theme;
use gpui_kit::{rgb, rgba};

/// Paper. A pale, warm yellow, not the neon of a bright sticky pad.
pub const PAPER: u32 = 0xfe_f3_b3;
/// Body ink. A very dark warm brown-black, readable on [`PAPER`].
pub const INK: u32 = 0x2f_2a_14;
/// Secondary ink for counters and hints.
pub const MUTED_INK: u32 = 0x6b_60_38;
/// Mark background for `==highlight==`. Deeper than the paper so it reads.
pub const HIGHLIGHT: u32 = 0xf7_d1_5c;
/// Hairline under the formatting bar.
pub const RULE: u32 = 0xe0_d0_80;
/// Warning ink for a failed save. A dark red that reads on [`PAPER`].
pub const WARNING: u32 = 0xa8_2a_1e;

pub fn paper() -> Hsla {
    rgb(PAPER).into()
}

pub fn ink() -> Hsla {
    rgb(INK).into()
}

pub fn muted_ink() -> Hsla {
    rgb(MUTED_INK).into()
}

pub fn highlight() -> Hsla {
    rgb(HIGHLIGHT).into()
}

pub fn rule() -> Hsla {
    rgb(RULE).into()
}

pub fn warning() -> Hsla {
    rgb(WARNING).into()
}

/// A translucent ink wash, so selected text keeps its glyphs.
pub fn selection() -> Hsla {
    rgba(0x3d_2f_0d_80).into()
}

/// Install the sticky-note palette on the global theme.
///
/// Only the roles the pad paints are touched: the note background, the ink the
/// `Textarea` draws with, its caret, and the selection wash. Everything else
/// stays on whatever theme is active.
pub fn apply(cx: &mut gpui_kit::App) {
    Theme::update(cx, |theme| {
        theme.background = paper();
        theme.foreground = ink();
        theme.muted_foreground = muted_ink();
        theme.input = paper();
        theme.border = rule();
        theme.caret = ink();
        theme.selection = selection();
    });
}

/// Relative luminance of a palette entry, for the contrast assertions below.
#[cfg(test)]
fn luma(hex: u32) -> f32 {
    let c = rgb(hex);
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};

    use super::*;

    #[gpui_kit::test]
    fn apply_paints_paper_and_ink_on_the_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            apply(cx);

            let theme = cx.theme();
            assert_eq!(theme.background, paper());
            assert_eq!(theme.foreground, ink());
            assert_eq!(theme.muted_foreground, muted_ink());
            assert_eq!(theme.caret, ink());
        });
    }

    #[test]
    fn ink_is_much_darker_than_the_paper() {
        assert!(
            luma(PAPER) - luma(INK) > 0.6,
            "ink {INK:#010x} is too close to paper {PAPER:#010x} for readable body text"
        );
    }

    #[test]
    fn highlight_sits_between_the_paper_and_the_ink() {
        assert!(luma(HIGHLIGHT) < luma(PAPER));
        assert!(
            luma(HIGHLIGHT) - luma(INK) > 0.4,
            "a highlighted run must stay legible against its own background"
        );
    }

    #[test]
    fn palette_is_paper_yellow_not_neon() {
        let paper = rgb(PAPER);
        let mean = (paper.r + paper.g + paper.b) / 3.;
        assert!(mean > 0.8, "paper is too dark to be a note: {paper:?}");
        for hex in [PAPER, HIGHLIGHT] {
            let c = rgb(hex);
            // Not neon: a paper wash keeps its blue channel well below full,
            // where a neon sticky pad drives every channel to the top.
            assert!(c.b < 0.8, "{hex:#010x} is bright enough to read as neon: {c:?}");
            // Yellow, not green or blue.
            assert!(
                c.r >= c.g && c.g > c.b,
                "{hex:#010x} does not read as yellow: {c:?}"
            );
        }
    }
}
