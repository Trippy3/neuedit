//! The menu bar of macOS. It has nothing that the window does not offer: the items run the
//! actions of `ne_core::shortcut`, or those of the editor.

use std::cell::Cell;

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAboutPanelOptionVersion, NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSMenu,
};
use objc2_foundation::{NSBundle, NSDictionary, NSString};

use crate::actions::{
    CloseTab, MoveToNewWindow, NextTab, OpenFiles, PreviousTab, Quit, Save, ToggleFolders,
    ToggleMode, ToggleTheme,
};

actions!(macos, [About, HideApp, HideOthers, ShowAll, Minimize, Zoom]);

/// The name macOS keeps its own list of windows under.
const WINDOWS: &str = "ウインドウ";
const VIEW: &str = "表示";
/// What an item says as long as the other thing is shown, and what it says then.
const MODE: [&str; 2] = ["ソースを表示", "閲覧に戻る"];
const SIDEBAR: [&str; 2] = ["サイドバーを表示", "サイドバーを非表示"];
const DARK: &str = "ダークモード";

/// What the window in use shows, as far as the menu `VIEW` tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The source of a file that can also be shown rendered.
    pub source: bool,
    pub sidebar: bool,
}

thread_local! {
    /// What the menu says now: this is asked at every change in a window.
    static TOLD: Cell<Shown> = const {
        Cell::new(Shown {
            source: false,
            sidebar: false,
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
    cx.observe_global::<Theme>(|cx| tell_dark(cx.theme().mode.is_dark()))
        .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            tell(Shown::default());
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
pub fn tell(shown: Shown) {
    if TOLD.replace(shown) == shown {
        return;
    }
    let Some(menu) = menu(VIEW) else {
        return;
    };
    for (titles, second) in [(MODE, shown.source), (SIDEBAR, shown.sidebar)] {
        let item = titles
            .iter()
            .find_map(|title| menu.itemWithTitle(&NSString::from_str(title)));
        if let Some(item) = item {
            item.setTitle(&NSString::from_str(titles[usize::from(second)]));
        }
    }
}

fn tell_dark(dark: bool) {
    let item = menu(VIEW).and_then(|menu| menu.itemWithTitle(&NSString::from_str(DARK)));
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
            MenuItem::action("Neu Editについて", About),
            MenuItem::separator(),
            MenuItem::action("Neu Editを非表示", HideApp),
            MenuItem::action("ほかを非表示", HideOthers),
            MenuItem::action("すべてを表示", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Neu Editを終了", Quit),
        ]),
        Menu::new("ファイル").items([
            MenuItem::action("開く…", OpenFiles),
            MenuItem::separator(),
            MenuItem::action("タブを閉じる", CloseTab),
            MenuItem::action("保存", Save),
        ]),
        Menu::new("編集").items([
            MenuItem::os_action("取り消す", Undo, OsAction::Undo),
            MenuItem::os_action("やり直す", Redo, OsAction::Redo),
            MenuItem::separator(),
            // The page of an HTML file answers these by itself.
            MenuItem::os_action("カット", Cut, OsAction::Cut),
            MenuItem::os_action("コピー", Copy, OsAction::Copy),
            MenuItem::os_action("ペースト", Paste, OsAction::Paste),
            MenuItem::os_action("すべてを選択", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("検索…", Search),
        ]),
        Menu::new(VIEW).items([
            MenuItem::action(MODE[0], ToggleMode),
            MenuItem::action(SIDEBAR[0], ToggleFolders),
            MenuItem::separator(),
            MenuItem::action(DARK, ToggleTheme).checked(dark),
        ]),
        Menu::new(WINDOWS).items([
            MenuItem::action("しまう", Minimize),
            MenuItem::action("拡大/縮小", Zoom),
            MenuItem::separator(),
            MenuItem::action("次のタブ", NextTab),
            MenuItem::action("前のタブ", PreviousTab),
            MenuItem::action("タブを新規ウインドウに移動", MoveToNewWindow),
        ]),
    ]
}
