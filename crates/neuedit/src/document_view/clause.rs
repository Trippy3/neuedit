//! Marking the clause that an input method is converting, which the editor draws like the rest
//! of the text being composed: with a thin line. The clause gets a color of its own, not that
//! of selected text, and a thick line.

use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{
    EditorState, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, RopeExt as _,
    TextDecoration, TextDecorationCollection,
};
use gpui_kit::*;

use super::DocumentView;
use crate::{macos, theme};

const LINE: Pixels = px(2.);

pub(super) struct ClauseMarks {
    fill: RangeDecorationCollection,
    /// Its text loses the color of comments and the like, which cannot be read on the fill.
    text: TextDecorationCollection,
    /// The color it was filled with: the theme may change while the clause stays.
    color: Hsla,
}

impl ClauseMarks {
    pub(super) fn new(editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let (fill, text) = editor.update(cx, |editor, cx| {
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_decorations_collection(Vec::new(), cx),
            )
        });
        Self {
            fill,
            text,
            color: theme::clause(cx),
        }
    }

    fn marked(&self, cx: &App) -> Option<Range<usize>> {
        self.fill.get_ranges(cx).into_iter().next()
    }
}

impl DocumentView {
    /// The editor or the theme changed: mark the clause of now, or none.
    pub(super) fn mark_clause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(marks)) = (&self.editor, &mut self.clause_marks) else {
            return;
        };
        let clause = editor
            .update(cx, |editor, cx| {
                let composed = editor.marked_text_range(window, cx)?;
                let clause = macos::clause()?;
                let end = composed.end.min(composed.start + clause.end);
                let start = end.min(composed.start + clause.start);
                let text = editor.text();
                Some(text.offset_utf16_to_offset(start)..text.offset_utf16_to_offset(end))
            })
            .filter(|clause| !clause.is_empty());
        let color = theme::clause(cx);
        // Setting them tells that the editor changed, which leads here again.
        if marks.marked(cx) == clause && (marks.color == color || clause.is_none()) {
            return;
        }
        marks.color = color;
        let fill = clause.clone().map(|range| {
            RangeDecoration::new(range)
                .with_style(RangeDecorationStyle::Fill)
                .with_color(color)
        });
        marks.fill.set(fill.into_iter().collect(), cx);
        let style = HighlightStyle::color(cx.theme().foreground);
        let text = clause.map(|range| TextDecoration::new(range, style));
        marks.text.set(text.into_iter().collect(), cx);
    }

    /// The thick line, to be drawn over the editor. A clause that goes on in the next line of
    /// the window has only its color.
    pub(super) fn clause_line(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let clause = self.clause_marks.as_ref()?.marked(cx)?;
        let editor = self.editor.clone()?;
        let color = cx.theme().foreground;
        let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            // The editor has been drawn by now, so this is where the clause is in this frame.
            let editor = editor.read(cx);
            let (Some(place), Some(height)) =
                (editor.range_to_bounds(&clause), editor.line_height())
            else {
                return;
            };
            if place.size.width <= px(0.) || place.size.height > height * 1.5 {
                return;
            }
            let line = Bounds::new(
                point(place.left(), place.bottom() - LINE),
                size(place.size.width, LINE),
            );
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(fill(line, color));
            });
        };
        Some(canvas(|_, _, _| (), paint).absolute().inset_0())
    }
}
