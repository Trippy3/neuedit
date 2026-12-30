//! `neuedit` gives the terminal back: it starts Neu Edit as a process of its own, waits to
//! hear that the files are open, and ends.
//!
//! - The process started this way ([`LAUNCHED`]) decides by [`crate::instance`] whether it
//!   becomes the running Neu Edit or hands its files to it. The one that started it never
//!   touches the lock.
//! - They share one socket, in place of the standard input. The answer is the exit code, a
//!   byte, and then what to tell the user. No answer means that the process has ended.
//! - The process keeps nothing of its caller's, whatever its number (`3>&1`): whoever reads
//!   a pipe until its end would wait for as long as Neu Edit, or a helper process of a
//!   WebView, is there. Until it has
//!   answered, its errors go to a file without a name, to be told if it ends early. After
//!   that they go nowhere: `--foreground` shows them.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsFd as _, AsRawFd as _, OwnedFd, RawFd};
use std::os::unix::fs::{FileExt as _, OpenOptionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::cli::LAUNCHED;
use crate::told;

/// How long to wait for the answer: longer than all the waiting in [`crate::instance`],
/// with room for a slow start.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// How much of the errors of a process that ended early is told.
const MOST_ERRORS: u64 = 4000;

/// What became of a start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub code: u8,
    /// For the user; may be empty.
    pub said: String,
}

impl Outcome {
    fn failed(said: impl Into<String>) -> Self {
        Self {
            code: 1,
            said: said.into(),
        }
    }
}

/// Start `program` with [`LAUNCHED`] and `args`, and wait for its answer.
pub fn launch(
    program: &Path,
    args: impl IntoIterator<Item = OsString>,
    patience: Duration,
) -> Outcome {
    launch_command(Command::new(program), args, patience)
}

/// [`launch`] what `command` runs, with the arguments it already has before the others.
fn launch_command(
    mut command: Command,
    args: impl IntoIterator<Item = OsString>,
    patience: Duration,
) -> Outcome {
    keep_from_children();
    let errors = nameless_file().ok();
    let started = UnixStream::pair().and_then(|(ours, theirs)| {
        let stderr = match &errors {
            Some(file) => Stdio::from(file.try_clone()?),
            None => Stdio::null(),
        };
        command
            .arg(LAUNCHED)
            .args(args)
            .stdin(OwnedFd::from(theirs))
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()?;
        // This process's copy of `theirs` closes with it.
        drop(command);
        Ok(ours)
    });
    let answer = match started {
        Ok(stream) => read_until(stream, Instant::now() + patience),
        Err(error) => return Outcome::failed(format!("Neu Edit を起動できませんでした。{error}")),
    };
    match answer {
        Ok(answer) => match answer.split_first() {
            Some((&code, said)) => Outcome {
                code,
                said: String::from_utf8_lossy(said).into_owned(),
            },
            None => {
                let errors = errors.as_ref().map(last_errors).unwrap_or_default();
                Outcome::failed(format!("Neu Edit を起動できませんでした。\n{errors}"))
            }
        },
        // It may still open the files, so nothing else is started in its place.
        Err(_) => Outcome::failed(
            "Neu Edit から応答がありません。ファイルが開いたかどうかは確認できませんでした。",
        ),
    }
}

