//! Neu Edit. Usage: `neuedit [--light | --dark] [--foreground] [--] [FILE...]`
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
#[cfg(target_os = "linux")]
mod page_canvas;
mod page_spot;
mod prompt;
mod syntax_colors;
mod theme;
mod timing;
mod workspace;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ne_core::config::ThemeChoice;
use ne_core::launch::{self, Caller};
use ne_core::{cli, config, instance, told};

fn main() -> ExitCode {
    timing::start();
    let args = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Command::Open(args)) => args,
        Ok(cli::Command::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(cli::Command::Version) => {
            println!("neuedit {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{}", told::lines(&message));
            return ExitCode::from(2);
        }
    };
    // Paths are made absolute here, against the folder `neuedit` was started in, before
    // they may go to another process.
    let files: Vec<PathBuf> = args
        .files
        .into_iter()
        .map(|file| std::path::absolute(&file).unwrap_or(file))
        .collect();
    let mut caller = match args.start {
        cli::Start::Apart => start_apart(args.theme, files),
        cli::Start::Foreground => Caller::Terminal,
        cli::Start::Launched => Caller::launcher().unwrap_or(Caller::Terminal),
    };
    let request = instance::Request {
        theme: args.theme,
        paths: files,
    };
    let primary = match instance::claim(&instance::default_dir(), &request) {
        Ok(instance::Claim::Forwarded) => caller.end(0, ""),
        Ok(instance::Claim::Primary(primary)) => Some(primary),
        Err(instance::ClaimError::Setup(error)) => {
            caller.say(&format!(
                "ほかの Neu Edit と連携できないため、単独で起動します。{error}"
            ));
            None
        }
        // Starting anyway could open the same files twice.
        Err(instance::ClaimError::Unanswered(error)) => {
            caller.end(1, &format!("起動中の Neu Edit が応答しません。{error}"))
        }
        Err(instance::ClaimError::Failed(said)) => caller.end(1, &said),
        Err(instance::ClaimError::TooLarge) => {
            caller.end(2, "一度に渡せるファイルの数を超えています。")
        }
    };
    // Still single-threaded (the instance thread starts later), as `fonts::init` requires.
    fonts::init();

    let (config, warning) = config::default_path()
        .map(|path| config::load(&path))
        .unwrap_or_default();
    if let Some(warning) = warning {
        caller.say(&format!(
            "設定ファイルを読めないため、既定の設定で起動します。{warning}"
        ));
    }
    let theme_choice = args.theme.unwrap_or(config.theme);

    #[cfg(target_os = "linux")]
    let app = gpui_kit::platform::linux(gpui_kit::WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    let app = gpui_kit::application();

    // In the foreground, the caller hears at the end whether the files it named were read.
    let unread = Arc::new(AtomicBool::new(false));
    let unread_at_start = unread.clone();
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
                    into: None,
                    done: Some(Box::new(move |reply| {
                        let _ = done.send(reply);
                    })),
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
            into: None,
            done: Some(Box::new(move |reply| match reply {
                instance::Reply::Failed(said) => {
                    unread_at_start.store(true, Ordering::Relaxed);
                    // The terminal has it from the opener.
                    if matches!(caller, Caller::Launcher { .. }) {
                        caller.say(&said);
                    }
                    caller.answer(1);
                }
                _ => caller.answer(0),
            })),
        });
        opener::init(jobs, cx);
        cx.on_action(|_: &actions::Quit, cx| opener::quit(cx));
        opener::run(queue, config.window, stopper, cx);
        cx.activate(true);
    });
    if unread.load(Ordering::Relaxed) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Start Neu Edit as a process of its own, tell how that went, and end.
fn start_apart(theme: Option<ThemeChoice>, files: Vec<PathBuf>) -> ! {
    let theme = theme.map(|theme| match theme {
        ThemeChoice::Light => "--light",
        ThemeChoice::Dark => "--dark",
    });
    let args = theme
        .into_iter()
        .chain(["--"])
        .map(OsString::from)
        .chain(files.into_iter().map(OsString::from));
    let program = std::env::current_exe().unwrap_or_else(|_| "neuedit".into());
    let outcome = launch::launch(&program, args, launch::PATIENCE);
    if !outcome.said.is_empty() {
        eprintln!("{}", told::lines(&outcome.said));
    }
    std::process::exit(outcome.code.into())
}
