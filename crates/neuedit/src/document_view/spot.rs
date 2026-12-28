//! Keeping the reader's place when switching between the source and the rendered view
//! (VS Code's Markdown preview and Zed's follow the editor the same way). The place is
//! a source offset and how far down the window it shows: leaving the source it is the
//! cursor, or the top line if the cursor is out of sight; leaving the rendered view it
//! is the text at the top of the window. The mode switched to shows that place as far
//! down its window, but a source at its top leads to a view at its top, if the place
//! shows there: the two differ in height, and making up for it would cut off the first
//! line. Coming back to the source from a view not scrolled since it was
//! shown leaves the cursor where it was, so a look at the view costs no place.
//!
//! Placing is given up as soon as the user acts: presses a key or a mouse button in the
//! document, scrolls the view, moves the cursor, or the document reloads or goes out of
//! sight. What the user does comes first.
//!
//! Markdown maps source offsets through the rendered view (`range_for_source`,
//! `bounds_for_source_offset`). An HTML page keeps no source positions, so its places
//! are named by the text a reader sees (`ne_core::anchor`, `page_spot`).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::channel::oneshot;
use gpui_kit::component::RopeExt as _;
use gpui_kit::component::text::CaretAffinity;
use gpui_kit::*;
use ne_core::anchor::VisibleText;
use ne_core::kind::{FileKind, Mode};

use super::DocumentView;
use crate::actions::ToggleMode;
use crate::page_spot::{self, PageSpot};

/// A place: a byte offset of the source, shown `frac` of the way down the window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    offset: usize,
    frac: f32,
    /// The window it was in was at the top of its text.
    at_top: bool,
}

/// Where the rendered view was left after showing a place, to tell whether the reader
/// scrolled it since.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Markdown(ListOffset),
}

#[derive(Default)]
pub(super) struct Spots {
    /// Counts switches and what the user does: placing for an older count stops. Shared
    /// with the Markdown view's scroll handler, which counts the reader's scrolls.
    generation: Rc<Cell<u64>>,
    shown: Option<Shown>,
    /// What waits for the page, to place it or the source. The next switch replaces it.
    placing: Option<Task<()>>,
}

impl Spots {
    pub(super) fn current(&self) -> u64 {
        self.generation.get()
    }

    /// Stop placing: the user acted, or the place no longer applies.
    pub(super) fn cancel(&self) {
        self.generation.set(self.generation.get() + 1);
    }

    /// Cancels placing whenever called, from anywhere (a scroll handler).
    pub(super) fn canceller(&self) -> impl Fn() + 'static {
        let generation = self.generation.clone();
        move || generation.set(generation.get() + 1)
    }
}

/// Where the editor's cursor and scroll were, to tell whether the user moved them.
#[derive(PartialEq)]
struct EditorAt {
    cursor: usize,
    scroll: Point<Pixels>,
}

/// What leaving a mode hands to the mode switched to.
pub(super) enum Leaving {
    Nothing,
    /// From the source; `loads` and `stale` say whether the page is about to reload.
    Source {
        spot: Spot,
        loads: usize,
        stale: bool,
    },
    Markdown(Spot),
    Page(oneshot::Receiver<Option<PageSpot>>),
}

/// How many frames to wait for a view to lay out what it is to show.
const FRAMES: usize = 90;
/// How long to wait for a page to reload before showing a place in it.
const RELOAD_WAIT: Duration = Duration::from_secs(3);

type Step = Rc<dyn Fn(&mut DocumentView, &mut Window, &mut Context<DocumentView>) -> bool>;

