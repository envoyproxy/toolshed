pub mod file;
pub mod http;
pub mod listening;
pub mod process;
pub mod stream;
pub mod tcp;
pub mod tls;
pub mod unix;

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// What a probe may reach, and for how long.
#[derive(Clone, Copy)]
pub struct Context {
    pub allow_remote: bool,
    pub deadline: Instant,
}

impl Context {
    pub fn new(allow_remote: bool, timeout: Duration) -> Self {
        let now = Instant::now();
        Self {
            allow_remote,
            // A timeout too long to add is as good as none: a day will do.
            deadline: now
                .checked_add(timeout)
                .unwrap_or(now + Duration::from_secs(86400)),
        }
    }

    /// Time left, or an error once the deadline has passed.
    pub fn remaining(&self) -> Result<Duration, String> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| "timed out".to_string())
    }
}

/// A limit to how many blocking calls may be under way at once, counting
/// those given up on and still not back. Each has a thread to itself.
struct Limit {
    out: AtomicUsize,
    most: usize,
}

/// How many blocking calls probes may have under way between them.
pub(crate) const MAX_BLOCKED: usize = 64;

static BLOCKED: Limit = Limit {
    out: AtomicUsize::new(0),
    most: MAX_BLOCKED,
};

impl Limit {
    fn take(&self) -> bool {
        let mut out = self.out.load(Ordering::Relaxed);
        while out < self.most {
            let taken = out + 1;
            match self
                .out
                .compare_exchange_weak(out, taken, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(now) => out = now,
            }
        }
        false
    }

    fn give_back(&self) {
        self.out.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Run a blocking call that has no timeout of its own, giving up on it once
/// the deadline passes. An abandoned call is left to finish (or not) on its
/// own thread, which ends with the process. So that a run of calls that
/// never come back cannot take a thread each without end, there is a limit
/// to how many may be out at once, and past it the answer is that nobody
/// can say.
pub fn within<T, F>(ctx: &Context, call: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    limited(&BLOCKED, ctx, call)
}

fn limited<T, F>(limit: &'static Limit, ctx: &Context, call: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    ctx.remaining()?;
    if !limit.take() {
        return Err("too many probes have not come back".to_string());
    }
    let (tx, rx) = mpsc::channel();
    // Given back when the call is done, however it comes to be done.
    struct Place(&'static Limit);
    impl Drop for Place {
        fn drop(&mut self) {
            self.0.give_back();
        }
    }
    let place = Place(limit);
    let started = thread::Builder::new().spawn(move || {
        let result = call();
        drop(place);
        let _ = tx.send(result);
    });
    if let Err(e) = started {
        return Err(format!("cannot start a thread: {e}"));
    }
    // What is left is asked again now: starting the thread took some of it.
    // (Out of time already, the call still goes on, and gives its place
    // back when it is done.)
    let remaining = ctx.remaining()?;
    rx.recv_timeout(remaining).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => "timed out".to_string(),
        // The call ended without an answer: it can only have panicked.
        mpsc::RecvTimeoutError::Disconnected => "probe failed unexpectedly".to_string(),
    })
}

/// Check a path a probe is given. Relative to wherever the caller happens
/// to be would be theirs to choose, and a NUL is no part of any path.
pub fn absolute(path: &std::path::Path, what: &str) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
        return Err(format!("{what} must be an absolute path"));
    }
    Ok(())
}

/// Why a probe did not pass. The reason never includes anything read from a
/// probed target beyond a status code.
#[derive(Clone, Debug)]
pub struct Failure {
    pub reason: String,
    /// Whether the probe established that the answer is no. Otherwise it
    /// could not tell: it timed out, was refused permission, and so on.
    /// The difference matters to `not`, which must not make a pass of it.
    pub known: bool,
}

impl Failure {
    /// The probe looked, and the answer is no.
    pub fn no(reason: impl Into<String>) -> Failure {
        Failure {
            reason: reason.into(),
            known: true,
        }
    }
}

/// Anything else that goes wrong leaves the question open.
impl From<String> for Failure {
    fn from(reason: String) -> Failure {
        Failure {
            reason,
            known: false,
        }
    }
}

impl From<&str> for Failure {
    fn from(reason: &str) -> Failure {
        reason.to_string().into()
    }
}

impl std::ops::Deref for Failure {
    type Target = str;

