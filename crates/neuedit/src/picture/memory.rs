//! The memory that all pictures take together: those in tabs of their own, and those in the
//! text of documents.
//!
//! One that is on the screen is always kept. The others are kept too, to be there at once
//! when they are looked at, until all together take too much: then those that were not
//! looked at for longest go, and are read again when they are.

use std::cell::Cell;

use gpui_kit::{App, EntityId, Global, WeakEntity};

/// What is aimed at for all pictures together. No limit for the app: those on the screen are
/// kept if they take more, and reading one takes memory besides.
const MOST: u64 = 256 * 1024 * 1024;

/// Someone who keeps pictures.
pub trait Keeper: Sized + 'static {
    /// What each of them takes.
    fn held(&self) -> Vec<Held>;
    /// Let go of those at these places in what [`Keeper::held`] gave just before.
    fn let_go(&mut self, which: &[usize], cx: &mut App);
}

/// `None` once it is closed.
type AskHeld = Box<dyn Fn(&App) -> Option<Vec<Held>>>;
type TellToLetGo = Box<dyn Fn(&[usize], &mut App)>;

#[derive(Default)]
struct Open(Vec<(AskHeld, TellToLetGo)>);

impl Global for Open {}

/// What a picture takes, and whether it is needed.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub bytes: u64,
    pub on_screen: bool,
    /// Larger for one looked at later.
    pub looked_at: u64,
}

/// The document that shows pictures on the screen. A tab on its way to another window is
/// there twice for a moment, and what the old one says last must not hide the new one's.
#[derive(Default)]
pub struct ShownBy(Option<EntityId>);

impl ShownBy {
    pub fn is_some(&self) -> bool {
        self.0.is_some()
    }

    /// `document` shows them now, or does not any more. Whether that changes anything.
    pub fn set(&mut self, document: EntityId, shows: bool) -> bool {
        let before = self.0;
        if shows {
            self.0 = Some(document);
        } else if self.0 == Some(document) {
            self.0 = None;
        }
        self.0 != before
    }
}

/// Counts the looks at pictures.
pub fn now() -> u64 {
    thread_local!(static LOOKS: Cell<u64> = const { Cell::new(0) });
    LOOKS.with(|looks| looks.replace(looks.get() + 1))
}

pub fn opened<K: Keeper>(keeper: WeakEntity<K>, cx: &mut App) {
    let asked = keeper.clone();
    let ask: AskHeld = Box::new(move |cx| Some(asked.upgrade()?.read(cx).held()));
    let tell: TellToLetGo = Box::new(move |which, cx| {
        let _ = keeper.update(cx, |keeper, cx| keeper.let_go(which, cx));
    });
    cx.default_global::<Open>().0.push((ask, tell));
}

/// Let go of pictures if they take too much, once what is going on is done.
pub fn make_room(cx: &mut App) {
    cx.defer(|cx| {
        let mut open = std::mem::take(&mut cx.default_global::<Open>().0);
        let mut held = Vec::new();
        open.retain(|(ask, _)| {
            let of_one = ask(cx);
            let is_open = of_one.is_some();
            held.extend(of_one);
            is_open
        });
        let all = held.concat();
        let go = to_let_go(&all, MOST);
        let mut first = 0;
        for ((_, tell), of_one) in open.iter().zip(&held) {
            let after = first + of_one.len();
            let places = go.iter().filter(|index| (first..after).contains(*index));
            let which: Vec<_> = places.map(|index| index - first).collect();
            if !which.is_empty() {
                tell(&which, cx);
            }
            first = after;
        }
        // Any that were opened meanwhile come after these.
        let opened = &mut cx.default_global::<Open>().0;
        open.append(opened);
        *opened = open;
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
    use gpui_kit::EntityId;

    use super::{Held, ShownBy, to_let_go};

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
    fn the_old_tab_of_one_that_moved_does_not_hide_the_new_one() {
        let (old, new) = (EntityId::from(1), EntityId::from(2));
        let mut shown = ShownBy::default();
        assert!(!shown.set(old, false));
        assert!(shown.set(old, true) && !shown.set(old, true));
        assert!(shown.set(new, true));
        assert!(!shown.set(old, false) && shown.is_some());
        assert!(shown.set(new, false) && !shown.is_some());
    }

    #[test]
    fn what_is_on_the_screen_stays() {
        let all = [held(500, true, 0), held(0, false, 1), held(9, false, 2)];
        assert_eq!(to_let_go(&all, 100), [2]);
    }
}