impl DocumentView {
    /// Note the reader's place in the mode being left.
    pub(super) fn leave_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Leaving {
        self.spots.cancel();
        let shown = self.spots.shown.take();
        match (self.mode, self.kind) {
            (Mode::Source, _) => match self.source_spot(window, cx) {
                Some(spot) => Leaving::Source {
                    spot,
                    loads: self.page_loads(),
                    stale: self.html_stale,
                },
                None => Leaving::Nothing,
            },
            (Mode::View, FileKind::Markdown) => {
                let Some(view) = &self.text_view else {
                    return Leaving::Nothing;
                };
                let scroll = view.read(cx).list_state().logical_scroll_top();
                if shown == Some(Shown::Markdown(scroll)) {
                    return Leaving::Nothing;
                }
                self.markdown_spot(cx)
                    .map_or(Leaving::Nothing, Leaving::Markdown)
            }
            (Mode::View, FileKind::Html) => match &self.webview {
                Some(webview) => Leaving::Page(page_spot::spot(webview.read(cx))),
                None => Leaving::Nothing,
            },
            // The page of an SVG stays as it is, with its place.
            (Mode::View, FileKind::Svg | FileKind::Picture | FileKind::Text) => Leaving::Nothing,
        }
    }

    /// Show the place noted on leaving the other mode, in the mode just entered.
    pub(super) fn arrive(&mut self, leaving: Leaving, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.spots.current();
        match leaving {
            Leaving::Nothing => {}
            Leaving::Source { spot, loads, stale } => match self.kind {
                FileKind::Markdown => self.show_in_markdown(spot, generation, window, cx),
                // The switch reloaded the page if it was stale and no longer is.
                FileKind::Html => {
                    let reloading = stale && !self.html_stale;
                    self.show_in_page(spot, reloading.then_some(loads), generation, cx)
                }
                FileKind::Svg | FileKind::Picture | FileKind::Text => {}
            },
            Leaving::Markdown(spot) => self.show_in_source(spot, generation, window, cx),
            Leaving::Page(asked) => {
                // The page answers later; meanwhile the user may already be at work.
                let before = self.editor_at(cx);
                self.spots.placing = Some(cx.spawn_in(window, async move |this, cx| {
                    let Ok(Some(page)) = asked.await else {
                        return;
                    };
                    let _ = this.update_in(cx, |this, window, cx| {
                        // A question is open (opening one cancels placing; this is the
                        // last guard): the keys are the question's.
                        if this.covered
                            || window.has_active_prompt()
                            || this.spots.current() != generation
                            || page.unmoved
                            || this.editor_at(cx) != before
                        {
                            return;
                        }
                        if let Some(spot) = this.source_spot_of_page(&page, cx) {
                            this.show_in_source(spot, generation, window, cx);
                        }
                    });
                }));
            }
        }
    }

