//! Choosing files to open, in the system's own dialog.

use gpui_kit::*;

use super::Workspace;
use crate::actions::OpenFiles;
use crate::opener;

const NO_DIALOG: &str =
    "ファイルを選ぶ画面を開けませんでした。ターミナルから neuedit ファイル名 で開けます";

impl Workspace {
    /// Ask for files and open them in this window. Not while something is being closed or
    /// asked about, nor while the dialog is open already.
    pub(super) fn choose_files(
        &mut self,
        _: &OpenFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choosing || !self.accepts_files() || window.has_active_prompt() {
            return;
        }
        self.choosing = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("開く".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.choosing = false;
                match chosen {
                    Ok(Ok(Some(paths))) => opener::open_into(window.window_handle(), paths, cx),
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
