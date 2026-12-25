//! One queue for opening files and for quitting, so they happen in order: the files a
//! later `neuedit` hands over, the ones given at start, the ones the user chose in a window,
//! and the last window closing.
//!
//! - Each request is done (tabs selected or added, new windows created) before the
//!   next starts, so two `neuedit` started together share a window instead of each making one.
//! - Whoever asked hears back only once the files are open (and stay open, see
//!   [`workspace::open_paths`]), or which of them could not be opened.
//! - When the last window closes, the app stops serving first; requests still waiting
//!   are answered "retry", and their senders serve in its place once it has gone.

use std::path::PathBuf;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_kit::*;
use ne_core::config::WindowMode;
use ne_core::instance::{Reply, Request, Stopper};
use ne_core::told;

use crate::{theme, workspace};

/// Takes the answer to a request.
pub type Done = Box<dyn FnOnce(Reply) + Send>;

pub enum Job {
    /// Without a path, a window without a file is asked for.
    Open {
        request: Request,
        /// The window the files were chosen in, which is to take them.
        into: Option<AnyWindowHandle>,
        /// None if nobody waits for the answer.
        done: Option<Done>,
    },
    WindowClosed,
}

pub fn queue() -> (UnboundedSender<Job>, UnboundedReceiver<Job>) {
    unbounded()
}

/// The queue's sending end, for the windows.
struct Jobs(UnboundedSender<Job>);

impl Global for Jobs {}

pub fn init(jobs: UnboundedSender<Job>, cx: &mut App) {
    cx.set_global(Jobs(jobs));
}

/// Open `paths`, chosen in the window `into`, there.
pub fn open_into(into: AnyWindowHandle, paths: Vec<PathBuf>, cx: &App) {
    if paths.is_empty() {
        return;
    }
    // An error means that the app is quitting.
    let _ = cx.global::<Jobs>().0.unbounded_send(Job::Open {
        request: Request { theme: None, paths },
        into: Some(into),
        done: None,
    });
}

/// Work through `jobs` until the app quits.
pub fn run(
    mut jobs: UnboundedReceiver<Job>,
    mode: WindowMode,
    stopper: Option<Stopper>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(job) = jobs.next().await {
            if let Job::Open {
                request,
                into,
                done,
            } = job
            {
                if let Some(choice) = request.theme {
                    cx.update(|cx| theme::set(choice, cx));
                }
                let opened = if request.paths.is_empty() {
                    workspace::open_blank(cx).await
                } else {
                    workspace::open_paths(request.paths, into, mode, cx).await
                };
                let reply = match opened {
                    Ok(()) => Reply::Opened,
                    Err(error) => {
                        eprintln!("{}", told::lines(&format!("{error:#}")));
                        Reply::Failed(format!("{error:#}"))
                    }
                };
                if let Some(done) = done {
                    done(reply);
                }
            }
            // After the last window closed, or a start that opened none.
            if cx.update(|cx| cx.windows().is_empty()) {
                quit(&mut jobs, stopper.as_ref(), cx);
                return;
            }
        }
    })
    .detach();
}

/// Stop serving first, so later senders retry and serve in this process's place; answer
/// the requests already waiting the same way; then quit.
fn quit(jobs: &mut UnboundedReceiver<Job>, stopper: Option<&Stopper>, cx: &mut AsyncApp) {
    if let Some(stopper) = stopper {
        stopper.stop();
    }
    jobs.close();
    while let Ok(job) = jobs.try_recv() {
        if let Job::Open {
            done: Some(done), ..
        } = job
        {
            done(Reply::Retry);
        }
    }
    cx.update(|cx| cx.quit());
}
