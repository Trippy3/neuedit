//! One file, shown in a tab: rendered view or source editor, and saving.

use std::path::{Path, PathBuf};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use gpui_webview::WebView;
use ne_core::disk::{self, OpenSize, Stamp};
use ne_core::document::{self, Format};
use ne_core::kind::{FileKind, Mode};
use ne_core::rights::Rights;
use ne_core::serve;
use ne_core::shortcut::Shortcut;
use ne_core::syntax::Syntax;

mod banner;
mod carry;
#[cfg(target_os = "macos")]
mod clause;
mod close;
mod code_actions;
mod outside;
mod page_window;
mod pictured;
mod place;
mod render;
mod save;
mod save_as;
mod scroll;
mod spot;
mod status;
mod svg;
mod target;
mod typography;

pub use carry::{Carried, NewPage};
pub use close::{Closing, LOST_UNLESS_SAVED};
pub use outside::DiskStatus;
pub use place::{FileName, Untitled, file_name};
use place::{FilePlace, Place};
pub use render::{TAB_DOT, name_label, tab_dot};

use crate::actions::{ToggleMode, ToggleTheme, action_for};
use crate::picture::shelf::Shelf;
use crate::syntax_colors::SyntaxColors;
use crate::{html, linux, timing};

/// Emitted when the tab's label or the window title may need to change.
pub enum DocumentEvent {
    Changed,
    /// A prompt about this document opened (`true`) or closed. The window hides the
    /// selected tab's WebView meanwhile: the prompt is drawn in the window, beneath it.
    Prompt(bool),
    /// It is about to ask or tell something (`ask_over_tab`): select its tab, so the
    /// question is asked over the file it is about. The prompt opens once this is handled.
    Show,
}

/// The file as last read from or written to disk.
#[derive(Clone)]
struct Opened {
    text: String,
    format: Format,
    stamp: Stamp,
    /// Who could read the file then, for a copy of it. `None`: not known.
    rights: Option<Rights>,
    /// The file it was read from or last saved to (`target`). `None`: it is not of a file.
    file: Option<PathBuf>,
    /// It was read from there as the path had come to lead there, and nobody has looked yet
    /// whether that file is open in another tab.
    may_be_beside: bool,
}

/// Whether a document of `kind` may hold the file `file` (where its path leads): read
/// it, be found as it, save to it. An HTML document only holds files it may show as a
/// page, as it serves them as one (`serve::may_be_page`). Every place that takes a
/// file from disk or writes one asks this, about the file it reads or writes.
pub(super) fn may_hold(kind: FileKind, file: &Path) -> bool {
    kind != FileKind::Html || serve::may_be_page(file)
}

/// Read the file `path`, which is no link (`disk::identity`).
fn open(path: &Path) -> Result<Opened, String> {
    let len = std::fs::metadata(path)
        .map_err(|error| disk::why(&error))?
        .len();
    if disk::classify(len) == OpenSize::Large {
        // Opening large files read-only after confirmation comes later.
        return Err(format!(
            "{} MB を超えるファイルは、まだ開けません",
            disk::LARGE_FILE_BYTES / 1024 / 1024
        ));
    }
    let loaded = disk::read(path).map_err(|error| disk::why(&error))?;
    let decoded = document::decode(&loaded.bytes).map_err(|error| error.to_string())?;
    Ok(Opened {
        text: decoded.text,
        format: decoded.format,
        stamp: loaded.stamp,
        rights: loaded.rights,
        file: Some(path.to_path_buf()),
        may_be_beside: false,
    })
}

impl Opened {
    /// For a picture, which is not text.
    fn nothing() -> Self {
        Self {
            text: String::new(),
            format: Format::default(),
            stamp: Stamp::of(&[]),
            rights: None,
            file: None,
            may_be_beside: false,
        }
    }
}

/// What the file at `place` is. One that cannot be read is what its name says: opening it
/// tells why.
fn kind_of(place: &FilePlace) -> FileKind {
    match disk::read_head(place.file()) {
        Ok(head) => FileKind::of(&place.path, &head.bytes, head.whole()),
        Err(_) => FileKind::from_path(&place.path),
    }
}