    /// Stop placing on any key the user presses in this document's window, but the one
    /// that switched modes (it started the placing). Keys that key bindings handle, such
    /// as Ctrl+Home, reach no key listener, so the window's keystrokes are watched; a key
    /// for another tab costs that tab nothing, as an unselected tab places nothing.
    pub(super) fn watch_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let cancel = self.spots.canceller();
        let subscription = cx.observe_keystrokes(move |_, event, window, _| {
            let switched = event
                .action
                .as_deref()
                .is_some_and(|action| action.partial_eq(&ToggleMode));
            if window.window_handle() == handle && !switched {
                cancel();
            }
        });
        self.subscriptions.push(subscription);
    }

    fn editor_at(&self, cx: &App) -> Option<EditorAt> {
        let editor = self.editor.as_ref()?.read(cx);
        Some(EditorAt {
            cursor: editor.cursor(),
            scroll: editor.scroll_offset(),
        })
    }

    pub(super) fn page_loads(&self) -> usize {
        self.page_loads
            .as_ref()
            .map_or(0, |loads| loads.load(Ordering::SeqCst))
    }

    /// The cursor, if it shows; else the line at the top of the editor.
    fn source_spot(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Spot> {
        let editor = self.editor.clone()?;
        editor.update(cx, |editor, cx| {
            let bounds = editor.text_bounds()?;
            if bounds.size.height <= px(0.) {
                return None;
            }
            let at_top = editor.scroll_offset().y.abs() < px(1.);
            let frac_at = |top: Pixels| ((top - bounds.top()) / bounds.size.height).clamp(0., 1.);
            let cursor = editor.cursor();
            let at = editor.text().offset_to_offset_utf16(cursor);
            if let Some(caret) = editor.bounds_for_range(at..at, bounds, window, cx)
                && caret.top() >= bounds.top()
                && caret.bottom() <= bounds.bottom()
            {
                return Some(Spot {
                    offset: cursor,
                    frac: frac_at(caret.top()),
                    at_top,
                });
            }
            // A point past a short line's end may hit nothing: try further left too.
            let y = bounds.top() + editor.line_height().unwrap_or(px(16.)) / 2.;
            for x in [
                bounds.center().x,
                bounds.left() + px(80.),
                bounds.left() + px(40.),
            ] {
                if let Some(index) = editor.character_index_for_point(point(x, y), window, cx) {
                    return Some(Spot {
                        offset: editor.text().offset_utf16_to_offset(index),
                        frac: 0.,
                        at_top,
                    });
                }
            }
            None
        })
    }

    /// The text at the top of the rendered Markdown.
    fn markdown_spot(&self, cx: &App) -> Option<Spot> {
        let view = self.text_view.as_ref()?.read(cx);
        let viewport = view.list_state().viewport_bounds();
        if viewport.size.height <= px(0.) {
            return None;
        }
        // At the left edge: the start of a row, where the cursor is looked for.
        let corner = point(viewport.left() + px(1.), viewport.top() + px(8.));
        let hit = view.source_offset_for_point(corner)?;
        let top_of = |(offset, affinity): (usize, CaretAffinity)| {
            view.bounds_for_source_offset(offset, affinity)
                .map(|caret| caret.top())
        };
        // The hit may be the end of a block cut off above the window: take the first
        // line with text that starts inside it.
        let text = self.current_text(cx)?;
        let hit = (hit.offset(), hit.affinity());
        let place = std::iter::once(hit)
            .chain(
                line_starts_after(&text, hit.0)
                    .take(200)
                    .map(|start| (start, CaretAffinity::Downstream)),
            )
            .find(|&place| top_of(place).is_some_and(|top| top >= viewport.top()))
            .unwrap_or(hit);
        let frac = top_of(place).map_or(0., |top| {
            ((top - viewport.top()) / viewport.size.height).clamp(0., 1.)
        });
        Some(Spot {
            offset: place.0,
            frac,
            at_top: is_start(view.list_state().logical_scroll_top()),
        })
    }

    /// The source place of the page's: by its text, else as far down the source as the
    /// window was down the page.
    fn source_spot_of_page(&self, page: &PageSpot, cx: &App) -> Option<Spot> {
        let text = self.current_text(cx)?;
        let offset = page
            .anchor
            .as_ref()
            .and_then(|anchor| VisibleText::new(&text).source_of(anchor))
            .unwrap_or_else(|| {
                floor_char_boundary(&text, (text.len() as f64 * page.ratio) as usize)
            });
        Some(Spot {
            offset,
            frac: page.frac,
            at_top: false,
        })
    }

    fn show_in_markdown(
        &mut self,
        spot: Spot,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(_), Some(text)) = (self.text_view.clone(), self.current_text(cx)) else {
            return;
        };
        let offset = floor_char_boundary(&text, spot.offset);
        // The rendered character the place is shown by, and the side of it.
        let revealed: Cell<Option<(usize, CaretAffinity)>> = Cell::new(None);
        let step: Step = Rc::new(move |this, _, cx| {
            let Some(view) = this.text_view.clone() else {
                return true;
            };
            // Bring the place into the view first, so it gets painted and can be
            // measured; the new view may still be parsing the text, so try until it
            // has rendered it.
            let Some((place, affinity)) = revealed.get() else {
                view.update(cx, |view, cx| {
                    let rendered = view.rendered_text();
                    let shown = chars_near(&text, offset).find_map(|(char, affinity)| {
                        let range = rendered.range_for_source(char.clone())?;
                        Some(match affinity {
                            CaretAffinity::Downstream => (range.start, char.start, affinity),
                            CaretAffinity::Upstream => (range.end, char.end, affinity),
                        })
                    });
                    if let Some((at, place, affinity)) = shown
                        && view.reveal_range(at..at, cx).is_ok()
                    {
                        revealed.set(Some((place, affinity)));
                    }
                });
                return false;
            };
            let view = view.read(cx);
            let viewport = view.list_state().viewport_bounds();
            if viewport.size.height <= px(0.) {
                return false;
            }
            let Some(caret) = view.bounds_for_source_offset(place, affinity) else {
                return false;
            };
            // Revealing scrolls only to what is out of sight: still at the top, the view
            // shows the place there.
            let stays = spot.at_top && is_start(view.list_state().logical_scroll_top());
            let delta = caret.top() - (viewport.top() + viewport.size.height * spot.frac);
            if !stays && delta.abs() > px(1.) {
                view.list_state().scroll_by(delta);
            }
            this.spots.shown = Some(Shown::Markdown(view.list_state().logical_scroll_top()));
            true
        });
        self.each_frame(generation, 1, FRAMES, step, window, cx);
    }

    fn show_in_source(
        &mut self,
        spot: Spot,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        // Placed without taking the keyboard (`set_cursor_position` would): switching
        // gave the editor the keyboard already, and a page answering late must not take
        // it from a question opened meanwhile.
        let placed = editor.update(cx, |editor, cx| {
            let offset = spot.offset.min(editor.text().len());
            editor.set_selected_range(offset..offset, cx);
            editor.cursor()
        });
        // The editor lays out (and brings the cursor into sight) on the frames after it
        // shows again: until then its layout is the one from before.
        let step: Step = Rc::new(move |this, window, cx| {
            let Some(editor) = this.editor.clone() else {
                return true;
            };
            editor.update(cx, |editor, cx| {
                // The user moved the cursor (typing moves it too): theirs to place.
                if editor.cursor() != placed {
                    return true;
                }
                let Some(bounds) = editor.text_bounds() else {
                    return false;
                };
                let at = editor.text().offset_to_offset_utf16(editor.cursor());
                let Some(caret) = editor.bounds_for_range(at..at, bounds, window, cx) else {
                    return false;
                };
                let delta = caret.top() - (bounds.top() + bounds.size.height * spot.frac);
                if delta.abs() > px(1.) {
                    editor.scroll_by_y_f64(-f64::from(f32::from(delta)), cx);
                }
                true
            })
        });
        self.each_frame(generation, 2, FRAMES, step, window, cx);
    }

    /// Scroll the page to the source place, once it has reloaded if it is reloading
    /// (`reloading` holds the load count from before).
    fn show_in_page(
        &mut self,
        spot: Spot,
        reloading: Option<usize>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let (Some(webview), Some(text)) = (self.webview.clone(), self.current_text(cx)) else {
            return;
        };
        // What the user does in the page from now on is not seen here: the page gives way.
        let asked = page_spot::now();
        // The page shows the file as saved; unsaved text is not handed to it (its scripts
        // could read it), so an edited source is placed by how far down it is. Text being
        // composed is in the editor's value before it marks the document edited.
        let anchor = if self.dirty || self.is_composing(cx) {
            None
        } else {
            let offset = floor_char_boundary(&text, spot.offset);
            VisibleText::new(&text).anchor_at(offset, line_at(&text, offset))
        };
        let ratio = if text.is_empty() {
            0.
        } else {
            spot.offset as f64 / text.len() as f64
        };
        let loads = self.page_loads.clone();
        self.spots.placing = Some(cx.spawn(async move |this, cx| {
            if let (Some(before), Some(loads)) = (reloading, loads) {
                wait_for_load(&loads, before, cx).await;
            }
            let _ = this.update(cx, |this, cx| {
                if this.spots.current() == generation {
                    page_spot::scroll_to(
                        webview.read(cx),
                        anchor.as_ref(),
                        ratio,
                        spot.frac,
                        spot.at_top,
                        asked,
                    );
                }
            });
        }));
    }

    /// Run `step` on each frame, after skipping `skip`, until it is done, `tries` frames
    /// have passed, or the mode is switched again.
    fn each_frame(
        &mut self,
        generation: u64,
        skip: usize,
        tries: usize,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.on_next_frame(window, move |this, window, cx| {
            if this.spots.current() != generation {
                return;
            }
            if skip == 0 && step(this, window, cx) {
                return;
            }
            if tries > 0 {
                this.each_frame(
                    generation,
                    skip.saturating_sub(1),
                    tries - 1,
                    step,
                    window,
                    cx,
                );
            }
        });
        cx.notify();
    }
}

