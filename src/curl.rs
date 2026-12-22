//! The user's `curl`, as everything that downloads runs it (`soundfont.rs`, `update.rs`, `web.rs`):
//! held to the protocols it is given, redirections included, and killed with Gamme. [`read`] keeps
//! what it gives in memory, bounded, and stops when asked.

use std::io::{self, Read as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Only `https`, for the address and for where it redirects.
pub const HTTPS: &str = "=https";

/// The most kept of what `curl` says on its error output.
const MOST_SAID: u64 = 64 << 10;

/// `curl`, quiet but for its errors, held to `protocols`. `first` are the options that come before
/// all others: `-q` is only heeded there.
pub fn command(first: &[&str], protocols: &str) -> Command {
    let mut command = Command::new("curl");
    command
        .args(first)
        .args(["--silent", "--show-error"])
        .args(["--proto", protocols, "--proto-redir", protocols])
        .stdin(Stdio::null());
    die_with_parent(&mut command);
    command
}

/// Makes `command`'s child die when the thread that starts it does (the app closing, a crash):
/// a download or an unpacking must not outlive Gamme.
pub fn die_with_parent(command: &mut Command) {
    // SAFETY: `prctl` is async-signal-safe and touches no memory of this process.
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// What a `curl` that ended gave.
pub struct Reply {
    pub status: ExitStatus,
    pub body: Vec<u8>,
    /// Its error output.
    pub said: String,
}

/// Why it was not let to its end.
#[derive(Debug)]
pub enum Stop {
    Cancelled,
    /// It gave more than it may.
    TooLarge,
    /// It could not be run.
    Failed(String),
}

/// Runs `command`, and keeps the `most` bytes it may give in memory. It is killed when `cancelled`
/// says so, or past `most`; `received` is told how much came. Blocking.
pub fn read(
    mut command: Command,
    most: u64,
    cancelled: impl Fn() -> bool,
    received: impl Fn(u64),
) -> Result<Reply, Stop> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Stop::Failed(format!("cannot run curl: {error}")))?;
    let (Some(mut out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        unreachable!("both are piped");
    };
    // Each pipe has a thread: a link that stalls does not hold a cancel back, and an error output
    // nobody reads does not stall `curl`.
    let (send, chunks) = mpsc::sync_channel::<Vec<u8>>(16);
    std::thread::spawn(move || {
        let mut buffer = vec![0; 64 << 10];
        loop {
            match out.read(&mut buffer) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if send.send(buffer[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let said = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = err.take(MOST_SAID).read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    });
    let mut body = Vec::new();
    let stopped = loop {
        if cancelled() {
            break Some(Stop::Cancelled);
        }
        match chunks.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => {
                body.extend_from_slice(&chunk);
                if body.len() as u64 > most {
                    break Some(Stop::TooLarge);
                }
                received(body.len() as u64);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break None,
        }
    };
    if let Some(why) = stopped {
        let _ = child.kill();
        let _ = child.wait();
        return Err(why);
    }
    let status = child
        .wait()
        .map_err(|error| Stop::Failed(error.to_string()))?;
    Ok(Reply {
        status,
        body,
        said: said.join().unwrap_or_default(),
    })
}