pub struct DocumentView {
    place: Place,
    /// The dialog that asks where to save is open.
    choosing_place: bool,
    kind: FileKind,
    mode: Mode,
    opened: Result<Opened, String>,
    dirty: bool,
    /// The file on disk against the document, as last checked.
    disk: DiskStatus,
    /// Counts saves and reloads, so a check that read the file before one is discarded.
    generation: u64,
    /// The file's watch, while it is followed.
    watch: Option<crate::disk_watch::WatchId>,
    /// Asks this document's own watch task to check the file.
    ping: Option<crate::disk_watch::Ping>,
    /// A check came while text was being composed, and waits for it to end.
    waits_for_ime: bool,
    /// The file changed while the WebView was hidden: reload it when shown.
    html_stale: bool,
    /// Whether this is the window's selected tab.
    active: bool,
    /// Whether a prompt covers the window, which the WebView would hide.
    covered: bool,
    focus_handle: FocusHandle,
    text_view: Option<Entity<TextViewState>>,
    /// Redraws the status line as the rendered view's selection changes.
    text_view_observation: Option<Subscription>,
    /// The text's size, for the status line in the rendered view (`refresh_counts`).
    counts: Option<ne_core::status::Counts>,
    /// How the editor's text is colored. `None`: its name tells no syntax.
    colors: Option<SyntaxColors>,
    /// The editor's selection as the status line last said it.
    selection_status: std::cell::RefCell<Option<status::SelectionStatus>>,
    /// Counts changes to the editor's text: typed, undone, or read again from the disk.
    edits: u64,
    /// The width of the window's part that shows the document.
    width: Pixels,
    /// For a picture, which has no text: `opened` holds none, and is never saved.
    pictured: Option<pictured::Pictured>,
    /// For an SVG: what its page (`webview`) shows.
    drawing: Option<svg::Drawing>,
    /// The pictures in rendered Markdown.
    shelf: Option<Entity<Shelf>>,
    webview: Option<Entity<WebView>>,
    page_window: page_window::PageWindow,
    /// The window's X11 id, to give the keyboard back to when the page is hidden.
    host: Option<u32>,
    /// How many times the page has finished loading (`html::Preview::loads`).
    page_loads: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    /// The reader's place across switches between the source and the rendered view.
    spots: spot::Spots,
    /// The URL the preview was loaded from, reloaded after saving.
    html_url: Option<String>,
    /// The page's own bytes as the document holds them, which the preview serves.
    page: Option<html::PageBytes>,
    /// The file (`identity`) the preview was made from. A link that moves on to another
    /// file gets a new preview once the document takes that file.
    preview_from: Option<PathBuf>,
    editor: Option<Entity<EditorState>>,
    /// Marks the clause being converted, in the editor.
    #[cfg(target_os = "macos")]
    clause_marks: Option<clause::ClauseMarks>,
    subscriptions: Vec<Subscription>,
    tasks: Vec<Task<()>>,
    first_frame_reported: bool,
}

