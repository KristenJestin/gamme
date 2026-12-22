//! MIDI out: the piece, played on a MIDI output (a piano with its own speakers) instead of the
//! built-in one, as another implementation of [`Audio`], the seam `player.rs` opens its sound
//! through.
//!
//! Nothing renders here, so nothing paces the clock as the audio callback does: a thread of its
//! own does, by the wall clock, and feeds the very same [`Renderer`] as the built-in piano (the
//! hands, the held keys, the seeks and the pauses behave alike), at a virtual rate of 1 kHz so
//! that a note goes out within a millisecond of its time. The thread is not the audio callback's:
//! the callback never calls MIDI, and this one may block on the port as it likes.
//!
//! What sounds is always let go of: on a pause, a seek, the seam of the A–B loop or the end of the
//! piece (the renderer releases every key): a note-off for each key of the piece that sounds, then All Notes Off; and
//! when the output closes (a different port is chosen, the player goes): every key, the sustain
//! pedal, All Sound Off and All Notes Off. The player's own keys ([`Live`]) are kept apart from
//! the piece's: a pause or a seek does not cut a key the player holds.
//!
//! A port that disappears is told by a failed send, or by the port missing from the list (an
//! unplugged USB piano does not always fail a send), which a thread of its own looks at five times a
//! second: `lost` is set, nothing is sent any more, and the player goes on with the built-in piano
//! and says so. A piano plugged back at the same address between two looks is not seen: what is sent
//! goes nowhere and does not fail.
//! Each output has its own `lost` flag (`player.rs`), so that one that is closing cannot say the
//! output that took its place is lost.
//!
//! The player's keys (MIDI in, `midi_in.rs`) go out through [`Audio::live`], except those of the
//! very piano the piece goes to: it sounds its own keys already. They are still counted as held,
//! so that the piece does not cut them.
//!
//! The player's sustain pedal goes out on the piece's channel (the first: which channels a piano
//! answers on is not known), so while he holds it the piece's notes ring on too, as they would on
//! the piano itself. A note-off does not end them, nor All Notes Off: on a pause, a seek or the
//! end of the piece, when the pedal holds notes of the piece, it is let up on the device
//! (`Link::release_piece`). It goes down again, if the player still holds it, once the piece plays
//! on, or as soon as he strikes a key. The seam of the A–B loop leaves it: the piece plays on.
//!
//! Known limits: what the player himself holds by the pedal alone, his keys let go, ends with the
//! piece's notes (they share the channel), and so does a key he lets go in a pause before the
//! pedal is down again; the pedal of the very piano the piece goes to is
//! its own: Gamme never sends it, and does not let it up; and another keyboard's pedal moved
//! while the piano's own is down may be sent only once the piano's own goes up.
//!
//! The MIDI library (`midir`, on ALSA) is behind [`Ports`] and [`Wire`], so that the tests open
//! no real port. [`Ports`] connects the input ports too, for MIDI in.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::clock::Clock;
use crate::piano::{self, Hands, Renderer, Sink};
use crate::player::Audio;
use crate::timeline::Timeline;

/// The name Gamme gives its MIDI clients.
pub const CLIENT: &str = "Gamme";
/// The MIDI channel the piece is on (the first).
const CHANNEL: u8 = 0;
/// The renderer runs at this rate: one frame is one millisecond.
const FRAME_RATE: u32 = 1_000;
const FRAME: Duration = Duration::from_millis(1);
/// How often the thread looks at the clock while it plays, and while it does not (a pause is
/// let go of, and a play heard, within this).
const PLAYING_TICK: Duration = Duration::from_millis(1);
const IDLE_TICK: Duration = Duration::from_millis(50);
/// The longest time the thread catches up on after a stall (a suspended laptop, a busy machine):
/// what is past it is dropped, not played all at once.
const MAX_CATCH_UP: usize = 50;
/// How long the player's pedal stays up at least, once let up, when the piece plays on (a seek),
/// or the player does, at once: a piano that catches a note still dying as the pedal goes down again needs a moment to
/// damp it.
const PEDAL_UP: Duration = Duration::from_millis(50);
/// The sustain pedal is down from this value on.
pub const PEDAL_DOWN: u8 = 64;
/// How often the ports are listed, the output's by its thread and the inputs by MIDI in's: less
/// than it takes to unplug a piano and plug it back, which nothing tells but a look in between.
pub const WATCH_EVERY: Duration = Duration::from_millis(200);

/// A MIDI port, as the system lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// What connects to it, for as long as the port is there.
    pub id: String,
    pub name: String,
}

/// A port's name as the settings keep it: ALSA ends the names with the "client:port" numbers
/// ("Digital Piano MIDI 1 20:0"), which are not the same at the next start. Two identical
/// devices have the same one: [`keys`] tells them apart.
pub fn key(name: &str) -> String {
    let numbers = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    match name.rsplit_once(' ') {
        Some((head, tail))
            if tail
                .split_once(':')
                .is_some_and(|(client, port)| numbers(client) && numbers(port)) =>
        {
            head.to_owned()
        }
        _ => name.to_owned(),
    }
}

/// A port's "client:port" numbers, to put the ports in ALSA's order; a port whose id is not of
/// that form comes last (the sort is stable: the list's own order keeps it).
fn address(id: &str) -> (u32, u32) {
    let (client, port) = id.split_once(':').unwrap_or((id, ""));
    (
        client.parse().unwrap_or(u32::MAX),
        port.parse().unwrap_or(u32::MAX),
    )
}

/// What each of `ports` is kept as in the settings, in the same order: its name past the
/// numbers ([`key`]), and, when several ports have the same one (two identical keyboards), the
/// first by ALSA's client and port numbers keeps it as it is and the next ones are "Name (2)",
/// "Name (3)"... A plain name saved before there were suffixes therefore still selects the first.
///
/// What this holds steady: the same devices plugged in the same order get the same keys at each
/// start, however ALSA's numbers move, since the ordinal follows their order and not the numbers
/// themselves. What it cannot: ALSA gives a device nothing of its own to tell it by, so when the
/// first of two identical devices is unplugged, the second is the first of those listed and takes
/// its key.
pub fn keys(ports: &[PortInfo]) -> Vec<String> {
    let plain: Vec<String> = ports.iter().map(|port| key(&port.name)).collect();
    let mut order: Vec<usize> = (0..ports.len()).collect();
    order.sort_by_key(|&at| address(&ports[at].id));
    // A suffixed key never takes the place of a port's own name (a device that is called
    // "Piano (2)" already).
    let mut taken: HashSet<String> = plain.iter().cloned().collect();
    let mut last: HashMap<&str, u32> = HashMap::new();
    let mut keys = plain.clone();
    for at in order {
        let name = plain[at].as_str();
        match last.get_mut(name) {
            None => {
                last.insert(name, 1);
            }
            Some(ordinal) => loop {
                *ordinal += 1;
                let suffixed = format!("{name} ({ordinal})");
                if taken.insert(suffixed.clone()) {
                    keys[at] = suffixed;
                    break;
                }
            },
        }
    }
    keys
}

/// The port a saved key stands for (see [`keys`]); a name with ALSA's numbers still on it, as an
/// older version kept it, stands for the first of that name.
pub fn find<'a>(ports: &'a [PortInfo], saved: &str) -> Option<&'a PortInfo> {
    let saved = key(saved);
    let at = keys(ports).iter().position(|key| *key == saved)?;
    Some(&ports[at])
}

/// The client of a port, from its id ("20:0"): the device it belongs to.
fn client(id: &str) -> &str {
    id.split_once(':').map_or(id, |(client, _)| client)
}

/// An open connection to a MIDI output.
pub trait Wire: Send {
    fn send(&mut self, message: &[u8]) -> Result<(), String>;
}

/// What an input port sends, as it comes, on the MIDI library's own thread.
pub type OnMessage = Box<dyn FnMut(&[u8]) + Send>;

/// The MIDI ports of the machine.
pub trait Ports: Send + Sync {
    fn outputs(&self) -> Vec<PortInfo>;
    /// The input ports; none when the system's MIDI cannot be asked: not knowing is never taken
    /// for there being none.
    fn input_list(&self) -> Option<Vec<PortInfo>>;
    fn inputs(&self) -> Vec<PortInfo> {
        self.input_list().unwrap_or_default()
    }
    fn connect_output(&self, port: &PortInfo) -> Result<Box<dyn Wire>, String>;
    /// Listens to an input port: `on_message` is given each message until the connection that
    /// comes back is dropped, which waits for the library's thread to be done with it.
    fn connect_input(
        &self,
        port: &PortInfo,
        on_message: OnMessage,
    ) -> Result<Box<dyn Send>, String>;
    /// Whether `port` is still listed; none when that cannot be told (the system's MIDI cannot be
    /// asked): not knowing is never taken for the port being gone.
    fn present(&self, port: &PortInfo) -> Option<bool>;
}

/// The real ports, through ALSA. Listing is done through one client of each kind, kept: opening
/// one is a sequencer client other MIDI software sees come and go. A connection to an input
/// takes a client of its own (`midir` wants it so), which ends with it and is never used again:
/// what came as it closed waits in the client, and the next port would be taken for the one that
/// sent it, holding a key or a pedal nobody lets go of.
#[derive(Default)]
pub struct Alsa {
    output: Mutex<Option<midir::MidiOutput>>,
    input: Mutex<Option<midir::MidiInput>>,
}

/// A connection to an input port; dropped, it is closed, and its client with it.
struct AlsaInput(Option<midir::MidiInputConnection<()>>);

impl Drop for AlsaInput {
    fn drop(&mut self) {
        if let Some(connection) = self.0.take() {
            connection.close();
        }
    }
}

impl Alsa {
    /// Runs `list` on the kept output client, made the first time; none when there is no
    /// sequencer (a machine with no ALSA MIDI).
    fn on_output<T>(&self, list: impl FnOnce(&midir::MidiOutput) -> T) -> Option<T> {
        let mut client = self.output.lock().ok()?;
        if client.is_none() {
            *client = midir::MidiOutput::new(CLIENT).ok();
        }
        client.as_ref().map(list)
    }
}

fn output_ports(client: &midir::MidiOutput) -> Vec<PortInfo> {
    client
        .ports()
        .iter()
        .filter_map(|port| {
            Some(PortInfo {
                id: port.id(),
                name: client.port_name(port).ok()?,
            })
        })
        .collect()
}

