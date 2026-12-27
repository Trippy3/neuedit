//! Neu Edit's actions and their key bindings, from `ne_core::shortcut::BINDINGS`.

use gpui_kit::*;
use ne_core::shortcut::{BINDINGS, Key, Shortcut};

actions!(
    neuedit,
    [
        OpenFiles,
        ToggleFolders,
        ToggleMode,
        ToggleTheme,
        Save,
        CloseTab,
        NextTab,
        PreviousTab,
        MoveToNewWindow,
        Quit
    ]
);

pub fn action_for(shortcut: Shortcut) -> Box<dyn Action> {
    match shortcut {
        Shortcut::OpenFiles => Box::new(OpenFiles),
        Shortcut::ToggleFolders => Box::new(ToggleFolders),
        Shortcut::ToggleMode => Box::new(ToggleMode),
        Shortcut::Save => Box::new(Save),
        Shortcut::ToggleTheme => Box::new(ToggleTheme),
        Shortcut::CloseTab => Box::new(CloseTab),
        Shortcut::NextTab => Box::new(NextTab),
        Shortcut::PreviousTab => Box::new(PreviousTab),
        Shortcut::MoveToNewWindow => Box::new(MoveToNewWindow),
        Shortcut::Quit => Box::new(Quit),
    }
}

pub fn bind_keys(cx: &mut App) {
    let mut bindings = Vec::new();
    for binding in BINDINGS {
        let mut keystrokes = binding.keystrokes();
        // The menu bar of macOS shows the first. ⌘Tab is the system's own.
        if cfg!(target_os = "macos") && binding.key != Key::Tab {
            keystrokes.reverse();
        }
        for keystrokes in keystrokes {
            match KeyBinding::load(
                &keystrokes,
                action_for(binding.shortcut),
                None,
                false,
                None,
                cx,
            ) {
                Ok(binding) => bindings.push(binding),
                Err(error) => eprintln!("invalid key binding {keystrokes}: {error}"),
            }
        }
    }
    cx.bind_keys(bindings);
}
