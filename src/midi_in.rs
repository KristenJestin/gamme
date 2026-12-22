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
//! connected to is not tried again until it is unplugged or the choice changes: trying at each
//! look would make a client at each look.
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
//! the keys held on a port that goes, and its pedal, are let go then.
//!
//! Known limits, both from looking at the list rather than being told:
//! - a port unplugged is seen at the next look, so its keys and its pedal are let go up to a
//!   fifth of a second late;
//! - a keyboard unplugged and plugged back between two looks, at the same address (ALSA often
//!   gives it the same "client:port" again) and so the same name, looks as if it never went: the
//!   connection kept is the old one, whose subscription went with the old port. The keyboard stays
//!   silent, and its keys and pedal held if they were down, until it is unplugged for longer than a
//!   look or a port is chosen, the same one included ([`MidiIn::choose`]). The looks are close
//!   enough together that a replug by hand should not be that quick.
//!
//! ALSA announces the ports that come and go (its System Announce port); listening to it would
//! end both, but `midir` does not expose it.
//!
//! Gamme's own ports (its MIDI out) are never listened to, and "Midi Through" only when it is
//! chosen: it echoes what other software sends it, and the piece itself when it is the output.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::midi_out::{self, OnMessage, PEDAL_DOWN, PortInfo, Ports, WATCH_EVERY};

/// The client ALSA's loopback port belongs to.
const THROUGH: &str = "Midi Through";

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
    /// A key played on the input port `from`. Called on MIDI's threads, never the window's, one
    /// at a time: it must not wait for the window.
    fn played(&self, played: Played, from: &PortInfo);
    /// The pedal moved, or is held by another port than it was: `from` is the port that holds it,
    /// or the last one to let it up; as [`Keys::played`].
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
fn wanted<'a>(list: &'a [PortInfo], choice: Option<&str>) -> Vec<&'a PortInfo> {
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

/// An open connection, as the hub knows it.
struct Listened {
    serial: u64,
    port: PortInfo,
    /// The keys held on it, and its pedal.
    held: [bool; 128],
    pedal: u8,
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

/// The keys held on each connection, and where they go.
struct Hub {
    keys: Option<(u64, Arc<dyn Keys>)>,
    connections: Vec<Listened>,
    /// On how many connections each key is held.
    count: [u8; 128],
    /// The pedal as it was handed on last: its holder's (see [`holding`]).
    pedal: u8,
    /// The connection it was handed on from, by its serial; none while it is up.
    holder: Option<u64>,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            keys: None,
            connections: Vec::new(),
            count: [0; 128],
            pedal: 0,
            holder: None,
        }
    }
}

