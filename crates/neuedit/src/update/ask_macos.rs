//! Asking by what macOS has for it.

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use ne_core::update::Failure;
use objc2::rc::autoreleasepool;
use objc2_foundation::{
    NSData, NSError, NSMutableURLRequest, NSString, NSURL, NSURLResponse, NSURLSession,
    NSURLSessionConfiguration,
};

use super::{PATIENCE, USER_AGENT};

/// macOS gives up by itself before.
const SURELY_OVER: Duration = Duration::from_secs(PATIENCE.as_secs() + 5);

/// The address that `url` leads on to. macOS goes there, and tells where that was. Waits for the
/// answer, so not to be called on the main thread.
pub fn where_it_leads(url: &str) -> Result<Option<String>, Failure> {
    autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(url)).ok_or(Failure::Unclear)?;
        let request = NSMutableURLRequest::requestWithURL(&url);
        request.setHTTPMethod(&NSString::from_str("HEAD"));
        // Its own words would name the versions of Neu Edit and macOS, and the user's languages.
        for (name, value) in [("User-Agent", USER_AGENT), ("Accept-Language", "en")] {
            request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(value)),
                &NSString::from_str(name),
            );
        }
        // Keeps no cookies and nothing else.
        let how = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        how.setTimeoutIntervalForResource(PATIENCE.as_secs_f64());
        let session = NSURLSession::sessionWithConfiguration(&how);
        let (tell, told) = mpsc::channel();
        let answered = RcBlock::new(
            move |_: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                // SAFETY: macOS gives a response or null, which stays until this returns.
                let response = unsafe { response.as_ref() }.filter(|_| error.is_null());
                let _ = tell.send(response.map(|response| {
                    let page = response.URL().and_then(|url| url.absoluteString());
                    page.map(|page| page.to_string())
                }));
            },
        );
        // SAFETY: The block may run on any thread: all it holds is a sender of text.
        let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &answered) };
        task.resume();
        // It would be kept for good.
        session.finishTasksAndInvalidate();
        match told.recv_timeout(SURELY_OVER) {
            Ok(Some(page)) => Ok(page),
            _ => Err(Failure::Unreachable),
        }
    })
}
