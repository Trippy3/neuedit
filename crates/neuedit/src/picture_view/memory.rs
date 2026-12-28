//! The memory that all pictures open in tabs take together.
//!
//! One that is on the screen is always kept. The others are kept too, to be there at once
//! when their tab is selected, until all together take too much: then those that were not
//! looked at for longest go, and are read again when they are.

use std::cell::Cell;

use gpui_kit::{App, Global, WeakEntity};

use super::PictureView;

/// The most for all pictures together, unless those on the screen take more.
const MOST: u64 = 256 * 1024 * 1024;

#[derive(Default)]
struct Open(Vec<WeakEntity<PictureView>>);

impl Global for Open {}

/// What a picture takes, and whether it is needed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    pub bytes: u64,
    pub on_screen: bool,
    /// Larger for one looked at later.
    pub looked_at: u64,
}

/// Counts the looks at pictures.
pub(super) fn now() -> u64 {
    thread_local!(static LOOKS: Cell<u64> = const { Cell::new(0) });
    LOOKS.with(|looks| looks.replace(looks.get() + 1))
}

pub(super) fn opened(view: WeakEntity<PictureView>, cx: &mut App) {
    cx.default_global::<Open>().0.push(view);
}

/// Let go of pictures if they take too much, once what is going on is done.
pub(super) fn make_room(cx: &mut App) {
    cx.defer(|cx| {
        let open = cx.default_global::<Open>();
        open.0.retain(|view| view.upgrade().is_some());
        let views: Vec<_> = open.0.iter().filter_map(WeakEntity::upgrade).collect();
        let held: Vec<_> = views.iter().map(|view| view.read(cx).held()).collect();
        for index in to_let_go(&held, MOST) {
            views[index].update(cx, |view, cx| view.let_go(cx));
        }
    });
}

/// Those to let go of, so that the rest takes at most `most`.
fn to_let_go(held: &[Held], most: u64) -> Vec<usize> {
    let mut total: u64 = held.iter().map(|held| held.bytes).sum();
    let mut hidden: Vec<usize> = (0..held.len())
        .filter(|index| !held[*index].on_screen && held[*index].bytes > 0)
        .collect();
    hidden.sort_by_key(|index| held[*index].looked_at);
    hidden
        .into_iter()
        .take_while(|index| {
            let over = total > most;
            total -= if over { held[*index].bytes } else { 0 };
            over
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Held, to_let_go};

    fn held(bytes: u64, on_screen: bool, looked_at: u64) -> Held {
        Held {
            bytes,
            on_screen,
            looked_at,
        }
    }

    #[test]
    fn those_not_looked_at_for_longest_go_first() {
        let all = [held(40, false, 3), held(40, false, 1), held(40, true, 0)];
        assert!(to_let_go(&all, 120).is_empty());
        assert_eq!(to_let_go(&all, 119), [1]);
        assert_eq!(to_let_go(&all, 50), [1, 0]);
    }

    #[test]
    fn what_is_on_the_screen_stays() {
        let all = [held(500, true, 0), held(0, false, 1), held(9, false, 2)];
        assert_eq!(to_let_go(&all, 100), [2]);
    }
}
