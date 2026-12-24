//! MIDI in: the player's keyboards. Every input port is listened to as it appears, and again
//! once it is plugged back after it was unplugged; or only the one the settings choose
//! (`Settings::midi_in`; none is the settings page's "Every port"). Each key struck or let go is
//! stamped with the instant it arrived ([`Played`]) and handed to what shows the keyboard
//! ([`Keys`], the play screen), which lights the key, sounds it on the player's output and keeps it
//! for the game.
//!
//! One thread watches the ports for as long as the app runs: it lists them five times a second
//! through the one listing client [`Ports`] keeps (a client made for each look is one that other
//! MIDI software sees come and go), connects what is new and lets go of what is gone. A list that
//! cannot be read changes nothing: not knowing is not a port gone. A port that cannot be
//! connected to is tried again at the next look, then less and less often ([`Refused`]): each
//! try makes a client, and one at each look would never end.
//!
//! Identical keyboards (the same name past ALSA's numbers) are each listened to, and the one
//! chosen is kept as `midi_out::keys` names it: the first by ALSA's numbers by its plain name, the
//! next ones "Name (2)"...
//!
//! The sustain pedal (controller 64) is handed on too, as a [`Pedal`] of its own: down while it
//! is down on any keyboard, and from a keyboard that holds it. When that one lets it up and another
//! holds it still, it is handed on again, from the other: MIDI out does not send a piano its own
//! pedal, so it must know when the pedal is no more than that (`Live::pedal` there).
//!
//! The messages come on the MIDI library's threads, one per port, never the window's: nothing
//! there calls GPUI. A key held on two keyboards is let go when the last one lets go of it, and
//! the keys held on a port that goes, and its pedal, are let go then. It is told let go from each
//! keyboard that struck it, one gone since included: MIDI out sent the output piano the other's note,
//! and does not send it the release of its own key.
//!
//! When the keys go to another [`Keys`] (the settings take them from the piece, for a calibration say),
//! those held then, and the pedal, are let go for the one that had them, which will not hear it otherwise. A
//! key held through it belongs to neither until it is struck again: its release is not told. The pedal is
//! told as it stands to the one that comes. With the pedal held on several keyboards, the one that had
//! them is told it is up once it is on all: one may be the output piano, not to be told its pedal is
//! up while it is down.
//!
//! A port connected to afresh starts with no key held and its pedal up, whatever they were before.
//! A pedal the player holds all along therefore counts as up until it next moves: a port cannot be
//! asked where its pedal is, and the value known last is the one thing not to trust there, since a
//! dead connection is what loses the pedal going up. Kept, it would hold every note after it.
//!
//! Known limits, both from looking at the list rather than being told:
//! - a port unplugged is seen at the next look, so its keys and its pedal are let go up to a
//!   fifth of a second late;
//! - a keyboard unplugged and plugged back between two looks, at the same address (ALSA often
//!   gives it the same "client:port" again) and so the same name, looks as if it never went: the
//!   connection kept is the old one, whose subscription went with the old port. The keyboard stays
//!   silent, and its keys and pedal held if they were down, until it is unplugged for longer than a
//!   look or a port is chosen, the same one included ([`MidiIn::choose`], which the settings'
//!   "Look again" calls). The looks are close enough together that a replug by hand should not be
//!   that quick.
//!
//! ALSA announces the ports that come and go (its System Announce port); listening to it would
//! end both, but `midir` does not expose it.
//!
//! Gamme's own ports (its MIDI out) are never listened to, and "Midi Through" only when it is
//! chosen: it echoes what other software sends it, and the piece itself when it is the output.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::midi_out::{self, OnMessage, PEDAL_DOWN, PortInfo, Ports, WATCH_EVERY};

/// The client ALSA's loopback port belongs to.
const THROUGH: &str = "Midi Through";
/// The most looks between two tries of a port that cannot be connected to: about a minute.
const MOST_LOOKS: u32 = 256;

/// A key struck (`velocity` above 0) or let go, and the instant it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played {
    pub key: u8,
    pub velocity: u8,
    pub at: Instant,
}

/// The sustain pedal moved to `value` (64 and above: down), and the instant it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pedal {
    pub value: u8,
    pub at: Instant,
}

/// Where the keys go: what shows the keyboard.
pub trait Keys: Send + Sync {
    /// A key played on the input port `from`. Called one at a time, on MIDI's threads, or on the
    /// window's as the keys go elsewhere: it must neither wait for the window nor call MIDI in. A key
    /// struck on several ports is told let go from each, once the last lets go of it.
    fn played(&self, played: Played, from: &PortInfo);
    /// The pedal moved, or is held by another port than it was: `from` is the port that holds it,
    /// or the last one to let it up; as [`Keys::played`]. That it is up may come after the keys went
    /// elsewhere, once it is on every port.
    fn pedal(&self, pedal: Pedal, from: &PortInfo);
}

/// What a message says, of what Gamme listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    /// A key and its velocity (0: let go).
    Key(u8, u8),
    Pedal(u8),
}

/// The sustain pedal's controller.
const PEDAL: u8 = 64;

fn read(message: &[u8]) -> Option<Message> {
    match *message {
        [status, key, velocity, ..] if status & 0xF0 == 0x90 => {
            Some(Message::Key(key & 127, velocity & 127))
        }
        [status, key, _, ..] if status & 0xF0 == 0x80 => Some(Message::Key(key & 127, 0)),
        [status, PEDAL, value, ..] if status & 0xF0 == 0xB0 => Some(Message::Pedal(value & 127)),
        _ => None,
    }
}

/// Whether the client of the port named so is `client` ("Gamme:Gamme out 130:0").
fn of_client(name: &str, client: &str) -> bool {
    name.strip_prefix(client)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// The ports to listen to among `list`: the one chosen, or every one.
pub fn wanted<'a>(list: &'a [PortInfo], choice: Option<&str>) -> Vec<&'a PortInfo> {
    let own = |port: &PortInfo| of_client(&port.name, midi_out::CLIENT);
    match choice {
        Some(saved) => midi_out::find(list, saved)
            .filter(|port| !own(port))
            .into_iter()
            .collect(),
        None => list
            .iter()
            .filter(|port| !own(port) && !of_client(&port.name, THROUGH))
            .collect(),
    }
}

/// A connection, as the hub knows it.
struct Listened {
    serial: u64,
    port: PortInfo,
    /// Whether it is connected to, not only being tried.
    connected: bool,
    /// The keys held on it, and its pedal.
    held: [bool; 128],
    pedal: u8,
    /// The keys struck on it that were not told let go from it: those held, and those it let go of
    /// while another keyboard held them.
    struck: [bool; 128],
}

/// The connection the pedal is held on: `holder`, the one it was held on, for as long as its pedal
/// is down, else the one whose pedal is the most down; none when every pedal is up.
fn holding(connections: &[Listened], holder: Option<u64>) -> Option<&Listened> {
    connections
        .iter()
        .find(|c| Some(c.serial) == holder && c.pedal >= PEDAL_DOWN)
        .or_else(|| connections.iter().max_by_key(|c| c.pedal))
        .filter(|c| c.pedal > 0)
}