impl Ports for Alsa {
    fn outputs(&self) -> Vec<PortInfo> {
        self.on_output(output_ports).unwrap_or_default()
    }

    fn input_list(&self) -> Option<Vec<PortInfo>> {
        let mut client = self.input.lock().ok()?;
        if client.is_none() {
            *client = midir::MidiInput::new(CLIENT).ok();
        }
        let client = client.as_ref()?;
        // A port whose name cannot be read went between the two calls: it alone is left out
        // (the `?` is the closure's), the list is still read.
        Some(
            client
                .ports()
                .iter()
                .filter_map(|port| {
                    Some(PortInfo {
                        id: port.id(),
                        name: client.port_name(port).ok()?,
                    })
                })
                .collect(),
        )
    }

    fn connect_input(
        &self,
        port: &PortInfo,
        mut on_message: OnMessage,
    ) -> Result<Box<dyn Send>, String> {
        let mut input =
            midir::MidiInput::new(CLIENT).map_err(|e| format!("cannot start MIDI in: {e}"))?;
        // Only what a key does: no clock, no active sensing, no SysEx to wake for.
        input.ignore(midir::Ignore::All);
        let found = input
            .find_port_by_id(&port.id)
            .ok_or_else(|| format!("the MIDI input “{}” is not there any more", port.name))?;
        match input.connect(
            &found,
            "Gamme in",
            move |_, message, _| on_message(message),
            (),
        ) {
            Ok(connection) => Ok(Box::new(AlsaInput(Some(connection)))),
            Err(error) => {
                // Its client goes with the error, and the queue `midir` made on it: ALSA has few
                // for the whole machine.
                Err(format!("cannot connect to “{}”: {error}", port.name))
            }
        }
    }

    fn present(&self, port: &PortInfo) -> Option<bool> {
        self.on_output(|client| output_ports(client).contains(port))
    }

    fn connect_output(&self, port: &PortInfo) -> Result<Box<dyn Wire>, String> {
        let output =
            midir::MidiOutput::new(CLIENT).map_err(|e| format!("cannot start MIDI out: {e}"))?;
        let found = output
            .find_port_by_id(&port.id)
            .ok_or_else(|| format!("the MIDI output “{}” is not there any more", port.name))?;
        let connection = output
            .connect(&found, "Gamme out")
            .map_err(|e| format!("cannot connect to “{}”: {e}", port.name))?;
        Ok(Box::new(connection))
    }
}

impl Wire for midir::MidiOutputConnection {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        midir::MidiOutputConnection::send(self, message).map_err(|e| e.to_string())
    }
}

/// An open port and the keys that sound on it. Whoever sends (the clock's thread, the player's
/// own keys) goes through it, so that nothing is left sounding.
struct Link {
    state: Mutex<State>,
    lost: Arc<AtomicBool>,
    /// The device the port belongs to (`client`).
    device: String,
    /// The instant it is, once a test moves the time itself.
    #[cfg(test)]
    at: Mutex<Option<Instant>>,
}

struct State {
    wire: Box<dyn Wire>,
    /// The keys the piece sounds, and the keys the player holds (see [`Live`]).
    piece: [bool; 128],
    live: [bool; 128],
    /// The piece's keys whose note-off was held back for a key the player holds: it goes with
    /// his, even when his note-on was not sent (his piano's own key).
    owed: [bool; 128],
    /// The player's sustain pedal as he holds it, of what is sent (see [`Live::pedal`]).
    pedal: u8,
    /// Since when that pedal is up on the device though the player holds it.
    pedal_up: Option<Instant>,
    /// Whether the player did what brings that pedal down again (a key, a move of the pedal),
    /// even in a pause.
    pedal_wanted: bool,
    /// Whether the pedal may hold notes of the piece whose key was let go.
    sustained: bool,
    /// Whether the device still has a pedal sent before that no other keyboard holds now: it is
    /// let up with the device's own (see [`Link::own_pedal`]).
    pedal_up_owed: bool,
    /// Nothing is sent once the link is closed: a key that comes late stays silent.
    closed: bool,
}

impl State {
    /// Whether the device has the player's pedal down.
    fn sustains(&self) -> bool {
        self.pedal > 0 && self.pedal_up.is_none()
    }
}

impl Link {
    fn new(wire: Box<dyn Wire>, lost: Arc<AtomicBool>, port: &PortInfo) -> Self {
        Self {
            state: Mutex::new(State {
                wire,
                piece: [false; 128],
                live: [false; 128],
                owed: [false; 128],
                pedal: 0,
                pedal_up: None,
                pedal_wanted: false,
                sustained: false,
                pedal_up_owed: false,
                closed: false,
            }),
            lost,
            device: client(&port.id).to_owned(),
            #[cfg(test)]
            at: Mutex::new(None),
        }
    }

    #[cfg(not(test))]
    fn now(&self) -> Instant {
        Instant::now()
    }

    #[cfg(test)]
    fn now(&self) -> Instant {
        self.at.lock().unwrap().unwrap_or_else(Instant::now)
    }

    /// A port that is gone is not written to again.
    fn is_lost(&self) -> bool {
        self.lost.load(Relaxed)
    }

    fn note_on(&self, key: u8, velocity: u8) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        state.piece[usize::from(key & 127)] = true;
        self.send(
            &mut state,
            &[0x90 | CHANNEL, key & 127, velocity.clamp(1, 127)],
        );
    }

    fn note_off(&self, key: u8) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        let at = usize::from(key & 127);
        state.piece[at] = false;
        state.sustained |= state.sustains();
        // The player holds that key too: it is his to let go.
        if state.live[at] {
            state.owed[at] = true;
        } else {
            self.send(&mut state, &[0x80 | CHANNEL, key & 127, 0]);
        }
    }

    /// A key the player strikes; `echo`: sent, which a piano's own key is not (it sounds it).
    fn live_on(&self, key: u8, velocity: u8, echo: bool) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        state.live[usize::from(key & 127)] = true;
        // His notes have his pedal, in a pause too: now, or as soon as the piece's are damped.
        state.pedal_wanted = state.pedal_up.is_some();
        self.pedal_down_when_due(&mut state, self.now());
        if echo {
            self.send(
                &mut state,
                &[0x90 | CHANNEL, key & 127, velocity.clamp(1, 127)],
            );
        }
    }

    fn live_off(&self, key: u8, echo: bool) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        let at = usize::from(key & 127);
        state.live[at] = false;
        let owed = std::mem::take(&mut state.owed[at]);
        // The piece's note on that key ends only now.
        state.sustained |= owed && state.sustains();
        if !state.piece[at] && (echo || owed) {
            self.send(&mut state, &[0x80 | CHANNEL, key & 127, 0]);
        }
    }

    /// The player's sustain pedal; the close lets it up.
    fn live_pedal(&self, value: u8) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        state.pedal = value & 127;
        state.pedal_up_owed = false;
        if state.pedal > 0 && state.pedal_up.is_some() {
            state.pedal_wanted = true;
            self.pedal_down_when_due(&mut state, self.now());
            return;
        }
        if state.pedal == 0 {
            state.pedal_up = None;
            state.sustained = false;
        }
        self.send(&mut state, &[0xB0 | CHANNEL, 64, value & 127]);
    }

    /// The device's own pedal is at `value`, and no other keyboard's counts: what was sent of
    /// another's is not sent again, and is let up on the device once its own is up. Before that, a
    /// device that follows the last it is told would lose the pedal the player holds on it.
    fn own_pedal(&self, value: u8) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        state.pedal_up_owed |= state.sustains();
        state.pedal = 0;
        state.pedal_up = None;
        state.sustained = false;
        if value < PEDAL_DOWN && std::mem::take(&mut state.pedal_up_owed) {
            self.send(&mut state, &[0xB0 | CHANNEL, 64, 0]);
        }
    }

    /// Each look of the clock's thread: the pedal let up by [`Link::release_piece`] goes down
    /// again when it is due and the piece plays, or the player wants it.
    fn look_at_pedal(&self, now: Instant, playing: bool) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        if playing || state.pedal_wanted {
            self.pedal_down_when_due(&mut state, now);
        }
    }

    /// The device has the pedal as the player holds it again, if it was let up for [`PEDAL_UP`].
    fn pedal_down_when_due(&self, state: &mut State, now: Instant) {
        if state
            .pedal_up
            .is_some_and(|since| now.saturating_duration_since(since) >= PEDAL_UP)
        {
            state.pedal_up = None;
            state.pedal_wanted = false;
            let value = state.pedal;
            self.send(state, &[0xB0 | CHANNEL, 64, value]);
        }
    }

    fn send(&self, state: &mut State, message: &[u8]) {
        if state.closed || self.is_lost() {
            return;
        }
        if let Err(error) = state.wire.send(message) {
            eprintln!("gamme: MIDI out: {error}");
            self.lost.store(true, Relaxed);
        }
    }

    /// The piece's keys let go (a pause, a seek, its end): a note-off for each, then All Notes Off
    /// for what a device kept of its own, unless the player holds a key, which it would cut.
    /// Neither ends a note the player's pedal holds: it is let up too when it may hold one, except
    /// at the loop's seam (`seam`), where the piece plays on.
    fn release_piece(&self, seam: bool) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        let sounds = state.piece.contains(&true);
        state.sustained |= state.sustains() && sounds;
        if sounds && state.pedal_up.is_some() {
            // Two seeks in a row: these notes need their moment too.
            state.pedal_up = Some(self.now());
        }
        for key in 0..128u8 {
            let at = usize::from(key);
            if !std::mem::take(&mut state.piece[at]) {
                continue;
            }
            if state.live[at] {
                state.owed[at] = true;
            } else {
                self.send(&mut state, &[0x80 | CHANNEL, key, 0]);
            }
        }
        if !seam && std::mem::take(&mut state.sustained) {
            state.pedal_up = Some(self.now());
            state.pedal_wanted = false;
            self.send(&mut state, &[0xB0 | CHANNEL, 64, 0]);
        }
        if !state.live.iter().any(|held| *held) {
            self.send(&mut state, &[0xB0 | CHANNEL, 123, 0]);
        }
    }

    /// The output closes: every key, the sustain pedal, All Sound Off and All Notes Off (a note
    /// held by the pedal is not ended by All Notes Off), and nothing after.
    fn close(&self) {
        let mut state = self.state.lock().expect("the MIDI port's lock");
        for key in 0..128u8 {
            let at = usize::from(key);
            state.owed[at] = false;
            if std::mem::take(&mut state.piece[at]) | std::mem::take(&mut state.live[at]) {
                self.send(&mut state, &[0x80 | CHANNEL, key, 0]);
            }
        }
        for (controller, value) in [(64, 0), (120, 0), (123, 0)] {
            self.send(&mut state, &[0xB0 | CHANNEL, controller, value]);
        }
        state.closed = true;
    }
}

