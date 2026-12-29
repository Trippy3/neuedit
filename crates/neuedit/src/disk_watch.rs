//! Watching open files, and the folders the folder pane shows, for changes other programs
//! make.
//!
//! One watcher serves the app. It watches the folders that hold open files, not the
//! files: programs often replace a file by renaming a new one over it, and a watch on
//! the file itself would go with the old file. A document is watched under each of its
//! paths: the one it was opened by and, for a symbolic link, the file it points to, so
//! replacing either is seen. Events are kept to the open files, left to settle
//! (`ne_core::outside::Quiet`), and then the document is pinged to check its file
//! (`document_view::outside`).
//!
//! A folder that is deleted or moved takes its watch with it. Such folders, and any
//! whose watch failed to start, are tried again every `RETRY` until they are back,
//! and their files are then checked (`ne_core::outside::Folders`).
//!
//! Opening files is not an event: the watch leaves out `OPEN` and close-without-write,
//! so a document reading its file does not set off another check.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::future::{self, Either};
use gpui_kit::*;
use ne_core::outside::{Folders, Quiet};
use ne_core::told;
use notify::event::{EventKind, ModifyKind};
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

/// No event for this long: the writer is done.
const SETTLE: Duration = Duration::from_millis(100);
/// A file written without pause is still checked this often.
const LONGEST: Duration = Duration::from_millis(1000);
/// How often to try watching a folder again that has no watch.
const RETRY: Duration = Duration::from_secs(1);

/// Tells a document to check its file.
pub type Ping = mpsc::UnboundedSender<()>;

/// Waits for a ping. Those that came meanwhile are answered by the same check. `false`:
/// none will come.
pub async fn next_ping(pings: &mut mpsc::UnboundedReceiver<()>) -> bool {
    let came = pings.next().await.is_some();
    while pings.try_recv().is_ok() {}
    came
}

/// One document's watch, to change or end it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WatchId(u64);

enum Message {
    Event(notify::Result<notify::Event>),
    /// A folder has no watch: try again soon.
    Retry,
}

struct Watched {
    paths: Vec<PathBuf>,
    /// Folders of which any change in them counts.
    folders: Vec<PathBuf>,
    ping: Ping,
}

impl Watched {
    fn concerns(&self, path: &Path) -> bool {
        self.paths.iter().any(|watched| watched == path)
            || path.parent().is_some_and(|folder| self.holds(folder))
    }

    fn holds(&self, folder: &Path) -> bool {
        self.folders.iter().any(|watched| watched == folder)
    }
}

/// The folders to watch for the files at `paths`.
fn parents(paths: &[PathBuf]) -> Vec<PathBuf> {
    let parents = paths.iter().filter_map(|path| path.parent());
    parents.map(Path::to_path_buf).collect()
}

struct DiskWatch {
    /// `None` if the platform watcher could not start: files are then checked only
    /// when saving, as before.
    watcher: Option<RecommendedWatcher>,
    folders: Folders,
    watched: HashMap<WatchId, Watched>,
    next_id: u64,
    messages: mpsc::UnboundedSender<Message>,
    _run: Task<()>,
}

impl Global for DiskWatch {}

/// Watch a document's `paths` (absolute) and ping `ping` when any of them changes.
pub fn watch(paths: Vec<PathBuf>, ping: Ping, cx: &mut App) -> WatchId {
    let watched = Watched {
        paths,
        folders: Vec::new(),
        ping,
    };
    add(watched, cx)
}

/// Ping `ping` when anything directly in one of `folders` (absolute) changes.
pub fn watch_folders(folders: Vec<PathBuf>, ping: Ping, cx: &mut App) -> WatchId {
    let watched = Watched {
        paths: Vec::new(),
        folders,
        ping,
    };
    add(watched, cx)
}

fn add(watched: Watched, cx: &mut App) -> WatchId {
    if !cx.has_global::<DiskWatch>() {
        let watch = start(cx);
        cx.set_global(watch);
    }
    let watch = cx.global_mut::<DiskWatch>();
    let id = WatchId(watch.next_id);
    watch.next_id += 1;
    watch.add_folders(&parents(&watched.paths));
    watch.add_folders(&watched.folders);
    watch.watched.insert(id, watched);
    id
}

/// Watch the document under `paths` from now on.
pub fn rewatch(id: WatchId, paths: Vec<PathBuf>, cx: &mut App) {
    if !cx.has_global::<DiskWatch>() {
        return;
    }
    let watch = cx.global_mut::<DiskWatch>();
    let Some(old) = watch.watched.get(&id).map(|watched| watched.paths.clone()) else {
        return;
    };
    watch.add_folders(&parents(&paths));
    watch.remove_folders(&parents(&old));
    if let Some(watched) = watch.watched.get_mut(&id) {
        watched.paths = paths;
    }
}

pub fn unwatch(id: WatchId, cx: &mut App) {
    if !cx.has_global::<DiskWatch>() {
        return;
    }
    let watch = cx.global_mut::<DiskWatch>();
    if let Some(watched) = watch.watched.remove(&id) {
        watch.remove_folders(&parents(&watched.paths));
        watch.remove_folders(&watched.folders);
    }
}

