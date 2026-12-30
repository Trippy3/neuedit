//! Asking GitHub whether there is a newer Neu Edit: when told to in the settings, and once a day
//! if that is switched on. It is told in the menu and in the settings, and nothing is installed.

#[cfg_attr(target_os = "macos", path = "ask_macos.rs")]
#[cfg_attr(not(target_os = "macos"), path = "ask_linux.rs")]
mod ask;
pub mod guide;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use futures::channel::oneshot;
use gpui_kit::*;
use ne_core::edition;
use ne_core::update::{self, Failure, Record, Version};

use crate::settings;

/// The version that is running.
pub const OWN: &str = env!("CARGO_PKG_VERSION");
/// GitHub is told no more than who asks: no version, no system, nothing about the user.
const USER_AGENT: &str = "neuedit";
/// Not while Neu Edit is still starting.
const FIRST_LOOK: Duration = Duration::from_secs(5);
/// How often to look whether it is time to ask.
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);
/// GitHub has this long to answer.
const PATIENCE: Duration = Duration::from_secs(20);

/// How the last question went, beside the version that is known ([`newer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Unasked,
    Asking,
    Answered,
    Failed(Failure),
}

struct Updates {
    record: Record,
    /// `None`: the system does not say where this goes.
    path: Option<PathBuf>,
    news: News,
    /// Held while the record is written: one after the other, or an older one could stay.
    turn: Rc<futures::lock::Mutex<()>>,
}

impl Global for Updates {}

/// After `settings::init`.
pub fn init(cx: &mut App) {
    guide::init(cx);
    let path = update::record_path();
    cx.set_global(Updates {
        record: path.as_deref().map(Record::load).unwrap_or_default(),
        path,
        news: News::Unasked,
        turn: Rc::default(),
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(FIRST_LOOK).await;
        loop {
            cx.update(ask_if_due);
            cx.background_executor().timer(LOOK_AGAIN).await;
        }
    })
    .detach();
}

/// The latest version that is known, if it is newer than this one.
pub fn newer(cx: &App) -> Option<Version> {
    cx.global::<Updates>().record.newer_than(OWN)
}

pub fn news(cx: &App) -> News {
    cx.global::<Updates>().news
}

/// Whether there is a newer version that the menu has not shown yet.
#[cfg(not(target_os = "macos"))]
pub fn is_unseen(cx: &App) -> bool {
    newer(cx).is_some_and(|newer| cx.global::<Updates>().record.seen != Some(newer))
}

/// The menu shows the newer version, which is not pointed out again.
#[cfg(not(target_os = "macos"))]
pub fn saw(cx: &mut App) {
    if !is_unseen(cx) {
        return;
    }
    let newer = newer(cx);
    cx.global_mut::<Updates>().record.seen = newer;
    changed(cx);
    cx.spawn(async move |cx| keep(cx).await).detach();
}

/// Whether the user has switched it on to ask without being told to. Never for the copy that is
/// being tried beside Neu Edit: it has no versions.
fn is_automatic(cx: &App) -> bool {
    settings::current(cx).update.check && !edition::is_trial()
}

/// Ask without being told to, if that is switched on and the last time was long ago.
pub fn ask_if_due(cx: &mut App) {
    if is_automatic(cx) && cx.global::<Updates>().record.is_due(now()) {
        ask(false, cx);
    }
}

/// What was told before says nothing about today.
pub fn forget(cx: &mut App) {
    let news = &mut cx.global_mut::<Updates>().news;
    if *news != News::Asking {
        *news = News::Unasked;
    }
}

/// Ask GitHub. Only if told to (`by_hand`) is a failure told.
pub fn ask(by_hand: bool, cx: &mut App) {
    let updates = cx.global_mut::<Updates>();
    if updates.news == News::Asking {
        return;
    }
    updates.news = News::Asking;
    // That it was tried counts, or it would be tried on and on without a connection.
    let before = updates.record.asked.replace(now());
    changed(cx);
    cx.spawn(async move |cx| {
        // If that cannot be kept, every start of Neu Edit would ask.
        let kept = keep(cx).await;
        // It can have been switched off meanwhile.
        if !by_hand && !(kept && cx.update(|cx| is_automatic(cx))) {
            cx.update(|cx| {
                let updates = cx.global_mut::<Updates>();
                updates.news = News::Unasked;
                updates.record.asked = before;
                changed(cx);
            });
            if kept {
                keep(cx).await;
            }
            return;
        }
        let answer = latest().await;
        cx.update(|cx| {
            let updates = cx.global_mut::<Updates>();
            updates.news = match answer {
                Ok(_) => News::Answered,
                Err(failure) if by_hand => News::Failed(failure),
                Err(_) => News::Unasked,
            };
            updates.record.latest = answer.ok().or(updates.record.latest);
            changed(cx);
        });
        if answer.is_ok() {
            keep(cx).await;
        }
    })
    .detach();
}

async fn latest() -> Result<Version, Failure> {
    // `NE_UPDATE_URL` is for tests, which must not ask GitHub.
    let for_tests = std::env::var_os("NE_UPDATE_URL");
    let url = update::place_to_ask(for_tests.as_deref()).ok_or(Failure::Unreachable)?;
    let (tell, told) = oneshot::channel();
    let asking = std::thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            let _ = tell.send(ask::ask(&url).and_then(|answer| answer.version()));
        });
    match asking {
        Ok(_) => told.await.unwrap_or(Err(Failure::Unreachable)),
        Err(_) => Err(Failure::Unreachable),
    }
}

/// Write the record as it is by then. Returns whether that went well.
async fn keep(cx: &mut AsyncApp) -> bool {
    let turn = cx.update(|cx| cx.global::<Updates>().turn.clone());
    let _turn = turn.lock().await;
    let (record, path) = cx.update(|cx| {
        let updates = cx.global::<Updates>();
        (updates.record, updates.path.clone())
    });
    let Some(path) = path else {
        return false;
    };
    let kept = cx
        .background_executor()
        .spawn(async move { record.save(&path) })
        .await;
    if let Err(error) = &kept {
        eprintln!("cannot keep when an update was looked for: {error}");
    }
    kept.is_ok()
}

fn changed(cx: &mut App) {
    #[cfg(target_os = "macos")]
    crate::macos::tell_newer(newer(cx));
    cx.refresh_windows();
}

/// In seconds since 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use ne_core::update::Answer;

    use super::ask;

    /// A server of this computer. Returns its address, and the lines it is asked with.
    fn server(status: u16, location: &str) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status} x\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let lines = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty());
                seen.lock().unwrap().extend(lines);
                let _ = stream.write_all(head.as_bytes());
            }
        });
        (url, asked)
    }

    /// What is asked is written for each system, so this is to run on both.
    #[test]
    fn the_first_answer_is_told_and_not_followed() {
        let (elsewhere, asked_elsewhere) = server(200, "");
        for status in [200, 302, 307, 404, 503] {
            let (url, asked) = server(status, &elsewhere);
            let answer = Answer {
                status,
                location: Some(elsewhere.clone()),
            };
            assert_eq!(ask::ask(&url), Ok(answer), "{status}");
            let asked = asked.lock().unwrap();
            assert_eq!(asked[0], "HEAD /latest HTTP/1.1");
            let heads = asked.iter().filter(|line| line.starts_with("HEAD"));
            assert_eq!(heads.count(), 1, "{asked:?}");
            let names = asked.iter().any(|line| line == "User-Agent: neuedit");
            assert!(names, "{asked:?}");
        }
        assert!(asked_elsewhere.lock().unwrap().is_empty());
    }
}
