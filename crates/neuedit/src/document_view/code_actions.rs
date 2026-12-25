//! The top right corner of a code block in rendered Markdown: its language, and a button
//! that copies the code.

use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;

/// The button copies the code as it is in the file, without the fence and its language, and
/// without the line breaks at its end: the last line of a command pasted into a terminal
/// waits for Enter. The button's id need not differ between blocks: each block has its own
/// scope.
pub(super) fn code_actions(block: &CodeBlock, cx: &App) -> impl IntoElement + use<> {
    let language = block.lang().filter(|language| !language.is_empty());
    let code = block.code();
    let code = SharedString::from(code.trim_end_matches(['\r', '\n']).to_owned());
    h_flex()
        .gap_1()
        .items_center()
        .font_family(cx.theme().font_family.clone())
        .children(language.map(|language| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(language)
        }))
        .child(
            Clipboard::new("copy-code")
                .value(code)
                .tooltip("コードをコピー")
                .accessibility_label("コードをコピー"),
        )
}
