//! The app's assets: its logo and icon, GPUI Kit's component icons, and the few Lucide icons it adds.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

// Only these are embedded, not the whole catalog.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [CodeXml, LocateFixed, Maximize, PanelLeft, ZoomIn, ZoomOut]
);

/// The logo for a light and a dark background, and the size it is drawn at.
pub const LOGO_LIGHT: &str = "brand/logo-light.svg";
pub const LOGO_DARK: &str = "brand/logo-dark.svg";
pub const LOGO_SIZE: (f32, f32) = (188., 44.);
/// The app's icon, the same for both backgrounds.
pub const ICON: &str = "brand/icon.svg";

/// The icons of the settings and of a window without a file. The first is also on the settings'
/// tab.
pub const ICON_SETTINGS: &str = "icons/own/settings.svg";
pub const ICON_FOLDER: &str = "icons/own/folder.svg";
pub const ICON_NEW_FILE: &str = "icons/own/new-file.svg";
pub const ICON_MINUS: &str = "icons/own/minus.svg";
pub const ICON_PLUS: &str = "icons/own/plus.svg";
pub const ICON_TICK: &str = "icons/own/tick.svg";

fn own(path: &str) -> Option<&'static [u8]> {
    match path {
        LOGO_LIGHT => Some(include_bytes!("../../../brand/logo-light.svg")),
        LOGO_DARK => Some(include_bytes!("../../../brand/logo-dark.svg")),
        ICON => Some(include_bytes!("../../../brand/icon.svg")),
        ICON_SETTINGS => Some(include_bytes!("../assets/icons/settings.svg")),
        ICON_FOLDER => Some(include_bytes!("../assets/icons/folder.svg")),
        ICON_NEW_FILE => Some(include_bytes!("../assets/icons/new-file.svg")),
        ICON_MINUS => Some(include_bytes!("../assets/icons/minus.svg")),
        ICON_PLUS => Some(include_bytes!("../assets/icons/plus.svg")),
        ICON_TICK => Some(include_bytes!("../assets/icons/tick.svg")),
        _ => None,
    }
}

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = own(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_are_embedded() {
        for path in [
            ICON,
            ICON_SETTINGS,
            ICON_FOLDER,
            ICON_NEW_FILE,
            ICON_MINUS,
            ICON_PLUS,
            ICON_TICK,
        ] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
        }
    }

    #[test]
    fn both_logos_are_embedded_at_the_size_they_are_drawn_at() {
        let (width, height) = LOGO_SIZE;
        for path in [LOGO_LIGHT, LOGO_DARK] {
            let bytes = AppAssets.load(path).unwrap().expect(path);
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(
                svg.contains(&format!(r#"width="{width}" height="{height}""#)),
                "{path}"
            );
        }
    }
}
