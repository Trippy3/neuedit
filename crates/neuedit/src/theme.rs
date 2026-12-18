//! Solarized Light / Dark, the only two themes Neu Edit ships.

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use ne_core::config::ThemeChoice;

const SOLARIZED: &str = include_str!("../assets/solarized.json");

/// Japanese-capable UI font per platform.
fn ui_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "Hiragino Sans"
    } else {
        "Noto Sans CJK JP"
    }
}

pub fn init(choice: ThemeChoice, cx: &mut App) {
    if let Err(error) = ThemeRegistry::global_mut(cx).load_themes_from_str(SOLARIZED) {
        eprintln!("failed to load Solarized themes: {error:#}");
        return;
    }
    let themes = ThemeRegistry::global(cx).themes().clone();
    let light = themes.get("Solarized Light").cloned();
    let dark = themes.get("Solarized Dark").cloned();
    Theme::update(cx, |theme| {
        if let Some(light) = light {
            theme.light_theme = light;
        }
        if let Some(dark) = dark {
            theme.dark_theme = dark;
        }
        theme.font_family = ui_font().into();
    });
    Theme::change(mode(choice == ThemeChoice::Dark), None, cx);
}

pub fn mode(dark: bool) -> ThemeMode {
    if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}
