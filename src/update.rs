//! `gamme update` (`docs/releases.md`, "Updating"): replaces this binary with the latest build of
//! a channel, its SHA-256 sum checked first. It follows `flottille update`.
//!
//! The window updates with the same code (`updates.rs`): [`Here::check`] looks for what a plain
//! `gamme update` would take, [`Here::install`] downloads it, checks its sum and puts it in place.
//! A window that is open goes on from the binary it was started from; the next start is the new one.
//!
//! The releases are read from GitHub's API with the user's own `curl` and unpacked with their
//! own `tar`, both spawned without a shell, as git is.

use std::collections::HashSet;
use std::fmt;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::curl::{HTTPS, Stop};
use crate::{config, desktop, paths};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The most an archive may weigh, whatever its release says: it is read in memory.
const MOST: u64 = 512 << 20;
/// The most an answer of the API, or a `.sha256`, may weigh.
const MOST_TEXT: u64 = 64 << 20;
/// The seconds such an answer may take, however slowly it comes.
const TEXT_TIME: &str = "300";
/// How long a build may take to say its version.
const STARTS_WITHIN: Duration = Duration::from_secs(20);
/// How long another update may take to put its build in place: more than `STARTS_WITHIN`, which it
/// may spend there.
const PLACED_WITHIN: Duration = Duration::from_secs(60);

/// The network did not answer: what a player offline sees. It says what `curl` said.
#[derive(Debug)]
pub struct Offline(String);

/// The archive received is not the one published.
#[derive(Debug)]
pub struct WrongSum(String);

/// The build received does not run on this machine; it says why.
#[derive(Debug)]
pub struct DoesNotStart(pub String);

/// The download, or the check, was cancelled.
#[derive(Debug)]
pub struct Cancelled;

/// Another channel was chosen since the build was found: it is not the one to install any more.
#[derive(Debug)]
pub struct ChannelChanged;

impl fmt::Display for Offline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for WrongSum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the SHA-256 sum of {} is not the one published: nothing was replaced",
            self.0
        )
    }
}

impl fmt::Display for DoesNotStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the new version does not start ({}): nothing was replaced",
            self.0
        )
    }
}

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("cancelled")
    }
}

impl fmt::Display for ChannelChanged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("another channel was chosen meanwhile")
    }
}

impl std::error::Error for Offline {}
impl std::error::Error for WrongSum {}
impl std::error::Error for DoesNotStart {}
impl std::error::Error for Cancelled {}
impl std::error::Error for ChannelChanged {}

/// A download or a check, seen and cancelled from another thread.
#[derive(Debug, Default)]
pub struct Watch {
    received: AtomicU64,
    cancelled: Arc<AtomicBool>,
}

impl Watch {
    /// How many bytes came.
    pub fn received(&self) -> u64 {
        self.received.load(Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }

    /// For what is read beside the download: cancelled with it, its bytes counted apart.
    fn beside(&self) -> Self {
        Self {
            received: AtomicU64::new(0),
            cancelled: self.cancelled.clone(),
        }
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
}

/// Where the releases are read: GitHub's API for the repository, or, for tests, what
/// `GAMME_RELEASES` names.
#[derive(Clone)]
struct Api(String);

impl Api {
    fn new() -> Self {
        Self(
            std::env::var("GAMME_RELEASES")
                .unwrap_or_else(|_| "https://api.github.com/repos/KristenJestin/gamme".into()),
        )
    }

    /// What `curl` may follow: https alone, redirections included, but for a tests' server.
    fn protocols(&self) -> &'static str {
        if self.0.starts_with("http://") {
            "=http,https"
        } else {
            HTTPS
        }
    }
}

/// The channel this binary was built on (`build.rs`); a local build updates from stable.
const CHANNEL: &str = env!("GAMME_CHANNEL");
/// The branch this was built from, which CI gives to every build (`dev` to a beta); empty for a
/// local one. `alpha_branch` says whether it names alphas.
const BRANCH: &str = env!("GAMME_BRANCH");
const NEEDS_BRANCH: &str = "the alpha channel needs --branch <name>";
/// This build's version alone, `0.3.0-beta.12`.
const VERSION: &str = env!("GAMME_VERSION_NUMBER");

/// What `gamme update` was asked.
#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub version: Option<Version>,
    pub force: bool,
}

pub const USAGE: &str = "usage: gamme update [--channel stable|beta|alpha] [--branch <name>]
                    [--version <X.Y.Z[-pre]>] [--force]

Replaces this binary with the channel's latest build: the one last chosen with --channel, else
the one this build was made on (a local build takes stable). beta takes the last beta, or the
latest stable release when it is above it. --branch goes with --channel alpha.
--version installs that release exactly, of any channel. --force installs the same version again,
or an older one.";

/// The arguments after `update`; an error says what is wrong with them.
pub fn parse(args: impl IntoIterator<Item = String>) -> std::result::Result<Request, String> {
    let mut request = Request::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--channel" => request.channel = Some(value("--channel")?),
            "--branch" => request.branch = Some(value("--branch")?),
            "--version" => request.version = Some(exact(&value("--version")?)?),
            "--force" => request.force = true,
            other => return Err(format!("unknown option {other} (see gamme update --help)")),
        }
    }
    if let Some(channel) = &request.channel
        && !["stable", "beta", "alpha"].contains(&channel.as_str())
    {
        return Err("the channel is stable, beta or alpha".into());
    }
    if request.version.is_some() && (request.channel.is_some() || request.branch.is_some()) {
        return Err(
            "--version names a release of any channel: it goes without --channel and --branch"
                .into(),
        );
    }
    if request.branch.is_some() && request.channel.as_deref() != Some("alpha") {
        return Err("--branch names an alpha: give it with --channel alpha".into());
    }
    Ok(request)
}

/// The channel last chosen with `--channel`, kept in the state folder (not a setting to edit: it
/// is Gamme's own memory). A plain `gamme update` follows it.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Choice {
    channel: Option<String>,
    branch: Option<String>,
}

/// Its file in the state folder.
const CHOICE: &str = "update-channel.json";

/// The remembered choice; none when there is no file, or one that is not ours to read.
fn remembered(state: &Path) -> Choice {
    remembered_for_sure(state).unwrap_or_default()
}

/// The same, but none for a file that is there and cannot be read: it may hold any choice.
fn remembered_for_sure(state: &Path) -> Option<Choice> {
    match std::fs::read(state.join(CHOICE)) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(_) => nothing_chosen(state).then(Choice::default),
    }
}

fn remember(state: &Path, choice: &Choice) -> Result<()> {
    config::write_private(state, CHOICE, &serde_json::to_vec(choice)?)?;
    Ok(())
}

/// Whether no choice is kept, for certain: one that cannot be read may be any.
fn nothing_chosen(state: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    std::fs::symlink_metadata(state.join(CHOICE))
        .is_err_and(|error| matches!(error.kind(), NotFound | NotADirectory))
}

/// The note that an update could not keep the beta channel, for the next start to say it. It is in
/// Gamme's data folder, as the state folder is the one that could not be written.
const LOST: &str = "update-channel-lost.json";

