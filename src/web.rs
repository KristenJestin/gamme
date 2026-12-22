//! Files fetched from an address the player typed, or that a list from outside names: never
//! trusted.
//!
//! - **Only `https`**, for the address and for every redirect, [`REDIRECTS`] of them at most.
//! - **Never a machine of the player's own network**: each host is resolved here, every address it
//!   gives must be a public one, and `curl` is held to those (`--resolve`), so that a name cannot
//!   say one thing when it is checked and another when it is used. The redirects are followed here,
//!   not by `curl`, for each to be checked the same way.
//! - **Bounded**: in bytes, whatever the server announces, and in time.
//! - **In memory**: nothing is written, so an interrupted download leaves nothing behind.
//!
//! It runs the user's `curl` (`curl.rs`), but without their `~/.curlrc` nor their
//! proxy: either could send a request where the check above did not look.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use gpui_kit::BackgroundExecutor;
use url::{Host, Url};

use crate::curl::{self, HTTPS, Stop};

/// The most redirects followed for one file.
const REDIRECTS: usize = 5;

/// How long a name may take to be resolved.
const RESOLVING: Duration = Duration::from_secs(10);

/// How long a file may take to come, redirects included.
const COMING: Duration = Duration::from_secs(600);

/// The least a body may weigh whatever the file's own limit: a redirect and a refusal have one too.
const SMALL: u64 = 64 * 1024;

/// What `curl` says of the request, on its error output, after this mark.
const MARK: &str = "gamme-said ";

/// The way to stop a download from another thread; clones are the same one.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.0.load(Relaxed)
    }
}

/// Why a file did not come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    /// Nobody at the address, no network, or an answer cut short: what `curl` said of it.
    NoAnswer(String),
    /// The server answered that it does not give the file: its HTTP status.
    Refused(u16),
    /// The address, or one it redirects to, is not `https` or not a public one.
    NotAllowed(&'static str),
    /// The file is larger than it may be.
    TooLarge,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => f.write_str("the download was stopped"),
            Error::NoAnswer(_) => f.write_str("the address does not answer"),
            Error::Refused(404) => f.write_str("there is nothing at this address"),
            Error::Refused(status) => write!(f, "the server refused (HTTP {status})"),
            Error::NotAllowed(why) => f.write_str(why),
            Error::TooLarge => f.write_str("the file is larger than it should be"),
        }
    }
}

impl std::error::Error for Error {}

const NOT_HTTPS: &str = "the address leads to one that is not https";
const NOT_PUBLIC: &str = "the address leads to a private network";
const NOT_PLAIN: &str = "the address is not one Gamme can use";

#[cfg(test)]
thread_local! {
    /// Whether [`apart`] does in this test as it does in the window.
    pub static APART: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs what waits for the network on a thread of its own: the window's background threads are few,
/// one per core, and slow servers would keep them from all else.
pub async fn apart<T: Send + 'static>(
    executor: BackgroundExecutor,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    // The tests' executor only waits for the work it runs itself, unless a test says it waits.
    #[cfg(test)]
    let along = !APART.get();
    #[cfg(not(test))]
    let along = false;
    if along {
        return executor.spawn(async move { work() }).await;
    }
    let (send, done) = async_channel::bounded(1);
    std::thread::spawn(move || {
        send.try_send(work()).ok();
    });
    done.recv().await.expect("the work gives its result")
}

/// What the network does for the repositories; a fake in their tests.
pub trait Web: Send + Sync {
    /// The file at `url`, of `most` bytes at most. Blocking.
    fn get(&self, url: &Url, most: u64, cancel: &Cancel) -> Result<Vec<u8>, Error>;
}

/// The user's `curl`.
#[derive(Default)]
pub struct Curl {
    /// The one address let through though it is neither `https` nor public: the server of a test.
    exempt: Option<SocketAddr>,
}

