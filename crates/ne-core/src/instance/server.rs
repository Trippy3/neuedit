//! The serving side: answer each request once the app has opened its files.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::protocol::{MAX_REQUEST, Reply, Request, decode};

/// This process serves: it holds the lock and listens on the socket.
pub struct Primary {
    pub(super) lock: File,
    pub(super) listener: UnixListener,
}

/// Tells the serving thread that the app is quitting: every request from then on, and
/// any still waiting for the app, is answered [`Reply::Retry`].
#[derive(Clone)]
pub struct Stopper(Arc<AtomicBool>);

impl Stopper {
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    fn stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Primary {
    /// Serve requests on a thread. `on_request` hands a request to the app and returns
    /// where its reply will come from; the sender answers once the files are open.
    pub fn serve(
        self,
        on_request: impl Fn(Request) -> mpsc::Receiver<Reply> + Send + 'static,
    ) -> Stopper {
        let Primary { lock, listener } = self;
        let stopper = Stopper(Arc::new(AtomicBool::new(false)));
        let stopped = stopper.clone();
        std::thread::Builder::new()
            .name("ne-instance".into())
            .spawn(move || {
                // Held for as long as this process serves.
                let _lock = lock;
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut bytes = Vec::new();
                    if (&mut stream)
                        .take(MAX_REQUEST as u64 + 1)
                        .read_to_end(&mut bytes)
                        .is_err()
                    {
                        continue;
                    }
                    let reply = if stopped.stopped() {
                        Reply::Retry
                    } else {
                        match decode(&bytes) {
                            Ok(request) => wait(&on_request(request), &stopped),
                            Err(error) => {
                                eprintln!("ignored a request from another neuedit: {error}");
                                continue;
                            }
                        }
                    };
                    let _ = stream.write_all(&reply.bytes());
                }
            })
            .expect("the instance thread starts");
        stopper
    }
}

/// The app's reply; `Retry` if the app quits (or drops the request) first.
fn wait(replied: &mpsc::Receiver<Reply>, stopper: &Stopper) -> Reply {
    loop {
        match replied.recv_timeout(Duration::from_millis(20)) {
            Ok(reply) => return reply,
            Err(mpsc::RecvTimeoutError::Timeout) if !stopper.stopped() => {}
            Err(_) => return Reply::Retry,
        }
    }
}
