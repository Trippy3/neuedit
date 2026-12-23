//! Scrolling the rendered Markdown with the keyboard: GPUI Kit's view answers only to the
//! wheel and its scrollbar. The keys are a browser's, so a report and a note read alike.

use gpui_kit::*;

use super::DocumentView;

/// How far an arrow key goes.
const LINE: Pixels = px(40.);
/// What stays on the screen when a page is turned, to find one's place by.
const OVERLAP: Pixels = px(52.);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    By(Pixels),
    Start,
    End,
}

/// What a key does in a view `height` tall. Keys with Ctrl, Alt or the platform key are
/// left to shortcuts, but for Ctrl+Home and Ctrl+End.
fn move_for(key: &str, modifiers: Modifiers, height: Pixels) -> Option<Move> {
    let page = (height - OVERLAP).max(LINE);
    match key {
        "home" if !modifiers.alt => return Some(Move::Start),
        "end" if !modifiers.alt => return Some(Move::End),
        _ if modifiers.control || modifiers.alt || modifiers.platform => return None,
        _ => {}
    }
    Some(Move::By(match key {
        "pagedown" => page,
        "pageup" => -page,
        "space" if modifiers.shift => -page,
        "space" => page,
        "down" => LINE,
        "up" => -LINE,
        _ => return None,
    }))
}

impl DocumentView {
    /// A key in the rendered Markdown.
    pub(super) fn scroll_with_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = &self.text_view else {
            return;
        };
        let list = view.read(cx).list_state().clone();
        let keystroke = &event.keystroke;
        let height = list.viewport_bounds().size.height;
        let Some(to) = move_for(&keystroke.key, keystroke.modifiers, height) else {
            return;
        };
        match to {
            Move::By(distance) => list.scroll_by(distance),
            Move::Start => list.scroll_to(ListOffset::default()),
            Move::End => list.scroll_to_end(),
        }
        view.update(cx, |_, cx| cx.notify());
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would come with it.
    use super::{LINE, Move, OVERLAP, move_for};
    use gpui_kit::{Modifiers, px};

    const HEIGHT: gpui_kit::Pixels = px(700.);

    fn plain(key: &str) -> Option<Move> {
        move_for(key, Modifiers::default(), HEIGHT)
    }

    #[test]
    fn a_page_keeps_some_of_the_text() {
        assert_eq!(plain("pagedown"), Some(Move::By(HEIGHT - OVERLAP)));
        assert_eq!(plain("pageup"), Some(Move::By(OVERLAP - HEIGHT)));
        assert_eq!(plain("space"), plain("pagedown"));
        assert_eq!(
            move_for("space", Modifiers::shift(), HEIGHT),
            plain("pageup")
        );
    }

    #[test]
    fn a_low_window_still_moves_forward() {
        let to = move_for("pagedown", Modifiers::default(), px(30.));
        assert_eq!(to, Some(Move::By(LINE)));
    }

    #[test]
    fn home_and_end_work_with_and_without_control() {
        for modifiers in [Modifiers::default(), Modifiers::control()] {
            assert_eq!(move_for("home", modifiers, HEIGHT), Some(Move::Start));
            assert_eq!(move_for("end", modifiers, HEIGHT), Some(Move::End));
        }
    }

    #[test]
    fn shortcuts_and_letters_are_left_alone() {
        assert_eq!(move_for("pagedown", Modifiers::control(), HEIGHT), None);
        assert_eq!(move_for("space", Modifiers::alt(), HEIGHT), None);
        assert_eq!(plain("a"), None);
    }
}