impl Hub {
    fn opened(&mut self, serial: u64, port: PortInfo) {
        self.connections.push(Listened {
            serial,
            port,
            held: [false; 128],
            pedal: 0,
        });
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
        let Listened { port, held, .. } = &mut self.connections[index];
        let at_key = usize::from(key);
        let count = &mut self.count[at_key];
        if velocity > 0 {
            if !std::mem::replace(&mut held[at_key], true) {
                *count = count.saturating_add(1);
            }
        } else {
            // Not struck here (struck before Gamme listened): nothing to let go.
            if !std::mem::take(&mut held[at_key]) {
                return;
            }
            *count = count.saturating_sub(1);
            // Another keyboard holds it.
            if *count > 0 {
                return;
            }
        }
        if let Some((_, keys)) = &self.keys {
            keys.played(Played { key, velocity, at }, port);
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
        self.pedal = value;
        self.holder = holder;
        if let Some((_, keys)) = &self.keys {
            keys.pedal(Pedal { value, at }, holding.map_or(moved, |c| &c.port));
        }
    }

    /// The connection `serial` is closed: the keys held on it, and its pedal, are let go.
    fn close(&mut self, serial: u64, at: Instant) {
        let Some(index) = self.connections.iter().position(|c| c.serial == serial) else {
            return;
        };
        let Listened { port, held, .. } = self.connections.remove(index);
        for key in 0..128u8 {
            let at_key = usize::from(key);
            if !held[at_key] {
                continue;
            }
            self.count[at_key] = self.count[at_key].saturating_sub(1);
            if self.count[at_key] == 0
                && let Some((_, keys)) = &self.keys
            {
                keys.played(
                    Played {
                        key,
                        velocity: 0,
                        at,
                    },
                    &port,
                );
            }
        }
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
        #[cfg(test)]
        let listening = Arc::new(Mutex::new(Vec::new()));
        let watcher = Watcher {
            ports,
            hub: hub.clone(),
            every,
            connections: Vec::new(),
            refused: Vec::new(),
            afresh: false,
            serials: 0,
            #[cfg(test)]
            listening: listening.clone(),
        };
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

    /// The keys go to `keys` until what comes back is dropped, or another is attached.
    pub fn attach(&self, keys: Arc<dyn Keys>) -> Attached {
        let id = self.0.attachments.fetch_add(1, Relaxed) + 1;
        let mut hub = lock(&self.0.hub);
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
        !lock(&self.0.hub).connections.is_empty()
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
    }
}

struct Connection {
    port: PortInfo,
    serial: u64,
    /// Dropped, the port is not listened to any more.
    link: Box<dyn Send>,
}

/// The thread that watches the ports.
struct Watcher {
    ports: Arc<dyn Ports>,
    hub: Arc<Mutex<Hub>>,
    every: Duration,
    connections: Vec<Connection>,
    /// The ports that could not be connected to, not tried again while they are listed.
    refused: Vec<PortInfo>,
    /// A port was just chosen: the next list that can be read keeps no connection.
    afresh: bool,
    serials: u64,
    #[cfg(test)]
    listening: Arc<Mutex<Vec<PortInfo>>>,
}

impl Watcher {
    fn run(mut self, mut choice: Option<String>, woken: &Receiver<Wake>) {
        loop {
            self.look(choice.as_deref());
            match woken.recv_timeout(self.every) {
                Ok(Wake::Choose(chosen)) => {
                    choice = chosen;
                    // A new choice tries every port again.
                    self.refused.clear();
                    self.afresh = true;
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

    /// Lists the ports, lets go of those gone or not wanted, connects those new.
    fn look(&mut self, choice: Option<&str>) {
        let Some(list) = self.ports.input_list() else {
            return;
        };
        self.refused.retain(|port| list.contains(port));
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
            let known = self.connections.iter().any(|c| &c.port == port);
            if known || self.refused.contains(port) {
                continue;
            }
            match self.connect(port) {
                Ok(connection) => self.connections.push(connection),
                Err(error) => {
                    eprintln!("gamme: MIDI in: {error}");
                    self.refused.push(port.clone());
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
        match self.ports.connect_input(port, on_message) {
            Ok(link) => Ok(Connection {
                port: port.clone(),
                serial,
                link,
            }),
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
    use super::*;
    use crate::midi_out::testing::FakePorts;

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

    /// At the pace the app looks, not the tests'.
    #[test]
    fn a_keyboard_plugged_back_within_a_second_lets_its_pedal_up_and_is_listened_to_again() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        let midi = MidiIn::start(ports.clone(), || None);
        let keys = Arc::new(Recorder::default());
        let _attached = midi.attach(keys.clone());
        listening(&midi, &[KEYSTATION]);
        ports.send_from(KEYSTATION, &[0xB0, 64, 127]);
        // Right after a look, so that one a second later would find it back.
        looked(&ports, 1);
        ports.unplug_input(KEYSTATION);
        std::thread::sleep(Duration::from_millis(600));
        ports.plug_input(KEYSTATION, "40:0");
        looked(&ports, 2);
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
        assert_eq!(keys.keys()[2..], [(60, 0)]);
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
    fn a_port_that_cannot_be_connected_to_is_not_tried_at_each_look() {
        let ports = Arc::new(FakePorts::new(&[], &[KEYSTATION]));
        ports.refuse_inputs(true);
        let midi = start(&ports, None);
        until("a try", || ports.input_connections() == 1);
        looked(&ports, 3);
        assert_eq!(ports.input_connections(), 1);
        // Plugged again, it is tried again.
        ports.refuse_inputs(false);
        ports.unplug_input(KEYSTATION);
        // A whole look sees it gone.
        looked(&ports, 2);
        ports.plug_input(KEYSTATION, "40:0");
        listening(&midi, &[KEYSTATION]);
        assert_eq!(ports.input_connections(), 2);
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
        assert_eq!(first.keys(), [(60, 100)]);
        assert_eq!(second.keys(), [(60, 0)]);
        drop(second_attached);
        ports.send_from(VMPK, &[0x90, 62, 100]);
        assert_eq!(second.keys().len(), 1);
    }

    /// Temporary: what the looks cost, on simulated ports.
    #[test]
    #[ignore = "a measure, alone in its process"]
    fn measure_the_looks() {
        use crate::clock::Clock;
        use crate::midi_out::{MidiOut, key};
        use crate::piano::Hands;
        use crate::player::{Audio, Builtin};
        use crate::timeline::Timeline;

        /// The CPU time of every thread of the process, in nanoseconds.
        fn cpu() -> u64 {
            std::fs::read_dir("/proc/self/task")
                .unwrap()
                .filter_map(|task| {
                    let stat = std::fs::read_to_string(task.ok()?.path().join("schedstat"));
                    stat.ok()?.split(' ').next()?.parse::<u64>().ok()
                })
                .sum()
        }
        fn looks(what: &str, look: impl Fn()) {
            const LOOKS: u32 = 5_000;
            let (from, started) = (cpu(), Instant::now());
            for _ in 0..LOOKS {
                look();
            }
            let (cpu, wall) = ((cpu() - from) / u64::from(LOOKS), started.elapsed() / LOOKS);
            println!("MEASURE {what}: {cpu} ns of CPU, {wall:?} a look");
        }
        fn idle(what: &str) {
            std::thread::sleep(Duration::from_secs(2));
            let (from, started) = (cpu(), Instant::now());
            std::thread::sleep(Duration::from_secs(20));
            let (cpu, wall) = (cpu() - from, started.elapsed());
            let percent = cpu as f64 / wall.as_nanos() as f64 * 100.;
            println!("MEASURE {what}: {cpu} ns of CPU in {wall:?}, {percent:.4} % of a core");
        }

        let names: Vec<String> = (0..5).map(|n| format!("Keys {n} {}:0", 40 + n)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let alsa = Arc::new(FakePorts::new(&names, &names));
        let inputs = alsa.input_list().expect("a sequencer");
        let outputs = alsa.outputs();
        println!("MEASURE {} inputs, {} outputs", inputs.len(), outputs.len());
        looks("the inputs listed", || drop(alsa.input_list()));
        let output = outputs.last().expect("an output");
        looks("the output looked for", || {
            assert_eq!(alsa.present(output), Some(true));
        });

        idle("nothing watched");
        let slow = MidiIn::watching(alsa.clone(), || None, Duration::from_secs(1));
        idle("MIDI in, once a second");
        drop(slow);
        let midi = MidiIn::start(alsa.clone(), || None);
        idle("MIDI in, five times a second");
        println!("MEASURE {} inputs connected", midi.listening().len());
        let out = MidiOut::new(alsa, key(&output.name), Arc::new(Builtin::default()));
        let timeline = Timeline::new(Vec::new(), vec![0.], 1_000.);
        let clock = Clock::new(timeline.duration_ms());
        let lost = Arc::default();
        let nowhere = std::path::Path::new("");
        let _open = out.open(nowhere, &timeline, &clock, &Hands::both(), &lost);
        assert!(_open.is_ok());
        idle("MIDI in and a paused piece on a MIDI output");
        assert!(!lost.load(Relaxed));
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