fn start(cx: &mut App) -> DiskWatch {
    let (messages, received) = mpsc::unbounded();
    let kinds = EventKindMask::CREATE
        | EventKindMask::REMOVE
        | EventKindMask::MODIFY_DATA
        | EventKindMask::MODIFY_NAME
        | EventKindMask::ACCESS_CLOSE;
    let events = messages.clone();
    let watcher = RecommendedWatcher::new(
        move |event| {
            let _ = events.unbounded_send(Message::Event(event));
        },
        Config::default().with_event_kinds(kinds),
    );
    let watcher = watcher
        .inspect_err(|error| eprintln!("cannot watch files for outside changes: {error}"))
        .ok();
    DiskWatch {
        watcher,
        folders: Folders::new(),
        watched: HashMap::new(),
        next_id: 0,
        messages,
        _run: cx.spawn(async move |cx| run(received, cx).await),
    }
}

impl DiskWatch {
    fn add_folders(&mut self, folders: &[PathBuf]) {
        for folder in folders {
            if self.folders.add(folder) && !self.try_watch(folder) {
                let _ = self.messages.unbounded_send(Message::Retry);
            }
        }
    }

    fn remove_folders(&mut self, folders: &[PathBuf]) {
        for folder in folders {
            if self.folders.remove(folder)
                && let Some(watcher) = &mut self.watcher
            {
                let _ = watcher.unwatch(folder);
            }
        }
    }

    /// Watch `folder`, recording whether it worked.
    fn try_watch(&mut self, folder: &Path) -> bool {
        let watching = self
            .watcher
            .as_mut()
            .is_some_and(|watcher| watcher.watch(folder, RecursiveMode::NonRecursive).is_ok());
        self.folders.set_watching(folder, watching);
        watching
    }

    /// Whether some folders have no watch but could get one.
    fn has_unwatched(&self) -> bool {
        self.watcher.is_some() && !self.folders.unwatched().is_empty()
    }

    /// Try again to watch the folders that have none. Returns the documents with a file
    /// in a folder now watched: the file may have changed meanwhile.
    fn retry(&mut self) -> Vec<WatchId> {
        if self.watcher.is_none() {
            return Vec::new();
        }
        let back: Vec<PathBuf> = self
            .folders
            .unwatched()
            .into_iter()
            .filter(|folder| self.try_watch(folder))
            .collect();
        back.iter()
            .flat_map(|folder| self.in_folder(folder))
            .collect()
    }

    fn in_folder(&self, folder: &Path) -> Vec<WatchId> {
        self.watched
            .iter()
            .filter(|(_, watched)| {
                watched.holds(folder)
                    || (watched.paths.iter()).any(|path| path.parent() == Some(folder))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// The documents an event may concern. A watched folder that was itself deleted or
    /// moved has lost its watch, which is dropped to be tried again.
    fn take(&mut self, event: &notify::Result<notify::Event>) -> Vec<WatchId> {
        let event = match event {
            Ok(event) if !event.need_rescan() => event,
            // Events were lost, or the watcher failed: check every file.
            Ok(_) | Err(_) => return self.watched.keys().copied().collect(),
        };
        let gone = matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        let mut concerned = Vec::new();
        for path in &event.paths {
            concerned.extend(
                self.watched
                    .iter()
                    .filter(|(_, watched)| watched.concerns(path))
                    .map(|(id, _)| *id),
            );
            if self.folders.contains(path) {
                if gone
                    && self.folders.lost(path)
                    && let Some(watcher) = &mut self.watcher
                {
                    // A deleted folder's watch is already gone; a moved one's follows
                    // the folder to where it went.
                    let _ = watcher.unwatch(path);
                }
                concerned.extend(self.in_folder(path));
            }
        }
        concerned
    }
}

async fn run(mut messages: mpsc::UnboundedReceiver<Message>, cx: &mut AsyncApp) {
    let mut quiet = Quiet::new(SETTLE, LONGEST);
    // When to try the folders without a watch again; `None` while all have one.
    let mut retry_at: Option<Instant> = None;
    loop {
        let message = match [quiet.next_due(), retry_at].into_iter().flatten().min() {
            None => match messages.next().await {
                Some(message) => Some(message),
                None => return,
            },
            Some(due) => {
                let wait = due.saturating_duration_since(Instant::now());
                let timer = pin!(cx.background_executor().timer(wait));
                match future::select(messages.next(), timer).await {
                    Either::Left((Some(message), _)) => Some(message),
                    Either::Left((None, _)) => return,
                    Either::Right(_) => None,
                }
            }
        };
        let now = Instant::now();
        let mut concerned = Vec::new();
        match message {
            Some(Message::Event(event)) => {
                if let Err(error) = &event {
                    eprintln!("file watcher: {}", told::line(&error.to_string()));
                }
                concerned = cx.update(|cx| cx.global_mut::<DiskWatch>().take(&event));
                // A folder lost just now may already be back (deleted and made again).
                retry_at = retry_at.or(Some(now));
            }
            Some(Message::Retry) => {
                retry_at.get_or_insert(now + RETRY);
            }
            None => {}
        }
        if retry_at.is_some_and(|at| at <= now) {
            let (back, unwatched) = cx.update(|cx| {
                let watch = cx.global_mut::<DiskWatch>();
                (watch.retry(), watch.has_unwatched())
            });
            concerned.extend(back);
            retry_at = unwatched.then(|| now + RETRY);
        }
        for id in concerned {
            quiet.note(id, now);
        }
        let due = quiet.take_due(Instant::now());
        if !due.is_empty() {
            cx.update(|cx| {
                let watched = &cx.global::<DiskWatch>().watched;
                for id in &due {
                    if let Some(watched) = watched.get(id) {
                        let _ = watched.ping.unbounded_send(());
                    }
                }
            });
        }
    }
}
