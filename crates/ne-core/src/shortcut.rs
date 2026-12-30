//! Neu Edit's own keyboard shortcuts, in one table.
//!
//! The app binds these in GPUI, and on Linux also catches them in the HTML
//! preview, which otherwise keeps every key while it has the keyboard focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shortcut {
    Settings,
    NewFile,
    OpenFiles,
    /// Show or hide the folder pane.
    ToggleFolders,
    ToggleMode,
    Save,
    SaveAs,
    ToggleTheme,
    /// The four for a picture.
    ZoomIn,
    ZoomOut,
    ZoomToFit,
    OwnSize,
    CloseTab,
    NextTab,
    PreviousTab,
    /// Move the selected tab into a window of its own.
    MoveToNewWindow,
    /// Close every window, asking about all unsaved edits first.
    Quit,
    /// Open the menu at the end of the tab bar, which macOS has no need for.
    Menu,
}

/// What a key is pressed together with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Ctrl, or Cmd: both work on every system.
    CtrlOrCmd,
    /// The same, but on macOS Cmd alone: Ctrl and this key are left to the system there.
    CmdOnMac,
    /// Nothing, and not on macOS.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// What the key types, lowercase.
    Char(char),
    Tab,
    PageUp,
    PageDown,
    F10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub key: Key,
    pub shift: bool,
    pub held: Held,
}

const fn bind(shortcut: Shortcut, key: Key, shift: bool) -> Binding {
    Binding {
        shortcut,
        key,
        shift,
        held: Held::CtrlOrCmd,
    }
}

pub const BINDINGS: &[Binding] = &[
    Binding {
        held: Held::CmdOnMac,
        ..bind(Shortcut::Settings, Key::Char(','), false)
    },
    // On macOS, Ctrl+N goes to the next line of a text.
    Binding {
        held: Held::CmdOnMac,
        ..bind(Shortcut::NewFile, Key::Char('n'), false)
    },
    bind(Shortcut::OpenFiles, Key::Char('o'), false),
    bind(Shortcut::ToggleFolders, Key::Char('b'), false),
    bind(Shortcut::ToggleMode, Key::Char('e'), false),
    bind(Shortcut::Save, Key::Char('s'), false),
    bind(Shortcut::SaveAs, Key::Char('s'), true),
    bind(Shortcut::ToggleTheme, Key::Char('t'), true),
    bind(Shortcut::ZoomIn, Key::Char('+'), false),
    // The same key without Shift, where `+` needs it.
    bind(Shortcut::ZoomIn, Key::Char('='), false),
    bind(Shortcut::ZoomOut, Key::Char('-'), false),
    bind(Shortcut::ZoomToFit, Key::Char('0'), false),
    bind(Shortcut::OwnSize, Key::Char('1'), false),
    bind(Shortcut::CloseTab, Key::Char('w'), false),
    bind(Shortcut::NextTab, Key::Tab, false),
    bind(Shortcut::PreviousTab, Key::Tab, true),
    bind(Shortcut::NextTab, Key::PageDown, false),
    bind(Shortcut::PreviousTab, Key::PageUp, false),
    bind(Shortcut::MoveToNewWindow, Key::Char('n'), true),
    Binding {
        held: Held::CmdOnMac,
        ..bind(Shortcut::Quit, Key::Char('q'), false)
    },
    // As GNOME's apps have it.
    Binding {
        held: Held::Nothing,
        ..bind(Shortcut::Menu, Key::F10, false)
    },
];

impl Binding {
    /// GPUI keystrokes for this binding, on macOS (`mac`) or elsewhere: Ctrl, then Cmd.
    pub fn keystrokes(&self, mac: bool) -> Vec<String> {
        let shift = if self.shift { "shift-" } else { "" };
        let key = match self.key {
            Key::Char(character) => character.to_string(),
            Key::Tab => "tab".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
            Key::F10 => "f10".into(),
        };
        let modifiers: &[&str] = match (self.held, mac) {
            (Held::CmdOnMac, true) => &["cmd-"],
            (Held::CtrlOrCmd | Held::CmdOnMac, _) => &["ctrl-", "cmd-"],
            (Held::Nothing, false) => &[""],
            (Held::Nothing, true) => &[],
        };
        modifiers
            .iter()
            .map(|modifier| format!("{modifier}{shift}{key}"))
            .collect()
    }
}