/// What the keys left while its pedal was held on more than one keyboard: it is told the pedal is up
/// once all are.
struct Left {
    /// Its [`Attached`]'s.
    id: u64,
    keys: Arc<dyn Keys>,
    /// Whether it is still to be told that the pedal is up. It is dropped later, not where a pedal is
    /// handled.
    waits: bool,
}

/// The keys held on each connection, and where they go.
struct Hub {
    keys: Option<(u64, Arc<dyn Keys>)>,
    left: Vec<Left>,
    connections: Vec<Listened>,
    /// The connections closed whose keys, struck there, another keyboard held then.
    gone: Vec<Listened>,
    /// On how many connections each key is held.
    count: [u8; 128],
    /// The pedal as it was handed on last: its holder's (see [`holding`]).
    pedal: u8,
    /// The connection it was handed on from, by its serial; none while it is up.
    holder: Option<u64>,
    /// Whether what has the keys was told the pedal from more than one connection since it went down.
    shared: bool,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            keys: None,
            left: Vec::new(),
            connections: Vec::new(),
            gone: Vec::new(),
            count: [0; 128],
            pedal: 0,
            holder: None,
            shared: false,
        }
    }
}

impl Hub {
    fn opened(&mut self, serial: u64, port: PortInfo) {
        self.connections.push(Listened {
            serial,
            port,
            connected: false,
            held: [false; 128],
            pedal: 0,
            struck: [false; 128],
        });
    }

    /// The try of `serial` worked.
    fn connected(&mut self, serial: u64) {
        if let Some(connection) = self.connections.iter_mut().find(|c| c.serial == serial) {
            connection.connected = true;
        }
    }

    /// Whether a port is listened to: one that is only tried, again and again, is not.
    fn listening(&self) -> bool {
        self.connections.iter().any(|c| c.connected)
    }

    fn message(&mut self, serial: u64, message: &[u8], at: Instant) {
        let Some(message) = read(message) else {
            return;
        };
        // A message that comes as its connection closes.
        let Some(index) = self.connections.iter().position(|c| c.serial == serial) else {
            return;
        };
        let (key, velocity) = match message {
            Message::Key(key, velocity) => (key, velocity),
            Message::Pedal(value) => {
                self.connections[index].pedal = value;
                let from = self.connections[index].port.clone();
                self.pedal_moved(&from, at);
                return;
            }
        };
        let connection = &mut self.connections[index];
        let at_key = usize::from(key);
        let count = &mut self.count[at_key];
        if velocity > 0 {
            if !std::mem::replace(&mut connection.held[at_key], true) {
                *count = count.saturating_add(1);
            }
            connection.struck[at_key] = true;
            if let Some((_, keys)) = &self.keys {
                keys.played(Played { key, velocity, at }, &connection.port);
            }
        } else {
            // Not struck here (struck before Gamme listened): nothing to let go.
            if !std::mem::take(&mut connection.held[at_key]) {
                return;
            }
            *count = count.saturating_sub(1);
            // Else another keyboard holds it.
            if *count == 0 {
                self.let_go(key, at);
            }
        }
    }

    /// No keyboard holds `key` any more: it is let go on each that struck it. MIDI out does not send a
    /// piano its own, and would keep the other's.
    fn let_go(&mut self, key: u8, at: Instant) {
        for connection in self.connections.iter_mut().chain(&mut self.gone) {
            if std::mem::take(&mut connection.struck[usize::from(key)])
                && let Some((_, keys)) = &self.keys
            {
                let velocity = 0;
                keys.played(Played { key, velocity, at }, &connection.port);
            }
        }
    }

    /// The pedal of the connection on `moved` moved, or that connection went: the pedal is handed
    /// on if that changes it, or who holds it.
    fn pedal_moved(&mut self, moved: &PortInfo, at: Instant) {
        let holding = holding(&self.connections, self.holder);
        // The holder's own, not the most down: another's value is never told as the holder's.
        let value = holding.map_or(0, |c| c.pedal);
        let holder = holding.map(|c| c.serial);
        if value == self.pedal && holder == self.holder {
            return;
        }
        let down = value >= PEDAL_DOWN;
        self.shared = down && (self.shared || self.holder.is_some() && holder != self.holder);
        self.pedal = value;
        self.holder = holder;
        let from = holding.map_or(moved, |c| &c.port);
        if let Some((_, keys)) = &self.keys {
            keys.pedal(Pedal { value, at }, from);
        }
        if down {
            return;
        }
        // Up on all, even where it rests above 0.
        for left in self.left.iter_mut().filter(|left| left.waits) {
            left.waits = false;
            left.keys.pedal(Pedal { value: 0, at }, from);
        }
    }

    /// The keys are about to go elsewhere: what is held is let go for what had them. The connections keep
    /// their pedal, for what comes next to be told of it.
    ///
    /// The pedal held on several keyboards is not let up at once: one of them may be the output piano,
    /// which would be told its pedal is up while it is down. What had the keys is told once all are up
    /// ([`Left`]).
    fn hand_over(&mut self, at: Instant) {
        for key in 0..128u8 {
            self.let_go(key, at);
        }
        self.count = [0; 128];
        for connection in &mut self.connections {
            connection.held = [false; 128];
        }
        self.gone.clear();
        self.left.retain(|left| left.waits);
        let other = |c: &Listened| c.pedal >= PEDAL_DOWN && Some(c.serial) != self.holder;
        let several = self.shared || self.connections.iter().any(other);
        self.shared = false;
        let Some((id, keys)) = self.keys.take() else {
            return;
        };
        if several {
            let waits = true;
            self.left.push(Left { id, keys, waits });
        } else if let Some(from) = holding(&self.connections, self.holder) {
            keys.pedal(Pedal { value: 0, at }, &from.port);
        }
    }

    /// The connection `serial` is closed: the keys held on it, and its pedal, are let go.
    fn close(&mut self, serial: u64, at: Instant) {
        let Some(index) = self.connections.iter().position(|c| c.serial == serial) else {
            return;
        };
        let connection = self.connections.remove(index);
        let (port, held) = (connection.port.clone(), connection.held);
        self.gone.push(connection);
        for key in 0..128u8 {
            let at_key = usize::from(key);
            if !held[at_key] {
                continue;
            }
            self.count[at_key] = self.count[at_key].saturating_sub(1);
            if self.count[at_key] == 0 {
                self.let_go(key, at);
            }
        }
        self.gone.retain(|gone| gone.struck.contains(&true));
        self.pedal_moved(&port, at);
    }
}

/// The hub's lock; a panic of a [`Keys`] does not stop the keys after it.
fn lock(hub: &Mutex<Hub>) -> MutexGuard<'_, Hub> {
    hub.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

enum Wake {
    Choose(Option<String>),
}

struct Inner {
    hub: Arc<Mutex<Hub>>,
    wake: Mutex<Option<Sender<Wake>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    attachments: AtomicU64,
    #[cfg(test)]
    listening: Arc<Mutex<Vec<PortInfo>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // The thread ends with its channel, and closes its connections.
        if let Ok(mut wake) = self.wake.lock() {
            *wake = None;
        }
        if let Some(thread) = self.thread.lock().ok().and_then(|mut thread| thread.take()) {
            let _ = thread.join();
        }
    }
}

