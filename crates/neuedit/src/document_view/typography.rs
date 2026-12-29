//! How rendered Markdown is set, for Japanese first: its characters fill their squares, so
//! that lines need more room between them than Latin ones, and fewer characters each.
//!
//! The gaps must keep their order for the parts of a text to be seen: between lines,
//! between paragraphs, above a heading.
//!
//! The measures are those at the default text size. `scale` is how many times as large the text
//! is set to be: what belongs to the text goes with it, and the room around it does not.

use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::*;

/// The widest the text gets: 47 characters. Books have about 40; tables and code, which
/// share the width, need more.
const COLUMN: Pixels = px(760.);
/// The least room at the sides, in a narrow window.
const MIN_SIDE: Pixels = px(24.);
/// Room below the tab bar and above the status line. It does not scroll with the text, so
/// a long text is cut off at it: little enough not to look like a band.
const TOP: Pixels = px(24.);
const BOTTOM: Pixels = px(16.);
const TEXT_SIZE: Pixels = px(16.);
const LINE_HEIGHT: f32 = 1.75;
/// In rems, which are 16 pixels.
const PARAGRAPH_GAP: f32 = 1.;
/// Levels 1 to 6. The gaps around a heading go with its size.
const HEADING_SIZES: [Pixels; 6] = [px(28.), px(22.), px(18.), px(16.), px(15.), px(14.)];
/// The same as code within the text.
const CODE_SIZE: Pixels = px(14.);
/// Room above the code of a block for its language and copy button (`code_actions`).
const CODE_TOP: Pixels = px(34.);
/// Cells are short, and have room of their own around them.
const TABLE_LINE_HEIGHT: f32 = 1.55;
/// Above and below code within the text. Without it GPUI Kit takes the height of the box
/// from the font's capitals, which some fonts do not tell: it then covers the lower half.
const INLINE_CODE_PADDING: Pixels = px(1.);

fn heading_size(level: u8, scale: f32) -> Pixels {
    let index = usize::from(level.max(1)) - 1;
    HEADING_SIZES[index.min(HEADING_SIZES.len() - 1)] * scale
}

/// The room at each side of the text in a view `width` wide. It reaches the sides, so that
/// its scrollbar is at the window's edge.
pub(super) fn side_padding(width: Pixels, scale: f32) -> Pixels {
    ((width - COLUMN * scale) / 2.).max(MIN_SIDE)
}

/// `view` with the sizes and gaps of a document.
pub(super) fn styled(view: TextView, scale: f32) -> TextView {
    let table_line = StyleRefinement::default().line_height(relative(TABLE_LINE_HEIGHT));
    let style = TextViewStyle::default()
        .paragraph_gap(rems(PARAGRAPH_GAP * scale))
        .heading_font_size(move |level, _| heading_size(level, scale))
        .code_block(
            StyleRefinement::default()
                .text_size(CODE_SIZE * scale)
                .pt(CODE_TOP),
        )
        .table_head(StyleRefinement::default().font_weight(FontWeight::SEMIBOLD))
        .table(table_line);
    view.style(style)
        .inline_code_style(
            StyleRefinement::default()
                .pt(INLINE_CODE_PADDING)
                .pb(INLINE_CODE_PADDING),
        )
        .text_size(TEXT_SIZE * scale)
        .line_height(relative(LINE_HEIGHT))
        .pt(TOP)
        .pb(BOTTOM)
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{MIN_SIDE, heading_size, side_padding};

    #[test]
    fn the_text_stays_in_its_column() {
        assert_eq!(side_padding(px(1100.), 1.), px(170.));
        assert_eq!(side_padding(px(500.), 1.), MIN_SIDE);
        // As many characters fit when they are larger.
        assert_eq!(side_padding(px(1300.), 1.5), px(80.));
    }

    #[test]
    fn headings_get_smaller_with_their_level() {
        let sizes: Vec<_> = (1..=6).map(|level| heading_size(level, 1.)).collect();
        assert!(sizes.windows(2).all(|pair| pair[0] > pair[1]));
        // Not levels of Markdown, but never a reason to stop.
        assert_eq!(heading_size(0, 1.), sizes[0]);
        assert_eq!(heading_size(7, 1.), sizes[5]);
        assert_eq!(heading_size(1, 1.5), sizes[0] * 1.5);
    }
}
