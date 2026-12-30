//! The colours and small parts of the screens Neu Edit draws itself: the settings, and a window
//! without a file. They are theirs alone; the theme of the app stays as it is.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

/// Where the keyboard is: a line this wide, this far from what it is around.
const RING: Pixels = px(2.);

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub ground: Hsla,
    /// Behind a group of controls.
    pub panel: Hsla,
    pub text: Hsla,
    pub heading: Hsla,
    pub note: Hsla,
    pub line: Hsla,
    /// What is selected, and links.
    pub accent: Hsla,
    /// The selected one of two, on `panel`.
    pub picked: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub on_primary: Hsla,
    pub switch_off: Hsla,
    pub switch_off_hover: Hsla,
    pub switch_on: Hsla,
    pub switch_on_hover: Hsla,
    pub knob: Hsla,
    pub warning: Hsla,
}

impl Look {
    pub fn of(cx: &App) -> Self {
        if cx.theme().mode.is_dark() {
            Self::dark()
        } else {
            Self::light()
        }
    }

    fn light() -> Self {
        Self {
            dark: false,
            ground: rgb(0xfdf6e3).into(),
            panel: rgb(0xeee8d5).into(),
            text: rgb(0x586e75).into(),
            heading: rgb(0x344f58).into(),
            note: rgb(0x5f747b).into(),
            line: rgb(0xdcd4bc).into(),
            accent: rgb(0x1f73ad).into(),
            picked: rgb(0xfdf6e3).into(),
            primary: rgb(0x586e75).into(),
            primary_hover: rgb(0x637b83).into(),
            on_primary: rgb(0xfdf6e3).into(),
            switch_off: rgb(0x879690).into(),
            switch_off_hover: rgb(0x97a8a1).into(),
            switch_on: rgb(0x1f73ad).into(),
            switch_on_hover: rgb(0x2381c2).into(),
            knob: rgb(0xfffdf3).into(),
            warning: rgb(0xa33822).into(),
        }
    }

    fn dark() -> Self {
        Self {
            dark: true,
            ground: rgb(0x002b36).into(),
            panel: rgb(0x073642).into(),
            text: rgb(0xfdf6e3).into(),
            heading: rgb(0xfdf6e3).into(),
            note: rgb(0x9eb0b1).into(),
            line: rgb(0x174955).into(),
            accent: rgb(0x69b7ee).into(),
            picked: rgb(0x145267).into(),
            primary: rgb(0x0d667d).into(),
            primary_hover: rgb(0x0f728c).into(),
            switch_off: rgb(0x65858b).into(),
            switch_off_hover: rgb(0x71959c).into(),
            warning: rgb(0xff9c87).into(),
            ..Self::light()
        }
    }

    /// The line around what the keyboard is on: `handle`, with corners of `radius` and a
    /// `border`. Not if it came there by a click (`KeyboardPlace`), which the pointer has shown.
    pub fn ring(
        &self,
        handle: &FocusHandle,
        place: &KeyboardPlace,
        radius: Pixels,
        border: Pixels,
        window: &Window,
    ) -> Option<Div> {
        (place.by_key && handle.is_focused(window)).then(|| self.frame(radius, RING, border))
    }

    /// A line in `accent`, `away` from what it is a child of.
    pub fn frame(&self, radius: Pixels, away: Pixels, border: Pixels) -> Div {
        div()
            .absolute()
            .inset(-(away + RING + border))
            .rounded(radius + away + RING)
            .border(RING)
            .border_color(self.accent)
    }
}

/// How the keyboard came to where it is. GPUI's own answer changes as soon as the pointer moves.
#[derive(Default)]
pub struct KeyboardPlace {
    at: Option<FocusHandle>,
    by_key: bool,
}

impl KeyboardPlace {
    /// See where it is, whenever the view is drawn: GPUI tells of a move only after the frame
    /// that shows it. Returns whether it has just come there by a key.
    pub fn look(&mut self, window: &Window, cx: &App) -> bool {
        let at = window.focused(cx);
        if at == self.at {
            return false;
        }
        self.at = at;
        self.by_key = window.last_input_was_keyboard();
        self.by_key
    }
}

/// An icon of `assets::ICONS`, in the colour of the text around it unless given one.
pub fn icon(path: &'static str, size: Pixels, color: Hsla) -> Svg {
    svg().path(path).flex_none().size(size).text_color(color)
}

/// The knob of a switch and the selected one of two stand out a little.
pub fn small_shadow(alpha: f32) -> Vec<BoxShadow> {
    let color = hsla(195. / 360., 1., 0.063, alpha);
    // What CSS calls a blur of 3 pixels.
    vec![BoxShadow::new(px(0.), px(1.), color).blur_radius(px(1.5))]
}
