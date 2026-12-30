//! One queue for opening files and for quitting, so they happen in order: the files a
//! later `neuedit` hands over, the ones given at start, the ones the user chose in a window,
//! and the last window closing.
//!
//! - Each request is done (tabs selected or added, new windows created) before the
//!   next starts, so two `neuedit` started together share a window instead of each making one.
//! - Whoever asked hears back only once the files are open (and stay open, see
//!   [`workspace::open_paths`]), or which of them could not be opened.
//! - Quitting asks about unsaved edits beside the queue, so files still come in meanwhile, and
//!   closes the windows in it, so none comes in between.
//! - When the last window closes, the app stops serving first; requests still waiting
//!   are answered "retry", and their senders serve in its place once it has gone. On macOS
//!   the app stays instead, as apps do there, until the user quits it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_kit::*;
use ne_core::instance::{Reply, Request, Stopper};
use ne_core::told;
use workspace::Dropped;

use crate::{front, settings, workspace};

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
    /// The settings, asked for while there may be no window.
    Settings,
    /// A new file, asked for while there may be no window.
    NewFile,
    WindowClosed,
    /// The user wants to quit.
    Quit,
    /// What came of asking about unsaved edits: the ones to drop, or `None` to stay.
    QuitAnswered(Option<Dropped>),
}

/// How long the windows may take to close once all of them are to.
const CLOSING: Duration = Duration::from_secs(5);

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
    send(&cx.global::<Jobs>().0, paths, Some(into));
}

/// Open `paths` where they fit best.
pub fn open(paths: Vec<PathBuf>, cx: &App) {
    send(&cx.global::<Jobs>().0, paths, None);
}

/// Open a window without a file.
pub fn open_window(cx: &App) {
    let _ = cx.global::<Jobs>().0.unbounded_send(Job::Open {
        request: Request {
            theme: None,
            paths: Vec::new(),
        },
        into: None,
        done: None,
    });
}

/// Open the settings in a window of their own, if there is none to have them. A window opens
/// them itself, or does not because it is asking something.
pub fn open_settings(cx: &App) {
    if cx.windows().is_empty() {
        let _ = cx.global::<Jobs>().0.unbounded_send(Job::Settings);
    }
}

/// Open a new file in a window of its own, if there is none to have it, as `open_settings` does.
pub fn new_file(cx: &App) {
    if cx.windows().is_empty() {
        let _ = cx.global::<Jobs>().0.unbounded_send(Job::NewFile);
    }
}

/// Ask for `paths` to be opened, in the window `into` if they were chosen there.
pub fn send(jobs: &UnboundedSender<Job>, paths: Vec<PathBuf>, into: Option<AnyWindowHandle>) {
    if paths.is_empty() {
        return;
    }
    // An error means that the app is quitting.
    let _ = jobs.unbounded_send(Job::Open {
        request: Request { theme: None, paths },
        into,
        done: None,
    });
}

/// Ask about all unsaved edits, then close every window and quit; or stay, as the user says.
pub fn quit(cx: &App) {
    let _ = cx.global::<Jobs>().0.unbounded_send(Job::Quit);
}

/// Ask about unsaved edits, but not again about those of `dropped`.
fn ask_to_quit(mut dropped: Dropped, cx: &AsyncApp) {
    cx.spawn(async move |cx| {
        let agreed = workspace::confirm_quit(&mut dropped, cx).await;
        let answer = Job::QuitAnswered(agreed.then_some(dropped));
        let _ = cx.update(|cx| cx.global::<Jobs>().0.unbounded_send(answer));
    })
    .detach();
}

/// Whether the app goes on without a window. Not in the foreground, where the caller waits
/// for the last window to close. `NE_STAYS` is for tests on Linux.
pub fn stays_open(foreground: bool) -> bool {
    !foreground && (cfg!(target_os = "macos") || std::env::var_os("NE_STAYS").is_some())
}

/// Work through `jobs` until the app quits. Once it had a window it `stays` without one.
pub fn run(mut jobs: UnboundedReceiver<Job>, stays: bool, stopper: Option<Stopper>, cx: &mut App) {
    if stays {
        cx.set_quit_mode(QuitMode::Explicit);
    }
    cx.spawn(async move |cx| {
        let mut had_window = false;
        // Whether the user is being asked; quitting again then changes nothing.
        let mut quitting = false;
        while let Some(job) = jobs.next().await {
            match job {
                Job::Open {
                    request,
                    into,
                    done,
                } => {
                    if let Some(choice) = request.theme {
                        cx.update(|cx| settings::show_for_now(choice, cx));
                    }
                    let from_outside = into.is_none();
                    let opened = if request.paths.is_empty() {
                        workspace::open_blank(cx).await
                    } else {
                        let mode = cx.update(|cx| settings::current(cx).window);
                        workspace::open_paths(request.paths, into, mode, cx).await
                    };
                    let reply = match opened {
                        Ok(()) => Reply::Opened,
                        Err(error) => {
                            eprintln!("{}", told::lines(&format!("{error:#}")));
                            Reply::Failed(format!("{error:#}"))
                        }
                    };
                    if from_outside {
                        cx.update(|cx| front::come_forward(cx));
                    }
                    if let Some(done) = done {
                        done(reply);
                    }
                }
                Job::Settings => {
                    if let Err(error) = workspace::open_with_settings(cx).await {
                        eprintln!("cannot open a window for the settings: {error:#}");
                    }
                }
                Job::NewFile => {
                    let opening = cx.update(|cx| workspace::open_untitled(None, cx));
                    if let Err(error) = opening.await {
                        eprintln!("cannot open a window for a new file: {error:#}");
                    }
                }
                Job::WindowClosed => {}
                Job::Quit if quitting => {}
                Job::Quit => {
                    quitting = true;
                    ask_to_quit(Dropped::default(), cx);
                }
                Job::QuitAnswered(None) => {
                    quitting = false;
                    #[cfg(target_os = "macos")]
                    cx.update(crate::macos::stay);
                }
                Job::QuitAnswered(Some(dropped)) => {
                    if cx.update(|cx| workspace::close_all(&dropped, cx)) {
                        windows_gone(cx).await;
                        leave(&mut jobs, stopper.as_ref(), cx);
                        return;
                    }
                    ask_to_quit(dropped, cx);
                }
            }
            // After the last window closed, or a start that opened none.
            let windowless = cx.update(|cx| cx.windows().is_empty());
            had_window |= !windowless;
            if windowless && !(stays && had_window) {
                leave(&mut jobs, stopper.as_ref(), cx);
                return;
            }
        }
    })
    .detach();
}

/// Wait until all windows have closed: a page's own window must go before its window does.
async fn windows_gone(cx: &mut AsyncApp) {
    let started = Instant::now();
    while cx.update(|cx| !cx.windows().is_empty()) && started.elapsed() < CLOSING {
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
}

/// Stop serving first, so later senders retry and serve in this process's place; answer
/// the requests already waiting the same way; then quit.
fn leave(jobs: &mut UnboundedReceiver<Job>, stopper: Option<&Stopper>, cx: &mut AsyncApp) {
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
    #[cfg(target_os = "macos")]
    cx.update(crate::macos::leave);
    #[cfg(not(target_os = "macos"))]
    cx.update(|cx| cx.quit());
}
