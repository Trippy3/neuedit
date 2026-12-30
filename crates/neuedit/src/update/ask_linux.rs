//! Asking by libsoup, which WebKitGTK brings along.

use std::pin::pin;

use futures::future::{Either, select};
use ne_core::update::{Answer, Failure};
use soup::glib;
use soup::prelude::*;

use super::{PATIENCE, USER_AGENT};

/// What `url` answers. Where it leads to is not asked. Waits for the answer.
pub fn ask(url: &str) -> Result<Answer, Failure> {
    let context = glib::MainContext::new();
    let asked = context.with_thread_default(|| context.block_on(send(url)));
    asked.unwrap_or(Err(Failure::Unreachable))
}

async fn send(url: &str) -> Result<Answer, Failure> {
    let session = soup::Session::builder().user_agent(USER_AGENT).build();
    let message = soup::Message::new("HEAD", url).map_err(|_| Failure::Unclear)?;
    message.set_flags(soup::MessageFlags::NO_REDIRECT);
    let sent = pin!(session.send_future(&message, glib::Priority::DEFAULT));
    // Given up, it is cancelled.
    match select(sent, pin!(glib::timeout_future(PATIENCE))).await {
        Either::Left((Ok(_), _)) => {}
        _ => return Err(Failure::Unreachable),
    }
    let headers = message.response_headers();
    Ok(Answer {
        status: message.status_code().try_into().unwrap_or_default(),
        location: headers.and_then(|headers| headers.one("Location").map(String::from)),
    })
}
