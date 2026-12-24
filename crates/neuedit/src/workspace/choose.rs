//! Choosing files to open, or a folder to show, in the system's own dialog.

use std::path::PathBuf;

use gpui_kit::*;

use super::Workspace;
use crate::actions::OpenFiles;
use crate::opener;

const NO_DIALOG: &str =
    "ファイルを選ぶ画面を開けませんでした。ターミナルから neuedit ファイル名 で開けます";

impl Workspace {
    /// Ask for files and open them in this window.
    pub(super) fn choose_files(
        &mut self,
        _: &OpenFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose(false, window, cx, |_, paths, window, cx| {
            opener::open_into(window.window_handle(), paths, cx)
        });
    }

    /// Ask for files, or for a folder, and hand them to `chosen`. Not while something is
    /// being closed or asked about, nor while the dialog is open already.
    pub(super) fn choose(
        &mut self,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        chosen: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.choosing || !self.accepts_files() || window.has_active_prompt() {
            return;
        }
        self.choosing = true;
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: Some(if folder { "選ぶ" } else { "開く" }.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.choosing = false;
                match answer {
                    Ok(Ok(Some(paths))) => chosen(this, paths, window, cx),
                    // Cancelled.
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        eprintln!("cannot ask for files to open: {error:#}");
                        this.notify_user(NO_DIALOG, cx);
                    }
                    Err(_) => {
                        eprintln!("the dialog to choose files gave no answer");
                        this.notify_user(NO_DIALOG, cx);
                    }
                }
            });
        })
        .detach();
    }
}
