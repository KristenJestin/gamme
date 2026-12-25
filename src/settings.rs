//! The settings page, in plain words, a row for each (`doc_page.rs`): the player's piano (the MIDI input
//! the keys come from, the output the piece sounds on, the latency), the sound (which piano the built-in
//! one plays, and the touch of the keys on it), what is on screen (the colours, how the notes are named, the
//! names on the piano's keys, "Light and sparks": `effects.rs`, whose strength is only in the file), the daily
//! goal (`daily.rs` keeps it), and Gamme itself (the version and its updates, `update_view.rs`, and the
//! way to About). It takes the place of the page it was opened from until its way back (`screens.rs`).
//!
//! A key struck lights the piano's row: MIDI in is asked every [`LISTEN_EVERY`] (`piano_here.rs`, `Ear`).
//!
//! The latency is measured by playing along (`latency.rs`): "Measure" plays clicks on the output
//! a piece plays on (a player of their own, the built-in piano made ready first if it must be),
//! the keys of MIDI in come here meanwhile, each placed on the clicks' clock as it arrives, and at
//! the last click what was measured is kept, or nothing when too few keys came.
//!
//! A choice is used and kept at once, in `$XDG_CONFIG_HOME/gamme/settings.json` (`config.rs`)
//! and, for the colours, in the state folder (`appearance.rs`). It alone is written, on what the file holds
//! by then: what was changed elsewhere stays, and shows here (`settings_watch.rs`). Listing the MIDI ports talks to the
//! system, so it is done off the main thread, when the page opens, when a piano comes or goes, and on
//! "Look again".

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use gpui_design_system::{Button, Select, SelectOption, Toast, fade, toast};
use gpui_kit::*;

use crate::clock::Clock;
use crate::config::{self, Settings};
use crate::daily;
use crate::doc_page::{Doc, Group, OpenPiano, Row, switch};
use crate::midi_in::{self, Attached, MidiIn, Pedal, Played};
use crate::midi_out::{self, PortInfo, Ports};
use crate::piano_here::{self, Ear};
use crate::player::{Player, Sound};
use crate::settings_watch::Input;
use crate::soundfont::Font;
use crate::spelling::NoteNames;
use crate::touch::Touch;
use crate::updates::Updates;
use crate::{appearance, effects, goal_card, last_writes, latency, paths, soundfont, update_view};

/// How often a calibration is looked at while its clicks play.
const WATCH_EVERY: Duration = Duration::from_millis(33);

/// How often MIDI in is asked whether a key was struck, and how long the piano's row stays lit for one.
const LISTEN_EVERY: Duration = Duration::from_millis(100);
const LIT: Duration = Duration::from_millis(900);

/// How long the piano's row takes to light and to go out.
const LIGHTING: Duration = Duration::from_millis(200);

/// The width of a choice of a few words, and of one among devices, whose names are longer.
const SHORT: Pixels = px(160.);
const LONG: Pixels = px(230.);

/// The writes of the settings and of the colours. They outlive the page that asked for them.
#[derive(Default)]
struct Writes {
    /// Those under way, in the order asked, each closed once it is over, whatever came of it.
    under_way: Vec<async_channel::Receiver<()>>,
    /// How many were asked for since the start.
    asked: u64,
}

impl Global for Writes {}

/// Those under way now.
pub fn under_way(cx: &mut App) -> Vec<async_channel::Receiver<()>> {
    let writes = &mut cx.default_global::<Writes>().under_way;
    writes.retain(|over| !over.is_closed());
    writes.clone()
}

/// How many writes were asked for: another number, and something was chosen in this window since.
pub fn asked(cx: &App) -> u64 {
    cx.try_global::<Writes>().map_or(0, |writes| writes.asked)
}

pub async fn all_over(writes: Vec<async_channel::Receiver<()>>) {
    for over in writes {
        over.recv().await.ok();
    }
}

/// The settings kept, as `config::load` gives them, read off the main thread once the writes under way
/// are over: what was just chosen is among them.
pub fn kept(cx: &mut App) -> Task<(Settings, Option<String>)> {
    let before = under_way(cx);
    cx.background_executor().spawn(async move {
        all_over(before).await;
        config::load()
    })
}

/// Writes in `folder` with `write`, off the main thread, once the writes asked for before are over: it
/// finds there what they kept. A failure is told to `failed`, whatever page shows by then. Gamme quitting
/// waits for it (`last_writes.rs`).
pub fn write<T: Send + 'static>(
    folder: PathBuf,
    write: impl FnOnce(&Path) -> std::io::Result<T> + Send + 'static,
    failed: fn(&std::io::Error, &mut App),
    cx: &mut App,
) {
    let before = under_way(cx);
    let (writing, over) = async_channel::bounded::<()>(1);
    let writes = cx.default_global::<Writes>();
    writes.under_way.push(over);
    writes.asked += 1;
    #[cfg(test)]
    let held = testing::held(cx);
    let write = async move {
        let _writing = writing;
        all_over(before).await;
        #[cfg(test)]
        testing::let_go(held).await;
        write(&folder)
    };
    let saved = last_writes::spawn(write, cx);
    cx.spawn(async move |cx| {
        if let Ok(Err(error)) = saved.recv().await {
            cx.update(|cx| failed(&error, cx));
        }
    })
    .detach();
}

fn nowhere_to_keep(cx: &mut App) {
    toast(
        Toast::failure("Nowhere to keep the settings")
            .detail("Gamme found no home folder to keep them in."),
        cx,
    );
}

fn not_kept(error: &std::io::Error, cx: &mut App) {
    toast(
        Toast::failure("The settings were not kept").detail(error.to_string()),
        cx,
    );
}

/// "Light and sparks" turned on or off away from the settings page: used at once, and kept in `folder`
/// with the other settings as they are there, off the main thread. Settings that cannot be read are
/// left as they are. A failure is said.
pub fn keep_effects(folder: Option<PathBuf>, on: bool, cx: &mut App) {
    let chosen = effects::current(cx).switched(on);
    cx.set_global(chosen);
    let Some(folder) = folder else {
        nowhere_to_keep(cx);
        return;
    };
    let asked = SystemTime::now();
    // The switch alone: how strong they are may have been changed elsewhere.
    let switch = move |folder: &Path| {
        config::change_asked("effects", asked, folder, None, |settings| {
            settings.effects = settings.effects.switched(on);
        })
    };
    write(folder, switch, not_kept, cx);
}

/// The hands on the keys shown or not, chosen over a piece: kept in `folder` as [`keep_effects`] keeps its
/// own.
pub fn keep_hands(folder: Option<PathBuf>, shown: bool, cx: &mut App) {
    let Some(folder) = folder else {
        nowhere_to_keep(cx);
        return;
    };
    let asked = SystemTime::now();
    let switch = move |folder: &Path| {
        config::change_asked("hands", asked, folder, None, |it| it.hands = shown)
    };
    write(folder, switch, not_kept, cx);
}

/// The options of a select of ports, what each stands for, and the one chosen.
#[derive(Debug, PartialEq, Eq)]
struct Choice {
    /// The first is `none`'s: no port.
    values: Vec<Option<String>>,
    titles: Vec<String>,
    chosen: usize,
}

/// The ports as a select offers them: `none` first, then each port by its key (identical devices
/// are told apart, `midi_out::keys`), then the port saved when it is not among them (a piano that
/// is unplugged is still the choice).
fn port_choice(ports: &[PortInfo], saved: Option<&str>, none: &str) -> Choice {
    let mut values = vec![None];
    let mut titles = vec![none.to_owned()];
    for key in midi_out::keys(ports) {
        titles.push(key.clone());
        values.push(Some(key));
    }
    let mut chosen = 0;
    if let Some(saved) = saved {
        match midi_out::find(ports, saved) {
            Some(port) => chosen = 1 + ports.iter().position(|p| p == port).unwrap_or(0),
            None => {
                values.push(Some(saved.to_owned()));
                titles.push(format!("{saved} (not connected)"));
                chosen = values.len() - 1;
            }
        }
    }
    Choice {
        values,
        titles,
        chosen,
    }
}