/// What the note says: the very file the update put in place. The same version installed again is
/// another file, of which the note says nothing. The device is left out: its number may change when
/// the machine starts again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stamp {
    inode: u64,
    /// When the file, its name included, last changed: an inode is used again.
    changed: (i64, i64),
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let file = std::fs::metadata(path).ok()?;
        Some(Self {
            inode: file.ino(),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}

/// Where the note is.
fn lost_note(data_home: &Path) -> PathBuf {
    data_home.join("gamme").join(LOST)
}

/// A channel was chosen, so none is lost any more. Another than beta that could not be kept is noted
/// in the note's place, `null`: beta is still followed, but its loss is no news to this player.
fn settle_lost(data_home: &Path, channel: &str, kept: bool) {
    let _ = std::fs::remove_file(lost_note(data_home));
    if !kept && channel != "beta" {
        // Best effort: where this cannot be written, the note of a loss hardly can.
        let _ = config::write_private(&data_home.join("gamme"), LOST, b"null");
    }
}

/// Whether a choice that could not be kept is noted there, or may be.
fn choice_noted(data_home: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::read(lost_note(data_home)) {
        Ok(note) => note == b"null",
        Err(error) => !matches!(error.kind(), NotFound | NotADirectory),
    }
}

/// Notes that the build at `binary` came from the beta channel, which could not be kept. Whoever
/// calls it holds the folder ([`hold`]).
fn note_lost(data_home: &Path, binary: &Path) {
    let noted = || -> Result<()> {
        let stamp = Stamp::of(binary).ok_or("the new version cannot be read")?;
        let folder = data_home.join("gamme");
        config::write_private(&folder, LOST, &serde_json::to_vec(&stamp)?)?;
        Ok(())
    };
    if let Err(error) = noted() {
        eprintln!("gamme: the next start will not say that the channel was lost: {error}");
    }
}

/// The channel followed, and for an alpha its branch.
#[derive(Clone, Debug, PartialEq)]
pub struct Following {
    pub channel: String,
    pub branch: Option<String>,
}

/// What is followed: what was asked, else the choice kept, else what the build was made on (`built`
/// and its `from`; a local build takes stable). An alpha without a branch follows the one it was
/// built from, which is then what is kept: another build does not know it.
fn followed(
    asked: (Option<String>, Option<String>),
    kept: &Choice,
    (built, from): (&str, &str),
) -> Following {
    let (channel, branch) = asked;
    let channel = channel
        .or(kept.channel.clone())
        .unwrap_or_else(|| match built {
            "beta" | "alpha" => built.to_owned(),
            _ => "stable".to_owned(),
        });
    let branch = branch
        .or_else(|| {
            kept.branch
                .clone()
                .filter(|_| kept.channel.as_deref() == Some(&channel))
        })
        .or_else(|| alpha_branch(built, from).map(str::to_owned))
        .filter(|_| channel == "alpha");
    Following { channel, branch }
}

pub fn run(request: Request) -> Result<ExitCode> {
    let Request {
        channel,
        branch,
        version: wanted,
        force,
    } = request;
    let api = &Api::new();
    let state = paths::state().ok_or("neither XDG_STATE_HOME nor HOME is set")?;
    let data_home = paths::data_home().ok_or("neither XDG_DATA_HOME nor HOME is set")?;
    // A version says nothing of the channel: it is neither read from nor written to the memory.
    let chosen = channel.is_some();
    let kept = remembered(&state);
    let Following { channel, branch } = followed((channel, branch), &kept, (CHANNEL, BRANCH));
    // A wrong use that `parse` cannot see: only the memory and the build know a branch.
    if chosen && channel == "alpha" && branch.is_none() {
        eprintln!("gamme: {NEEDS_BRANCH}");
        return Ok(ExitCode::from(2));
    }
    let binary = std::env::current_exe()?.canonicalize()?;
    let dir = binary.parent().ok_or("the binary has no folder")?;
    let launcher = Launcher::now(&data_home);
    // Another build put there meanwhile never has the same id: a process keeps the file it runs from.
    let running = file_id(Path::new("/proc/self/exe"));
    clear_leftovers(dir);
    if !chosen && wanted.is_none() && kept.channel.is_some() {
        match (channel.as_str(), branch.as_deref()) {
            ("alpha", Some(branch)) => println!(
                "Following the channel last chosen: alpha ({branch}); --channel beta goes back to dev's builds."
            ),
            _ => println!("Following the channel last chosen: {channel}."),
        }
    }
    let (url, size) = match &wanted {
        Some(version) => (exact_url(api, version)?, None),
        None => {
            let found = look(api, &channel, branch.as_deref(), &Watch::default())?;
            (found.url, found.size)
        }
    };
    let name = url.rsplit('/').next().unwrap_or_default().to_owned();
    // What the user asked for, to say it right when it is refused.
    let which = match &wanted {
        Some(_) => "",
        None => &channel,
    };
    let new = version_of(&name);
    let following = Following {
        channel: channel.clone(),
        branch: branch.clone(),
    };
    let asked = chosen.then(|| following.clone());
    // Neither a channel nor a version was asked for: it goes where it was going, unless that changed.
    let plain = !chosen && wanted.is_none();
    let switched =
        || plain && followed((None, None), &remembered(&state), (CHANNEL, BRANCH)) != following;
    // `install.sh` keeps no channel when its build says its own: that build is then what tells.
    let switched_by_its_build = || {
        plain
            && file_id(&binary) != running
            && remembered(&state).channel.is_none()
            && version_said(&binary)
                .ok()
                .and_then(|said| Version::parse(&said).ok())
                .is_some_and(|there| {
                    !gives(&following, &there) || leaves_beta(&following.channel, Some(&there))
                })
    };
    let stays_beta = plain && leaves_beta(&channel, new.as_ref());
    if let (Some(new), Ok(this)) = (&new, &Version::parse(VERSION)) {
        if new == this && !force {
            let held = hold(dir, &Watch::default())?;
            still_there(&binary)?;
            // Another build may have taken this one's place: the channel asked for puts it back, below.
            if !chosen || file_id(&binary) == running {
                println!("Gamme is already {this}: nothing to update (--force installs it again).");
                // The binary may have moved since the entry was written.
                if let Err(error) = desktop::follow(&data_home, &binary) {
                    eprintln!("gamme: the launcher entry was not updated: {error}");
                }
                if chosen || (stays_beta && !switched()) {
                    let kept = remember_choice(&state, &following);
                    if chosen {
                        settle_lost(&data_home, &following.channel, kept);
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            drop(held);
        }
        if new < this {
            if !force {
                return Err(if which.is_empty() {
                    format!("{new} is older than this {this}: --force goes back to it.")
                } else {
                    format!(
                        "{new} is the latest of {which}, but older than this {this}: --force goes to it."
                    )
                }
                .into());
            }
            println!("{new} is older than this {this}.");
        }
    }
    let watch = &Watch::default();
    let archive = verified(api, &url, size, watch)?;
    let kept = || {
        // `--force` is about versions: it does not undo the choice of a channel.
        if switched() || (force && switched_by_its_build()) {
            return Some(Placed::Switched);
        }
        let new = new.as_ref().filter(|_| !force)?;
        let other = if plain && file_id(&binary) != running {
            // Older or of another channel, it was put there on purpose. One that does not start is
            // replaced.
            version_said(&binary).ok()
        } else {
            newer_in_place(&binary, new, asked.as_ref())
        };
        other.map(Placed::Other)
    };
    let (placed, held) = replace(&launcher, &binary, &name, &archive, watch, kept, flush)?;
    // Whoever put another build there settled what is followed, unless it was asked here.
    if chosen || (stays_beta && matches!(placed, Placed::New(_))) {
        let kept = remember_choice(&state, &following);
        if chosen {
            settle_lost(&data_home, &following.channel, kept);
        }
    }
    drop(held);
    match (placed, new) {
        (Placed::New(version), _) => println!("{} is now {version}.", binary.display()),
        (Placed::Switched, _) => println!(
            "Another channel was chosen meanwhile: nothing was replaced (gamme update follows it)."
        ),
        (Placed::Other(version), Some(new)) => {
            let newer = Version::parse(&version).is_ok_and(|version| version > new);
            let newer = if newer {
                format!(", newer than {new},")
            } else {
                String::new()
            };
            println!(
                "Gamme {version}{newer} was installed meanwhile: nothing was replaced (--force installs {new})."
            );
        }
        (Placed::Other(version), None) => {
            println!("Gamme {version} was installed meanwhile: nothing was replaced.");
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A build the window can install.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: Version,
    /// The archive's weight, when the release says it.
    pub size: Option<u64>,
    /// What is new in it that this build lacks, a sentence each.
    pub notes: Vec<String>,
    url: String,
    /// What was followed when it was found.
    following: Following,
}

/// What a check of the channel came to.
#[derive(Debug, PartialEq)]
pub enum Checked {
    UpToDate,
    Newer(Offer),
    /// The channel's latest is older than this build, which stays.
    Older(Version),
    /// Another build was put in this one's place since it started (`gamme update` in a terminal):
    /// the next start is that one.
    Installed(String),
}

/// What an update from the window came to: a build is in place.
#[derive(Debug, PartialEq)]
pub struct Installed {
    pub version: String,
    /// The beta channel followed until then could not be kept, and this build says stable: once it
    /// runs, stable is followed.
    pub beta_lost: bool,
}

impl Installed {
    fn by_another(version: String) -> Self {
        Self {
            version,
            beta_lost: false,
        }
    }
}

/// The build that runs, and where it keeps things: what the window updates.
#[derive(Clone)]
pub struct Here {
    api: Api,
    /// This build's version, its channel (`local` for one CI did not make) and its branch.
    version: Version,
    channel: String,
    branch: String,
    state: PathBuf,
    data_home: PathBuf,
    /// Whether the launcher's entry was there at the start ([`Launcher`]).
    had_entry: bool,
    binary: PathBuf,
    /// The file this process runs from (its device and inode), told from one put in its place.
    running: (u64, u64),
    /// The same file as the note of a lost channel names it, read at the start.
    stamp: Option<Stamp>,
}

/// The file at `path`, told from another put there.
fn file_id(path: &Path) -> Option<(u64, u64)> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.dev(), file.ino()))
}

impl Here {
    /// Asked at the start: once the binary is replaced, the process no longer knows its path.
    pub fn new() -> Option<Self> {
        let data_home = paths::data_home()?;
        Some(Self {
            api: Api::new(),
            version: Version::parse(VERSION).ok()?,
            channel: CHANNEL.to_owned(),
            branch: BRANCH.to_owned(),
            state: paths::state()?,
            had_entry: Launcher::now(&data_home).had_entry,
            data_home,
            binary: std::env::current_exe().ok()?.canonicalize().ok()?,
            running: file_id(Path::new("/proc/self/exe"))?,
            stamp: Stamp::of(Path::new("/proc/self/exe")),
        })
    }

    pub fn version(&self) -> &Version {
        &self.version
    }

    /// `stable`, `beta`, `alpha` or `local`: what this build was made as.
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Whether it was built by hand: the window neither checks for nor replaces such a build.
    pub fn is_local(&self) -> bool {
        !["stable", "beta", "alpha"].contains(&self.channel.as_str())
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }

    pub fn state(&self) -> &Path {
        &self.state
    }

    /// What a plain `gamme update` follows.
    pub fn following(&self) -> Following {
        followed(
            (None, None),
            &remembered(&self.state),
            (&self.channel, &self.branch),
        )
    }

    /// [`Self::following`], but none when a choice is there and cannot be read: what a window open goes
    /// on with does not change on a doubt.
    pub fn following_for_sure(&self) -> Option<Following> {
        let kept = remembered_for_sure(&self.state)?;
        let built = (self.channel.as_str(), self.branch.as_str());
        Some(followed((None, None), &kept, built))
    }

    /// Follows `channel` (stable or beta) from now on, as `--channel` does: in its turn, so that an
    /// update that ends meanwhile does not write over it.
    pub fn follow(&self, channel: &str) -> Result<()> {
        let folder = self.binary.parent().ok_or("the binary has no folder")?;
        let _held = hold(folder, &Watch::default())?;
        let kept = remember(
            &self.state,
            &Choice {
                channel: Some(channel.to_owned()),
                branch: None,
            },
        );
        settle_lost(&self.data_home, channel, kept.is_ok());
        kept
    }

    /// Whether the update that put this very build in place lost the beta channel, so that stable is
    /// followed though no one chose it. True once: the note goes first, and is not believed when it
    /// cannot be removed. Another build's note is left for that build.
    pub fn beta_lost_before(&self) -> bool {
        let note = lost_note(&self.data_home);
        let noted: Option<Stamp> = std::fs::read(&note)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        noted.is_some()
            && noted == self.stamp
            && std::fs::remove_file(&note).is_ok()
            && self.channel == "stable"
            && nothing_chosen(&self.state)
    }

    /// Whether [`Self::beta_lost_before`] still holds: no channel was chosen since, in another window
    /// or with `gamme update --channel`.
    pub fn still_lost(&self) -> bool {
        nothing_chosen(&self.state) && !choice_noted(&self.data_home)
    }

    /// The version of the build put in this one's place since it started, if one was.
    fn installed(&self) -> Option<String> {
        let there = file_id(&self.binary)?;
        (there != self.running).then(|| self.answers().unwrap_or_else(|_| "another build".into()))
    }

    /// The version the binary in place says it is: whether the next start works.
    pub fn answers(&self) -> Result<String> {
        version_said(&self.binary)
    }

    /// Looks for a newer build where a plain `gamme update` would. Nothing is downloaded.
    pub fn check(&self, watch: &Watch) -> Result<Checked> {
        if self.is_local() {
            return Err("a local build is not updated from its window".into());
        }
        if let Some(version) = self.installed() {
            return Ok(Checked::Installed(version));
        }
        let following = self.following();
        let Following { channel, branch } = &following;
        let mut found = look(&self.api, channel, branch.as_deref(), watch)?;
        let version = version_of(found.url.rsplit('/').next().unwrap_or_default())
            .ok_or("the latest release has no version")?;
        if version == self.version {
            return Ok(Checked::UpToDate);
        }
        if version < self.version {
            return Ok(Checked::Older(version));
        }
        // The stable channel reads one release: those between, for their notes. Without them, the
        // latest's own are shown.
        if channel == "stable"
            && let Ok(all) = releases(&self.api, watch)
        {
            found.releases.extend(all);
        }
        Ok(Checked::Newer(Offer {
            notes: notes(&found.releases, &self.version, &version),
            version,
            size: found.size,
            url: found.url,
            following,
        }))
    }

    /// Downloads `offer`, checks its sum and puts it in this binary's place: what the next start
    /// is. Until then nothing is replaced, and a failure or [`Watch::cancel`] leaves nothing.
    /// Nor is anything replaced when another channel was chosen since it was found
    /// ([`ChannelChanged`]).
    pub fn install(&self, offer: &Offer, watch: &Watch) -> Result<Installed> {
        if self.is_local() || offer.version <= self.version {
            return Err("only a newer build is installed".into());
        }
        if let Some(version) = self.installed() {
            return Ok(Installed::by_another(version));
        }
        let folder = self.binary.parent().ok_or("the binary has no folder")?;
        let launcher = &Launcher {
            data_home: &self.data_home,
            had_entry: self.had_entry,
        };
        clear_leftovers(folder);
        // Both said before the download rather than after it.
        still_there(&self.binary)?;
        let probe = tempfile_dir(folder).map_err(|error| {
            format!("Gamme cannot write in the folder it is installed in: {error}")
        })?;
        std::fs::remove_dir(probe)?;
        let archive = verified(&self.api, &offer.url, offer.size, watch)?;
        if watch.cancelled() {
            return Err(Cancelled.into());
        }
        let name = offer.url.rsplit('/').next().unwrap_or_default();
        // `gamme update` may have run meanwhile: what it put there, or chose, is not undone.
        let kept = || {
            self.installed()
                .map(Placed::Other)
                .or_else(|| (self.following() != offer.following).then_some(Placed::Switched))
        };
        let binary = &self.binary;
        let (placed, held) = replace(launcher, binary, name, &archive, watch, kept, flush)?;
        match placed {
            Placed::New(version) => {
                let beta_lost = leaves_beta(&offer.following.channel, Some(&offer.version))
                    && !remember_choice(&self.state, &offer.following)
                    && !choice_noted(&self.data_home);
                // A choice that cannot be read now may be of stable, and be gone by the next start.
                if beta_lost && nothing_chosen(&self.state) {
                    note_lost(&self.data_home, binary);
                }
                drop(held);
                Ok(Installed { version, beta_lost })
            }
            Placed::Other(version) => Ok(Installed::by_another(version)),
            Placed::Switched => Err(ChannelChanged.into()),
        }
    }
}

/// The version the program at `binary` says it is; why it does not, when it does not start.
fn version_said(binary: &Path) -> Result<String> {
    let mut child = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let until = Instant::now() + STARTS_WITHIN;
    while child.try_wait()?.is_none() {
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            return Err("it does not answer".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output()?;
    let said = String::from_utf8_lossy(&output.stdout);
    match said.split_whitespace().nth(1) {
        Some(version) if output.status.success() => Ok(version.to_owned()),
        _ => Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .next()
            .unwrap_or("it does not say its version")
            .to_owned()
            .into()),
    }
}

/// The archive at `url`, once its sum is the one published beside it.
fn verified(api: &Api, url: &str, size: Option<u64>, watch: &Watch) -> Result<Vec<u8>> {
    let most = size.unwrap_or(MOST).min(MOST);
    let archive = curl(api, url, &["--fail"], most, watch)?;
    let published = curl(
        api,
        &format!("{url}.sha256"),
        &["--fail", "--max-time", TEXT_TIME],
        MOST_TEXT,
        &watch.beside(),
    )?;
    let published = String::from_utf8(published)?;
    let sum = published.split_whitespace().next().unwrap_or_default();
    if sum != sha256(&archive) {
        let name = url.rsplit('/').next().unwrap_or_default();
        return Err(WrongSum(name.to_owned()).into());
    }
    Ok(archive)
}

/// The most notes shown, and the longest of them, whatever a release's text holds.
const MOST_NOTES: usize = 100;
const LONGEST_NOTE: usize = 300;

/// The lines under `### What's new` in a release's text (`tools/changelog.sh`), each with what tells
/// it from another: its pull request's number, or its words when it has none.
fn whats_new(body: &str) -> Vec<(String, String)> {
    body.lines()
        .map(str::trim_end)
        .skip_while(|line| *line != "### What's new")
        .skip(1)
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("- "))
        .map(|line| {
            let numbered = line
                .strip_suffix(')')
                .and_then(|line| line.rsplit_once(" (#"))
                .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            match numbered {
                Some((words, n)) => (format!("#{n}"), words.to_owned()),
                None => (line.to_owned(), line.to_owned()),
            }
        })
        .collect()
}

/// What `new` brings that `this` lacks, oldest first. A release's notes go from the last stable
/// release to it, so a beta's repeat those of the betas before: the stable releases passed on the
/// way and `new`'s own are read, less what `this` build's release says it has (or, when it is no
/// longer published, the nearest one of its kind before it).
fn notes(releases: &[Value], this: &Version, new: &Version) -> Vec<String> {
    // `beta` in `beta.12`, `alpha.feat-x` in `alpha.feat-x.3`, nothing for a stable release.
    let kind = |version: &Version| {
        let pre = version.pre.as_str();
        pre.rsplit_once('.')
            .map_or(pre, |(kind, _)| kind)
            .to_owned()
    };
    let mut published: Vec<(Version, &str)> = releases
        .iter()
        .filter(|release| release["published_at"].as_str().is_some())
        .filter_map(|release| {
            let tag = release["tag_name"].as_str()?.strip_prefix('v')?;
            let body = release["body"].as_str().unwrap_or_default();
            Some((Version::parse(tag).ok()?, body))
        })
        .collect();
    published.sort_by(|a, b| a.0.cmp(&b.0));
    let mut told: HashSet<String> = published
        .iter()
        .rfind(|(version, _)| version <= this && kind(version) == kind(this))
        .map(|(_, body)| whats_new(body).into_iter().map(|(key, _)| key).collect())
        .unwrap_or_default();
    published
        .iter()
        .filter(|(version, _)| {
            version > this && version <= new && (version.pre.is_empty() || version == new)
        })
        .flat_map(|(_, body)| whats_new(body))
        .filter(|(key, _)| told.insert(key.clone()))
        .map(|(_, words)| words.chars().take(LONGEST_NOTE).collect())
        .take(MOST_NOTES)
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The branch whose alphas a build follows by itself, from its channel and the branch it was built
/// from: an alpha's own, none for any other build (no alpha is made of `dev` or `main`).
fn alpha_branch<'a>(channel: &str, branch: &'a str) -> Option<&'a str> {
    (channel == "alpha" && !branch.is_empty()).then_some(branch)
}

/// Whether the beta channel gives a stable release, whose binary no longer says beta: the channel
/// is then kept as if it were chosen, or the next update would follow stable.
fn leaves_beta(channel: &str, new: Option<&Version>) -> bool {
    channel == "beta" && new.is_some_and(|new| new.pre.is_empty())
}

/// The binary is in place: a memory that cannot be written is said, not undone. Whoever calls it
/// holds the folder ([`hold`]), so that the channel followed is that of the build in place. Whether
/// it is kept: it still is when it could not be written again but was there before.
fn remember_choice(state: &Path, following: &Following) -> bool {
    let choice = Choice {
        channel: Some(following.channel.clone()),
        branch: following.branch.clone(),
    };
    let Err(error) = remember(state, &choice) else {
        return true;
    };
    eprintln!("gamme: the channel was not remembered: {error}");
    remembered(state) == choice
}

/// `text` as the exact version of a release: a semantic version, nothing else (it is written
/// into an address).
fn exact(text: &str) -> std::result::Result<Version, String> {
    match Version::parse(text) {
        Ok(version) if version.build.is_empty() && version.to_string() == text => Ok(version),
        _ => Err(format!("{text} is not a version (X.Y.Z, or X.Y.Z-pre)")),
    }
}

/// The archive of exactly this version; when there is none, the error names the versions
/// published nearest to it.
fn exact_url(api: &Api, version: &Version) -> Result<String> {
    let name = format!("gamme-{version}-x86_64-linux.tar.gz");
    let watch = &Watch::default();
    let tagged = json(api, &format!("{}/releases/tags/v{version}", api.0), watch)?;
    let found = tagged
        .iter()
        .flat_map(archives)
        .find(|url| url.ends_with(&format!("/{name}")));
    if let Some(url) = found {
        return Ok(url);
    }
    let mut known: Vec<Version> = releases(api, watch)?
        .iter()
        .flat_map(archives)
        .filter_map(|url| version_of(url.rsplit('/').next()?))
        .collect();
    known.sort();
    known.dedup();
    let at = known.partition_point(|v| v < version);
    let close: Vec<String> = known
        .iter()
        .skip(at.saturating_sub(2))
        .take(5)
        .map(Version::to_string)
        .collect();
    let mut said = format!("there is no release {version} for Linux x86_64");
    if !close.is_empty() {
        said.push_str(&format!(" (close versions: {})", close.join(", ")));
    }
    Err(said.into())
}

/// The archive of the release published last among these (ties go to the higher version): a
/// channel's latest is the newest build, not the highest number, which a numbering change can
/// leave behind. The dates are UTC and all of one shape, so they compare as text. A draft has no
/// date and is not published: it is not offered.
fn latest_published(releases: &[Value]) -> Option<String> {
    releases
        .iter()
        .filter_map(|release| Some((release["published_at"].as_str()?, release)))
        .flat_map(|(at, release)| {
            archives(release)
                .into_iter()
                .filter_map(move |url| Some(((at, version_of(url.rsplit('/').next()?)?), url)))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, url)| url)
}

/// Whether a tag is a beta's, `v0.2.0-beta.12`: its pre-release whole, as the alpha of a branch may
/// be named like one (`v0.2.0-alpha.feat-7-beta.3`).
fn is_beta(tag: &str) -> bool {
    tag.strip_prefix('v')
        .and_then(|version| Version::parse(version).ok())
        .and_then(|version| {
            let n = version.pre.as_str().strip_prefix("beta.")?;
            Some(!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .unwrap_or(false)
}

/// The archive of the higher version of the two: the beta channel's, from its latest beta and the
/// latest stable release, so that it never lags behind stable (`0.2.0` is above `0.2.0-beta.12`).
fn highest(beta: Option<String>, stable: Option<String>) -> Option<String> {
    [beta, stable]
        .into_iter()
        .flatten()
        .filter_map(|url| Some((version_of(url.rsplit('/').next()?)?, url)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, url)| url)
}

/// The archive of the highest version among the alphas of the branch whose slug this is, in
/// these releases: `*-alpha.<slug>.<n>`, the slug whole (`feat-a` is not `feat-a-b`), each alpha
/// being a release of its own. A draft has no date and is not published: it is not offered.
fn highest_alpha(releases: &[Value], slug: &str) -> Option<String> {
    releases
        .iter()
        .filter(|release| release["published_at"].as_str().is_some())
        .flat_map(archives)
        .filter_map(|url| Some((version_of(url.rsplit('/').next()?)?, url)))
        .filter(|(version, _)| is_alpha_of(version, slug))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, url)| url)
}

/// Whether a version is an alpha of the branch whose slug this is.
fn is_alpha_of(version: &Version, slug: &str) -> bool {
    version
        .pre
        .as_str()
        .strip_prefix("alpha.")
        .and_then(|rest| rest.rsplit_once('.'))
        .is_some_and(|(of, n)| of == slug && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether the channel gives builds such as this version: beta gives stable releases too.
fn gives(followed: &Following, version: &Version) -> bool {
    let stable = version.pre.is_empty();
    match (followed.channel.as_str(), &followed.branch) {
        ("beta", _) => stable || is_beta(&format!("v{version}")),
        ("alpha", Some(branch)) => is_alpha_of(version, &slug(branch)),
        _ => stable,
    }
}

/// The version of the build in place when it stays rather than `new`: a newer one, that another
/// update put there since this one looked. But a channel `asked` for is where the user goes, back
/// from the builds of another. One that does not say its version is replaced.
fn newer_in_place(binary: &Path, new: &Version, asked: Option<&Following>) -> Option<String> {
    let there = Version::parse(&version_said(binary).ok()?).ok()?;
    let left = asked.is_some_and(|asked| !gives(asked, &there));
    (there > *new && !left).then(|| there.to_string())
}

/// The version an archive is of, `0.3.0-beta.12` in `gamme-0.3.0-beta.12-x86_64-linux.tar.gz`.
fn version_of(name: &str) -> Option<Version> {
    let version = name
        .strip_prefix("gamme-")?
        .strip_suffix("-x86_64-linux.tar.gz")?;
    Version::parse(version).ok()
}

/// The addresses of the archives for this machine that a release holds.
fn archives(release: &Value) -> Vec<String> {
    release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["browser_download_url"].as_str())
        .filter(|url| url.ends_with("-x86_64-linux.tar.gz"))
        .map(str::to_owned)
        .collect()
}

/// The slug of a branch's name, as CI names its alphas: each byte but ASCII letters, digits and
/// dashes is a dash.
fn slug(branch: &str) -> String {
    branch
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' {
                b as char
            } else {
                '-'
            }
        })
        .collect()
}

/// A channel's latest archive for this machine: its address, its weight when the release says it,
/// and the releases read to find it.
struct Found {
    url: String,
    size: Option<u64>,
    releases: Vec<Value>,
}

/// The weight of the archive at `url`, as its release says it.
fn size_of(releases: &[Value], url: &str) -> Option<u64> {
    releases
        .iter()
        .filter_map(|release| release["assets"].as_array())
        .flatten()
        .find(|asset| asset["browser_download_url"].as_str() == Some(url))
        .and_then(|asset| asset["size"].as_u64())
        .filter(|size| *size > 0)
}

/// The channel's latest archive for this machine.
fn look(api: &Api, channel: &str, branch: Option<&str>, watch: &Watch) -> Result<Found> {
    let (found, releases) = match channel {
        "stable" => {
            let release = latest_stable(api, watch)?.ok_or("there is no stable release yet")?;
            (archives(&release).into_iter().next(), vec![release])
        }
        "beta" => {
            let mut all = releases(api, watch)?;
            let betas: Vec<Value> = all
                .iter()
                .filter(|r| r["tag_name"].as_str().is_some_and(is_beta))
                .cloned()
                .collect();
            // GitHub's own choice of the latest, the one the stable channel takes.
            let latest = latest_stable(api, watch)?;
            let stable = latest.as_ref().and_then(|r| archives(r).into_iter().next());
            all.extend(latest);
            (highest(latest_published(&betas), stable), all)
        }
        "alpha" => {
            let branch = branch.ok_or(NEEDS_BRANCH)?;
            let all = releases(api, watch)?;
            let Some(url) = highest_alpha(&all, &slug(branch)) else {
                return Err(format!(
                    "there is no alpha release for {branch}: --channel beta (or another --branch) \
                     chooses another channel."
                )
                .into());
            };
            (Some(url), all)
        }
        _ => return Err("the channel is stable, beta or alpha".into()),
    };
    let url = found.ok_or_else(|| format!("there is no {channel} release for Linux x86_64"))?;
    Ok(Found {
        size: size_of(&releases, &url),
        url,
        releases,
    })
}

/// Every release, read page after page up to an empty one: the alphas and betas published since can
/// put the one looked for behind any number of others. A page that fails fails the whole, rather
/// than let an older build pass for the latest. GitHub lists 10,000 releases at most, 100 pages.
fn releases(api: &Api, watch: &Watch) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    for page in 1..=100 {
        let url = format!("{}/releases?per_page=100&page={page}", api.0);
        match json(api, &url, watch)? {
            Some(Value::Array(read)) if read.is_empty() => break,
            Some(Value::Array(read)) => all.extend(read),
            None if page == 1 => break,
            _ => return Err(format!("cannot read {url}: it is not a list of releases").into()),
        }
    }
    Ok(all)
}

