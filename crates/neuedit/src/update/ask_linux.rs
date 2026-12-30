//! Asking by libsoup, which WebKitGTK brings along.

use std::pin::pin;

use futures::future::{Either, select};
use ne_core::update::Failure;
use soup::prelude::*;

use super::{PATIENCE, USER_AGENT};

/// The address that `url` leads on to, which is not asked itself. Waits for the answer.
pub fn where_it_leads(url: &str) -> Result<Option<String>, Failure> {
    let context = glib::MainContext::new();
    let asked = context.with_thread_default(|| context.block_on(ask(url)));
    asked.unwrap_or(Err(Failure::Unreachable))
}

async fn ask(url: &str) -> Result<Option<String>, Failure> {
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
    Ok(headers.and_then(|headers| headers.one("Location").map(String::from)))
}