/// The renderer's sink: it renders no sound, it sends the notes.
struct MidiSink(Arc<Link>);

impl Sink for MidiSink {
    fn note_on(&mut self, key: u8, velocity: u8) {
        self.0.note_on(key, velocity);
    }

    fn note_off(&mut self, key: u8) {
        self.0.note_off(key);
    }

    fn release_all(&mut self) {
        self.0.release_piece(false);
    }

    fn release_at_seam(&mut self) {
        self.0.release_piece(true);
    }

    // The player's keys go out through `Live`, at once, not at the pace of this thread.
    fn live_on(&mut self, _: u8, _: u8) {}
    fn live_off(&mut self, _: u8) {}
    fn live_pedal(&mut self, _: u8) {}

    fn render(&mut self, _: &mut [f32], _: &mut [f32]) {}
}

/// The player's own keys, sent to the open MIDI output, so that the piano with its speakers
/// answers the keyboard too. It is valid for every output the [`MidiOut`] opens, one after the
/// other; with none open, nothing is sent.
#[derive(Clone, Default)]
pub struct Live(Arc<Mutex<LiveState>>);

#[derive(Default)]
struct LiveState {
    link: Option<Arc<Link>>,
    /// The player's pedal as he left it last, and the device it came from: an output that
    /// opens later starts with it.
    pedal: u8,
    pedal_from: String,
}

impl Live {
    fn set(&self, link: Option<Arc<Link>>) {
        let mut state = self.0.lock().expect("the live keys' lock");
        if let Some(link) = &link
            && state.pedal > 0
            && link.device != state.pedal_from
        {
            link.live_pedal(state.pedal);
        }
        state.link = link;
    }

    fn link(&self) -> Option<Arc<Link>> {
        self.0.lock().expect("the live keys' lock").link.clone()
    }

    #[cfg(test)]
    pub fn note_on(&self, key: u8, velocity: u8) {
        if let Some(link) = self.link() {
            link.live_on(key, velocity, true);
        }
    }

    #[cfg(test)]
    pub fn note_off(&self, key: u8) {
        if let Some(link) = self.link() {
            link.live_off(key, true);
        }
    }

    /// A key the player struck (`velocity` above 0) or let go on the input port `from`: sent,
    /// unless the port is of the output's own device, and counted as held either way.
    fn key(&self, key: u8, velocity: u8, from: &str) {
        let Some(link) = self.link() else {
            return;
        };
        let echo = link.device != client(from);
        if velocity > 0 {
            link.live_on(key, velocity, echo);
        } else {
            link.live_off(key, echo);
        }
    }

    /// The player's pedal moved, held on the input port `from`: sent, unless the port is of the
    /// output's own device (its pedal is its own already); then a pedal sent before, from another
    /// keyboard, is let up with it.
    fn pedal(&self, value: u8, from: &str) {
        let link = {
            let mut state = self.0.lock().expect("the live keys' lock");
            state.pedal = value;
            client(from).clone_into(&mut state.pedal_from);
            state.link.clone()
        };
        let Some(link) = link else {
            return;
        };
        if link.device == client(from) {
            link.own_pedal(value);
        } else {
            link.live_pedal(value);
        }
    }
}

/// How many frames of the virtual 1 kHz rate a tick is owed, without losing the time under one:
/// a tick that comes late gets what it missed, one that comes early gets none.
#[derive(Default)]
struct Pacer {
    owed_us: u64,
}

impl Pacer {
    fn frames(&mut self, elapsed: Duration, playing: bool) -> usize {
        if !playing {
            // The next play starts from now.
            self.owed_us = 0;
            return 0;
        }
        self.owed_us += elapsed.as_micros().min(u128::from(u64::MAX / 2)) as u64;
        let frame = FRAME.as_micros() as u64;
        let frames = (self.owed_us / frame) as usize;
        // What is past a stall is dropped, the time under a frame kept.
        self.owed_us %= frame;
        frames.min(MAX_CATCH_UP)
    }
}

/// The open output: the thread that paces the clock and sends the notes, and the one that looks
/// for the port in the list. Dropping it closes the port: the live keys are cut off first, then
/// the threads end, the pacing one letting every key go.
pub struct Output {
    stop: Option<Sender<()>>,
    watch_stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    watch: Option<JoinHandle<()>>,
    live: Live,
}

impl Drop for Output {
    fn drop(&mut self) {
        // First: a key of the player's that comes now goes nowhere, and cannot sound after the
        // silence and stay on.
        self.live.set(None);
        self.stop.take();
        self.watch_stop.take();
        for thread in [self.thread.take(), self.watch.take()]
            .into_iter()
            .flatten()
        {
            let _ = thread.join();
        }
    }
}

/// Looks for the port in the list, on a thread of its own (the pacing one is not made to wait for
/// the system), until it is gone or the output closes. `wait` waits for the time it is given, and
/// says whether the output is still open then.
fn watch(
    ports: &dyn Ports,
    port: &PortInfo,
    lost: &AtomicBool,
    mut wait: impl FnMut(Duration) -> bool,
) {
    while wait(WATCH_EVERY) {
        if lost.load(Relaxed) {
            return;
        }
        // Unknown is not gone.
        if ports.present(port) == Some(false) {
            eprintln!("gamme: MIDI out: “{}” is gone", port.name);
            lost.store(true, Relaxed);
            return;
        }
    }
}

/// What paces the clock and sends the notes, one look after the other: its thread's ([`drive`]),
/// or a test's, which moves the time itself.
struct Driver {
    renderer: Renderer<MidiSink>,
    link: Arc<Link>,
    clock: Clock,
    // The sink renders nothing: these are only what the renderer is handed.
    left: [f32; MAX_CATCH_UP],
    right: [f32; MAX_CATCH_UP],
    pacer: Pacer,
    last: Instant,
    was_playing: bool,
}

impl Driver {
    fn new(renderer: Renderer<MidiSink>, link: Arc<Link>, clock: Clock) -> Self {
        Self {
            renderer,
            link,
            clock,
            left: [0.; MAX_CATCH_UP],
            right: [0.; MAX_CATCH_UP],
            pacer: Pacer::default(),
            last: Instant::now(),
            was_playing: false,
        }
    }

    /// How long to wait before the next look.
    fn tick(&self) -> Duration {
        if self.clock.playing() {
            PLAYING_TICK
        } else {
            IDLE_TICK
        }
    }

    /// One look, at `now`; false once the port is gone, which ends it.
    fn look(&mut self, now: Instant) -> bool {
        // A port that is gone renders no more, and claims the clock no more: the output that
        // takes over is the one that drives it.
        if self.link.is_lost() {
            return false;
        }
        let playing = self.clock.playing();
        self.link.look_at_pedal(now, playing);
        // A play starts from now, not from the last look, which was a pause ago.
        let elapsed = if self.was_playing {
            now - self.last
        } else {
            Duration::ZERO
        };
        let frames = self.pacer.frames(elapsed, playing);
        self.last = now;
        self.was_playing = playing;
        if playing {
            if frames > 0 {
                self.renderer
                    .render(&mut self.left[..frames], &mut self.right[..frames]);
            }
        } else {
            // Not playing renders nothing, and tells the renderer to let go of what sounds.
            self.renderer
                .render(&mut self.left[..1], &mut self.right[..1]);
        }
        true
    }
}

fn drive(mut driver: Driver, stopped: mpsc::Receiver<()>) {
    // Sent to, or dropped: either way it is over.
    while stopped.recv_timeout(driver.tick()) == Err(RecvTimeoutError::Timeout) {
        if !driver.look(Instant::now()) {
            break;
        }
    }
    driver.link.close();
}

/// MIDI out as the player's sound: the piece on the port the player chose.
pub struct MidiOut {
    ports: Arc<dyn Ports>,
    /// As the settings keep it.
    port: String,
    /// What plays when the port is not there, or goes.
    fallback: Arc<dyn Audio>,
    live: Live,
}

impl MidiOut {
    pub fn new(ports: Arc<dyn Ports>, port: String, fallback: Arc<dyn Audio>) -> Self {
        Self {
            ports,
            port,
            fallback,
            live: Live::default(),
        }
    }

    /// What `Audio::live` sends through, for the tests to hold apart from the output.
    #[cfg(test)]
    pub fn live(&self) -> Live {
        self.live.clone()
    }

    /// Connects to the port chosen: what drives it, which nothing does yet, and the port.
    fn connect(
        &self,
        timeline: &Timeline,
        clock: &Clock,
        hands: &Hands,
        lost: &Arc<AtomicBool>,
    ) -> Result<(Driver, PortInfo), String> {
        let all = self.ports.outputs();
        let port = find(&all, &self.port)
            .ok_or_else(|| "it is not connected".to_owned())?
            .clone();
        let wire = self.ports.connect_output(&port)?;
        let link = Arc::new(Link::new(wire, lost.clone(), &port));
        let renderer = Renderer::new(
            MidiSink(link.clone()),
            piano::events(timeline),
            clock.clone(),
            hands.clone(),
            FRAME_RATE,
        );
        Ok((Driver::new(renderer, link, clock.clone()), port))
    }
}

impl Audio for MidiOut {
    fn open(
        &self,
        _soundfont: &Path,
        timeline: &Timeline,
        clock: &Clock,
        hands: &Hands,
        lost: &Arc<AtomicBool>,
    ) -> Result<Box<dyn Any>, String> {
        let (driver, port) = self.connect(timeline, clock, hands, lost)?;
        let link = driver.link.clone();
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("gamme-midi".into())
            .spawn(move || drive(driver, stopped))
            .map_err(|e| format!("cannot start the MIDI thread: {e}"))?;
        let (watch_stop, watch_stopped) = mpsc::channel();
        let (ports, flag) = (self.ports.clone(), lost.clone());
        let watcher = std::thread::Builder::new()
            .name("gamme-midi-watch".into())
            .spawn(move || {
                watch(&*ports, &port, &flag, |time| {
                    watch_stopped.recv_timeout(time) == Err(RecvTimeoutError::Timeout)
                });
            });
        let watcher = match watcher {
            Ok(watcher) => watcher,
            Err(error) => {
                // The output is closed again, its port with it.
                drop(stop);
                let _ = thread.join();
                return Err(format!("cannot start the MIDI thread: {error}"));
            }
        };
        self.live.set(Some(link));
        Ok(Box::new(Output {
            stop: Some(stop),
            watch_stop: Some(watch_stop),
            thread: Some(thread),
            watch: Some(watcher),
            live: self.live.clone(),
        }))
    }

