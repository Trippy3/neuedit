//! Startup milestones, printed as `NE_MARK <name> <ms>` for `tools/measure.py`.
//!
//! The harness (`tools/measure.py`) exports `NE_T0_NS`, the wall-clock time in
//! nanoseconds just before it spawned this process. Milestones are reported as
//! milliseconds since then, so process exec and dynamic loading are included.
//! With `NE_TIMING` instead, times are measured from `main()`. Without either,
//! nothing is printed.

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct Origin {
    /// Milliseconds between the harness spawn and `main()`.
    spawn_offset_ms: Option<f64>,
    main: Instant,
}

static ORIGIN: OnceLock<Origin> = OnceLock::new();

/// Call first thing in `main()`.
pub fn start() {
    if std::env::var_os("NE_T0_NS").is_none() && std::env::var_os("NE_TIMING").is_none() {
        return;
    }
    let spawn_offset_ms = std::env::var("NE_T0_NS")
        .ok()
        .and_then(|value| value.parse::<u128>().ok())
        .and_then(|t0| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_nanos();
            now.checked_sub(t0).map(|ns| ns as f64 / 1e6)
        });
    let _ = ORIGIN.set(Origin {
        spawn_offset_ms,
        main: Instant::now(),
    });
}

/// Print a milestone as `NE_MARK <name> <ms>`; the harness parses these lines.
pub fn mark(name: &str) {
    let Some(origin) = ORIGIN.get() else {
        return;
    };
    let since_main = origin.main.elapsed().as_secs_f64() * 1e3;
    let total = origin.spawn_offset_ms.unwrap_or(0.0) + since_main;
    println!("NE_MARK {name} {total:.1}");
}

/// Exit after the ready milestone when the harness asks for it.
pub fn exit_if_requested() {
    if std::env::var_os("NE_EXIT_WHEN_READY").is_some() {
        std::process::exit(0);
    }
}
