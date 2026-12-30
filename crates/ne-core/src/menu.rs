//! What the menus offer: the menu bar of macOS, and the menu at the end of the tab bar
//! elsewhere. The commands and their words are the same table for both, so that a new one is
//! added in one place. How a menu looks and what can be used in it is the app's.

use crate::shortcut::Shortcut;
use crate::update::Version;

/// What an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// One of Neu Edit's own, which has a shortcut.
    Own(Shortcut),
    About,
    /// How to get the newer version. Only there while one is known.
    Update,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Do(Command),
    Line,
    /// A menu of its own, by its title.
    Menu(&'static str, &'static [Item]),
}

/// What the window in use shows, as far as the words of the menu depend on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The source of a file that can also be shown rendered.
    pub source: bool,
    pub sidebar: bool,
    pub dark: bool,
    /// The version that Neu Edit can be updated to.
    pub newer: Option<Version>,
}

const fn own(shortcut: Shortcut) -> Item {
    Item::Do(Command::Own(shortcut))
}

const EDIT: &[Item] = &[
    Item::Do(Command::Undo),
    Item::Do(Command::Redo),
    Item::Line,
    Item::Do(Command::Cut),
    Item::Do(Command::Copy),
    Item::Do(Command::Paste),
    Item::Do(Command::SelectAll),
    Item::Line,
    Item::Do(Command::Find),
];

const VIEW: &[Item] = &[
    own(Shortcut::ToggleMode),
    own(Shortcut::ToggleFolders),
    Item::Line,
    own(Shortcut::ZoomIn),
    own(Shortcut::ZoomOut),
    own(Shortcut::OwnSize),
    own(Shortcut::ZoomToFit),
    Item::Line,
    own(Shortcut::ToggleTheme),
];

const TABS: &[Item] = &[
    own(Shortcut::NextTab),
    own(Shortcut::PreviousTab),
    own(Shortcut::MoveToNewWindow),
    Item::Line,
    own(Shortcut::CloseTab),
];

/// The menu of the window, where the desktop has no menu bar for apps. What closes everything
/// is at the end, apart from what closes a tab.
pub const WINDOW: &[Item] = &[
    own(Shortcut::NewFile),
    own(Shortcut::OpenFiles),
    own(Shortcut::Save),
    own(Shortcut::SaveAs),
    Item::Line,
    Item::Menu("編集", EDIT),
    Item::Menu("表示", VIEW),
    Item::Menu("タブ", TABS),
    Item::Line,
    own(Shortcut::Settings),
    Item::Do(Command::About),
    Item::Do(Command::Update),
    Item::Line,
    own(Shortcut::Quit),
];