    fn needs_soundfont(&self) -> bool {
        false
    }

    fn label(&self) -> Option<String> {
        Some(format!("MIDI output “{}”", key(&self.port)))
    }

    fn fallback(&self) -> Option<Arc<dyn Audio>> {
        Some(self.fallback.clone())
    }

    fn live(&self, key: u8, velocity: u8, from: &str) {
        // A digital piano that is both the keyboard and the output sounds its keys itself: sent
        // back, each would sound twice. They are held all the same (`Live::key`).
        self.live.key(key, velocity, from);
    }

    fn live_pedal(&self, value: u8, from: &str) {
        self.live.pedal(value, from);
    }
}

/// Ports that are not real, for the tests of this module and of the ones that use it.
#[cfg(test)]
pub mod testing {
    use std::sync::atomic::AtomicU32;

    use super::*;

    /// An input connected to, as `connect_input` left it.
    struct Listening {
        port: PortInfo,
        on_message: OnMessage,
        /// Cleared when the connection is dropped.
        open: Arc<AtomicBool>,
    }

    /// What `connect_input` hands back: dropped, the input is not listened to any more.
    struct FakeConnection(Arc<AtomicBool>);

    impl Drop for FakeConnection {
        fn drop(&mut self) {
            self.0.store(false, Relaxed);
        }
    }

    /// A machine with these ports (names as ALSA says them), whose wires record what is sent.
    /// Its inputs are numbered from 40 ("40:0"), its outputs from 20.
    pub struct FakePorts {
        outputs: Mutex<Vec<String>>,
        inputs: Mutex<Vec<PortInfo>>,
        listening: Mutex<Vec<Listening>>,
        input_connections: Mutex<u32>,
        /// Whether connecting to an input fails.
        refuse_inputs: AtomicBool,
        /// The one input connecting to which fails, by its name.
        refused_input: Mutex<Option<String>>,
        /// Whether connecting to an input panics, as `midir` does when ALSA has no queue left.
        panic_inputs: AtomicBool,
        looks: AtomicU32,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
        /// Whether the wires refuse what they are sent, as a port that went does.
        broken: Arc<AtomicBool>,
        connections: Mutex<u32>,
        /// The id of each output connected to, in order.
        connected: Mutex<Vec<String>>,
        /// Whether the system cannot be asked which ports are there.
        unknown: AtomicBool,
    }

    impl FakePorts {
        pub fn new(outputs: &[&str], inputs: &[&str]) -> Self {
            let inputs = inputs
                .iter()
                .enumerate()
                .map(|(at, name)| PortInfo {
                    id: format!("{}:0", 40 + at),
                    name: (*name).to_owned(),
                })
                .collect();
            Self {
                outputs: Mutex::new(outputs.iter().map(|name| (*name).to_owned()).collect()),
                inputs: Mutex::new(inputs),
                listening: Mutex::new(Vec::new()),
                input_connections: Mutex::new(0),
                refuse_inputs: AtomicBool::new(false),
                refused_input: Mutex::new(None),
                panic_inputs: AtomicBool::new(false),
                looks: AtomicU32::new(0),
                sent: Arc::default(),
                broken: Arc::default(),
                connections: Mutex::new(0),
                connected: Mutex::new(Vec::new()),
                unknown: AtomicBool::new(false),
            }
        }

        /// The list of ports cannot be read from now on, or again.
        pub fn cannot_look(&self) {
            self.unknown.store(true, Relaxed);
        }

        pub fn can_look(&self) {
            self.unknown.store(false, Relaxed);
        }

        /// An input port appears, with this id ("client:port").
        pub fn plug_input(&self, name: &str, id: &str) {
            self.inputs.lock().unwrap().push(PortInfo {
                id: id.to_owned(),
                name: name.to_owned(),
            });
        }

        /// The input port named so is unplugged: not listed any more, and silent.
        pub fn unplug_input(&self, name: &str) {
            self.inputs.lock().unwrap().retain(|port| port.name != name);
        }

        /// The input port named so is unplugged and plugged back at the same address between two
        /// looks: it is listed as before, but what was connected to it hears nothing any more.
        pub fn replug_input_unseen(&self, name: &str) {
            for input in self.listening.lock().unwrap().iter() {
                if input.port.name == name {
                    input.open.store(false, Relaxed);
                }
            }
        }

        /// Connecting to an input fails from now on, or works again.
        pub fn refuse_inputs(&self, refuse: bool) {
            self.refuse_inputs.store(refuse, Relaxed);
        }

        /// Connecting to the input named so fails from now on, the others' work; none: it works
        /// again.
        pub fn refuse_input(&self, name: Option<&str>) {
            *self.refused_input.lock().unwrap() = name.map(str::to_owned);
        }

        /// Connecting to an input panics from now on, or works again.
        pub fn panic_inputs(&self, panic: bool) {
            self.panic_inputs.store(panic, Relaxed);
        }

        /// How many times the inputs were listed.
        pub fn looks(&self) -> u32 {
            self.looks.load(Relaxed)
        }

        pub fn input_connections(&self) -> u32 {
            *self.input_connections.lock().unwrap()
        }

        /// The names of the inputs listened to now.
        pub fn listened(&self) -> Vec<String> {
            let mut listening = self.listening.lock().unwrap();
            listening.retain(|input| input.open.load(Relaxed));
            listening
                .iter()
                .map(|input| input.port.name.clone())
                .collect()
        }

        /// The ids of the inputs listened to now.
        pub fn listened_ids(&self) -> Vec<String> {
            let mut listening = self.listening.lock().unwrap();
            listening.retain(|input| input.open.load(Relaxed));
            listening
                .iter()
                .map(|input| input.port.id.clone())
                .collect()
        }

        /// The input port named so sends `message`, if it is listened to; whether it was.
        pub fn send_from(&self, name: &str, message: &[u8]) -> bool {
            let mut listening = self.listening.lock().unwrap();
            listening.retain(|input| input.open.load(Relaxed));
            let Some(input) = listening.iter_mut().find(|input| input.port.name == name) else {
                return false;
            };
            (input.on_message)(message);
            true
        }

        /// As [`FakePorts::send_from`], for the input port with this id: identical devices share
        /// a name.
        pub fn send_from_id(&self, id: &str, message: &[u8]) -> bool {
            let mut listening = self.listening.lock().unwrap();
            listening.retain(|input| input.open.load(Relaxed));
            let Some(input) = listening.iter_mut().find(|input| input.port.id == id) else {
                return false;
            };
            (input.on_message)(message);
            true
        }

        /// The id of each output connected to so far, in order.
        pub fn connected(&self) -> Vec<String> {
            self.connected.lock().unwrap().clone()
        }

        /// What was sent to the wires so far.
        pub fn sent(&self) -> Vec<Vec<u8>> {
            self.sent.lock().unwrap().clone()
        }

        pub fn connections(&self) -> u32 {
            *self.connections.lock().unwrap()
        }

        /// The port is unplugged: it is not listed any more.
        pub fn unplug(&self) {
            self.outputs.lock().unwrap().clear();
        }

        /// An output port appears, after those there already.
        pub fn plug_output(&self, name: &str) {
            self.outputs.lock().unwrap().push(name.to_owned());
        }

        /// The wires fail from now on.
        pub fn break_wires(&self) {
            self.broken.store(true, Relaxed);
        }
    }

    struct FakeWire {
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
        broken: Arc<AtomicBool>,
    }

    impl Wire for FakeWire {
        fn send(&mut self, message: &[u8]) -> Result<(), String> {
            if self.broken.load(Relaxed) {
                return Err("the port is gone".into());
            }
            self.sent.lock().unwrap().push(message.to_vec());
            Ok(())
        }
    }

    fn infos(names: &[String]) -> Vec<PortInfo> {
        names
            .iter()
            .enumerate()
            .map(|(at, name)| PortInfo {
                id: format!("{}:0", 20 + at),
                name: name.clone(),
            })
            .collect()
    }

    impl Ports for FakePorts {
        fn outputs(&self) -> Vec<PortInfo> {
            infos(&self.outputs.lock().unwrap())
        }

        fn input_list(&self) -> Option<Vec<PortInfo>> {
            self.looks.fetch_add(1, Relaxed);
            if self.unknown.load(Relaxed) {
                return None;
            }
            Some(self.inputs.lock().unwrap().clone())
        }

        fn connect_input(
            &self,
            port: &PortInfo,
            on_message: OnMessage,
        ) -> Result<Box<dyn Send>, String> {
            *self.input_connections.lock().unwrap() += 1;
            assert!(!self.panic_inputs.load(Relaxed), "no queue left");
            let refused = self.refused_input.lock().unwrap().as_ref() == Some(&port.name);
            if refused || self.refuse_inputs.load(Relaxed) {
                return Err(format!("cannot connect to “{}”", port.name));
            }
            let open = Arc::new(AtomicBool::new(true));
            self.listening.lock().unwrap().push(Listening {
                port: port.clone(),
                on_message,
                open: open.clone(),
            });
            Ok(Box::new(FakeConnection(open)))
        }

        fn present(&self, port: &PortInfo) -> Option<bool> {
            if self.unknown.load(Relaxed) {
                return None;
            }
            Some(self.outputs().contains(port))
        }