/// GitHub's latest release; none when there is no stable release yet.
fn latest_stable(api: &Api, watch: &Watch) -> Result<Option<Value>> {
    json(api, &format!("{}/releases/latest", api.0), watch)
}

/// The API's answer at `url`; none when it is not there (404), which is not the failure of the
/// network or of GitHub.
fn json(api: &Api, url: &str, watch: &Watch) -> Result<Option<Value>> {
    // The status follows the body, on a line of its own.
    let options = ["--write-out", "\n%{http_code}", "--max-time", TEXT_TIME];
    let body = curl(api, url, &options, MOST_TEXT, watch)?;
    let text = String::from_utf8(body)?;
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    match code {
        "200" => Ok(Some(serde_json::from_str(body)?)),
        "404" => Ok(None),
        code => Err(format!("cannot read {url}: GitHub answered {code}").into()),
    }
}

/// What `curl` exits with when the network is what failed: a name not found, no connection, a
/// timeout, a transfer cut short.
const NETWORK: [i32; 10] = [5, 6, 7, 16, 18, 28, 35, 52, 55, 56];

/// What the user's `curl` reads at `url`, `most` bytes at most, kept in memory: nothing is written
/// before it is checked. A link that gives nothing for a minute is given up, and `curl` is killed
/// when `watch` is cancelled, or with this process.
fn curl(api: &Api, url: &str, options: &[&str], most: u64, watch: &Watch) -> Result<Vec<u8>> {
    if watch.cancelled() {
        return Err(Cancelled.into());
    }
    let mut command = crate::curl::command(options, api.protocols());
    command
        .args(["--location", "--connect-timeout", "20"])
        .args(["--speed-limit", "1", "--speed-time", "60"])
        .args(["--", url]);
    let received = |bytes| watch.received.store(bytes, Relaxed);
    let reply = match crate::curl::read(command, most, || watch.cancelled(), received) {
        Ok(reply) => reply,
        Err(Stop::Cancelled) => return Err(Cancelled.into()),
        Err(Stop::TooLarge) => return Err(format!("{url} is larger than it should be").into()),
        Err(Stop::Failed(why)) => return Err(why.into()),
    };
    if !reply.status.success() {
        let said = format!("cannot read {url}: {}", reply.said.trim());
        return Err(match reply.status.code() {
            Some(code) if NETWORK.contains(&code) => Offline(said).into(),
            _ => said.into(),
        });
    }
    Ok(reply.body)
}