impl Command {
    /// What the item says. `mac`: in the words of macOS.
    pub fn label(self, state: State, mac: bool) -> &'static str {
        let words = |on_mac, elsewhere| if mac { on_mac } else { elsewhere };
        match self {
            Command::About => words("Neu Editについて", "Neu Edit について"),
            Command::Update => "更新があります",
            Command::Undo => "取り消す",
            Command::Redo => "やり直す",
            Command::Cut => words("カット", "切り取り"),
            Command::Copy => "コピー",
            Command::Paste => words("ペースト", "貼り付け"),
            Command::SelectAll => words("すべてを選択", "すべて選択"),
            Command::Find => "検索…",
            Command::Own(shortcut) => match shortcut {
                Shortcut::Settings => "設定…",
                Shortcut::NewFile => "新規ファイル",
                Shortcut::OpenFiles => "開く…",
                Shortcut::Save => "保存",
                Shortcut::SaveAs => words("別名で保存…", "名前を付けて保存…"),
                Shortcut::ToggleMode if state.source => words("閲覧に戻る", "プレビューを表示"),
                Shortcut::ToggleMode => "ソースを表示",
                Shortcut::ToggleFolders if state.sidebar => "サイドバーを非表示",
                Shortcut::ToggleFolders => "サイドバーを表示",
                Shortcut::ToggleTheme => "ダークモード",
                Shortcut::ZoomIn => "拡大",
                Shortcut::ZoomOut => "縮小",
                Shortcut::OwnSize => "実際のサイズ",
                Shortcut::ZoomToFit => words("ウインドウに合わせる", "ウィンドウに合わせる"),
                Shortcut::NextTab => "次のタブ",
                Shortcut::PreviousTab => "前のタブ",
                Shortcut::MoveToNewWindow => {
                    words("タブを新規ウインドウに移動", "新しいウィンドウに移動")
                }
                Shortcut::CloseTab => "タブを閉じる",
                Shortcut::Quit => words("Neu Editを終了", "終了"),
                Shortcut::Menu => "メニュー",
            },
        }
    }

    /// The label, with what else the item tells.
    pub fn says(self, state: State, mac: bool) -> String {
        let label = self.label(state, mac);
        match (self, state.newer) {
            (Command::Update, Some(newer)) => format!("{label}　{newer}"),
            _ => label.into(),
        }
    }

    /// Whether the item is in the menu at all.
    pub fn is_there(self, state: State) -> bool {
        self != Command::Update || state.newer.is_some()
    }

    /// Whether the item has a check mark. `None`: it never has one.
    pub fn checked(self, state: State) -> Option<bool> {
        (self == Command::Own(Shortcut::ToggleTheme)).then_some(state.dark)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::shortcut::BINDINGS;

    const QUIT: Item = Item::Do(Command::Own(Shortcut::Quit));

    /// The commands of a menu and of the menus in it, with the title each is under.
    fn commands(items: &[Item], title: &'static str) -> Vec<(&'static str, Command)> {
        items
            .iter()
            .flat_map(|item| match item {
                Item::Do(command) => vec![(title, *command)],
                Item::Line => Vec::new(),
                Item::Menu(title, items) => commands(items, title),
            })
            .collect()
    }

    fn states() -> impl Iterator<Item = State> {
        (0..8).map(|bits| State {
            source: bits & 1 != 0,
            sidebar: bits & 2 != 0,
            dark: bits & 4 != 0,
            newer: None,
        })
    }

    #[test]
    fn everything_with_a_shortcut_is_in_the_menu_once() {
        let found = commands(WINDOW, "");
        // What opens the menu is not in it.
        for binding in BINDINGS.iter().filter(|b| b.shortcut != Shortcut::Menu) {
            let wanted = Command::Own(binding.shortcut);
            let times = found.iter().filter(|(_, command)| *command == wanted);
            assert_eq!(times.count(), 1, "{wanted:?}");
        }
        let all: HashSet<_> = found.iter().map(|(_, command)| command).collect();
        assert_eq!(all.len(), found.len());
    }

    #[test]
    fn an_update_is_offered_once_there_is_one() {
        let without = State::default();
        let with = State {
            newer: Version::parse("0.5.1"),
            ..without
        };
        assert!(!Command::Update.is_there(without));
        assert!(Command::Update.is_there(with));
        assert_eq!(Command::Update.says(with, false), "更新があります　0.5.1");
        assert!(Command::About.is_there(without));
        assert_eq!(Command::About.says(with, true), "Neu Editについて");
    }

    #[test]
    fn no_two_items_of_a_menu_say_the_same() {
        for mac in [false, true] {
            for state in states() {
                let mut said = HashSet::new();
                for (title, command) in commands(WINDOW, "") {
                    let label = command.label(state, mac);
                    assert!(!label.is_empty(), "{command:?}");
                    assert!(said.insert((title, label)), "{label} twice in {title:?}");
                }
            }
        }
    }

    #[test]
    fn quitting_is_last_and_apart() {
        assert_eq!(WINDOW[WINDOW.len() - 2..], [Item::Line, QUIT]);
    }

    /// Menus in menus are hard to use, and a line parts something only between items.
    #[test]
    fn menus_are_one_level_deep_and_lines_part_items() {
        let menus = WINDOW.iter().filter_map(|item| match item {
            Item::Menu(_, items) => Some(*items),
            _ => None,
        });
        for items in menus.clone() {
            assert!(!items.iter().any(|item| matches!(item, Item::Menu(..))));
        }
        for items in menus.chain([WINDOW]) {
            assert_ne!(items.first(), Some(&Item::Line));
            assert_ne!(items.last(), Some(&Item::Line));
            assert!(
                !items
                    .windows(2)
                    .any(|pair| pair == [Item::Line, Item::Line])
            );
        }
    }

    #[test]
    fn the_words_follow_what_is_shown() {
        let mode = Command::Own(Shortcut::ToggleMode);
        let sidebar = Command::Own(Shortcut::ToggleFolders);
        let theme = Command::Own(Shortcut::ToggleTheme);
        let plain = State::default();
        let other = State {
            source: true,
            sidebar: true,
            dark: true,
            newer: None,
        };
        assert_eq!(mode.label(plain, false), "ソースを表示");
        assert_ne!(mode.label(other, false), mode.label(plain, false));
        assert_eq!(sidebar.label(plain, false), "サイドバーを表示");
        assert_eq!(sidebar.label(other, false), "サイドバーを非表示");
        assert_eq!(theme.label(plain, false), theme.label(other, false));
        assert_eq!(theme.checked(plain), Some(false));
        assert_eq!(theme.checked(other), Some(true));
        assert_eq!(mode.checked(other), None);
    }

    #[test]
    fn macos_has_its_own_words() {
        let state = State::default();
        for (command, mac, other) in [
            (Command::Cut, "カット", "切り取り"),
            (Command::Paste, "ペースト", "貼り付け"),
            (Command::Own(Shortcut::Quit), "Neu Editを終了", "終了"),
            (Command::Copy, "コピー", "コピー"),
        ] {
            assert_eq!(command.label(state, true), mac);
            assert_eq!(command.label(state, false), other);
        }
    }
}