impl Key {
    /// The key for a GTK key name (`gdk_keyval_name`), lowercased for letters.
    /// Shift+Tab arrives as `ISO_Left_Tab`.
    pub fn from_gtk_name(name: &str) -> Option<Key> {
        match name {
            "Tab" | "ISO_Left_Tab" => Some(Key::Tab),
            "Page_Up" => Some(Key::PageUp),
            "Page_Down" => Some(Key::PageDown),
            "F10" => Some(Key::F10),
            "comma" => Some(Key::Char(',')),
            _ => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(character), None) if character.is_ascii_alphabetic() => {
                        Some(Key::Char(character.to_ascii_lowercase()))
                    }
                    _ => None,
                }
            }
        }
    }
}

/// How `shortcut`'s first binding is written for people: `Ctrl+Shift+T` elsewhere,
/// `⇧⌘T` on macOS (`mac`), the way each platform's menus write it.
pub fn label(shortcut: Shortcut, mac: bool) -> Option<String> {
    let binding = BINDINGS
        .iter()
        .find(|binding| binding.shortcut == shortcut)?;
    if binding.held == Held::Nothing {
        return (!mac).then(|| "F10".into());
    }
    let key = match binding.key {
        Key::Char(character) => character.to_ascii_uppercase().to_string(),
        Key::Tab => "Tab".into(),
        Key::PageUp => if mac { "PgUp" } else { "PageUp" }.into(),
        Key::PageDown => if mac { "PgDn" } else { "PageDown" }.into(),
        Key::F10 => "F10".into(),
    };
    // ⌘Tab switches between apps.
    if mac && binding.key == Key::Tab {
        return Some(if binding.shift { "⌃⇧Tab" } else { "⌃Tab" }.into());
    }
    Some(match (mac, binding.shift) {
        (true, true) => format!("⇧⌘{key}"),
        (true, false) => format!("⌘{key}"),
        (false, true) => format!("Ctrl+Shift+{key}"),
        (false, false) => format!("Ctrl+{key}"),
    })
}

