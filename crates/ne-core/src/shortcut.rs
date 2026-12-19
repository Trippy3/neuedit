//! Neu Edit's own keyboard shortcuts, in one table.
//!
//! The app binds these in GPUI, and on Linux also catches them in the HTML
//! preview, which otherwise keeps every key while it has the keyboard focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    ToggleMode,
    Save,
    ToggleTheme,
    CloseTab,
    NextTab,
    PreviousTab,
    /// Move the selected tab into a window of its own.
    MoveToNewWindow,
}

/// A key pressed together with Ctrl (Cmd on macOS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A letter, lowercase.
    Char(char),
    Tab,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub key: Key,
    pub shift: bool,
}

const fn bind(shortcut: Shortcut, key: Key, shift: bool) -> Binding {
    Binding {
        shortcut,
        key,
        shift,
    }
}

pub const BINDINGS: &[Binding] = &[
    bind(Shortcut::ToggleMode, Key::Char('e'), false),
    bind(Shortcut::Save, Key::Char('s'), false),
    bind(Shortcut::ToggleTheme, Key::Char('t'), true),
    bind(Shortcut::CloseTab, Key::Char('w'), false),
    bind(Shortcut::NextTab, Key::Tab, false),
    bind(Shortcut::PreviousTab, Key::Tab, true),
    bind(Shortcut::NextTab, Key::PageDown, false),
    bind(Shortcut::PreviousTab, Key::PageUp, false),
    bind(Shortcut::MoveToNewWindow, Key::Char('n'), true),
];

impl Binding {
    /// GPUI keystrokes for this binding: Ctrl, and Cmd for macOS.
    pub fn keystrokes(&self) -> [String; 2] {
        let shift = if self.shift { "shift-" } else { "" };
        let key = match self.key {
            Key::Char(character) => character.to_string(),
            Key::Tab => "tab".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
        };
        ["ctrl", "cmd"].map(|modifier| format!("{modifier}-{shift}{key}"))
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

/// The shortcut for a key press, if it is one of Neu Edit's. Alt and Super make
/// it someone else's shortcut.
pub fn lookup(key: Key, ctrl: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    if !ctrl || alt {
        return None;
    }
    BINDINGS
        .iter()
        .find(|binding| binding.key == key && binding.shift == shift)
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
        assert_eq!(lookup(Key::Char('n'), true, false, false), None);
    }

    #[test]
    fn gtk_key_names() {
        assert_eq!(Key::from_gtk_name("e"), Some(Key::Char('e')));
        assert_eq!(Key::from_gtk_name("E"), Some(Key::Char('e')));
        assert_eq!(Key::from_gtk_name("Tab"), Some(Key::Tab));
        assert_eq!(Key::from_gtk_name("ISO_Left_Tab"), Some(Key::Tab));
        assert_eq!(Key::from_gtk_name("Page_Up"), Some(Key::PageUp));
        assert_eq!(Key::from_gtk_name("Page_Down"), Some(Key::PageDown));
        assert_eq!(Key::from_gtk_name("Return"), None);
        assert_eq!(Key::from_gtk_name("eacute"), None);
    }

    #[test]
    fn keystrokes_for_gpui() {
        let keystrokes = |shortcut, shift| {
            BINDINGS
                .iter()
                .find(|b| b.shortcut == shortcut && b.shift == shift)
                .unwrap()
                .keystrokes()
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
            page.keystrokes(),
            ["ctrl-pageup".to_string(), "cmd-pageup".to_string()]
        );
    }
}
