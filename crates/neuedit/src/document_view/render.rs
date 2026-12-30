//! Drawing a document's content. Its controls sit in the window's tab bar.

use std::path::Path;

use gpui_kit::component::input::Editor;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::kind::{FileKind, Mode};

use super::{DiskStatus, DocumentView, code_actions, typography};
use crate::picture::shelf::{self, Shelf};
use crate::{mermaid::MermaidPlugin, settings, theme, timing};

/// The size of a tab's dot.
pub const TAB_DOT: Pixels = px(6.);

impl DocumentView {
    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Err(error) = &self.opened {
            return div()
                .p_4()
                .text_color(cx.theme().danger)
                .child(error.clone())
                .into_any_element();
        }
        // One setting for both, each of which has a size of its own.
        let scale = settings::current(cx).font_size.scale();
        match (self.mode, self.kind) {
            (Mode::View, FileKind::Markdown) => {
                let (Some(state), Some(shelf)) = (&self.text_view, &self.shelf) else {
                    return div().into_any_element();
                };
                let base = self.path().and_then(Path::parent).map(Path::to_path_buf);
                // The view scrolls across the whole width, so its scrollbar sits at the
                // window's edge; side padding keeps the text in a readable column.
                let pictures = shelf.clone();
                let side = typography::side_padding(self.width, scale);
                typography::styled(TextView::new(state), scale)
                    .plugin(MermaidPlugin(shelf.clone()))
                    .plugin(shelf.read(cx).texts())
                    .code_block_actions(|block, _, cx| code_actions::code_actions(block, cx))
                    .image_source(move |uri| resolve_image(&pictures, base.as_deref(), uri))
                    .on_link_click(|url, _, _, cx| cx.open_url(url))
                    .selectable(true)
                    .scrollable(true)
                    .size_full()
                    .px(side)
                    .into_any_element()
            }
            (_, FileKind::Picture) => match &self.pictured {
                Some(pictured) => pictured.view.clone().into_any_element(),
                None => div().into_any_element(),
            },
            (Mode::View, FileKind::Html | FileKind::Svg) => match &self.webview {
                Some(webview) if self.page_window.in_place() => {
                    div().size_full().child(webview.clone()).into_any_element()
                }
                _ => div().into_any_element(),
            },
            _ => match &self.editor {
                // The whole of the document, not a field in it: no frame.
                Some(editor) => {
                    let view = Editor::new(editor)
                        .bordered(false)
                        .rounded_none()
                        .text_size(cx.theme().mono_font_size * scale)
                        .size_full();
                    #[cfg(target_os = "macos")]
                    let view = div()
                        .relative()
                        .size_full()
                        .child(view)
                        .children(self.clause_line(cx));
                    view.into_any_element()
                }
                None => div().into_any_element(),
            },
        }
    }
}

/// The tab's dot (as Zed's): blue for unsaved edits, yellow when another program changed
/// the file under them. A "●" glyph comes out large in the CJK UI font.
pub fn tab_dot(dirty: bool, disk: &DiskStatus) -> Option<Div> {
    let color = match disk {
        DiskStatus::Changed | DiskStatus::Unreadable(_) => theme::YELLOW,
        DiskStatus::InSync | DiskStatus::Deleted if dirty => theme::BLUE,
        DiskStatus::InSync | DiskStatus::Deleted => return None,
    };
    Some(
        div()
            .flex_none()
            .size(TAB_DOT)
            .rounded_full()
            .bg(rgb(color)),
    )
}

/// The longest file name a tab shows whole: about 14 Japanese or 25 Latin letters.
const NAME_WIDTH: Pixels = px(220.);

/// The file name, struck through when the file was deleted (its dot tells the rest). Of a
/// long one the middle is left out: names in a series differ at the start (a date) or at
/// the end (a number). Hovering it tells the whole `path`, and what happened to the file.
pub fn name_label(
    id: impl Into<ElementId>,
    name: String,
    path: String,
    disk: &DiskStatus,
    note: Option<String>,
    cx: &App,
) -> Stateful<Div> {
    // A tab's own line is lower than the Japanese font is tall, and the text is clipped to
    // the line: the tails of g and p would be cut off.
    let label = div()
        .id(id)
        .min_w_0()
        .max_w(NAME_WIDTH)
        .line_height(relative(1.5))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .child(name);
    let label = match disk {
        DiskStatus::Deleted => label.line_through().text_color(cx.theme().muted_foreground),
        DiskStatus::InSync | DiskStatus::Changed | DiskStatus::Unreadable(_) => label,
    };
    let told: SharedString = match note {
        Some(note) => format!("{path}\n{note}").into(),
        None => path.into(),
    };
    label.tooltip(move |window, cx| Tooltip::new(told.clone()).build(window, cx))
}

/// Images resolve against the document's folder. A remote or data URL is left to GPUI, which
/// has no way to load it here: such a picture is not shown. Without a folder (`base`), as in
/// an untitled document, there is no telling which file a name is for.
fn resolve_image(shelf: &Entity<Shelf>, base: Option<&Path>, uri: &SharedUri) -> ImageSource {
    let text = uri.as_ref();
    if text.contains("://") || text.starts_with("data:") {
        return ImageSource::Resource(Resource::Uri(uri.clone()));
    }
    let name = SharedString::from(text);
    match base {
        Some(base) => shelf::file(shelf, base.join(text), name),
        None if Path::new(text).is_absolute() => shelf::file(shelf, text.into(), name),
        None => shelf::without_folder(shelf, name),
    }
}

impl Focusable for DocumentView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.first_frame_reported {
            self.first_frame_reported = true;
            let kind = self.kind;
            window.on_next_frame(move |_, _| {
                timing::mark("first_frame");
                if !matches!(kind, FileKind::Html | FileKind::Svg) {
                    timing::exit_if_requested();
                }
            });
        }
        v_flex()
            .id("document")
            .track_focus(&self.focus_handle)
            // A press anywhere in the document is the user taking over: stop placing.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.spots.cancel()))
            // Without one, the menu bar of macOS greys the item out. Elsewhere nothing would show
            // that the key does nothing here.
            .when(
                cfg!(not(target_os = "macos")) || self.switches_mode(),
                |this| this.on_action(cx.listener(Self::toggle_mode)),
            )
            .on_action(cx.listener(Self::toggle_theme))
            // Greyed out in the menu for a picture, which has nothing to save.
            .when(self.kind != FileKind::Picture, |this| {
                this.on_action(cx.listener(Self::save))
            })
            .map(|this| self.picture_actions(this, cx))
            .map(|this| self.svg_actions(this, cx))
            .when(
                self.mode == Mode::View && self.kind == FileKind::Markdown,
                |this| this.on_key_down(cx.listener(Self::scroll_with_key)),
            )
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .children(self.disk_banner(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(self.webview.is_some(), |this| {
                        let document = cx.entity();
                        this.child(
                            canvas(
                                move |area, window, cx| {
                                    document.update(cx, |document, cx| {
                                        document.page_area(area, window.scale_factor(), cx)
                                    })
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                    })
                    .child(self.content(cx)),
            )
    }
}
