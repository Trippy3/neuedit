//! Opening files into windows, finding a file that is already open, and windows without one.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;
use ne_core::config::WindowMode;
use ne_core::told;

use super::{Workspace, window_title};
use crate::actions::OpenSettings;
use crate::document_view::{DiskStatus, FileName, file_name};
use crate::{front, input_order, timing};

const WINDOW_SIZE: Size<Pixels> = size(px(1100.), px(820.));

/// Ties the windows to the entry in the list of applications (`packaging/linux`).
const APP_ID: &str = "io.github.Trippy3.neuedit";

/// Every open window's workspace, to find a file that is already open somewhere.
#[derive(Default)]
struct Workspaces(Vec<(AnyWindowHandle, WeakEntity<Workspace>)>);

impl Global for Workspaces {}

pub(super) fn register(window: &Window, cx: &mut Context<Workspace>) {
    let workspace = cx.entity().downgrade();
    let open = &mut cx.default_global::<Workspaces>().0;
    // An app that stays without a window would gather closed ones.
    open.retain(|(_, workspace)| workspace.upgrade().is_some());
    open.push((window.window_handle(), workspace));
}

/// Open `paths`. A file that is already open is brought to the front instead. New files
/// become tabs of the window they were chosen in (`into`), of one without a file, or of the
/// most recently opened one, whichever can take them first. With `window = "windows"`, or
/// no such window, they open in windows of their own; one without a file takes one first.
///
/// Resolves once every file is in a tab: new windows have been created (so the next
/// request finds them), and each existing window used has gone through its next frame,
/// waiting at most a second, so input that arrived meanwhile has been handled (a close
/// button pressed just as these files came). Then the files are checked to still be open;
/// one whose window closed is opened again, in a new window. It is an error if one of them
/// cannot be read; its tab says why, and the others are open. (This follows GPUI handling
/// pending window events before a frame; it is not a guarantee about X11 event order.)
///
/// The files take their place among the user's input: keys typed before they came, which
/// may still be with the input method, are applied to the tab they were typed in before
/// another is selected (`input_order`). That takes about a second at most, if the input
/// method does not answer, well within what the sender waits (`instance::Patience`).
pub async fn open_paths(
    paths: Vec<PathBuf>,
    into: Option<AnyWindowHandle>,
    mode: WindowMode,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let named: Vec<_> = paths.iter().map(|path| FileName::of(path)).collect();
    let mut pending = paths;
    for _attempt in 0..2 {
        let placement = {
            let (paths, mut cx) = (pending.clone(), cx.clone());
            input_order::after_input(move || place(paths, into, mode, &mut cx)).await?
        };
        for paths in placement.new_windows {
            let opening = cx.update(|cx| open_window(paths, cx));
            opening.await?;
        }
        next_frames(placement.used, cx).await;
        pending = cx.update(|cx| {
            pending
                .into_iter()
                .filter(|path| !is_open(&FileName::of(path), cx))
                .collect()
        });
        if pending.is_empty() {
            let failures = cx.update(|cx| failures(&named, cx));
            anyhow::ensure!(failures.is_empty(), failures.join("\n"));
            return Ok(());
        }
    }
    anyhow::bail!(
        "{} 個のファイルを開いたウィンドウが、開いた直後に閉じられました",
        pending.len()
    )
}

/// What to tell about each of the files `named` whose tab could not read it.
fn failures(named: &[FileName], cx: &mut App) -> Vec<String> {
    let mut said = Vec::new();
    for name in named {
        let Some((_, workspace, index)) = tabs_named(name, cx).into_iter().next() else {
            continue;
        };
        let workspace = workspace.read(cx);
        let Some(document) = workspace
            .tabs
            .get(index)
            .and_then(|tab| Some(tab.document()?.read(cx)))
        else {
            continue;
        };
        if let Some(error) = document.failure() {
            // The error may have a name in it too: that of the file a link leads to.
            let path = document.path().unwrap_or(&name.opened_by).display();
            let line = told::line(&format!("開けませんでした：{path}（{error}）"));
            if !said.contains(&line) {
                said.push(line);
            }
        }
    }
    said
}

