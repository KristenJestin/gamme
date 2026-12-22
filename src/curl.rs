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
    let gamme = std::process::id();
    // SAFETY: these are system calls, async-signal-safe, and touch no memory of this process.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                return Err(io::Error::last_os_error());
            }
            // A parent that died between the fork and the call above sends no signal: the child is
            // another's by now. One that dies from here on sends it. Nobody is left to read an
            // error, so the child just ends.
            if libc::getppid() as u32 != gamme {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

/// Keeps `command`'s child from making any file larger than `most` bytes: past them its writes
/// fail, whatever it was told to fetch and however fast it comes.
pub fn write_at_most(command: &mut Command, most: u64) {
    // SAFETY: as in `die_with_parent`; `limit` is the child's own.
    unsafe {
        command.pre_exec(move || {
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) == -1 {
                return Err(io::Error::last_os_error());
            }
            limit.rlim_cur = limit.rlim_max.min(most);
            // Without the signal, which would kill it with no word, the write says it failed.
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) == -1
                || libc::signal(libc::SIGXFSZ, libc::SIG_IGN) == libc::SIG_ERR
            {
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

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};

    use super::*;

    /// Says to the test below that it is run again as the program that dies.
    const DIES: &str = "GAMME_TEST_DIES";

    /// Starts a child held between its fork and what makes it die with its parent, until that parent
    /// is dead: the moment a kill would have to fall on.
    fn start_a_child_and_wait() {
        let parent = std::process::id();
        let mut command = Command::new("sleep");
        command.arg("30").stdin(Stdio::null());
        // SAFETY: system calls only, on nothing but a constant.
        unsafe {
            command.pre_exec(move || {
                libc::write(1, b"started\n".as_ptr().cast(), 8);
                while libc::getppid() as u32 == parent {
                    libc::usleep(1_000);
                }
                Ok(())
            });
        }
        die_with_parent(&mut command);
        let _ = command.status();
    }

    #[test]
    fn a_child_whose_parent_dies_as_it_starts_does_not_run() {
        if std::env::var_os(DIES).is_some() {
            return start_a_child_and_wait();
        }
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "curl::tests::a_child_whose_parent_dies_as_it_starts_does_not_run",
                "--nocapture",
            ])
            .env(DIES, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(parent.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("started") {
            line.clear();
            assert_ne!(out.read_line(&mut line).unwrap(), 0, "no child was started");
        }
        parent.kill().unwrap();
        parent.wait().unwrap();
        // The child holds the output too: it ends when the child does.
        let (send, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = out.read_to_end(&mut Vec::new());
            send.send(()).ok();
        });
        assert!(
            ended.recv_timeout(Duration::from_secs(10)).is_ok(),
            "the child runs on without its parent"
        );
    }
}
