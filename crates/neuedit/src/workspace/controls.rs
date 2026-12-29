//! The controls at the ends of the tab bar, which share the tabs' line: at the left what
//! brings files into the window, at the right the selected tab's view or source, and the
//! theme.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::kind::Mode;
use ne_core::shortcut::{self, Shortcut};

use super::Workspace;
use crate::actions::{OpenFiles, ToggleFolders};
use crate::{settings, theme};

/// An icon button's tooltip: what it is, and its shortcut as the platform writes it.
pub fn tip(name: &str, shortcut: Shortcut) -> String {
    match shortcut::label(shortcut, cfg!(target_os = "macos")) {
        Some(keys) => format!("{name}（{keys}）"),
        None => name.into(),
    }
}

/// A segment's icon: the selected one in Solarized blue, so it shows in both themes
/// (Solarized Dark's selected background is close to the bar's).
fn segment_icon(name: IconName, selected: bool) -> Icon {
    let icon = Icon::new(name);
    if selected {
        icon.text_color(rgb(theme::BLUE))
    } else {
        icon
    }
}

impl Workspace {
    pub(super) fn leading_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.folders_shown();
        let folders = Button::new("folders")
            .small()
            .ghost()
            .icon(segment_icon(IconName::PanelLeft, shown))
            .disabled(self.shows_settings())
            .tooltip(tip(
                if shown {
                    "サイドバーを非表示"
                } else {
                    "サイドバーを表示"
                },
                Shortcut::ToggleFolders,
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_folders(&ToggleFolders, window, cx);
            }));
        h_flex()
            .h_full()
            .px_2()
            .gap_1()
            .items_center()
            .child(folders)
            .child(
                Button::new("open-files")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .tooltip(tip("ファイルを開く", Shortcut::OpenFiles))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_files(&OpenFiles, window, cx);
                    })),
            )
    }

    pub(super) fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = {
            use gpui_kit::component::ActiveTheme as _;
            cx.theme().mode.is_dark()
        };
        let switching = self
            .active_document()
            .cloned()
            .filter(|document| document.read(cx).switches_mode());
        h_flex()
            .h_full()
            .px_2()
            .gap_2()
            .items_center()
            .when_some(switching, |this, document| {
                let mode = document.read(cx).mode();
                let segment = |name, icon, selected| {
                    Tab::new()
                        .icon(segment_icon(icon, selected))
                        .aria_label(name)
                        .tooltip(move |window, cx| {
                            Tooltip::new(tip(name, Shortcut::ToggleMode)).build(window, cx)
                        })
                };
                this.child(
                    TabBar::new("mode")
                        .segmented()
                        .small()
                        .selected_index(usize::from(mode == Mode::Source))
                        .child(segment("閲覧", IconName::BookOpen, mode == Mode::View))
                        .child(segment("ソース", IconName::CodeXml, mode == Mode::Source))
                        .on_click(move |index, window, cx| {
                            let mode = if *index == 1 {
                                Mode::Source
                            } else {
                                Mode::View
                            };
                            document.update(cx, |document, cx| document.set_mode(mode, window, cx));
                        }),
                )
            })
            .child(
                Button::new("theme")
                    .small()
                    .ghost()
                    .icon(if dark { IconName::Moon } else { IconName::Sun })
                    .tooltip(tip("テーマを切り替える", Shortcut::ToggleTheme))
                    .on_click(|_, _, cx| settings::toggle_theme(cx)),
            )
            .map(|this| {
                #[cfg(not(target_os = "macos"))]
                let this = this.child(self.menu_button(cx));
                this
            })
    }
}
