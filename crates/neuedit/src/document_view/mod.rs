//! One file in one window: rendered view or source editor, saving, and closing.

use std::path::{Path, PathBuf};

use gpui_kit::component::highlighter::Language;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
use gpui_webview::WebView;
use ne_core::disk::{self, OpenSize, Stamp};
use ne_core::document::{self, Format};
use ne_core::kind::{FileKind, Mode};
use ne_core::shortcut::{BINDINGS, Shortcut};

mod close;
mod render;
mod save;

use crate::{html, theme, timing};

actions!(neuedit, [ToggleMode, ToggleTheme, Save]);

pub fn bind_keys(cx: &mut App) {
    let mut bindings = Vec::new();
    for binding in BINDINGS {
        for keystrokes in binding.keystrokes() {
            let action: Box<dyn Action> = match binding.shortcut {
                Shortcut::ToggleMode => Box::new(ToggleMode),
                Shortcut::Save => Box::new(Save),
                Shortcut::ToggleTheme => Box::new(ToggleTheme),
            };
            match KeyBinding::load(&keystrokes, action, None, false, None, cx) {
                Ok(binding) => bindings.push(binding),
                Err(error) => eprintln!("invalid key binding {keystrokes}: {error}"),
            }
        }
    }
    cx.bind_keys(bindings);
}

