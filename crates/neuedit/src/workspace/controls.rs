//! The controls at the right end of the tab bar: the selected tab's view or source, and
//! the theme. They share the tabs' line, as editors put a document's actions there.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ne_core::kind::Mode;
use ne_core::shortcut::{self, Shortcut};

use super::Workspace;
use crate::theme;

/// An icon button's tooltip: what it is, and its shortcut as the platform writes it.
fn tip(name: &str, shortcut: Shortcut) -> String {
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
    pub(super) fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = {
            use gpui_kit::component::ActiveTheme as _;
            cx.theme().mode.is_dark()
        };
        let switching = self
            .tabs
            .active_item()
            .map(|tab| tab.document.clone())
            .filter(|document| document.read(cx).switches_mode());
        h_flex()
            .h_full()
            .px_2()
            .gap_2()
            .items_center()
            .when_some(switching, |this, document| {
                let mode = document.read(cx).mode();
                this.child(
                    ButtonGroup::new("mode")
                        .small()
                        .outline()
                        .child(
                            Button::new("view")
                                .icon(segment_icon(IconName::BookOpen, mode == Mode::View))
                                .tooltip(tip("閲覧", Shortcut::ToggleMode))
                                .aria_selected(mode == Mode::View)
                                .selected(mode == Mode::View),
                        )
                        .child(
                            Button::new("source")
                                .icon(segment_icon(IconName::CodeXml, mode == Mode::Source))
                                .tooltip(tip("ソース", Shortcut::ToggleMode))
                                .aria_selected(mode == Mode::Source)
                                .selected(mode == Mode::Source),
                        )
                        .on_click(move |selected: &Vec<usize>, window, cx| {
                            let mode = if selected.contains(&1) {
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
                    .on_click(|_, window, cx| theme::toggle(window, cx)),
            )
    }
}
