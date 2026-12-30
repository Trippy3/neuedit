//! Neu Edit's actions and their key bindings, from `ne_core::shortcut::BINDINGS`.

use gpui_kit::*;
use ne_core::shortcut::{BINDINGS, Key, Shortcut};

const MAC: bool = cfg!(target_os = "macos");

actions!(
    neuedit,
    [
        NewFile,
        OpenFiles,
        OpenSettings,
        ToggleFolders,
        ToggleMode,
        ToggleTheme,
        Save,
        SaveAs,
        ZoomIn,
        ZoomOut,
        ZoomToFit,
        OwnSize,
        CloseTab,
        NextTab,
        PreviousTab,
        MoveToNewWindow,
        Quit,
        OpenMenu,
        ShowUpdate
    ]
);

pub fn action_for(shortcut: Shortcut) -> Box<dyn Action> {
    match shortcut {
        Shortcut::Settings => Box::new(OpenSettings),
        Shortcut::NewFile => Box::new(NewFile),
        Shortcut::OpenFiles => Box::new(OpenFiles),
        Shortcut::ToggleFolders => Box::new(ToggleFolders),
        Shortcut::ToggleMode => Box::new(ToggleMode),
        Shortcut::Save => Box::new(Save),
        Shortcut::SaveAs => Box::new(SaveAs),
        Shortcut::ToggleTheme => Box::new(ToggleTheme),
        Shortcut::ZoomIn => Box::new(ZoomIn),
        Shortcut::ZoomOut => Box::new(ZoomOut),
        Shortcut::ZoomToFit => Box::new(ZoomToFit),
        Shortcut::OwnSize => Box::new(OwnSize),
        Shortcut::CloseTab => Box::new(CloseTab),
        Shortcut::NextTab => Box::new(NextTab),
        Shortcut::PreviousTab => Box::new(PreviousTab),
        Shortcut::MoveToNewWindow => Box::new(MoveToNewWindow),
        Shortcut::Quit => Box::new(Quit),
        Shortcut::Menu => Box::new(OpenMenu),
    }
}

/// The keys in the order to bind them. A menu shows one key for each action: the menu bar of
/// macOS the first that was bound, and GPUI Kit's menus the last.
fn keys(mac: bool) -> Vec<(String, Shortcut)> {
    let mut keys = Vec::new();
    for binding in BINDINGS {
        let mut keystrokes = binding.keystrokes(mac);
        // ⌘Tab is the system's own.
        if mac && binding.key != Key::Tab {
            keystrokes.reverse();
        }
        keys.extend(keystrokes.into_iter().map(|keys| (keys, binding.shortcut)));
    }
    if !mac {
        keys.reverse();
    }
    keys
}

pub fn bind_keys(cx: &mut App) {
    let mut bindings = Vec::new();
    for (keystrokes, shortcut) in keys(MAC) {
        match KeyBinding::load(&keystrokes, action_for(shortcut), None, false, None, cx) {
            Ok(binding) => bindings.push(binding),
            Err(error) => eprintln!("invalid key binding {keystrokes}: {error}"),
        }
    }
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    // Not all: GPUI has a `test` of its own.
    use super::{Shortcut, keys};

    fn of(shortcut: Shortcut, mac: bool) -> Vec<String> {
        let keys = keys(mac).into_iter();
        keys.filter(|(_, of)| *of == shortcut)
            .map(|(keys, _)| keys)
            .collect()
    }

    #[test]
    fn menus_show_the_keys_people_know() {
        for (shortcut, elsewhere, mac) in [
            (Shortcut::OpenFiles, "ctrl-o", "cmd-o"),
            (Shortcut::Quit, "ctrl-q", "cmd-q"),
            (Shortcut::NextTab, "ctrl-tab", "ctrl-tab"),
            (Shortcut::MoveToNewWindow, "ctrl-shift-n", "cmd-shift-n"),
        ] {
            assert_eq!(of(shortcut, false).last().unwrap(), elsewhere);
            assert_eq!(of(shortcut, true).first().unwrap(), mac);
        }
        assert_eq!(of(Shortcut::Menu, false), ["f10"]);
        assert!(of(Shortcut::Menu, true).is_empty());
    }
}