/// Where `place` put the files.
struct Placement {
    /// Existing windows that got a tab, or had one selected.
    used: HashSet<AnyWindowHandle>,
    /// The files of each window to create.
    new_windows: Vec<Vec<PathBuf>>,
}

/// Runs in the order of the input, and not in an `update`: `leave_composition` needs that.
fn place(
    paths: Vec<PathBuf>,
    into: Option<AnyWindowHandle>,
    mode: WindowMode,
    cx: &mut AsyncApp,
) -> Placement {
    let mut placement = Placement {
        used: HashSet::new(),
        new_windows: Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut fresh = Vec::new();
    for path in paths {
        let name = FileName::of(&path);
        if !seen.insert(name.identity.clone()) {
            continue;
        }
        match reveal(&name, cx) {
            Some(handle) => {
                placement.used.insert(handle);
            }
            None => fresh.push(path),
        }
    }
    if fresh.is_empty() {
        return placement;
    }
    for (handle, workspace) in cx.update(|cx| takers(into, cx)) {
        let (accepts, blank) = workspace.read_with(cx, |workspace, _| {
            (workspace.accepts_files(), workspace.without_file())
        });
        if !accepts || (mode == WindowMode::Windows && !blank) {
            continue;
        }
        input_order::leave_composition(handle, cx);
        let paths = match mode {
            WindowMode::Tabs => fresh.clone(),
            WindowMode::Windows => vec![fresh[0].clone()],
        };
        let taken = paths.len();
        let added = handle.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                for path in paths {
                    workspace.add(path, window, cx);
                }
            });
            front::raise(window, cx);
        });
        if added.is_ok() {
            placement.used.insert(handle);
            fresh.drain(..taken);
        }
        if fresh.is_empty() {
            return placement;
        }
    }
    placement.new_windows = match mode {
        WindowMode::Tabs => vec![fresh],
        WindowMode::Windows => fresh.into_iter().map(|path| vec![path]).collect(),
    };
    placement
}

/// The windows, in the order they are to be asked to take files: `into`, the ones without
/// a file, the others; the last opened first.
fn takers(
    into: Option<AnyWindowHandle>,
    cx: &mut App,
) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    let mut windows = workspaces(cx);
    windows.reverse();
    windows.sort_by_key(|(handle, workspace)| {
        (Some(*handle) != into, !workspace.read(cx).without_file())
    });
    windows
}

/// Open a window without a file, or bring the one there is to the front.
pub async fn open_blank(cx: &mut AsyncApp) -> anyhow::Result<()> {
    for (handle, workspace) in cx.update(|cx| takers(None, cx)) {
        let blank = workspace.read_with(cx, |workspace, _| workspace.blank);
        if blank
            && handle
                .update(cx, |_, window, cx| front::raise(window, cx))
                .is_ok()
        {
            return Ok(());
        }
    }
    let title = window_title(None, false, &DiskStatus::InSync);
    let opening = cx.update(|cx| {
        let bounds = Bounds::centered(None, WINDOW_SIZE, cx);
        open_window_with(bounds, title, cx, |workspace, window, cx| {
            workspace.blank = true;
            workspace.focus_handle.focus(window, cx);
        })
    });
    opening.await?;
    Ok(())
}

/// Open a window with an untitled document, to be saved in `folder`.
pub fn open_untitled(
    folder: Option<PathBuf>,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let bounds = Bounds::centered(None, WINDOW_SIZE, cx);
    let title = window_title(None, false, &DiskStatus::InSync);
    open_window_with(bounds, title, cx, move |workspace, window, cx| {
        workspace.add_untitled(folder, window, cx);
    })
}

/// Open the settings in a window without a file.
pub async fn open_with_settings(cx: &mut AsyncApp) -> anyhow::Result<()> {
    open_blank(cx).await?;
    let blank = cx.update(|cx| {
        let windows = takers(None, cx).into_iter();
        windows
            .filter(|(_, workspace)| workspace.read(cx).blank)
            .collect::<Vec<_>>()
    });
    if let Some((handle, workspace)) = blank.into_iter().next() {
        handle.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_settings(&OpenSettings, window, cx);
            });
        })?;
    }
    Ok(())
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

