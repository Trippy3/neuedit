//! Asking by what macOS has for it.

use std::ptr::null_mut;
use std::sync::mpsc;
use std::time::Duration;

use block2::{DynBlock, RcBlock};
use ne_core::update::{Answer, Failure};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol, NSString,
    NSURL, NSURLRequest, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDelegate, NSURLSessionTask, NSURLSessionTaskDelegate,
};

use super::{PATIENCE, USER_AGENT};

/// macOS gives up by itself before.
const SURELY_OVER: Duration = Duration::from_secs(PATIENCE.as_secs() + 5);

define_class!(
    /// Goes nowhere it is led to.
    // SAFETY: `NSObject` asks nothing of what inherits from it, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "NeuEditStaysHere"]
    struct StaysHere;

    unsafe impl NSObjectProtocol for StaysHere {}

    unsafe impl NSURLSessionDelegate for StaysHere {}

    unsafe impl NSURLSessionTaskDelegate for StaysHere {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn led_on(
            &self,
            _: &NSURLSession,
            _: &NSURLSessionTask,
            _: &NSHTTPURLResponse,
            _: &NSURLRequest,
            go_to: &DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            // To nothing: the answer that leads on is the one that is told.
            go_to.call((null_mut(),));
        }
    }
);

impl StaysHere {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: That is how `NSObject` is made.
        unsafe { msg_send![super(this), init] }
    }
}

/// What `url` answers. Where it leads to is not asked. Waits for the answer, so not to be called
/// on the main thread.
pub fn ask(url: &str) -> Result<Answer, Failure> {
    autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(url)).ok_or(Failure::Unclear)?;
        let (tell, told) = mpsc::channel();
        let answered = RcBlock::new(
            move |_: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                // SAFETY: macOS gives a response or null, which stays until this returns.
                let response = unsafe { response.as_ref() }.filter(|_| error.is_null());
                let _ = tell.send(response.map(answer));
            },
        );
        let session = session();
        // SAFETY: The block may run on any thread: all it holds is a sender of plain data.
        let task =
            unsafe { session.dataTaskWithRequest_completionHandler(&request(&url), &answered) };
        task.resume();
        // It would be kept for good, and `StaysHere` with it.
        session.finishTasksAndInvalidate();
        match told.recv_timeout(SURELY_OVER) {
            Ok(Some(answer)) => answer,
            _ => Err(Failure::Unreachable),
        }
    })
}

fn request(url: &NSURL) -> Retained<NSMutableURLRequest> {
    let request = NSMutableURLRequest::requestWithURL(url);
    request.setHTTPMethod(&NSString::from_str("HEAD"));
    // Its own words would name the versions of Neu Edit and macOS, and the user's languages.
    for (name, value) in [("User-Agent", USER_AGENT), ("Accept-Language", "en")] {
        request.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(value)),
            &NSString::from_str(name),
        );
    }
    request
}

fn session() -> Retained<NSURLSession> {
    // Keeps no cookies and nothing else.
    let how = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    how.setTimeoutIntervalForResource(PATIENCE.as_secs_f64());
    let stays_here = StaysHere::new();
    let stays_here = ProtocolObject::from_ref(&*stays_here);
    // SAFETY: Without a queue, macOS makes one for the session. What it calls is kept by the
    // session, and has no state.
    unsafe {
        NSURLSession::sessionWithConfiguration_delegate_delegateQueue(&how, Some(stays_here), None)
    }
}

fn answer(response: &NSURLResponse) -> Result<Answer, Failure> {
    let response = response
        .downcast_ref::<NSHTTPURLResponse>()
        .ok_or(Failure::Unclear)?;
    let location = response.valueForHTTPHeaderField(&NSString::from_str("Location"));
    Ok(Answer {
        status: response.statusCode().try_into().unwrap_or_default(),
        location: location.map(|location| location.to_string()),
    })
}
