//! The menu at the right end of the tab bar, everywhere but on macOS, whose menu bar has the
//! same. What it offers is `ne_core::menu::WINDOW`; what can be used is what the place that had
//! the keyboard answers to, so that nothing here decides it a second time.

use gpui_kit::assets::IconName;
use gpui_kit::base::actions::{SelectLeft, SelectRight};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::menu::{Command, Item, State, WINDOW};
use ne_core::shortcut::Shortcut;

use super::Workspace;
use super::controls::tip;
use crate::actions::{OpenMenu, ShowUpdate, action_for};
use crate::document_view::DocumentView;
use crate::update;

actions!(app_menu, [About, EnterSubmenu]);

const CONTEXT: &str = "AppMenu";
const WIDTH: Pixels = px(240.);
/// The mark at the button that something in the menu is new.
const NEW: u32 = 0x268bd2;
const REPOSITORY: &str = "https://github.com/Trippy3/neuedit";

/// The menu of a window.
#[derive(Default)]
pub(super) struct AppMenu {
    open: Option<Open>,
    /// What the button was pressed on: it takes the keyboard, and pressing it closes the menu,
    /// both before it is clicked.
    pressed: Option<Pressed>,
}

struct Open {
    menu: Entity<PopupMenu>,
    /// The HTML page that had the keyboard. It is a window of its own, so it does not get it
    /// back with GPUI's focus.
    page: Option<Entity<DocumentView>>,
    _dismissed: Subscription,
}

struct Pressed {
    focused: Option<FocusHandle>,
    open: bool,
}

/// After `gpui_kit::init`: of two bindings, the later one counts.
pub fn init(cx: &mut App) {
    let context = format!("{CONTEXT} > PopupMenu");
    cx.bind_keys([KeyBinding::new("right", EnterSubmenu, Some(&context))]);
}

fn action(command: Command) -> Box<dyn Action> {
    match command {
        Command::Own(shortcut) => action_for(shortcut),
        Command::About => Box::new(About),
        Command::Update => Box::new(ShowUpdate),
        Command::Undo => Box::new(Undo),
        Command::Redo => Box::new(Redo),
        Command::Cut => Box::new(Cut),
        Command::Copy => Box::new(Copy),
        Command::Paste => Box::new(Paste),
        Command::SelectAll => Box::new(SelectAll),
        Command::Find => Box::new(Search),
    }
}

/// What the menu is made for, looked at once when it opens.
#[derive(Clone)]
struct Now {
    state: State,
    switches_mode: bool,
    /// What had the keyboard, and gets the actions.
    from: FocusHandle,
}

impl Now {
    fn can(&self, command: Command, window: &Window, cx: &App) -> bool {
        // Its key is always taken, or it would do something else in the editor.
        let shown = command != Command::Own(Shortcut::ToggleMode) || self.switches_mode;
        shown && window.is_action_available_in(&*action(command), &self.from, cx)
    }

    fn fill(
        &self,
        menu: PopupMenu,
        items: &[Item],
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let menu = menu.action_context(self.from.clone());
        items.iter().fold(menu, |menu, item| match *item {
            Item::Line => menu.separator(),
            Item::Do(command) if !command.is_there(self.state) => menu,
            Item::Do(command) => {
                let label = command.says(self.state, false);
                let can = self.can(command, window, cx);
                match command.checked(self.state) {
                    Some(checked) => {
                        menu.menu_with_check_and_disabled(label, checked, action(command), !can)
                    }
                    None => menu.menu_with_enable(label, action(command), can),
                }
            }
            Item::Menu(title, items) => {
                let now = self.clone();
                menu.submenu(title, window, cx, move |menu, window, cx| {
                    now.fill(menu, items, window, cx)
                })
            }
        })
    }
}

impl Workspace {
    pub(super) fn toggle_menu(
        &mut self,
        _: &OpenMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = window.focused(cx);
        self.toggle_menu_from(focused, window, cx);
    }

