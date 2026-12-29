//! Documents without a file: a tab to write in, which is saved where the user says.

use gpui_kit::*;
use ne_core::config::{NewFile as NewKind, WindowMode};
use ne_core::kind::FileKind;
use ne_core::untitled;

use super::{Workspace, open};
use crate::actions::NewFile;
use crate::document_view::{DocumentView, Untitled};
use crate::settings;

impl Workspace {
    /// Open an untitled document: in this window, unless each file is to have its own.
    pub(super) fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_files() || window.has_active_prompt() {
            return;
        }
        if settings::current(cx).window == WindowMode::Windows && !self.without_file() {
            let opening = open::open_untitled(self.folder_for_new(cx), cx);
            cx.spawn(async move |_, _| {
                if let Err(error) = opening.await {
                    eprintln!("cannot open a window for a new file: {error:#}");
                }
            })
            .detach();
            return;
        }
        self.add_untitled(self.folder_for_new(cx), window, cx);
    }

    /// The folder of the document in use, or of the one seen before the settings.
    fn folder_for_new(&self, cx: &App) -> Option<std::path::PathBuf> {
        let last = || {
            let index = self.position_of(self.last_document?)?;
            self.tabs.get(index)?.document()
        };
        let document = self.active_document().or_else(last)?;
        document.read(cx).folder()
    }

    pub(super) fn add_untitled(
        &mut self,
        folder: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = cx.entity_id();
        let mut taken: Vec<usize> = (self.documents())
            .filter_map(|document| document.read(cx).number())
            .collect();
        for (_, workspace) in open::workspaces(cx) {
            if workspace.entity_id() != own {
                let documents = workspace.read(cx).documents();
                taken.extend(documents.filter_map(|document| document.read(cx).number()));
            }
        }
        let untitled = Untitled {
            number: untitled::next_number(&taken),
            folder,
        };
        let kind = match settings::current(cx).new_file {
            NewKind::Markdown => FileKind::Markdown,
            NewKind::Text => FileKind::Text,
        };
        let document = cx.new(|cx| DocumentView::untitled(untitled, kind, window, cx));
        self.insert(document, window, cx);
    }
}
