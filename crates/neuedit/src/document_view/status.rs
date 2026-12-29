//! What the status line says about the document: its path, and per mode what the user
//! is doing. Reading (the rendered view): how much text the file holds and, in Markdown,
//! the selection. Editing (the source): the character after the cursor, or the
//! selection; the cursor's line and column; and the format saving keeps.
//!
//! A selection of one character (as it shows: a grapheme cluster) reads as its code
//! points; a longer one as its size. With nothing selected, the character after the
//! cursor reads as its code points, or as the line break's name at the end of a line,
//! as in Sakura Editor.

use std::ops::Range;

use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use ne_core::document::LineEnding;
use ne_core::kind::{FileKind, Mode};
use ne_core::status;

use super::DocumentView;
use crate::syntax_colors::SyntaxColors;

const COLORS_LEFT_OUT: &str = "大きなファイルのため色付けを省略";

/// The editor's selection as the status line last said it, kept while the selection and
/// the text stay the same.
pub(super) struct SelectionStatus {
    range: Range<usize>,
    edits: u64,
    label: Option<String>,
}

/// The status line's text: the path on the left, the rest on the right.
pub struct StatusLine {
    pub path: String,
    pub items: Vec<String>,
}

impl DocumentView {
    /// The file's whole path as the user is shown it (the home folder as `~`), or that there
    /// is none.
    pub fn shown_path(&self) -> String {
        let Some(place) = self.file_place() else {
            return "まだ保存していません".into();
        };
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        status::path_label(&place.name.opened_by, home.as_deref())
    }

    pub fn status_line(&self, cx: &App) -> StatusLine {
        let path = self.shown_path();
        if let Some(pictured) = &self.pictured {
            let items = pictured.view.read(cx).status();
            return StatusLine { path, items };
        }
        let mut items = Vec::new();
        if let Ok(opened) = &self.opened {
            match (self.mode, &self.editor) {
                (Mode::Source, Some(editor)) => {
                    let editor = editor.read(cx);
                    let selected = editor.selected_range();
                    let label = if selected.is_empty() {
                        // One character, joiners and marks and all, fits well within this.
                        let after: String =
                            editor.text().chars_at(editor.cursor()).take(32).collect();
                        status::after_cursor_label(&after, opened.format.line_ending)
                    } else {
                        self.selection_label(selected, opened.format.line_ending, || {
                            editor.selected_text().to_string()
                        })
                    };
                    items.extend(label);
                    if self.colors.is_some_and(SyntaxColors::left_out) {
                        items.push(COLORS_LEFT_OUT.to_string());
                    }
                    let position = editor.cursor_position();
                    items.push(status::position_label(
                        position.line as usize + 1,
                        position.character as usize + 1,
                    ));
                    items.push(status::format_label(opened.format));
                }
                _ => {
                    if self.kind == FileKind::Markdown
                        && let Some(text_view) = &self.text_view
                    {
                        items.extend(
                            self.shelf
                                .as_ref()
                                .and_then(|shelf| shelf.read(cx).status()),
                        );
                        items.extend(status::selection_label(
                            &text_view.read(cx).selected_text(),
                            opened.format.line_ending,
                        ));
                    }
                    if self.kind == FileKind::Svg {
                        items.extend(self.svg_status());
                    } else if let Some(counts) = self.counts {
                        items.push(status::counts_label(counts));
                    }
                }
            }
        }
        StatusLine { path, items }
    }

    /// Show `text_view` as the rendered Markdown, redrawing as its selection changes.
    pub(super) fn set_text_view(
        &mut self,
        text_view: Option<Entity<TextViewState>>,
        cx: &mut Context<Self>,
    ) {
        self.text_view_observation = text_view
            .as_ref()
            .map(|text_view| cx.observe(text_view, |_, _, cx| cx.notify()));
        // The reader scrolling it (the wheel; placing scrolls without this) stops placing.
        if let Some(text_view) = &text_view {
            let cancel = self.spots.canceller();
            text_view
                .read(cx)
                .list_state()
                .set_scroll_handler(move |_, _, _| cancel());
        }
        self.text_view = text_view;
    }

    /// The editor's selection as the status line says it, worked out again only when the
    /// selection or the text changes (a character replaced by one as long, too): a large
    /// one takes a while to count, and the status line is drawn as often as the cursor
    /// blinks.
    fn selection_label(
        &self,
        selected: Range<usize>,
        line_ending: LineEnding,
        text: impl FnOnce() -> String,
    ) -> Option<String> {
        let mut cache = self.selection_status.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && cached.range == selected
            && cached.edits == self.edits
        {
            return cached.label.clone();
        }
        let label = status::selection_label(&text(), line_ending);
        *cache = Some(SelectionStatus {
            range: selected,
            edits: self.edits,
            label: label.clone(),
        });
        label
    }

    /// Count the text as it is now, for the rendered view.
    pub(super) fn refresh_counts(&mut self, cx: &App) {
        self.counts = self.current_text(cx).map(|text| status::count(&text));
    }
}
