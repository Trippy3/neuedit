//! Neu Edit. Usage: `neuedit [--light | --dark] [--] FILE...`
//!
//! Linux always runs on X11/XWayland: the embedded WebView needs it.

extern crate gpui_kit as gpui;

mod actions;
mod assets;
mod disk_watch;
mod document_view;
mod fonts;
mod html;
mod input_order;
mod linux;
mod mermaid;
mod opener;
mod page_spot;
mod prompt;
mod theme;
mod timing;
mod workspace;

use std::path::PathBuf;

use gpui_kit::*;
use ne_core::{cli, config, instance};

fn main() {
    timing::start();
    let args = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Command::Open(args)) => args,
        Ok(cli::Command::Help) => {
            println!("{}", cli::USAGE);
            return;
        }
        Ok(cli::Command::Version) => {
            println!("neuedit {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    // Opening without a file needs the folder tree and fuzzy finder, which come later.
    if args.files.is_empty() {
        eprintln!("{}", cli::USAGE);
        std::process::exit(2);
    }
    // Paths are made absolute here, against the folder `neuedit` was started in, before
    // they may go to another process.
    let files: Vec<PathBuf> = args
        .files
        .into_iter()
        .map(|file| std::path::absolute(&file).unwrap_or(file))
        .collect();
    let request = instance::Request {
        theme: args.theme,
        paths: files,
    };
    let primary = match instance::claim(&instance::default_dir(), &request) {
        Ok(instance::Claim::Forwarded) => return,
        Ok(instance::Claim::Primary(primary)) => Some(primary),
        Err(instance::ClaimError::Setup(error)) => {
            eprintln!("ほかの Neu Edit と連携できないため、単独で起動します。{error}");
            None
        }
        // Starting anyway could open the same files twice.
        Err(instance::ClaimError::Unanswered(error)) => {
            eprintln!("起動中の Neu Edit が応答しません。{error}");
            std::process::exit(1);
        }
        Err(instance::ClaimError::Failed) => {
            eprintln!("起動中の Neu Edit がファイルを開けませんでした。");
            std::process::exit(1);
        }
        Err(instance::ClaimError::TooLarge) => {
            eprintln!("一度に渡せるファイルの数を超えています。");
            std::process::exit(2);
        }
    };
    // Still single-threaded (the instance thread starts later), as `fonts::init` requires.
    fonts::init();

    let (config, warning) = config::default_path()
        .map(|path| config::load(&path))
        .unwrap_or_default();
    if let Some(warning) = warning {
        eprintln!("設定ファイルを読めないため、既定の設定で起動します。{warning}");
    }
    let theme_choice = args.theme.unwrap_or(config.theme);

    #[cfg(target_os = "linux")]
    let app = gpui_kit::platform::linux(WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    let app = gpui_kit::application();

    app.with_assets(assets::AppAssets).run(move |cx| {
        timing::mark("app_ready");
        gpui_kit::init(cx);
        prompt::init(cx);
        theme::init(theme_choice, cx);
        actions::bind_keys(cx);
        let (jobs, queue) = opener::queue();
        let stopper = primary.map(|primary| {
            let jobs = jobs.clone();
            primary.serve(move |request| {
                let (done, reply) = std::sync::mpsc::channel();
                // If the queue is gone, `done` is dropped and the sender is told to retry.
                let _ = jobs.unbounded_send(opener::Job::Open {
                    request,
                    done: Some(done),
                });
                reply
            })
        });
        let closed = jobs.clone();
        cx.on_window_closed(move |_, _| {
            let _ = closed.unbounded_send(opener::Job::WindowClosed);
        })
        .detach();
        let _ = jobs.unbounded_send(opener::Job::Open {
            request,
            done: None,
        });
        opener::run(queue, config.window, stopper, cx);
        cx.activate(true);
    });
}