fn mib(bytes: u64) -> String {
    format!("{:.0} MiB", bytes as f64 / (1 << 20) as f64)
}

/// The piano the built-in one plays, in a line: `downloaded` says which are, as `soundfont::FONTS` lists
/// them; `own` when the player's piano sounds the piece instead.
fn piano_line(downloaded: &[bool], own: bool) -> &'static str {
    let is = |at: usize| downloaded.get(at).copied().unwrap_or(false);
    if own {
        return "Used only when your piano, which plays the sound itself, is not connected.";
    }
    match (is(0), is(1)) {
        (true, false) => "The small one is ready. The grand piano is a larger download, once.",
        (false, true) => "The grand piano is ready. The small one is a short download, once.",
        (true, true) => "Both are ready.",
        (false, false) => {
            "Downloaded once, the first time you play. The grand piano is a larger download."
        }
    }
}

/// The way back is asked, to the page it was opened from.
pub struct Back;

/// The page asks for the one that helps to connect a piano.
pub struct OpenConnect;

/// The page asks for About, which credits the piano chosen.
pub struct OpenAbout(pub Font);

/// Where the settings, the pianos and the colours are kept; nowhere by default.
#[derive(Clone, Default)]
pub struct Folders {
    pub config: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub state: Option<PathBuf>,
}

impl Folders {
    /// The player's own.
    pub fn own() -> Self {
        Self {
            config: paths::config(),
            data: paths::data(),
            state: paths::state(),
        }
    }
}

/// The keys struck during a calibration, on MIDI's threads: each placed on the clicks' clock as
/// it arrived, once the clicks play. They are not sounded: the clicks are what is heard.
struct Strikes {
    clock: Clock,
    struck: Arc<Mutex<Vec<f64>>>,
}

impl midi_in::Keys for Strikes {
    fn played(&self, played: Played, _: &PortInfo) {
        if played.velocity > 0 && self.clock.playing() {
            let (_, ms) = self.clock.position_at(played.at);
            self.struck.lock().expect("the strikes' lock").push(ms);
        }
    }

    fn pedal(&self, _: Pedal, _: &PortInfo) {}
}

/// A calibration of the latency, while its clicks play.
struct Calibration {
    /// Told apart from one stopped and started again.
    turn: u64,
    /// The clicks, on the output the settings choose.
    player: Player,
    struck: Arc<Mutex<Vec<f64>>>,
    /// The keys come to `struck` while it is there.
    _attached: Attached,
}

/// A latency in words: "32 ms late", "15 ms early", "on time".
fn delay(ms: i32) -> String {
    match ms {
        0 => "on time".to_owned(),
        1.. => format!("{ms} ms late"),
        _ => format!("{} ms early", -ms),
    }
}

pub struct SettingsPage {
    focus: FocusHandle,
    /// Where the way back leads.
    from: &'static str,
    ports: Arc<dyn Ports>,
    /// Told at once of the input chosen.
    midi_in: MidiIn,
    /// Hears the keys, but while a calibration does.
    ear: Option<Ear>,
    /// How long the piano's row stays lit: a key was just struck.
    lit: Duration,
    config: Option<PathBuf>,
    /// Where the pianos are kept.
    data: Option<PathBuf>,
    /// Where the colours chosen are.
    state: Option<PathBuf>,
    settings: Settings,
    /// Whether the kept settings were read: nothing is chosen before, or the defaults shown
    /// meanwhile would be kept over them.
    read: bool,
    outputs: Vec<PortInfo>,
    inputs: Vec<PortInfo>,
    /// Whether the ports are being listed, and whether they have been once.
    looking: bool,
    listed: bool,
    /// Which pianos are downloaded already, as `soundfont::FONTS` lists them.
    downloaded: Vec<bool>,
    calibration: Option<Calibration>,
    calibrations: u64,
    /// What the last calibration came to.
    calibrated: Option<String>,
    updates: Entity<Updates>,
}

impl EventEmitter<Back> for SettingsPage {}
impl EventEmitter<OpenConnect> for SettingsPage {}
impl EventEmitter<OpenAbout> for SettingsPage {}
impl EventEmitter<OpenPiano> for SettingsPage {}

impl SettingsPage {
    /// The page of what is kept in these folders; `from` is the page it goes back to.
    pub fn new(
        from: &'static str,
        Folders {
            config,
            data,
            state,
        }: Folders,
        ports: Arc<dyn Ports>,
        midi_in: MidiIn,
        updates: Entity<Updates>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        if let Some(daily) = daily::current(cx) {
            cx.observe(&daily, |_, _, cx| cx.notify()).detach();
        }
        if let Some(piano) = piano_here::current(cx) {
            cx.observe(&piano, |this: &mut Self, _, cx| {
                this.look(cx);
                cx.notify();
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.listen(cx)).is_ok() {
                cx.background_executor().timer(LISTEN_EVERY).await;
            }
        })
        .detach();
        // For Escape.
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut page = Self {
            focus,
            from,
            ports,
            ear: Some(Ear::new(&midi_in)),
            lit: Duration::ZERO,
            midi_in,
            config,
            data,
            state,
            settings: Settings::default(),
            read: false,
            outputs: Vec::new(),
            inputs: Vec::new(),
            looking: false,
            listed: false,
            downloaded: Vec::new(),
            calibration: None,
            calibrations: 0,
            calibrated: None,
            updates,
        };
        page.read_kept(cx);
        page.look(cx);
        page
    }

