//! The settings of the app, the same in every window. A change counts at once, and is written to
//! the settings file beside it, one after the other.

use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::*;
#[cfg(target_os = "linux")]
use ne_core::config::ThemeSetting;
use ne_core::config::{self, Config, ThemeChoice, Unreadable};
use ne_core::settings::Settings;
use ne_core::settings_file::{self, Change, NotChanged};

use crate::{html, theme};

struct InUse {
    settings: Settings,
    /// `None`: the system does not say where settings go.
    path: Option<PathBuf>,
    /// `write` is running.
    writing: bool,
    /// Whether the desktop was dark at the start, until GPUI tells how it is.
    dark_desktop: Option<bool>,
}

impl Global for InUse {}

/// Whether the first window is to be as the desktop is, going by what the settings file said and
/// the theme given on the command line.
#[cfg(target_os = "linux")]
pub fn follows_desktop(read: &Result<Config, Unreadable>, for_now: Option<ThemeChoice>) -> bool {
    let theme = read
        .as_ref()
        .map_or(ThemeSetting::default(), |config| config.theme);
    for_now.is_none() && theme == ThemeSetting::System
}

/// Follow what the file `path` said at the start, and the theme given on the command line.
/// `dark_desktop`: whether the desktop is dark, if that is known already. After `theme::init`.
pub fn init(
    path: Option<PathBuf>,
    read: Result<Config, Unreadable>,
    for_now: Option<ThemeChoice>,
    dark_desktop: Option<bool>,
    cx: &mut App,
) {
    cx.set_global(InUse {
        settings: Settings::new(read, for_now),
        path,
        writing: false,
        dark_desktop,
    });
    follow(cx);
    // What was changed right before the end is written before it.
    cx.on_app_quit(|cx| {
        let in_use = cx.global::<InUse>();
        for change in in_use.settings.waiting() {
            if let Err(error) = write_now(in_use.path.as_deref(), change) {
                eprintln!("a setting was not kept: {error:?}");
                break;
            }
        }
        async {}
    })
    .detach();
}

pub fn current(cx: &App) -> Config {
    cx.global::<InUse>().settings.current()
}

/// The theme shown in place of the one that is set.
pub fn theme_for_now(cx: &App) -> Option<ThemeChoice> {
    cx.global::<InUse>().settings.theme_for_now()
}

pub fn problem(cx: &App) -> Option<NotChanged> {
    cx.global::<InUse>().settings.problem().cloned()
}

/// The settings file, whether or not it is there.
pub fn path(cx: &App) -> Option<PathBuf> {
    cx.global::<InUse>().path.clone()
}

/// Change a setting, in every window and in the file.
pub fn change(change: Change, cx: &mut App) {
    let in_use = cx.global_mut::<InUse>();
    in_use.settings.change(change);
    let start = !std::mem::replace(&mut in_use.writing, true);
    follow(cx);
    if start {
        cx.spawn(async move |cx| write(cx).await).detach();
    }
}

/// Write the changes that wait, until none does.
async fn write(cx: &mut AsyncApp) {
    loop {
        let next = cx.update(|cx| {
            let in_use = cx.global_mut::<InUse>();
            let next = in_use.settings.next();
            in_use.writing = next.is_some();
            next.map(|change| (in_use.path.clone(), change))
        });
        let Some((path, change)) = next else {
            return;
        };
        let written = cx
            .background_executor()
            .spawn(async move { write_now(path.as_deref(), change) })
            .await;
        cx.update(|cx| {
            cx.global_mut::<InUse>().settings.written(written);
            follow(cx);
        });
    }
}

fn write_now(path: Option<&Path>, change: Change) -> Result<Config, NotChanged> {
    match path {
        Some(path) => settings_file::change(path, change),
        None => Err(NotChanged::Unwritable("保存する場所がわかりません".into())),
    }
}

/// Read the file again. `anew`: a change that could not be written is forgotten, to be tried
/// again; otherwise that stays told as long as the file says the same.
pub fn read(anew: bool, cx: &mut App) {
    let Some(path) = path(cx) else {
        return;
    };
    cx.spawn(async move |cx| {
        let read = cx
            .background_executor()
            .spawn(async move { config::load(&path) })
            .await;
        cx.update(|cx| {
            let settings = &mut cx.global_mut::<InUse>().settings;
            let unwritten = matches!(settings.problem(), Some(NotChanged::Unwritable(_)));
            if anew || !unwritten || read.as_ref() != Ok(&settings.current()) {
                settings.read(read);
                follow(cx);
            }
        });
    })
    .detach();
}

/// Show the other theme, until Neu Edit ends or a theme is set.
pub fn toggle_theme(cx: &mut App) {
    let system = system_is_dark(cx);
    cx.global_mut::<InUse>().settings.toggle(system);
    follow(cx);
}

/// Show `theme`, given on the command line of a later `neuedit`, until Neu Edit ends or a theme
/// is set.
pub fn show_for_now(theme: ThemeChoice, cx: &mut App) {
    cx.global_mut::<InUse>().settings.show_for_now(theme);
    follow(cx);
}

/// The desktop went from light to dark or back. Called while the platform holds on to its
/// windows, so what follows from it comes afterwards.
pub fn system_changed(cx: &App) {
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            cx.global_mut::<InUse>().dark_desktop = None;
            follow(cx);
        })
    })
    .detach();
}

fn system_is_dark(cx: &App) -> bool {
    cx.global::<InUse>().dark_desktop.unwrap_or_else(|| {
        matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        )
    })
}

/// Show everything as the settings say: GPUI and every HTML preview. This is the only place
/// that changes the theme.
fn follow(cx: &mut App) {
    let dark = cx.global::<InUse>().settings.is_dark(system_is_dark(cx));
    if cx.theme().mode.is_dark() != dark {
        Theme::change(theme::mode(dark), None, cx);
    }
    html::set_color_scheme(dark);
    cx.refresh_windows();
}
