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

fn brand(path: &str) -> Option<&'static [u8]> {
    match path {
        LOGO_LIGHT => Some(include_bytes!("../../../brand/logo-light.svg")),
        LOGO_DARK => Some(include_bytes!("../../../brand/logo-dark.svg")),
        ICON => Some(include_bytes!("../../../brand/icon.svg")),
        _ => None,
    }
}

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = brand(path) {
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
    fn the_icon_is_embedded() {
        assert!(AppAssets.load(ICON).unwrap().is_some());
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
