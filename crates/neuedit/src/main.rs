//! Neu Edit. Usage: `neuedit [--light | --dark] [--foreground] [--] [FILE...]`
//!
//! Linux always runs on X11/XWayland: the embedded WebView needs it.

extern crate gpui_kit as gpui;

mod actions;
mod assets;
mod code_blocks;
#[cfg(target_os = "linux")]
mod desktop_theme;
mod disk_watch;
mod document_view;
mod fonts;
mod front;
mod html;
mod input_order;
mod linux;
mod look;
#[cfg(target_os = "macos")]
mod macos;
mod mermaid;
mod opener;
#[cfg(target_os = "linux")]
mod page_canvas;
mod page_spot;
mod picture;
mod picture_view;
mod prompt;
mod settings;
mod settings_view;
mod svg_page;
mod syntax_colors;
mod theme;
mod timing;
mod update;
mod workspace;

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ne_core::config::ThemeChoice;
use ne_core::launch::{self, Caller};
use ne_core::{cli, config, file_url, instance, told};

fn main() -> ExitCode {
    timing::start();
    linux::give_back_memory();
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
    let as_app = args.start == cli::Start::Apart && launch::started_as_app();
    let stays = opener::stays_open(args.start == cli::Start::Foreground);
    let mut caller = match args.start {
        // There is no terminal to give back, and macOS follows this very process.
        cli::Start::Apart if as_app => Caller::Terminal,
        cli::Start::Apart => start_apart(args.theme, files),
        cli::Start::Foreground => Caller::Terminal,
        cli::Start::Launched => Caller::launcher().unwrap_or(Caller::Terminal),
    };
    let request = instance::Request {
        theme: args.theme,
        paths: files,
    };
    let (jobs, queue) = opener::queue();
    #[cfg(target_os = "macos")]
    if !macos::init_quit(jobs.clone()) {
        // Ended from the Dock, it would lose unsaved edits without a word.
        let message = "終了するときに未保存の編集を確認できないため、Neu Edit を起動できません。";
        if as_app {
            macos::alert(message);
        }
        caller.end(1, message);
    }
    #[cfg(target_os = "macos")]
    macos::init_clauses();
    let mut primary = None;
    // The files of an app come once it runs.
    if !as_app {
        (caller, primary) = claim(caller, &request);
    }
    // Still single-threaded (the instance thread starts later), as `fonts::init` requires.
    fonts::init();

    let config_path = config::default_path();
    let config = config_path
        .as_deref()
        .map_or_else(|| Ok(config::Config::default()), config::load);
    if let (Some(path), Err(mistake)) = (&config_path, &config) {
        let (path, reason) = (path.display(), &mistake.reason);
        caller.say(&format!(
            "設定ファイルを読めないため、既定の設定で起動します。{path}: {reason}"
        ));
    }
    let theme_for_now = args.theme;
    // After `fonts::init`: it starts a thread.
    #[cfg(target_os = "linux")]
    let desktop = settings::follows_desktop(&config, theme_for_now).then(desktop_theme::ask);

    #[cfg(target_os = "linux")]
    let app = gpui_kit::platform::linux(gpui_kit::WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    let app = gpui_kit::application();
    let app = app.with_assets(assets::AppAssets);

    let incoming = Rc::new(RefCell::new(Incoming::Early(Vec::new())));
    let received = incoming.clone();
    app.on_open_urls(move |urls| {
        let paths = urls.iter().filter_map(|url| file_url::path_of(url));
        received.borrow_mut().add(paths.collect());
    });
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            opener::open_window(cx);
        }
    });

    // In the foreground, the caller hears at the end whether the files it named were read.
    let unread = Arc::new(AtomicBool::new(false));
    let unread_at_start = unread.clone();
    app.run(move |cx| {
        timing::mark("app_ready");
        gpui_kit::init(cx);
        code_blocks::init();
        prompt::init(cx);
        workspace::init(cx);
        theme::init(cx);
        #[cfg(target_os = "linux")]
        let dark_desktop = desktop.and_then(desktop_theme::Asked::dark);
        #[cfg(not(target_os = "linux"))]
        let dark_desktop = None;
        settings::init(config_path, config, theme_for_now, dark_desktop, cx);
        update::init(cx);
        actions::bind_keys(cx);
        // macOS has handed over the files the app was started for by now. Any that come later
        // take the window without a file.
        let mut request = request;
        request
            .paths
            .extend(incoming.borrow_mut().ready(jobs.clone()));
        if as_app {
            (caller, primary) = claim(caller, &request);
        }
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
        cx.on_action(|_: &actions::OpenFiles, cx| workspace::choose_without_window(cx));
        cx.on_action(|_: &actions::NewFile, cx| opener::new_file(cx));
        cx.on_action(|_: &actions::OpenSettings, cx| opener::open_settings(cx));
        // They have it too.
        cx.on_action(|_: &actions::ShowUpdate, cx| opener::open_settings(cx));
        #[cfg(target_os = "macos")]
        macos::init_menus(cx);
        opener::run(queue, stays, stopper, cx);
        cx.activate(true);
    });
    if unread.load(Ordering::Relaxed) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Become the running Neu Edit, or hand `request` to the one there is and end.
fn claim(mut caller: Caller, request: &instance::Request) -> (Caller, Option<instance::Primary>) {
    match instance::claim(&instance::default_dir(), request) {
        Ok(instance::Claim::Forwarded) => caller.end(0, ""),
        Ok(instance::Claim::Primary(primary)) => (caller, Some(primary)),
        Err(instance::ClaimError::Setup(error)) => {
            caller.say(&format!(
                "ほかの Neu Edit と連携できないため、単独で起動します。{error}"
            ));
            (caller, None)
        }
        // Starting anyway could open the same files twice.
        Err(instance::ClaimError::Unanswered(error)) => {
            caller.end(1, &format!("起動中の Neu Edit が応答しません。{error}"))
        }
        Err(instance::ClaimError::Failed(said)) => caller.end(1, &said),
        Err(instance::ClaimError::TooLarge) => {
            caller.end(2, "一度に渡せるファイルの数を超えています。")
        }
    }
}

/// The files that macOS hands over: by Finder, by the Dock or by `open`.
enum Incoming {
    /// Before the app is ready for them.
    Early(Vec<PathBuf>),
    Ready(futures::channel::mpsc::UnboundedSender<opener::Job>),
}

impl Incoming {
    fn add(&mut self, paths: Vec<PathBuf>) {
        match self {
            Incoming::Early(early) => early.extend(paths),
            Incoming::Ready(jobs) => opener::send(jobs, paths, None),
        }
    }

    /// From now on, send them to `jobs`. Returns the ones that came before.
    fn ready(
        &mut self,
        jobs: futures::channel::mpsc::UnboundedSender<opener::Job>,
    ) -> Vec<PathBuf> {
        match std::mem::replace(self, Incoming::Ready(jobs)) {
            Incoming::Early(paths) => paths,
            Incoming::Ready(_) => Vec::new(),
        }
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
    let program = launch::this_program().unwrap_or_else(|| "neuedit".into());
    let outcome = launch::launch(&program, args, launch::PATIENCE);
    if !outcome.said.is_empty() {
        eprintln!("{}", told::lines(&outcome.said));
    }
    std::process::exit(outcome.code.into())
}