/// Whether anyone on the internet has this address: not this machine, its network, nor a range
/// kept for something else.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        // The addresses a provider shares among its customers.
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b))
        // Multicast, reserved, broadcast.
        || a >= 224)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let parts = ip.segments();
    let last_v4 = || {
        let [.., a, b, c, d] = ip.octets();
        Ipv4Addr::new(a, b, c, d)
    };
    if let Some(ip) = ip.to_ipv4_mapped() {
        return is_public_v4(ip);
    }
    // NAT64: a network with no IPv4 gives a name that has only that an address made of it.
    if parts[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_public_v4(last_v4());
    }
    // What is given out today is in 2000::/3; in it, not the tunnels (Teredo and the other special
    // uses of 2001::/23, 6to4), which hold an IPv4 address of their own, nor the documentation's.
    (parts[0] & 0xe000) == 0x2000
        && !(parts[0] == 0x2001 && parts[1] < 0x200)
        && !(parts[0] == 0x2001 && parts[1] == 0xdb8)
        && parts[0] != 0x2002
        && !(parts[0] == 0x3fff && parts[1] < 0x1000)
}

/// Whether `host` is written with letters, digits, dots and dashes only, a letter or a digit first
/// and no dot last: `curl --resolve` gives a meaning of its own to other marks, and would then
/// look the name up itself.
fn is_plain(host: &str) -> bool {
    host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !host.ends_with('.')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// The addresses of `host`. The system's resolver cannot be stopped: a thread waits for it, and is
/// left to it after [`RESOLVING`], or when the download is stopped.
fn resolve(host: &str, port: u16, cancel: &Cancel) -> Result<Vec<IpAddr>, Error> {
    let (send, answer) = mpsc::channel();
    let name = host.to_owned();
    std::thread::spawn(move || {
        let found = (name.as_str(), port)
            .to_socket_addrs()
            .map(|all| all.map(|address| address.ip()).collect());
        send.send(found).ok();
    });
    let until = Instant::now() + RESOLVING;
    loop {
        match answer.recv_timeout(Duration::from_millis(50)) {
            Ok(found) => return found.map_err(|error| Error::NoAnswer(error.to_string())),
            Err(RecvTimeoutError::Timeout) if cancel.cancelled() => return Err(Error::Cancelled),
            Err(RecvTimeoutError::Timeout) if Instant::now() < until => {}
            Err(_) => return Err(Error::NoAnswer("the name is not resolved in time".into())),
        }
    }
}

/// What one request gave.
enum Answer {
    File(Vec<u8>),
    Redirect(Url),
}

impl Curl {
    /// The addresses `url` may be asked at, all of them public.
    fn vet(&self, url: &Url, cancel: &Cancel) -> Result<Vec<IpAddr>, Error> {
        let port = url.port_or_known_default().unwrap_or(443);
        let literal = match url.host() {
            Some(Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            _ => None,
        };
        if let (Some(ip), Some(exempt)) = (literal, self.exempt)
            && SocketAddr::new(ip, port) == exempt
        {
            return Ok(vec![ip]);
        }
        if url.scheme() != "https" {
            return Err(Error::NotAllowed(NOT_HTTPS));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::NotAllowed(NOT_PLAIN));
        }
        let ips = match (literal, url.host_str()) {
            (Some(ip), _) => vec![ip],
            (None, Some(host)) if is_plain(host) => resolve(host, port, cancel)?,
            _ => return Err(Error::NotAllowed(NOT_PLAIN)),
        };
        if ips.is_empty() {
            return Err(Error::NoAnswer("the name has no address".into()));
        }
        // One private address among public ones is refused too: `curl` could take that one.
        if !ips.iter().copied().all(is_public) {
            return Err(Error::NotAllowed(NOT_PUBLIC));
        }
        Ok(ips)
    }

    /// One request, given up on at `until`.
    fn ask(&self, url: &Url, most: u64, until: Instant, cancel: &Cancel) -> Result<Answer, Error> {
        let ips = self.vet(url, cancel)?;
        let left = until.saturating_duration_since(Instant::now()).as_secs();
        // To `curl`, 0 is no limit.
        if left == 0 {
            return Err(Error::NoAnswer("it took too long".into()));
        }
        let bound = most.max(SMALL);
        let protocols = match self.exempt {
            Some(_) => "=http,https",
            None => HTTPS,
        };
        let mut command = curl::command(&["-q"], protocols);
        command
            .args(["--globoff", "--noproxy", "*"])
            .args(["--connect-timeout", "10", "--max-time", &left.to_string()])
            // Under 1 KiB/s for 20 seconds, nobody is there any more.
            .args(["--speed-limit", "1024", "--speed-time", "20"])
            .args(["--max-filesize", &bound.to_string()]);
        if let Some(Host::Domain(host)) = url.host() {
            let port = url.port_or_known_default().unwrap_or(443);
            let ips: Vec<_> = ips
                .iter()
                .map(|ip| match ip {
                    IpAddr::V4(ip) => ip.to_string(),
                    IpAddr::V6(ip) => format!("[{ip}]"),
                })
                .collect();
            command.args(["--resolve", &format!("{host}:{port}:{}", ips.join(","))]);
        }
        command
            .arg("--write-out")
            .arg(format!(
                "%{{stderr}}\n{MARK}%{{http_code}} %{{remote_ip}} %{{redirect_url}}\n"
            ))
            .args(["--", url.as_str()]);
        let curl::Reply { status, body, said } =
            curl::read(command, bound, || cancel.cancelled(), |_| {}).map_err(
                |stop| match stop {
                    Stop::Cancelled => Error::Cancelled,
                    Stop::TooLarge => Error::TooLarge,
                    Stop::Failed(why) => Error::NoAnswer(why),
                },
            )?;
        // 63: the size the server announces is over the limit.
        if status.code() == Some(63) {
            return Err(Error::TooLarge);
        }
        if !status.success() {
            let why = said.lines().find(|line| line.starts_with("curl:"));
            return Err(Error::NoAnswer(why.unwrap_or("curl failed").to_owned()));
        }
        let mut facts = said
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(MARK))
            .unwrap_or_default()
            .splitn(3, ' ');
        let code: u16 = facts.next().and_then(|code| code.parse().ok()).unwrap_or(0);
        let asked: Option<IpAddr> = facts.next().and_then(|ip| ip.parse().ok());
        // `--resolve` held it to these; what came from elsewhere is not looked at.
        if !asked.is_some_and(|ip| ips.contains(&ip)) {
            return Err(Error::NotAllowed(NOT_PUBLIC));
        }
        match code {
            200 if body.len() as u64 > most => Err(Error::TooLarge),
            200 => Ok(Answer::File(body)),
            301 | 302 | 303 | 307 | 308 => facts
                .next()
                .and_then(|to| Url::parse(to.trim()).ok())
                .map(Answer::Redirect)
                .ok_or(Error::NotAllowed(NOT_PLAIN)),
            code => Err(Error::Refused(code)),
        }
    }
}