        fn connect_output(&self, port: &PortInfo) -> Result<Box<dyn Wire>, String> {
            *self.connections.lock().unwrap() += 1;
            self.connected.lock().unwrap().push(port.id.clone());
            Ok(Box::new(FakeWire {
                sent: self.sent.clone(),
                broken: self.broken.clone(),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakePorts;
    use super::*;
    use crate::clock::Speed;
    use crate::midi_in::{Attached, Keys, MidiIn, Pedal, Played};
    use crate::player::{Builtin, Player};
    use crate::soundfont::{Curl, SMALL_PIANO};
    use crate::timeline::{Hand, Note, PartHand};

    const NOTE_ON: u8 = 0x90;
    const NOTE_OFF: u8 = 0x80;
    const ALL_NOTES_OFF: [u8; 3] = [0xB0, 123, 0];

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// One note, middle C, from the start to 5 s; a piece of 20 s.
    fn timeline() -> Timeline {
        let note = |key, on_ms, off_ms, hand| Note {
            key,
            velocity: 90,
            on_ms,
            off_ms,
            hand,
            part: 0,
            measure: 0,
            element: None,
        };
        Timeline::new(
            vec![note(60, 0., 5_000., Hand::Right)],
            vec![0., 10_000.],
            20_000.,
        )
    }

    struct Opened {
        ports: Arc<FakePorts>,
        clock: Clock,
        lost: Arc<AtomicBool>,
        output: Box<dyn Any>,
        midi: MidiOut,
    }

    fn open_with(ports: Arc<FakePorts>, saved: &str, hands: Hands) -> Result<Opened, String> {
        let midi = MidiOut::new(
            ports.clone(),
            saved.to_owned(),
            Arc::new(Builtin::default()),
        );
        let timeline = timeline();
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::new(AtomicBool::new(false));
        let output = midi.open(Path::new(""), &timeline, &clock, &hands, &lost)?;
        Ok(Opened {
            ports,
            clock,
            lost,
            output,
            midi,
        })
    }

    fn opened() -> Opened {
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        open_with(ports, "Digital Piano MIDI 1", Hands::both())
            .ok()
            .unwrap()
    }

    /// The time of an output without its threads: each look is the test's own, at an instant of its
    /// own, so that nothing depends on how fast the machine is.
    struct Time {
        driver: Driver,
        now: Instant,
    }

    impl Time {
        /// The time of `midi`, connected to its port without its threads.
        fn of(
            midi: &MidiOut,
            timeline: &Timeline,
            clock: &Clock,
            hands: &Hands,
            lost: &Arc<AtomicBool>,
        ) -> Self {
            let (driver, _) = midi.connect(timeline, clock, hands, lost).unwrap();
            let now = Instant::now();
            *driver.link.at.lock().unwrap() = Some(now);
            midi.live.set(Some(driver.link.clone()));
            Self { driver, now }
        }

        /// Moves on by `time` at least, looking as often as the thread does; false once the output
        /// has ended.
        fn pass(&mut self, time: Duration) -> bool {
            let end = self.now + time;
            while self.now < end {
                self.now += self.driver.tick();
                *self.driver.link.at.lock().unwrap() = Some(self.now);
                if !self.driver.look(self.now) {
                    return false;
                }
            }
            true
        }
    }

    /// As [`opened`], the time moved by the test.
    fn by_hand() -> (Opened, Time) {
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        let timeline = timeline();
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::new(AtomicBool::new(false));
        let time = Time::of(&midi, &timeline, &clock, &Hands::both(), &lost);
        let opened = Opened {
            ports,
            clock,
            lost,
            output: Box::new(()),
            midi,
        };
        (opened, time)
    }

    /// As [`by_hand`], playing, the piece's note struck.
    fn playing_by_hand() -> (Opened, Time) {
        let (opened, mut time) = by_hand();
        opened.clock.play();
        time.pass(Duration::from_millis(20));
        assert_eq!(opened.count(NOTE_ON, 60), 1);
        (opened, time)
    }

    impl Opened {
        fn sent(&self) -> Vec<Vec<u8>> {
            self.ports.sent()
        }

        fn count(&self, status: u8, key: u8) -> usize {
            self.sent()
                .iter()
                .filter(|m| m.len() == 3 && m[0] == status && m[1] == key)
                .count()
        }

        fn silenced(&self) -> bool {
            self.sent().iter().any(|m| m == &ALL_NOTES_OFF)
        }
    }

    #[test]
    fn a_port_is_kept_by_its_name_without_the_numbers_alsa_changes() {
        assert_eq!(key("Digital Piano MIDI 1 20:0"), "Digital Piano MIDI 1");
        assert_eq!(key("Digital Piano MIDI 1 128:12"), "Digital Piano MIDI 1");
        assert_eq!(key("Midi Through 14:0"), "Midi Through");
        assert_eq!(key("Keystation 49"), "Keystation 49");
        assert_eq!(key("Port 1:x"), "Port 1:x");
        let ports = [
            PortInfo {
                id: "14:0".into(),
                name: "Midi Through 14:0".into(),
            },
            PortInfo {
                id: "24:0".into(),
                name: "Digital Piano MIDI 1 24:0".into(),
            },
        ];
        // The same piano at another number is found; another one is not.
        assert_eq!(find(&ports, "Digital Piano MIDI 1").unwrap().id, "24:0");
        assert_eq!(
            find(&ports, "Digital Piano MIDI 1 20:0").unwrap().id,
            "24:0"
        );
        assert!(find(&ports, "Other piano").is_none());
    }

    fn port(id: &str, name: &str) -> PortInfo {
        PortInfo {
            id: id.into(),
            name: name.into(),
        }
    }

    /// Two identical keyboards and a third that is not, as ALSA lists them.
    fn twins() -> Vec<PortInfo> {
        vec![
            port("14:0", "Midi Through 14:0"),
            port("24:0", "Twin Keys MIDI 1 24:0"),
            port("32:0", "Twin Keys MIDI 1 32:0"),
        ]
    }

    #[test]
    fn identical_devices_are_told_apart_by_their_order() {
        let ports = twins();
        assert_eq!(
            keys(&ports),
            ["Midi Through", "Twin Keys MIDI 1", "Twin Keys MIDI 1 (2)"]
        );
        // Each can be found by its key, and a plain name selects the first, as it always did.
        assert_eq!(find(&ports, "Twin Keys MIDI 1").unwrap().id, "24:0");
        assert_eq!(find(&ports, "Twin Keys MIDI 1 (2)").unwrap().id, "32:0");
        assert_eq!(find(&ports, "Twin Keys MIDI 1 99:0").unwrap().id, "24:0");
        assert!(find(&ports, "Twin Keys MIDI 1 (3)").is_none());
        // A key that was not suffixed (a single device) is not changed by the others.
        assert_eq!(find(&ports, "Midi Through").unwrap().id, "14:0");
    }

    #[test]
    fn the_keys_follow_alsas_order_not_the_lists_nor_the_numbers() {
        // Listed the other way round, and at other numbers (100 sorts after 9 as a number, not as
        // text): the first by number is still the first.
        let ports = [
            port("100:0", "Twin Keys MIDI 1 100:0"),
            port("9:0", "Twin Keys MIDI 1 9:0"),
            port("100:1", "Twin Keys MIDI 1 100:1"),
        ];
        assert_eq!(
            keys(&ports),
            [
                "Twin Keys MIDI 1 (2)",
                "Twin Keys MIDI 1",
                "Twin Keys MIDI 1 (3)"
            ]
        );
        // The same devices after a restart, at other numbers but in the same order.
        let again = [
            port("20:0", "Twin Keys MIDI 1 20:0"),
            port("21:0", "Twin Keys MIDI 1 21:0"),
            port("22:0", "Twin Keys MIDI 1 22:0"),
        ];
        assert_eq!(
            keys(&again),
            [
                "Twin Keys MIDI 1",
                "Twin Keys MIDI 1 (2)",
                "Twin Keys MIDI 1 (3)"
            ]
        );
    }

    #[test]
    fn a_key_made_is_never_one_a_port_has_already() {
        let ports = [
            port("20:0", "Piano 20:0"),
            port("21:0", "Piano 21:0"),
            port("22:0", "Piano (2) 22:0"),
        ];
        let keys = keys(&ports);
        assert_eq!(keys[0], "Piano");
        assert_eq!(keys[2], "Piano (2)");
        assert_eq!(keys[1], "Piano (3)");
    }

    #[test]
    fn the_second_twin_alone_takes_the_first_ones_key() {
        // ALSA has nothing of its own to tell them by: the one left is the first of its name.
        let ports = [port("32:0", "Twin Keys MIDI 1 32:0")];
        assert_eq!(keys(&ports), ["Twin Keys MIDI 1"]);
        assert!(find(&ports, "Twin Keys MIDI 1 (2)").is_none());
    }

    #[test]
    fn an_output_chosen_among_identical_devices_is_the_one_connected_to() {
        let ports = Arc::new(FakePorts::new(
            &["Twin Keys MIDI 1 20:0", "Twin Keys MIDI 1 21:0"],
            &[],
        ));
        let second = open_with(ports.clone(), "Twin Keys MIDI 1 (2)", Hands::both())
            .ok()
            .unwrap();
        assert_eq!(
            second.midi.label().unwrap(),
            "MIDI output “Twin Keys MIDI 1 (2)”"
        );
        assert_eq!(second.ports.connected(), ["21:0"]);
        drop(second);
        let first = open_with(ports.clone(), "Twin Keys MIDI 1", Hands::both())
            .ok()
            .unwrap();
        assert_eq!(first.ports.connected(), ["21:0", "20:0"]);
    }

    #[test]
    fn the_pacer_owes_the_time_it_was_late_and_drops_a_stall() {
        let mut pacer = Pacer::default();
        let ms = Duration::from_millis;
        assert_eq!(pacer.frames(ms(1), true), 1);
        assert_eq!(pacer.frames(Duration::from_micros(600), true), 0);
        // The 600 µs are not lost: 600 + 500 is a frame, and 100 µs are left.
        assert_eq!(pacer.frames(Duration::from_micros(500), true), 1);
        assert_eq!(pacer.frames(Duration::from_micros(900), true), 1);
        // A stall plays what it can catch up on, no more.
        assert_eq!(pacer.frames(Duration::from_secs(30), true), MAX_CATCH_UP);
        assert_eq!(pacer.frames(ms(1), true), 1);
        // Not playing owes nothing, and the next play starts from now.
        assert_eq!(pacer.frames(ms(500), false), 0);
        assert_eq!(pacer.frames(ms(1), true), 1);
    }

    #[test]
    fn nothing_is_sent_before_play() {
        let (opened, mut time) = by_hand();
        time.pass(IDLE_TICK * 3);
        assert!(opened.sent().is_empty(), "{:?}", opened.sent());
    }

    #[test]
    fn the_piece_is_sent_to_the_port_as_the_clock_reaches_it() {
        let opened = opened();
        opened.clock.play();
        until("the note on", || opened.count(NOTE_ON, 60) == 1);
        assert!(
            opened.sent().iter().any(|m| m == &[NOTE_ON, 60, 90]),
            "the key and its velocity: {:?}",
            opened.sent()
        );
        // The thread advances the clock by the wall clock.
        until("the clock to move", || {
            opened.clock.snapshot().position_us > 20_000
        });
        assert!(!opened.lost.load(Relaxed));
    }

    #[test]
    fn the_hands_the_computer_does_not_play_are_not_sent() {
        let hands = Hands::both();
        hands.set(false, true);
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let opened = open_with(ports, "Digital Piano MIDI 1", hands)
            .ok()
            .unwrap();
        opened.clock.play();
        until("the clock to move", || {
            opened.clock.snapshot().position_us > 50_000
        });
        assert_eq!(opened.count(NOTE_ON, 60), 0);
    }

    #[test]
    fn a_pause_lets_every_note_go() {
        let (opened, mut time) = playing_by_hand();
        assert!(!opened.silenced());
        opened.clock.pause();
        time.pass(IDLE_TICK);
        assert!(opened.silenced());
        assert_eq!(opened.count(NOTE_OFF, 60), 1, "the key itself is let go");
        // Nothing more is sent while it is paused.
        let sent = opened.sent().len();
        time.pass(IDLE_TICK * 3);
        assert_eq!(opened.sent().len(), sent);
    }

    #[test]
    fn a_seek_lets_every_note_go_and_plays_on_from_there() {
        let (opened, mut time) = playing_by_hand();
        opened.clock.seek_ms(12_000.);
        time.pass(PLAYING_TICK);
        assert!(opened.silenced());
        assert_eq!(opened.count(NOTE_OFF, 60), 1);
        // The note is behind the new position: it does not strike again.
        time.pass(Duration::from_millis(60));
        assert_eq!(opened.count(NOTE_ON, 60), 1);
    }

    #[test]
    fn the_end_of_the_piece_lets_every_note_go() {
        let timeline = Timeline::new(
            vec![Note {
                key: 62,
                velocity: 80,
                on_ms: 0.,
                off_ms: 100.,
                hand: Hand::Right,
                part: 0,
                measure: 0,
                element: None,
            }],
            vec![0.],
            100.,
        );
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::new(AtomicBool::new(false));
        let _output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        clock.set_speed(Speed::FULL);
        clock.play();
        until("the end", || !clock.playing());
        until("All Notes Off", || {
            ports.sent().iter().any(|m| m == &ALL_NOTES_OFF)
        });
    }

    /// The loop on MIDI out: each note of the loop goes out once a pass, is let go at the seam,
    /// and nothing past B goes out.
    #[test]
    fn a_loop_sends_each_note_once_a_pass_and_lets_it_go_at_the_seam() {
        let note = |key, on_ms: f64| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 100.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        // Measures of 100 ms; the loop is the second, its note ends with it.
        let timeline = Timeline::new(
            vec![note(61, 0.), note(62, 100.), note(64, 200.)],
            vec![0., 100., 200., 300.],
            400.,
        );
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        let marks = crate::clock::Marks {
            measures_ms: vec![0., 100., 200., 300.],
            ..Default::default()
        };
        let clock = Clock::with_marks(timeline.duration_ms(), &marks);
        clock.set_loop(Some((1, 1)));
        clock.seek_ms(100.);
        let lost = Arc::new(AtomicBool::new(false));
        let output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        clock.play();
        let ons = |key| {
            ports
                .sent()
                .iter()
                .filter(|m| m[..] == [NOTE_ON, key, 80])
                .count()
        };
        until("three passes", || ons(62) >= 3);
        assert!(clock.playing());
        drop(output);
        // On, then off, each pass: never struck twice, never left on.
        let of_62: Vec<u8> = ports
            .sent()
            .iter()
            .filter(|m| m.len() == 3 && m[1] == 62 && m[0] & 0xF0 != 0xB0)
            .map(|m| m[0])
            .collect();
        assert!(of_62.len() >= 6, "{of_62:?}");
        for (at, status) in of_62.iter().enumerate() {
            let expected = if at % 2 == 0 { NOTE_ON } else { NOTE_OFF };
            assert_eq!(*status, expected, "{of_62:?}");
        }
        assert_eq!(of_62.last(), Some(&NOTE_OFF));
        assert_eq!(ons(61) + ons(64), 0, "nothing outside the loop");
    }

    #[test]
    fn closing_the_output_lets_every_note_go_and_the_live_keys_too() {
        let opened = opened();
        let live = opened.midi.live();
        opened.clock.play();
        until("the note on", || opened.count(NOTE_ON, 60) == 1);
        live.note_on(72, 100);
        assert_eq!(opened.count(NOTE_ON, 72), 1);
        live.note_off(72);
        assert_eq!(opened.count(NOTE_OFF, 72), 1);
        live.note_on(73, 100);

        let Opened { ports, output, .. } = opened;
        drop(output);
        let sent = ports.sent();
        assert!(sent.iter().any(|m| m == &[NOTE_OFF, 60, 0]), "{sent:?}");
        assert!(sent.iter().any(|m| m == &[NOTE_OFF, 73, 0]), "{sent:?}");
        assert_eq!(sent.last().unwrap(), &ALL_NOTES_OFF);
        // What a note held by the pedal needs: the pedal up, and All Sound Off.
        assert!(sent.iter().any(|m| m == &[0xB0, 64, 0]), "{sent:?}");
        assert!(sent.iter().any(|m| m == &[0xB0, 120, 0]), "{sent:?}");
        // The keys are sent nowhere once it is closed.
        let count = sent.len();
        live.note_on(74, 100);
        assert_eq!(ports.sent().len(), count);
    }

    #[test]
    fn a_wire_that_fails_is_a_lost_output_and_nothing_more_is_sent() {
        let opened = opened();
        opened.ports.break_wires();
        opened.clock.play();
        until("the output to be lost", || opened.lost.load(Relaxed));
        assert!(opened.sent().is_empty());
    }

    #[test]
    fn a_key_the_player_holds_is_not_cut_by_a_pause_or_a_seek() {
        let (opened, mut time) = playing_by_hand();
        let live = opened.midi.live();
        live.note_on(72, 100);
        opened.clock.pause();
        time.pass(IDLE_TICK * 3);
        assert_eq!(opened.count(NOTE_OFF, 60), 1, "the piece's key goes");
        assert_eq!(opened.count(NOTE_OFF, 72), 0, "{:?}", opened.sent());
        // All Notes Off would cut it too: it is not sent while a key is held.
        assert!(!opened.silenced(), "{:?}", opened.sent());
        opened.clock.seek_ms(12_000.);
        time.pass(IDLE_TICK * 3);
        assert_eq!(opened.count(NOTE_OFF, 72), 0);
        // Letting it go is the player's.
        live.note_off(72);
        assert_eq!(opened.count(NOTE_OFF, 72), 1);
    }

    #[test]
    fn the_players_keys_go_out_but_not_back_to_the_piano_they_come_from() {
        let opened = opened();
        // A keyboard of its own (client 40): the piano answers it.
        Audio::live(&opened.midi, 72, 100, "40:0");
        Audio::live(&opened.midi, 72, 0, "40:0");
        assert_eq!(opened.count(NOTE_ON, 72), 1);
        assert_eq!(opened.count(NOTE_OFF, 72), 1);
        // The piano's own keys (its input is client 20 too, as the output): it sounds them.
        Audio::live(&opened.midi, 74, 100, "20:1");
        Audio::live(&opened.midi, 74, 0, "20:1");
        assert_eq!(opened.count(NOTE_ON, 74), 0);
        assert_eq!(opened.count(NOTE_OFF, 74), 0);
        // The pedal likewise: its own is not sent back, another keyboard's is.
        opened.midi.live_pedal(127, "20:1");
        assert_eq!(opened.count(0xB0, 64), 0);
        opened.midi.live_pedal(127, "40:0");
        opened.midi.live_pedal(0, "40:0");
        let pedal: Vec<_> = opened
            .sent()
            .into_iter()
            .filter(|m| m[..2] == [0xB0, 64])
            .collect();
        assert_eq!(pedal, [vec![0xB0, 64, 127], vec![0xB0, 64, 0]]);
    }

    #[test]
    fn the_pianos_own_key_held_is_not_cut_by_the_piece_nor_a_pause() {
        let (opened, mut time) = playing_by_hand();
        // The player holds the piece's key on the piano itself (client 20, as the output).
        Audio::live(&opened.midi, 60, 100, "20:1");
        assert_eq!(opened.count(NOTE_ON, 60), 1, "not sent back");
        opened.clock.pause();
        time.pass(IDLE_TICK * 3);
        // Neither the piece's note-off nor All Notes Off: either would cut his key.
        assert_eq!(opened.count(NOTE_OFF, 60), 0, "{:?}", opened.sent());
        assert!(!opened.silenced(), "{:?}", opened.sent());
        // He lets go: the piece's note-off held back goes now.
        Audio::live(&opened.midi, 60, 0, "20:1");
        assert_eq!(opened.count(NOTE_OFF, 60), 1);
        // A key of his alone, let go: the piano ended it itself, nothing is sent.
        Audio::live(&opened.midi, 62, 100, "20:1");
        Audio::live(&opened.midi, 62, 0, "20:1");
        assert_eq!(opened.count(NOTE_OFF, 62), 0);
    }

    #[test]
    fn an_output_that_opens_with_the_pedal_down_starts_with_it() {
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        // Before any output: kept.
        midi.live_pedal(127, "40:0");
        assert!(ports.sent().is_empty());
        let timeline = timeline();
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::new(AtomicBool::new(false));
        let output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        assert_eq!(ports.sent(), [vec![0xB0, 64, 127]]);
        drop(output);
        // The piano's own pedal is not sent to it, at the open either.
        midi.live_pedal(127, "20:1");
        let sent = ports.sent().len();
        let _output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        assert_eq!(ports.sent().len(), sent);
    }

    #[test]
    fn closing_the_output_lets_the_players_pedal_up() {
        let opened = opened();
        opened.midi.live_pedal(127, "40:0");
        let Opened { ports, output, .. } = opened;
        drop(output);
        let sent = ports.sent();
        let down = sent.iter().position(|m| m == &[0xB0, 64, 127]).unwrap();
        let up = sent.iter().rposition(|m| m == &[0xB0, 64, 0]).unwrap();
        assert!(down < up, "{sent:?}");
    }

    /// The values of the pedal sent so far, in order.
    fn pedals(ports: &FakePorts) -> Vec<u8> {
        let sent = ports.sent();
        sent.iter()
            .filter(|m| m[..2] == [0xB0, 64])
            .map(|m| m[2])
            .collect()
    }

    /// Plays, the piece's note struck, and the player's pedal down on a keyboard of his own.
    fn playing_with_the_pedal_down() -> (Opened, Time) {
        let (opened, time) = playing_by_hand();
        opened.midi.live_pedal(100, "40:0");
        (opened, time)
    }

    #[test]
    fn a_pause_with_the_pedal_held_ends_the_pieces_notes() {
        let (opened, mut time) = playing_with_the_pedal_down();
        opened.clock.pause();
        time.pass(IDLE_TICK);
        assert!(opened.silenced());
        let sent = opened.sent();
        let let_go = [vec![NOTE_OFF, 60, 0], vec![0xB0, 64, 0]];
        assert!(sent.windows(2).any(|pair| pair == let_go), "{sent:?}");
        // It stays up for as long as the pause lasts, longer than after a seek.
        time.pass(PEDAL_UP * 4);
        assert_eq!(pedals(&opened.ports), [100, 0]);
    }

    #[test]
    fn the_pedal_still_held_when_playing_resumes_sustains_again() {
        let (opened, mut time) = playing_with_the_pedal_down();
        opened.clock.pause();
        time.pass(IDLE_TICK);
        assert_eq!(pedals(&opened.ports), [100, 0]);
        opened.clock.play();
        time.pass(PEDAL_UP - PLAYING_TICK);
        assert_eq!(pedals(&opened.ports), [100, 0], "not yet");
        time.pass(PLAYING_TICK);
        assert_eq!(pedals(&opened.ports), [100, 0, 100]);
        // Once.
        time.pass(PEDAL_UP * 3);
        assert_eq!(pedals(&opened.ports), [100, 0, 100]);
    }

    #[test]
    fn a_pause_without_the_pedal_sends_what_it_always_did() {
        let (opened, mut time) = by_hand();
        // Pressed and let go before the pause: not held.
        opened.midi.live_pedal(100, "40:0");
        opened.midi.live_pedal(0, "40:0");
        opened.clock.play();
        time.pass(Duration::from_millis(20));
        opened.clock.pause();
        time.pass(IDLE_TICK);
        opened.clock.play();
        time.pass(PEDAL_UP * 3);
        assert_eq!(
            opened.sent(),
            [
                vec![0xB0, 64, 100],
                vec![0xB0, 64, 0],
                vec![NOTE_ON, 60, 90],
                vec![NOTE_OFF, 60, 0],
                ALL_NOTES_OFF.to_vec(),
            ]
        );
    }

    #[test]
    fn a_seek_with_the_pedal_held_ends_the_pieces_notes_and_sustains_again() {
        let (opened, mut time) = playing_with_the_pedal_down();
        opened.clock.seek_ms(12_000.);
        time.pass(PLAYING_TICK + PEDAL_UP);
        assert_eq!(pedals(&opened.ports), [100, 0, 100]);
        let sent = opened.sent();
        let let_go = [vec![NOTE_OFF, 60, 0], vec![0xB0, 64, 0]];
        assert!(sent.windows(2).any(|pair| pair == let_go), "{sent:?}");
    }

    /// The keys sent down and not up again.
    fn down(sent: &[Vec<u8>]) -> Vec<u8> {
        let mut down = Vec::new();
        for message in sent {
            match message[0] {
                NOTE_ON => down.push(message[1]),
                NOTE_OFF => down.retain(|key| *key != message[1]),
                _ => {}
            }
        }
        down
    }

    /// Played again after a pause, or before the output looked at the clock.
    #[test]
    fn hands_given_with_the_pedal_held_end_the_pieces_notes_and_the_piece_goes_on() {
        for paused in [IDLE_TICK * 4, Duration::ZERO] {
            let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
            let midi = Arc::new(MidiOut::new(
                ports.clone(),
                "Digital Piano MIDI 1".into(),
                Arc::new(Builtin::default()),
            ));
            let bytes = include_bytes!("../tests/fixtures/three-voices.mid");
            // Its output is the test's own: it opens none, and downloads nothing.
            let mut player = Player::new(
                Timeline::from_smf(bytes).unwrap(),
                std::path::PathBuf::new(),
                SMALL_PIANO,
                Arc::new(Curl::new()),
                midi.clone(),
            );
            let (clock, lost) = (player.clock.clone(), Arc::default());
            let mut time = Time::of(&midi, &player.timeline, &clock, &player.hands, &lost);
            clock.play();
            time.pass(Duration::from_millis(20));
            assert!(!down(&ports.sent()).is_empty(), "the piece sounds");
            midi.live_pedal(100, "40:0");

            player.give_hands(&[PartHand::Right; 3]);
            assert!(!clock.playing());
            time.pass(paused);
            clock.play();
            time.pass(PLAYING_TICK * 2 + PEDAL_UP);
            assert_eq!(pedals(&ports), [100, 0, 100], "{paused:?}");
            // Every key is up before the pedal is: nothing of what sounded rings on.
            let sent = ports.sent();
            let up = sent.iter().position(|m| m == &[0xB0, 64, 0]).unwrap();
            assert!(down(&sent[..up]).is_empty(), "{sent:?}");

            // To its end, each note struck once.
            let duration = player.timeline.duration_ms() as u64;
            time.pass(Duration::from_millis(duration) + IDLE_TICK);
            assert!(!clock.playing(), "the piece is over");
            let sent = ports.sent();
            let struck = sent.iter().filter(|m| m[0] == NOTE_ON).count();
            assert_eq!(struck, player.timeline.notes().len());
            assert!(down(&sent).is_empty(), "{sent:?}");
            assert_eq!(pedals(&ports), [100, 0, 100, 0]);
        }
    }

    #[test]
    fn the_end_of_the_piece_with_the_pedal_held_leaves_no_note_ringing() {
        // The note's key is let go well before the end: only the pedal holds it by then.
        let timeline = Timeline::new(
            vec![Note {
                key: 62,
                velocity: 80,
                on_ms: 0.,
                off_ms: 50.,
                hand: Hand::Right,
                part: 0,
                measure: 0,
                element: None,
            }],
            vec![0.],
            200.,
        );
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::new(AtomicBool::new(false));
        let _output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        midi.live_pedal(100, "40:0");
        clock.play();
        until("the end", || !clock.playing());
        until("All Notes Off", || {
            ports.sent().iter().any(|m| m == &ALL_NOTES_OFF)
        });
        assert_eq!(
            ports.sent(),
            [
                vec![0xB0, 64, 100],
                vec![NOTE_ON, 62, 80],
                vec![NOTE_OFF, 62, 0],
                vec![0xB0, 64, 0],
                ALL_NOTES_OFF.to_vec(),
            ]
        );
    }

    #[test]
    fn a_key_struck_in_the_pause_has_the_players_pedal() {
        let (opened, mut time) = playing_with_the_pedal_down();
        opened.clock.pause();
        time.pass(IDLE_TICK + PEDAL_UP * 2);
        assert!(opened.silenced());
        let before = opened.sent().len();
        opened.midi.live().note_on(72, 100);
        assert_eq!(
            opened.sent()[before..],
            [vec![0xB0, 64, 100], vec![NOTE_ON, 72, 100]]
        );
        opened.midi.live().note_off(72);
        // A seek while paused: nothing of the piece sounds, his note is not cut.
        opened.clock.seek_ms(12_000.);
        time.pass(IDLE_TICK * 3);
        assert_eq!(pedals(&opened.ports), [100, 0, 100]);
    }

    /// The piece's notes are given `PEDAL_UP` to be damped, whatever the player does meanwhile.
    /// The instants are the test's own: no sleep, no thread.
    #[test]
    fn a_key_or_the_pedal_moved_right_after_a_pause_waits_for_the_pieces_notes_to_die() {
        let ports = FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]);
        let port = ports.outputs().remove(0);
        let wire = ports.connect_output(&port).unwrap();
        let link = Link::new(wire, Arc::default(), &port);
        link.live_pedal(100);
        link.note_on(60, 90);
        link.release_piece(false);
        assert_eq!(pedals(&ports), [100, 0]);
        // Let up at an instant to come: never long enough ago for this test's own calls.
        let up = Instant::now() + Duration::from_secs(3_600);
        link.state.lock().unwrap().pedal_up = Some(up);
        // Paused, and the player does nothing: it stays up.
        link.look_at_pedal(up + PEDAL_UP, false);
        assert_eq!(pedals(&ports), [100, 0]);
        link.live_on(72, 100, true);
        link.live_pedal(101);
        link.look_at_pedal(up + PEDAL_UP / 2, false);
        assert_eq!(pedals(&ports), [100, 0], "not yet");
        // Paused still: he wants it, as he holds it now.
        link.look_at_pedal(up + PEDAL_UP, false);
        link.look_at_pedal(up + PEDAL_UP * 2, false);
        assert_eq!(pedals(&ports), [100, 0, 101]);
    }

    #[test]
    fn a_second_seek_gives_its_notes_their_moment_with_the_pedal_up() {
        let ports = FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]);
        let port = ports.outputs().remove(0);
        let wire = ports.connect_output(&port).unwrap();
        let link = Link::new(wire, Arc::default(), &port);
        link.live_pedal(100);
        link.note_on(60, 90);
        link.release_piece(false);
        let first = link.state.lock().unwrap().pedal_up.unwrap();
        *link.at.lock().unwrap() = Some(first + Duration::from_millis(5));
        link.note_on(64, 90);
        link.release_piece(false);
        link.look_at_pedal(first + PEDAL_UP, true);
        assert_eq!(pedals(&ports), [100, 0], "counted from the second seek");
        let second = link.state.lock().unwrap().pedal_up.unwrap();
        link.look_at_pedal(second + PEDAL_UP, true);
        assert_eq!(pedals(&ports), [100, 0, 100]);
    }

