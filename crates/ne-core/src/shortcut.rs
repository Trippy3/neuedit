//! Neu Edit's own keyboard shortcuts, in one table.
//!
//! The app binds these in GPUI, and on Linux also catches them in the HTML
//! preview, which otherwise keeps every key while it has the keyboard focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    ToggleMode,
    Save,
    ToggleTheme,
}

/// A key with Ctrl (Cmd on macOS), and whether Shift is part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub shortcut: Shortcut,
    pub key: char,
    pub shift: bool,
}

pub const BINDINGS: &[Binding] = &[
    Binding {
        shortcut: Shortcut::ToggleMode,
        key: 'e',
        shift: false,
    },
    Binding {
        shortcut: Shortcut::Save,
        key: 's',
        shift: false,
    },
    Binding {
        shortcut: Shortcut::ToggleTheme,
        key: 't',
        shift: true,
    },
];

impl Binding {
    /// GPUI keystrokes for this binding: Ctrl, and Cmd for macOS.
    pub fn keystrokes(&self) -> [String; 2] {
        let shift = if self.shift { "shift-" } else { "" };
        ["ctrl", "cmd"].map(|modifier| format!("{modifier}-{shift}{}", self.key))
    }
}

/// The shortcut for a key press, if it is one of Neu Edit's. `key` is the
/// unshifted character; Alt and Super make it someone else's shortcut.
pub fn lookup(key: char, ctrl: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    if !ctrl || alt {
        return None;
    }
    let key = key.to_ascii_lowercase();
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
        assert_eq!(lookup('e', true, false, false), Some(Shortcut::ToggleMode));
        assert_eq!(lookup('E', true, false, false), Some(Shortcut::ToggleMode));
        assert_eq!(lookup('s', true, false, false), Some(Shortcut::Save));
        assert_eq!(lookup('t', true, true, false), Some(Shortcut::ToggleTheme));
    }

    #[test]
    fn leaves_other_keys_to_the_page() {
        assert_eq!(lookup('e', false, false, false), None);
        assert_eq!(lookup('c', true, false, false), None);
        assert_eq!(lookup('t', true, false, false), None);
        assert_eq!(lookup('e', true, true, false), None);
        assert_eq!(lookup('e', true, false, true), None);
    }

    #[test]
    fn keystrokes_for_gpui() {
        assert_eq!(
            BINDINGS[0].keystrokes(),
            ["ctrl-e".to_string(), "cmd-e".to_string()]
        );
        assert_eq!(
            BINDINGS[2].keystrokes(),
            ["ctrl-shift-t".to_string(), "cmd-shift-t".to_string()]
        );
    }
}
