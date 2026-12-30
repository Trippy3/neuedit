//! A window and its tabs.

#[cfg(not(target_os = "macos"))]
mod app_menu;
mod blank;
mod choose;
mod close;
mod controls;
mod detach;
mod folder_pane;
mod menus;
mod new_file;
mod notice;
mod open;
mod pane;
mod quit;
mod status;
mod update;

pub use controls::tip;

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::tabs::Tabs;

pub use choose::choose_without_window;
pub use open::{is_open_beside, open_blank, open_paths, open_untitled, open_with_settings};
pub use quit::{Dropped, close_all, confirm_quit};

use crate::actions::{NextTab, OpenSettings, PreviousTab, Save, SaveAs, ToggleMode, ToggleTheme};
use crate::assets::ICON_SETTINGS;
use crate::document_view::{DiskStatus, DocumentEvent, DocumentView, TAB_DOT, name_label, tab_dot};
use crate::look::icon;
use crate::settings;
use crate::settings_view::SettingsView;
use close::CloseState;
use detach::DraggedTab;

/// After `gpui_kit::init`.
pub fn init(cx: &mut App) {
    #[cfg(not(target_os = "macos"))]
    app_menu::init(cx);
    #[cfg(target_os = "macos")]
    let _ = cx;
}

/// "• name（外部で変更）— Neu Edit": the dot for unsaved edits, the word for a file
/// another program changed or deleted.
fn window_title(name: Option<&str>, dirty: bool, disk: &DiskStatus) -> String {
    let Some(name) = name else {
        return "Neu Edit".into();
    };
    let dot = if dirty { "• " } else { "" };
    let word = disk
        .title_word()
        .map(|word| format!("（{word}）"))
        .unwrap_or_default();
    format!("{dot}{name}{word} — Neu Edit")
}

/// In a window at most this wide, only the selected tab always has its ×: the names of the
/// others have that room.
const TIGHT: Pixels = px(480.);

/// How high the tab bar is with a tab in it.
const TAB_BAR: Pixels = px(32.);

/// What a tab shows.
#[derive(Clone)]
enum TabContent {
    Document(Entity<DocumentView>),
    /// `from_blank`: the window had no file when it was opened, and has none again after it.
    Settings {
        view: Entity<SettingsView>,
        from_blank: bool,
    },
}

struct TabEntry {
    content: TabContent,
    /// A document's events, and redrawing the tab bar and status line as it changes.
    _subscriptions: Vec<Subscription>,
}

impl TabEntry {
    fn id(&self) -> EntityId {
        match &self.content {
            TabContent::Document(document) => document.entity_id(),
            TabContent::Settings { view, .. } => view.entity_id(),
        }
    }

    fn document(&self) -> Option<&Entity<DocumentView>> {
        match &self.content {
            TabContent::Document(document) => Some(document),
            TabContent::Settings { .. } => None,
        }
    }
}

pub struct Workspace {
    tabs: Tabs<TabEntry>,
    close_state: CloseState,
    /// The window was opened without a file, and has none yet. Not so one that waits for a
    /// tab (`arriving`), which has no tab either: that one takes no files.
    blank: bool,
    /// The keyboard's place while there is no document.
    focus_handle: FocusHandle,
    blank_buttons: blank::Buttons,
    /// The system's dialog to choose files is open for this window.
    choosing: bool,
    /// Prompts open in this window. While any is, the selected WebView stays hidden.
    prompts: usize,
    /// The document whose tab is being dragged (`detach`). Cleared by any release inside
    /// the window, so it never outlives its drag.
    dragging: Option<DraggedTab>,
    /// The document shown last, which is shown again when the settings are closed. Not where
    /// its tab is: that may change meanwhile.
    last_document: Option<EntityId>,
    /// The tab this window was opened for, until it is here (`detach`).
    arriving: Option<detach::Arriving>,
    /// How far the tab bar is scrolled, when the tabs are wider than the window.
    tab_scroll: ScrollHandle,
    pane: pane::Pane,
    /// What is told for a moment under the tabs.
    notice: Option<notice::Notice>,
    #[cfg(not(target_os = "macos"))]
    app_menu: app_menu::AppMenu,
}

impl Workspace {
    fn active_document(&self) -> Option<&Entity<DocumentView>> {
        self.tabs.active_item().and_then(TabEntry::document)
    }

    fn documents(&self) -> impl Iterator<Item = &Entity<DocumentView>> {
        self.tabs.iter().filter_map(TabEntry::document)
    }

