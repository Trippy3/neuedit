//! An SVG document: its picture, which WebKit draws (`svg_page`), and its source.
//!
//! The picture shows the text as it is in the editor, saved or not. When the text changes the
//! page stays and only its picture is replaced, so that the zoom and the place are kept.

use std::path::Path;
use std::sync::atomic::Ordering;

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use ne_core::document;
use ne_core::kind::{FileKind, Mode};
use ne_core::picture::Size;
use ne_core::status;

use super::DocumentView;
use crate::actions::{OwnSize, ZoomIn, ZoomOut, ZoomToFit};
use crate::html::PageBytes;
use crate::picture::written::{self, Fault};
use crate::svg_page::{self, Do, Place, Told};

/// What is known about the picture of an SVG.
#[derive(Clone)]
pub(super) struct Drawing {
    /// What the page was last given to show.
    pub(super) checked: Result<Size, Fault>,
    /// The size of what it shows, which may be from before.
    shown: Option<Size>,
    /// WebKit did not take what passed the check.
    failed: bool,
    pub(super) place: Option<Place>,
}

impl Drawing {
    fn new(text: &str) -> Self {
        Self {
            checked: written::check(text),
            shown: None,
            failed: false,
            place: None,
        }
    }

    fn status(&self) -> Vec<String> {
        let Some(size) = self.shown else {
            return Vec::new();
        };
        let mut items = Vec::new();
        match &self.checked {
            Err(Fault {
                line: Some(line), ..
            }) => items.push(format!("{line} 行目に誤りがあるため、前の内容を表示中")),
            Err(_) => items.push("変更後の画像を表示できないため、前の内容を表示中".into()),
            Ok(_) if self.failed => {
                items.push("変更後の画像を表示できないため、前の内容を表示中".into())
            }
            Ok(_) => {}
        }
        items.push(status::size_label(size));
        items.extend(self.place.map(|place| status::zoom_label(place.zoom)));
        items
    }
}

impl DocumentView {
    /// Show the picture of the SVG that was just opened.
    pub(super) fn open_svg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(opened) = &self.opened else {
            return;
        };
        let svg = PageBytes::new(document::encode(&opened.text, opened.format));
        let drawing = Drawing::new(&opened.text);
        let dark = cx.theme().mode.is_dark();
        match svg_page::build(svg.clone(), &drawing.checked, None, dark, window, cx) {
            Ok((preview, told)) => {
                self.show_preview(preview, window, cx);
                self.follow_svg_page(told, window, cx);
                self.preview_from = self.file().map(Path::to_path_buf);
                self.page = Some(svg);
                self.drawing = Some(drawing);
            }
            Err(error) => self.opened = Err(format!("WebView を作れません: {error:#}")),
        }
    }

    /// Take in what the page tells, for as long as it is there.
    pub(super) fn follow_svg_page(
        &mut self,
        mut told: UnboundedReceiver<Told>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Some(told) = told.next().await {
                if this.update(cx, |this, cx| this.on_svg(told, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn on_svg(&mut self, told: Told, cx: &mut Context<Self>) {
        let Some(drawing) = &mut self.drawing else {
            return;
        };
        match told {
            Told::Drawn => {
                drawing.failed = false;
                drawing.shown = drawing.checked.as_ref().ok().copied();
            }
            Told::Failed => drawing.failed = true,
            Told::Placed(place) => drawing.place = Some(place),
        }
        // The text changed before the page could be told.
        if self.html_stale && matches!(told, Told::Drawn | Told::Failed) {
            self.refresh_webview(cx);
        }
        cx.notify();
    }

    /// The picture is to be of `text` from now on. It is replaced when it is next seen.
    pub(super) fn draw_svg_of(&mut self, text: &str) {
        let (Some(drawing), Some(page), Ok(opened)) = (&mut self.drawing, &self.page, &self.opened)
        else {
            return;
        };
        let bytes = document::encode(text, opened.format);
        if *page.get() == *bytes {
            return;
        }
        page.set(bytes);
        drawing.checked = written::check(text);
        self.html_stale = true;
    }

    /// Have the page show what it is given now. `false`: it is not there yet.
    pub(super) fn redraw_svg(&self, cx: &App) -> bool {
        let (Some(drawing), Some(webview)) = (&self.drawing, &self.webview) else {
            return false;
        };
        let ready = self
            .page_loads
            .as_ref()
            .is_some_and(|loads| loads.load(Ordering::SeqCst) > 0);
        if ready {
            svg_page::tell(webview.read(cx), Do::Show(&drawing.checked));
        }
        ready
    }

    pub(super) fn svg_status(&self) -> Vec<String> {
        let Some(drawing) = &self.drawing else {
            return Vec::new();
        };
        let mut items = drawing.status();
        if let Some(page) = &self.page {
            items.push(status::bytes_label(page.get().len() as u64));
        }
        items
    }

    fn tell_svg(&self, what: Do, cx: &App) {
        if let Some(webview) = &self.webview {
            svg_page::tell(webview.read(cx), what);
        }
    }

    /// The commands and keys for the picture, on the document's element.
    pub(super) fn svg_actions(
        &self,
        element: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.kind != FileKind::Svg || self.mode != Mode::View {
            return element;
        }
        element
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.tell_svg(Do::Step { larger: true }, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.tell_svg(Do::Step { larger: false }, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomToFit, _, cx| this.tell_svg(Do::Fit, cx)))
            .on_action(cx.listener(|this, _: &OwnSize, _, cx| this.tell_svg(Do::OwnSize, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let held = event.keystroke.modifiers;
                if held.control || held.alt || held.platform {
                    return;
                }
                if let Some(name) = key_in_a_page(&event.keystroke.key) {
                    let shift = held.shift;
                    this.tell_svg(Do::Key { name, shift }, cx);
                    cx.stop_propagation();
                }
            }))
    }
}

/// What a page calls a key that moves the picture.
fn key_in_a_page(key: &str) -> Option<&'static str> {
    Some(match key {
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "home" => "Home",
        "end" => "End",
        "space" => " ",
        _ => return None,
    })
}