/// MIDI in, for the whole app: the thread that watches the ports, and where the keys go. Clones
/// share it.
#[derive(Clone)]
pub struct MidiIn(Arc<Inner>);

impl MidiIn {
    /// Starts watching `ports`; `choice` is the port chosen in the settings, read on the thread
    /// (it reads a file).
    pub fn start(
        ports: Arc<dyn Ports>,
        choice: impl FnOnce() -> Option<String> + Send + 'static,
    ) -> Self {
        Self::watching(ports, choice, WATCH_EVERY)
    }

    fn watching(
        ports: Arc<dyn Ports>,
        choice: impl FnOnce() -> Option<String> + Send + 'static,
        every: Duration,
    ) -> Self {
        let hub = Arc::new(Mutex::new(Hub::default()));
        let (wake, woken) = mpsc::channel();
        let watcher = Watcher::new(ports, hub.clone(), every);
        #[cfg(test)]
        let listening = watcher.listening.clone();
        let thread = std::thread::Builder::new()
            .name("gamme-midi-in".into())
            .spawn(move || watcher.run(choice(), &woken));
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                eprintln!("gamme: MIDI in cannot start: {error}");
                None
            }
        };
        Self(Arc::new(Inner {
            hub,
            wake: Mutex::new(Some(wake)),
            thread: Mutex::new(thread),
            attachments: AtomicU64::new(0),
            #[cfg(test)]
            listening,
        }))
    }

    /// Listens to `port` only (as the settings keep it), or to every port. Each is connected to
    /// afresh, even one listened to already: its connection may be dead without a sign of it.
    pub fn choose(&self, port: Option<String>) {
        if let Ok(wake) = self.0.wake.lock()
            && let Some(wake) = wake.as_ref()
        {
            let _ = wake.send(Wake::Choose(port));
        }
    }

    /// The keys go to `keys` until what comes back is dropped, or another is attached. What is held is
    /// let go for the one that had them, a pedal held on several keyboards once all are up.
    pub fn attach(&self, keys: Arc<dyn Keys>) -> Attached {
        let id = self.0.attachments.fetch_add(1, Relaxed) + 1;
        let mut hub = lock(&self.0.hub);
        // The one that has them already goes on with what it holds.
        let same = |(_, had): &(u64, Arc<dyn Keys>)| Arc::ptr_eq(had, &keys);
        if !hub.keys.as_ref().is_some_and(same) {
            hub.hand_over(Instant::now());
            // One that comes back before it was told the pedal is up goes on from there.
            if let Some(back) = hub.left.iter().position(|l| Arc::ptr_eq(&l.keys, &keys)) {
                hub.left.remove(back);
                hub.shared = true;
            }
        }
        // A pedal held already is told, from the keyboard that holds it.
        if let Some(from) = holding(&hub.connections, hub.holder) {
            let pedal = Pedal {
                value: hub.pedal,
                at: Instant::now(),
            };
            keys.pedal(pedal, &from.port);
        }
        hub.keys = Some((id, keys));
        drop(hub);
        Attached {
            hub: self.0.hub.clone(),
            id,
        }
    }

    /// Whether a keyboard is listened to now: the wait has someone to wait for.
    pub fn listening_to_any(&self) -> bool {
        // For captures only: a piano that is there in name.
        std::env::var_os("GAMME_PIANO").is_some() || lock(&self.0.hub).listening()
    }

    /// The ports listened to now.
    #[cfg(test)]
    fn listening(&self) -> Vec<String> {
        let listening = self.0.listening.lock().unwrap();
        listening.iter().map(|port| port.name.clone()).collect()
    }
}

/// The keys go to a [`Keys`] while it lives.
pub struct Attached {
    hub: Arc<Mutex<Hub>>,
    id: u64,
}

impl Drop for Attached {
    fn drop(&mut self) {
        let mut hub = lock(&self.hub);
        if hub.keys.as_ref().is_some_and(|(id, _)| *id == self.id) {
            hub.keys = None;
        }
        hub.left.retain(|left| left.id != self.id);
    }
}

struct Connection {
    port: PortInfo,
    serial: u64,
    /// Dropped, the port is not listened to any more.
    link: Box<dyn Send>,
}

/// A port that could not be connected to. It is tried again at the next look, then after twice as
/// many looks each time, up to [`MOST_LOOKS`]: what fails for a moment (a port listed before it can
/// be opened) is soon listened to, and what always fails costs little.
struct Refused {
    port: PortInfo,
    /// The looks from the last try to the next one, and those still to come.
    wait: u32,
    left: u32,
}

impl Refused {
    fn new(port: PortInfo) -> Self {
        Self {
            port,
            wait: 1,
            left: 1,
        }
    }

    /// One more look: whether the port is tried at it.
    fn due(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left == 0
    }

    /// It failed again.
    fn again(&mut self) {
        self.wait = (self.wait * 2).min(MOST_LOOKS);
        self.left = self.wait;
    }
}

/// The thread that watches the ports.
struct Watcher {
    ports: Arc<dyn Ports>,
    hub: Arc<Mutex<Hub>>,
    every: Duration,
    connections: Vec<Connection>,
    /// The ports that could not be connected to, for as long as they are listed.
    refused: Vec<Refused>,
    /// A port was just chosen: the next list that can be read keeps no connection.
    afresh: bool,
    serials: u64,
    #[cfg(test)]
    listening: Arc<Mutex<Vec<PortInfo>>>,
}

impl Watcher {
    fn new(ports: Arc<dyn Ports>, hub: Arc<Mutex<Hub>>, every: Duration) -> Self {
        Self {
            ports,
            hub,
            every,
            connections: Vec::new(),
            refused: Vec::new(),
            afresh: false,
            serials: 0,
            #[cfg(test)]
            listening: Arc::default(),
        }
    }