    /// It is shown again, with the keyboard and the piano's keys, which another page had.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.ear = Some(Ear::new(&self.midi_in));
        self.look(cx);
    }

    /// Another page takes its place: a measure stops, whose clicks would go on under it.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if self.calibration.is_some() {
            self.calibrate(cx);
        }
    }

    /// The settings as they are kept now, changed elsewhere (`settings_watch.rs`).
    pub fn take(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.settings = settings;
        self.read = true;
        cx.notify();
    }

    #[cfg(test)]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Reads the kept settings, off the main thread, once the writes under way are over. Those that cannot
    /// be read are said, and the defaults are shown.
    fn read_kept(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.config.clone() else {
            self.read = true;
            return;
        };
        let before = under_way(cx);
        cx.spawn(async move |this, cx| {
            let kept = cx
                .background_executor()
                .spawn(async move {
                    all_over(before).await;
                    config::read(&folder)
                })
                .await;
            this.update(cx, |this, cx| {
                // Changed elsewhere, and taken, meanwhile: what was read here is older.
                if this.read {
                    return;
                }
                match kept {
                    Ok(settings) => this.settings = settings,
                    Err(why) => {
                        // They may have said no: `updates.rs` takes it so too.
                        this.settings.check_updates = false;
                        toast(
                            Toast::failure("The settings cannot be read")
                                .detail(format!("{why}. The defaults are shown.")),
                            cx,
                        );
                    }
                }
                // Turned on or off on the play screen, maybe not written yet.
                if let Some(effects) = effects::known(cx) {
                    this.settings.effects = effects;
                }
                this.read = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Lists the MIDI ports again, and looks at which pianos are downloaded.
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.looking {
            return;
        }
        self.looking = true;
        cx.notify();
        let ports = self.ports.clone();
        let data = self.data.clone();
        cx.spawn(async move |this, cx| {
            let (outputs, inputs, downloaded) = cx
                .background_executor()
                .spawn(async move {
                    let downloaded: Vec<bool> = soundfont::FONTS
                        .iter()
                        .map(|font| data.as_deref().is_some_and(|data| font.installed(data)))
                        .collect();
                    (ports.outputs(), ports.inputs(), downloaded)
                })
                .await;
            this.update(cx, |this, cx| {
                this.outputs = outputs;
                this.inputs = inputs;
                this.downloaded = downloaded;
                this.looking = false;
                this.listed = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The button's look: the input chosen, or every one, is connected to again too, which may have
    /// died without a sign (`midi_in.rs`), since a choice made already cannot be made again in its
    /// list.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if self.read {
            let port = self.settings.midi_in.clone();
            cx.default_global::<Input>().set(port.clone());
            self.midi_in.choose(port);
        }
        self.look(cx);
    }

    /// Lights the piano's row when a key was struck, for a moment.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let was = self.lit;
        self.lit = match self.ear.as_ref().is_some_and(Ear::heard) {
            true => LIT,
            false => was.saturating_sub(LISTEN_EVERY),
        };
        if was.is_zero() != self.lit.is_zero() {
            cx.notify();
        }
    }

    /// Whether a piano is connected, as the top of the page says it.
    fn piano_is_here(&self, cx: &App) -> bool {
        piano_here::is_here(cx).unwrap_or_else(|| self.midi_in.listening_to_any())
    }

    fn choose_output(&mut self, port: Option<String>, cx: &mut Context<Self>) {
        if self.read && self.settings.midi_out != port {
            self.keep("midi_out", move |it| it.midi_out = port.clone(), cx);
        }
    }

    fn choose_input(&mut self, port: Option<String>, cx: &mut Context<Self>) {
        if self.read && self.settings.midi_in != port {
            cx.default_global::<Input>().set(port.clone());
            self.midi_in.choose(port.clone());
            self.keep("midi_in", move |it| it.midi_in = port.clone(), cx);
        }
    }

    fn choose_piano(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read && self.settings.piano != id {
            let id = id.to_owned();
            self.keep("piano", move |it| it.piano = id.clone(), cx);
        }
    }

    fn choose_touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        if self.read && self.settings.touch != touch {
            self.keep("touch", move |it| it.touch = touch, cx);
        }
    }

    /// "Light and sparks", used at once by the piece played.
    fn choose_effects(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.read && self.settings.effects.on() != on {
            let switch =
                move |settings: &mut Settings| settings.effects = settings.effects.switched(on);
            self.keep("effects", switch, cx);
            cx.set_global(self.settings.effects);
        }
    }

    /// The next piece opened names its notes so.
    fn choose_names(&mut self, names: NoteNames, cx: &mut Context<Self>) {
        if self.read && self.settings.note_names != names {
            self.keep("note_names", move |it| it.note_names = names, cx);
        }
    }

    /// Whether the keys of the piano carry their names: the piece open does so on the way back.
    fn choose_key_names(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.read && self.settings.key_names != shown {
            self.keep("key_names", move |it| it.key_names = shown, cx);
        }
    }

    /// Whether newer versions are looked for: used at once, and kept.
    fn choose_checks(&mut self, checks: bool, cx: &mut Context<Self>) {
        if self.read {
            self.updates
                .update(cx, |updates, cx| updates.set_checks(checks, cx));
            self.keep("check_updates", move |it| it.check_updates = checks, cx);
        }
    }

    /// How late the player's keys land, as it was measured.
    fn choose_latency(&mut self, ms: i32, cx: &mut Context<Self>) {
        if self.read && self.settings.latency_ms != ms {
            self.keep("latency_ms", move |it| it.latency_ms = ms, cx);
        }
    }

    /// The calibration is over, and came to `words`: its output is closed, and the keys light the
    /// piano's row again.
    fn end_calibration(&mut self, words: String) {
        self.calibration = None;
        self.calibrated = Some(words);
        self.ear = Some(Ear::new(&self.midi_in));
    }

    /// Starts a calibration of the latency, or stops the one playing (nothing is kept then).
    fn calibrate(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.calibration.is_some() {
            self.end_calibration("Stopped. Nothing was changed.".into());
            return;
        }
        if !self.read {
            return;
        }
        let Some(data) = self.data.clone() else {
            toast(
                Toast::failure("Nowhere to keep the piano")
                    .detail("Gamme found no home folder to keep its piano in."),
                cx,
            );
            return;
        };
        let (audio, font) = self.settings.audio(self.ports.clone());
        let mut player = Player::new(
            latency::timeline(),
            data,
            font,
            Arc::new(soundfont::Curl::new()),
            audio,
        );
        let struck = Arc::new(Mutex::new(Vec::new()));
        self.ear = None;
        let attached = self.midi_in.attach(Arc::new(Strikes {
            clock: player.clock.clone(),
            struck: struck.clone(),
        }));
        // The clock starts once the output is ready.
        player.play();
        self.calibrations += 1;
        let turn = self.calibrations;
        self.calibration = Some(Calibration {
            turn,
            player,
            struck,
            _attached: attached,
        });
        self.calibrated = None;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_EVERY).await;
                let going = this.update(cx, |this, cx| this.watch(turn, cx));
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Looks at calibration `turn`: false once it is over. At its last click, what it measured is
    /// kept.
    fn watch(&mut self, turn: u64, cx: &mut Context<Self>) -> bool {
        let Some(calibration) = self.calibration.as_ref().filter(|c| c.turn == turn) else {
            return false;
        };
        // The count of keys moves on screen.
        cx.notify();
        let player = &calibration.player;
        let sound = player.sound();
        if let Sound::Failed(why) = sound {
            self.end_calibration(format!("The clicks could not be played: {why}"));
            return false;
        }
        let clock = &player.clock;
        let over = sound == Sound::Ready
            && !player.wants_to_play()
            && clock.position_ms() >= player.timeline.duration_ms();
        if !over {
            return true;
        }
        let struck = calibration
            .struck
            .lock()
            .expect("the strikes' lock")
            .clone();
        // What was measured is that output's: the one chosen, or the built-in piano that took
        // its place (and why).
        let output = player
            .output_label()
            .unwrap_or_else(|| "this computer".to_owned());
        let notice = player
            .notice()
            .map(|notice| format!(" {notice}"))
            .unwrap_or_default();
        let counted = &latency::clicks()[latency::COUNT_IN..];
        match latency::measure(counted, &struck) {
            Some(ms) => {
                self.end_calibration(format!(
                    "Your keys come {}, with the sound of {output}. Gamme now allows for it.{notice}",
                    delay(ms)
                ));
                self.choose_latency(ms, cx);
            }
            None => {
                self.end_calibration(format!(
                    "Too few keys were pressed with the clicks: {} are needed. Nothing was \
                     changed.{notice}",
                    latency::ENOUGH
                ));
            }
        }
        false
    }

    /// What the latency's row says under its question.
    fn latency_line(&self) -> String {
        let Some(calibration) = &self.calibration else {
            return self.calibrated.clone().unwrap_or_else(|| {
                let now = match self.settings.latency_ms {
                    0 => String::new(),
                    ms => format!(" Measured already: {}.", delay(ms)),
                };
                let seconds = latency::timeline().duration_ms() / 1_000.;
                format!(
                    "If you play on the beat and still see “late”, let Gamme measure the delay. It \
                     takes {seconds:.0} seconds.{now}"
                )
            });
        };
        let player = &calibration.player;
        if player.sound() != Sound::Ready {
            return "Getting the sound ready…".to_owned();
        }
        let struck = calibration.struck.lock().expect("the strikes' lock").len();
        let beat = (player.clock.position_ms() / latency::CLICK_EVERY_MS) as usize;
        if beat <= latency::COUNT_IN {
            format!(
                "Listen to {} clicks, then press any key with each click.",
                latency::COUNT_IN
            )
        } else {
            format!("Press any key with each click: {struck} so far.")
        }
    }

    /// Makes one change of the settings shown, and of those kept, as they are by then, off the main thread;
    /// a failure is said. A file that cannot be read is replaced by what the page shows.
    fn keep(
        &mut self,
        key: &'static str,
        change: impl Fn(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        change(&mut self.settings);
        cx.notify();
        let Some(folder) = self.config.clone() else {
            nowhere_to_keep(cx);
            return;
        };
        let shown = self.settings.clone();
        let asked = SystemTime::now();
        let keep =
            move |folder: &Path| config::change_asked(key, asked, folder, Some(&shown), change);
        write(folder, keep, not_kept, cx);
    }

    /// A choice among ports, `<id>-<n>` each, none of them first.
    fn devices(
        id: &'static str,
        choice: Choice,
        cx: &mut Context<Self>,
        on_choose: impl Fn(&mut Self, Option<String>, &mut Context<Self>) + 'static,
    ) -> Select {
        let this = cx.entity().downgrade();
        let Choice {
            values,
            titles,
            chosen,
        } = choice;
        let options = titles
            .into_iter()
            .enumerate()
            .map(|(at, title)| SelectOption::new(at.to_string(), title));
        Select::new(id, options, chosen)
            .width(LONG)
            .on_choose(move |index, _, cx| {
                let port = values[index].clone();
                this.update(cx, |this, cx| on_choose(this, port, cx)).ok();
            })
    }

    /// The player's piano, whether it is there or not.
    fn your_piano(&self, window: &mut Window, cx: &mut Context<Self>) -> Group {
        let here = self.piano_is_here(cx);
        let saved = self.settings.midi_in.as_deref();
        let input = port_choice(&self.inputs, saved, "Any piano");
        // A piano can be chosen, or was: another may be the one plugged in. The system's own port, which
        // is always there, is none.
        let choices = saved.is_some() || !midi_in::wanted(&self.inputs, None).is_empty();
        let missing = saved.filter(|saved| midi_out::find(&self.inputs, saved).is_none());
        let input = Self::devices("settings-input", input, cx, |this, port, cx| {
            this.choose_input(port, cx)
        });
        let lit = !self.lit.is_zero();
        let light = fade("settings-heard", lit, LIGHTING, window, cx);
        let piano = match here {
            true => Row::new(
                "settings-here",
                "Piano connected",
                match lit {
                    true => "Gamme hears your key.",
                    false => "Press a key: this line lights up when Gamme hears it.",
                },
            )
            .lit(light)
            .control(input),
            false => {
                let line = match missing {
                    Some(port) if self.listed => {
                        format!("Gamme waits for {port}, chosen here, and hears no other.")
                    }
                    _ => "It is found on its own once plugged in.".to_owned(),
                };
                let row = Row::new("settings-here", "No piano connected", line);
                let row = match choices {
                    true => row.control(input),
                    false => row,
                };
                row.control(
                    Button::secondary("settings-connect", "How to connect")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenConnect))),
                )
            }
        };

        let saved = self.settings.midi_out.as_deref();
        let missing = saved.filter(|saved| midi_out::find(&self.outputs, saved).is_none());
        let line = match (missing, saved) {
            (Some(port), _) if self.listed => {
                format!("{port} is not connected: this computer plays until it is.")
            }
            (_, Some(_)) => "Your piano plays the piece, not this computer.".to_owned(),
            _ => "This computer, or a piano with its own speakers.".to_owned(),
        };
        let output = port_choice(&self.outputs, saved, "This computer");
        let output = Self::devices("settings-output", output, cx, |this, port, cx| {
            this.choose_output(port, cx)
        });
        let sound = Row::new("settings-sound-from", "Where the sound comes from", line);

        let late = (here || self.calibration.is_some()).then(|| {
            let label = match self.calibration {
                Some(_) => "Stop",
                None => "Measure",
            };
            Row::new(
                "settings-late",
                "Do your notes count as late?",
                self.latency_line(),
            )
            .control(
                Button::secondary("settings-calibrate", label)
                    .disabled(!self.read)
                    .on_click(cx.listener(|this, _, _, cx| this.calibrate(cx))),
            )
        });
        let look = Button::quiet(
            "settings-look",
            if self.looking {
                "Looking…"
            } else {
                "Look again"
            },
        )
        .disabled(self.looking)
        .on_click(cx.listener(|this, _, _, cx| this.look_again(cx)));
        Group::new("settings-your-piano", "Your piano")
            .action(look)
            .child(piano)
            .child(sound.control(output))
            .children(late)
    }

    fn sound(&self, cx: &mut Context<Self>) -> Group {
        let own = self.settings.midi_out.is_some();
        let current = self.settings.font();
        let pianos = soundfont::FONTS.iter().enumerate().map(|(at, font)| {
            let state = if self.downloaded.get(at).copied().unwrap_or(false) {
                "downloaded"
            } else {
                "downloaded the first time you play"
            };
            SelectOption::new(font.id, font.name)
                .line(format!("{}, {state}", mib(font.archive_bytes)))
        });
        let chosen = soundfont::FONTS
            .iter()
            .position(|font| font.id == current.id)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let piano = Select::new("settings-piano", pianos, chosen)
            .width(LONG)
            .on_choose(move |index, _, cx| {
                let id = soundfont::FONTS[index].id;
                this.update(cx, |this, cx| this.choose_piano(id, cx)).ok();
            });

        let touches = Touch::ALL
            .iter()
            .map(|touch| SelectOption::new(touch.id(), touch.name()).line(touch.line()));
        let chosen = Touch::ALL
            .iter()
            .position(|touch| *touch == self.settings.touch)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let touch = Select::new("settings-touch", touches, chosen)
            .width(LONG)
            .on_choose(move |index, _, cx| {
                let touch = Touch::ALL[index];
                this.update(cx, |this, cx| this.choose_touch(touch, cx))
                    .ok();
            });
        let touch_line = match own {
            true => "For the sound of this computer: your piano has a setting of its own.",
            false => "Choose Light if soft notes are hard to hear.",
        };
        Group::new("settings-sound", "Sound")
            .child(
                Row::new(
                    "settings-piano-row",
                    "Piano sound",
                    piano_line(&self.downloaded, own),
                )
                .control(piano),
            )
            .child(Row::new("settings-touch-row", "How hard you press", touch_line).control(touch))
    }

    fn on_screen(&self, cx: &mut Context<Self>) -> Group {
        let (colours, line) = appearance::control(self.state.clone(), cx);
        let this = cx.entity().downgrade();
        let chosen = NoteNames::ALL
            .iter()
            .position(|names| *names == self.settings.note_names)
            .unwrap_or(0);
        let names = NoteNames::ALL.map(|names| SelectOption::new(names.id(), names.name()));
        let names = Select::new("settings-note-names", names, chosen)
            .width(SHORT)
            .on_choose(move |index, _, cx| {
                this.update(cx, |this, cx| this.choose_names(NoteNames::ALL[index], cx))
                    .ok();
            });
        let this = cx.entity().downgrade();
        let effects = switch(
            "settings-effects",
            self.settings.effects.on(),
            !self.read,
            move |on, _, cx| {
                this.update(cx, |this, cx| this.choose_effects(on, cx)).ok();
            },
        );
        let this = cx.entity().downgrade();
        let key_names = switch(
            "settings-key-names",
            self.settings.key_names,
            !self.read,
            move |shown, _, cx| {
                this.update(cx, |this, cx| this.choose_key_names(shown, cx))
                    .ok();
            },
        );
        Group::new("settings-on-screen", "On screen")
            .child(Row::new("settings-colours", "Colours", line).control(colours))
            .child(
                Row::new("settings-names-row", "Note names", "C D E, or do ré mi.").control(names),
            )
            .child(
                Row::new(
                    "settings-key-names-row",
                    "Names on the piano keys",
                    "Shown around the keys of your piece.",
                )
                .control(key_names),
            )
            .child(
                Row::new(
                    "settings-effects-row",
                    "Light and sparks",
                    "When you press a right key. Turned off, your points still show.",
                )
                .control(effects),
            )
    }

    /// The daily goal, where it is found again once refused or turned off.
    fn goal(cx: &App) -> Option<Group> {
        let daily = daily::current(cx).filter(|daily| daily.read(cx).is_read())?;
        let goal = daily.read(cx).goal();
        let length = goal_card::lengths("settings-goal", goal, true, move |minutes, _, cx| {
            daily.update(cx, |daily, cx| daily.set_goal(minutes, cx));
        });
        let title = match goal {
            0 => "No daily goal".to_owned(),
            _ => format!("{goal} minutes a day"),
        };
        Some(
            Group::new("settings-daily", "Daily goal").child(
                Row::new(
                    "settings-goal-row",
                    title,
                    "Only the time you really play is counted.",
                )
                .control(length),
            ),
        )
    }

    fn gamme(&self, cx: &mut Context<Self>) -> Group {
        let this = cx.entity().downgrade();
        let on_checks = move |checks: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose_checks(checks, cx))
                .ok();
        };
        let about = Row::new(
            "settings-about-row",
            "About",
            "Who made the piano sound, the scores and the typefaces, and their licences.",
        )
        .control(
            Button::secondary("settings-about", "Read").on_click(cx.listener(|this, _, _, cx| {
                cx.emit(OpenAbout(this.settings.font()));
            })),
        );
        Group::new("settings-gamme", "Gamme")
            .children(update_view::rows(&self.updates, self.read, on_checks, cx))
            .child(about)
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, that) = (cx.entity().downgrade(), cx.entity().downgrade());
        Doc::new(
            "settings",
            &self.focus,
            self.from,
            "Settings",
            "Gamme works as it is. Change something only if you want to.",
        )
        .on_back(move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Back)).ok();
        })
        .on_piano(move |_, cx| {
            that.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        })
        .child(self.your_piano(window, cx))
        .child(self.sound(cx))
        .child(self.on_screen(cx))
        .children(Self::goal(cx))
        .child(self.gamme(cx))
    }
}