pub fn window_title(path: &Path, dirty: bool) -> String {
    let name = file_name(path);
    if dirty {
        format!("● {name} — Neu Edit")
    } else {
        format!("{name} — Neu Edit")
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The file as last read from or written to disk.
struct Opened {
    text: String,
    format: Format,
    stamp: Stamp,
}

fn open(path: &Path) -> Result<Opened, String> {
    let len = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if disk::classify(len) == OpenSize::Large {
        // Opening large files read-only after confirmation comes later (plan, stage 4).
        return Err(format!(
            "{} MB を超えるファイルは、まだ開けません",
            disk::LARGE_FILE_BYTES / 1024 / 1024
        ));
    }
    let loaded = disk::read(path).map_err(|error| error.to_string())?;
    let decoded = document::decode(&loaded.bytes).map_err(|error| error.to_string())?;
    Ok(Opened {
        text: decoded.text,
        format: decoded.format,
        stamp: loaded.stamp,
    })
}

pub struct DocumentView {
    path: PathBuf,
    kind: FileKind,
    mode: Mode,
    opened: Result<Opened, String>,
    dirty: bool,
    closing: bool,
    focus_handle: FocusHandle,
    text_view: Option<Entity<TextViewState>>,
    webview: Option<Entity<WebView>>,
    /// The URL the preview was first loaded from, reloaded after saving.
    html_url: Option<String>,
    editor: Option<Entity<EditorState>>,
    subscriptions: Vec<Subscription>,
    tasks: Vec<Task<()>>,
    first_frame_reported: bool,
}

impl DocumentView {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kind = FileKind::from_path(&path);
        let opened = open(&path);
        timing::mark("file_read");
        let mut this = Self {
            path,
            kind,
            mode: kind.initial_mode(),
            opened,
            dirty: false,
            closing: false,
            focus_handle: cx.focus_handle(),
            text_view: None,
            webview: None,
            html_url: None,
            editor: None,
            subscriptions: Vec::new(),
            tasks: Vec::new(),
            first_frame_reported: false,
        };
        if let Ok(opened) = &this.opened {
            match kind {
                FileKind::Markdown => {
                    let text = opened.text.clone();
                    this.text_view = Some(cx.new(|cx| TextViewState::markdown(text.as_str(), cx)));
                }
                FileKind::Html => {
                    match html::build(&this.path, cx.theme().mode.is_dark(), window, cx) {
                        Ok(preview) => this.show_preview(preview, window, cx),
                        Err(error) => this.opened = Err(format!("WebView を作れません: {error:#}")),
                    }
                }
                FileKind::Text => {
                    this.ensure_editor(window, cx);
                    this.focus_editor(window, cx);
                }
            }
        }
        // Shortcuts need a focused element; the view starts with nothing focused.
        if this.editor.is_none() {
            this.focus_handle.focus(window, cx);
        }
        let view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| this.request_close(window, cx))
                .unwrap_or(true)
        });
        this
    }

    fn show_preview(
        &mut self,
        preview: html::Preview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (sender, mut shortcuts) = futures::channel::mpsc::unbounded();
        html::catch_shortcuts(&preview.webview, sender);
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(shortcut) = shortcuts.next().await {
                let ran = this.update_in(cx, |this, window, cx| {
                    this.run_shortcut(shortcut, window, cx)
                });
                if ran.is_err() {
                    break;
                }
            }
        }));
        self.html_url = Some(preview.url);
        self.webview = Some(cx.new(|_| preview.webview));
    }

    fn run_shortcut(&mut self, shortcut: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        match shortcut {
            Shortcut::ToggleMode => self.toggle_mode(&ToggleMode, window, cx),
            Shortcut::Save => self.save(&Save, window, cx),
            Shortcut::ToggleTheme => self.toggle_theme(&ToggleTheme, window, cx),
        }
    }

    fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        let Ok(opened) = &self.opened else {
            return;
        };
        let text = opened.text.clone();
        let language = match self.kind {
            FileKind::Markdown => Some(Language::Markdown),
            FileKind::Html => Some(Language::Html),
            FileKind::Text => None,
        };
        let editor = cx.new(|cx| {
            let state = EditorState::new(window, cx)
                .line_number(true)
                .searchable(true);
            let state = match language {
                Some(language) => state.language(language),
                None => state,
            };
            state.default_value(text)
        });
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.recheck_dirty(window, cx);
            }
        });
        self.subscriptions.push(subscription);
        self.editor = Some(editor);
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    /// Unsaved means the editor's text differs from the file as last read or saved, so
    /// undoing back to it clears the mark. The text is compared only when the lengths
    /// match, chunk by chunk without copying.
    fn recheck_dirty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Ok(opened)) = (&self.editor, &self.opened) else {
            return;
        };
        let text = editor.read(cx).text();
        // ropey compares lengths (O(1)) before any bytes.
        let dirty = *text != opened.text.as_str();
        if dirty != self.dirty {
            self.set_dirty(dirty, window, cx);
        }
    }

    fn set_dirty(&mut self, dirty: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dirty = dirty;
        window.set_window_title(&window_title(&self.path, dirty));
        cx.notify();
    }

    fn current_text(&self, cx: &App) -> Option<String> {
        match (&self.editor, &self.opened) {
            (Some(editor), _) => Some(editor.read(cx).value().to_string()),
            (None, Ok(opened)) => Some(opened.text.clone()),
            (None, Err(_)) => None,
        }
    }

    fn toggle_mode(&mut self, _: &ToggleMode, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.mode == Mode::View {
            Mode::Source
        } else {
            Mode::View
        };
        self.set_mode(next, window, cx);
    }

    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode || !self.kind.renderable() || self.opened.is_err() {
            return;
        }
        self.mode = mode;
        match mode {
            Mode::Source => {
                self.ensure_editor(window, cx);
                self.set_webview_visible(false, cx);
                self.focus_editor(window, cx);
            }
            Mode::View => {
                if self.kind == FileKind::Markdown
                    && let Some(text) = self.current_text(cx)
                {
                    self.text_view = Some(cx.new(|cx| TextViewState::markdown(text.as_str(), cx)));
                }
                self.set_webview_visible(true, cx);
                self.focus_handle.focus(window, cx);
            }
        }
        cx.notify();
    }

    fn set_webview_visible(&self, visible: bool, cx: &mut Context<Self>) {
        if let Some(webview) = &self.webview {
            webview.update(cx, |webview, _| {
                if visible {
                    webview.show()
                } else {
                    webview.hide()
                }
            });
        }
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        let dark = !cx.theme().mode.is_dark();
        Theme::change(theme::mode(dark), Some(window), cx);
        if self.webview.is_some() {
            html::set_color_scheme(dark);
        }
    }
}