impl Web for Curl {
    fn get(&self, url: &Url, most: u64, cancel: &Cancel) -> Result<Vec<u8>, Error> {
        let mut url = url.clone();
        let until = Instant::now() + COMING;
        for _ in 0..=REDIRECTS {
            match self.ask(&url, most, until, cancel)? {
                Answer::File(body) => return Ok(body),
                Answer::Redirect(to) => url = to,
            }
        }
        Err(Error::NotAllowed("the address redirects too many times"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::time::Instant;

    use super::*;

    /// A server on this machine, which gives each path the raw answer `answer` makes of it; its
    /// address, and a `curl` that may ask it.
    fn server(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> (String, Curl) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().and_then(Result::ok).unwrap_or_default();
                while lines
                    .next()
                    .and_then(Result::ok)
                    .is_some_and(|line| !line.is_empty())
                {}
                let path = first.split(' ').nth(1).unwrap_or("/").to_owned();
                let _ = stream.write_all(&answer(&path));
            }
        });
        let curl = Curl {
            exempt: Some(address),
        };
        (format!("http://{address}"), curl)
    }

    fn whole(body: &[u8]) -> Vec<u8> {
        let mut answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend(body);
        answer
    }

    fn redirect(to: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes()
    }

    fn get(curl: &Curl, url: &str, most: u64) -> Result<Vec<u8>, Error> {
        curl.get(&Url::parse(url).unwrap(), most, &Cancel::default())
    }

    #[test]
    fn a_file_comes_whole_through_a_redirect() {
        let (at, curl) = server(|path| match path {
            "/old" => redirect("/new"),
            "/new" => whole(b"a score"),
            _ => {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            }
        });
        assert_eq!(get(&curl, &format!("{at}/old"), 100).unwrap(), b"a score");
        assert_eq!(
            get(&curl, &format!("{at}/none"), 100),
            Err(Error::Refused(404))
        );
    }

