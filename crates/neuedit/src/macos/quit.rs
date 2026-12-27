//! Ending the app when macOS says so: from the Dock, or when the user logs out.
//!
//! GPUI's delegate has no `applicationShouldTerminate:`, so macOS would end the app with its
//! unsaved edits. It is added here, before the app runs. The answer is "later" until the
//! user has been asked, the same way as for ⌘Q.

use std::cell::{Cell, RefCell};

use futures::channel::mpsc::UnboundedSender;
use gpui_kit::*;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};

use crate::opener::Job;

/// The class of GPUI's delegate.
const DELEGATE: &std::ffi::CStr = c"GPUIApplicationDelegate";

// macOS only asks on the main thread, where all of this runs.
thread_local! {
    static JOBS: RefCell<Option<UnboundedSender<Job>>> = const { RefCell::new(None) };
    /// Whether the app may end, all questions being answered.
    static LEAVING: Cell<bool> = const { Cell::new(false) };
    /// Whether macOS waits for an answer.
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// From now on, let `jobs` decide whether the app ends. Returns whether that worked: not if
/// GPUI names its delegate differently, or answers macOS itself. The app must not run then.
pub fn init(jobs: UnboundedSender<Job>) -> bool {
    // For the tests (`tools/app_check.py`).
    if std::env::var_os("NE_TEST_FAIL_QUIT").is_some() {
        return false;
    }
    JOBS.set(Some(jobs));
    let Some(class) = AnyClass::get(DELEGATE) else {
        return false;
    };
    // SAFETY: The function has the arguments and the result that the types name: an unsigned
    // integer (`NSApplicationTerminateReply`), of an object, a selector and an object.
    unsafe {
        let implementation: Imp = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> NSApplicationTerminateReply,
            Imp,
        >(should_terminate);
        class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            implementation,
            c"Q@:@".as_ptr(),
        )
        .as_bool()
    }
}

extern "C-unwind" fn should_terminate(
    _: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
) -> NSApplicationTerminateReply {
    if LEAVING.get() {
        return NSApplicationTerminateReply::TerminateNow;
    }
    // Nobody left to ask means that the app is about to end anyway.
    let sent = JOBS.with_borrow(|jobs| {
        jobs.as_ref()
            .is_some_and(|jobs| jobs.unbounded_send(Job::Quit).is_ok())
    });
    if !sent {
        return NSApplicationTerminateReply::TerminateNow;
    }
    ASKED.set(true);
    NSApplicationTerminateReply::TerminateLater
}

/// End the app: every window has closed.
pub fn leave(cx: &mut App) {
    LEAVING.set(true);
    if ASKED.take() {
        answer(true, cx);
    } else {
        cx.quit();
    }
}

/// The app goes on: the user kept something.
pub fn stay(cx: &mut App) {
    if ASKED.take() {
        answer(false, cx);
    }
}

fn answer(ends: bool, cx: &mut App) {
    // Not now: AppKit calls GPUI back at once, which is in the middle of something.
    cx.spawn(async move |_| {
        if let Some(main) = MainThreadMarker::new() {
            NSApplication::sharedApplication(main).replyToApplicationShouldTerminate(ends);
        }
    })
    .detach();
}