    fn deref(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

/// Failures are the same if they say the same and are as sure of it.
impl PartialEq for Failure {
    fn eq(&self, other: &Failure) -> bool {
        self.reason == other.reason && self.known == other.known
    }
}

impl PartialEq<&str> for Failure {
    fn eq(&self, other: &&str) -> bool {
        self.reason == *other
    }
}

impl PartialEq<String> for Failure {
    fn eq(&self, other: &String) -> bool {
        self.reason == *other
    }
}

pub type Outcome = Result<(), Failure>;

#[derive(Debug)]
pub enum Probe {
    Process(process::Process),
    File(file::File),
    Tcp(tcp::Tcp),
    Unix(unix::Unix),
    Http(http::Http),
    Listening(listening::Listening),
    Tls(tls::Tls),
}

impl Probe {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Probe::Process(p) => p.validate(),
            Probe::File(p) => p.validate(),
            Probe::Tcp(p) => p.validate(),
            Probe::Unix(p) => p.validate(),
            Probe::Http(p) => p.validate(),
            Probe::Listening(p) => p.validate(),
            Probe::Tls(p) => p.validate(),
        }
    }

    pub fn run(&self, ctx: &Context) -> Outcome {
        match self {
            // Reading /proc, a pidfile or file metadata can block (a FIFO
            // for a pidfile, a dead network mount), with no timeout to set.
            Probe::Process(p) => {
                let p = p.clone();
                within(ctx, move || p.run())?
            }
            Probe::File(p) => {
                let p = p.clone();
                within(ctx, move || p.run())?
            }
            Probe::Tcp(p) => p.run(ctx),
            Probe::Unix(p) => p.run(ctx),
            Probe::Http(p) => p.run(ctx),
            Probe::Listening(p) => {
                let p = p.clone();
                within(ctx, move || p.run())?
            }
            Probe::Tls(p) => p.run(ctx),
        }
    }
}

impl fmt::Display for Probe {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Probe::Process(p) => p.fmt(f),
            Probe::File(p) => p.fmt(f),
            Probe::Tcp(p) => p.fmt(f),
            Probe::Unix(p) => p.fmt(f),
            Probe::Http(p) => p.fmt(f),
            Probe::Listening(p) => p.fmt(f),
            Probe::Tls(p) => p.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use tempfile::TempDir;

    #[test]
    fn an_unrepresentable_timeout_does_not_panic() {
        let ctx = Context::new(false, Duration::MAX);
        assert!(ctx.remaining().unwrap() > Duration::from_secs(3600));
    }

    #[test]
    fn calls_that_never_come_back_are_limited() {
        // A limit of its own: the one probes share is in use by the tests
        // running alongside this.
        static LIMIT: Limit = Limit {
            out: AtomicUsize::new(0),
            most: 4,
        };
        let (release, held) = mpsc::channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        let stuck = || {
            let held = held.clone();
            // Long enough that it is the call that is late, and not this
            // getting to it, however busy the machine.
            let ctx = Context::new(false, Duration::from_millis(100));
            limited(&LIMIT, &ctx, move || {
                let _ = held.lock().unwrap().recv();
            })
        };
        // Each outlives its deadline, and keeps its place.
        for _ in 0..4 {
            assert_eq!(stuck(), Err("timed out".to_string()));
        }
        assert_eq!(
            stuck(),
            Err("too many probes have not come back".to_string())
        );
        // Once they are back there is room again.
        drop(release);
        let ctx = Context::new(false, Duration::from_secs(5));
        let mut again = limited(&LIMIT, &ctx, || 7);
        for _ in 0..500 {
            if again.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
            again = limited(&LIMIT, &ctx, || 7);
        }
        assert_eq!(again, Ok(7));
        // An expired deadline does not take a place.
        let expired = Context::new(false, Duration::ZERO);
        assert_eq!(
            limited(&LIMIT, &expired, || 7),
            Err("timed out".to_string())
        );
        for _ in 0..500 {
            if LIMIT.out.load(Ordering::Relaxed) == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(LIMIT.out.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_call_that_panics_gives_its_place_back() {
        static LIMIT: Limit = Limit {
            out: AtomicUsize::new(0),
            most: 1,
        };
        let ctx = Context::new(false, Duration::from_secs(5));
        let failed: Result<(), String> = limited(&LIMIT, &ctx, || panic!("as a probe might"));
        assert_eq!(failed, Err("probe failed unexpectedly".to_string()));
        for _ in 0..500 {
            if LIMIT.out.load(Ordering::Relaxed) == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(limited(&LIMIT, &ctx, || 7), Ok(7));
    }

    #[test]
    fn process_and_file_probes_honour_the_timeout() {
        let dir = TempDir::new().unwrap();
        let fifo = dir.path().join("pidfile");
        let cpath = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: cpath is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);

        // Reading a FIFO that nothing writes to blocks for ever.
        let probe = Probe::Process(process::Process {
            pidfile: Some(fifo.clone()),
            ..Default::default()
        });
        let ctx = Context::new(false, Duration::from_millis(100));
        assert_eq!(probe.run(&ctx), Err("timed out".into()));

        let file: file::File =
            serde_yaml::from_str(&format!("{{path: {}, type: fifo}}", fifo.display())).unwrap();
        let ctx = Context::new(false, Duration::from_secs(2));
        assert_eq!(Probe::File(file).run(&ctx), Ok(()));
    }
}
