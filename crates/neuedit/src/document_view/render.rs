//! Drawing a document: toolbar and content.

use std::path::Path;

use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::input::Editor;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::kind::{FileKind, Mode};

use super::{DiskStatus, DocumentView, file_name};
use crate::actions::ToggleTheme;
use crate::{mermaid::MermaidPlugin, timing};

/// The widest the rendered Markdown text gets, for comfortable reading.
const TEXT_COLUMN: Pixels = px(860.);

impl DocumentView {
    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = file_name(&self.path);
        h_flex()
            .flex_none()
            .h(px(40.))
            .px_3()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                // In a tab bar the tab shows the name and the unsaved mark already.
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .text_sm()
                    .when(!self.in_tabs && self.dirty, |this| {
                        this.child(unsaved_dot(cx))
                    })
                    .when(!self.in_tabs, |this| {
                        this.child(name_label("name", name, &self.disk, cx))
                    }),
            )
            .when(self.kind.renderable() && self.opened.is_ok(), |this| {
                this.child(
                    ButtonGroup::new("mode")
                        .small()
                        .outline()
                        .child(
                            Button::new("view")
                                .label("閲覧")
                                .selected(self.mode == Mode::View),
                        )
                        .child(
                            Button::new("source")
                                .label("ソース")
                                .selected(self.mode == Mode::Source),
                        )
                        .on_click(cx.listener(|this, selected: &Vec<usize>, window, cx| {
                            let mode = if selected.contains(&1) {
                                Mode::Source
                            } else {
                                Mode::View
                            };
                            this.set_mode(mode, window, cx);
                        })),
                )
            })
            .child(
                Button::new("theme")
                    .small()
                    .ghost()
                    .label(if cx.theme().mode.is_dark() {
                        "Dark"
                    } else {
                        "Light"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_theme(&ToggleTheme, window, cx)
                    })),
            )
    }

    fn content(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if let Err(error) = &self.opened {
            return div()
                .p_4()
                .text_color(cx.theme().danger)
                .child(error.clone())
                .into_any_element();
        }
        match (self.mode, self.kind) {
            (Mode::View, FileKind::Markdown) => {
                let Some(state) = &self.text_view else {
                    return div().into_any_element();
                };
                let base = self
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                // The view scrolls across the whole window, so its scrollbar sits at the
                // window's edge; side padding keeps the text in a readable column.
                let side = ((window.viewport_size().width - TEXT_COLUMN) / 2.).max(px(24.));
                TextView::new(state)
                    .plugin(MermaidPlugin)
                    .image_source(move |uri| resolve_image(&base, uri))
                    .on_link_click(|url, _, _, cx| cx.open_url(url))
                    .selectable(true)
                    .scrollable(true)
                    .size_full()
                    .px(side)
                    .into_any_element()
            }
            (Mode::View, FileKind::Html) => match &self.webview {
                Some(webview) => div().size_full().child(webview.clone()).into_any_element(),
                None => div().into_any_element(),
            },
            _ => match &self.editor {
                Some(editor) => Editor::new(editor).size_full().into_any_element(),
                None => div().into_any_element(),
            },
        }
    }
}

/// The unsaved mark: a small dot. A "●" glyph comes out large in the CJK UI font.
pub fn unsaved_dot(cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(6.))
        .rounded_full()
        .bg(cx.theme().warning)
}

/// The file name, marked when the file on disk has moved on: struck through when it
/// was deleted, in the warning color when it changed. Hovering it tells what happened.
pub fn name_label(
    id: impl Into<ElementId>,
    name: String,
    disk: &DiskStatus,
    cx: &App,
) -> Stateful<Div> {
    let label = div().id(id).min_w_0().truncate().child(name);
    let label = match disk {
        DiskStatus::InSync => label,
        DiskStatus::Deleted => label.line_through().text_color(cx.theme().muted_foreground),
        DiskStatus::Changed | DiskStatus::Unreadable(_) => label.text_color(cx.theme().warning),
    };
    match disk.note() {
        Some(note) => label.tooltip(move |window, cx| Tooltip::new(note.clone()).build(window, cx)),
        None => label,
    }
}

/// Images resolve against the document's folder; remote and data URLs pass through.
fn resolve_image(base: &Path, uri: &SharedUri) -> ImageSource {
    let text = uri.as_ref();
    if text.contains("://") || text.starts_with("data:") {
        return ImageSource::Resource(Resource::Uri(uri.clone()));
    }
    ImageSource::Resource(Resource::Path(base.join(text).into()))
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
                if kind != FileKind::Html {
                    timing::exit_if_requested();
                }
            });
        }
        v_flex()
            .id("document")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::save))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().child(self.content(window, cx)))
    }
}