/// The shortcut for a key press on Linux, if it is one of Neu Edit's. Alt and Super make
/// it someone else's shortcut.
pub fn lookup(key: Key, ctrl: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    if alt {
        return None;
    }
    BINDINGS
        .iter()
        .find(|binding| {
            binding.key == key && binding.shift == shift && (binding.held != Held::Nothing) == ctrl
        })
        .map(|binding| binding.shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ctrl_shortcuts() {
        assert_eq!(
            lookup(Key::Char('e'), true, false, false),
            Some(Shortcut::ToggleMode)
        );
        assert_eq!(
            lookup(Key::Char('o'), true, false, false),
            Some(Shortcut::OpenFiles)
        );
        assert_eq!(
            lookup(Key::Char('s'), true, false, false),
            Some(Shortcut::Save)
        );
        assert_eq!(
            lookup(Key::Char('t'), true, true, false),
            Some(Shortcut::ToggleTheme)
        );
        assert_eq!(
            lookup(Key::Char('w'), true, false, false),
            Some(Shortcut::CloseTab)
        );
        assert_eq!(
            lookup(Key::Tab, true, false, false),
            Some(Shortcut::NextTab)
        );
        assert_eq!(
            lookup(Key::Tab, true, true, false),
            Some(Shortcut::PreviousTab)
        );
        assert_eq!(
            lookup(Key::PageDown, true, false, false),
            Some(Shortcut::NextTab)
        );
        assert_eq!(
            lookup(Key::PageUp, true, false, false),
            Some(Shortcut::PreviousTab)
        );
        assert_eq!(
            lookup(Key::Char('n'), true, true, false),
            Some(Shortcut::MoveToNewWindow)
        );
    }

    #[test]
    fn leaves_other_keys_to_the_page() {
        assert_eq!(lookup(Key::Char('e'), false, false, false), None);
        assert_eq!(lookup(Key::Char('c'), true, false, false), None);
        assert_eq!(lookup(Key::Char('t'), true, false, false), None);
        assert_eq!(lookup(Key::Char('e'), true, true, false), None);
        assert_eq!(lookup(Key::Char('e'), true, false, true), None);
        assert_eq!(lookup(Key::Tab, false, false, false), None);
        assert_eq!(lookup(Key::Char('n'), true, false, true), None);
    }

    #[test]
    fn a_new_file_is_for_cmd_alone_on_macos() {
        let new = Some(Shortcut::NewFile);
        assert_eq!(lookup(Key::Char('n'), true, false, false), new);
        let binding = BINDINGS
            .iter()
            .find(|binding| Some(binding.shortcut) == new);
        assert_eq!(binding.unwrap().keystrokes(true), ["cmd-n"]);
        assert_eq!(label(Shortcut::NewFile, true).as_deref(), Some("⌘N"));
        assert_eq!(label(Shortcut::SaveAs, true).as_deref(), Some("⇧⌘S"));
        assert_eq!(
            label(Shortcut::SaveAs, false).as_deref(),
            Some("Ctrl+Shift+S")
        );
    }

    /// On macOS, Ctrl+Q is not the key for it.
    #[test]
    fn quitting_is_for_cmd_alone_on_macos() {
        assert_eq!(
            lookup(Key::Char('q'), true, false, false),
            Some(Shortcut::Quit)
        );
        assert_eq!(label(Shortcut::Quit, true).as_deref(), Some("⌘Q"));
        assert_eq!(label(Shortcut::Quit, false).as_deref(), Some("Ctrl+Q"));
        let quit = BINDINGS
            .iter()
            .find(|binding| binding.shortcut == Shortcut::Quit);
        assert_eq!(quit.unwrap().keystrokes(true), ["cmd-q"]);
        assert_eq!(quit.unwrap().keystrokes(false), ["ctrl-q", "cmd-q"]);
    }

    #[test]
    fn f10_alone_opens_the_menu_but_not_on_macos() {
        assert_eq!(lookup(Key::F10, false, false, false), Some(Shortcut::Menu));
        assert_eq!(lookup(Key::F10, true, false, false), None);
        assert_eq!(lookup(Key::F10, false, true, false), None);
        assert_eq!(lookup(Key::F10, false, false, true), None);
        assert_eq!(label(Shortcut::Menu, false).as_deref(), Some("F10"));
        assert_eq!(label(Shortcut::Menu, true), None);
        let menu = BINDINGS
            .iter()
            .find(|binding| binding.shortcut == Shortcut::Menu);
        assert_eq!(menu.unwrap().keystrokes(false), ["f10"]);
        assert!(menu.unwrap().keystrokes(true).is_empty());
    }

    #[test]
    fn gtk_key_names() {
        assert_eq!(Key::from_gtk_name("e"), Some(Key::Char('e')));
        assert_eq!(Key::from_gtk_name("E"), Some(Key::Char('e')));
        assert_eq!(Key::from_gtk_name("Tab"), Some(Key::Tab));
        assert_eq!(Key::from_gtk_name("ISO_Left_Tab"), Some(Key::Tab));
        assert_eq!(Key::from_gtk_name("Page_Up"), Some(Key::PageUp));
        assert_eq!(Key::from_gtk_name("Page_Down"), Some(Key::PageDown));
        assert_eq!(Key::from_gtk_name("F10"), Some(Key::F10));
        assert_eq!(Key::from_gtk_name("Return"), None);
        assert_eq!(Key::from_gtk_name("eacute"), None);
    }

    #[test]
    fn labels_for_people() {
        assert_eq!(
            label(Shortcut::ToggleMode, false).as_deref(),
            Some("Ctrl+E")
        );
        assert_eq!(label(Shortcut::ToggleMode, true).as_deref(), Some("⌘E"));
        assert_eq!(
            label(Shortcut::ToggleTheme, false).as_deref(),
            Some("Ctrl+Shift+T")
        );
        assert_eq!(label(Shortcut::ToggleTheme, true).as_deref(), Some("⇧⌘T"));
        // The first binding of a shortcut that has several.
        assert_eq!(label(Shortcut::NextTab, false).as_deref(), Some("Ctrl+Tab"));
        assert_eq!(label(Shortcut::PreviousTab, true).as_deref(), Some("⌃⇧Tab"));
        assert_eq!(
            label(Shortcut::MoveToNewWindow, false).as_deref(),
            Some("Ctrl+Shift+N")
        );
    }

    #[test]
    fn keystrokes_for_gpui() {
        let keystrokes = |shortcut, shift| {
            BINDINGS
                .iter()
                .find(|b| b.shortcut == shortcut && b.shift == shift)
                .unwrap()
                .keystrokes(false)
        };
        assert_eq!(
            keystrokes(Shortcut::ToggleMode, false),
            ["ctrl-e".to_string(), "cmd-e".to_string()]
        );
        assert_eq!(
            keystrokes(Shortcut::ToggleTheme, true),
            ["ctrl-shift-t".to_string(), "cmd-shift-t".to_string()]
        );
        assert_eq!(
            keystrokes(Shortcut::PreviousTab, true),
            ["ctrl-shift-tab".to_string(), "cmd-shift-tab".to_string()]
        );
        let page = BINDINGS.iter().find(|b| b.key == Key::PageUp).unwrap();
        assert_eq!(
            page.keystrokes(true),
            ["ctrl-pageup".to_string(), "cmd-pageup".to_string()]
        );
    }
}
