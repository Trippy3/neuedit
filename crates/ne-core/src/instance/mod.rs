//! One Neu Edit process per user: a later `neuedit` hands its files to the running one.
//!
//! - Which process serves is decided by a lock file (`flock`): the holder binds a Unix
//!   socket and serves; others connect and send. The kernel drops the lock when its
//!   holder dies, so a crash never blocks the next start; the next holder replaces the
//!   socket it left behind.
//! - The folder is private (0700, ours, not a symlink), so only the same user's
//!   processes can connect.
//! - Paths are sent absolute: the sender resolves them against its own working folder.
//! - The sender exits successfully only once the running Neu Edit has opened the files.
//!   If it is quitting, the sender waits for it to go and serves itself. If it holds the
//!   lock but does not answer, that is an error: starting a second Neu Edit could open
//!   the same files twice.

mod protocol;
mod server;

use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::FileTypeExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::edition;

pub use protocol::{Reply, Request, decode, encode};
pub use server::{Primary, Stopper};

const LOCK_FILE: &str = "ne.lock";
const SOCKET_FILE: &str = "ne.sock";

/// How long a sender waits.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// For the lock holder to start listening, or to finish quitting.
    pub start: Duration,
    /// For the running Neu Edit to open the files (it may create a window).
    pub reply: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(3),
            reply: Duration::from_secs(5),
        }
    }
}

/// The folder for the lock and socket: `NE_INSTANCE_DIR` (tests, measurements; it must
/// be a folder for this alone, as it is made private), else `$XDG_RUNTIME_DIR/neuedit`,
/// else a per-user folder in the temporary directory.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NE_INSTANCE_DIR") {
        return dir.into();
    }
    if let Some(runtime) =
        std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| Path::new(dir).is_absolute())
    {
        return Path::new(&runtime).join(edition::folder());
    }
    // macOS's temporary directory is already per user; Linux's /tmp is shared.
    match fs::metadata("/proc/self") {
        Ok(process) => {
            use std::os::unix::fs::MetadataExt as _;
            std::env::temp_dir().join(format!("{}-{}", edition::folder(), process.uid()))
        }
        Err(_) => std::env::temp_dir().join(edition::folder()),
    }
}

/// Create `dir` private to this user, or check that an existing one is.
pub fn prepare_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(io::Error::other(format!(
                "{} is not a folder",
                dir.display()
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                fs::create_dir_all(parent)?;
            }
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                // Another `neuedit` made it first.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    return prepare_dir(dir);
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    }
    // Only the owner may change the mode, so this also refuses a folder someone else made.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Why `claim` failed.
#[derive(Debug)]
pub enum ClaimError {
    /// No single instance here (the folder, lock or socket could not be set up). Running
    /// on its own cannot open a file twice: no other process could have taken the lock.
    Setup(io::Error),
    /// The running Neu Edit did not answer. It may still open the files, so running on
    /// its own could open them twice.
    Unanswered(io::Error),
    /// The running Neu Edit took the files and could not open all of them. With what went
    /// wrong, for the user.
    Failed(String),
    /// Too many paths, or paths too long, to send.
    TooLarge,
}

impl std::fmt::Display for ClaimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClaimError::Setup(error) | ClaimError::Unanswered(error) => error.fmt(f),
            ClaimError::Failed(said) => f.write_str(said),
            ClaimError::TooLarge => f.write_str("too many files to hand over at once"),
        }
    }
}

impl std::error::Error for ClaimError {}

pub enum Claim {
    Primary(Primary),
    /// The running Neu Edit opened the files.
    Forwarded,
}

/// Serve, or hand `request` to the process that does.
pub fn claim(dir: &Path, request: &Request) -> Result<Claim, ClaimError> {
    claim_with(dir, request, Patience::default())
}

