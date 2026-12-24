//! The files of a folder, beside the document (`ne_core::folder_tree`).
//!
//! Nothing is read or watched while the pane is hidden. Shown, it reads the folders that
//! are open in it, in the background, and watches those. Everything in them is listed; a
//! file that cannot be opened is grey. That takes reading the start of each file, so it is
//! looked into for the rows on the screen only.
//!
//! The root stays as files under it are opened, so the files around them stay in sight.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::folder_tree::{FolderTree, Item, Row, Wanted, can_open, read_folder};

use crate::disk_watch::{self, WatchId};
use crate::theme;

const ROW: Pixels = px(26.);
const INDENT: Pixels = px(14.);
/// The rows Page Up and Page Down go.
const PAGE: isize = 20;

const CANNOT_OPEN: &str = "Neu Edit では開けません\nUTF-8 でないか、10 MB 超です";

pub(super) enum PaneEvent {
    Open(PathBuf),
    /// A pane without a folder asks for one.
    ChooseFolder,
    /// Escape: the keyboard goes back to the document.
    Leave,
}

/// Whether a file can be opened, as last looked into.
#[derive(Clone, Copy, Default)]
struct Check {
    /// `None` until known: shown as if it can.
    can_open: Option<bool>,
    /// The turn it was last asked in.
    turn: u64,
}

pub(super) struct FolderPane {
    /// `None` until there is a file, whose folder is shown, or one was chosen.
    tree: Option<FolderTree>,
    rows: Vec<Row>,
    shown: bool,
    /// The selected document's path, as it was opened and with the links in its folder's
    /// path followed: the tree may show it by either.
    current: Option<[PathBuf; 2]>,
    /// The row the keyboard is at.
    cursor: Option<PathBuf>,
    /// Scroll to this one once it is listed.
    to_reveal: Option<PathBuf>,
    checks: HashMap<PathBuf, Check>,
    /// Counts what makes the checks old.
    turn: u64,
    scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
    ping: disk_watch::Ping,
    watch: Option<(WatchId, Vec<PathBuf>)>,
    _changes: Task<()>,
}

impl EventEmitter<PaneEvent> for FolderPane {}

impl Focusable for FolderPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// `path` with the links in its folder's path followed, and `..` gone.
fn resolved(path: &Path) -> PathBuf {
    match (path.parent().map(Path::canonicalize), path.file_name()) {
        (Some(Ok(folder)), Some(name)) => folder.join(name),
        _ => path.to_path_buf(),
    }
}

