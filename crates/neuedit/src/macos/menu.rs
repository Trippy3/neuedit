//! The menu bar of macOS. It has nothing that the window does not offer: the items run the
//! actions of `ne_core::shortcut`, or those of the editor.

use std::cell::Cell;

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
use ne_core::menu::{Command, State};
use ne_core::shortcut::Shortcut;
use ne_core::update::Version;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAboutPanelOptionVersion, NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSMenu,
};
use objc2_foundation::{NSBundle, NSDictionary, NSString};

use crate::actions::{
    CloseTab, MoveToNewWindow, NewFile, NextTab, OpenFiles, OpenSettings, OwnSize, PreviousTab,
    Quit, Save, SaveAs, ShowUpdate, ToggleFolders, ToggleMode, ToggleTheme, ZoomIn, ZoomOut,
    ZoomToFit,
};
use crate::update;

actions!(macos, [About, HideApp, HideOthers, ShowAll, Minimize, Zoom]);

/// The name macOS keeps its own list of windows under.
const WINDOWS: &str = "ウインドウ";
const VIEW: &str = "表示";
/// The items of `VIEW` whose words follow what the window in use shows.
const FOLLOWING: [Command; 2] = [
    Command::Own(Shortcut::ToggleMode),
    Command::Own(Shortcut::ToggleFolders),
];
const DARK: Command = Command::Own(Shortcut::ToggleTheme);

/// What the item says as long as no window shows anything else.
fn says(command: Command) -> &'static str {
    command.label(State::default(), true)
}

thread_local! {
    /// The version that the item for an update names.
    static NEWER: Cell<Option<Version>> = const { Cell::new(None) };
    /// What the menu says now: this is asked at every change in a window.
    static TOLD: Cell<State> = const {
        Cell::new(State {
            source: false,
            sidebar: false,
            dark: false,
            newer: None,
        })
    };
}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.on_action(|_: &About, _| show_about());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.set_menus(menus(cx.theme().mode.is_dark()));
    name_windows_menu();
    tell_newer(update::newer(cx));
    cx.observe_global::<Theme>(|cx| tell_dark(cx.theme().mode.is_dark()))
        .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            tell(State::default());
        }
    })
    .detach();
}

/// The menu `title`. Its items are changed in place: GPUI can only make the whole menu bar
/// anew, keeps what the former one needed, and macOS would lose its list of windows.
fn menu(title: &str) -> Option<Retained<NSMenu>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.mainMenu()?
        .itemWithTitle(&NSString::from_str(title))?
        .submenu()
}

/// Say what the items of `VIEW` would do in the window in use.
pub fn tell(shown: State) {
    if TOLD.replace(shown) == shown {
        return;
    }
    let Some(menu) = menu(VIEW) else {
        return;
    };
    for command in FOLLOWING {
        // Whatever it says now: one of the two.
        let title = |source, sidebar| {
            let shown = State {
                source,
                sidebar,
                ..State::default()
            };
            NSString::from_str(command.label(shown, true))
        };
        let item = [title(false, false), title(true, true)]
            .iter()
            .find_map(|title| menu.itemWithTitle(title));
        if let Some(item) = item {
            item.setTitle(&title(shown.source, shown.sidebar));
        }
    }
}

/// Offer the update to `newer`, right below what tells about Neu Edit. Without one, the item is
/// there and hidden.
pub fn tell_newer(newer: Option<Version>) {
    let title = |newer| {
        let state = State {
            newer,
            ..State::default()
        };
        NSString::from_str(&Command::Update.says(state, true))
    };
    let app = MainThreadMarker::new().map(NSApplication::sharedApplication);
    let item = app
        .and_then(|app| app.mainMenu()?.itemAtIndex(0)?.submenu())
        .and_then(|menu| menu.itemWithTitle(&title(NEWER.get())));
    if let Some(item) = item {
        item.setTitle(&title(newer));
        item.setHidden(newer.is_none());
        NEWER.set(newer);
    }
}

