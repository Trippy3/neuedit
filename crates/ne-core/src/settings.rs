//! The settings in use: what the file has, changes on their way into it, and a theme that is
//! only for now.

use std::collections::VecDeque;

use crate::config::{Config, ThemeChoice, Unreadable};
use crate::settings_file::{Change, NotChanged};

#[derive(Debug, Default)]
pub struct Settings {
    /// As the file was last read or written.
    saved: Config,
    /// Not in the file yet, the oldest first.
    waiting: VecDeque<Change>,
    /// Shown in place of the theme that is set, until Neu Edit ends or a theme is set.
    for_now: Option<ThemeChoice>,
    problem: Option<NotChanged>,
}

impl Settings {
    /// With what reading the file gave. `for_now`: the theme asked for on the command line.
    pub fn new(read: Result<Config, Unreadable>, for_now: Option<ThemeChoice>) -> Self {
        let mut settings = Self {
            for_now,
            ..Self::default()
        };
        settings.read(read);
        settings
    }

    /// As they are to be shown and followed: the changes count at once.
    pub fn current(&self) -> Config {
        self.waiting
            .iter()
            .fold(self.saved.clone(), |config, change| change.made_in(config))
    }

    /// Why the settings cannot be changed now.
    pub fn problem(&self) -> Option<&NotChanged> {
        self.problem.as_ref()
    }

    pub fn is_dark(&self, system_is_dark: bool) -> bool {
        match self.for_now {
            Some(theme) => theme == ThemeChoice::Dark,
            None => self.current().theme.is_dark(system_is_dark),
        }
    }

    pub fn theme_for_now(&self) -> Option<ThemeChoice> {
        self.for_now
    }

    pub fn show_for_now(&mut self, theme: ThemeChoice) {
        self.for_now = Some(theme);
    }

    /// The other theme, for now. Back at the one that is set, nothing is for now any more.
    pub fn toggle(&mut self, system_is_dark: bool) {
        let dark = !self.is_dark(system_is_dark);
        let set = self.current().theme.is_dark(system_is_dark);
        self.for_now = (dark != set).then_some(if dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        });
    }

    /// Use `change` from now on, and keep it until it is in the file (`next`).
    pub fn change(&mut self, change: Change) {
        if matches!(change, Change::Theme(_)) {
            self.for_now = None;
        }
        self.waiting.push_back(change);
    }

    /// What to write next.
    pub fn next(&self) -> Option<Change> {
        self.waiting.front().copied()
    }

    /// What is not in the file yet.
    pub fn waiting(&self) -> impl Iterator<Item = Change> {
        self.waiting.iter().copied()
    }

    /// What came of writing `next`. If it failed, the settings are again what the file has.
    pub fn written(&mut self, result: Result<Config, NotChanged>) {
        match result {
            Ok(config) => {
                self.saved = config;
                self.problem = None;
                self.waiting.pop_front();
            }
            Err(problem) => {
                self.problem = Some(problem);
                self.waiting.clear();
            }
        }
    }

    /// The file was read. One with a mistake changes nothing: what it had before counts.
    pub fn read(&mut self, read: Result<Config, Unreadable>) {
        match read {
            Ok(config) => {
                self.saved = config;
                self.problem = None;
            }
            Err(unreadable) => self.problem = Some(NotChanged::Unreadable(unreadable)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FontSize, ThemeSetting, WindowMode};

    fn with(theme: ThemeSetting) -> Settings {
        let config = Config {
            theme,
            ..Config::default()
        };
        Settings::new(Ok(config), None)
    }

    fn failed() -> NotChanged {
        NotChanged::Unwritable("no".into())
    }

    #[test]
    fn a_change_counts_at_once_and_a_failed_one_no_longer() {
        let mut settings = with(ThemeSetting::Light);
        settings.change(Change::Theme(ThemeSetting::Dark));
        settings.change(Change::FontSize(FontSize::MOST));
        assert_eq!(settings.current().theme, ThemeSetting::Dark);
        assert_eq!(settings.current().font_size, FontSize::MOST);

        assert_eq!(settings.next(), Some(Change::Theme(ThemeSetting::Dark)));
        let written = Config {
            theme: ThemeSetting::Dark,
            window: WindowMode::Windows, // by hand, meanwhile
            ..Config::default()
        };
        settings.written(Ok(written));
        assert_eq!(settings.current().font_size, FontSize::MOST);
        assert_eq!(settings.current().window, WindowMode::Windows);

        settings.written(Err(failed()));
        assert_eq!(settings.next(), None);
        assert_eq!(settings.current().font_size, FontSize::default());
        assert_eq!(settings.current().theme, ThemeSetting::Dark);
        assert_eq!(settings.problem(), Some(&failed()));
        settings.read(Ok(Config::default()));
        assert_eq!(settings.problem(), None);
    }

    #[test]
    fn a_mistake_in_the_file_keeps_the_settings() {
        let mut settings = with(ThemeSetting::Dark);
        let mistake = Unreadable {
            reason: "?".into(),
            line: Some(8),
        };
        settings.read(Err(mistake.clone()));
        assert_eq!(settings.current().theme, ThemeSetting::Dark);
        let problem = NotChanged::Unreadable(mistake);
        assert_eq!(settings.problem(), Some(&problem));
    }

    #[test]
    fn the_other_theme_is_for_now_only() {
        for (set, system) in [
            (ThemeSetting::Light, true),
            (ThemeSetting::Dark, false),
            (ThemeSetting::System, false),
            (ThemeSetting::System, true),
        ] {
            let mut settings = with(set);
            let dark = settings.is_dark(system);
            settings.toggle(system);
            assert_eq!(settings.is_dark(system), !dark);
            assert!(settings.theme_for_now().is_some());
            assert_eq!(settings.current().theme, set);
            settings.toggle(system);
            assert_eq!(settings.is_dark(system), dark);
            assert_eq!(settings.theme_for_now(), None);
        }
    }

    #[test]
    fn setting_a_theme_ends_the_one_for_now() {
        let mut settings = Settings::new(Ok(Config::default()), Some(ThemeChoice::Dark));
        assert!(settings.is_dark(false));
        settings.change(Change::FontSize(FontSize::MOST));
        assert!(settings.is_dark(false));
        // The one that was set already.
        settings.change(Change::Theme(ThemeSetting::System));
        assert!(!settings.is_dark(false));
        assert_eq!(settings.theme_for_now(), None);
    }
}