    fn run(mut self, mut choice: Option<String>, woken: &Receiver<Wake>) {
        loop {
            self.look(choice.as_deref());
            match woken.recv_timeout(self.every) {
                Ok(Wake::Choose(chosen)) => {
                    choice = chosen;
                    self.start_afresh();
                }
                Err(RecvTimeoutError::Timeout) => {}
                // MIDI in is gone: the app is.
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        for connection in std::mem::take(&mut self.connections) {
            self.close(connection);
        }
    }

    /// A choice was made: the next look connects to every port wanted again, those that could not
    /// be connected to included.
    fn start_afresh(&mut self) {
        self.refused.clear();
        self.afresh = true;
    }

    /// Lists the ports, lets go of those gone or not wanted, connects those new.
    fn look(&mut self, choice: Option<&str>) {
        let Some(list) = self.ports.input_list() else {
            return;
        };
        self.refused.retain(|refused| list.contains(&refused.port));
        let wanted = wanted(&list, choice);
        let afresh = std::mem::take(&mut self.afresh);
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.connections)
            .into_iter()
            .partition(|connection| !afresh && wanted.contains(&&connection.port));
        self.connections = kept;
        for connection in gone {
            self.close(connection);
        }
        for port in wanted {
            if self.connections.iter().any(|c| &c.port == port) {
                continue;
            }
            let refused = self.refused.iter().position(|r| &r.port == port);
            if refused.is_some_and(|at| !self.refused[at].due()) {
                continue;
            }
            match (self.connect(port), refused) {
                (Ok(connection), refused) => {
                    if let Some(at) = refused {
                        self.refused.remove(at);
                    }
                    self.connections.push(connection);
                }
                // Said once, not at each try.
                (Err(_), Some(at)) => self.refused[at].again(),
                (Err(error), None) => {
                    eprintln!("gamme: MIDI in: {error}");
                    self.refused.push(Refused::new(port.clone()));
                }
            }
        }
        #[cfg(test)]
        {
            *self.listening.lock().unwrap() =
                self.connections.iter().map(|c| c.port.clone()).collect();
        }
    }

    fn connect(&mut self, port: &PortInfo) -> Result<Connection, String> {
        self.serials += 1;
        let serial = self.serials;
        // Known before the first message can come.
        lock(&self.hub).opened(serial, port.clone());
        let hub = self.hub.clone();
        let on_message: OnMessage = Box::new(move |message| {
            // On arrival, before anything waits.
            let at = Instant::now();
            lock(&hub).message(serial, message, at);
        });
        // The library panics when ALSA has no queue left: one more failed try, not the end of the
        // thread, which would leave the keys held and no port watched.
        let tried = catch_unwind(AssertUnwindSafe(|| {
            self.ports.connect_input(port, on_message)
        }));
        let tried = tried.unwrap_or_else(|_| {
            let name = &port.name;
            Err(format!("connecting to “{name}” failed unexpectedly"))
        });
        match tried {
            Ok(link) => {
                lock(&self.hub).connected(serial);
                Ok(Connection {
                    port: port.clone(),
                    serial,
                    link,
                })
            }
            Err(error) => {
                lock(&self.hub).close(serial, Instant::now());
                Err(error)
            }
        }
    }

    fn close(&self, connection: Connection) {
        let Connection { serial, link, .. } = connection;
        // Without the hub's lock: closing waits for the library's thread, which may be waiting
        // for the lock with a message.
        drop(link);
        lock(&self.hub).close(serial, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::clock::Clock;
    use crate::midi_out::MidiOut;
    use crate::midi_out::testing::FakePorts;
    use crate::piano::Hands;
    use crate::player::{Audio, Builtin};
    use crate::timeline::Timeline;

    const EVERY: Duration = Duration::from_millis(10);
    const KEYSTATION: &str = "Keystation 49:Keystation 49 MIDI 1 40:0";
    const VMPK: &str = "VMPK Output:out 128:0";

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

    /// What the keys were, from where, and the pedal apart.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(Played, String)>>, Mutex<Vec<(Pedal, String)>>);

    impl Keys for Recorder {
        fn played(&self, played: Played, from: &PortInfo) {
            self.0.lock().unwrap().push((played, from.name.clone()));
        }

        fn pedal(&self, pedal: Pedal, from: &PortInfo) {
            self.1.lock().unwrap().push((pedal, from.name.clone()));
        }
    }

    impl Recorder {
        /// Each value of the pedal, in order.
        fn pedals(&self) -> Vec<u8> {
            let pedal = self.1.lock().unwrap();
            pedal.iter().map(|(p, _)| p.value).collect()
        }

        /// Each key and velocity, in order.
        fn keys(&self) -> Vec<(u8, u8)> {
            let played = self.0.lock().unwrap();
            played.iter().map(|(p, _)| (p.key, p.velocity)).collect()
        }
    }

    fn start(ports: &Arc<FakePorts>, choice: Option<&str>) -> MidiIn {
        let choice = choice.map(str::to_owned);
        MidiIn::watching(ports.clone(), move || choice, EVERY)
    }

    /// Waits for `looks` more looks to start: all but the last are whole, since one thread makes
    /// them one after the other.
    fn looked(ports: &FakePorts, looks: u32) {
        let from = ports.looks();
        until(&format!("{looks} looks"), || ports.looks() >= from + looks);
    }

    /// The watcher without its thread, its keys going to `keys`: each look is the test's own, so
    /// that nothing depends on how fast the machine is.
    fn by_hand(ports: &Arc<FakePorts>, keys: &Arc<Recorder>) -> Watcher {
        let hub = Arc::new(Mutex::new(Hub::default()));
        lock(&hub).keys = Some((1, keys.clone()));
        Watcher::new(ports.clone(), hub, WATCH_EVERY)
    }

    fn listening(midi: &MidiIn, names: &[&str]) {
        until(&format!("listening to {names:?}"), || {
            let mut listening = midi.listening();
            listening.sort();
            let mut names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            names.sort();
            listening == names
        });
    }

    #[test]
    fn a_message_is_a_key_struck_or_let_go_the_pedal_or_nothing() {
        assert_eq!(read(&[0x90, 60, 100]), Some(Message::Key(60, 100)));
        // Any channel, and a note on at velocity 0 is a release.
        assert_eq!(read(&[0x93, 61, 0]), Some(Message::Key(61, 0)));
        assert_eq!(read(&[0x85, 62, 64]), Some(Message::Key(62, 0)));
        assert_eq!(read(&[0xB0, 64, 127]), Some(Message::Pedal(127)));
        assert_eq!(read(&[0xB2, 64, 30]), Some(Message::Pedal(30)));
        // Another controller (modulation), active sensing, a cut message: nothing.
        assert_eq!(read(&[0xB0, 1, 127]), None);
        assert_eq!(read(&[0xFE]), None);
        assert_eq!(read(&[0x90, 60]), None);
    }

    #[test]
    fn the_pedal_is_its_own_event_down_while_any_keyboard_holds_it() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[KEYSTATION, VMPK]);
        let before = Instant::now();
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(VMPK, &[0xB0, 64, 127]);
        // The other keyboard holds it still.
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        ports.send_from(VMPK, &[0xB0, 64, 0]);
        // Never up in between: told again, from the one that holds it now.
        assert_eq!(keys.pedals(), [127, 127, 0]);
        let from: Vec<String> = keys.1.lock().unwrap().iter().map(|p| p.1.clone()).collect();
        assert_eq!(from, [KEYSTATION, VMPK, VMPK]);
        assert!(keys.1.lock().unwrap()[0].0.at >= before);
        // Not among the keys.
        assert!(keys.keys().is_empty());
    }

    #[test]
    fn a_pedal_held_already_is_told_to_what_is_attached() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 90]);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        assert_eq!(keys.pedals(), [90]);
        assert_eq!(keys.1.lock().unwrap()[0].1, KEYSTATION);
        // Up, nothing is told.
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        let other = Arc::new(Recorder::default());
        let _other = midi.attach(other.clone());
        assert!(other.pedals().is_empty());
    }

    #[test]
    fn the_pedal_of_a_port_that_goes_is_let_up() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[KEYSTATION]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 100]);
        ports.unplug_input(KEYSTATION);
        until("the pedal up", || keys.pedals() == [100, 0]);
        let pedal = keys.1.lock().unwrap();
        assert_eq!(pedal[1].1, KEYSTATION, "from the port that went");
    }

    /// At the pace the app looks, counted rather than waited for.
    #[test]
    fn a_keyboard_plugged_back_within_a_second_lets_its_pedal_up_and_is_listened_to_again() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let keys = Arc::new(Recorder::default());
        let mut watcher = by_hand(&ports, &keys);
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0xB0, 64, 127]));
        // Right after a look, so that one a second later would find it back.
        ports.unplug_input(KEYSTATION);
        let away = Duration::from_millis(600);
        for _ in 0..away.as_millis() / WATCH_EVERY.as_millis() {
            watcher.look(None);
        }
        ports.plug_input(KEYSTATION, "40:0");
        watcher.look(None);
        assert_eq!(keys.pedals(), [127, 0]);
        assert_eq!(ports.input_connections(), 2, "connected to again");
    }

    #[test]
    fn every_port_is_listened_to_as_it_appears_and_again_after_it_was_unplugged() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        ports.plug_input(VMPK, "128:0");
        listening(&midi, &[KEYSTATION, VMPK]);
        ports.unplug_input(KEYSTATION);
        listening(&midi, &[VMPK]);
        assert_eq!(ports.listened(), [VMPK], "its connection is closed");
        ports.plug_input(KEYSTATION, "40:0");
        listening(&midi, &[KEYSTATION, VMPK]);
        assert_eq!(ports.input_connections(), 3);
    }

    #[test]
    fn it_says_whether_a_keyboard_is_listened_to() {
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let midi = start(&ports, None);
        assert!(!midi.listening_to_any());
        ports.plug_input(KEYSTATION, "40:0");
        until("a keyboard", || midi.listening_to_any());
        ports.unplug_input(KEYSTATION);
        until("none", || !midi.listening_to_any());
    }

    #[test]
    fn the_keys_come_with_the_instant_they_arrived() {
        let ports = Arc::new(FakePorts::new(&[], &[VMPK]));
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[VMPK]);
        let before = Instant::now();
        assert!(ports.send_from(VMPK, &[0x90, 60, 100]));
        let after = Instant::now();
        ports.send_from(VMPK, &[0xB0, 64, 127]);
        ports.send_from(VMPK, &[0x90, 60, 0]);
        // Let go of a key never struck here: nothing.
        ports.send_from(VMPK, &[0x80, 61, 0]);
        assert_eq!(keys.keys(), [(60, 100), (60, 0)]);
        let played = keys.0.lock().unwrap();
        let (first, from) = &played[0];
        assert!(before <= first.at && first.at <= after);
        assert!(played[1].0.at >= first.at);
        assert_eq!(from, VMPK);
    }

    #[test]
    fn a_key_held_on_two_keyboards_is_let_go_with_the_last() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[KEYSTATION, VMPK]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        ports.send_from(VMPK, &[0x90, 60, 80]);
        ports.send_from(KEYSTATION, &[0x80, 60, 0]);
        assert_eq!(keys.keys(), [(60, 100), (60, 80)]);
        ports.send_from(VMPK, &[0x80, 60, 0]);
        // On each: which of them is the output's own is not known here.
        assert_eq!(keys.keys()[2..], [(60, 0), (60, 0)]);
        let played = keys.0.lock().unwrap();
        let mut from: Vec<_> = played[2..].iter().map(|(_, from)| from.as_str()).collect();
        from.sort_unstable();
        assert_eq!(from, [KEYSTATION, VMPK]);
    }

    #[test]
    fn the_keys_held_on_a_port_that_goes_are_let_go() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[KEYSTATION]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        ports.send_from(KEYSTATION, &[0x90, 64, 100]);
        ports.unplug_input(KEYSTATION);
        until("the keys let go", || keys.keys().len() == 4);
        let mut released = keys.keys()[2..].to_vec();
        released.sort();
        assert_eq!(released, [(60, 0), (64, 0)]);
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_a_port_that_is_gone() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        ports.cannot_look();
        ports.unplug_input(KEYSTATION);
        looked(&ports, 3);
        assert_eq!(midi.listening(), [KEYSTATION]);
        ports.can_look();
        listening(&midi, &[]);
    }

    #[test]
    fn only_the_port_chosen_is_listened_to_and_the_choice_changes_at_once() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        // As the settings keep it: without ALSA's numbers.
        let midi = start(&ports, Some("VMPK Output:out"));
        listening(&midi, &[VMPK]);
        midi.choose(None);
        listening(&midi, &[KEYSTATION, VMPK]);
        midi.choose(Some("Digital Piano".into()));
        listening(&midi, &[]);
        ports.plug_input("Digital Piano:Digital Piano MIDI 1 24:0", "24:0");
        // The settings keep the name past ALSA's numbers; a port is found by it.
        midi.choose(Some("Digital Piano:Digital Piano MIDI 1".into()));
        listening(&midi, &["Digital Piano:Digital Piano MIDI 1 24:0"]);
    }

    /// A keyboard back at the same address between two looks leaves a connection that is dead and
    /// looks alive: the player chooses the port again, the one chosen already.
    #[test]
    fn choosing_the_same_port_again_connects_to_it_afresh() {
        for choice in [Some("Keystation 49:Keystation 49 MIDI 1"), None] {
            let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
            let midi = start(&ports, choice);
            let keys = Arc::new(Recorder::default());
            let _attached = midi.attach(keys.clone());
            listening(&midi, &[KEYSTATION]);
            ports.send_from(KEYSTATION, &[0x90, 60, 100]);
            ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
            ports.replug_input_unseen(KEYSTATION);
            looked(&ports, 3);
            assert!(!ports.send_from(KEYSTATION, &[0x90, 62, 100]), "dead");

            midi.choose(choice.map(str::to_owned));
            until("the keyboard heard again", || {
                ports.send_from(KEYSTATION, &[0x90, 64, 100])
            });
            // What was held on the dead connection is let go.
            assert_eq!(keys.keys(), [(60, 100), (60, 0), (64, 100)]);
            assert_eq!(keys.pedals(), [127, 0]);
            // Once for the choice, not at each look.
            looked(&ports, 3);
            assert_eq!(ports.input_connections(), 2);
        }
    }

    #[test]
    fn a_port_chosen_while_the_list_cannot_be_read_is_connected_to_once_it_can() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        ports.cannot_look();
        midi.choose(None);
        looked(&ports, 3);
        // Not knowing what is there, what works is kept.
        assert!(ports.send_from(KEYSTATION, &[0x90, 60, 100]));
        assert_eq!(ports.input_connections(), 1);
        ports.can_look();
        until("connected to afresh", || ports.input_connections() == 2);
    }

    /// The port is listed all along and the player does nothing more.
    #[test]
    fn a_reconnection_that_fails_once_succeeds_at_a_later_look() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let keys = Arc::new(Recorder::default());
        let mut watcher = by_hand(&ports, &keys);
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0x90, 60, 100]));
        ports.replug_input_unseen(KEYSTATION);
        ports.refuse_inputs(true);
        watcher.start_afresh();
        watcher.look(None);
        assert_eq!(ports.input_connections(), 2);
        assert!(ports.listened().is_empty(), "the try failed");
        assert_eq!(keys.keys(), [(60, 100), (60, 0)]);

        ports.refuse_inputs(false);
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0x90, 62, 100]));
        assert_eq!(keys.keys()[2..], [(62, 100)]);
        // Connected to, it is not tried any more.
        for _ in 0..10 {
            watcher.look(None);
        }
        assert_eq!(ports.input_connections(), 3);
    }

    /// One keyboard is plugged back and cannot be connected to at first; the other is held all
    /// along.
    #[test]
    fn a_keyboard_that_fails_to_reconnect_leaves_the_other_as_it_is() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let keys = Arc::new(Recorder::default());
        let mut watcher = by_hand(&ports, &keys);
        watcher.look(None);
        // A key of its own, and one the other holds too.
        assert!(ports.send_from(KEYSTATION, &[0x90, 60, 100]));
        assert!(ports.send_from(KEYSTATION, &[0x90, 64, 100]));
        assert!(ports.send_from(VMPK, &[0x90, 64, 80]));
        assert!(ports.send_from(VMPK, &[0xB0, 64, 127]));

        ports.unplug_input(KEYSTATION);
        watcher.look(None);
        ports.plug_input(KEYSTATION, "40:0");
        ports.refuse_input(Some(KEYSTATION));
        // Two tries, both failed.
        watcher.look(None);
        watcher.look(None);
        assert_eq!(ports.input_connections(), 4);
        assert_eq!(ports.listened(), [VMPK]);
        let before = [(60, 100), (64, 100), (64, 80), (60, 0)];
        assert_eq!(keys.keys(), before, "only the key no one holds is let go");
        assert_eq!(keys.pedals(), [127]);
        // The other is heard, and what it held is still its own to let go.
        assert!(ports.send_from(VMPK, &[0x90, 67, 90]));
        assert!(ports.send_from(VMPK, &[0x80, 64, 0]));
        // And let go for the one that went too, which had struck it.
        assert_eq!(keys.keys()[4..], [(67, 90), (64, 0), (64, 0)]);

        ports.refuse_input(None);
        for _ in 0..2 {
            watcher.look(None);
        }
        assert!(ports.send_from(KEYSTATION, &[0x90, 62, 100]), "it is back");
        assert_eq!(keys.keys()[7..], [(62, 100)]);
        assert_eq!(ports.input_connections(), 5, "the other's was kept");
        assert_eq!(keys.pedals(), [127]);
        assert!(ports.send_from(VMPK, &[0xB0, 64, 0]));
        assert_eq!(keys.pedals(), [127, 0]);
    }

    #[test]
    fn a_try_that_panics_is_a_failed_try_and_lets_go_what_was_held() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let keys = Arc::new(Recorder::default());
        let mut watcher = by_hand(&ports, &keys);
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0x90, 60, 100]));
        ports.panic_inputs(true);
        watcher.start_afresh();
        watcher.look(None);
        assert_eq!(keys.keys(), [(60, 100), (60, 0)]);
        assert!(!lock(&watcher.hub).listening());
        ports.panic_inputs(false);
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0x90, 62, 100]));
    }

    /// The pedal may have gone up on the dead connection: kept down, it would hold every note.
    #[test]
    fn a_pedal_held_through_a_reconnection_counts_as_up_until_it_moves() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let keys = Arc::new(Recorder::default());
        let mut watcher = by_hand(&ports, &keys);
        watcher.look(None);
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        ports.replug_input_unseen(KEYSTATION);
        watcher.start_afresh();
        watcher.look(None);
        assert!(ports.send_from(KEYSTATION, &[0x90, 62, 100]));
        assert!(ports.send_from(KEYSTATION, &[0x80, 62, 0]));
        watcher.look(None);
        assert_eq!(keys.pedals(), [127, 0], "up, and not down again by itself");
        assert_eq!(keys.keys(), [(60, 100), (60, 0), (62, 100), (62, 0)]);
        // It moves: known again.
        assert!(ports.send_from(KEYSTATION, &[0xB0, 64, 90]));
        assert!(ports.send_from(KEYSTATION, &[0xB0, 64, 0]));
        assert_eq!(keys.pedals(), [127, 0, 90, 0]);
    }

    /// The ids of the inputs listened to, in order of id.
    fn listening_ids(ports: &FakePorts, ids: &[&str]) {
        until(&format!("listening to {ids:?}"), || {
            let mut listened = ports.listened_ids();
            listened.sort();
            listened == ids
        });
    }

    #[test]
    fn identical_keyboards_are_each_listened_to_and_the_choice_picks_one_of_them() {
        let first = "Twin Keys:Twin Keys MIDI 1 40:0";
        let second = "Twin Keys:Twin Keys MIDI 1 44:0";
        let ports = Arc::new(FakePorts::new(&[], &[]));
        ports.plug_input(first, "40:0");
        ports.plug_input(second, "44:0");
        let midi = start(&ports, None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening_ids(&ports, &["40:0", "44:0"]);
        // Each one's keys are its own.
        assert!(ports.send_from_id("44:0", &[0x90, 60, 100]));
        assert_eq!(keys.0.lock().unwrap()[0].1, second);

        // The second is chosen by its key, the first by the plain name an older file kept.
        midi.choose(Some("Twin Keys:Twin Keys MIDI 1 (2)".into()));
        listening_ids(&ports, &["44:0"]);
        midi.choose(Some("Twin Keys:Twin Keys MIDI 1".into()));
        listening_ids(&ports, &["40:0"]);
        midi.choose(Some("Twin Keys:Twin Keys MIDI 1 (2)".into()));
        listening_ids(&ports, &["44:0"]);

        // Unplugged and plugged back at another number, it is still the second.
        ports.unplug_input(second);
        listening_ids(&ports, &[]);
        ports.plug_input("Twin Keys:Twin Keys MIDI 1 52:0", "52:0");
        listening_ids(&ports, &["52:0"]);

        // A start with the choice kept listens to the same one.
        drop(midi);
        let restarted = start(&ports, Some("Twin Keys:Twin Keys MIDI 1 (2)"));
        listening_ids(&ports, &["52:0"]);
        drop(restarted);
    }

    #[test]
    fn gammes_own_ports_are_never_listened_to_and_midi_through_only_when_chosen() {
        let through = "Midi Through:Midi Through Port-0 14:0";
        let own = "Gamme:Gamme out 130:0";
        let ports = Arc::new(FakePorts::new(&[], &[through, own, VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[VMPK]);
        midi.choose(Some("Midi Through:Midi Through Port-0".into()));
        listening(&midi, &[through]);
        midi.choose(Some("Gamme:Gamme out".into()));
        listening(&midi, &[]);
    }

    #[test]
    fn a_port_that_cannot_be_connected_to_is_tried_less_and_less_often() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        ports.refuse_inputs(true);
        let mut watcher = by_hand(&ports, &Arc::default());
        let mut tried = Vec::new();
        for look in 1..=800 {
            let before = ports.input_connections();
            watcher.look(None);
            if ports.input_connections() > before {
                tried.push(look);
            }
        }
        assert_eq!(tried, [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 768]);
        // Plugged again, it is tried at once.
        ports.refuse_inputs(false);
        ports.unplug_input(KEYSTATION);
        watcher.look(None);
        ports.plug_input(KEYSTATION, "40:0");
        watcher.look(None);
        assert_eq!(ports.listened(), [KEYSTATION]);
    }

    /// Else the wait would be had for a moment at each try.
    #[test]
    fn a_port_being_tried_is_not_a_keyboard_listened_to() {
        let mut hub = Hub::default();
        let port = PortInfo {
            id: "40:0".into(),
            name: KEYSTATION.into(),
        };
        hub.opened(1, port);
        assert!(!hub.listening());
        hub.connected(1);
        assert!(hub.listening());
        hub.close(1, Instant::now());
        assert!(!hub.listening());
    }

    #[test]
    fn the_keys_go_only_to_what_is_attached_now() {
        let ports = Arc::new(FakePorts::new(&[], &[VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[VMPK]);
        let first = Arc::new(Recorder::default());
        let second = Arc::new(Recorder::default());
        let attached = midi.attach(first.clone());
        ports.send_from(VMPK, &[0x90, 60, 100]);
        let second_attached = midi.attach(second.clone());
        // The first one going does not take the second one's place away.
        drop(attached);
        ports.send_from(VMPK, &[0x80, 60, 0]);
        // Let go for the one that heard it struck, and once.
        assert_eq!(first.keys(), [(60, 100), (60, 0)]);
        assert!(second.keys().is_empty());
        ports.send_from(VMPK, &[0x90, 60, 90]);
        ports.send_from(VMPK, &[0x80, 60, 0]);
        assert_eq!(second.keys(), [(60, 90), (60, 0)]);
        drop(second_attached);
        ports.send_from(VMPK, &[0x90, 62, 100]);
        assert_eq!(second.keys().len(), 2);
    }

    /// The settings' calibration takes the keys from the piece, which has them back after it.
    #[test]
    fn what_is_held_as_the_keys_go_elsewhere_and_let_go_there_is_not_held_on_the_way_back() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        let calibration = midi.attach(Arc::new(Recorder::default()));
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        ports.send_from(KEYSTATION, &[0x80, 60, 0]);
        drop(calibration);
        let _back = midi.attach(piece.clone());
        assert_eq!(piece.pedals(), [127, 0], "the pedal is up");
        assert_eq!(piece.keys(), [(60, 100), (60, 0)], "the key is let go");
    }

    #[test]
    fn a_pedal_held_all_along_is_down_again_on_the_way_back_and_its_key_is_not() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        let calibration = midi.attach(Arc::new(Recorder::default()));
        drop(calibration);
        let _back = midi.attach(piece.clone());
        assert_eq!(piece.pedals(), [127, 0, 127]);
        ports.send_from(KEYSTATION, &[0x80, 60, 0]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        assert_eq!(piece.pedals(), [127, 0, 127, 0]);
        assert_eq!(piece.keys(), [(60, 100), (60, 0)], "let go once");
    }

    #[test]
    fn a_keyboard_unplugged_while_the_keys_are_elsewhere_leaves_nothing_held() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        let heard = Arc::new(Recorder::default());
        let calibration = midi.attach(heard.clone());
        ports.send_from(KEYSTATION, &[0x90, 62, 100]);
        ports.unplug_input(KEYSTATION);
        until("the pedal up", || heard.pedals() == [127, 0]);
        assert_eq!(heard.keys(), [(62, 100), (62, 0)], "its own key alone");
        drop(calibration);
        let _back = midi.attach(piece.clone());
        assert_eq!(piece.pedals(), [127, 0]);
        assert_eq!(piece.keys(), [(60, 100), (60, 0)]);
    }

    /// The help covers the piece without taking its keys.
    #[test]
    fn what_is_attached_again_keeps_the_keys_it_holds() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        let _back = midi.attach(piece.clone());
        assert_eq!(piece.keys(), [(60, 100)]);
        assert!(!piece.pedals().contains(&0));
        ports.send_from(KEYSTATION, &[0x80, 60, 0]);
        assert_eq!(piece.keys(), [(60, 100), (60, 0)]);
    }

    #[test]
    fn a_key_held_on_two_keyboards_is_let_go_on_each_as_the_keys_go_elsewhere() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION, VMPK]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0x90, 60, 100]);
        ports.send_from(VMPK, &[0x90, 60, 80]);
        let _other = midi.attach(Arc::new(Recorder::default()));
        let played = piece.0.lock().unwrap();
        let let_go = played.iter().filter(|(played, _)| played.velocity == 0);
        let mut from: Vec<_> = let_go.map(|(_, from)| from.as_str()).collect();
        from.sort_unstable();
        assert_eq!(from, [KEYSTATION, VMPK]);
    }

    const PIANO: &str = "Digital Piano MIDI 1 20:0";

    /// What is played goes to the MIDI output, as the play screen hands it on.
    struct ToPiano(MidiOut);

    impl Keys for ToPiano {
        fn played(&self, played: Played, from: &PortInfo) {
            Audio::live(&self.0, played.key, played.velocity, &from.id);
        }

        fn pedal(&self, pedal: Pedal, from: &PortInfo) {
            self.0.live_pedal(pedal.value, &from.id);
        }
    }

    /// The output piano open, which has keys and a pedal too, a keyboard of its own beside it, and
    /// the piece they play.
    struct Two {
        ports: Arc<FakePorts>,
        piece: Arc<ToPiano>,
        _output: Box<dyn Any>,
    }

    impl Two {
        fn new() -> Self {
            let ports = Arc::new(FakePorts::new(&[PIANO], &[KEYSTATION]));
            ports.plug_input(PIANO, "20:0");
            let fallback = Arc::new(Builtin::default());
            let midi = MidiOut::new(ports.clone(), "Digital Piano MIDI 1".into(), fallback);
            let timeline = Timeline::new(vec![], vec![0., 1_000.], 1_000.);
            let clock = Clock::new(1_000.);
            let lost = Arc::new(AtomicBool::new(false));
            let output = midi
                .open(Path::new(""), &timeline, &clock, &Hands::both(), &lost)
                .unwrap();
            Self {
                ports,
                piece: Arc::new(ToPiano(midi)),
                _output: output,
            }
        }

        /// MIDI in, listening to both.
        fn listened(&self) -> MidiIn {
            let midi = start(&self.ports, None);
            listening(&midi, &[KEYSTATION, PIANO]);
            midi
        }

        /// The watcher of both, each look the test's own, the keys going to the piece.
        fn by_hand(&self) -> Watcher {
            let hub = Arc::new(Mutex::new(Hub::default()));
            lock(&hub).keys = Some((1, self.piece.clone()));
            let mut watcher = Watcher::new(self.ports.clone(), hub, WATCH_EVERY);
            watcher.look(None);
            watcher
        }

        fn key(&self, name: &str, velocity: u8) {
            assert!(self.ports.send_from(name, &[0x90, 60, velocity]));
        }

        fn pedal(&self, name: &str, value: u8) {
            assert!(self.ports.send_from(name, &[0xB0, 64, value]));
        }

        /// The values of the pedal the piano was sent.
        fn pedals(&self) -> Vec<u8> {
            let sent = self.ports.sent();
            let pedals = sent.iter().filter(|m| m[..2] == [0xB0, 64]);
            pedals.map(|m| m[2]).collect()
        }
    }

    #[test]
    fn a_key_let_go_last_on_the_output_piano_ends_the_note_the_keyboard_sent_it() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.key(KEYSTATION, 100);
        two.key(PIANO, 80);
        two.key(KEYSTATION, 0);
        assert_eq!(two.ports.sent(), [[0x90, 60, 100]], "still held");
        two.key(PIANO, 0);
        assert_eq!(two.ports.sent(), [[0x90, 60, 100], [0x80, 60, 0]]);
    }

    #[test]
    fn a_key_let_go_last_on_the_output_piano_ends_the_note_of_a_keyboard_that_went() {
        let two = Two::new();
        let mut watcher = two.by_hand();
        two.key(KEYSTATION, 100);
        two.key(PIANO, 80);
        two.ports.unplug_input(KEYSTATION);
        watcher.look(None);
        assert_eq!(two.ports.sent(), [[0x90, 60, 100]], "still held");
        two.key(PIANO, 0);
        assert_eq!(two.ports.sent(), [[0x90, 60, 100], [0x80, 60, 0]]);
    }

    #[test]
    fn a_key_the_output_piano_holds_alone_ends_as_the_keys_go_elsewhere() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.key(KEYSTATION, 100);
        two.key(PIANO, 80);
        two.key(KEYSTATION, 0);
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(two.ports.sent(), [[0x90, 60, 100], [0x80, 60, 0]]);
    }

    #[test]
    fn a_key_of_a_keyboard_that_went_ends_as_the_keys_go_elsewhere() {
        let two = Two::new();
        let mut watcher = two.by_hand();
        two.key(KEYSTATION, 100);
        two.key(PIANO, 80);
        two.ports.unplug_input(KEYSTATION);
        watcher.look(None);
        lock(&watcher.hub).hand_over(Instant::now());
        assert_eq!(two.ports.sent(), [[0x90, 60, 100], [0x80, 60, 0]]);
    }

    #[test]
    fn the_output_pianos_pedal_is_not_told_up_while_it_is_down_as_the_keys_go_elsewhere() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.pedal(KEYSTATION, 100);
        two.pedal(PIANO, 100);
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(two.pedals(), [100], "both are down");
        two.pedal(KEYSTATION, 0);
        assert_eq!(two.pedals(), [100], "its own is down");
        two.pedal(PIANO, 0);
        assert_eq!(two.pedals(), [100, 0]);
        // The piece hears no more of it.
        two.pedal(KEYSTATION, 90);
        assert_eq!(two.pedals(), [100, 0]);
    }

    #[test]
    fn the_output_pianos_pedal_alone_still_down_is_not_told_up_as_the_keys_go_elsewhere() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.pedal(KEYSTATION, 100);
        two.pedal(PIANO, 100);
        two.pedal(KEYSTATION, 0);
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(two.pedals(), [100], "its own is down");
        two.pedal(PIANO, 0);
        assert_eq!(two.pedals(), [100, 0]);
    }

    #[test]
    fn the_keyboards_pedal_alone_still_down_is_let_up_as_the_keys_go_elsewhere() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.pedal(KEYSTATION, 100);
        two.pedal(PIANO, 100);
        two.pedal(PIANO, 0);
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(two.pedals(), [100, 0]);
    }

    #[test]
    fn the_output_pianos_pedal_is_not_told_up_as_the_keys_come_back_and_go_again() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.pedal(KEYSTATION, 100);
        two.pedal(PIANO, 100);
        let other = midi.attach(Arc::new(Recorder::default()));
        two.pedal(KEYSTATION, 0);
        drop(other);
        let _back = midi.attach(two.piece.clone());
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(two.pedals(), [100], "its own is down");
        two.pedal(PIANO, 0);
        assert_eq!(two.pedals(), [100, 0]);
    }

    #[test]
    fn each_page_the_keys_left_with_two_pedals_down_is_told_they_are_up_unless_it_is_gone() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION, VMPK]);
        let pages: [Arc<Recorder>; 4] = Default::default();
        let _first = midi.attach(pages[0].clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 100]);
        ports.send_from(VMPK, &[0xB0, 64, 90]);
        let _second = midi.attach(pages[1].clone());
        let third = midi.attach(pages[2].clone());
        let _fourth = midi.attach(pages[3].clone());
        drop(third);
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        ports.send_from(VMPK, &[0xB0, 64, 0]);
        assert_eq!(pages[2].pedals(), [100], "gone");
        assert_eq!(pages[0].pedals(), [100, 0]);
        assert_eq!(pages[1].pedals(), [100, 0]);
        assert_eq!(pages[3].pedals(), [100, 90, 0]);
    }

    #[test]
    fn the_keyboards_pedal_is_not_sent_for_a_page_the_keys_left() {
        let two = Two::new();
        let midi = two.listened();
        let _piece = midi.attach(two.piece.clone());
        two.pedal(PIANO, 100);
        two.pedal(KEYSTATION, 100);
        let _other = midi.attach(Arc::new(Recorder::default()));
        two.pedal(PIANO, 0);
        assert!(two.pedals().is_empty(), "{:?}", two.pedals());
        two.pedal(KEYSTATION, 0);
        assert!(two.pedals().iter().all(|value| *value == 0));
    }

    #[test]
    fn a_pedal_that_rests_above_zero_is_told_up_to_the_page_the_keys_left() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION, VMPK]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 100]);
        ports.send_from(VMPK, &[0xB0, 64, 100]);
        let _other = midi.attach(Arc::new(Recorder::default()));
        ports.send_from(VMPK, &[0xB0, 64, 0]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 20]);
        assert_eq!(piece.pedals(), [100, 0]);
    }

    #[test]
    fn two_pedals_down_before_do_not_keep_one_down_as_the_keys_go_elsewhere() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION, VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[KEYSTATION, VMPK]);
        let piece = Arc::new(Recorder::default());
        let _piece = midi.attach(piece.clone());
        ports.send_from(KEYSTATION, &[0xB0, 64, 100]);
        ports.send_from(VMPK, &[0xB0, 64, 90]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 0]);
        ports.send_from(VMPK, &[0xB0, 64, 0]);
        ports.send_from(VMPK, &[0xB0, 64, 80]);
        let _other = midi.attach(Arc::new(Recorder::default()));
        assert_eq!(piece.pedals(), [100, 90, 0, 80, 0]);
    }

    #[test]
    fn midi_in_going_lets_go_of_its_ports() {
        let ports = Arc::new(FakePorts::new(&[], &[VMPK]));
        let midi = start(&ports, None);
        listening(&midi, &[VMPK]);
        drop(midi);
        assert!(ports.listened().is_empty());
    }
}
