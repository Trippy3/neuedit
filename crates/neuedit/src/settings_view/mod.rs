//! The settings, in a tab. There is nothing to confirm: what is chosen counts at once.

mod parts;
mod room;
mod theme_picture;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use ne_core::config::{Config, NewFile, ThemeChoice, ThemeSetting, WindowMode};
use ne_core::disk;
use ne_core::settings_file::{Change, NotChanged};
use ne_core::update::Version;

use crate::actions::ShowUpdate;
use crate::disk_watch::{self, WatchId};
use crate::look::{KeyboardPlace, Look};
use crate::update::{self, News};
use crate::{opener, settings};
use room::Room;

/// What can be pressed, in the order of the Tab key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    OpenFile,
    Theme(ThemeSetting),
    Smaller,
    Larger,
    Window(WindowMode),
    NewFile(NewFile),
    Automatic,
    /// Only beside a newer version that is known: there may be another by now.
    CheckAgain,
    /// Tells how to get that version, if there is one.
    CheckNow,
}

/// Each with the row it is in, to scroll there.
const CONTROLS: [(Control, usize); 13] = [
    (Control::OpenFile, 0),
    (Control::Theme(ThemeSetting::System), 1),
    (Control::Theme(ThemeSetting::Light), 1),
    (Control::Theme(ThemeSetting::Dark), 1),
    (Control::Smaller, 2),
    (Control::Larger, 2),
    (Control::Window(WindowMode::Tabs), 4),
    (Control::Window(WindowMode::Windows), 4),
    (Control::NewFile(NewFile::Markdown), 5),
    (Control::NewFile(NewFile::Text), 5),
    (Control::Automatic, 6),
    (Control::CheckAgain, 7),
    (Control::CheckNow, 7),
];

pub struct SettingsView {
    /// The keyboard's place before a control has it. The Tab key goes on from it to the first.
    focus_handle: FocusHandle,
    handles: [FocusHandle; CONTROLS.len()],
    keyboard: KeyboardPlace,
    scroll: ScrollHandle,
    /// What was told of a new version when this was last drawn.
    told: (News, Option<Version>),
}

/// What a frame is drawn with.
struct Frame {
    look: Look,
    room: Room,
    config: Config,
    /// The settings cannot be changed.
    problem: Option<NotChanged>,
}