impl FolderPane {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let (ping, mut pings) = mpsc::unbounded();
        cx.on_release(|this, cx| this.stop_watching(cx)).detach();
        Self {
            tree: None,
            rows: Vec::new(),
            shown: false,
            current: None,
            cursor: None,
            to_reveal: None,
            checks: HashMap::new(),
            turn: 1,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            ping,
            watch: None,
            _changes: cx.spawn(async move |this, cx| {
                while pings.next().await.is_some() {
                    if this.update(cx, |this, cx| this.changed(cx)).is_err() {
                        break;
                    }
                }
            }),
        }
    }

    pub(super) fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown {
            self.changed(cx);
        } else {
            self.stop_watching(cx);
        }
    }

    /// The selected document is `path` now. A pane without a folder shows the one it is in.
    pub(super) fn set_current(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        if self.current.as_ref().map(|current| current[0].as_path()) == path {
            return;
        }
        self.current = path.map(|path| [path.to_path_buf(), resolved(path)]);
        if self.tree.is_none()
            && let Some(folder) = (self.current.as_ref()).and_then(|current| current[1].parent())
        {
            self.tree = Some(FolderTree::new(folder.to_path_buf()));
            self.to_reveal = self.current.as_ref().map(|current| current[1].clone());
            self.list(cx);
        }
        cx.notify();
    }

    pub(super) fn set_root(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.tree = Some(FolderTree::new(folder));
        self.cursor = None;
        self.list(cx);
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else {
            return;
        };
        let old = tree.root().to_path_buf();
        if tree.go_up() {
            self.to_reveal = Some(old);
            self.list(cx);
        }
    }

    /// Show where the selected document is.
    fn reveal_current(&mut self, cx: &mut Context<Self>) {
        let (Some(tree), Some([_, path])) = (&mut self.tree, &self.current) else {
            return;
        };
        tree.reveal(path);
        self.cursor = Some(path.clone());
        self.to_reveal = Some(path.clone());
        self.list(cx);
    }

    /// Something changed in the folders shown, or may have while they were hidden.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        if let Some(tree) = &mut self.tree {
            tree.refresh();
        }
        self.list(cx);
    }

    /// Show the tree as it is now, and ask for what it lacks.
    fn list(&mut self, cx: &mut Context<Self>) {
        let (true, Some(tree)) = (self.shown, &mut self.tree) else {
            return;
        };
        let wanted = tree.take_wanted();
        self.rows = tree.rows();
        let folders = tree.shown_folders();
        // Before they are read: a change after that is then not missed.
        if (self.watch.as_ref()).is_none_or(|(_, watched)| *watched != folders) {
            let watch = disk_watch::watch_folders(folders.clone(), self.ping.clone(), cx);
            self.stop_watching(cx);
            self.watch = Some((watch, folders));
        }
        for wanted in wanted {
            Self::read(wanted, cx);
        }
        let to_reveal = self
            .to_reveal
            .as_deref()
            .and_then(|path| self.index_of(path));
        if let Some(index) = to_reveal {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            self.to_reveal = None;
        }
        cx.notify();
    }

    fn read(wanted: Wanted, cx: &mut Context<Self>) {
        let folder = wanted.folder.clone();
        let reading = cx.background_spawn(async move { read_folder(&folder) });
        cx.spawn(async move |this, cx| {
            let read = reading.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(tree) = &mut this.tree
                    && tree.take_read(&wanted, read)
                {
                    this.list(cx);
                }
            });
        })
        .detach();
    }

    fn stop_watching(&mut self, cx: &mut App) {
        if let Some((watch, _)) = self.watch.take() {
            disk_watch::unwatch(watch, cx);
        }
    }

    fn index_of(&self, path: &Path) -> Option<usize> {
        (self.rows.iter()).position(|row| row.item.path() == Some(path))
    }

    /// Look into the files of `rows` that were not since the last change.
    fn check(&mut self, rows: std::ops::Range<usize>, cx: &mut Context<Self>) {
        let mut asked = Vec::new();
        for row in &self.rows[rows] {
            let Item::File { path } = &row.item else {
                continue;
            };
            let check = self.checks.entry(path.clone()).or_default();
            if check.turn < self.turn {
                check.turn = self.turn;
                asked.push(path.clone());
            }
        }
        if asked.is_empty() {
            return;
        }
        let checking = cx.background_spawn(async move {
            let check = |path: PathBuf| {
                let can_open = can_open(&path);
                (path, can_open)
            };
            asked.into_iter().map(check).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let checked = checking.await;
            let _ = this.update(cx, |this, cx| {
                for (path, can_open) in checked {
                    this.checks.entry(path).or_default().can_open = Some(can_open);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cannot_open(&self, path: &Path) -> bool {
        (self.checks.get(path)).is_some_and(|check| check.can_open == Some(false))
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.rows.get(index).map(|row| row.item.clone()) else {
            return;
        };
        self.cursor = item.path().map(Path::to_path_buf);
        match item {
            Item::Folder { path, .. } => {
                if let Some(tree) = &mut self.tree {
                    tree.toggle(&path);
                }
                self.list(cx);
            }
            Item::File { path } if !self.cannot_open(&path) => cx.emit(PaneEvent::Open(path)),
            Item::File { .. } | Item::Empty | Item::Unreadable => {}
        }
        cx.notify();
    }

    fn move_cursor(&mut self, to: usize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let to = to.min(last);
        if let Some(path) = self.rows[to].item.path() {
            self.cursor = Some(path.to_path_buf());
        }
        self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let at = self.cursor.as_deref().and_then(|path| self.index_of(path));
        let by = |rows: isize| at.map_or(0, |at| at.saturating_add_signed(rows));
        match event.keystroke.key.as_str() {
            "down" => self.move_cursor(by(1), cx),
            "up" => self.move_cursor(by(-1), cx),
            "pagedown" => self.move_cursor(by(PAGE), cx),
            "pageup" => self.move_cursor(by(-PAGE), cx),
            "home" => self.move_cursor(0, cx),
            "end" => self.move_cursor(usize::MAX, cx),
            "right" => match at.map(|at| (at, &self.rows[at].item)) {
                Some((at, Item::Folder { open: false, .. })) => self.activate(at, cx),
                Some((at, Item::Folder { open: true, .. })) => self.move_cursor(at + 1, cx),
                _ => {}
            },
            "left" => match at.map(|at| (at, &self.rows[at].item, self.rows[at].depth)) {
                Some((at, Item::Folder { open: true, .. }, _)) => self.activate(at, cx),
                Some((at, _, depth)) if depth > 0 => {
                    let above = self.rows[..at].iter().rposition(|row| row.depth < depth);
                    self.move_cursor(above.unwrap_or_default(), cx);
                }
                _ => {}
            },
            "enter" | "space" => {
                if let Some(at) = at {
                    self.activate(at, cx);
                }
            }
            "escape" => cx.emit(PaneEvent::Leave),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn header(&self, tree: &FolderTree, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let root = tree.root();
        let name = root.file_name().map_or_else(
            || root.to_string_lossy().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let whole: SharedString = root.to_string_lossy().into_owned().into();
        h_flex()
            .flex_none()
            .h(px(32.))
            .pl_3()
            .pr_1p5()
            .items_center()
            .child(
                div()
                    .id("folder-name")
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name)
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)),
            )
            .child(
                Button::new("folder-current")
                    .xsmall()
                    .ghost()
                    .icon(IconName::LocateFixed)
                    .tooltip("開いているファイルの場所を表示")
                    .on_click(cx.listener(|this, _, _, cx| this.reveal_current(cx))),
            )
            .child(
                Button::new("folder-up")
                    .xsmall()
                    .ghost()
                    .icon(IconName::ArrowUp)
                    .tooltip("上のフォルダーへ")
                    .on_click(cx.listener(|this, _, _, cx| this.go_up(cx))),
            )
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let Row { depth, item } = &self.rows[index];
        let muted = cx.theme().muted_foreground;
        let row = h_flex()
            .id(index)
            .w_full()
            .h(ROW)
            .pl(px(8.) + INDENT * *depth as f32)
            .pr_2()
            .gap_1()
            .items_center()
            .border_1()
            .border_color(transparent_black());
        let Some(path) = item.path() else {
            let told = match item {
                Item::Unreadable => "読み込めません",
                _ => "空のフォルダー",
            };
            return row
                .pl(px(28.) + INDENT * *depth as f32)
                .text_color(muted)
                .child(told)
                .into_any_element();
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_current = (self.current.as_ref())
            .is_some_and(|current| current.iter().any(|current| current == path));
        let cannot_open = self.cannot_open(path);
        let (chevron, icon) = match item {
            Item::Folder { open: true, .. } => (Some(IconName::ChevronDown), IconName::FolderOpen),
            Item::Folder { open: false, .. } => (Some(IconName::ChevronRight), IconName::Folder),
            _ => (None, IconName::File),
        };
        let expanded = match item {
            Item::Folder { open, .. } => Some(*open),
            _ => None,
        };
        let hover = cx.theme().foreground.opacity(0.06);
        row.role(gpui_kit::Role::TreeItem)
            .aria_label(name.clone())
            .aria_selected(is_current)
            .when_some(expanded, |this, expanded| this.aria_expanded(expanded))
            .child(
                div()
                    .flex_none()
                    .size(px(14.))
                    .text_color(muted)
                    .children(chevron.map(|chevron| Icon::new(chevron).size(px(14.)))),
            )
            .child(Icon::new(icon).size(px(14.)).text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .when(cannot_open, |this| {
                this.opacity(0.45)
                    .tooltip(|window, cx| Tooltip::new(CANNOT_OPEN).build(window, cx))
            })
            .when(!cannot_open, |this| {
                this.when(!is_current, |this| this.hover(move |style| style.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.activate(index, cx)))
            })
            .when(is_current, |this| this.bg(hsla_blue(0.18)))
            .when(focused && self.cursor.as_deref() == Some(path), |this| {
                this.border_color(hsla_blue(0.8))
            })
            .into_any_element()
    }
}

fn hsla_blue(opacity: f32) -> Hsla {
    Hsla::from(rgb(theme::BLUE)).opacity(opacity)
}

impl Render for FolderPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.tree.as_ref().map(|tree| self.header(tree, cx));
        let has_folder = header.is_some();
        let rows = uniform_list(
            "folder-rows",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, window, cx| {
                this.check(range.clone(), cx);
                let focused = this.focus_handle.is_focused(window);
                range
                    .map(|index| this.row(index, focused, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let choose = Button::new("choose-folder")
            .small()
            .outline()
            .label("フォルダーを選ぶ")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::ChooseFolder)));
        v_flex()
            .id("folders")
            .role(gpui_kit::Role::Tree)
            .aria_label("フォルダー")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .text_sm()
            .children(header)
            .when(has_folder, |this| {
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(rows)
                        .vertical_scrollbar(&self.scroll),
                )
            })
            .when(!has_folder, |this| {
                this.child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(choose),
                )
            })
    }
}
