//! Updating from the window (`docs/releases.md`, "From the window"): looks for a newer build at the
//! start and every [`EVERY`], says it, downloads it when the player asks, and starts Gamme again on
//! it when they ask. The work is `update.rs`'s, the same as `gamme update`'s, off the main thread;
//! what it looks like is `update_view.rs`.
//!
//! While a piece is open ([`Updates::set_playing`]) nothing is looked for, said or restarted; a
//! download already asked for goes on, silently. A failure is kept to be read where updates are
//! shown, never a toast.
//!
//! A build put in place is run by the next start: a window goes on from the file it was started
//! from.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, Task};
use serde::{Deserialize, Serialize};

use crate::update::{
    Cancelled, ChannelChanged, Checked, DoesNotStart, Following, Here, Installed, Offer, Offline,
    Watch, WrongSum,
};
use crate::{config, last_writes};

/// How often a newer build is looked for while the window stays open.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often the progress of a download is drawn.
const REDRAW: Duration = Duration::from_millis(100);

/// Why something failed, for the player.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Offline,
    WrongSum,
    DoesNotStart(String),
    Cancelled,
    ChannelChanged,
    Other(String),
}

impl Trouble {
    fn of(error: Box<dyn std::error::Error>) -> Self {
        if error.is::<Offline>() {
            Self::Offline
        } else if error.is::<WrongSum>() {
            Self::WrongSum
        } else if let Some(DoesNotStart(why)) = error.downcast_ref() {
            Self::DoesNotStart(why.clone())
        } else if error.is::<Cancelled>() {
            Self::Cancelled
        } else if error.is::<ChannelChanged>() {
            Self::ChannelChanged
        } else {
            Self::Other(error.to_string())
        }
    }

    fn why(&self) -> &str {
        match self {
            Self::Other(why) | Self::DoesNotStart(why) => why,
            Self::ChannelChanged => "another channel was chosen meanwhile",
            _ => "no connection",
        }
    }
}

/// Where the update stands.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Nothing newer is known.
    Nothing,
    /// The channel's latest, older than this build.
    Older(String),
    Available(Offer),
    Downloading(Offer),
    /// In place: the next start is this version. Its notes, when they were read.
    Ready {
        version: String,
        notes: Vec<String>,
    },
}

/// When the channel was last read, kept in the state folder to be said at the next start.
#[derive(Serialize, Deserialize)]
struct LastCheck {
    at: u64,
}

const LAST_CHECK: &str = "update-check.json";

fn last_check(state: &Path) -> Option<u64> {
    let bytes = std::fs::read(state.join(LAST_CHECK)).ok()?;
    let kept: LastCheck = serde_json::from_slice(&bytes).ok()?;
    Some(kept.at)
}

