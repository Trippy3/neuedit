//! One file, shown in a tab: rendered view or source editor, and saving.

use std::path::{Path, PathBuf};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::Language;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use gpui_webview::WebView;
use ne_core::disk::{self, OpenSize, Stamp};
use ne_core::document::{self, Format};
use ne_core::kind::{FileKind, Mode};
use ne_core::shortcut::Shortcut;

mod close;
mod render;

pub use render::unsaved_dot;
mod save;

use crate::actions::{ToggleMode, ToggleTheme, action_for};
use crate::{html, theme, timing};

/// Emitted when the tab's label or the window title may need to change.
pub enum DocumentEvent {
    Changed,
    /// A prompt about this document opened (`true`) or closed. The window hides the
    /// selected tab's WebView meanwhile: the prompt is drawn in the window, beneath it.
    Prompt(bool),
}

pub fn file_name(path: &Path) -> String {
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
    /// The file's identity (`disk::identity`), to find a file that is already open.
    identity: PathBuf,
    kind: FileKind,
    mode: Mode,
    opened: Result<Opened, String>,
    dirty: bool,
    /// Whether the window shows a tab bar, which then carries the file name.
    in_tabs: bool,
    /// Whether this is the window's selected tab.
    active: bool,
    /// Whether a prompt covers the window, which the WebView would hide.
    covered: bool,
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
            identity: disk::identity(&path),
            path,
            kind,
            mode: kind.initial_mode(),
            opened,
            dirty: false,
            in_tabs: false,
            active: false,
            covered: false,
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
        this
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn identity(&self) -> &Path {
        &self.identity
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Called when the tab is selected or deselected: only the selected tab's WebView
    /// may be on screen, and the selected tab takes the keyboard.
    pub fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active = active;
        self.refresh_webview(cx);
        if active {
            match (self.mode, &self.editor) {
                (Mode::Source, Some(_)) => self.focus_editor(window, cx),
                _ => self.focus_handle.focus(window, cx),
            }
        }
    }

    /// Called by the window while a prompt covers it.
    pub fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.covered != covered {
            self.covered = covered;
            self.refresh_webview(cx);
        }
    }

    pub fn set_in_tabs(&mut self, in_tabs: bool, cx: &mut Context<Self>) {
        if self.in_tabs != in_tabs {
            self.in_tabs = in_tabs;
            cx.notify();
        }
    }

    pub fn has_webview(&self) -> bool {
        self.webview.is_some()
    }

    /// Take the WebView out, for the window to release before it closes.
    pub fn take_webview(&mut self, cx: &mut Context<Self>) -> Option<WeakEntity<WebView>> {
        let webview = self.webview.take()?;
        cx.notify();
        Some(webview.downgrade())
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

    /// A shortcut caught in the page goes the way a key press would: from the focused
    /// element up, so tab shortcuts reach the window's workspace.
    fn run_shortcut(&mut self, shortcut: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.contains_focused(window, cx) {
            self.focus_handle.focus(window, cx);
        }
        window.dispatch_action(action_for(shortcut), cx);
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

    fn set_dirty(&mut self, dirty: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.dirty = dirty;
        cx.emit(DocumentEvent::Changed);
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
                self.refresh_webview(cx);
                self.focus_editor(window, cx);
            }
            Mode::View => {
                if self.kind == FileKind::Markdown
                    && let Some(text) = self.current_text(cx)
                {
                    self.text_view = Some(cx.new(|cx| TextViewState::markdown(text.as_str(), cx)));
                }
                self.refresh_webview(cx);
                self.focus_handle.focus(window, cx);
            }
        }
        cx.notify();
    }

    /// The one place that shows or hides the WebView: on screen only for the selected
    /// tab, in the rendered view, with no prompt covering the window.
    fn refresh_webview(&self, cx: &mut Context<Self>) {
        let visible = self.active && self.mode == Mode::View && !self.covered;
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

    /// Show a prompt, telling the window while it is open. Resolves to the chosen answer,
    /// or `None` if the prompt went away unanswered.
    fn ask(
        &mut self,
        level: PromptLevel,
        message: &str,
        answers: &[PromptButton],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<usize>> {
        cx.emit(DocumentEvent::Prompt(true));
        let answer = window.prompt(level, message, None, answers, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update(cx, |_, cx| cx.emit(DocumentEvent::Prompt(false)));
            answer
        })
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        theme::toggle(window, cx);
    }
}

impl EventEmitter<DocumentEvent> for DocumentView {}