fn tell_dark(dark: bool) {
    let item = menu(VIEW).and_then(|menu| menu.itemWithTitle(&NSString::from_str(says(DARK))));
    if let Some(item) = item {
        item.setState(if dark {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }
}

/// macOS shows the name, icon, version and copyright of the app itself. In place of the build
/// number comes the commit (`tools/package-app.py`).
fn show_about() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let commit = NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str("NeuEditGitRevision"));
    match commit {
        // SAFETY: The option takes a string, which `package-app.py` writes there.
        Some(commit) => unsafe {
            let options = NSDictionary::from_slices(&[NSAboutPanelOptionVersion], &[&*commit]);
            app.orderFrontStandardAboutPanelWithOptions(&options);
        },
        None => app.orderFrontStandardAboutPanel(None),
    }
}

/// Let macOS list the windows in the menu `WINDOWS`. GPUI does so for an English name only.
fn name_windows_menu() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    NSApplication::sharedApplication(main).setWindowsMenu(menu(WINDOWS).as_deref());
}

/// What a window does itself, so that the menu bar greys it out when there is none.
pub fn window_actions<E: InteractiveElement>(element: E) -> E {
    element
        .on_action(|_: &Minimize, window, _| window.minimize_window())
        .on_action(|_: &Zoom, window, _| window.zoom_window())
}

fn menus(dark: bool) -> Vec<Menu> {
    vec![
        Menu::new("Neu Edit").items([
            MenuItem::action(says(Command::About), About),
            MenuItem::action(says(Command::Update), ShowUpdate),
            MenuItem::separator(),
            MenuItem::action(says(Command::Own(Shortcut::Settings)), OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Neu Editを非表示", HideApp),
            MenuItem::action("ほかを非表示", HideOthers),
            MenuItem::action("すべてを表示", ShowAll),
            MenuItem::separator(),
            MenuItem::action(says(Command::Own(Shortcut::Quit)), Quit),
        ]),
        Menu::new("ファイル").items([
            MenuItem::action(says(Command::Own(Shortcut::NewFile)), NewFile),
            MenuItem::action(says(Command::Own(Shortcut::OpenFiles)), OpenFiles),
            MenuItem::separator(),
            MenuItem::action(says(Command::Own(Shortcut::CloseTab)), CloseTab),
            MenuItem::action(says(Command::Own(Shortcut::Save)), Save),
            MenuItem::action(says(Command::Own(Shortcut::SaveAs)), SaveAs),
        ]),
        Menu::new("編集").items([
            MenuItem::os_action(says(Command::Undo), Undo, OsAction::Undo),
            MenuItem::os_action(says(Command::Redo), Redo, OsAction::Redo),
            MenuItem::separator(),
            // The page of an HTML file answers these by itself.
            MenuItem::os_action(says(Command::Cut), Cut, OsAction::Cut),
            MenuItem::os_action(says(Command::Copy), Copy, OsAction::Copy),
            MenuItem::os_action(says(Command::Paste), Paste, OsAction::Paste),
            MenuItem::os_action(says(Command::SelectAll), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(says(Command::Find), Search),
        ]),
        Menu::new(VIEW).items([
            MenuItem::action(says(Command::Own(Shortcut::ToggleMode)), ToggleMode),
            MenuItem::action(says(Command::Own(Shortcut::ToggleFolders)), ToggleFolders),
            MenuItem::separator(),
            MenuItem::action(says(Command::Own(Shortcut::ZoomIn)), ZoomIn),
            MenuItem::action(says(Command::Own(Shortcut::ZoomOut)), ZoomOut),
            MenuItem::action(says(Command::Own(Shortcut::OwnSize)), OwnSize),
            MenuItem::action(says(Command::Own(Shortcut::ZoomToFit)), ZoomToFit),
            MenuItem::separator(),
            MenuItem::action(says(DARK), ToggleTheme).checked(dark),
        ]),
        Menu::new(WINDOWS).items([
            MenuItem::action("しまう", Minimize),
            MenuItem::action("拡大/縮小", Zoom),
            MenuItem::separator(),
            MenuItem::action(says(Command::Own(Shortcut::NextTab)), NextTab),
            MenuItem::action(says(Command::Own(Shortcut::PreviousTab)), PreviousTab),
            MenuItem::action(
                says(Command::Own(Shortcut::MoveToNewWindow)),
                MoveToNewWindow,
            ),
        ]),
    ]
}
