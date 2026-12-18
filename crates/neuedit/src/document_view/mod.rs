//! One file in one window: rendered view or source editor, saving, and closing.

use std::path::{Path, PathBuf};

use gpui_kit::component::highlighter::Language;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
use gpui_webview::WebView;
use ne_core::disk::{self, OpenSize, SaveError, Stamp};
use ne_core::document::{self, Format};
use ne_core::kind::{FileKind, Mode};

mod close;
mod render;

use crate::{html, theme, timing};

actions!(neuedit, [ToggleMode, ToggleTheme, Save]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-e", ToggleMode, None),
        KeyBinding::new("cmd-e", ToggleMode, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
    ]);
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
    editor: Option<Entity<EditorState>>,
    subscriptions: Vec<Subscription>,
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
            editor: None,
            subscriptions: Vec::new(),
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
                        Ok(webview) => this.webview = Some(cx.new(|_| webview)),
                        Err(error) => this.opened = Err(format!("WebView を作れません: {error:#}")),
                    }
                }
                FileKind::Text => {
                    this.ensure_editor(window, cx);
                    this.focus_editor(window, cx);
                }
            }
        }
        let view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| this.request_close(window, cx))
                .unwrap_or(true)
        });
        this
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
            if matches!(event, InputEvent::Change) && !this.dirty {
                this.set_dirty(true, window, cx);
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

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
            return;
        }
        match self.write(false, window, cx) {
            Ok(()) => {}
            Err(SaveError::Changed) => {
                let message = format!(
                    "ほかのプログラムが {} を変更しました。上書きしますか？",
                    file_name(&self.path)
                );
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &message,
                    None,
                    &["上書きする", "キャンセル"],
                    cx,
                );
                cx.spawn_in(window, async move |this, cx| {
                    if answer.await == Ok(0) {
                        this.update_in(cx, |this, window, cx| {
                            if let Err(error) = this.write(true, window, cx) {
                                this.report(&error.to_string(), window, cx);
                            }
                        })
                        .ok();
                    }
                })
                .detach();
            }
            Err(error) => self.report(&error.to_string(), window, cx),
        }
    }

    /// Save the editor's text in the file's original shape. `force` skips the check
    /// for changes made by other programs since the file was read.
    fn write(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveError> {
        let text = self
            .current_text(cx)
            .ok_or_else(|| SaveError::Io(std::io::Error::other("ファイルを開けていません")))?;
        let Ok(opened) = &mut self.opened else {
            return Err(SaveError::Io(std::io::Error::other(
                "ファイルを開けていません",
            )));
        };
        let bytes = document::encode(&text, opened.format);
        opened.stamp = disk::save(&self.path, &bytes, (!force).then_some(opened.stamp))?;
        opened.text = text;
        if let Some(webview) = &self.webview {
            let url = ne_core::serve::url_for(&file_name(&self.path));
            webview.update(cx, |webview, _| webview.load_url(&url));
        }
        self.set_dirty(false, window, cx);
        Ok(())
    }

    fn report(&self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(PromptLevel::Critical, message, None, &["OK"], cx);
        cx.spawn(async move |_, _| {
            let _ = answer.await;
        })
        .detach();
    }
}
