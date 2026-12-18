//! Opening files into windows, and finding a file that is already open.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
/// become tabs of the most recently opened window that is not closing, or, with
/// `window = "windows"` or no such window, open in windows of their own.
pub fn open_paths(paths: Vec<PathBuf>, mode: WindowMode, cx: &mut App) {
    let mut seen = HashSet::new();
    let mut fresh = Vec::new();
    for path in paths {
        let identity = disk::identity(&path);
        if seen.insert(identity.clone()) && !reveal(&identity, cx) {
            fresh.push(path);
        }
    }
    if fresh.is_empty() {
        return;
    }
    if mode == WindowMode::Windows {
        for path in fresh {
            open_window(vec![path], cx);
        }
        return;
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
            return;
        }
    }
    open_window(fresh, cx);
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

/// Select the tab showing `identity` and bring its window to the front, if it is open in
/// a window that is not closing.
fn reveal(identity: &Path, cx: &mut App) -> bool {
    for (handle, workspace) in workspaces(cx) {
        let workspace_ref = workspace.read(cx);
        if !workspace_ref.accepts_files() {
            continue;
        }
        let Some(index) = workspace_ref
            .tabs
            .position(|tab| tab.document.read(cx).identity() == identity)
        else {
            continue;
        };
        let revealed = handle.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.select(index, window, cx));
            window.activate_window();
        });
        if revealed.is_ok() {
            return true;
        }
    }
    false
}

fn open_window(paths: Vec<PathBuf>, cx: &mut App) {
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
    .detach_and_log_err(cx);
}
