//! The menu bar of macOS. It has nothing that the window does not offer: the items run the
//! actions of `ne_core::shortcut`, or those of the editor.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::*;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAboutPanelOptionVersion, NSApplication};
use objc2_foundation::{NSBundle, NSDictionary, NSString};

use crate::actions::{
    CloseTab, MoveToNewWindow, NextTab, OpenFiles, PreviousTab, Quit, Save, ToggleFolders,
    ToggleMode, ToggleTheme,
};

actions!(macos, [About, HideApp, HideOthers, ShowAll, Minimize, Zoom]);

/// The name macOS keeps its own list of windows under.
const WINDOWS: &str = "ウインドウ";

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
    cx.set_menus(menus());
    name_windows_menu();
}

/// macOS shows the name, icon, version and copyright of the app itself. A copy to try shows
/// its commit in place of the build number (`tools/package-app.py`).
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
    let app = NSApplication::sharedApplication(main);
    let menu = app
        .mainMenu()
        .and_then(|bar| bar.itemWithTitle(&NSString::from_str(WINDOWS)))
        .and_then(|item| item.submenu());
    app.setWindowsMenu(menu.as_deref());
}

/// What a window does itself, so that the menu bar greys it out when there is none.
pub fn window_actions<E: InteractiveElement>(element: E) -> E {
    element
        .on_action(|_: &Minimize, window, _| window.minimize_window())
        .on_action(|_: &Zoom, window, _| window.zoom_window())
}

fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Neu Edit").items([
            MenuItem::action("Neu Editについて", About),
            MenuItem::separator(),
            MenuItem::action("Neu Editを隠す", HideApp),
            MenuItem::action("ほかを隠す", HideOthers),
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
        Menu::new("表示").items([
            MenuItem::action("閲覧とソースを切り替える", ToggleMode),
            MenuItem::action("フォルダーを表示", ToggleFolders),
            MenuItem::action("明るい配色と暗い配色を切り替える", ToggleTheme),
        ]),
        Menu::new(WINDOWS).items([
            MenuItem::action("しまう", Minimize),
            MenuItem::action("拡大／縮小", Zoom),
            MenuItem::separator(),
            MenuItem::action("次のタブ", NextTab),
            MenuItem::action("前のタブ", PreviousTab),
            MenuItem::action("タブを新しいウインドウに移す", MoveToNewWindow),
        ]),
    ]
}