#[cfg(test)]
pub mod testing {
    use gpui_kit::{App, Global};

    /// What the writes asked for from now on wait for: its closing.
    struct Held(async_channel::Receiver<()>);

    impl Global for Held {}

    /// The writes asked for from now on write nothing until what this gives is dropped.
    pub fn hold_writes(cx: &mut App) -> async_channel::Sender<()> {
        let (hold, held) = async_channel::bounded(1);
        cx.set_global(Held(held));
        hold
    }

    /// Those asked for from now on are held no more; those asked for before still are.
    pub fn hold_no_more(cx: &mut App) {
        cx.remove_global::<Held>();
    }

    pub(super) fn held(cx: &App) -> Option<async_channel::Receiver<()>> {
        cx.try_global::<Held>().map(|held| held.0.clone())
    }

    pub(super) async fn let_go(held: Option<async_channel::Receiver<()>>) {
        if let Some(held) = held {
            held.recv().await.ok();
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        App, AppContext as _, Entity, SharedString, TestAppContext, VisualTestContext, px, size,
    };

    use super::testing::{hold_no_more, hold_writes};
    use super::{
        Back, Folders, LISTEN_EVERY, LIT, OpenAbout, OpenConnect, PortInfo, SettingsPage, delay,
        keep_effects, keep_hands, mib, piano_line, port_choice,
    };
    use crate::config::Settings;
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::effects::{self, Effects, Strength};
    use crate::last_writes::{
        self,
        testing::{after_gpui, run_then_quit},
    };
    use crate::midi_in::{Keys, MidiIn, Pedal, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::progress::Store;
    use crate::spelling::NoteNames;
    use crate::touch::Touch;
    use crate::update::testing::Fake;
    use crate::updates::Updates;
    use crate::{appearance, config, soundfont, theme};

    const KEYBOARD: &str = "Stage Keys MIDI 1 40:0";
    const SPEAKERS: &str = "Stage Piano MIDI 1 20:0";

    /// The folders of a test, never the real ones.
    fn folders(folder: &Path) -> Folders {
        let part = |name: &str| Some(folder.join(name));
        Folders {
            config: part("config"),
            data: part("data"),
            state: part("state"),
        }
    }

    /// The page in a window `width` by `height`, of the settings kept in `folder`, and of the build
    /// `fake` has installed, without a MIDI port.
    fn page<'a>(
        folder: &Path,
        fake: &Fake,
        size: (f32, f32),
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<SettingsPage>,
        Entity<Updates>,
        &'a mut VisualTestContext,
    ) {
        page_on(&Arc::new(FakePorts::new(&[], &[])), folder, fake, size, cx)
    }

    /// The same, on these ports.
    fn page_on<'a>(
        ports: &Arc<FakePorts>,
        folder: &Path,
        fake: &Fake,
        (width, height): (f32, f32),
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<SettingsPage>,
        Entity<Updates>,
        &'a mut VisualTestContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (store, clock) = (Store::at(&folder.join("state")), FakeClock::at(18).clock());
        let daily = cx.new(|cx| Daily::new(Some(store), clock, || true, cx));
        cx.update(|cx| daily::share(daily, cx));
        let config = folder.join("config");
        let chosen = config::read(&config).unwrap().midi_in;
        let midi_in = MidiIn::start(ports.clone(), move || chosen);
        let (folders, ports) = (folders(folder), ports.clone());
        let here = fake.here();
        let updates = cx.new(|cx| Updates::new(Some(here), Some(config), false, cx));
        let given = updates.clone();
        let (page, cx) = cx.add_window_view(|window, cx| {
            SettingsPage::new("Home", folders, ports, midi_in, given, window, cx)
        });
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        assert!(page.read_with(cx, |page, _| page.read));
        (page, updates, cx)
    }

