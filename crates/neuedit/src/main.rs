//! Neu Edit. Usage: `ne [--light | --dark] [--] FILE...`
//!
//! Linux always runs on X11/XWayland: the embedded WebView needs it.

extern crate gpui_kit as gpui;

mod document_view;
mod fonts;
mod html;
mod linux;
mod mermaid;
mod theme;
mod timing;

use std::path::PathBuf;

use gpui_kit::*;
use ne_core::{cli, config};

fn main() {
    timing::start();
    let args = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Command::Open(args)) => args,
        Ok(cli::Command::Help) => {
            println!("{}", cli::USAGE);
            return;
        }
        Ok(cli::Command::Version) => {
            println!("ne {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    // Opening without a file needs the folder tree and fuzzy finder (plan, stage 3).
    if args.files.is_empty() {
        eprintln!("{}", cli::USAGE);
        std::process::exit(2);
    }
    // Still single-threaded, as `fonts::init` requires.
    fonts::init();

    let (config, warning) = config::default_path()
        .map(|path| config::load(&path))
        .unwrap_or_default();
    if let Some(warning) = warning {
        eprintln!("設定ファイルを読めないため、既定の設定で起動します。{warning}");
    }
    let theme_choice = args.theme.unwrap_or(config.theme);
    let files: Vec<PathBuf> = args
        .files
        .into_iter()
        .map(|file| std::path::absolute(&file).unwrap_or(file))
        .collect();

    #[cfg(target_os = "linux")]
    let app = gpui_kit::platform::linux(WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    let app = gpui_kit::application();

    app.with_assets(gpui_kit::assets::Assets).run(move |cx| {
        timing::mark("app_ready");
        gpui_kit::init(cx);
        theme::init(theme_choice, cx);
        document_view::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        for file in files {
            open_window(file, cx);
        }
        cx.activate(true);
    });
}

fn open_window(file: PathBuf, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(820.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(document_view::window_title(&file, false).into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        timing::mark("window_created");
        cx.new(|cx| document_view::DocumentView::new(file, window, cx))
    })
    .detach_and_log_err(cx);
}