    #[test]
    fn the_pedal_let_go_in_the_pause_stays_up_when_playing_resumes() {
        // Let go by the player, or for him when his keyboard is unplugged (`midi_in.rs`).
        let (opened, mut time) = playing_with_the_pedal_down();
        opened.clock.pause();
        time.pass(IDLE_TICK);
        assert_eq!(pedals(&opened.ports), [100, 0]);
        opened.midi.live_pedal(0, "40:0");
        opened.clock.play();
        time.pass(PEDAL_UP * 3);
        assert_eq!(pedals(&opened.ports), [100, 0, 0]);
    }

    const KEYBOARD: &str = "Stage Keys MIDI 1 40:0";
    const PIANO: &str = "Digital Piano MIDI 1 20:0";

    /// MIDI in's pedal, on the output as the play screen hands it on.
    struct ToOutput(Live);

    impl Keys for ToOutput {
        fn played(&self, _: Played, _: &PortInfo) {}

        fn pedal(&self, pedal: Pedal, from: &PortInfo) {
            self.0.pedal(pedal.value, &from.id);
        }
    }

    /// The output piano open, MIDI in listening to it (it has keys and a pedal too) and to a
    /// keyboard of its own.
    fn with_two_pedals() -> (Opened, MidiIn, Attached) {
        let opened = opened();
        let (midi_in, attached) = listen_to_two_pedals(&opened);
        (opened, midi_in, attached)
    }