    /// Open the menu for what has the keyboard, `from`, or close it.
    fn toggle_menu_from(
        &mut self,
        from: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.app_menu.open {
            open.menu.focus_handle(cx).focus(window, cx);
            // It gives the keyboard back, and tells `menu_closed`.
            window.dispatch_action(Box::new(gpui_kit::base::actions::Cancel), cx);
            return;
        }
        if window.has_active_prompt() {
            return;
        }
        let from = from.unwrap_or_else(|| self.focus_handle.clone());
        let page = self.active_document().cloned().filter(|document| {
            document.read(cx).shows_page() && document.focus_handle(cx).contains(&from, window)
        });
        let now = Now {
            state: self.menu_state(cx),
            switches_mode: self.switches_mode(cx),
            from,
        };
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            now.fill(menu.min_w(WIDTH), WINDOW, window, cx)
        });
        let dismissed = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.menu_closed(window, cx);
        });
        menu.focus_handle(cx).focus(window, cx);
        self.app_menu.open = Some(Open {
            menu,
            page,
            _dismissed: dismissed,
        });
        self.page_makes_room(true, cx);
        update::saw(cx);
        cx.notify();
    }

    fn menu_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.app_menu.open.take() else {
            return;
        };
        self.page_makes_room(false, cx);
        // What was chosen may have asked something, or shown another file.
        let selected = self.active_document();
        if let Some(page) = open.page.filter(|page| selected == Some(page))
            && !window.has_active_prompt()
        {
            page.read(cx).give_page_keyboard(cx);
        }
        cx.notify();
    }

    /// Only GPUI Fast draws a menu above an HTML page. Without it, the page is hidden.
    fn page_makes_room(&mut self, open: bool, cx: &mut Context<Self>) {
        if cfg!(not(feature = "gpui-fast")) {
            self.prompt_shown(open, cx);
        }
    }

    /// The menu opens to the left of its items at the window's right end, and there GPUI Kit
    /// goes into it with the left key only, though the items point to the right.
    fn enter_submenu(&mut self, _: &EnterSubmenu, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.app_menu.open else {
            return;
        };
        let first = open.menu.focus_handle(cx);
        let was_in_first = first.is_focused(window);
        window.dispatch_action(Box::new(SelectRight), cx);
        window.defer(cx, move |window, cx| {
            if was_in_first && first.is_focused(window) {
                window.dispatch_action(Box::new(SelectLeft), cx);
            }
        });
    }

    fn show_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Neu Edit {}", env!("CARGO_PKG_VERSION"));
        let detail = format!("ライセンス: {}\n{REPOSITORY}", env!("CARGO_PKG_LICENSE"));
        let answers = [PromptButton::cancel("閉じる")];
        let closed = window.prompt(PromptLevel::Info, &title, Some(&detail), &answers, cx);
        self.covered_until(closed, cx);
    }

    /// The actions of the menu itself.
    pub(super) fn menu_actions<E: InteractiveElement>(element: E, cx: &mut Context<Self>) -> E {
        element
            .on_action(cx.listener(Self::toggle_menu))
            .on_action(cx.listener(Self::show_about))
    }

    pub(super) fn menu_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let menu = self.app_menu.open.as_ref().map(|open| open.menu.clone());
        let this = cx.entity().downgrade();
        let button = Button::new("menu")
            .small()
            .ghost()
            .icon(IconName::Menu)
            .tooltip(tip("メニュー", Shortcut::Menu));
        let popover = Popover::new("app-menu")
            .appearance(false)
            .overlay_closable(false)
            .anchor(Anchor::TopRight)
            .open(menu.is_some())
            .on_open_change(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.menu_clicked(window, cx));
            })
            .trigger(button)
            .when_some(menu, |this, menu| {
                this.track_focus(&menu.focus_handle(cx))
                    .content(move |_, _, cx| {
                        // Its shadow, which has the edge, is not seen above a page.
                        div()
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded(cx.theme().radius)
                            .child(menu.clone())
                    })
            });
        // There is something new in it.
        let dot = update::is_unseen(cx).then(|| {
            div()
                .absolute()
                .top(px(2.))
                .right(px(2.))
                .size(px(6.))
                .rounded_full()
                .bg(rgb(NEW))
        });
        div()
            .relative()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::enter_submenu))
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                this.app_menu.pressed = Some(Pressed {
                    focused: window.focused(cx),
                    open: this.app_menu.open.is_some(),
                });
            }))
            .child(popover)
            .children(dot)
    }

    fn menu_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.app_menu.pressed.take() {
            // Pressing the button has closed it.
            Some(Pressed { open: true, .. }) => {}
            Some(Pressed { focused, .. }) => self.toggle_menu_from(focused, window, cx),
            None => self.toggle_menu(&OpenMenu, window, cx),
        }
    }
}