async fn wait_for_load(loads: &Arc<AtomicUsize>, before: usize, cx: &mut AsyncApp) {
    let started = std::time::Instant::now();
    while loads.load(Ordering::SeqCst) <= before && started.elapsed() < RELOAD_WAIT {
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
}

/// The characters a place may be shown by, the best first, and which side of each is the
/// place: the first that renders anything is taken (blank lines and markup render
/// nothing). Those on the line of `offset` come before all others: a cursor at a line's
/// end is on that line, not on the text after it.
fn chars_near(
    text: &str,
    offset: usize,
) -> impl Iterator<Item = (Range<usize>, CaretAffinity)> + '_ {
    let line = line_at(text, offset);
    let forward = |from: Range<usize>| {
        let start = from.start;
        text[from].char_indices().map(move |(at, c)| {
            let at = start + at;
            (at..at + c.len_utf8(), CaretAffinity::Downstream)
        })
    };
    let backward = |from: Range<usize>| {
        let start = from.start;
        text[from].char_indices().rev().map(move |(at, c)| {
            let at = start + at;
            (at..at + c.len_utf8(), CaretAffinity::Upstream)
        })
    };
    forward(offset..line.end)
        .take(4096)
        .chain(backward(line.start..offset).take(4096))
        .chain(forward(line.end..text.len()).take(4096))
        .chain(backward(0..line.start).take(4096))
}