    #[test]
    fn a_redirect_goes_neither_to_http_nor_to_a_private_address() {
        let (at, curl) = server(|path| match path {
            "/http" => redirect("http://192.0.2.1/x"),
            "/file" => redirect("file:///etc/hostname"),
            "/here" => redirect("https://127.0.0.1:9/x"),
            "/mapped" => redirect("https://[::ffff:10.0.0.1]/x"),
            "/router" => redirect("https://192.168.1.1/x"),
            "/number" => redirect("https://2130706433/x"),
            _ => redirect("/again"),
        });
        for path in ["/http", "/file"] {
            assert_eq!(
                get(&curl, &format!("{at}{path}"), 100),
                Err(Error::NotAllowed(NOT_HTTPS)),
                "{path}"
            );
        }
        for path in ["/here", "/mapped", "/router", "/number"] {
            assert_eq!(
                get(&curl, &format!("{at}{path}"), 100),
                Err(Error::NotAllowed(NOT_PUBLIC)),
                "{path}"
            );
        }
        // One that goes round for ever ends.
        assert!(matches!(
            get(&curl, &format!("{at}/again"), 100),
            Err(Error::NotAllowed(_))
        ));
    }

    #[test]
    fn a_file_too_large_is_refused_whether_or_not_the_server_says_its_size() {
        let (at, curl) = server(|path| match path {
            "/said" => whole(&[7; 5_000]),
            _ => {
                let mut answer = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
                answer.extend(vec![7; 500_000]);
                answer
            }
        });
        for path in ["/said", "/unsaid"] {
            assert_eq!(
                get(&curl, &format!("{at}{path}"), 1_000),
                Err(Error::TooLarge),
                "{path}"
            );
        }
        assert_eq!(
            get(&curl, &format!("{at}/said"), 5_000).unwrap().len(),
            5_000
        );
    }

    #[test]
    fn an_answer_cut_short_and_nobody_there_are_no_answer() {
        let (at, curl) = server(|_| {
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhalf".to_vec()
        });
        assert!(matches!(
            get(&curl, &format!("{at}/cut"), 1_000),
            Err(Error::NoAnswer(_))
        ));
        // Nobody listens on this port.
        let gone: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let curl = Curl { exempt: Some(gone) };
        assert!(matches!(
            get(&curl, &format!("http://{gone}/"), 1_000),
            Err(Error::NoAnswer(_))
        ));
    }

    #[test]
    fn a_silent_server_does_not_keep_a_stop_waiting() {
        // It takes the call and never answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let curl = Curl {
            exempt: Some(address),
        };
        let cancel = Cancel::default();
        let stop = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            stop.cancel();
        });
        let from = Instant::now();
        let url = Url::parse(&format!("http://{address}/")).unwrap();
        assert_eq!(curl.get(&url, 100, &cancel), Err(Error::Cancelled));
        assert!(from.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_file_whose_time_is_over_is_not_asked_for() {
        let (at, curl) = server(|_| whole(b"a score"));
        let url = Url::parse(&at).unwrap();
        let over = curl.ask(&url, 100, Instant::now(), &Cancel::default());
        assert!(matches!(over, Err(Error::NoAnswer(_))));
    }

    #[test]
    fn without_a_test_only_https_to_a_public_address_is_asked() {
        let curl = Curl::default();
        for (url, why) in [
            ("http://93.184.215.14/", NOT_HTTPS),
            ("ftp://93.184.215.14/", NOT_HTTPS),
            ("https://127.0.0.1/", NOT_PUBLIC),
            ("https://[::1]/", NOT_PUBLIC),
            ("https://0x7f.1/", NOT_PUBLIC),
            // A name, which the machine itself resolves.
            ("https://localhost/", NOT_PUBLIC),
            ("https://name:word@93.184.215.14/", NOT_PLAIN),
            // `curl --resolve` would read these as an order of its own.
            ("https://-example.org/", NOT_PLAIN),
            ("https://example.org./", NOT_PLAIN),
        ] {
            let url = Url::parse(url).unwrap();
            assert_eq!(
                curl.vet(&url, &Cancel::default()),
                Err(Error::NotAllowed(why)),
                "{url}"
            );
        }
    }

    #[test]
    fn only_the_addresses_of_the_internet_are_public() {
        for ip in [
            "93.184.215.14",
            "1.1.1.1",
            "2606:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.0.1",
            "192.168.0.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:192.168.0.1",
            "64:ff9b::a00:1",
            "2001::1",
            "2001:db8::1",
            "2002:a00:1::",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