pub fn claim_with(dir: &Path, request: &Request, patience: Patience) -> Result<Claim, ClaimError> {
    use std::os::unix::fs::OpenOptionsExt as _;
    if encode(request).len() > protocol::MAX_REQUEST {
        return Err(ClaimError::TooLarge);
    }
    prepare_dir(dir).map_err(ClaimError::Setup)?;
    let socket = dir.join(SOCKET_FILE);
    let deadline = Instant::now() + patience.start;
    loop {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(dir.join(LOCK_FILE))
            .map_err(ClaimError::Setup)?;
        match lock.try_lock() {
            Ok(()) => {
                remove_stale_socket(&socket).map_err(ClaimError::Setup)?;
                let listener = UnixListener::bind(&socket).map_err(ClaimError::Setup)?;
                return Ok(Claim::Primary(Primary { lock, listener }));
            }
            Err(fs::TryLockError::WouldBlock) => {}
            Err(fs::TryLockError::Error(error)) => return Err(ClaimError::Setup(error)),
        }
        match send(&socket, request, patience.reply) {
            Ok(Reply::Opened) => return Ok(Claim::Forwarded),
            Ok(Reply::Failed(said)) => return Err(ClaimError::Failed(said)),
            // Quitting, starting, or just gone: try for the lock again.
            Ok(Reply::Retry) | Err(Sent::No) => {}
            Err(Sent::Unanswered(error)) => return Err(ClaimError::Unanswered(error)),
        }
        if Instant::now() >= deadline {
            return Err(ClaimError::Unanswered(io::Error::other(
                "the running Neu Edit holds its lock but does not answer",
            )));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Why a request got no reply.
enum Sent {
    /// No live server took it: either it never reached one, or the server's process
    /// ended. Nothing it opened is left on screen.
    No,
    /// The server is alive but did not answer in time: it may still open the files.
    Unanswered(io::Error),
}

fn send(socket: &Path, request: &Request, patience: Duration) -> Result<Reply, Sent> {
    let mut stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(Sent::No);
        }
        Err(error) => return Err(Sent::Unanswered(error)),
    };
    // The server reads the whole request before acting, so a write that fails means
    // it acted on nothing.
    let written = stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        // Now: macOS refuses once the server has answered and closed its end.
        .and_then(|()| stream.set_read_timeout(Some(patience)))
        .and_then(|()| stream.write_all(&encode(request)))
        .and_then(|()| stream.shutdown(std::net::Shutdown::Write));
    if written.is_err() {
        return Err(Sent::No);
    }
    let mut reply = Vec::new();
    let read = (&mut stream)
        .take(protocol::MAX_REPLY as u64)
        .read_to_end(&mut reply);
    match read {
        Ok(_) => match Reply::parse(&reply) {
            Some(reply) => Ok(reply),
            // Closed without a word: the server always answers unless its process ended,
            // and then its windows are gone too, so serving in its place opens nothing twice.
            None if reply.is_empty() => Err(Sent::No),
            None => Err(Sent::Unanswered(io::Error::other(
                "the running Neu Edit gave a garbled answer",
            ))),
        },
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => Err(Sent::No),
        // Timed out: the server is alive and may still open the files.
        Err(error) => Err(Sent::Unanswered(error)),
    }
}

/// Remove the socket a previous server left. Anything else by that name stays.
fn remove_stale_socket(socket: &Path) -> io::Result<()> {
    match fs::symlink_metadata(socket) {
        Ok(metadata) if metadata.file_type().is_socket() => fs::remove_file(socket),
        Ok(_) => Err(io::Error::other(format!(
            "{} exists and is not a socket",
            socket.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn request(names: &[&str]) -> Request {
        Request {
            theme: None,
            paths: names.iter().map(PathBuf::from).collect(),
        }
    }

    fn quick() -> Patience {
        Patience {
            start: Duration::from_millis(800),
            reply: Duration::from_millis(300),
        }
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("neuedit");
        (base, dir)
    }

    /// Serve with an app that opens files at once and reports what it got.
    fn serve_opening(primary: Primary) -> (Stopper, mpsc::Receiver<Request>) {
        let (seen, requests) = mpsc::channel();
        let stopper = primary.serve(move |request| {
            seen.send(request).unwrap();
            let (reply, replied) = mpsc::channel();
            reply.send(Reply::Opened).unwrap();
            replied
        });
        (stopper, requests)
    }

    #[test]
    fn the_folder_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let (base, dir) = folder();
        prepare_dir(&dir).unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        prepare_dir(&dir).unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let link = base.path().join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(prepare_dir(&link).is_err());
    }

    #[test]
    fn a_later_claim_hands_its_files_over() {
        let (_base, dir) = folder();
        let Claim::Primary(primary) = claim_with(&dir, &request(&[]), quick()).unwrap() else {
            panic!("the first claim should serve");
        };
        let (_stopper, requests) = serve_opening(primary);
        let sent = request(&["/x/a.md", "/x/b.env"]);
        assert!(matches!(
            claim_with(&dir, &sent, quick()).unwrap(),
            Claim::Forwarded
        ));
        assert_eq!(requests.recv_timeout(Duration::from_secs(1)).unwrap(), sent);
    }

    #[test]
    fn no_answer_is_an_error_not_a_second_server() {
        let (_base, dir) = folder();
        let Claim::Primary(primary) = claim_with(&dir, &request(&[]), quick()).unwrap() else {
            panic!("the first claim should serve");
        };
        // An app that takes the request and never answers (hung, or stopped).
        let (keep, kept) = mpsc::channel();
        let _stopper = primary.serve(move |_| {
            let (reply, replied) = mpsc::channel();
            keep.send(reply).unwrap();
            replied
        });
        let started = Instant::now();
        assert!(matches!(
            claim_with(&dir, &request(&["/x/a.md"]), quick()),
            Err(ClaimError::Unanswered(_))
        ));
        assert!(started.elapsed() >= Duration::from_millis(300));
        drop(kept);
    }

    #[test]
    fn a_server_that_stops_but_never_goes_is_an_error() {
        let (_base, dir) = folder();
        let Claim::Primary(primary) = claim_with(&dir, &request(&[]), quick()).unwrap() else {
            panic!("the first claim should serve");
        };
        // The app quits: the request waiting for it is answered "retry", and the
        // process goes (its lock with it) a moment later.
        let (keep, kept) = mpsc::channel();
        let stopper = primary.serve(move |_| {
            let (reply, replied) = mpsc::channel();
            keep.send(reply).unwrap();
            replied
        });
        let quitting = std::thread::spawn(move || {
            let _waiting = kept.recv().unwrap();
            stopper.stop();
        });
        let claimed = claim_with(&dir, &request(&["/x/a.md"]), quick());
        quitting.join().unwrap();
        assert!(
            matches!(claimed, Err(ClaimError::Unanswered(_))),
            "the lock is still held by the stopped server"
        );
    }

    #[test]
    fn a_retry_ends_with_serving_once_the_lock_is_free() {
        let (_base, dir) = folder();
        let Claim::Primary(primary) = claim_with(&dir, &request(&[]), quick()).unwrap() else {
            panic!("the first claim should serve");
        };
        let lock = primary.lock.try_clone().unwrap();
        let stopper = primary.serve(|_| mpsc::channel().1);
        stopper.stop();
        // The stopped server answers "retry" until its process ends and frees the lock.
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            lock.unlock().unwrap();
        });
        let claimed = claim_with(&dir, &request(&["/x/a.md"]), quick()).unwrap();
        release.join().unwrap();
        assert!(matches!(claimed, Claim::Primary(_)));
    }

    #[test]
    fn a_server_that_ends_without_answering_is_replaced() {
        use std::os::unix::fs::OpenOptionsExt as _;
        let (_base, dir) = folder();
        prepare_dir(&dir).unwrap();
        // A server process that reads the request, then exits before replying: the
        // connection closes, and a moment later the kernel frees its lock.
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(dir.join(LOCK_FILE))
            .unwrap();
        lock.try_lock().unwrap();
        let listener = UnixListener::bind(dir.join(SOCKET_FILE)).unwrap();
        let ending = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            drop(stream);
            std::thread::sleep(Duration::from_millis(100));
            drop(lock);
        });
        let claimed = claim_with(&dir, &request(&["/x/a.md"]), quick());
        ending.join().unwrap();
        match claimed {
            Ok(Claim::Primary(_)) => {}
            Ok(Claim::Forwarded) => panic!("nobody opened the files"),
            Err(error) => panic!("it was not replaced: {error:?}"),
        }
    }

    #[test]
    fn a_failed_open_is_an_error() {
        let (_base, dir) = folder();
        let Claim::Primary(primary) = claim_with(&dir, &request(&[]), quick()).unwrap() else {
            panic!("the first claim should serve");
        };
        let _stopper = primary.serve(|_| {
            let (reply, replied) = mpsc::channel();
            reply.send(Reply::Failed("no such file".into())).unwrap();
            replied
        });
        assert!(matches!(
            claim_with(&dir, &request(&["/x/a.md"]), quick()),
            Err(ClaimError::Failed(said)) if said == "no such file"
        ));
    }

    #[test]
    fn an_oversized_request_is_refused_before_sending() {
        let (_base, dir) = folder();
        let long = format!("/{}", "x".repeat(4096));
        let paths = vec![PathBuf::from(long); 300];
        let oversized = Request { theme: None, paths };
        assert!(matches!(
            claim_with(&dir, &oversized, quick()),
            Err(ClaimError::TooLarge)
        ));
    }

    #[test]
    fn a_crashed_server_leaves_nothing_in_the_way() {
        let (_base, dir) = folder();
        prepare_dir(&dir).unwrap();
        drop(UnixListener::bind(dir.join(SOCKET_FILE)).unwrap());
        assert!(matches!(
            claim_with(&dir, &request(&[]), quick()).unwrap(),
            Claim::Primary(_)
        ));
    }

    #[test]
    fn only_a_socket_is_replaced() {
        let (_base, dir) = folder();
        prepare_dir(&dir).unwrap();
        fs::write(dir.join(SOCKET_FILE), "not a socket").unwrap();
        assert!(matches!(
            claim_with(&dir, &request(&[]), quick()),
            Err(ClaimError::Setup(_))
        ));
        assert_eq!(fs::read(dir.join(SOCKET_FILE)).unwrap(), b"not a socket");
    }

    #[test]
    fn simultaneous_starts_elect_one_server() {
        let (_base, dir) = folder();
        let starts: Vec<_> = (0..4)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    match claim_with(&dir, &request(&["/x/a.md"]), quick()) {
                        Ok(Claim::Primary(primary)) => {
                            let _served = serve_opening(primary);
                            std::thread::sleep(Duration::from_millis(500));
                            "primary"
                        }
                        Ok(Claim::Forwarded) => "forwarded",
                        Err(_) => "error",
                    }
                })
            })
            .collect();
        let mut roles: Vec<_> = starts
            .into_iter()
            .map(|start| start.join().unwrap())
            .collect();
        roles.sort();
        assert_eq!(
            roles,
            vec!["forwarded", "forwarded", "forwarded", "primary"]
        );
    }
}