    fn position_of(&self, tab: EntityId) -> Option<usize> {
        self.tabs.position(|entry| entry.id() == tab)
    }

    fn shows_settings(&self) -> bool {
        self.tabs
            .active_item()
            .is_some_and(|tab| tab.document().is_none())
    }

    /// No file is in it: the next one may come here, also where each has its own window.
    fn without_file(&self) -> bool {
        self.blank || (!self.tabs.is_empty() && self.documents().next().is_none())
    }

    /// Select the settings of this window, which has them once at most.
    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_files() {
            return;
        }
        if let Some(index) = self.tabs.position(|tab| tab.document().is_none()) {
            self.select(index, window, cx);
            return;
        }
        let content = TabContent::Settings {
            view: cx.new(SettingsView::new),
            from_blank: self.blank,
        };
        let entry = TabEntry {
            content,
            _subscriptions: Vec::new(),
        };
        self.insert_entry(entry, window, cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        open::register(window, cx);
        close::watch_close_button(window, cx);
        #[cfg(target_os = "macos")]
        menus::watch(window, cx);
        cx.observe_window_bounds(window, |this, _, _| this.reveal_tab())
            .detach();
        // The × of another tab had it, say, and went with that tab.
        cx.on_focus_lost(window, |this, window, cx| {
            if this.active_document().is_none() {
                this.focus_shown(window, cx);
            }
        })
        .detach();
        cx.observe_window_appearance(window, |_, _, cx| settings::system_changed(cx))
            .detach();
        Self {
            tabs: Tabs::default(),
            close_state: CloseState::Idle,
            blank: false,
            focus_handle: cx.focus_handle().tab_index(0).tab_stop(false),
            blank_buttons: blank::Buttons::new(cx),
            choosing: false,
            prompts: 0,
            dragging: None,
            last_document: None,
            arriving: None,
            tab_scroll: ScrollHandle::new(),
            notice: None,
            pane: pane::Pane::default(),
            #[cfg(not(target_os = "macos"))]
            app_menu: Default::default(),
        }
    }

    fn add(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let document = cx.new(|cx| DocumentView::new(path, window, cx));
        self.insert(document, window, cx);
    }

    /// Add `document` as the last tab, and select it.
    fn insert(
        &mut self,
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = Self::entry(document, window, cx);
        self.insert_entry(entry, window, cx);
    }