/// What an update came to.
#[derive(Debug, PartialEq)]
enum Placed {
    /// The build it brought is in place: its version.
    New(String),
    /// Nothing was replaced: the build of this version, put there meanwhile, stays.
    Other(String),
    /// Nothing was replaced: another channel was chosen meanwhile.
    Switched,
}

/// The binary's folder held locked, until dropped; none on a file system without locks.
type Held = Option<std::fs::File>;

/// The data folder the launcher's files go to, and whether their entry was there when the update, or
/// the window it is asked from, began. `install.sh --uninstall` leaves the binary when `gamme` is a link to it: the entry gone is
/// then all that tells.
struct Launcher<'a> {
    data_home: &'a Path,
    had_entry: bool,
}

impl<'a> Launcher<'a> {
    fn now(data_home: &'a Path) -> Self {
        Self {
            data_home,
            had_entry: desktop::entry_path(data_home).exists(),
        }
    }

    /// Whether the entry was removed since, for certain: asked while the binary's folder is held.
    fn removed(&self) -> bool {
        self.had_entry && matches!(desktop::entry_path(self.data_home).try_exists(), Ok(false))
    }
}

/// Unpacks the archive beside the binary and renames its `gamme` over it, once it has said its
/// version: the binary is the old one or the new one, never half of one nor one that does not start,
/// and nothing is left beside it. The launcher's files of the archive are written too. `kept` says
/// what stays instead, if anything: it is asked last, while no other update can put a build in place
/// nor choose a channel. The folder is given back still held, for the channel to be kept meanwhile.
/// A binary uninstalled meanwhile is not put back, nor are the launcher's files.
/// `flush` is [`flush`], but in tests.
fn replace(
    launcher: &Launcher,
    binary: &Path,
    name: &str,
    archive: &[u8],
    watch: &Watch,
    kept: impl Fn() -> Option<Placed>,
    flush: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(Placed, Held)> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let dir = binary.parent().ok_or("the binary has no folder")?;
    let work = tempfile_dir(dir)?;
    // Locked until this ends, however it ends: `clear_leftovers` of another update leaves it. A file
    // system without locks leaves the process's id in its name to say so.
    let _held = std::fs::File::open(&work)
        .ok()
        .filter(|folder| folder.try_lock().is_ok());
    let unpacked = (|| -> Result<(Placed, Held)> {
        let file = work.join(name);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?
            .write_all(archive)?;
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(&file)
            .arg("-C")
            .arg(&work)
            .stdin(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(format!("cannot unpack {name}").into());
        }
        let folder = name.trim_end_matches("-x86_64-linux.tar.gz");
        let new = work.join(folder).join("gamme");
        if !std::fs::symlink_metadata(&new)?.is_file() {
            return Err(format!("{name} holds no gamme").into());
        }
        version_said(&new).map_err(|why| DoesNotStart(why.to_string()))?;
        // A rename can reach the disk before what the file holds: a power cut would leave the name on
        // a damaged binary.
        flush(&new).map_err(|why| {
            format!("the new version cannot be written to the disk ({why}): nothing was replaced")
        })?;
        let held = hold(dir, watch)?;
        still_there(binary)?;
        if let Some(stays) = kept() {
            return Ok((stays, held));
        }
        std::fs::rename(new, binary)?;
        // Whichever build a power cut leaves now is whole: this is said, not undone.
        if let Err(error) = flush(dir) {
            eprintln!("gamme: a power cut now could bring the former version back: {error}");
        }
        // The binary is replaced: failing to write the launcher's files is said, not undone.
        let share = work.join(folder).join("share");
        if launcher.removed() {
            eprintln!("gamme: the launcher entry was removed meanwhile, so it was not put back");
        } else if let Err(error) = desktop::write(launcher.data_home, &share, binary) {
            eprintln!("gamme: the launcher entry was not updated: {error}");
        }
        let version = folder.trim_start_matches("gamme-").to_owned();
        Ok((Placed::New(version), held))
    })();
    let _ = std::fs::remove_dir_all(&work);
    unpacked
}

/// Waits until what the file or the folder at `path` holds is on the disk.
fn flush(path: &Path) -> std::io::Result<()> {
    std::fs::File::open(path)?.sync_all()
}

