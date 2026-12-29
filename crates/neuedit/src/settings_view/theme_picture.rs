//! What a theme looks like, small: a tab bar, a heading, two lines and three code colours. It
//! is drawn as wide and high as there is room, so its measures are parts of these.

use gpui_kit::*;

const WIDTH: f32 = 200.;
const HEIGHT: f32 = 84.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Light,
    Dark,
    /// Light at the left and dark at the right.
    Both,
}

struct Colors {
    page: u32,
    bar: u32,
    text: u32,
}

const LIGHT: Colors = Colors {
    page: 0xfdf6e3,
    bar: 0xebe3cc,
    text: 0x526971,
};
const DARK: Colors = Colors {
    page: 0x002b36,
    bar: 0x10414e,
    text: 0xc5d6d5,
};
/// Solarized's accent colours, the same in both.
const CODE: [(f32, f32, u32); 3] = [
    (26., 27., 0x268bd2),
    (57., 41., 0x2aa198),
    (102., 19., 0xcb4b16),
];

/// A picture `0` high. The lines in it are few pixels high: each a whole number of them, or
/// some would be thinner than others.
#[derive(Clone, Copy)]
struct High(Pixels);

impl High {
    fn of(self, part: f32) -> Pixels {
        (self.0 * (part / HEIGHT)).round()
    }

    fn part(self, x: f32, y: f32, width: f32, height: f32) -> Div {
        div()
            .absolute()
            .left(relative(x / WIDTH))
            .top(self.of(y))
            .w(relative(width / WIDTH))
            .h(self.of(height))
    }
}

/// What is on the page, without the page itself, whose corners are round.
fn page(colors: &Colors, high: High) -> Div {
    let text: Hsla = rgb(colors.text).into();
    let faint = text.opacity(0.52);
    div()
        .absolute()
        .inset_0()
        .child(high.part(21., 3., 47., 11.).bg(rgb(colors.page)))
        .child(high.part(26., 25., 69., 6.).rounded(px(2.)).bg(text))
        .child(high.part(26., 39., 139., 3.).bg(faint))
        .child(high.part(26., 47., 103., 3.).bg(faint))
        .children(
            CODE.map(|(x, width, color)| {
                high.part(x, 59., width, 5.).rounded(px(2.)).bg(rgb(color))
            }),
        )
}

fn bar(colors: &Colors, high: High) -> Div {
    high.part(0., 0., WIDTH, 13.).bg(rgb(colors.bar))
}

/// It fills what it is a child of, which is `height` high and has corners of `radius` inside.
pub fn picture(shown: Shown, height: Pixels, radius: Pixels) -> Div {
    let high = High(height);
    let whole = |colors: &Colors| {
        div()
            .absolute()
            .inset_0()
            .rounded(radius)
            .bg(rgb(colors.page))
            .child(bar(colors, high).rounded_t(radius))
            .child(page(colors, high))
    };
    match shown {
        Shown::Light => whole(&LIGHT),
        Shown::Dark => whole(&DARK),
        Shown::Both => whole(&LIGHT).child(
            high.part(WIDTH / 2., 0., WIDTH / 2., HEIGHT)
                .rounded_r(radius)
                .bg(rgb(DARK.page))
                .overflow_hidden()
                .child(bar(&DARK, high).rounded_tr(radius))
                // As if it were whole, of which this is the right half.
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(relative(-1.))
                        .w(relative(2.))
                        .h_full()
                        .child(page(&DARK, high)),
                ),
        ),
    }
}
