//! How the settings are laid out in a window of a certain size.

use gpui_kit::*;

/// The widest they get.
const COLUMN: Pixels = px(680.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub side: Pixels,
    pub top: Pixels,
    /// Between the pictures of the themes, and how high these are.
    pub gap: Pixels,
    pub picture: Pixels,
    /// Two choices come under what they are for.
    pub narrow: bool,
    /// The example of the text size takes two lines.
    pub tiny: bool,
}

impl Room {
    pub fn of(window: Size<Pixels>) -> Self {
        let narrow = window.width <= px(620.);
        let least = if narrow { px(20.) } else { px(32.) };
        Self {
            side: ((window.width - COLUMN) / 2.).max(least),
            top: (window.height * 0.043).clamp(px(22.), px(48.)),
            gap: if narrow { px(10.) } else { px(16.) },
            picture: if narrow {
                (window.width * 0.13).clamp(px(54.), px(78.))
            } else {
                px(84.)
            },
            narrow,
            tiny: window.width <= px(480.),
        }
    }

    /// Above the line between two groups, and below it.
    pub fn around_line(&self) -> (Pixels, Pixels) {
        if self.narrow {
            (px(19.), px(18.))
        } else {
            (px(23.), px(22.))
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{px, size};

    use super::Room;

    fn of(width: f32, height: f32) -> Room {
        Room::of(size(px(width), px(height)))
    }

    #[test]
    fn the_settings_stay_in_their_column() {
        assert_eq!(of(1100., 820.).side, px(210.));
        assert_eq!(of(720., 440.).side, px(32.));
        assert_eq!(of(340., 760.).side, px(20.));
    }

    #[test]
    fn a_low_window_has_less_room_above() {
        assert_eq!(of(1100., 820.).top, px(820. * 0.043));
        assert_eq!(of(720., 440.).top, px(22.));
        assert_eq!(of(1100., 2000.).top, px(48.));
    }

    #[test]
    fn the_pictures_follow_a_narrow_window() {
        assert_eq!(of(621., 760.).picture, px(84.));
        assert_eq!(of(620., 760.).picture, px(78.));
        assert_eq!(of(340., 760.).picture, px(54.));
        assert!(of(481., 760.).narrow && !of(481., 760.).tiny && of(480., 760.).tiny);
    }
}
