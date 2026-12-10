//! The sticky-note palette: pale paper yellow with dark ink on top.
//!
//! The pad is one window in one process, so these colors are the app's own
//! theme rather than a system-wide change. [`apply`] edits the global `Theme`
//! once at startup so the kit's `Textarea` picks up the same ink, caret, and
//! selection the pad itself paints.

use gpui_kit::Hsla;
use gpui_kit::component::Theme;
use gpui_kit::rgb;

/// Paper. A pale, warm yellow, not the neon of a bright sticky pad.
pub const PAPER: u32 = 0xf7_f1_d5;
/// Body ink. A very dark warm brown-black, readable on [`PAPER`].
pub const INK: u32 = 0x30_2e_26;
/// Secondary ink for counters and hints.
pub const MUTED_INK: u32 = 0x6f_68_55;
/// Mark background for `==highlight==`. Deeper than the paper so it reads.
pub const HIGHLIGHT: u32 = 0xed_d9_8a;
/// Hairline around the requested formatting panel.
pub const RULE: u32 = 0xd9_d0_b2;
/// Warning ink for a failed save. A dark red that reads on [`PAPER`].
pub const WARNING: u32 = 0x8f_30_2b;

/// [`PAPER`] as a gpui color.
pub fn paper() -> Hsla {
    rgb(PAPER).into()
}

/// [`INK`] as a gpui color.
pub fn ink() -> Hsla {
    rgb(INK).into()
}

/// [`MUTED_INK`] as a gpui color.
pub fn muted_ink() -> Hsla {
    rgb(MUTED_INK).into()
}

/// [`HIGHLIGHT`] as a gpui color.
pub fn highlight() -> Hsla {
    rgb(HIGHLIGHT).into()
}

/// A separate tint for literal code, distinct from highlighted prose.
pub fn code() -> Hsla {
    rgb(0xea_e3_c9).into()
}

/// [`RULE`] as a gpui color.
pub fn rule() -> Hsla {
    rgb(RULE).into()
}

/// [`WARNING`] as a gpui color.
pub fn warning() -> Hsla {
    rgb(WARNING).into()
}

/// A quiet selection wash with readable text.
pub fn selection() -> Hsla {
    rgb(0xdc_d2_ae).into()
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
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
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
            assert!(
                c.b < 0.9,
                "{hex:#010x} is bright enough to read as neon: {c:?}"
            );
            // Yellow, not green or blue.
            assert!(
                c.r >= c.g && c.g > c.b,
                "{hex:#010x} does not read as yellow: {c:?}"
            );
        }
    }
    #[test]
    fn palette_keeps_body_and_secondary_text_legible() {
        for hex in [INK, MUTED_INK, WARNING] {
            let contrast = (luma(PAPER) + 0.05) / (luma(hex) + 0.05);
            assert!(contrast >= 4.5, "{hex:#08x} contrast is {contrast}");
        }
    }
}