impl SettingsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let handles = CONTROLS.map(|_| cx.focus_handle().tab_index(0).tab_stop(true));
        Self::watch(cx);
        update::forget(cx);
        Self {
            focus_handle: cx.focus_handle().tab_index(0).tab_stop(false),
            handles,
            keyboard: KeyboardPlace::default(),
            scroll: ScrollHandle::new(),
            told: (update::news(cx), update::newer(cx)),
        }
    }

    /// Follow what is written into the settings file by hand, as long as this is open.
    fn watch(cx: &mut Context<Self>) {
        let Some(path) = settings::path(cx) else {
            return;
        };
        let (ping, mut pings) = futures::channel::mpsc::unbounded();
        let paths = [Some(path.clone()), disk::leads_to(&path)];
        let id: WatchId = disk_watch::watch(paths.into_iter().flatten().collect(), ping, cx);
        cx.on_release(move |_, cx| disk_watch::unwatch(id, cx))
            .detach();
        cx.spawn(async move |this, cx| {
            while disk_watch::next_ping(&mut pings).await {
                if this.update(cx, |_, cx| settings::read(false, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The tab is shown again.
    pub fn shown(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        settings::read(true, cx);
    }

    /// Have the control the keyboard is on in sight.
    fn reveal_control(&self, window: &Window) {
        let mut controls = CONTROLS.iter().zip(&self.handles);
        if let Some((&(_, row), _)) = controls.find(|(_, handle)| handle.is_focused(window)) {
            match CONTROLS.last() {
                // With the room below it.
                Some(&(_, last)) if row == last => self.scroll.scroll_to_bottom(),
                _ => self.scroll.scroll_to_item(row),
            }
        }
    }

    fn handle(&self, control: Control) -> &FocusHandle {
        let index = CONTROLS.iter().position(|(of, _)| *of == control);
        index.map_or(&self.focus_handle, |index| &self.handles[index])
    }

    fn press(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        let config = settings::current(cx);
        let stepped = |by| config.font_size.stepped(by).map(Change::FontSize);
        let change = match control {
            Control::Theme(theme) => Some(Change::Theme(theme)),
            Control::Smaller => stepped(-1),
            Control::Larger => stepped(1),
            Control::Window(window) => Some(Change::Window(window)),
            Control::NewFile(kind) => Some(Change::NewFile(kind)),
            Control::Automatic => Some(Change::CheckForUpdates(!config.update.check)),
            Control::CheckNow => {
                match update::newer(cx) {
                    Some(_) => window.dispatch_action(Box::new(ShowUpdate), cx),
                    None => update::ask(true, cx),
                }
                None
            }
            Control::CheckAgain => {
                update::ask(true, cx);
                None
            }
            Control::OpenFile => {
                if let Some(path) = settings::path(cx) {
                    opener::open_into(window.window_handle(), vec![path], cx);
                }
                None
            }
        };
        if let Some(change) = change {
            settings::change(change, cx);
            // If that was switched on just now.
            if control == Control::Automatic {
                update::ask_if_due(cx);
            }
        }
    }

    fn heading(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        // GPUI has no setting for the room between letters.
        let title = h_flex()
            .id("settings-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label("設定")
            .gap(px(0.72))
            .h(px(33.6))
            .text_size(px(24.))
            .line_height(relative(1.4))
            .font_weight(FontWeight::BOLD)
            .text_color(frame.look.heading)
            .children(["設", "定"]);
        let told = frame.problem.as_ref().map(|problem| match problem {
            NotChanged::Unwritable(reason) => format!("設定を保存できません　{reason}"),
            NotChanged::Unreadable(mistake) => match mistake.line {
                Some(line) => {
                    format!("config.toml を読み込めません　{line}行目に誤りがあります")
                }
                None => {
                    let reason = mistake.reason.lines().next().unwrap_or_default();
                    format!("config.toml を読み込めません　{reason}")
                }
            },
        });
        div()
            .child(title)
            .children(told.map(|told| self.banner(told, frame, window, cx)))
    }

    fn themes(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        let cards = [
            ThemeSetting::System,
            ThemeSetting::Light,
            ThemeSetting::Dark,
        ];
        let for_now = settings::theme_for_now(cx).map(|theme| match theme {
            ThemeChoice::Dark => "今だけダークで表示しています",
            ThemeChoice::Light => "今だけライトで表示しています",
        });
        div()
            .mt(frame.room.around_line().0)
            .child(parts::label("テーマ", frame))
            .child(
                h_flex()
                    .mt(px(12.))
                    .gap(frame.room.gap)
                    .items_start()
                    .children(cards.map(|theme| self.theme_card(theme, frame, window, cx))),
            )
            .children(for_now.map(|told| parts::note(told, frame)))
    }

    fn text_size(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        parts::row(frame)
            .mt(px(17.))
            .child(
                div()
                    .child(parts::label("文字サイズ", frame))
                    .child(parts::note("Markdown とソースに適用", frame)),
            )
            .child(self.stepper(frame, window, cx))
    }

    fn sample(&self, frame: &Frame, cx: &App) -> Div {
        let size = frame.config.font_size.pixels();
        let of_text = if frame.room.narrow { 0.88 } else { 0.91 };
        let side = if frame.room.narrow { px(10.) } else { px(18.) };
        let sample = div()
            .flex()
            .mt(px(12.))
            .px(side)
            .rounded(px(6.))
            .bg(frame.look.panel)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(size.into()))
            .child(div().min_w_0().child("設定ファイルの例"))
            .child(
                div()
                    .flex_none()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(f32::from(size) * of_text))
                    .text_color(frame.look.accent)
                    .child(format!("font_size = {size}")),
            );
        if frame.room.tiny {
            sample.flex_col().justify_center().min_h(px(84.))
        } else {
            let gap = if frame.room.narrow { px(8.) } else { px(14.) };
            sample.items_center().gap(gap).min_h(px(54.))
        }
    }

    fn opening(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        let picked = Control::Window(frame.config.window);
        parts::below_line(frame).child(
            parts::choice_row(frame)
                .child(parts::label("ファイルの開き方", frame))
                .child(self.segments(
                    [
                        (Control::Window(WindowMode::Tabs), "タブ"),
                        (Control::Window(WindowMode::Windows), "別ウィンドウ"),
                    ],
                    picked,
                    frame,
                    window,
                    cx,
                )),
        )
    }

    fn new_files(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        let picked = Control::NewFile(frame.config.new_file);
        parts::choice_row(frame)
            .mt(px(17.))
            .child(parts::label("新規ファイルの形式", frame))
            .child(self.segments(
                [
                    (Control::NewFile(NewFile::Markdown), "Markdown"),
                    (Control::NewFile(NewFile::Text), "テキスト"),
                ],
                picked,
                frame,
                window,
                cx,
            ))
    }

    fn automatic(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        let how_often = "（1日1回まで）";
        let note = if frame.room.tiny {
            parts::note("GitHub に問い合わせます", frame)
                // The bracket has room of its own at its left.
                .child(div().ml(px(-6.5)).child(how_often))
        } else {
            parts::note(format!("GitHub に問い合わせます{how_often}"), frame)
        };
        parts::below_line(frame).child(
            h_flex()
                .justify_between()
                .gap(if frame.room.narrow { px(7.) } else { px(14.) })
                .child(
                    div()
                        .min_w_0()
                        .child(parts::label("更新を自動で確認", frame))
                        .child(note),
                )
                .child(self.switch(frame, window, cx)),
        )
    }

    fn version(&self, frame: &Frame, window: &Window, cx: &mut Context<Self>) -> Div {
        let (news, newer) = self.told;
        let known = match (newer, news) {
            (Some(version), _) => Some(format!("{version} が利用できます")),
            (None, News::Answered) => Some("最新のバージョンです".into()),
            _ => None,
        };
        let failed = match news {
            News::Failed(failure) => Some(failure.told().into()),
            _ => None,
        };
        let told = [("settings-known", known), ("settings-failed", failed)];
        let told = told.into_iter().filter_map(|(id, told)| {
            let told: String = told?;
            let line = parts::note(told.clone(), frame);
            Some(line.id(id).role(Role::Status).aria_label(told))
        });
        parts::row(frame)
            .mt(px(17.))
            .child(
                div()
                    .min_w_0()
                    .child(format!("Neu Edit {}", update::OWN))
                    .children(told),
            )
            .child(
                h_flex()
                    .gap(px(7.))
                    .children(newer.map(|_| self.check_again(news, frame, window, cx)))
                    .child(self.check_now(news, newer, frame, window, cx)),
            )
    }
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let news = (update::news(cx), update::newer(cx));
        // More words can push the button further down.
        let told = std::mem::replace(&mut self.told, news) != news;
        // The one button may have gone, with the keyboard on it.
        if self.told.1.is_none() && self.handle(Control::CheckAgain).is_focused(window) {
            self.handle(Control::CheckNow).focus(window, cx);
        }
        if self.keyboard.look(window, cx) || told {
            self.reveal_control(window);
        }
        let frame = Frame {
            look: Look::of(cx),
            room: Room::of(window.viewport_size()),
            config: settings::current(cx),
            problem: settings::problem(cx),
        };
        let frame = &frame;
        // The rows of `CONTROLS`.
        let rows = [
            self.heading(frame, window, cx),
            self.themes(frame, window, cx),
            self.text_size(frame, window, cx),
            self.sample(frame, cx),
            self.opening(frame, window, cx),
            self.new_files(frame, window, cx),
            self.automatic(frame, window, cx),
            self.version(frame, window, cx),
        ];
        let page = v_flex()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(frame.room.side)
            .pt(frame.room.top)
            .pb(px(28.))
            .children(rows.map(|row| row.flex_none().w_full()));
        div()
            .id("settings")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(frame.look.ground)
            .text_color(frame.look.text)
            .text_size(px(14.))
            .line_height(relative(1.5))
            .child(page)
            .vertical_scrollbar(&self.scroll)
    }
}