    fn listen_to_two_pedals(opened: &Opened) -> (MidiIn, Attached) {
        opened.ports.plug_input(KEYBOARD, "40:0");
        opened.ports.plug_input(PIANO, "20:0");
        let midi_in = MidiIn::start(opened.ports.clone(), || None);
        until("both inputs", || opened.ports.listened().len() == 2);
        let attached = midi_in.attach(Arc::new(ToOutput(opened.midi.live())));
        (midi_in, attached)
    }

    fn move_pedal(opened: &Opened, name: &str, value: u8) {
        assert!(opened.ports.send_from(name, &[0xB0, 64, value]));
    }

    #[test]
    fn the_keyboards_pedal_let_up_while_the_pianos_own_is_down_does_not_stay_down() {
        let (opened, _midi_in, _attached) = with_two_pedals();
        move_pedal(&opened, KEYBOARD, 100);
        move_pedal(&opened, PIANO, 100);
        move_pedal(&opened, KEYBOARD, 0);
        // Not yet: it could undo the piano's own pedal, which is held.
        assert_eq!(pedals(&opened.ports), [100]);
        move_pedal(&opened, PIANO, 0);
        assert_eq!(pedals(&opened.ports), [100, 0]);
    }

    #[test]
    fn the_pianos_own_pedal_is_not_sent_to_it_while_the_keyboards_is_down() {
        let (opened, _midi_in, _attached) = with_two_pedals();
        move_pedal(&opened, KEYBOARD, 70);
        move_pedal(&opened, PIANO, 100);
        move_pedal(&opened, PIANO, 127);
        move_pedal(&opened, PIANO, 0);
        assert_eq!(pedals(&opened.ports), [70]);
    }