fn keep_check(state: &Path, at: u64) {
    // Said only: a failure to keep it costs nothing.
    if let Ok(bytes) = serde_json::to_vec(&LastCheck { at }) {
        let _ = config::write_private(state, LAST_CHECK, &bytes);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The binary to run once the window has closed, when a restart was asked.
static RESTART: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The restart asked for, once: `main.rs` runs it when the window has closed.
pub fn restart_asked() -> Option<PathBuf> {
    RESTART.lock().ok()?.take()
}

fn quit_to(binary: PathBuf, cx: &mut App) {
    if let Ok(mut restart) = RESTART.lock() {
        *restart = Some(binary);
    }
    cx.quit();
}

pub struct Updates {
    /// The build that runs; none when it cannot tell where it is installed, and nothing is done.
    here: Option<Here>,
    following: Option<Following>,
    /// Whether it looks for a newer build by itself: the settings', once they are read.
    checks: bool,
    checking: bool,
    /// Stops the check under way.
    looking: Arc<Watch>,
    /// A channel chosen is being kept: nothing else is chosen or downloaded until it is.
    choosing: bool,
    /// How many channels were chosen here.
    choices: u64,
    /// Told apart from a check whose channel is no longer the one followed.
    turn: u64,
    /// When the channel was last read, and whether it was since the window opened.
    checked: Option<u64>,
    fresh: bool,
    check_failed: Option<Trouble>,
    download_failed: Option<Trouble>,
    restart_failed: Option<String>,
    /// The build in place was brought by the beta channel, which could not be kept.
    beta_lost: bool,
    /// The same of the update that put this very build in place, asked once ([`Self::ask_lost`]),
    /// and whether a channel was chosen since.
    lost_before: bool,
    lost_asked: bool,
    chosen: bool,
    state: State,
    watch: Arc<Watch>,
    /// A piece is open; a check came due meanwhile.
    playing: bool,
    due: bool,
    /// Something a restart would cut (an import).
    held: bool,
    /// Leaves for the binary in place; a test's own does not quit.
    leave: fn(PathBuf, &mut App),
}

impl Updates {
    /// Those of the build `here`, with the settings of the folder `config`; `playing` when the
    /// window opens on a piece.
    pub fn new(
        here: Option<Here>,
        config: Option<PathBuf>,
        playing: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let updates = Self {
            here,
            following: None,
            checks: false,
            checking: false,
            looking: Arc::default(),
            choosing: false,
            choices: 0,
            turn: 0,
            checked: None,
            fresh: false,
            check_failed: None,
            download_failed: None,
            restart_failed: None,
            beta_lost: false,
            lost_before: false,
            lost_asked: false,
            chosen: false,
            state: State::Nothing,
            watch: Arc::default(),
            playing,
            due: false,
            held: false,
            leave: quit_to,
        };
        let Some(here) = updates.here.clone().filter(|here| !here.is_local()) else {
            return updates;
        };
        cx.spawn(async move |this, cx| {
            let (checks, following, checked) = cx
                .background_executor()
                .spawn(async move {
                    // Settings that cannot be read may say no.
                    let checks = config.is_none_or(|config| {
                        config::read(&config).is_ok_and(|settings| settings.check_updates)
                    });
                    (checks, here.following(), last_check(here.state()))
                })
                .await;
            let read = this.update(cx, |this, cx| {
                this.checks = checks;
                this.following = Some(following);
                this.checked = checked;
                this.ask_lost(cx);
                cx.notify();
            });
            if read.is_err() {
                return;
            }
            while this.update(cx, |this, cx| this.check_by_itself(cx)).is_ok() {
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
        updates
    }

    pub fn here(&self) -> Option<&Here> {
        self.here.as_ref()
    }

    /// The channel followed, once it is read.
    pub fn following(&self) -> Option<&Following> {
        self.following.as_ref()
    }

    pub fn checks(&self) -> bool {
        self.checks
    }

    pub fn checking(&self) -> bool {
        self.checking
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Whether a build downloads or is in place: the channel is not chosen meanwhile, nor read.
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Downloading(_) | State::Ready { .. })
    }

    /// Whether another channel can be chosen now.
    pub fn can_choose(&self) -> bool {
        !self.is_busy() && !self.choosing
    }

    /// Stops the check under way, if there is one, and forgets it: whether there was.
    fn stop_check(&mut self) -> bool {
        let was = std::mem::take(&mut self.checking);
        if was {
            self.looking.cancel();
            self.turn += 1;
        }
        was
    }

    /// Asks whether the update that put this build in place lost the beta channel. It is known once,
    /// so not while a piece is open, where it would not be seen: on the way back then. Each way back
    /// after, and each check, asks whether a channel was chosen elsewhere since.
    fn ask_lost(&mut self, cx: &mut Context<Self>) {
        let Some(here) = self.here.clone().filter(|here| !here.is_local()) else {
            return;
        };
        let again = self.lost_asked;
        if self.playing || (again && !self.lost_before) {
            return;
        }
        self.lost_asked = true;
        cx.spawn(async move |this, cx| {
            let lost = cx
                .background_executor()
                .spawn(async move {
                    if again {
                        here.still_lost()
                    } else {
                        here.beta_lost_before()
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.lost_before = lost;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_by_itself(&mut self, cx: &mut Context<Self>) {
        if !self.checks {
            return;
        }
        if self.playing {
            self.due = true;
        } else {
            self.check(cx);
        }
    }

    /// A piece is open, or no longer: a check it stopped, or that came due meanwhile, is made then.
    pub fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        self.playing = playing;
        self.ask_lost(cx);
        if playing {
            self.due |= self.stop_check();
        } else if std::mem::take(&mut self.due) {
            self.check(cx);
        }
        cx.notify();
    }

    /// Something a restart would cut is under way, or no longer.
    pub fn hold(&mut self, held: bool, cx: &mut Context<Self>) {
        self.held = held;
        cx.notify();
    }

    /// Whether it looks for a newer build by itself, from now on; turned on, it does at once, and
    /// turned off, it stops.
    pub fn set_checks(&mut self, checks: bool, cx: &mut Context<Self>) {
        if self.checks != checks {
            self.checks = checks;
            self.due = false;
            self.stop_check();
            self.check_by_itself(cx);
            cx.notify();
        }
    }

    /// Looks for a newer build now.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let Some(here) = self.here.clone() else {
            return;
        };
        if self.checking || self.is_busy() || here.is_local() {
            return;
        }
        self.checking = true;
        self.looking = Arc::default();
        cx.notify();
        let turn = self.turn;
        let looking = self.looking.clone();
        cx.spawn(async move |this, cx| {
            let (found, at) = cx
                .background_executor()
                .spawn(async move {
                    let found = here.check(&looking).map_err(Trouble::of);
                    let at = now();
                    if found.is_ok() {
                        keep_check(here.state(), at);
                    }
                    (found, at)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.turn == turn {
                    this.checking = false;
                    if !this.is_busy() {
                        this.found(found, at);
                    }
                    this.ask_lost(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn found(&mut self, found: Result<Checked, Trouble>, at: u64) {
        match found {
            Ok(found) => {
                self.checked = Some(at);
                self.fresh = true;
                self.check_failed = None;
                self.download_failed = None;
                self.state = match found {
                    Checked::UpToDate => State::Nothing,
                    Checked::Older(version) => State::Older(version.to_string()),
                    Checked::Newer(offer) => State::Available(offer),
                    Checked::Installed(version) => State::Ready {
                        version,
                        notes: Vec::new(),
                    },
                };
            }
            // What was found before is still there to download.
            Err(why) => self.check_failed = Some(why),
        }
    }

    /// Another channel is followed: what was found on the former one is forgotten, and this one is
    /// looked at unless checks are off.
    fn now_following(&mut self, following: Following, cx: &mut Context<Self>) {
        self.stop_check();
        self.fresh = false;
        self.checked = None;
        self.check_failed = None;
        self.download_failed = None;
        self.state = State::Nothing;
        self.following = Some(following);
        self.check_by_itself(cx);
    }

    /// Follows `channel` from now on, and looks at it unless checks are off.
    pub fn follow(&mut self, channel: &'static str, cx: &mut Context<Self>) {
        let Some(here) = self.here.clone() else {
            return;
        };
        if !self.can_choose() || here.is_local() {
            return;
        }
        self.choosing = true;
        self.choices += 1;
        cx.notify();
        // Gamme quitting waits for it.
        let write = async move {
            let kept = here.follow(channel).map_err(|error| error.to_string());
            (kept, here.following())
        };
        let written = last_writes::spawn(write, cx);
        cx.spawn(async move |this, cx| {
            let Ok((kept, following)) = written.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.choosing = false;
                this.chosen |= kept.is_ok();
                match kept {
                    Ok(()) if !this.is_busy() => this.now_following(following, cx),
                    Ok(()) => this.following = Some(following),
                    Err(why) => toast(Toast::failure("The channel was not kept").detail(why), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Follows the channel chosen elsewhere (`gamme update --channel`, another window), if another one was
    /// since it was read, as [`Self::follow`] does once it is kept: it writes nothing. Not while one chosen
    /// here is being kept, which wins. What it gives is over once that is known.
    pub fn look_at_channel(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let here = self.here.clone().filter(|here| !here.is_local());
        let (Some(here), Some(known), false) = (here, self.following.clone(), self.choosing) else {
            return Task::ready(());
        };
        let choices = self.choices;
        cx.spawn(async move |this, cx| {
            let following = cx
                .background_executor()
                .spawn(async move { here.following_for_sure() })
                .await;
            this.update(cx, |this, cx| {
                // Chosen here, or read with a build put in place, meanwhile.
                if this.choices != choices || this.following.as_ref() != Some(&known) {
                    return;
                }
                let Some(following) = following.filter(|following| *following != known) else {
                    return;
                };
                this.chosen = true;
                if this.is_busy() {
                    this.following = Some(following);
                } else {
                    this.now_following(following, cx);
                }
                cx.notify();
            })
            .ok();
        })
    }

    /// Downloads the build found and puts it in place. Gamme quitting stops it as [`Self::cancel`] does, and
    /// waits for its end: nothing of it is left, or the build is in place and its channel kept.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let (Some(here), State::Available(offer)) = (self.here.clone(), self.state.clone()) else {
            return;
        };
        if self.choosing {
            return;
        }
        self.state = State::Downloading(offer.clone());
        self.download_failed = None;
        self.watch = Arc::default();
        cx.notify();
        let (watch, stop) = (self.watch.clone(), self.watch.clone());
        // The app's, not this entity's, which goes with the window, before the quit.
        let quitting = App::on_app_quit(cx, move |_| {
            stop.cancel();
            async {}
        });
        let wanted = offer.clone();
        let install = async move {
            let installed = here.install(&wanted, &watch).map_err(Trouble::of);
            (installed, here.following())
        };
        let installing = last_writes::spawn(install, cx);
        cx.spawn(async move |this, cx| {
            let _quitting = quitting;
            let Ok((installed, following)) = installing.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.state = match installed {
                    // Chosen elsewhere (`gamme update --channel`): the build found is not offered
                    // again, and why is said until the channel is read.
                    Err(why @ Trouble::ChannelChanged) => {
                        this.now_following(following, cx);
                        this.download_failed = Some(why);
                        cx.notify();
                        return;
                    }
                    Ok(Installed { version, beta_lost }) => {
                        // The build in place may be another's, of a channel chosen with it.
                        this.following = Some(following);
                        this.beta_lost = beta_lost;
                        State::Ready {
                            notes: if version == offer.version.to_string() {
                                offer.notes
                            } else {
                                Vec::new()
                            },
                            version,
                        }
                    }
                    Err(why) => {
                        this.download_failed = Some(why).filter(|why| *why != Trouble::Cancelled);
                        State::Available(offer)
                    }
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REDRAW).await;
                let going = this.update(cx, |this, cx| {
                    cx.notify();
                    matches!(this.state, State::Downloading(_))
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Stops the download, or its wait for another update to end: nothing of it is left. One that is
    /// being put in place already ends.
    pub fn cancel(&self) {
        self.watch.cancel();
    }

    /// Whether a restart can be asked now: a build is in place, no piece is open, and nothing would
    /// be cut.
    pub fn can_restart(&self) -> bool {
        matches!(self.state, State::Ready { .. }) && !self.playing && !self.held
    }

    /// Closes the window and starts Gamme again, on the build in place. Not when that build does not
    /// start: it says why, and the window stays.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        let Some(here) = self.here.clone().filter(|_| self.can_restart()) else {
            return;
        };
        self.restart_failed = None;
        let binary = here.binary().to_owned();
        cx.spawn(async move |this, cx| {
            let answers = cx
                .background_executor()
                .spawn(async move { here.answers().map_err(|error| error.to_string()) })
                .await;
            this.update(cx, |this, cx| {
                match answers {
                    // A piece may have been opened meanwhile.
                    Ok(_) if this.can_restart() => (this.leave)(binary, cx),
                    Ok(_) => {}
                    Err(why) => this.restart_failed = Some(why),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What the main screen's button says; none when there is nothing to install, or a piece is
    /// open.
    pub fn button(&self) -> Option<String> {
        if self.playing {
            return None;
        }
        match &self.state {
            State::Nothing | State::Older(_) => None,
            State::Available(_) => Some("Update".into()),
            State::Downloading(_) => Some(match self.percent() {
                Some(percent) => format!("Downloading {percent} %"),
                None => "Downloading".into(),
            }),
            State::Ready { .. } => Some("Update ready".into()),
        }
    }

    /// How much of the download came, from 0 to 1, when its size is known.
    pub fn share(&self) -> Option<f32> {
        match &self.state {
            State::Downloading(Offer {
                size: Some(size), ..
            }) => Some((self.watch.received() as f64 / *size as f64).min(1.) as f32),
            _ => None,
        }
    }

    fn percent(&self) -> Option<u32> {
        self.share().map(|share| (share * 100.) as u32)
    }

    /// The download's line: "42 % (8.6 of 20.5 MiB)".
    pub fn progress(&self) -> String {
        let came = self.watch.received();
        match (&self.state, self.percent()) {
            (
                State::Downloading(Offer {
                    size: Some(size), ..
                }),
                Some(percent),
            ) => format!("{percent} % ({} of {} MiB)", mib(came), mib(*size)),
            _ => format!("{} MiB", mib(came)),
        }
    }

    /// What went wrong with the download or the restart, in a sentence.
    pub fn failure(&self) -> Option<String> {
        if let Some(why) = &self.restart_failed {
            return Some(format!("The new version does not start: {why}."));
        }
        self.download_failed.as_ref().map(|why| match why {
            Trouble::WrongSum => "The file received is not the one published, so it was not kept. \
                                  Nothing was changed."
                .to_owned(),
            Trouble::DoesNotStart(why) => {
                format!("The new version does not start: {why}. Nothing was changed.")
            }
            why => format!("The download stopped: {}. Nothing was changed.", why.why()),
        })
    }

    /// What the update in place, or the last one, could not keep, in a sentence. It is no failure,
    /// and is not said beside one.
    pub fn warning(&self) -> Option<&'static str> {
        if self.failure().is_some() {
            return None;
        }
        if self.beta_lost {
            return Some(
                "The update worked, but “Try new things early” was not kept: turn it on again in \
                 Settings after the restart.",
            );
        }
        self.lost_before()
    }

    /// That the update before this start lost the beta channel, in a sentence: until a channel is
    /// chosen, and not at the starts after.
    pub fn lost_before(&self) -> Option<&'static str> {
        let stable = self
            .following
            .as_ref()
            .is_some_and(|f| f.channel == "stable");
        (self.lost_before && !self.chosen && stable).then_some(
            "The last update worked, but “Try new things early” was not kept: it is off now. Turn \
             it on again in Settings.",
        )
    }

    /// The settings' line when there is nothing to install. `ago` says how long ago a time was.
    pub fn standing(&self, ago: impl Fn(u64) -> String) -> String {
        if self.checking {
            return "Looking for a new version…".into();
        }
        if let Some(why) = &self.check_failed {
            let last = self
                .checked
                .map(|at| format!(" Last checked {}.", ago(at)))
                .unwrap_or_default();
            return format!("Could not check for a new version: {}.{last}", why.why());
        }
        if let State::Older(version) = &self.state {
            let last = match self.following.as_ref().map(|f| f.channel.as_str()) {
                Some("beta") => "the last early version",
                Some("alpha") => "the last version of its branch",
                _ => "the last tested version",
            };
            return format!("Newer than {last}, {version}: it stays until a newer one is out.");
        }
        match self.checked {
            Some(at) if self.fresh => format!("Up to date, checked {}.", ago(at)),
            Some(at) => format!("Last checked {}.", ago(at)),
            None => "Not checked yet.".into(),
        }
    }
}

/// Bytes in MiB: "20.5".
pub fn mib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / f64::from(1 << 20))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use gpui_kit::{App, AppContext as _, Entity, Global, TestAppContext};

    use super::{EVERY, State, Updates};
    use crate::config::{self, Settings};
    use crate::last_writes::testing::{after_gpui, run_then_quit};
    use crate::update::testing::{Fake, archive};
    use crate::update::{Checked, Watch};

    /// The binary a restart was asked for, in place of quitting.
    struct Left(PathBuf);
    impl Global for Left {}

    fn leave(binary: PathBuf, cx: &mut App) {
        cx.set_global(Left(binary));
    }

    fn updates(fake: &Fake, playing: bool, cx: &mut TestAppContext) -> Entity<Updates> {
        let (here, config) = (fake.here(), fake.config());
        let updates = cx.new(|cx| Updates::new(Some(here), Some(config), playing, cx));
        updates.update(cx, |updates, _| updates.leave = leave);
        cx.run_until_parked();
        updates
    }

    fn button(updates: &Entity<Updates>, cx: &TestAppContext) -> Option<String> {
        updates.read_with(cx, |updates, _| updates.button())
    }

    fn standing(updates: &Entity<Updates>, cx: &TestAppContext) -> String {
        updates.read_with(cx, |updates, _| updates.standing(|_| "just now".into()))
    }

    fn failure(updates: &Entity<Updates>, cx: &TestAppContext) -> Option<String> {
        updates.read_with(cx, |updates, _| updates.failure())
    }

    #[gpui_kit::test]
    fn a_newer_version_is_said_then_installed_on_a_click_and_restarted_into(
        cx: &mut TestAppContext,
    ) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "- Slow a loop down. (#7)");
        let updates = updates(&fake, false, cx);
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
        assert!(!fake.asked("tar.gz"), "nothing is downloaded by itself");

        updates.update(cx, |updates, cx| updates.download(cx));
        assert_eq!(button(&updates, cx).as_deref(), Some("Downloading 0 %"));
        cx.run_until_parked();
        assert_eq!(button(&updates, cx).as_deref(), Some("Update ready"));
        assert_eq!(fake.installed(), "0.4.0");
        updates.read_with(cx, |updates, _| match updates.state() {
            State::Ready { version, notes } => {
                assert_eq!(version, "0.4.0");
                assert_eq!(notes, &["Slow a loop down."]);
            }
            other => panic!("{other:?}"),
        });

        updates.update(cx, |updates, cx| updates.restart(cx));
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(cx.global::<Left>().0, fake.binary()));
    }

    #[gpui_kit::test]
    fn nothing_newer_shows_nothing(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        assert_eq!(button(&updates, cx), None);
        assert_eq!(standing(&updates, cx), "Up to date, checked just now.");
    }

    #[gpui_kit::test]
    fn a_failed_check_is_a_line_and_no_button(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "").offline();
        let updates = updates(&fake, false, cx);
        assert_eq!(button(&updates, cx), None);
        assert_eq!(
            standing(&updates, cx),
            "Could not check for a new version: no connection."
        );
    }

    #[gpui_kit::test]
    fn the_check_turned_off_asks_nothing_until_it_is_asked(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let mut off = Settings::default();
        off.check_updates = false;
        config::save(&fake.config(), &off).unwrap();
        let updates = updates(&fake, false, cx);
        cx.executor().advance_clock(EVERY * 3);
        cx.run_until_parked();
        // Nor does a channel chosen.
        updates.update(cx, |updates, cx| updates.follow("beta", cx));
        cx.run_until_parked();
        assert_eq!(fake.requests(), 0);
        assert_eq!(standing(&updates, cx), "Not checked yet.");

        updates.update(cx, |updates, cx| updates.check(cx));
        cx.run_until_parked();
        assert!(fake.requests() > 0);
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
    }

    #[gpui_kit::test]
    fn it_checks_again_from_time_to_time(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        let updates = updates(&fake, false, cx);
        assert_eq!(button(&updates, cx), None);
        fake.release("0.4.0", "");
        cx.executor().advance_clock(EVERY);
        cx.run_until_parked();
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
    }

    #[gpui_kit::test]
    fn during_a_run_nothing_is_checked_said_or_restarted(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        // The window opened on a piece.
        let updates = updates(&fake, true, cx);
        cx.executor().advance_clock(EVERY);
        cx.run_until_parked();
        assert_eq!(fake.requests(), 0);

        // Back to the pieces: the check that came due is made.
        updates.update(cx, |updates, cx| updates.set_playing(false, cx));
        cx.run_until_parked();
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));

        // A download asked before a run ends during it, and says nothing.
        updates.update(cx, |updates, cx| {
            updates.download(cx);
            updates.set_playing(true, cx);
        });
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.4.0");
        assert_eq!(button(&updates, cx), None);
        updates.update(cx, |updates, cx| updates.restart(cx));
        cx.run_until_parked();
        cx.update(|cx| assert!(!cx.has_global::<Left>(), "no restart during a run"));

        updates.update(cx, |updates, cx| updates.set_playing(false, cx));
        assert_eq!(button(&updates, cx).as_deref(), Some("Update ready"));
    }

    #[gpui_kit::test]
    fn a_piece_opened_as_a_restart_begins_is_not_cut(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        // Nor is an import.
        updates.update(cx, |updates, cx| {
            updates.hold(true, cx);
            assert!(!updates.can_restart());
            updates.hold(false, cx);
            updates.restart(cx);
            updates.set_playing(true, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(!cx.has_global::<Left>()));
    }

    #[gpui_kit::test]
    fn a_version_that_does_not_start_is_not_restarted_into(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        fake.break_installed("a library is missing");
        updates.update(cx, |updates, cx| updates.restart(cx));
        cx.run_until_parked();
        cx.update(|cx| assert!(!cx.has_global::<Left>()));
        assert_eq!(
            failure(&updates, cx).as_deref(),
            Some("The new version does not start: a library is missing.")
        );
    }

    #[gpui_kit::test]
    fn a_version_that_does_not_start_is_not_put_in_place(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        let broken = archive("0.4.0", "echo 'a library is missing' >&2; exit 127");
        fake.release_of("0.4.0", "", broken);
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(
            failure(&updates, cx).as_deref(),
            Some("The new version does not start: a library is missing. Nothing was changed.")
        );
        assert_eq!(fake.installed(), "0.3.0");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
    }

    #[gpui_kit::test]
    fn a_piece_opened_or_the_check_turned_off_stops_the_one_under_way(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        let updates = updates(&fake, false, cx);
        let before = fake.requests();
        fake.release("0.4.0", "");
        updates.update(cx, |updates, cx| {
            updates.check(cx);
            updates.set_playing(true, cx);
            assert!(!updates.checking());
        });
        cx.run_until_parked();
        assert_eq!(fake.requests(), before);
        // Made on the way back to the pieces, unless it is turned off there.
        updates.update(cx, |updates, cx| {
            updates.set_playing(false, cx);
            assert!(updates.checking());
            updates.set_checks(false, cx);
        });
        cx.run_until_parked();
        assert_eq!(fake.requests(), before);
        assert_eq!(button(&updates, cx), None);

        updates.update(cx, |updates, cx| updates.set_checks(true, cx));
        cx.run_until_parked();
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
    }

    #[gpui_kit::test]
    fn a_failed_download_is_said_and_can_be_tried_again(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        fake.cut_archives(true);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(
            failure(&updates, cx).as_deref(),
            Some("The download stopped: no connection. Nothing was changed.")
        );
        assert_eq!(fake.installed(), "0.3.0");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));

        fake.cut_archives(false);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(failure(&updates, cx), None);
        assert_eq!(fake.installed(), "0.4.0");
    }

    #[gpui_kit::test]
    fn a_wrong_sum_is_said_and_nothing_is_replaced(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        fake.wrong_sum("0.4.0");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert!(
            failure(&updates, cx)
                .unwrap()
                .contains("not the one published")
        );
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[gpui_kit::test]
    fn a_cancelled_download_is_no_failure(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| {
            updates.download(cx);
            updates.cancel();
        });
        cx.run_until_parked();
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
        assert_eq!(failure(&updates, cx), None);
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left());
    }

    #[gpui_kit::test]
    fn a_channel_chosen_is_kept_and_looked_at(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        fake.release("0.4.0-beta.2", "");
        let updates = updates(&fake, false, cx);
        assert_eq!(button(&updates, cx), None);
        updates.update(cx, |updates, cx| updates.follow("beta", cx));
        cx.run_until_parked();
        assert_eq!(fake.here().following().channel, "beta");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
    }

    #[test]
    fn a_channel_chosen_just_before_the_quit_is_kept_on_a_slow_disk() {
        let fake = Fake::new("0.3.0", "stable", "");
        // Nothing is looked for meanwhile.
        let mut off = Settings::default();
        off.check_updates = false;
        config::save(&fake.config(), &off).unwrap();
        // Another update has its turn.
        let slow = std::fs::File::open(fake.binary().parent().unwrap()).unwrap();
        slow.lock().unwrap();
        let (here, config) = (fake.here(), fake.config());
        let start = move |cx: &mut App| {
            let updates = cx.new(|cx| Updates::new(Some(here), Some(config), false, cx));
            updates.update(cx, |updates, cx| updates.follow("beta", cx));
            after_gpui(move || slow.unlock().unwrap(), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        let kept = fake.here().following().channel;
        assert_eq!(kept, "beta", "the channel chosen is lost");
    }

    /// Gamme installs what `fake` published, and quits once `there` says so: `after` is called when GPUI
    /// waits no more. Whether all was written.
    fn quit_installing(
        fake: &Fake,
        there: impl Fn() -> bool + 'static,
        after: impl FnOnce() + Send + 'static,
    ) -> bool {
        // Nothing is looked for meanwhile.
        let mut off = Settings::default();
        off.check_updates = false;
        config::save(&fake.config(), &off).unwrap();
        let (here, config) = (fake.here(), fake.config());
        let Checked::Newer(offer) = here.check(&Watch::default()).unwrap() else {
            panic!("nothing is newer");
        };
        let start = move |cx: &mut App| {
            let updates = cx.new(|cx| Updates::new(Some(here), Some(config), false, cx));
            updates.update(cx, |updates, cx| {
                updates.state = State::Available(offer);
                updates.download(cx);
            });
            let since = Instant::now();
            while !there() {
                assert!(since.elapsed() < Duration::from_secs(60), "it never came");
                std::thread::sleep(Duration::from_millis(5));
            }
            after_gpui(after, cx);
        };
        run_then_quit(start, Duration::from_secs(20))
    }

    #[test]
    fn gamme_quits_without_the_download_of_an_update() {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        fake.stall(".tar.gz");
        let ended = quit_installing(&fake, || true, || {});
        assert!(ended, "the quit waited for the download");
        assert_eq!(fake.installed(), "0.3.0");
        assert!(fake.nothing_left(), "something is left of the update");
    }

    #[test]
    fn a_quit_as_an_update_is_unpacked_leaves_the_build_in_place_alone() {
        let fake = Fake::new("0.3.0", "stable", "");
        let marks = tempfile::tempdir().unwrap();
        let (asked, go) = (marks.path().join("asked"), marks.path().join("go"));
        // The new build, asked for its version before it is put in place, takes its time.
        let script = format!(
            "touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; echo 'gamme 0.4.0 (stable)'",
            asked.display(),
            go.display()
        );
        fake.release_of("0.4.0", "", archive("0.4.0", &script));
        let there = move || asked.exists();
        quit_installing(&fake, there, move || std::fs::write(go, "").unwrap());
        assert!(fake.nothing_left(), "something is left of the update");
        assert_eq!(fake.installed(), "0.3.0");
    }

    /// The archive of the stable `0.4.0`, whose launcher entry is a pipe: who reads it waits for what the
    /// test writes there, once the build is in place.
    fn archive_that_waits() -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let run = |program: &str, args: &[&str]| {
            let mut command = Command::new(program);
            let done = command.current_dir(folder.path()).args(args).status();
            assert!(done.unwrap().success(), "{program}");
        };
        let packed = archive("0.4.0", "echo 'gamme 0.4.0 (stable)'");
        std::fs::write(folder.path().join("plain.tar.gz"), packed).unwrap();
        run("tar", &["-xzf", "plain.tar.gz"]);
        run("mkdir", &["-p", "gamme-0.4.0/share/applications"]);
        run("mkfifo", &["gamme-0.4.0/share/applications/gamme.desktop"]);
        run("tar", &["-czf", "waits.tar.gz", "gamme-0.4.0"]);
        std::fs::read(folder.path().join("waits.tar.gz")).unwrap()
    }

    /// The launcher entry being unpacked beside `binary`.
    fn entry_unpacked(binary: &Path) -> PathBuf {
        let folder = std::fs::read_dir(binary.parent().unwrap()).unwrap();
        let mut entries = folder.map(|entry| {
            let work = entry.unwrap().path();
            work.join("gamme-0.4.0/share/applications/gamme.desktop")
        });
        entries.find(|entry| entry.exists()).unwrap()
    }

    #[test]
    fn a_quit_as_an_update_is_put_in_place_keeps_its_channel() {
        let mut fake = Fake::new("0.4.0-beta.1", "beta", "dev");
        fake.release_of("0.4.0", "", archive_that_waits());
        let (binary, replaced) = (fake.binary(), fake.binary());
        let there = move || {
            let text = std::fs::read_to_string(&replaced).unwrap();
            text.contains("'gamme 0.4.0 ")
        };
        let after = move || {
            let entry = std::fs::OpenOptions::new()
                .write(true)
                .open(entry_unpacked(&binary));
            drop(entry.unwrap());
        };
        quit_installing(&fake, there, after);
        // The stable build in place does not say beta itself.
        fake.start_again();
        let kept = fake.here().following().channel;
        assert_eq!(kept, "beta", "the channel followed is lost");
        assert!(fake.nothing_left(), "something is left of the update");
    }

    #[gpui_kit::test]
    fn a_channel_chosen_elsewhere_is_followed_rather_than_the_build_found(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        // As `gamme update --channel` in a terminal does.
        fake.here().follow("beta").unwrap();
        fake.release("0.5.0-beta.1", "");
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.3.0");
        updates.read_with(cx, |updates, _| {
            assert_eq!(updates.following().unwrap().channel, "beta");
            match updates.state() {
                State::Available(offer) => assert_eq!(offer.version.to_string(), "0.5.0-beta.1"),
                other => panic!("{other:?}"),
            }
        });
    }

    fn look_at_channel(updates: &Entity<Updates>, cx: &mut TestAppContext) {
        updates.update(cx, |updates, cx| updates.look_at_channel(cx).detach());
        cx.run_until_parked();
    }

    fn channel(updates: &Entity<Updates>, cx: &TestAppContext) -> String {
        updates.read_with(cx, |updates, _| {
            updates.following().unwrap().channel.clone()
        })
    }

    #[gpui_kit::test]
    fn a_channel_chosen_elsewhere_is_seen_and_looked_at(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        fake.release("0.4.0-beta.2", "");
        let updates = updates(&fake, false, cx);
        fake.here().follow("beta").unwrap();
        look_at_channel(&updates, cx);
        assert_eq!(channel(&updates, cx), "beta");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update"));
        // The same still: it is not looked at again.
        let before = fake.requests();
        look_at_channel(&updates, cx);
        assert_eq!(fake.requests(), before);
    }

    #[gpui_kit::test]
    fn a_channel_chosen_elsewhere_leaves_the_build_in_place(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "- Slow a loop down. (#7)");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        fake.here().follow("beta").unwrap();
        let before = fake.requests();
        look_at_channel(&updates, cx);
        assert_eq!(channel(&updates, cx), "beta");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update ready"));
        assert_eq!(fake.requests(), before, "it looks for another");
        // Looked for again, it would be found in place, without them.
        updates.read_with(cx, |updates, _| match updates.state() {
            State::Ready { notes, .. } => {
                assert_eq!(notes, &["Slow a loop down."], "its notes are gone");
            }
            other => panic!("{other:?}"),
        });
    }

    #[gpui_kit::test]
    fn a_channel_chosen_elsewhere_leaves_the_download_under_way(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        // As `download` leaves it. Asked for here, it would be over before the look is: they share the
        // tests' one thread, which it keeps to its end.
        updates.update(cx, |updates, _| match updates.state.clone() {
            State::Available(offer) => updates.state = State::Downloading(offer),
            other => panic!("{other:?}"),
        });
        fake.here().follow("beta").unwrap();
        let before = fake.requests();
        look_at_channel(&updates, cx);
        assert_eq!(channel(&updates, cx), "beta");
        assert_eq!(
            button(&updates, cx).as_deref(),
            Some("Downloading 0 %"),
            "the download is no longer shown"
        );
        assert_eq!(fake.requests(), before, "it looks for another");
    }

    #[gpui_kit::test]
    fn the_channel_is_not_looked_at_while_one_chosen_here_is_kept(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| {
            assert!(!updates.look_at_channel(cx).is_ready());
            updates.follow("beta", cx);
            assert!(updates.look_at_channel(cx).is_ready(), "it is looked at");
        });
        cx.run_until_parked();
        assert_eq!(channel(&updates, cx), "beta");
    }

    #[gpui_kit::test]
    fn a_choice_of_a_channel_that_cannot_be_read_changes_nothing(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.3.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.follow("beta", cx));
        cx.run_until_parked();
        fake.spoil_choice();
        look_at_channel(&updates, cx);
        assert_eq!(channel(&updates, cx), "beta");
    }

    #[gpui_kit::test]
    fn a_build_put_in_place_elsewhere_is_shown_with_its_channel(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        // As `gamme update --channel beta` in a terminal does. The binary is made anew, not written
        // over: it is another file.
        fake.here().follow("beta").unwrap();
        std::fs::rename(fake.binary(), fake.config()).unwrap();
        fake.put_version("0.5.0-beta.1");
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.5.0-beta.1");
        assert_eq!(button(&updates, cx).as_deref(), Some("Update ready"));
        updates.read_with(cx, |updates, _| {
            assert_eq!(updates.following().unwrap().channel, "beta");
        });
    }

    #[gpui_kit::test]
    fn nothing_else_is_chosen_or_downloaded_while_a_channel_is_kept(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| {
            updates.follow("stable", cx);
            assert!(!updates.can_choose());
            updates.follow("beta", cx);
            updates.download(cx);
        });
        cx.run_until_parked();
        assert_eq!(fake.here().following().channel, "stable");
        assert!(!fake.asked("tar.gz"));
        updates.read_with(cx, |updates, _| assert!(updates.can_choose()));
    }

    #[gpui_kit::test]
    fn from_beta_back_to_stable_the_newer_build_stays(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.3.0", "");
        fake.release("0.4.0-beta.2", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.follow("stable", cx));
        cx.run_until_parked();
        assert_eq!(button(&updates, cx), None);
        assert_eq!(
            standing(&updates, cx),
            "Newer than the last tested version, 0.3.0: it stays until a newer one is out."
        );
    }

    const LOST_BEFORE: &str = "The last update worked, but “Try new things early” was not kept: it \
                               is off now. Turn it on again in Settings.";

    fn warning(updates: &Entity<Updates>, cx: &TestAppContext) -> Option<&'static str> {
        updates.read_with(cx, |updates, _| updates.warning())
    }

    /// A stable release taken on beta, whose channel could not be kept.
    fn beta_lost(cx: &mut TestAppContext) -> Fake {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.keep_no_channel();
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.4.0");
        assert!(warning(&updates, cx).is_some_and(|words| words != LOST_BEFORE));
        fake
    }

    #[gpui_kit::test]
    fn a_channel_lost_is_said_at_the_next_start_once_no_piece_is_open(cx: &mut TestAppContext) {
        let mut fake = beta_lost(cx);
        fake.start_again();
        // A window opened on a piece, and closed there, says nothing.
        let on_a_piece = updates(&fake, true, cx);
        assert_eq!(warning(&on_a_piece, cx), None);
        // The next one does, back from the piece, until a channel is chosen.
        let back = updates(&fake, true, cx);
        back.update(cx, |updates, cx| updates.set_playing(false, cx));
        cx.run_until_parked();
        assert_eq!(warning(&back, cx), Some(LOST_BEFORE));
        fake.keep_channels();
        back.update(cx, |updates, cx| updates.follow("beta", cx));
        cx.run_until_parked();
        assert_eq!(warning(&back, cx), None);
    }

    #[gpui_kit::test]
    fn a_channel_lost_is_not_said_to_who_chose_stable(cx: &mut TestAppContext) {
        // Before the update.
        let mut fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let before = updates(&fake, false, cx);
        before.update(cx, |updates, cx| updates.follow("stable", cx));
        cx.run_until_parked();
        fake.keep_no_channel();
        before.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.4.0");
        fake.start_again();
        assert_eq!(warning(&updates(&fake, false, cx), cx), None, "before");

        // Since, before the next start.
        type Choose = fn(&Fake);
        let since: [(&str, Choose); 4] = [
            ("kept", |fake| {
                fake.keep_channels();
                fake.here().follow("stable").unwrap();
            }),
            ("not kept", |fake| {
                assert!(fake.here().follow("stable").is_err());
            }),
            ("installed again", Fake::install_again),
            ("not known", Fake::spoil_choice),
        ];
        for (how, choose) in since {
            let mut fake = beta_lost(cx);
            choose(&fake);
            fake.start_again();
            assert_eq!(warning(&updates(&fake, false, cx), cx), None, "{how}");
        }
    }

    #[gpui_kit::test]
    fn stable_chosen_and_not_kept_before_the_update_is_no_channel_lost(cx: &mut TestAppContext) {
        // The last choice counts: beta, asked for again, is lost all the same.
        for (choices, lost) in [(&["stable"][..], false), (&["stable", "beta"], true)] {
            let mut fake = Fake::new("0.4.0-beta.2", "beta", "dev");
            fake.release("0.4.0", "");
            fake.keep_no_channel();
            let before = updates(&fake, false, cx);
            for &channel in choices {
                before.update(cx, |updates, cx| updates.follow(channel, cx));
                cx.run_until_parked();
            }
            before.update(cx, |updates, cx| updates.download(cx));
            cx.run_until_parked();
            assert_eq!(fake.installed(), "0.4.0");
            assert_eq!(warning(&before, cx).is_some(), lost, "{choices:?}");
            fake.start_again();
            let next = updates(&fake, false, cx);
            assert_eq!(warning(&next, cx).is_some(), lost, "{choices:?}, then");
        }
    }

    #[gpui_kit::test]
    fn a_channel_chosen_elsewhere_ends_the_sentence_back_from_a_piece(cx: &mut TestAppContext) {
        for kept in [true, false] {
            let mut fake = beta_lost(cx);
            fake.start_again();
            let next = updates(&fake, false, cx);
            assert_eq!(warning(&next, cx), Some(LOST_BEFORE));
            if kept {
                fake.keep_channels();
            }
            // As `gamme update --channel stable` in a terminal does.
            assert_eq!(fake.here().follow("stable").is_ok(), kept);
            next.update(cx, |updates, cx| {
                updates.set_playing(true, cx);
                updates.set_playing(false, cx);
            });
            cx.run_until_parked();
            assert_eq!(warning(&next, cx), None, "kept: {kept}");
        }
    }

    #[gpui_kit::test]
    fn a_choice_that_could_not_be_read_at_the_update_is_never_said_lost(cx: &mut TestAppContext) {
        let mut fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.spoil_choice();
        fake.keep_no_channel();
        let before = updates(&fake, false, cx);
        before.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        assert_eq!(fake.installed(), "0.4.0");
        // Removed since, it may have been stable all the same.
        fake.forget_state();
        fake.start_again();
        assert_eq!(warning(&updates(&fake, false, cx), cx), None);
    }

    #[gpui_kit::test]
    fn a_local_build_is_neither_checked_nor_replaced(cx: &mut TestAppContext) {
        let fake = Fake::new("0.1.0", "local", "");
        fake.release("0.4.0", "");
        let updates = updates(&fake, false, cx);
        updates.update(cx, |updates, cx| {
            updates.set_checks(true, cx);
            updates.check(cx);
            updates.follow("beta", cx);
            updates.download(cx);
        });
        cx.executor().advance_clock(EVERY);
        cx.run_until_parked();
        assert_eq!(fake.requests(), 0);
        assert_eq!(button(&updates, cx), None);
        assert_eq!(fake.installed(), "0.1.0");
    }
}
