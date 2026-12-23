//! The status line under the selected tab (`DocumentView::status_line`), or a notice in
//! place of the path (`notice`).

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;

use super::Workspace;

impl Workspace {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let line = self
            .tabs
            .active_item()
            .map(|tab| tab.document.read(cx).status_line(cx));
        let (path, items) = match line {
            Some(line) => (line.path, line.items),
            None => (String::new(), Vec::new()),
        };
        h_flex()
            .flex_none()
            .h(px(26.))
            .px_3()
            .gap_4()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child({
                let line = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap();
                match &self.notice {
                    Some(notice) => line
                        .text_ellipsis()
                        .text_color(cx.theme().foreground)
                        .font_weight(FontWeight::BOLD)
                        .child(notice.message.clone()),
                    // The start and the file name stay; the middle gives way.
                    None => line.text_ellipsis_middle().child(path),
                }
            })
            .children(
                items
                    .into_iter()
                    .map(|item| div().flex_none().whitespace_nowrap().child(item)),
            )
    }
}
