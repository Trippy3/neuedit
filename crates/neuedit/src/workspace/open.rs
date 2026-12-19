//! Opening files into windows, and finding a file that is already open.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::*;
use ne_core::config::WindowMode;
use ne_core::disk;

use super::{Workspace, window_title};
use crate::timing;

/// Every open window's workspace, to find a file that is already open somewhere.
#[derive(Default)]
struct Workspaces(Vec<(AnyWindowHandle, WeakEntity<Workspace>)>);

impl Global for Workspaces {}

pub(super) fn register(window: &Window, cx: &mut Context<Workspace>) {
    let workspace = cx.entity().downgrade();
    cx.default_global::<Workspaces>()
        .0
        .push((window.window_handle(), workspace));
}

/// Open `paths`. A file that is already open is brought to the front instead. New files
/// become tabs of the most recently opened window that can take them, or, with
/// `window = "windows"` or no such window, open in windows of their own.
///
/// Resolves once every file is in a tab: new windows have been created (so the next
/// request finds them), and each existing window used has gone through its next frame,
/// waiting at most a second, so input that arrived meanwhile has been handled (a close
/// button pressed just as these files came). Then the files are checked to still be open;
/// one whose window closed is opened again, in a new window. (This follows GPUI handling
/// pending window events before a frame; it is not a guarantee about X11 event order.)
pub async fn open_paths(
    paths: Vec<PathBuf>,
    mode: WindowMode,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut pending = paths;
    for _attempt in 0..2 {
        let placement = cx.update(|cx| place(pending.clone(), mode, cx));
        for paths in placement.new_windows {
            let opening = cx.update(|cx| open_window(paths, cx));
            opening.await?;
        }
        next_frames(placement.used, cx).await;
        pending = cx.update(|cx| {
            pending
                .into_iter()
                .filter(|path| !is_open(&disk::identity(path), cx))
                .collect()
        });
        if pending.is_empty() {
            return Ok(());
        }
    }
    anyhow::bail!(
        "{} 個のファイルを開いたウィンドウが、開いた直後に閉じられました",
        pending.len()
    )
}

/// Where `place` put the files.
struct Placement {
    /// Existing windows that got a tab, or had one selected.
    used: HashSet<AnyWindowHandle>,
    /// The files of each window to create.
    new_windows: Vec<Vec<PathBuf>>,
}

fn place(paths: Vec<PathBuf>, mode: WindowMode, cx: &mut App) -> Placement {
    let mut placement = Placement {
        used: HashSet::new(),
        new_windows: Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut fresh = Vec::new();
    for path in paths {
        let identity = disk::identity(&path);
        if !seen.insert(identity.clone()) {
            continue;
        }
        match reveal(&identity, cx) {
            Some(handle) => {
                placement.used.insert(handle);
            }
            None => fresh.push(path),
        }
    }
    if fresh.is_empty() {
        return placement;
    }
    if mode == WindowMode::Windows {
        placement.new_windows = fresh.into_iter().map(|path| vec![path]).collect();
        return placement;
    }
    for (handle, workspace) in workspaces(cx).into_iter().rev() {
        if !workspace.read(cx).accepts_files() {
            continue;
        }
        let paths = fresh.clone();
        let added = handle.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                for path in paths {
                    workspace.add(path, window, cx);
                }
            });
            window.activate_window();
        });
        if added.is_ok() {
            placement.used.insert(handle);
            return placement;
        }
    }
    placement.new_windows.push(fresh);
    placement
}

/// Wait until each window has gone through its next frame, or has gone, for at most a
/// second in all. The windows are asked first and waited for together.
async fn next_frames(handles: HashSet<AnyWindowHandle>, cx: &mut AsyncApp) {
    let mut frames = Vec::new();
    for handle in handles {
        let (drawn, frame) = futures::channel::oneshot::channel::<()>();
        let asked = handle.update(cx, |_, window, _| {
            window.on_next_frame(move |_, _| {
                let _ = drawn.send(());
            });
            window.refresh();
        });
        if asked.is_ok() {
            frames.push(frame);
        }
    }
    if frames.is_empty() {
        return;
    }
    // A window that closes drops its frame callbacks, which ends its wait too; the limit
    // covers a window that does not draw (minimized, for one).
    let limit = cx.background_executor().timer(Duration::from_secs(1));
    futures::future::select(futures::future::join_all(frames), Box::pin(limit)).await;
}

/// Whether `identity` is open in a live window that is not closing.
fn is_open(identity: &Path, cx: &mut App) -> bool {
    workspaces(cx).into_iter().any(|(handle, workspace)| {
        let workspace_ref = workspace.read(cx);
        workspace_ref.keeps_files()
            && workspace_ref
                .tabs
                .position(|tab| tab.document.read(cx).identity() == identity)
                .is_some()
            && handle.update(cx, |_, _, _| ()).is_ok()
    })
}

/// Live workspaces, oldest first.
fn workspaces(cx: &mut App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    let registry = cx.default_global::<Workspaces>();
    registry
        .0
        .retain(|(_, workspace)| workspace.upgrade().is_some());
    registry
        .0
        .iter()
        .filter_map(|(handle, workspace)| Some((*handle, workspace.upgrade()?)))
        .collect()
}

/// Bring the file `identity` to the front, if it is open in a window that is not going
/// away. In a window asking about unsaved edits before closing, only the window comes to
/// the front: selecting a tab there would disturb the questions.
fn reveal(identity: &Path, cx: &mut App) -> Option<AnyWindowHandle> {
    for (handle, workspace) in workspaces(cx) {
        let workspace_ref = workspace.read(cx);
        if !workspace_ref.keeps_files() {
            continue;
        }
        let Some(index) = workspace_ref
            .tabs
            .position(|tab| tab.document.read(cx).identity() == identity)
        else {
            continue;
        };
        let select = workspace_ref.accepts_files();
        let revealed = handle.update(cx, |_, window, cx| {
            if select {
                workspace.update(cx, |workspace, cx| workspace.select(index, window, cx));
            }
            window.activate_window();
        });
        if revealed.is_ok() {
            return Some(handle);
        }
    }
    None
}

fn open_window(
    paths: Vec<PathBuf>,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(820.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(window_title(paths.first().map(PathBuf::as_path), false).into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        timing::mark("window_created");
        cx.new(|cx| {
            let mut workspace = Workspace::new(window, cx);
            for path in paths {
                workspace.add(path, window, cx);
            }
            workspace
        })
    })
}