    #[test]
    fn a_keyboards_pedal_that_rests_above_zero_does_not_undo_the_pianos_own() {
        let (opened, _midi_in, _attached) = with_two_pedals();
        move_pedal(&opened, KEYBOARD, 2);
        move_pedal(&opened, PIANO, 127);
        assert_eq!(pedals(&opened.ports), [2], "nothing while it is down");
        move_pedal(&opened, PIANO, 0);
        assert!(pedals(&opened.ports).iter().all(|value| *value <= 2));
    }

    #[test]
    fn the_pedal_of_a_keyboard_unplugged_while_the_pianos_own_is_down_does_not_stay_down() {
        let (opened, _midi_in, _attached) = with_two_pedals();
        move_pedal(&opened, KEYBOARD, 100);
        move_pedal(&opened, PIANO, 100);
        opened.ports.unplug_input(KEYBOARD);
        until("the keyboard gone", || opened.ports.listened().len() == 1);
        move_pedal(&opened, PIANO, 0);
        until("the pedal up", || pedals(&opened.ports) == [100, 0]);
    }

    #[test]
    fn the_keyboards_pedal_still_down_when_the_pianos_own_goes_up_is_sent() {
        let (opened, _midi_in, _attached) = with_two_pedals();
        move_pedal(&opened, PIANO, 100);
        move_pedal(&opened, KEYBOARD, 100);
        assert!(opened.sent().is_empty(), "the piano's own pedal holds");
        move_pedal(&opened, PIANO, 0);
        assert_eq!(pedals(&opened.ports), [100]);
        move_pedal(&opened, KEYBOARD, 0);
        assert_eq!(pedals(&opened.ports), [100, 0]);
    }

    #[test]
    fn a_resume_does_not_send_the_pedal_let_up_while_the_pianos_own_was_down() {
        let (opened, mut time) = playing_by_hand();
        let (_midi_in, _attached) = listen_to_two_pedals(&opened);
        move_pedal(&opened, KEYBOARD, 100);
        move_pedal(&opened, PIANO, 100);
        opened.clock.pause();
        time.pass(IDLE_TICK);
        assert_eq!(pedals(&opened.ports), [100, 0]);
        move_pedal(&opened, KEYBOARD, 0);
        opened.clock.play();
        time.pass(PEDAL_UP * 3);
        move_pedal(&opened, PIANO, 0);
        let sent = pedals(&opened.ports);
        assert!(sent[1..].iter().all(|value| *value == 0), "{sent:?}");
    }

    #[test]
    fn the_seam_of_the_loop_leaves_the_pedal_and_the_pause_after_it_does_not() {
        let timeline = Timeline::new(
            vec![Note {
                key: 62,
                velocity: 80,
                on_ms: 0.,
                off_ms: 100.,
                hand: Hand::Right,
                part: 0,
                measure: 0,
                element: None,
            }],
            vec![0., 100.],
            400.,
        );
        let ports = Arc::new(FakePorts::new(&["Digital Piano MIDI 1 20:0"], &[]));
        let midi = MidiOut::new(
            ports.clone(),
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        let marks = crate::clock::Marks {
            measures_ms: vec![0., 100.],
            ..Default::default()
        };
        let clock = Clock::with_marks(timeline.duration_ms(), &marks);
        clock.set_loop(Some((0, 0)));
        let lost = Arc::new(AtomicBool::new(false));
        let _output = midi
            .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
            .unwrap();
        midi.live_pedal(100, "40:0");
        clock.play();
        until("three passes", || {
            let sent = ports.sent();
            sent.iter().filter(|m| m[..] == [NOTE_ON, 62, 80]).count() >= 3
        });
        assert_eq!(pedals(&ports), [100]);
        clock.pause();
        until("the pedal up", || pedals(&ports) == [100, 0]);
    }

    #[test]
    fn a_live_key_that_comes_late_after_the_close_sounds_nowhere() {
        let opened = opened();
        let live = opened.midi.live();
        let Opened { ports, output, .. } = opened;
        drop(output);
        let count = ports.sent().len();
        live.note_on(80, 100);
        assert_eq!(ports.sent().len(), count);
    }

    #[test]
    fn a_lost_output_renders_and_claims_the_clock_no_more() {
        let (opened, mut time) = playing_by_hand();
        assert!(opened.clock.claimed());
        opened.lost.store(true, Relaxed);
        // What takes over is released the clock, which plays on.
        opened.clock.release();
        let position = opened.clock.snapshot().position_us;
        assert!(!time.pass(IDLE_TICK), "it ends");
        assert!(!opened.clock.claimed());
        assert_eq!(opened.clock.snapshot().position_us, position);
    }

    #[test]
    fn the_thread_of_a_lost_output_ends() {
        let opened = opened();
        opened.ports.unplug();
        let output = opened.output.downcast_ref::<Output>().unwrap();
        until("the thread to end", || {
            output.thread.as_ref().unwrap().is_finished()
        });
        assert!(opened.lost.load(Relaxed));
    }

    #[test]
    fn a_port_list_that_cannot_be_read_is_not_a_port_that_is_gone() {
        let ports = FakePorts::new(&[PIANO], &[]);
        let port = ports.outputs().remove(0);
        ports.unplug();
        ports.cannot_look();
        let lost = AtomicBool::new(false);
        let mut looks = 0;
        watch(&ports, &port, &lost, |_| {
            looks += 1;
            looks <= 5
        });
        assert_eq!(looks, 6, "it looks on");
        assert!(!lost.load(Relaxed));
    }

    #[test]
    fn a_port_unplugged_is_a_lost_output_even_when_a_send_would_not_fail() {
        let opened = opened();
        opened.ports.unplug();
        until("the output to be lost", || opened.lost.load(Relaxed));
    }

    /// At the same address, and no send fails: only a look while it is away can tell. The time is
    /// the test's own, moved on by what the watch waits: a slow machine changes nothing.
    #[test]
    fn an_output_plugged_back_within_a_second_is_a_lost_output() {
        let ports = FakePorts::new(&[PIANO], &[]);
        let port = ports.outputs().remove(0);
        let lost = AtomicBool::new(false);
        let mut now = Duration::ZERO;
        let mut unplugged = None;
        watch(&ports, &port, &lost, |time| {
            now += time;
            // Right after the first look, so that one a second later would find it back.
            let from = *unplugged.get_or_insert(now + Duration::from_millis(1));
            let away = from..from + Duration::from_millis(600);
            ports.unplug();
            if !away.contains(&now) {
                ports.plug_output(PIANO);
            }
            now < Duration::from_secs(5)
        });
        assert!(lost.load(Relaxed));
    }

    #[test]
    fn a_port_that_is_not_there_cannot_be_opened_and_a_built_in_piano_stands_by() {
        let ports = Arc::new(FakePorts::new(&["Other piano 20:0"], &[]));
        let error = open_with(ports.clone(), "Digital Piano MIDI 1", Hands::both())
            .err()
            .unwrap();
        assert_eq!(error, "it is not connected");
        assert_eq!(ports.connections(), 0);
        let midi = MidiOut::new(
            ports,
            "Digital Piano MIDI 1".into(),
            Arc::new(Builtin::default()),
        );
        assert!(midi.fallback().is_some());
        assert!(!midi.needs_soundfont());
        assert_eq!(midi.label().unwrap(), "MIDI output “Digital Piano MIDI 1”");
    }
}