impl DocumentView {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Read by the file's own path, so what is read is the file it is known as. A link
        // that moves meanwhile is followed on the check that comes with watching.
        let place = FilePlace::of(path);
        let kind = kind_of(&place);
        let opened = match kind {
            FileKind::Picture => Ok(Opened::nothing()),
            _ => open(place.file()),
        };
        timing::mark("file_read");
        let mut this = Self::empty(Place::File(place), kind, opened, cx);
        this.watch_keys(window, cx);
        this.show_as_kind(window, cx);
        if this.opened.is_ok() && this.pictured.is_none() {
            this.refresh_counts(cx);
            this.follow_disk(window, cx);
        }
        // Shortcuts need a focused element; the view starts with nothing focused.
        match this.editor {
            Some(_) => this.focus_editor(window, cx),
            None => this.focus_handle.focus(window, cx),
        }
        this
    }

    /// A document that has no file until it is saved, open for writing.
    pub fn untitled(
        untitled: Untitled,
        kind: FileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened = Ok(Opened::nothing());
        let mut this = Self::empty(Place::Untitled(untitled), kind, opened, cx);
        this.watch_keys(window, cx);
        this.show_as_kind(window, cx);
        this.mode = Mode::Source;
        this.ensure_editor(window, cx);
        this.refresh_counts(cx);
        this.focus_editor(window, cx);
        this
    }

    /// Make what shows a document of its kind.
    fn show_as_kind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(opened) = &self.opened else {
            return;
        };
        match self.kind {
            FileKind::Markdown => {
                let text = opened.text.clone();
                let text_view =
                    cx.new(|cx| TextViewState::markdown(text.as_str(), cx).hit_testable(true));
                self.set_text_view(Some(text_view), cx);
                self.show_pictures_of(cx.new(Shelf::new), cx);
            }
            FileKind::Html => self.open_page(window, cx),
            FileKind::Svg => self.open_svg(window, cx),
            FileKind::Picture => self.show_picture(None, window, cx),
            FileKind::Text => self.ensure_editor(window, cx),
        }
    }

    fn open_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(opened), Some(file)) = (&self.opened, self.file()) else {
            return;
        };
        if !may_hold(self.kind, file) {
            let name = file_name(file);
            self.opened = Err(format!("リンク先の {name} は HTML として表示できません。"));
            return;
        }
        let page = html::PageBytes::new(document::encode(&opened.text, opened.format));
        let dark = cx.theme().mode.is_dark();
        // Made from the file read, not by following the link again.
        let file = file.to_path_buf();
        match html::build(&file, page.clone(), dark, window, cx) {
            Ok(preview) => {
                self.show_preview(preview, window, cx);
                self.preview_from = Some(file);
                self.page = Some(page);
            }
            Err(error) => self.opened = Err(format!("WebView を作れません: {error:#}")),
        }
    }

    /// A document of `opened`, showing nothing yet and not following the disk.
    fn empty(
        place: Place,
        kind: FileKind,
        opened: Result<Opened, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            place,
            choosing_place: false,
            kind,
            mode: kind.initial_mode(),
            opened,
            dirty: false,
            disk: DiskStatus::InSync,
            generation: 0,
            watch: None,
            ping: None,
            waits_for_ime: false,
            html_stale: false,
            active: false,
            covered: false,
            page_loads: None,
            spots: spot::Spots::default(),
            focus_handle: cx.focus_handle(),
            text_view: None,
            text_view_observation: None,
            counts: None,
            colors: None,
            selection_status: Default::default(),
            edits: 0,
            pictured: None,
            drawing: None,
            shelf: None,
            webview: None,
            width: px(0.),
            page_window: Default::default(),
            host: None,
            html_url: None,
            preview_from: None,
            page: None,
            editor: None,
            #[cfg(target_os = "macos")]
            clause_marks: None,
            subscriptions: Vec::new(),
            tasks: Vec::new(),
            first_frame_reported: false,
        }
    }

    /// Why the file could not be opened, if it could not. Such a tab does not follow the file.
    pub fn failure(&self) -> Option<&str> {
        self.opened.as_ref().err().map(String::as_str)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Changes whenever the editor's text does.
    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// Called when the tab is selected or deselected: only the selected tab's WebView
    /// may be on screen, and the selected tab takes the keyboard.
    pub fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active = active;
        if !active {
            self.spots.cancel();
        }
        self.refresh_webview(cx);
        self.pictures_on_screen(cx);
        if active {
            self.focus(window, cx);
        }
    }

    /// Give the document the keyboard.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.mode, &self.editor) {
            (Mode::Source, Some(_)) => self.focus_editor(window, cx),
            _ => self.focus_handle.focus(window, cx),
        }
    }

    /// Called by the window while a prompt covers it. A question stops placing: the
    /// user has moved on to it.
    pub fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.covered != covered {
            self.covered = covered;
            if covered {
                self.spots.cancel();
            }
            self.refresh_webview(cx);
        }
    }

    /// How wide the document is about to be drawn: told by the window, which knows it before
    /// the document is laid out, so that the text is in its column from the first frame.
    pub fn set_width(&mut self, width: Pixels) {
        self.width = width;
    }

    /// Whether the HTML page is on the screen, over whatever the window draws there.
    pub fn shows_page(&self) -> bool {
        self.mode == Mode::View && self.webview.is_some()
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
        self.page_loads = Some(preview.loads);
        self.webview = Some(cx.new(|_| preview.webview));
        self.page_window = Default::default();
        self.host = linux::window_id(window);
    }

    /// Give the HTML page the keyboard, as a click in it does.
    #[cfg(not(target_os = "macos"))]
    pub fn give_page_keyboard(&self, cx: &App) {
        if let Some(webview) = self.webview.as_ref().filter(|_| self.shows_page())
            && let Err(error) = webview.read(cx).focus()
        {
            eprintln!("the page did not get the keyboard: {error}");
        }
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
        self.make_editor(text, window, cx);
    }

    /// Make the source editor, holding `text`.
    fn make_editor(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut colors = None;
        let syntax = self.syntax();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .searchable(true);
            colors = syntax.map(|syntax| SyntaxColors::new(syntax, text.len(), &mut state, cx));
            state.default_value(text)
        });
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.text_changed();
                this.recheck_colors(cx);
                this.recheck_dirty(window, cx);
            }
        });
        self.subscriptions.push(subscription);
        // Composing text sends no change event; its end shows only as a notify.
        let subscription = cx.observe(&editor, |this, _, cx| this.on_editor_notify(cx));
        self.subscriptions.push(subscription);
        #[cfg(target_os = "macos")]
        {
            self.clause_marks = Some(clause::ClauseMarks::new(&editor, cx));
            let subscription = cx.observe_in(&editor, window, |this, _, window, cx| {
                this.mark_clause(window, cx);
            });
            self.subscriptions.push(subscription);
            let subscription =
                cx.observe_global_in::<gpui_kit::component::Theme>(window, Self::mark_clause);
            self.subscriptions.push(subscription);
        }
        self.editor = Some(editor);
        self.colors = colors;
    }

    fn syntax(&self) -> Option<Syntax> {
        match self.path() {
            Some(path) => Syntax::from_path(path),
            None => (self.kind == FileKind::Markdown).then_some(Syntax::Markdown),
        }
    }

    /// Color the editor's text as its name, which is new, tells.
    fn recolor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else {
            return;
        };
        let syntax = self.syntax();
        self.colors = editor.update(cx, |editor, cx| {
            let bytes = editor.text().len();
            let colors = syntax.map(|syntax| SyntaxColors::new(syntax, bytes, editor, cx));
            if colors.is_none_or(SyntaxColors::left_out) {
                SyntaxColors::clear(editor, cx);
            }
            colors
        });
    }

    /// Color the editor's text, or stop to, if it has come to another size.
    fn recheck_colors(&mut self, cx: &mut Context<Self>) {
        if let (Some(editor), Some(colors)) = (&self.editor, self.colors) {
            self.colors = Some(editor.update(cx, |editor, cx| {
                colors.resized(editor.text().len(), editor, cx)
            }));
        }
    }

    /// The editor's text changed: what was worked out from the old text is stale, and a
    /// place being shown no longer applies.
    pub(super) fn text_changed(&mut self) {
        self.edits += 1;
        self.spots.cancel();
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
            // Undone back to the file as read, while the file changed: now it can be
            // reloaded.
            if !dirty && self.disk != DiskStatus::InSync {
                self.recheck_disk();
            }
        }
    }

    fn set_dirty(&mut self, dirty: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.dirty = dirty;
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    fn current_text(&self, cx: &App) -> Option<String> {
        // So that a picture is never overwritten with what is no text of its.
        if self.kind == FileKind::Picture {
            return None;
        }
        match (&self.editor, &self.opened) {
            (Some(editor), _) => Some(editor.read(cx).value().to_string()),
            (None, Ok(opened)) => Some(opened.text.clone()),
            (None, Err(_)) => None,
        }
    }

    pub(crate) fn toggle_mode(
        &mut self,
        _: &ToggleMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = if self.mode == Mode::View {
            Mode::Source
        } else {
            Mode::View
        };
        self.set_mode(next, window, cx);
    }

    /// Whether the document shows a rendered view as well as its source.
    pub fn switches_mode(&self) -> bool {
        self.kind.renderable() && self.opened.is_ok()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode || !self.kind.renderable() || self.opened.is_err() {
            return;
        }
        let leaving = self.leave_mode(window, cx);
        self.mode = mode;
        match mode {
            Mode::Source => {
                self.ensure_editor(window, cx);
                self.refresh_webview(cx);
                self.focus_editor(window, cx);
            }
            Mode::View => {
                self.refresh_counts(cx);
                if self.kind == FileKind::Markdown
                    && let Some(text) = self.current_text(cx)
                {
                    let text_view =
                        cx.new(|cx| TextViewState::markdown(text.as_str(), cx).hit_testable(true));
                    self.set_text_view(Some(text_view), cx);
                    self.shown_text_changed(cx);
                }
                if self.kind == FileKind::Svg
                    && let Some(text) = self.current_text(cx)
                {
                    self.draw_svg_of(&text);
                }
                self.refresh_webview(cx);
                self.focus_handle.focus(window, cx);
            }
        }
        self.arrive(leaving, window, cx);
        // The tab bar shows the mode.
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// The one place that shows or hides the WebView: on screen only for the selected
    /// tab, in the rendered view, with no prompt covering the window.
    /// A page whose file changed while it was hidden is reloaded as it comes back.
    fn refresh_webview(&mut self, cx: &mut Context<Self>) {
        let visible = self.active && self.mode == Mode::View && !self.covered;
        let reload = visible && std::mem::take(&mut self.html_stale);
        let loads = self.page_loads();
        if reload && self.kind == FileKind::Svg {
            // One that is not there yet is told once it is.
            self.html_stale = !self.redraw_svg(cx);
        } else if reload && let Some(webview) = &self.webview {
            // Reloading, unlike loading the URL again, keeps the scroll position.
            if let Err(error) = webview.read(cx).raw().reload() {
                eprintln!("failed to reload the page: {error}");
            }
        }
        self.show_page(visible, (reload || loads == 0).then_some(loads), cx);
    }

    /// Show a prompt, telling the window while it is open. Resolves to the chosen answer,
    /// or `None` if the prompt went away unanswered.
    fn ask(
        &mut self,
        level: PromptLevel,
        message: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<usize>> {
        cx.emit(DocumentEvent::Prompt(true));
        let answer = window.prompt(level, message, detail, answers, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update(cx, |_, cx| cx.emit(DocumentEvent::Prompt(false)));
            answer
        })
    }

    /// Show a prompt over this document's tab, which the window selects first. The
    /// window selects it as it handles `Show`, after this update, and selecting takes
    /// the keyboard; so the prompt opens after that (deferred), takes the keyboard from
    /// this document, and gives it back to it when answered.
    fn ask_over_tab(
        &mut self,
        level: PromptLevel,
        message: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<usize>> {
        cx.emit(DocumentEvent::Show);
        let (sender, receiver) = futures::channel::oneshot::channel();
        let (message, detail, answers) = (
            message.to_owned(),
            detail.map(str::to_owned),
            answers.to_vec(),
        );
        cx.defer_in(window, move |this, window, cx| {
            let answer = this.ask(level, &message, detail.as_deref(), &answers, window, cx);
            cx.spawn(async move |_, _| {
                let _ = sender.send(answer.await);
            })
            .detach();
        });
        cx.spawn(async move |_, _| receiver.await.ok().flatten())
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        crate::settings::toggle_theme(cx);
    }
}

impl EventEmitter<DocumentEvent> for DocumentView {}