/// Whether the file `name` is open in a live window that is not closing. Also right when
/// asked from within a window, which cannot be updated again then.
fn is_open(name: &FileName, cx: &mut App) -> bool {
    let live = cx.windows();
    tabs_named(name, cx)
        .into_iter()
        .any(|(handle, _, _)| live.contains(&handle))
}

/// Whether another document than `own` is the file `name`, or leads to it by now, in a live
/// window that is not closing. Looks at every document, so not to be asked from within one.
pub fn is_open_beside(own: EntityId, name: &FileName, cx: &mut App) -> bool {
    let live = cx.windows();
    workspaces(cx)
        .into_iter()
        .filter(|(handle, workspace)| live.contains(handle) && workspace.read(cx).keeps_files())
        .any(|(_, workspace)| {
            workspace.read(cx).documents().any(|document| {
                let other = document.entity_id() != own;
                let document = document.read(cx);
                other
                    && (document.opened_as(name)
                        || document.is_file(name)
                        || document.leads_to(name))
            })
        })
}

/// The tabs that show the file `name`, in windows that are not closing, best first: the
/// tabs opened by the same path, then those of the same file. A link that came to lead to
/// a file open in another tab is then not taken for that tab. Each window gives at most
/// one tab of each kind.
fn tabs_named(name: &FileName, cx: &mut App) -> Vec<(AnyWindowHandle, Entity<Workspace>, usize)> {
    let workspaces: Vec<_> = workspaces(cx)
        .into_iter()
        .filter(|(_, workspace)| workspace.read(cx).keeps_files())
        .collect();
    let mut found = Vec::new();
    for same_path in [true, false] {
        for (handle, workspace) in &workspaces {
            let index = workspace.read(cx).tabs.position(|tab| {
                let Some(document) = tab.document() else {
                    return false;
                };
                let document = document.read(cx);
                if same_path {
                    document.opened_as(name)
                } else {
                    document.is_file(name)
                }
            });
            if let Some(index) = index {
                found.push((*handle, workspace.clone(), index));
            }
        }
    }
    found
}

/// Live workspaces, oldest first.
pub(super) fn workspaces(cx: &mut App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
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

/// Bring the file `name` to the front, if it is open in a window that is not going
/// away. In a window asking about unsaved edits before closing, only the window comes to
/// the front: selecting a tab there would disturb the questions.
fn reveal(name: &FileName, cx: &mut AsyncApp) -> Option<AnyWindowHandle> {
    for (handle, workspace, index) in cx.update(|cx| tabs_named(name, cx)) {
        let select = workspace.read_with(cx, |workspace, _| {
            workspace.accepts_files() && workspace.tabs.active() != Some(index)
        });
        let accepts = workspace.read_with(cx, |workspace, _| workspace.accepts_files());
        if select {
            input_order::leave_composition(handle, cx);
        }
        let revealed = handle.update(cx, |_, window, cx| {
            if select {
                workspace.update(cx, |workspace, cx| workspace.select(index, window, cx));
            }
            if accepts {
                workspace.update(cx, |workspace, cx| workspace.try_again(index, window, cx));
            }
            front::raise(window, cx);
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
    let bounds = Bounds::centered(None, WINDOW_SIZE, cx);
    let title = window_title(
        paths.first().map(|path| file_name(path)).as_deref(),
        false,
        &DiskStatus::InSync,
    );
    open_window_with(bounds, title, cx, move |workspace, window, cx| {
        for path in paths {
            workspace.add(path, window, cx);
        }
    })
}

/// Open a window at `bounds`, titled `title`, whose workspace `fill` gives its tabs.
pub(super) fn open_window_with(
    bounds: Bounds<Pixels>,
    title: String,
    cx: &mut App,
    fill: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        timing::mark("window_created");
        cx.new(|cx| {
            let mut workspace = Workspace::new(window, cx);
            fill(&mut workspace, window, cx);
            workspace
        })
    })
}