    fn insert_entry(&mut self, entry: TabEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.blank = false;
        self.show_active(false, window, cx);
        self.tabs.push(entry);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn entry(
        document: Entity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabEntry {
        TabEntry {
            _subscriptions: vec![
                cx.subscribe_in(&document, window, Self::on_document_event),
                cx.observe(&document, |_, _, cx| cx.notify()),
            ],
            content: TabContent::Document(document),
        }
    }

    /// Read the file of the tab at `index` again, if it could not be opened before.
    fn try_again(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let failed = self.tabs.get(index).and_then(|tab| {
            let document = tab.document()?.read(cx);
            document.failure()?;
            document.path().map(Path::to_path_buf)
        });
        let Some(path) = failed else {
            return;
        };
        let document = cx.new(|cx| DocumentView::new(path, window, cx));
        let entry = Self::entry(document, window, cx);
        self.tabs.replace(index, entry);
        if self.tabs.active() == Some(index) {
            self.show_active(true, window, cx);
        }
        self.update_title(window, cx);
        cx.notify();
    }

    fn on_document_event(
        &mut self,
        document: &Entity<DocumentView>,
        event: &DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::Changed => self.update_title(window, cx),
            DocumentEvent::Prompt(open) => self.prompt_shown(*open, cx),
            DocumentEvent::Show => self.show_document(document, window, cx),
        }
        cx.notify();
    }

    /// Count the prompts open in the window; while any is, the selected document is
    /// covered (its WebView, drawn above GPUI, is hidden so the prompt shows).
    fn prompt_shown(&mut self, open: bool, cx: &mut Context<Self>) {
        self.prompts = if open {
            self.prompts + 1
        } else {
            self.prompts.saturating_sub(1)
        };
        let covered = self.prompts > 0;
        if let Some(document) = self.active_document() {
            document.update(cx, |document, cx| document.set_covered(covered, cx));
        }
    }

    /// Show or hide the selected tab's document (its WebView, its keyboard focus).
    fn show_active(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let covered = self.prompts > 0;
        if shown {
            self.reveal_tab();
        }
        match self.tabs.active_item().map(|tab| &tab.content) {
            Some(TabContent::Document(document)) => {
                self.last_document = Some(document.entity_id());
                document.update(cx, |document, cx| {
                    document.set_covered(covered, cx);
                    document.set_active(shown, window, cx);
                });
            }
            Some(TabContent::Settings { view, .. }) if shown => {
                view.update(cx, |view, cx| view.shown(window, cx));
            }
            _ => {}
        }
    }

    /// Scroll the tab bar to the selected tab: opened last, selected with a key, or in a
    /// window made narrower, it may be past the end of the bar.
    fn reveal_tab(&self) {
        if let Some(index) = self.tabs.active() {
            self.tab_scroll.scroll_to_item(index);
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active() == Some(index) {
            return;
        }
        self.show_active(false, window, cx);
        self.tabs.select(index);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn cycle(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show_active(false, window, cx);
        self.tabs.cycle(forward);
        self.show_active(true, window, cx);
        self.update_title(window, cx);
        cx.notify();
    }

    fn update_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_pane(cx);
        if self.shows_settings() {
            window.set_window_title("設定 — Neu Edit");
            return;
        }
        let title = match self.active_document() {
            Some(document) => {
                let document = document.read(cx);
                window_title(
                    Some(&document.name()),
                    document.is_dirty(),
                    document.disk_status(),
                )
            }
            None => window_title(None, false, &DiskStatus::InSync),
        };
        window.set_window_title(&title);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle(true, window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle(false, window, cx);
    }

    fn with_document(
        &self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut DocumentView, &mut Context<DocumentView>),
    ) {
        if let Some(document) = self.active_document() {
            document.update(cx, act);
        }
    }

    fn tab_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        // Tabs of files that share a name say which folder each is in.
        let paths: Vec<PathBuf> = self
            .documents()
            .filter_map(|document| Some(document.read(cx).path()?.to_path_buf()))
            .collect();
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let mut hints = ne_core::tabs::folder_hints(&paths).into_iter();
        let tight = window.viewport_size().width <= TIGHT;
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let id = tab.id();
            let selected = self.tabs.active() == Some(index);
            let document = tab.document().map(|document| document.read(cx));
            let label = document.map_or("設定".into(), DocumentView::name);
            let hint = document
                .and_then(DocumentView::path)
                .and_then(|_| hints.next().flatten());
            let icon_color = if selected {
                cx.theme().tab_active_foreground
            } else {
                cx.theme().tab_foreground
            };
            let close = {
                let this = this.clone();
                Button::new(("close-tab", index))
                    .ghost()
                    .xsmall()
                    .label("×")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = this.update(cx, |this, cx| this.close(id, window, cx));
                    })
            };
            let dot =
                document.and_then(|document| tab_dot(document.is_dirty(), document.disk_status()));
            let group = SharedString::from(format!("tab-{index}"));
            let end = if tight && !selected {
                h_flex().relative().children(dot).child(
                    div()
                        .absolute()
                        .right_0()
                        .bg(cx.theme().tab_bar)
                        .invisible()
                        .group_hover(group.clone(), |style| style.visible())
                        .child(close),
                )
            } else {
                // The dot's room is kept, or the tabs would shift at the first edit.
                let dot = div().size(TAB_DOT).children(dot);
                h_flex().gap_1().items_center().child(dot).child(close)
            };
            let dragged = DraggedTab::new(id, tab.document().cloned(), label.clone());
            let (start, drop, middle) = (this.clone(), this.clone(), this.clone());
            // The tab's prefix sits outside the tab, so the mark goes with the close button.
            let aria_label = match &hint {
                Some(hint) => format!("{label} — {hint}"),
                None => label.clone(),
            };
            Tab::new()
                .group(group)
                .aria_label(aria_label)
                .on_drag(dragged, move |dragged, _, _, cx| {
                    let _ = start.update(cx, |this, _| this.start_tab_drag(dragged));
                    dragged.view(cx)
                })
                .drag_over::<DraggedTab>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                .on_drop(move |dragged: &DraggedTab, _, cx| {
                    let _ = drop.update(cx, |this, cx| this.drop_tab(dragged, index, cx));
                })
                // A middle click closes the tab, as its × does (asking about unsaved edits).
                .on_mouse_up(MouseButton::Middle, move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = middle.update(cx, |this, cx| this.close(id, window, cx));
                })
                .child(match document {
                    Some(document) => name_label(
                        ("tab-name", index),
                        label,
                        document.shown_path(),
                        document.disk_status(),
                        document.disk_note(),
                        cx,
                    )
                    .into_any_element(),
                    None => h_flex()
                        .gap(px(7.))
                        .child(icon(ICON_SETTINGS, px(16.), icon_color))
                        .child(div().line_height(relative(1.5)).child(label))
                        .into_any_element(),
                })
                .children(hint.map(|hint| {
                    div()
                        .flex_none()
                        .ml_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint)
                }))
                .suffix(end)
        });
        TabBar::new("tabs")
            // As high as with tabs in it, which it has soon.
            .min_h(TAB_BAR)
            .selected_index(self.tabs.active().unwrap_or_default())
            .track_scroll(&self.tab_scroll)
            .children(tabs)
            .prefix(self.leading_controls(cx))
            .suffix(self.controls(cx))
            .on_click(move |index, window, cx| {
                let _ = this.update(cx, |this, cx| this.select(*index, window, cx));
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_document().cloned();
        let settings = match self.tabs.active_item().map(|tab| &tab.content) {
            Some(TabContent::Settings { view, .. }) => Some(view.clone()),
            _ => None,
        };
        // An HTML page is a window of its own, above all that is drawn here: the notice
        // takes room from it. Elsewhere it floats, so that the text does not move.
        let over_page = active
            .as_ref()
            .is_some_and(|document| document.read(cx).shows_page());
        let (above, floating) = match self.notice_card(cx) {
            Some(card) if over_page => (Some(card.flex_none().py_2()), None),
            card => (None, card.map(|card| card.absolute().top_3().left_0())),
        };
        let saves_as = active
            .as_ref()
            .is_some_and(|document| document.read(cx).can_save_as());
        let pane = self.pane(window, cx);
        let blank = self.blank.then(|| {
            self.blank_buttons.keyboard.look(window, cx);
            self.blank_view(window, cx)
        });
        #[cfg(target_os = "macos")]
        let switches_mode = self.switches_mode(cx);
        // Elsewhere nothing shows that the key does nothing here.
        #[cfg(not(target_os = "macos"))]
        let switches_mode = active.is_some();
        v_flex()
            .id("workspace")
            .on_action(cx.listener(Self::choose_files))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::show_update))
            .on_action(cx.listener(Self::new_file))
            .when(settings.is_none(), |this| {
                this.on_action(cx.listener(Self::toggle_folders))
            })
            // From the folder pane, or without a file; the document has its own.
            // The menu bar of macOS offers what is handled here, and greys out the rest.
            .when(switches_mode, |this| {
                this.on_action(cx.listener(|this, action: &ToggleMode, window, cx| {
                    this.with_document(cx, |document, cx| document.toggle_mode(action, window, cx))
                }))
            })
            .when(active.is_some(), |this| {
                this.on_action(cx.listener(|this, action: &Save, window, cx| {
                    this.with_document(cx, |document, cx| document.save(action, window, cx))
                }))
                .when(saves_as, |this| {
                    this.on_action(cx.listener(|this, action: &SaveAs, window, cx| {
                        this.with_document(cx, |document, cx| document.save_as(action, window, cx))
                    }))
                })
                // Says so if it is the only tab.
                .on_action(cx.listener(Self::move_to_new_window))
            })
            .on_action(|_: &ToggleTheme, _, cx| settings::toggle_theme(cx))
            .on_action(cx.listener(Self::close_tab))
            .when(self.tabs.len() > 1, |this| {
                this.on_action(cx.listener(Self::next_tab))
                    .on_action(cx.listener(Self::previous_tab))
            })
            .map(|this| {
                #[cfg(target_os = "macos")]
                let this = crate::macos::window_actions(this);
                #[cfg(not(target_os = "macos"))]
                let this = Self::menu_actions(this, cx);
                this
            })
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up_outside))
            // Released inside, a tab's drag is over: dropped on a tab or nowhere.
            .capture_any_mouse_up(cx.listener(|this, _, _, _| this.dragging = None))
            .size_full()
            .bg(cx.theme().background)
            .child(self.tab_bar(window, cx))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(pane)
                    .child(
                        v_flex().flex_1().min_w_0().h_full().children(above).child(
                            div()
                                .relative()
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .children(active)
                                .children(settings)
                                .children(blank)
                                .children(floating),
                        ),
                    ),
            )
            .child(self.status_bar(cx))
    }
}