/// Holds the binary's folder locked, until dropped: one update at a time reads which build is in
/// place and which channel is followed, and writes them (`install.sh` takes the same lock). None on a
/// file system without locks, where the update goes on as it can. `watch` ends the wait.
fn hold(dir: &Path, watch: &Watch) -> Result<Held> {
    use std::fs::TryLockError;
    let Ok(folder) = std::fs::File::open(dir) else {
        return Ok(None);
    };
    let until = Instant::now() + PLACED_WITHIN;
    loop {
        if watch.cancelled() {
            return Err(Cancelled.into());
        }
        match folder.try_lock() {
            Ok(()) => return Ok(Some(folder)),
            Err(TryLockError::Error(_)) => return Ok(None),
            Err(TryLockError::WouldBlock) if Instant::now() > until => {
                return Err("another update does not end: nothing was changed".into());
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Fails when the binary to replace is gone, for certain: asked while its folder is held, as
/// `install.sh --uninstall` removes it in its turn.
fn still_there(binary: &Path) -> Result<()> {
    if matches!(binary.try_exists(), Ok(false)) {
        return Err("Gamme was uninstalled meanwhile, so it was not put back".into());
    }
    Ok(())
}

/// A folder of its own beside the binary, so that the rename stays on one file system. Its owner's
/// alone, whatever the umask: no one else can change what is unpacked there before it is renamed.
fn tempfile_dir(dir: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt as _;
    for n in 0..100 {
        let path = dir.join(work_name(std::process::id(), n));
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err("cannot make a folder beside the binary".into())
}

/// The name of the folder the process `pid` unpacks in; `install.sh` knows it too.
fn work_name(pid: u32, n: u32) -> String {
    format!(".gamme-update-{pid}-{n}")
}

/// The process that made the folder of this name, when `work_name` made it, to the letter. Linux
/// gives no id of more than seven digits.
fn made_by(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix(".gamme-update-")?.split_once('-')?;
    let (pid, n) = (pid.parse().ok()?, n.parse().ok()?);
    ((1..10_000_000).contains(&pid) && n < 100 && work_name(pid, n) == name).then_some(pid)
}

/// Whether no process has this id, for certain: false when `/proc` cannot say.
fn is_gone(pid: u32) -> bool {
    Path::new("/proc/self").exists()
        && matches!(Path::new(&format!("/proc/{pid}")).try_exists(), Ok(false))
}

/// Removes what an update or an install killed midway left in `dir`, a folder the user shares with
/// other programs. Only what is certainly that, the user's own and no link: an update's folder whose
/// process is gone and which nothing holds locked, and the file of an `install.sh` from before it had
/// such a folder, once it is an hour old,
/// as its name says no process and it is renamed as soon as it is written. The rest stays, and so
/// does what cannot be removed: the update does not depend on it.
fn clear_leftovers(dir: &Path) {
    use std::os::unix::fs::OpenOptionsExt as _;
    const HOUR: Duration = Duration::from_secs(3600);
    // SAFETY: it takes nothing, only reads the process's own user and cannot fail.
    let user = unsafe { libc::geteuid() };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let path = entry.path();
        if name == ".gamme.new" {
            // The entry's own metadata: a link is not followed.
            let left = entry.metadata().is_ok_and(|file| {
                let age = file.modified().ok().and_then(|at| at.elapsed().ok());
                file.is_file() && file.uid() == user && age.is_some_and(|age| age > HOUR)
            });
            if left {
                let _ = std::fs::remove_file(&path);
            }
        } else if name.to_str().and_then(made_by).is_some_and(is_gone) {
            // Opened as a folder and not through a link, then locked until it is removed.
            let folder = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(&path);
            if let Ok(folder) = folder
                && folder.metadata().is_ok_and(|folder| folder.uid() == user)
                && folder.try_lock().is_ok()
            {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }
}

/// A fake of GitHub's releases on 127.0.0.1 and an installed binary in a temporary folder: never
/// the real ones.
#[cfg(test)]
pub mod testing {
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct Served {
        releases: Vec<Value>,
        files: HashMap<String, Vec<u8>>,
        asked: Vec<String>,
        /// The archives stop halfway, closed there.
        cut: bool,
        /// What ends with this stops halfway, left hanging.
        stall: Option<&'static str>,
    }

    pub struct Fake {
        folder: tempfile::TempDir,
        base: String,
        served: Arc<Mutex<Served>>,
        here: Here,
    }

    /// A program that says it is `version`, as a build does.
    fn says(version: &str) -> String {
        format!("echo 'gamme {version} (stable, 0123456789ab)'")
    }

    fn write_program(path: &Path, script: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Writes the program at `path` from another process: a file this one has open for writing, or a
    /// child it is starting meanwhile, cannot be run.
    fn copy_program(path: &Path, script: &str) {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("program");
        write_program(&program, script);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let copied = Command::new("cp").arg(&program).arg(path).status();
        assert!(copied.unwrap().success());
    }

    /// The archive of a build of `version` whose program is `script`.
    pub fn archive(version: &str, script: &str) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let name = format!("gamme-{version}");
        write_program(&folder.path().join(&name).join("gamme"), script);
        let packed = Command::new("tar")
            .args(["-czf", "-", "-C"])
            .arg(folder.path())
            .arg(&name)
            .output()
            .unwrap();
        assert!(packed.status.success());
        packed.stdout
    }

    fn answer(mut stream: TcpStream, served: &Mutex<Served>) {
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let Some(Ok(first)) = lines.next() else {
            return;
        };
        while lines
            .next()
            .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
        {}
        let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
        let (body, cut, stall) = {
            let mut served = served.lock().unwrap();
            served.asked.push(path.clone());
            let body = if path == "/releases/latest" {
                served
                    .releases
                    .iter()
                    .filter(|release| release["prerelease"] == false)
                    .max_by_key(|release| {
                        Version::parse(&release["tag_name"].as_str().unwrap()[1..]).unwrap()
                    })
                    .map(|release| release.to_string().into_bytes())
            } else if path.starts_with("/releases?") {
                let page = if path.ends_with("&page=1") {
                    served.releases.clone()
                } else {
                    Vec::new()
                };
                Some(Value::Array(page).to_string().into_bytes())
            } else {
                served.files.get(&path).cloned()
            };
            let stall = served.stall.is_some_and(|end| path.ends_with(end));
            (body, served.cut && path.ends_with(".tar.gz"), stall)
        };
        let status = if body.is_some() {
            "200 OK"
        } else {
            "404 Not Found"
        };
        let body = body.unwrap_or_default();
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let sent = if cut || stall {
            body.len() / 2
        } else {
            body.len()
        };
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body[..sent]);
        let _ = stream.flush();
        if stall {
            // Until the other side goes.
            while lines.next().is_some() {}
        }
    }

    impl Fake {
        /// An installed build, and no release yet.
        pub fn new(version: &str, channel: &str, branch: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let binary = folder.path().join("bin/gamme");
            copy_program(&binary, &says(version));
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let served = Arc::new(Mutex::new(Served::default()));
            let shared = served.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let served = shared.clone();
                    std::thread::spawn(move || answer(stream, &served));
                }
            });
            let here = Here {
                api: Api(base.clone()),
                version: Version::parse(version).unwrap(),
                channel: channel.into(),
                branch: branch.into(),
                state: folder.path().join("state"),
                data_home: folder.path().join("data"),
                had_entry: false,
                running: file_id(&binary).unwrap(),
                stamp: Stamp::of(&binary),
                binary,
            };
            Self {
                folder,
                base,
                served,
                here,
            }
        }

        /// Nothing answers.
        pub fn offline(mut self) -> Self {
            self.here.api = Api("http://127.0.0.1:1".into());
            self
        }

        pub fn here(&self) -> Here {
            self.here.clone()
        }

        pub fn config(&self) -> PathBuf {
            self.folder.path().join("config")
        }

        pub fn binary(&self) -> PathBuf {
            self.here.binary.clone()
        }

        /// Publishes `version`, after those already there, with these lines under What's new.
        pub fn release(&self, version: &str, notes: &str) {
            self.release_of(version, notes, archive(version, &says(version)));
        }

        pub fn release_of(&self, version: &str, notes: &str, archive: Vec<u8>) {
            let name = format!("gamme-{version}-x86_64-linux.tar.gz");
            let mut served = self.served.lock().unwrap();
            let at = format!("2026-01-01T00:00:{:02}Z", served.releases.len());
            served.releases.push(json!({
                "tag_name": format!("v{version}"),
                "prerelease": version.contains('-'),
                "published_at": at,
                "body": format!(
                    "Gamme {version}.\n\n### What's new\n\n{notes}\n\n### All changes\n\n- **app**: more (#99)\n"
                ),
                "assets": [{
                    "browser_download_url": format!("{}/{name}", self.base),
                    "size": archive.len(),
                }],
            }));
            let sum = format!("{}  {name}\n", sha256(&archive));
            served
                .files
                .insert(format!("/{name}.sha256"), sum.into_bytes());
            served.files.insert(format!("/{name}"), archive);
        }

        /// The sum published of `version` is another file's.
        pub fn wrong_sum(&self, version: &str) {
            let name = format!("gamme-{version}-x86_64-linux.tar.gz");
            let sum = format!("{}  {name}\n", sha256(b"another"));
            let mut served = self.served.lock().unwrap();
            served
                .files
                .insert(format!("/{name}.sha256"), sum.into_bytes());
        }

        pub fn cut_archives(&self, cut: bool) {
            self.served.lock().unwrap().cut = cut;
        }

        pub fn stall(&self, end: &'static str) {
            self.served.lock().unwrap().stall = Some(end);
        }

        /// The binary in place no longer starts, and says `why`.
        pub fn break_installed(&self, why: &str) {
            copy_program(&self.here.binary, &format!("echo '{why}' >&2; exit 127"));
        }

        /// The binary in place is now a build of `version`.
        pub fn put_version(&self, version: &str) {
            copy_program(&self.here.binary, &says(version));
        }

        /// No channel can be kept from now on; the one kept before is still read.
        pub fn keep_no_channel(&self) {
            let temp = format!("{CHOICE}.{}.tmp", std::process::id());
            std::fs::create_dir_all(self.here.state.join(temp)).unwrap();
        }

        /// A channel can be kept again.
        pub fn keep_channels(&self) {
            let temp = format!("{CHOICE}.{}.tmp", std::process::id());
            std::fs::remove_dir(self.here.state.join(temp)).unwrap();
        }

        /// There is a choice of a channel, and it cannot be read.
        pub fn spoil_choice(&self) {
            std::fs::create_dir_all(&self.here.state).unwrap();
            std::fs::write(self.here.state.join(CHOICE), "{").unwrap();
        }

        /// The state folder is removed, with what it kept.
        pub fn forget_state(&self) {
            std::fs::remove_dir_all(&self.here.state).unwrap();
        }

        /// The build in place is installed again, as `install.sh --channel stable` does.
        pub fn install_again(&self) {
            let version = self.installed();
            std::fs::remove_file(&self.here.binary).unwrap();
            self.put_version(&version);
        }

        /// Gamme is closed, and started again from the binary in place.
        pub fn start_again(&mut self) {
            let version = Version::parse(&self.installed()).unwrap();
            let stable = version.pre.is_empty();
            self.here.channel = if stable { "stable" } else { "beta" }.into();
            self.here.branch = if stable { "main" } else { "dev" }.into();
            self.here.version = version;
            self.here.running = file_id(&self.here.binary).unwrap();
            self.here.stamp = Stamp::of(&self.here.binary);
        }

        pub fn requests(&self) -> usize {
            self.served.lock().unwrap().asked.len()
        }

        /// Whether an address holding `part` was asked for.
        pub fn asked(&self, part: &str) -> bool {
            let served = self.served.lock().unwrap();
            served.asked.iter().any(|path| path.contains(part))
        }

        /// The version of the binary in place, read from its text.
        pub fn installed(&self) -> String {
            let text = std::fs::read_to_string(&self.here.binary).unwrap();
            let mut words = text.split_whitespace().skip_while(|word| *word != "'gamme");
            words.nth(1).unwrap_or_default().to_owned()
        }

        /// Whether the binary is alone in its folder.
        pub fn nothing_left(&self) -> bool {
            let folder = self.here.binary.parent().unwrap();
            std::fs::read_dir(folder).unwrap().count() == 1
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::testing::{Fake, archive};
    use super::*;

    fn check(fake: &Fake) -> Checked {
        fake.here().check(&Watch::default()).unwrap()
    }

    fn newer(checked: Checked) -> Offer {
        match checked {
            Checked::Newer(offer) => offer,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_alpha_asked_without_its_branch_keeps_the_one_it_was_built_from() {
        let asked = (Some("alpha".to_owned()), None);
        let kept = Choice::default();
        let following = followed(asked, &kept, ("alpha", "feat/x"));
        assert_eq!(following.branch.as_deref(), Some("feat/x"));
        // Kept, it is what a stable build then follows.
        let folder = tempfile::tempdir().unwrap();
        remember_choice(folder.path(), &following);
        let later = followed((None, None), &remembered(folder.path()), ("stable", "main"));
        assert_eq!(later, following);
    }

    #[test]
    fn what_is_followed_is_asked_then_kept_then_the_build_s() {
        let kept = |channel: &str, branch: Option<&str>| Choice {
            channel: Some(channel.into()),
            branch: branch.map(str::to_owned),
        };
        let of = |asked: Option<&str>, kept: &Choice, built| {
            let Following { channel, branch } =
                followed((asked.map(str::to_owned), None), kept, built);
            (channel, branch.unwrap_or_default())
        };
        let is = |channel: &str, branch: &str| (channel.to_owned(), branch.to_owned());
        let none = Choice::default();
        assert_eq!(of(None, &none, ("local", "")), is("stable", ""));
        assert_eq!(of(None, &none, ("beta", "dev")), is("beta", ""));
        assert_eq!(of(None, &none, ("alpha", "feat/x")), is("alpha", "feat/x"));
        let other = kept("alpha", Some("feat/y"));
        assert_eq!(of(None, &other, ("alpha", "feat/x")), is("alpha", "feat/y"));
        let beta = kept("beta", None);
        assert_eq!(of(None, &beta, ("alpha", "feat/x")), is("beta", ""));
        assert_eq!(of(Some("stable"), &beta, ("beta", "dev")), is("stable", ""));
    }

    #[test]
    fn a_beta_s_notes_are_those_the_build_lacks() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.3.0", "- Old news. (#1)");
        fake.release("0.4.0-beta.1", "- One. (#2)");
        fake.release("0.4.0-beta.2", "- One. (#2)\n- Two. (#3)");
        fake.release("0.4.0-beta.3", "- One. (#2)\n- Two. (#3)\n- Three. (#4)");
        fake.release(
            "0.4.0-beta.4",
            "- One. (#2)\n- Two, said again. (#3)\n- Three. (#4)\n- Four, (as it was)",
        );
        let offer = newer(check(&fake));
        assert_eq!(offer.version.to_string(), "0.4.0-beta.4");
        assert_eq!(offer.notes, ["Three.", "Four, (as it was)"]);
    }

    #[test]
    fn the_notes_of_every_stable_release_passed_are_read() {
        let fake = Fake::new("0.2.0", "stable", "main");
        fake.release("0.2.0", "- Had. (#1)");
        fake.release("0.3.0", "- Three. (#2)");
        fake.release("0.4.0-beta.1", "- Four, in a beta. (#3)");
        fake.release("0.4.0", "- Four. (#3)");
        fake.release("0.5.0-beta.1", "- Not yet. (#4)");
        let offer = newer(check(&fake));
        assert_eq!(offer.version.to_string(), "0.4.0");
        assert_eq!(offer.notes, ["Three.", "Four."]);
    }

    #[test]
    fn a_beta_build_no_longer_published_lacks_what_the_nearest_one_before_it_does() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0-beta.1", "- One. (#2)");
        fake.release("0.4.0", "- One. (#2)\n- Two. (#3)");
        let offer = newer(check(&fake));
        assert_eq!(offer.notes, ["Two."]);
    }

    #[test]
    fn a_check_downloads_nothing_and_says_the_same_and_the_older() {
        let fake = Fake::new("0.4.0", "stable", "main");
        fake.release("0.4.0", "");
        assert_eq!(check(&fake), Checked::UpToDate);
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.3.0", "");
        fake.here().follow("stable").unwrap();
        let older = Version::parse("0.3.0").unwrap();
        assert_eq!(check(&fake), Checked::Older(older));
        assert!(!fake.asked("tar.gz"));
    }

    #[test]
    fn a_choice_that_cannot_be_read_is_told_from_none() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        let here = fake.here();
        let channel = |following: Option<Following>| following.map(|it| it.channel);
        assert_eq!(channel(here.following_for_sure()).as_deref(), Some("beta"));
        here.follow("stable").unwrap();
        assert_eq!(
            channel(here.following_for_sure()).as_deref(),
            Some("stable")
        );
        fake.spoil_choice();
        assert_eq!(here.following_for_sure(), None);
        assert_eq!(here.following().channel, "beta", "what the build follows");
    }

    #[test]
    fn an_alpha_follows_its_own_branch() {
        let fake = Fake::new("0.4.0-alpha.feat-x.1", "alpha", "feat/x");
        fake.release("0.4.0-alpha.feat-x.2", "");
        fake.release("0.4.0-alpha.feat-y.9", "");
        fake.release("0.4.0-beta.9", "");
        let offer = newer(check(&fake));
        assert_eq!(offer.version.to_string(), "0.4.0-alpha.feat-x.2");
    }

    #[test]
    fn a_newer_build_is_put_in_place_and_a_stable_one_on_beta_keeps_the_channel() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let here = fake.here();
        let offer = newer(check(&fake));
        let watch = Watch::default();
        assert_eq!(here.install(&offer, &watch).unwrap().version, "0.4.0");
        assert_eq!(watch.received(), offer.size.unwrap());
        assert_eq!(fake.installed(), "0.4.0");
        assert!(fake.nothing_left());
        assert_eq!(
            remembered(here.state()).channel.as_deref(),
            Some("beta"),
            "its binary says stable"
        );
        // The window that did it, or another one, now finds it there and downloads no more.
        let before = fake.requests();
        assert_eq!(check(&fake), Checked::Installed("0.4.0".to_owned()));
        assert_eq!(here.install(&offer, &watch).unwrap().version, "0.4.0");
        assert_eq!(fake.requests(), before);
    }

    #[test]
    fn a_wrong_sum_replaces_nothing_and_leaves_nothing() {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        fake.wrong_sum("0.4.0");
        let here = fake.here();
        let offer = newer(check(&fake));
        let error = here.install(&offer, &Watch::default()).unwrap_err();
        assert!(error.is::<WrongSum>(), "{error}");
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_build_that_does_not_start_replaces_nothing() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let broken = archive("0.4.0", "echo 'a library is missing' >&2; exit 127");
        fake.release_of("0.4.0", "", broken);
        let offer = newer(check(&fake));
        let error = fake.here().install(&offer, &Watch::default()).unwrap_err();
        assert!(error.is::<DoesNotStart>(), "{error}");
        assert!(error.to_string().contains("a library is missing"));
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_build_put_there_meanwhile_is_not_undone() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let bytes = archive("0.4.0", "echo 'gamme 0.4.0 (stable, 0123456789ab)'");
        let taken = replace(
            &Launcher::now(&fake.here().data_home),
            &fake.binary(),
            "gamme-0.4.0-x86_64-linux.tar.gz",
            &bytes,
            &Watch::default(),
            || Some(Placed::Other("0.5.0".to_owned())),
            flush,
        );
        assert_eq!(taken.unwrap().0, Placed::Other("0.5.0".to_owned()));
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_build_uninstalled_meanwhile_is_not_put_back() {
        let fake = Fake::new("0.3.0", "stable", "main");
        // Asked for its version once it is unpacked, before the update has its turn.
        let script = format!(
            "rm '{}'; echo 'gamme 0.4.0 (stable, 0123456789ab)'",
            fake.binary().display()
        );
        fake.release_of("0.4.0", "", archive("0.4.0", &script));
        let offer = newer(check(&fake));
        let error = fake.here().install(&offer, &Watch::default()).unwrap_err();
        assert!(
            error.to_string().contains("was uninstalled meanwhile"),
            "{error}"
        );
        let folder = fake.binary().parent().unwrap().to_owned();
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
        // Gone before the download, nothing is asked for.
        let before = fake.requests();
        let error = fake.here().install(&offer, &Watch::default()).unwrap_err();
        assert!(
            error.to_string().contains("was uninstalled meanwhile"),
            "{error}"
        );
        assert_eq!(fake.requests(), before);
    }

    #[test]
    fn a_launcher_entry_removed_meanwhile_is_not_put_back() {
        for removed in [true, false] {
            let fake = Fake::new("0.3.0", "stable", "main");
            let entry = desktop::entry_path(&fake.here().data_home);
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            std::fs::write(&entry, "[Desktop Entry]\nExec=/before/gamme\n").unwrap();
            // Asked for its version once it is unpacked, before the update has its turn: it makes its
            // own launcher's files then, and removes the entry in place as an uninstall does.
            let removes = if removed {
                format!("rm '{}'", entry.display())
            } else {
                ":".to_owned()
            };
            let script = format!(
                "share=\"${{0%/*}}/share\"; mkdir -p \"$share/applications\" \"$share/icons/hicolor\"\n\
                 echo Exec=gamme >\"$share/applications/gamme.desktop\"\n\
                 {removes}; echo 'gamme 0.4.0 (stable, 0123456789ab)'"
            );
            fake.release_of("0.4.0", "", archive("0.4.0", &script));
            let offer = newer(check(&fake));
            let mut here = fake.here();
            here.had_entry = Launcher::now(&here.data_home).had_entry;
            here.install(&offer, &Watch::default()).unwrap();
            assert!(fake.nothing_left());
            match std::fs::read_to_string(&entry) {
                Ok(entry) => assert!(!removed && !entry.contains("/before/"), "{entry}"),
                Err(_) => assert!(removed, "the entry is written when it was left alone"),
            }
        }
    }

    /// Puts 0.4.0 in the place of `fake`'s build, as `gamme update` does.
    fn update(fake: &Fake, flush: impl Fn(&Path) -> std::io::Result<()>) -> Result<Placed> {
        let binary = fake.binary();
        let new = Version::parse("0.4.0").unwrap();
        replace(
            &Launcher::now(&fake.here().data_home),
            &binary,
            "gamme-0.4.0-x86_64-linux.tar.gz",
            &archive("0.4.0", "echo 'gamme 0.4.0 (stable, 0123456789ab)'"),
            &Watch::default(),
            || newer_in_place(&binary, &new, None).map(Placed::Other),
            flush,
        )
        .map(|(placed, _)| placed)
    }

    #[test]
    fn a_new_build_is_on_the_disk_before_it_replaces_the_old_one_and_its_folder_after() {
        let fake = Fake::new("0.3.0", "stable", "main");
        // What was flushed, and the build in place then.
        let flushed = std::cell::RefCell::new(Vec::new());
        let version = update(&fake, |path| {
            flushed
                .borrow_mut()
                .push((path.to_owned(), fake.installed()));
            Ok(())
        });
        assert_eq!(version.unwrap(), Placed::New("0.4.0".to_owned()));
        let flushed = flushed.into_inner();
        assert_eq!(flushed.len(), 2, "{flushed:?}");
        assert!(flushed[0].0.ends_with("gamme-0.4.0/gamme"), "{flushed:?}");
        assert_eq!(flushed[0].1, "0.3.0");
        let folder = fake.binary().parent().unwrap().to_owned();
        assert_eq!(flushed[1], (folder, "0.4.0".to_owned()));
    }

    #[test]
    fn a_new_build_that_cannot_be_flushed_replaces_nothing() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let error = update(&fake, |_| Err(std::io::Error::other("the disk is full"))).unwrap_err();
        assert!(error.to_string().contains("the disk is full"), "{error}");
        assert_eq!(fake.here().answers().unwrap(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_folder_that_cannot_be_flushed_undoes_nothing() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let version = update(&fake, |path| {
            if path.is_dir() {
                return Err(std::io::Error::other("not here"));
            }
            Ok(())
        });
        assert_eq!(version.unwrap(), Placed::New("0.4.0".to_owned()));
        assert_eq!(fake.installed(), "0.4.0");
        assert!(fake.nothing_left());
    }

    /// Whether an update holds the folder of `fake`'s binary.
    fn is_held(fake: &Fake) -> bool {
        is_locked(std::fs::File::open(fake.binary().parent().unwrap()).unwrap())
    }

    /// Whether another holds `folder` locked. The lock taken to know it is given back, not left to
    /// the file's closing: a program started meanwhile, by the update itself or by another test,
    /// shares it until it runs, and the next look would take it for the update's.
    fn is_locked(folder: std::fs::File) -> bool {
        match folder.try_lock() {
            Ok(()) => {
                folder.unlock().unwrap();
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(error)) => panic!("no lock here: {error}"),
        }
    }

    #[test]
    fn looking_whether_the_folder_is_held_does_not_hold_it() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let folder = std::fs::File::open(fake.binary().parent().unwrap()).unwrap();
        // What a program started meanwhile has of it, until it runs.
        let _shared = folder.try_clone().unwrap();
        assert!(!is_locked(folder));
        assert!(!is_held(&fake), "the look before still holds it");
    }

    /// Waits until it is held, or no longer is; false when that takes longer than `within`. A program
    /// started meanwhile shares a lock until it runs: one let go can be seen held a moment.
    fn becomes_held(fake: &Fake, held: bool, within: Duration) -> bool {
        let until = Instant::now() + within;
        while is_held(fake) != held {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Only a failure takes it: more than an update may, its new build's start included
    /// ([`STARTS_WITHIN`]).
    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn the_build_in_place_is_read_and_replaced_while_the_folder_is_held() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let held = std::cell::RefCell::new(Vec::new());
        let replaced = replace(
            &Launcher::now(&fake.here().data_home),
            &fake.binary(),
            "gamme-0.4.0-x86_64-linux.tar.gz",
            &archive("0.4.0", "echo 'gamme 0.4.0 (stable, 0123456789ab)'"),
            &Watch::default(),
            || {
                held.borrow_mut().push(("read", is_held(&fake)));
                None
            },
            |path| {
                if path.is_dir() {
                    held.borrow_mut().push(("replaced", is_held(&fake)));
                }
                Ok(())
            },
        );
        let (placed, turn) = replaced.unwrap();
        assert_eq!(placed, Placed::New("0.4.0".to_owned()));
        assert_eq!(held.into_inner(), [("read", true), ("replaced", true)]);
        assert!(is_held(&fake), "the channel is still to be kept");
        drop(turn);
        assert!(becomes_held(&fake, false, LONG));
    }

    #[test]
    fn an_update_waits_for_another_s_turn_then_keeps_its_newer_build() {
        let fake = Fake::new("0.3.0", "stable", "main");
        let other = std::fs::File::open(fake.binary().parent().unwrap()).unwrap();
        other.lock().unwrap();
        let ended = AtomicBool::new(false);
        let (ready, unpacked) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let (fake, ended) = (&fake, &ended);
            let update = scope.spawn(move || {
                let binary = fake.binary();
                replace(
                    &Launcher::now(&fake.here().data_home),
                    &binary,
                    "gamme-0.4.0-x86_64-linux.tar.gz",
                    &archive("0.4.0", "echo 'gamme 0.4.0 (stable, 0123456789ab)'"),
                    &Watch::default(),
                    || {
                        assert!(ended.load(Relaxed), "it did not wait");
                        let new = Version::parse("0.4.0").unwrap();
                        newer_in_place(&binary, &new, None).map(Placed::Other)
                    },
                    |_| {
                        let _ = ready.send(());
                        Ok(())
                    },
                )
                .unwrap()
                .0
            });
            unpacked.recv().unwrap();
            fake.put_version("0.5.0");
            ended.store(true, Relaxed);
            drop(other);
            assert_eq!(update.join().unwrap(), Placed::Other("0.5.0".to_owned()));
        });
        assert_eq!(fake.installed(), "0.5.0");
        assert!(fake.nothing_left());
    }

    /// Checks that the folder of the binary is held while `act` keeps a channel: the file it writes
    /// is a full pipe, where it waits until what fills it is read. The folder is looked at once the
    /// file is open, so whatever time `act` took to come to it. A pipe cannot be flushed to the disk:
    /// `act` then always fails to keep the channel, with "Invalid argument", which is not what is
    /// looked at.
    fn held_while_kept(fake: &Fake, act: impl FnOnce() + Send) {
        use std::io::{Read as _, Write as _};
        use std::os::unix::fs::OpenOptionsExt as _;
        assert!(becomes_held(fake, false, LONG));
        let state = fake.here().state;
        config::private_folder(&state).unwrap();
        let pipe = state.join(format!("{CHOICE}.{}.tmp", std::process::id()));
        let made = Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        // Open for both, it waits for no other side; and it fails rather than waits when it is full.
        let mut full = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&pipe)
            .unwrap();
        // Whole pages: no room is left in the last one.
        let mut page = [0; 4096];
        while full.write(&page).is_ok() {}
        let its_id = file_id(&pipe);
        // How many times this process has the pipe open: the writer is there from the second on.
        let opened = || {
            std::fs::read_dir("/proc/self/fd")
                .unwrap()
                .filter(|open| file_id(&open.as_ref().unwrap().path()) == its_id)
                .count()
        };
        let (kept, stays) = std::thread::scope(|scope| {
            let acts = scope.spawn(act);
            let mut kept = false;
            while !kept && !acts.is_finished() {
                std::thread::sleep(Duration::from_millis(5));
                kept = opened() > 1;
            }
            let stays = kept && !becomes_held(fake, false, Duration::from_secs(1));
            // The writer goes on.
            while full.read(&mut page).is_ok_and(|read| read > 0) {}
            (kept, stays)
        });
        assert!(kept, "no channel was kept");
        assert!(stays, "the folder was let go before the channel was kept");
    }

    #[test]
    fn the_channel_is_kept_while_the_folder_is_held() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let here = fake.here();
        let offer = newer(check(&fake));
        held_while_kept(&fake, || {
            here.install(&offer, &Watch::default()).unwrap();
        });
        assert_eq!(fake.installed(), "0.4.0");
        held_while_kept(&fake, || {
            let _ = here.follow("stable");
        });
        assert!(becomes_held(&fake, false, LONG));
    }

    #[test]
    #[should_panic(expected = "the folder was let go before the channel was kept")]
    fn a_folder_let_go_before_the_save_is_seen_however_long_the_steps_before_take() {
        let fake = Fake::new("0.3.0", "stable", "main");
        held_while_kept(&fake, || {
            let held = hold(fake.binary().parent().unwrap(), &Watch::default()).unwrap();
            // The slow steps before the save, longer than the folder is looked at.
            std::thread::sleep(Duration::from_millis(1500));
            drop(held);
            let _ = remember(fake.here().state(), &Choice::default());
        });
    }

    #[test]
    fn a_channel_chosen_since_a_build_was_found_is_not_undone() {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let here = fake.here();
        let offer = newer(check(&fake));
        here.follow("stable").unwrap();
        let error = here.install(&offer, &Watch::default()).unwrap_err();
        assert!(error.is::<ChannelChanged>(), "{error}");
        assert_eq!(fake.installed(), "0.4.0-beta.2");
        assert_eq!(here.following().channel, "stable");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_cancel_is_heard_while_another_update_holds_the_folder() {
        let fake = Fake::new("0.3.0", "stable", "main");
        // The new build says when it ran: it is unpacked then, and only the other's turn is left.
        let ran = fake.config();
        let says = "echo 'gamme 0.4.0 (stable, 0123456789ab)'";
        let script = format!("{says}; : >'{}'", ran.display());
        fake.release_of("0.4.0", "", archive("0.4.0", &script));
        let here = fake.here();
        let offer = newer(check(&fake));
        let other = std::fs::File::open(fake.binary().parent().unwrap()).unwrap();
        other.lock().unwrap();
        let watch = Watch::default();
        let error = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !ran.exists() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                watch.cancel();
            });
            here.install(&offer, &watch).unwrap_err()
        });
        assert!(error.is::<Cancelled>(), "{error}");
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn a_newer_build_in_place_stays_unless_another_channel_was_asked_for() {
        let of = |channel: &str, branch: Option<&str>| {
            Some(Following {
                channel: channel.into(),
                branch: branch.map(str::to_owned),
            })
        };
        let (stable, beta) = (of("stable", None), of("beta", None));
        let (x, y) = (of("alpha", Some("feat/x")), of("alpha", Some("feat/y")));
        // Every wrong line is said, not the first alone.
        let mut wrong = Vec::new();
        for (there, new, asked, stays) in [
            ("0.5.0", "0.4.0", &None, true),
            ("0.5.0", "0.5.0", &None, false),
            ("0.5.0", "0.6.0", &None, false),
            ("0.5.0", "0.4.0", &stable, true),
            // The beta channel gives stable releases too.
            ("0.5.0", "0.5.0-beta.3", &beta, true),
            ("0.5.0", "0.4.0-alpha.feat-x.1", &x, false),
            ("0.5.0-beta.2", "0.4.0", &None, true),
            ("0.5.0-beta.2", "0.4.0", &stable, false),
            ("0.5.0-beta.10", "0.5.0-beta.9", &beta, true),
            ("0.5.0-alpha.feat-x.3", "0.5.0-alpha.feat-x.2", &x, true),
            ("0.5.0-alpha.feat-x.3", "0.4.0-alpha.feat-y.9", &y, false),
            ("0.5.0-alpha.feat-x.3", "0.4.0-beta.9", &beta, false),
        ] {
            let fake = Fake::new(there, "stable", "main");
            let new = Version::parse(new).unwrap();
            let kept = newer_in_place(&fake.binary(), &new, asked.as_ref());
            if kept.as_deref() != stays.then_some(there) {
                wrong.push(format!("{there} in place, {new} for {asked:?}: {kept:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        let fake = Fake::new("0.5.0", "stable", "main");
        fake.break_installed("a library is missing");
        let new = Version::parse("0.4.0").unwrap();
        assert_eq!(newer_in_place(&fake.binary(), &new, None), None);
    }

    /// Cancels `watch` once an address ending with `end` was asked for.
    fn cancel_at(fake: &Fake, end: &str, watch: &Watch) {
        while !fake.asked(end) {
            std::thread::sleep(Duration::from_millis(5));
        }
        watch.cancel();
    }

    #[test]
    fn a_cancel_stops_a_sum_or_a_check_that_hangs() {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        let here = fake.here();
        let offer = newer(check(&fake));
        fake.stall(".sha256");
        let watch = Watch::default();
        let error = std::thread::scope(|scope| {
            scope.spawn(|| cancel_at(&fake, ".sha256", &watch));
            here.install(&offer, &watch).unwrap_err().to_string()
        });
        assert_eq!(error, Cancelled.to_string());
        assert_eq!(fake.installed(), "0.3.0");

        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        fake.stall("/latest");
        let watch = Watch::default();
        let error = std::thread::scope(|scope| {
            scope.spawn(|| cancel_at(&fake, "/latest", &watch));
            fake.here().check(&watch).unwrap_err().to_string()
        });
        assert_eq!(error, Cancelled.to_string());
    }

    #[test]
    fn a_download_that_hangs_is_cancelled_and_leaves_nothing() {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        fake.stall(".tar.gz");
        let here = fake.here();
        let offer = newer(check(&fake));
        let watch = Watch::default();
        let error = std::thread::scope(|scope| {
            scope.spawn(|| cancel_at(&fake, ".tar.gz", &watch));
            here.install(&offer, &watch).unwrap_err().to_string()
        });
        assert_eq!(error, Cancelled.to_string());
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn an_archive_larger_than_published_is_not_read_to_its_end() {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        let here = fake.here();
        let mut offer = newer(check(&fake));
        offer.size = Some(10);
        let error = here.install(&offer, &Watch::default()).unwrap_err();
        assert!(error.to_string().contains("larger than it should be"));
        assert_eq!(fake.installed(), "0.3.0");
    }

    #[test]
    fn an_older_build_is_never_installed_from_the_window() {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "");
        let mut offer = newer(check(&fake));
        offer.version = Version::parse("0.2.0").unwrap();
        assert!(fake.here().install(&offer, &Watch::default()).is_err());
        assert!(!fake.asked("tar.gz"));
    }

    #[test]
    fn an_archive_whose_gamme_is_a_link_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("gamme-0.4.0")).unwrap();
        std::os::unix::fs::symlink("/bin/true", folder.path().join("gamme-0.4.0/gamme")).unwrap();
        let packed = Command::new("tar")
            .args(["-czf", "-", "-C"])
            .arg(folder.path())
            .arg("gamme-0.4.0")
            .output()
            .unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release_of("0.4.0", "", packed.stdout);
        let offer = newer(check(&fake));
        assert!(fake.here().install(&offer, &Watch::default()).is_err());
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[test]
    fn github_is_read_over_https_alone() {
        let github = Api("https://api.github.com/repos/a/b".into());
        assert_eq!(github.protocols(), "=https");
        // And `curl` is held to it.
        let fake = Fake::new("0.3.0", "stable", "main");
        let plain = format!("{}/releases/latest", fake.here().api.0);
        assert!(curl(&github, &plain, &[], MOST_TEXT, &Watch::default()).is_err());
        assert_eq!(fake.requests(), 0);
    }

    /// A release of `version`, published at `at` (UTC, one shape; none for a draft).
    fn release(version: &str, at: Option<&str>) -> Value {
        json!({
            "tag_name": format!("v{version}"),
            "published_at": at,
            "assets": [
                {"browser_download_url": format!("https://example.test/gamme-{version}-x86_64-linux.tar.gz")},
                {"browser_download_url": format!("https://example.test/gamme-{version}-x86_64-linux.tar.gz.sha256")},
            ],
        })
    }

    fn version_taken(url: Option<String>) -> Option<String> {
        Some(version_of(url?.rsplit('/').next()?)?.to_string())
    }

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn an_archive_name_gives_its_version() {
        let name = "gamme-0.3.0-beta.12-x86_64-linux.tar.gz";
        assert_eq!(
            version_of(name),
            Some(Version::parse("0.3.0-beta.12").unwrap())
        );
        assert_eq!(version_of("gamme-0.3.0-x86_64-linux.tar.gz.sha256"), None);
        assert_eq!(version_of("rature-0.3.0-x86_64-linux.tar.gz"), None);
    }

    #[test]
    fn only_archives_for_this_machine_are_offered() {
        let release = json!({"assets": [
            {"browser_download_url": "https://x.test/gamme-1.0.0-x86_64-linux.tar.gz"},
            {"browser_download_url": "https://x.test/gamme-1.0.0-x86_64-linux.tar.gz.sha256"},
            {"browser_download_url": "https://x.test/gamme-1.0.0-aarch64-linux.tar.gz"},
        ]});
        assert_eq!(
            archives(&release),
            ["https://x.test/gamme-1.0.0-x86_64-linux.tar.gz"]
        );
    }

    #[test]
    fn the_beta_is_the_one_published_last_never_a_draft() {
        let releases = [
            release("0.2.0-beta.13", None),
            release("0.1.2-beta.3", Some("2026-11-10T09:00:00Z")),
            release("0.2.0-beta.12", Some("2026-11-08T09:00:00Z")),
        ];
        assert_eq!(
            version_taken(latest_published(&releases)).as_deref(),
            Some("0.1.2-beta.3"),
            "published last, not the highest, not the draft"
        );
    }

    #[test]
    fn an_alpha_of_a_branch_named_beta_is_no_beta() {
        assert!(is_beta("v0.2.0-beta.12"));
        for other in [
            "v0.2.0-alpha.feat-7-beta.3",
            "v0.2.0",
            "v0.2.0-beta.x",
            "0.2.0-beta.1",
        ] {
            assert!(!is_beta(other), "{other}");
        }
    }

    #[test]
    fn the_beta_channel_never_lags_behind_stable() {
        let url = |version: &str| {
            Some(format!(
                "https://example.test/gamme-{version}-x86_64-linux.tar.gz"
            ))
        };
        let taken = |beta, stable| version_taken(highest(beta, stable));
        let beta = "0.2.0-beta.12";
        assert_eq!(taken(url(beta), url("0.2.0")).as_deref(), Some("0.2.0"));
        assert_eq!(taken(url(beta), url("0.10.0")).as_deref(), Some("0.10.0"));
        assert_eq!(taken(url(beta), url("0.1.9")).as_deref(), Some(beta));
        assert_eq!(taken(url(beta), None).as_deref(), Some(beta));
        assert_eq!(taken(None, url("0.1.9")).as_deref(), Some("0.1.9"));
        assert_eq!(taken(None, None), None);
    }

    #[test]
    fn only_an_alpha_s_build_knows_a_branch_of_alphas() {
        assert_eq!(alpha_branch("alpha", "feat/x"), Some("feat/x"));
        assert_eq!(alpha_branch("alpha", ""), None);
        assert_eq!(alpha_branch("beta", "dev"), None);
        assert_eq!(alpha_branch("stable", "main"), None);
        assert_eq!(alpha_branch("local", ""), None);
    }

    #[test]
    fn a_stable_release_taken_on_beta_keeps_the_channel() {
        let stable = Version::parse("0.2.0").unwrap();
        let beta = Version::parse("0.2.0-beta.12").unwrap();
        assert!(leaves_beta("beta", Some(&stable)));
        assert!(!leaves_beta("beta", Some(&beta)));
        assert!(!leaves_beta("stable", Some(&stable)));
        assert!(!leaves_beta("beta", None));
    }

    #[test]
    fn an_alpha_is_the_highest_of_its_own_branch() {
        let releases = [
            release("0.2.0-alpha.feat-a-b.3", Some("2026-11-10T12:00:00Z")),
            release("0.2.0-alpha.feat-a-b.10", Some("2026-11-09T10:00:00Z")),
            release("0.2.0-alpha.feat-a-b-c.20", Some("2026-11-09T12:00:00Z")),
            release("0.2.0-alpha.feat-a.30", Some("2026-11-09T11:00:00Z")),
            release("0.2.0-alpha.feat-a.31", None),
        ];
        let of = |branch: &str| version_taken(highest_alpha(&releases, &slug(branch)));
        assert_eq!(of("feat/a_b").as_deref(), Some("0.2.0-alpha.feat-a-b.10"));
        assert_eq!(of("feat/a").as_deref(), Some("0.2.0-alpha.feat-a.30"));
        assert_eq!(of("feat/none"), None);
    }

    #[test]
    fn a_branch_slug_is_made_as_ci_makes_it() {
        assert_eq!(slug("feat/12-search"), "feat-12-search");
        assert_eq!(slug("fix/a_b.c"), "fix-a-b-c");
    }

    #[test]
    fn an_exact_version_is_a_semantic_version_and_nothing_else() {
        assert!(exact("0.1.0").is_ok());
        assert!(exact("0.2.0-beta.12").is_ok());
        for bad in ["1.2", "v1.2.3", "01.2.3", "1.2.3/../x", "1.2.3+build", ""] {
            assert!(exact(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_the_very_name_of_an_update_s_folder_is_one() {
        assert_eq!(made_by(&work_name(4321, 0)), Some(4321));
        assert_eq!(made_by(&work_name(4321, 99)), Some(4321));
        for other in [
            ".gamme-update-4321",
            ".gamme-update-4321-",
            ".gamme-update-4321-100",
            ".gamme-update-4321-0.bak",
            ".gamme-update-4321-0-1",
            ".gamme-update-4321-00",
            ".gamme-update-04321-0",
            ".gamme-update-+4321-0",
            ".gamme-update-0-0",
            ".gamme-update-49999999-0",
            ".gamme-update--0",
            ".gamme-update-mine-0",
            "gamme-update-4321-0",
        ] {
            assert_eq!(made_by(other), None, "{other}");
        }
    }

    #[test]
    fn the_sum_is_written_as_sha256sum_does() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn the_arguments_are_checked_before_anything_is_asked() {
        assert_eq!(parse(args("")).unwrap(), Request::default());
        let beta = parse(args("--channel beta --force")).unwrap();
        assert_eq!(beta.channel.as_deref(), Some("beta"));
        assert!(beta.force);
        let alpha = parse(args("--channel alpha --branch feat/x")).unwrap();
        assert_eq!(alpha.branch.as_deref(), Some("feat/x"));
        for bad in [
            "--channel",
            "--channel nightly",
            "--branch feat/x",
            "--channel beta --branch feat/x",
            "--version 0.1.0 --channel beta",
            "--version 0.1.0 --branch feat/x",
            "--version 1.2",
            "--bogus",
        ] {
            assert!(parse(args(bad)).is_err(), "{bad}");
        }
    }
}
