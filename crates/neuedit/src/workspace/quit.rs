//! Quitting: all windows close, or none does.
//!
//! The unsaved edits of every window are asked about first, one window after the other. An
//! answer that keeps a window keeps them all, with every edit still there, also those the
//! user had agreed to drop. While one window asks, the others can be used and files still
//! come in, so before anything closes it is looked at again: what was edited since its
//! answer is asked about once more.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::*;

use super::Workspace;
use super::close::CloseState;
use super::open::workspaces;
use crate::document_view::{Closing, DocumentView};
use crate::{front, input_order};

/// How long to wait for a tab on its way to another window, or a window about to go.
const SETTLING: Duration = Duration::from_secs(3);

/// The documents whose unsaved edits the user agreed to drop, and how often each had been
/// edited then (`DocumentView::edits`).
#[derive(Default)]
pub struct Dropped(HashMap<EntityId, u64>);

impl Dropped {
    /// What `closing` says is to be lost of `document`. `None` if it is to stay.
    pub(super) fn by(document: EntityId, closing: Closing) -> Option<Self> {
        match closing {
            Closing::Stays => None,
            Closing::Saved => Some(Self::default()),
            Closing::Dropped(edits) => Some(Self([(document, edits)].into())),
        }
    }

    pub(super) fn and(self, more: Self) -> Self {
        Self(self.0.into_iter().chain(more.0).collect())
    }

    fn has(&self, document: &Entity<DocumentView>, cx: &App) -> bool {
        self.0.get(&document.entity_id()) == Some(&document.read(cx).edits())
    }
}

/// What is in the way of quitting.
enum Next {
    Nothing,
    /// Something is under way that ends by itself.
    Settling,
    /// A window with unsaved edits already asks something, which is to be answered first.
    Asking(AnyWindowHandle),
    Ask(AnyWindowHandle, Entity<Workspace>),
}

/// Ask about all unsaved edits. Returns whether every window may close.
pub async fn confirm_quit(dropped: &mut Dropped, cx: &mut AsyncApp) -> bool {
    let mut settling_since = None;
    loop {
        // What was typed before is in its document, and a composition is not lost.
        let windows = cx.update(workspaces);
        let typed = {
            let mut cx = cx.clone();
            input_order::after_input(move || {
                for (handle, _) in windows {
                    input_order::leave_composition(handle, &mut cx);
                }
            })
        };
        if typed.await.is_err() {
            return false;
        }
        match cx.update(|cx| next(dropped, cx)) {
            Next::Nothing => return true,
            Next::Settling => {
                let since = *settling_since.get_or_insert_with(Instant::now);
                if since.elapsed() > SETTLING {
                    return false;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
            Next::Asking(handle) => {
                let _ = handle.update(cx, |_, window, cx| front::raise(window, cx));
                return false;
            }
            Next::Ask(handle, workspace) => {
                let asked = handle.update(cx, |_, window, cx| {
                    front::raise(window, cx);
                    workspace.update(cx, |workspace, cx| {
                        let documents = workspace.unsettled(dropped, cx);
                        workspace.ask_to_quit(documents, window, cx)
                    })
                });
                let Ok(asked) = asked else {
                    continue; // The window has gone.
                };
                let Some(agreed) = asked.await else {
                    return false;
                };
                *dropped = std::mem::take(dropped).and(agreed);
            }
        }
    }
}

/// Close every window, if nothing came up since `confirm_quit`.
pub fn close_all(dropped: &Dropped, cx: &mut App) -> bool {
    if !matches!(next(dropped, cx), Next::Nothing) {
        return false;
    }
    for (handle, workspace) in workspaces(cx) {
        let _ = handle.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.close_window(window, cx))
        });
    }
    true
}

fn next(dropped: &Dropped, cx: &mut App) -> Next {
    let mut windows = workspaces(cx);
    // The one in use first, then the last opened.
    let active = cx.active_window();
    windows.reverse();
    windows.sort_by_key(|(handle, _)| Some(*handle) != active);
    let mut next = Next::Nothing;
    for (handle, workspace) in windows {
        let unsaved = !workspace.read(cx).unsettled(dropped, cx).is_empty();
        let workspace_state = workspace.read(cx).close_state;
        if matches!(workspace_state, CloseState::Releasing | CloseState::Moving) {
            return Next::Settling;
        }
        // It was ended just now. If it has not, its text would be lost.
        if workspace.read(cx).is_composing(cx) {
            return Next::Settling;
        }
        if !unsaved {
            continue;
        }
        let free = workspace.read(cx).accepts_files()
            && !handle
                .update(cx, |_, window, _| window.has_active_prompt())
                .unwrap_or(false);
        if !free {
            return Next::Asking(handle);
        }
        if matches!(next, Next::Nothing) {
            next = Next::Ask(handle, workspace);
        }
    }
    next
}

impl Workspace {
    /// The documents with unsaved edits that the user has not agreed to drop.
    pub(super) fn unsettled(&self, dropped: &Dropped, cx: &App) -> Vec<Entity<DocumentView>> {
        self.documents()
            .filter(|document| document.read(cx).is_dirty() && !dropped.has(document, cx))
            .cloned()
            .collect()
    }

    /// Ask about `documents`; the window stays. `None` if one of them is to stay open.
    fn ask_to_quit(
        &mut self,
        documents: Vec<Entity<DocumentView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Dropped>> {
        self.close_state = CloseState::Confirming;
        let answer = self.ask_about(documents, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let agreed = answer.await;
            this.update(cx, |this, cx| {
                this.close_state = CloseState::Idle;
                cx.notify();
            })
            .ok()?;
            agreed
        })
    }
}