fn read_until(mut stream: UnixStream, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut answer = Vec::new();
    let mut part = [0; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match stream.set_read_timeout(Some(left)) {
            // macOS refuses once the other end is closed. What it wrote is still there to
            // read, and reading does not wait then.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
            set => set?,
        }
        match stream.read(&mut part) {
            Ok(0) => return Ok(answer),
            Ok(read) => answer.extend_from_slice(&part[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // It ended without reading, which is no answer either.
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => return Ok(answer),
            Err(error) => return Err(error),
        }
    }
}

/// Let no process started from here on have this one's open files, but for the three it is
/// given. Rust opens its own that way; the caller's may be open under any number.
fn keep_from_children() {
    // On Linux and macOS, one entry for each open file.
    let Ok(open) = std::fs::read_dir("/dev/fd") else {
        return;
    };
    let open: Vec<RawFd> = open
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    for fd in open {
        if fd > libc::STDERR_FILENO {
            // SAFETY: Only sets a flag. A file closed by now, as that of the listing, is an
            // error that changes nothing.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
}

/// A file only its open handles lead to.
fn nameless_file() -> io::Result<File> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!("neuedit-{}-{nanos}", std::process::id()));
    let file = OpenOptions::new()
        .read(true)
        .append(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

fn last_errors(file: &File) -> String {
    let len = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let start = len.saturating_sub(MOST_ERRORS);
    let mut bytes = vec![0; (len - start) as usize];
    // The place in the file is shared with the process that writes it: it is not moved.
    match file.read_at(&mut bytes, start) {
        Ok(read) => String::from_utf8_lossy(&bytes[..read]).trim().to_owned(),
        Err(_) => String::new(),
    }
}

/// The macOS app that `program` is in, if it is the program of one.
pub fn app_of(program: &Path) -> Option<PathBuf> {
    let inside = program
        .parent()
        .filter(|dir| dir.ends_with("Contents/MacOS"))?;
    let app = inside.parent()?.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

/// Whether macOS started this process as an app: from Finder, the Dock or `open`. A shell
/// that starts the same program is its parent; an app has none but the system.
pub fn started_as_app() -> bool {
    // SAFETY: Only asks.
    cfg!(target_os = "macos")
        && unsafe { libc::getppid() } == 1
        && this_program().is_some_and(|program| app_of(&program).is_some())
}

/// The program of this process, not a link to it: macOS finds the app around it that way.
pub fn this_program() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    Some(std::fs::canonicalize(&program).unwrap_or(program))
}

/// Who started this process, and hears how it went.
#[derive(Debug)]
pub enum Caller {
    /// Whoever sees its standard error.
    Terminal,
    /// The `neuedit` that waits in [`launch`].
    Launcher {
        stream: UnixStream,
        /// Told with the answer.
        said: String,
    },
}

impl Caller {
    /// Take the socket from the standard input, and leave the caller's terminal: what
    /// ends the programs started in it does not end this one. Call this first in `main`,
    /// before another thread or process could get the socket.
    pub fn launcher() -> io::Result<Self> {
        let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
        lead_nowhere(libc::STDIN_FILENO)?;
        // SAFETY: Takes and changes no memory. It fails only for the leader of a process
        // group, which has no terminal to leave that its caller did not mean it to have.
        unsafe { libc::setsid() };
        Ok(Caller::Launcher {
            stream,
            said: String::new(),
        })
    }

    /// Tell the user something that does not end this process.
    pub fn say(&mut self, message: &str) {
        match self {
            Caller::Terminal => eprintln!("{}", told::lines(message)),
            Caller::Launcher { said, .. } => {
                said.push_str(message);
                said.push('\n');
            }
        }
    }

    /// Answer: the caller goes on. This process may too.
    pub fn answer(self, code: u8) {
        let Caller::Launcher { mut stream, said } = self else {
            return;
        };
        let _ = lead_nowhere(libc::STDERR_FILENO);
        let mut answer = vec![code];
        answer.extend_from_slice(said.trim_end().as_bytes());
        // An error means that the caller has gone; Neu Edit stays.
        let _ = stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .and_then(|()| stream.write_all(&answer));
    }

    /// Answer, and end this process.
    pub fn end(mut self, code: u8, message: &str) -> ! {
        if !message.is_empty() {
            self.say(message);
        }
        self.answer(code);
        std::process::exit(code.into())
    }
}

/// Make `fd` lead to `/dev/null`.
fn lead_nowhere(fd: RawFd) -> io::Result<()> {
    let null = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")?;
    // SAFETY: Both are open; `dup2` replaces `fd` in one step.
    if unsafe { libc::dup2(null.as_raw_fd(), fd) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_around_a_program() {
        let app = |program: &str| app_of(Path::new(program));
        assert_eq!(
            app("/Applications/Neu Edit.app/Contents/MacOS/neuedit"),
            Some("/Applications/Neu Edit.app".into())
        );
        for program in [
            "/usr/local/bin/neuedit",
            "/src/target/release/neuedit",
            "/x/Contents/MacOS/neuedit",
            "/x/Neu Edit.app/Contents/Resources/neuedit",
            "neuedit",
        ] {
            assert_eq!(app(program), None, "{program}");
        }
    }

    #[test]
    fn an_answer_is_read_after_the_other_end_is_closed() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(b"\0said").unwrap();
        drop(theirs);
        let answer = read_until(ours, Instant::now() + Duration::from_secs(5));
        assert_eq!(answer.unwrap(), b"\0said");
    }

    /// Launch a shell in place of Neu Edit: it has the socket as its standard input. (Not a
    /// script in a file: another test that starts a program just then can hold the file open
    /// for writing, and it does not run.)
    fn launch_script(script: &str, patience: Duration) -> Outcome {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script, "neuedit"]);
        launch_command(command, ["a b.md".into()], patience)
    }

    /// Answers with its number, and goes on for far longer than any of these tests waits. As
    /// Neu Edit does, it lets go of the socket.
    const GOES_ON: &str = r#"printf '\000%s' $$ >&0; exec sleep 60 < /dev/null"#;

    fn end(launched: &Outcome) {
        assert_eq!(launched.code, 0, "{}", launched.said);
        // SAFETY: only sends a signal, to the program started here, which still runs.
        unsafe { libc::kill(launched.said.parse().unwrap(), libc::SIGKILL) };
    }

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn the_answer_is_passed_on() {
        assert_eq!(
            launch_script(r#"printf '\000' >&0"#, LONG),
            Outcome {
                code: 0,
                said: String::new()
            }
        );
        assert_eq!(
            launch_script(r#"printf '\001%s: %s' "$1" "$2" >&0"#, LONG),
            Outcome::failed(format!("{LAUNCHED}: a b.md"))
        );
    }

    #[test]
    fn a_program_that_goes_on_is_not_waited_for() {
        end(&launch_script(GOES_ON, LONG));
    }

    /// As with `3>&1`: the one who reads the pipe is not to wait for the program's end. In a
    /// process of its own, where no other test starts a program that gets the pipe too, or
    /// keeps this one from getting it.
    #[test]
    fn a_program_gets_none_of_the_callers_other_files() {
        const ALONE: &str = "NE_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = "launch::tests::a_program_gets_none_of_the_callers_other_files";
            let alone = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture"])
                .env(ALONE, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&alone.stdout);
            let errors = String::from_utf8_lossy(&alone.stderr);
            assert!(
                alone.status.success() && said.contains("1 passed"),
                "{said}{errors}"
            );
            return;
        }
        let (mut reader, writer) = io::pipe().unwrap();
        // SAFETY: Only sets a flag: the file is now one that programs started here get.
        assert_eq!(
            unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFD, 0) },
            0
        );
        let started = Instant::now();
        let launched = launch_script(GOES_ON, LONG);
        let answered = started.elapsed();
        drop(writer);
        let (ended, end_of_pipe) = std::sync::mpsc::channel();
        std::thread::spawn(move || ended.send(reader.read(&mut [0]).unwrap()));
        let read = end_of_pipe.recv_timeout(LONG);
        let all = started.elapsed();
        end(&launched);
        assert_eq!(read, Ok(0), "answered after {answered:?}, read for {all:?}");
    }

    #[test]
    fn a_program_that_ends_without_an_answer_is_told_with_its_errors() {
        let outcome = launch_script("echo 'no display' >&2; exit 0", LONG);
        assert_eq!(outcome.code, 1);
        assert!(outcome.said.ends_with("\nno display"), "{}", outcome.said);
    }

    #[test]
    fn a_program_that_hangs_is_waited_for_only_so_long() {
        let outcome = launch_script("exec sleep 5", Duration::from_millis(300));
        assert_eq!(outcome.code, 1);
        // Had it been waited for, it would have ended without an answer.
        assert!(
            outcome.said.contains("応答がありません"),
            "{}",
            outcome.said
        );
    }

    #[test]
    fn a_program_that_cannot_start_is_an_error() {
        let outcome = launch(Path::new("/nonexistent/neuedit"), [], LONG);
        assert_eq!(outcome.code, 1);
        assert!(!outcome.said.is_empty());
    }
}
