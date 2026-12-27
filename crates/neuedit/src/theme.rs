//! Solarized Light / Dark, the only two themes Neu Edit ships.

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use ne_core::config::ThemeChoice;

const SOLARIZED: &str = include_str!("../assets/solarized.json");

/// Solarized's blue. Its accent colors are the same in Light and Dark.
pub const BLUE: u32 = 0x268bd2;
/// Solarized's yellow. GPUI Kit's `warning` comes from the theme's `base.yellow`, a
/// muted tone that does not read as a warning.
pub const YELLOW: u32 = 0xb58900;
/// For answers that lose something: Solarized's red, a little darker so that text in it
/// or on it can be read (contrast 5.1 with Light's background).
pub const RED: u32 = 0xc92a27;
pub const ON_RED: u32 = 0xfdf6e3;
/// The same as text on Dark's background, where `RED` is too dark (contrast 5.0).
const RED_ON_DARK: u32 = 0xef6a66;

/// Red text that can be read on the theme's background.
pub fn red_text(dark: bool) -> gpui_kit::Hsla {
    gpui_kit::rgb(if dark { RED_ON_DARK } else { RED }).into()
}

/// Behind the clause that an input method converts. Dark's selection is too close to its
/// background for that; this is Solarized's blue on it, darker so that the text on it can be
/// read (contrast 5.5, and 2.5 with the background). Light's selection stands out.
#[cfg(target_os = "macos")]
pub fn clause(cx: &App) -> gpui_kit::Hsla {
    use gpui_kit::component::ActiveTheme as _;
    if cx.theme().mode.is_dark() {
        gpui_kit::rgb(0x19699b).into()
    } else {
        cx.theme().selection
    }
}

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

/// Switch between Light and Dark everywhere: GPUI and every HTML preview. The theme is
/// the app's, not a document's, so this is the only place that changes it.
pub fn toggle(window: &mut gpui_kit::Window, cx: &mut App) {
    use gpui_kit::component::ActiveTheme as _;
    let dark = !cx.theme().mode.is_dark();
    Theme::change(mode(dark), Some(window), cx);
    crate::html::set_color_scheme(dark);
}

/// Apply a theme given on the command line of a later `neuedit`, to every window.
pub fn set(choice: ThemeChoice, cx: &mut App) {
    let dark = choice == ThemeChoice::Dark;
    Theme::change(mode(dark), None, cx);
    crate::html::set_color_scheme(dark);
    cx.refresh_windows();
}