    /// Opens a select and picks one of its options.
    fn choose(cx: &mut VisualTestContext, select: &'static str, option: &str) {
        cx.update(|window, cx| window.click(select, cx));
        // Its list fades in.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let option = SharedString::from(format!("{select}-{option}"));
        cx.update(|window, cx| window.click(option, cx));
        cx.run_until_parked();
        // And fades out, over the row below meanwhile, whose click it would take.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn says(cx: &mut VisualTestContext, words: &str) -> bool {
        cx.update(|window, _| window.try_find_by_label(words).is_some())
    }

    /// Waits for MIDI in's own thread, then for the page to say so.
    fn comes_to_say(cx: &mut VisualTestContext, words: &str) {
        let started = Instant::now();
        loop {
            cx.executor().advance_clock(LISTEN_EVERY);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            if says(cx, words) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited for: {words}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[gpui_kit::test]
    fn each_choice_is_changed_kept_and_read_back(cx: &mut TestAppContext) {
        type Is = fn(&Settings) -> bool;
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let ports = Arc::new(FakePorts::new(&[SPEAKERS], &[KEYBOARD]));
        let (page, _, cx) = page_on(&ports, folder.path(), &fake, (900., 4_000.), cx);
        let choices: [(&'static str, &str, Is); 5] = [
            ("settings-input", "1", |it| {
                it.midi_in.as_deref() == Some("Stage Keys MIDI 1")
            }),
            ("settings-output", "1", |it| {
                it.midi_out.as_deref() == Some("Stage Piano MIDI 1")
            }),
            ("settings-piano", soundfont::CONCERT_GRAND.id, |it| {
                it.font().id == soundfont::CONCERT_GRAND.id
            }),
            ("settings-touch", "heavy", |it| it.touch == Touch::Heavy),
            ("settings-note-names", "syllables", |it| {
                it.note_names == NoteNames::Syllables
            }),
        ];
        for (select, option, is) in choices {
            assert!(!is(&config::read(&kept).unwrap()), "{select} before");
            choose(cx, select, option);
            assert!(is(&config::read(&kept).unwrap()), "{select}");
        }
        // Back to none of the ports.
        choose(cx, "settings-input", "0");
        choose(cx, "settings-output", "0");
        let now = config::read(&kept).unwrap();
        assert_eq!((now.midi_in, now.midi_out), (None, None));

        page.update(cx, |page, cx| page.choose_latency(32, cx));
        cx.run_until_parked();
        let now = config::read(&kept).unwrap();
        assert_eq!(now.latency_ms, 32);
        // Each is kept beside the others.
        assert_eq!(now.touch, Touch::Heavy);
        assert_eq!(now.note_names, NoteNames::Syllables);
    }

    #[gpui_kit::test]
    fn the_colours_chosen_are_kept_where_they_were(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let state = folder.path().join("state");
        for (option, shade) in [
            ("light", appearance::Shade::Light),
            ("dark", appearance::Shade::Dark),
        ] {
            // No desktop's theme can be used here, so none is offered.
            choose(cx, "appearance-colours", option);
            let kept = appearance::read(&state).unwrap();
            assert_eq!(kept.shade, shade);
            assert_eq!(kept.colours, appearance::Colours::Gamme);
        }
    }

    #[gpui_kit::test]
    fn new_things_are_tried_early_or_not(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        for channel in ["beta", "stable"] {
            cx.update(|window, cx| window.click("settings-version-channel", cx));
            cx.run_until_parked();
            assert_eq!(fake.here().following().channel, channel);
        }
    }

    #[gpui_kit::test]
    fn a_key_lights_the_piano_s_line_for_a_moment_also_after_a_measure(cx: &mut TestAppContext) {
        const WAITS: &str = "Press a key: this line lights up when Gamme hears it.";
        const HEARD: &str = "Gamme hears your key.";
        let folder = tempfile::tempdir().unwrap();
        // The clicks go to a port: nothing is downloaded, and no sound is made.
        let mut settings = Settings::default();
        settings.midi_out = Some("Stage Piano MIDI 1".to_owned());
        config::save(&folder.path().join("config"), &settings).unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let ports = Arc::new(FakePorts::new(&[SPEAKERS], &[KEYBOARD]));
        let (page, _, cx) = page_on(&ports, folder.path(), &fake, (900., 4_000.), cx);
        for measured in ["", "stopped", "left for another page"] {
            comes_to_say(cx, WAITS);
            if !measured.is_empty() {
                cx.update(|window, cx| window.click("settings-calibrate", cx));
                cx.run_until_parked();
                assert!(page.read_with(cx, |page, _| page.calibration.is_some()));
                match measured {
                    "stopped" => {
                        cx.update(|window, cx| window.click("settings-calibrate", cx));
                    }
                    _ => {
                        page.update_in(cx, |page, window, cx| {
                            page.leave(cx);
                            page.enter(window, cx);
                        });
                    }
                }
                cx.run_until_parked();
                assert!(says(cx, "Stopped. Nothing was changed."), "{measured}");
            }
            assert!(ports.send_from(KEYBOARD, &[0x90, 60, 100]));
            assert!(ports.send_from(KEYBOARD, &[0x80, 60, 0]));
            comes_to_say(cx, HEARD);
            cx.executor().advance_clock(LIT);
            comes_to_say(cx, WAITS);
        }
    }

    #[gpui_kit::test]
    fn without_a_piano_the_page_says_so_and_how_to_connect_one(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let there = |cx: &mut VisualTestContext, id: &'static str| {
            cx.update(|window, _| window.try_find(id).is_some())
        };
        // The port every system has.
        let through = "Midi Through:Midi Through Port-0 14:0";
        let ports = Arc::new(FakePorts::new(&[], &[through]));
        let (shown, _, cx) = page_on(&ports, folder.path(), &fake, (900., 4_000.), cx);
        let asked = Rc::new(Cell::new(0));
        let heard = asked.clone();
        cx.update(|_, cx| {
            cx.subscribe(&shown, move |_, _: &OpenConnect, _| {
                heard.set(heard.get() + 1)
            })
            .detach();
        });
        assert!(says(cx, "It is found on its own once plugged in."));
        // Nothing to choose, nor to measure.
        assert!(!there(cx, "settings-input") && !there(cx, "settings-calibrate"));
        cx.update(|window, cx| window.click("settings-connect", cx));
        assert_eq!(asked.get(), 1);

        // The piano chosen is not the one plugged in: another can be chosen.
        let mut settings = Settings::default();
        settings.midi_in = Some("Old piano".to_owned());
        config::save(&folder.path().join("config"), &settings).unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[KEYBOARD]));
        let (_, _, cx) = page_on(&ports, folder.path(), &fake, (900., 4_000.), cx);
        assert!(says(
            cx,
            "Gamme waits for Old piano, chosen here, and hears no other."
        ));
        choose(cx, "settings-input", "1");
        let kept = config::read(&folder.path().join("config")).unwrap();
        assert_eq!(kept.midi_in.as_deref(), Some("Stage Keys MIDI 1"));
        comes_to_say(cx, "Press a key: this line lights up when Gamme hears it.");
        assert!(there(cx, "settings-calibrate"));
    }

