//! Marking the clause that an input method is converting, which the editor draws like the rest
//! of the text being composed.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{RangeDecoration, RangeDecorationStyle, RopeExt as _};
use gpui_kit::*;

use super::DocumentView;
use crate::macos;

impl DocumentView {
    /// The editor changed: mark the clause of now, or none.
    pub(super) fn mark_clause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(marks)) = (&self.editor, &self.clause_marks) else {
            return;
        };
        let clause = editor.update(cx, |editor, cx| {
            let composed = editor.marked_text_range(window, cx)?;
            let clause = macos::clause()?;
            let end = composed.end.min(composed.start + clause.end);
            let start = end.min(composed.start + clause.start);
            let text = editor.text();
            Some(text.offset_utf16_to_offset(start)..text.offset_utf16_to_offset(end))
        });
        let wanted: Vec<_> = clause
            .filter(|clause| !clause.is_empty())
            .into_iter()
            .collect();
        // Setting them tells that the editor changed, which leads here again.
        if marks.get_ranges(cx) == wanted {
            return;
        }
        let color = cx.theme().selection;
        let fill = |range| {
            RangeDecoration::new(range)
                .with_style(RangeDecorationStyle::Fill)
                .with_color(color)
        };
        marks.set(wanted.into_iter().map(fill).collect(), cx);
    }
}