/// The line `offset` is on, without its line break.
fn line_at(text: &str, offset: usize) -> Range<usize> {
    let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |at| offset + at);
    start..end
}

fn is_start(scroll: ListOffset) -> bool {
    scroll == ListOffset::default()
}

/// The start of each line after the one `offset` is on that holds more than whitespace.
fn line_starts_after(text: &str, offset: usize) -> impl Iterator<Item = usize> + '_ {
    let from = floor_char_boundary(text, offset);
    let first = text[from..].find('\n').map(|at| from + at + 1);
    std::iter::successors(first, move |&start| {
        text[start..].find('\n').map(|at| start + at + 1)
    })
    .take_while(move |&start| start < text.len())
    .filter(move |&start| {
        let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
        !text[start..end].trim().is_empty()
    })
}

fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would come with it.
    use super::{chars_near, line_at};
    use gpui_kit::component::text::CaretAffinity::{Downstream, Upstream};

    const TEXT: &str = "# 題\n\n本文";

    #[test]
    fn a_line_is_found_from_anywhere_on_it() {
        let end = TEXT.find('\n').unwrap();
        for offset in [0, 2, end] {
            assert_eq!(line_at(TEXT, offset), 0..end);
        }
        assert_eq!(line_at(TEXT, end + 1), end + 1..end + 1);
        assert_eq!(line_at(TEXT, TEXT.len()), end + 2..TEXT.len());
    }

    #[test]
    fn a_lines_end_is_shown_by_that_line() {
        let end = TEXT.find('\n').unwrap();
        assert_eq!(chars_near(TEXT, end).next(), Some((2..end, Upstream)));
        assert_eq!(chars_near(TEXT, 2).next(), Some((2..end, Downstream)));
    }

    #[test]
    fn an_empty_line_is_shown_by_what_follows() {
        let empty = TEXT.find('\n').unwrap() + 1;
        let first = chars_near(TEXT, empty).find(|(char, _)| !TEXT[char.clone()].trim().is_empty());
        assert_eq!(first, Some((empty + 1..empty + 4, Downstream)));
    }

    #[test]
    fn every_character_is_tried_once() {
        for (offset, _) in TEXT.char_indices() {
            let mut starts: Vec<_> = chars_near(TEXT, offset)
                .map(|(char, _)| char.start)
                .collect();
            starts.sort_unstable();
            let all: Vec<_> = TEXT.char_indices().map(|(at, _)| at).collect();
            assert_eq!(starts, all);
        }
    }
}