    #[gpui_kit::test]
    fn the_way_back_says_where_it_leads_and_escape_goes_there_too(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (page, _, cx) = page(folder.path(), &fake, (1_100., 700.), cx);
        let backs = Rc::new(Cell::new(0));
        let heard = backs.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
        });
        assert!(says(cx, "Home"));
        cx.update(|window, cx| window.click("settings-back", cx));
        assert_eq!(backs.get(), 1);
        cx.simulate_keystrokes("space escape");
        assert_eq!(backs.get(), 2);
    }

    #[gpui_kit::test]
    fn the_effects_chosen_and_the_check_turned_off_are_used_and_kept(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, updates, cx) = page(folder.path(), &fake, (900., 4_000.), cx);

        // On for who never chose: a click turns them off, another gives them back.
        for on in [false, true] {
            cx.update(|window, cx| window.click("settings-effects", cx));
            cx.run_until_parked();
            let wanted = Effects::default().switched(on);
            assert_eq!(cx.update(|_, cx| effects::current(cx)), wanted);
            assert_eq!(config::read(&kept).unwrap().effects, wanted);
        }

        // The check for new versions, turned off here, is off at once and at the next start.
        assert!(updates.read_with(cx, |updates, _| updates.checks()));
        cx.update(|window, cx| window.click("settings-version-checks", cx));
        cx.run_until_parked();
        assert!(!updates.read_with(cx, |updates, _| updates.checks()));
        assert!(!config::read(&kept).unwrap().check_updates);
    }

    #[gpui_kit::test]
    fn the_names_on_the_piano_keys_are_hidden_then_shown_and_kept_so(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let chosen = [(); 2].map(|()| {
            cx.update(|window, cx| window.click("settings-key-names", cx));
            cx.run_until_parked();
            config::read(&kept).unwrap().key_names
        });
        assert_eq!(chosen, [false, true]);
    }

    #[gpui_kit::test]
    fn the_names_on_the_piano_keys_are_said_in_plain_words(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let words = [
            "Names on the piano keys",
            "Shown around the keys of your piece.",
        ];
        assert_eq!(words.map(|words| says(cx, words)), [true, true]);
    }

    #[gpui_kit::test]
    fn the_names_on_the_piano_keys_come_after_the_note_names(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let mut rows = [
            "settings-effects-row",
            "settings-key-names-row",
            "settings-names-row",
        ];
        cx.update(|window, _| {
            rows.sort_by(|&a, &b| {
                let top = |id: &'static str| f32::from(window.find(id).bounds().top());
                top(a).total_cmp(&top(b))
            });
        });
        let wanted = [
            "settings-names-row",
            "settings-key-names-row",
            "settings-effects-row",
        ];
        assert_eq!(rows, wanted);
    }

    /// What the play screen turned off is off here too, though the file does not say so yet.
    #[gpui_kit::test]
    fn the_switch_shows_what_was_chosen_over_a_piece(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let off = Effects::default().switched(false);
        cx.update(|cx| cx.set_global(off));
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        cx.update(|window, cx| window.click("settings-effects", cx));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| effects::current(cx)).on());
        let kept = config::read(&folder.path().join("config")).unwrap();
        assert!(kept.effects.on());
    }

    /// Turned off over a piece while what was just changed here is still on its way to the file.
    #[gpui_kit::test]
    fn light_and_sparks_switched_as_a_setting_is_written_keep_both(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let hold = cx.update(|_, cx| hold_writes(cx));
        choose(cx, "settings-touch", "heavy");
        let now = config::read(&kept).unwrap();
        assert_eq!(now.touch, Touch::default(), "on its way");

        cx.update(|_, cx| {
            hold_no_more(cx);
            keep_effects(Some(kept.clone()), false, cx);
        });
        cx.run_until_parked();
        drop(hold);
        cx.run_until_parked();
        let now = config::read(&kept).unwrap();
        assert_eq!(
            (now.touch, now.effects.on()),
            (Touch::Heavy, false),
            "one of the two changes is lost"
        );
    }

    /// As a command in a terminal does, before the page writes, then after.
    #[gpui_kit::test]
    fn what_is_changed_elsewhere_is_kept_beside_what_the_page_changes(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let grand = soundfont::CONCERT_GRAND.id;
        config::change(&kept, None, |it| it.piano = grand.to_owned()).unwrap();
        choose(cx, "settings-touch", "heavy");
        let now = config::read(&kept).unwrap();
        assert_eq!((now.piano.as_str(), now.touch), (grand, Touch::Heavy));

        config::change(&kept, None, |it| it.latency_ms = 12).unwrap();
        cx.update(|window, cx| window.click("settings-key-names", cx));
        cx.run_until_parked();
        let now = config::read(&kept).unwrap();
        assert_eq!((now.piano.as_str(), now.touch), (grand, Touch::Heavy));
        assert_eq!((now.latency_ms, now.key_names), (12, false));
    }

    #[gpui_kit::test]
    fn light_and_sparks_and_the_hands_switched_over_a_piece_change_nothing_else(
        cx: &mut TestAppContext,
    ) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let strong = Effects::new(Strength::Strong);
        config::change(&kept, None, |it| it.effects = strong).unwrap();
        for on in [false, true] {
            cx.update(|cx| {
                keep_effects(Some(kept.clone()), on, cx);
                keep_hands(Some(kept.clone()), on, cx);
            });
            cx.run_until_parked();
            let now = config::read(&kept).unwrap();
            assert_eq!((now.effects, now.hands), (strong.switched(on), on));
        }
    }

    #[gpui_kit::test]
    fn a_choice_on_the_page_takes_the_place_of_a_file_that_cannot_be_read(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(config::file(&kept), "not settings").unwrap();
        choose(cx, "settings-touch", "heavy");
        let now = config::read(&kept).map(|settings| settings.touch);
        assert_eq!(now, Ok(Touch::Heavy));
        let aside = std::fs::read_to_string(kept.join("settings.json.unreadable"));
        assert_eq!(aside.unwrap(), "not settings");
    }

    #[test]
    fn what_is_chosen_just_before_the_quit_is_kept_on_a_slow_disk() {
        let folder = tempfile::tempdir().unwrap();
        let (config, state) = (folder.path().join("config"), folder.path().join("state"));
        let (settings, colours) = (config.clone(), state.clone());
        let start = move |cx: &mut App| {
            let slow = hold_writes(cx);
            keep_hands(Some(settings.clone()), false, cx);
            // It waits for the one before.
            keep_effects(Some(settings), false, cx);
            // As the control of the colours does.
            let light = |state: &Path| {
                appearance::change(state, |kept| kept.shade = appearance::Shade::Light)
            };
            super::write(colours, light, super::not_kept, cx);
            after_gpui(move || drop(slow), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        let kept = config::read(&config).unwrap();
        let shade = appearance::read(&state).unwrap().shade;
        assert_eq!(
            (kept.hands, kept.effects.on(), shade),
            (false, false, appearance::Shade::Light),
            "the hands, the effects or the colours chosen are lost"
        );
    }

    /// Another window's, or a command's, made while the disk keeps this one's waiting.
    #[gpui_kit::test]
    fn a_choice_kept_late_does_not_replace_a_later_one(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let off = Effects::default().switched(false);
        config::change(&kept, None, |it| (it.hands, it.effects) = (false, off)).unwrap();
        let slow = cx.update(|_, cx| hold_writes(cx));
        cx.update(|_, cx| {
            keep_hands(Some(kept.clone()), true, cx);
            keep_effects(Some(kept.clone()), true, cx);
        });
        choose(cx, "settings-touch", "heavy");
        // Later by the clock too, which counts in ms.
        std::thread::sleep(Duration::from_millis(20));
        for on in [true, false] {
            let later = |it: &mut Settings| {
                it.hands = on;
                it.effects = it.effects.switched(on);
                it.touch = Touch::Normal;
            };
            config::change(&kept, None, later).unwrap();
        }
        drop(slow);
        cx.run_until_parked();
        let now = config::read(&kept).unwrap();
        assert_eq!(
            (now.hands, now.effects.on(), now.touch),
            (false, false, Touch::Normal),
            "an older choice took the place of a later one"
        );
    }

    /// As `gamme settings set hands on` does while the window's "off" waits for the disk.
    #[gpui_kit::test]
    fn a_choice_kept_late_leaves_a_command_that_chose_what_was_there(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("config");
        assert!(config::read(&kept).unwrap().hands);
        let slow = cx.update(hold_writes);
        cx.update(|cx| keep_hands(Some(kept.clone()), false, cx));
        // Later by the clock too, which counts in ms.
        std::thread::sleep(Duration::from_millis(20));
        config::choose("hands", &kept, |it| it.hands = true).unwrap();
        drop(slow);
        cx.run_until_parked();
        assert!(
            config::read(&kept).unwrap().hands,
            "an older choice took the place of the command's"
        );
    }

    /// A change waits longer for the folder than this quit does.
    #[test]
    fn gamme_ends_though_another_keeps_the_folder_of_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let other = std::fs::File::open(folder.path()).unwrap();
        other.lock().unwrap();
        let config = folder.path().to_owned();
        let start = move |cx: &mut App| keep_hands(Some(config), false, cx);
        let written = run_then_quit(start, Duration::from_millis(300));
        assert!(!written, "the change was waited for past the bound");
        // Over before the folder goes: it would be made again.
        drop(other);
        assert!(last_writes::wait(Duration::from_secs(60)));
    }

    #[gpui_kit::test]
    fn settings_that_cannot_be_read_are_left_as_they_are(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 560.), cx);
        let config = folder.path().join("config");
        let file = config.join("settings.json");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(&file, "not settings").unwrap();
        cx.update(|_, cx| keep_effects(Some(config), false, cx));
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not settings");
        assert!(
            !cx.update(|_, cx| effects::current(cx)).on(),
            "used all the same"
        );
    }

    #[gpui_kit::test]
    fn the_daily_goal_is_set_and_turned_off_here(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let (_, _, cx) = page(folder.path(), &fake, (900., 4_000.), cx);
        let daily = cx.update(|_, cx| daily::current(cx).unwrap());
        for (option, minutes) in [("15", 15), ("0", 0)] {
            choose(cx, "settings-goal", option);
            assert_eq!(daily.read_with(cx, |daily, _| daily.goal()), minutes);
            assert!(!daily.read_with(cx, |daily, _| daily.offers()));
        }
    }

    #[gpui_kit::test]
    fn the_last_button_is_scrolled_to_and_opens_about_with_the_piano_chosen(
        cx: &mut TestAppContext,
    ) {
        for size in SIZES {
            let folder = tempfile::tempdir().unwrap();
            let mut settings = Settings::default();
            settings.piano = soundfont::CONCERT_GRAND.id.to_owned();
            config::save(&folder.path().join("config"), &settings).unwrap();
            let fake = Fake::new("0.3.0", "stable", "main");
            fake.release("0.3.0", "");
            let (page, _, cx) = page(folder.path(), &fake, size, cx);
            let asked = Rc::new(Cell::new(""));
            let heard = asked.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, OpenAbout(font), _| heard.set(font.id))
                    .detach();
            });
            click_the_last(cx, size, "settings-about");
            assert_eq!(asked.get(), soundfont::CONCERT_GRAND.id);
        }
    }

    /// Each key and its velocity, and the pedal's values.
    #[derive(Default)]
    struct Heard(Mutex<Vec<(u8, u8)>>, Mutex<Vec<u8>>);

    impl Keys for Heard {
        fn played(&self, played: Played, _: &PortInfo) {
            self.0.lock().unwrap().push((played.key, played.velocity));
        }

        fn pedal(&self, pedal: Pedal, _: &PortInfo) {
            self.1.lock().unwrap().push(pedal.value);
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[gpui_kit::test]
    fn look_again_repairs_a_dead_connection_with_every_port_or_one_and_lets_go_what_was_held(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let folder = tempfile::tempdir().unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[KEYBOARD]));
        let midi_in = MidiIn::start(ports.clone(), || None);
        let (folders, listener) = (folders(folder.path()), midi_in.clone());
        let given = ports.clone();
        let updates = cx.new(|cx| Updates::new(None, None, false, cx));
        let (page, cx) = cx.add_window_view(|window, cx| {
            SettingsPage::new("Home", folders, given, midi_in, updates, window, cx)
        });
        // In the place of the page's own.
        let heard = Arc::new(Heard::default());
        let _attached = listener.attach(heard.clone());
        cx.run_until_parked();
        until("the keyboard", || ports.input_connections() == 1);

        // Every port.
        until("a key held", || ports.send_from(KEYBOARD, &[0x90, 60, 100]));
        assert!(ports.send_from(KEYBOARD, &[0xB0, 64, 127]));
        ports.replug_input_unseen(KEYBOARD);
        assert!(!ports.send_from(KEYBOARD, &[0x80, 60, 0]), "dead");
        page.update(cx, |page, cx| page.look_again(cx));
        cx.run_until_parked();
        until("the keyboard heard again", || {
            ports.send_from(KEYBOARD, &[0x90, 62, 100])
        });
        assert_eq!(ports.input_connections(), 2);
        assert_eq!(*heard.0.lock().unwrap(), [(60, 100), (60, 0), (62, 100)]);
        assert_eq!(*heard.1.lock().unwrap(), [127, 0]);
        assert!(ports.send_from(KEYBOARD, &[0x80, 62, 0]));
        heard.0.lock().unwrap().clear();
        heard.1.lock().unwrap().clear();

        let keyboard = Some("Stage Keys MIDI 1".to_owned());
        page.update(cx, |page, cx| page.choose_input(keyboard, cx));
        cx.run_until_parked();
        until("the choice", || ports.input_connections() == 3);
        until("a key held", || ports.send_from(KEYBOARD, &[0x90, 60, 100]));
        assert!(ports.send_from(KEYBOARD, &[0xB0, 64, 127]));
        page.update(cx, |page, cx| page.look_again(cx));
        cx.run_until_parked();
        until("connected to again", || ports.input_connections() == 4);
        assert_eq!(*heard.0.lock().unwrap(), [(60, 100), (60, 0)]);
        assert_eq!(*heard.1.lock().unwrap(), [127, 0]);
        until("the keyboard heard again", || {
            ports.send_from(KEYBOARD, &[0x90, 62, 100])
        });
    }

    fn port(id: &str, name: &str) -> PortInfo {
        PortInfo {
            id: id.into(),
            name: name.into(),
        }
    }

    fn ports() -> Vec<PortInfo> {
        vec![
            port("14:0", "Midi Through 14:0"),
            port("24:0", "Digital Piano MIDI 1 24:0"),
        ]
    }

    #[test]
    fn nothing_saved_is_the_first_option() {
        let choice = port_choice(&ports(), None, "Built-in piano");
        assert_eq!(choice.chosen, 0);
        assert_eq!(choice.titles[0], "Built-in piano");
        assert_eq!(choice.values[0], None);
        // The ports are offered by the name that is kept, without ALSA's numbers.
        assert_eq!(choice.titles[1..], ["Midi Through", "Digital Piano MIDI 1"]);
        assert_eq!(
            choice.values[1..],
            [
                Some("Midi Through".to_owned()),
                Some("Digital Piano MIDI 1".to_owned())
            ]
        );
    }

    #[test]
    fn identical_devices_are_two_options_each_chosen_by_its_own_key() {
        let twins = [
            port("24:0", "Twin Keys MIDI 1 24:0"),
            port("32:0", "Twin Keys MIDI 1 32:0"),
        ];
        let choice = port_choice(&twins, None, "Every port");
        assert_eq!(
            choice.titles,
            ["Every port", "Twin Keys MIDI 1", "Twin Keys MIDI 1 (2)"]
        );
        assert_eq!(
            choice.values[1..],
            [
                Some("Twin Keys MIDI 1".to_owned()),
                Some("Twin Keys MIDI 1 (2)".to_owned())
            ]
        );
        // What was kept is chosen again: the second one is not mistaken for the first.
        let second = port_choice(&twins, Some("Twin Keys MIDI 1 (2)"), "Every port");
        assert_eq!(second.chosen, 2);
        assert_eq!(second.values.len(), 3);
        // An older file's plain name is the first.
        let first = port_choice(&twins, Some("Twin Keys MIDI 1"), "Every port");
        assert_eq!(first.chosen, 1);
        // One of them alone: the second is not connected, and says so.
        let alone = port_choice(&twins[1..], Some("Twin Keys MIDI 1 (2)"), "Every port");
        assert_eq!(alone.titles[2], "Twin Keys MIDI 1 (2) (not connected)");
        assert_eq!(alone.chosen, 2);
    }

    #[test]
    fn a_port_saved_is_chosen_whatever_its_numbers_are_now() {
        let choice = port_choice(&ports(), Some("Digital Piano MIDI 1 20:0"), "Every port");
        assert_eq!(choice.chosen, 2);
        assert_eq!(choice.values.len(), 3);
    }

    #[test]
    fn a_port_saved_that_is_unplugged_is_still_the_choice_and_says_so() {
        let choice = port_choice(&ports(), Some("Old piano"), "Built-in piano");
        assert_eq!(choice.chosen, 3);
        assert_eq!(choice.values[3], Some("Old piano".to_owned()));
        assert_eq!(choice.titles[3], "Old piano (not connected)");
        let none = port_choice(&[], Some("Old piano"), "Built-in piano");
        assert_eq!(none.chosen, 1);
    }

    #[test]
    fn a_latency_is_said_in_words() {
        assert_eq!(delay(32), "32 ms late");
        assert_eq!(delay(0), "on time");
        assert_eq!(delay(-15), "15 ms early");
    }

    #[test]
    fn what_is_downloaded_already_is_said() {
        let small = soundfont::FONTS.map(|font| font.id == soundfont::SMALL_PIANO.id);
        assert!(piano_line(&small, false).starts_with("The small one is ready."));
        assert!(piano_line(&small.map(|it| !it), false).starts_with("The grand piano is ready."));
        assert_eq!(piano_line(&[true; 2], false), "Both are ready.");
        assert!(piano_line(&[], false).starts_with("Downloaded once"));
        assert!(piano_line(&small, true).starts_with("Used only when your piano"));
    }

    #[test]
    fn a_size_is_said_in_mebibytes() {
        assert_eq!(mib(soundfont::SMALL_PIANO.archive_bytes), "6 MiB");
        assert_eq!(mib(soundfont::CONCERT_GRAND.archive_bytes), "296 MiB");
    }
}
