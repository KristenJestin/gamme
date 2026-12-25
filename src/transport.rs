//! The transport of a piece: play and pause, seek by measure, speed, practice (the hands the
//! player plays, the wait, the A–B loop: `practice.rs`), and what the built-in piano is doing
//! (its SoundFont's download, with its progress). It draws nothing: the play screen shows what it
//! says (`play_view.rs`), and asks it what the player asks.
//!
//! It holds the [`Player`], and moves its clock by the wall clock while the piano does not
//! (`wall_clock.rs`): a piece played before its SoundFont is there, or with no audio output,
//! goes on in silence. A change of the hands, of the wait or of the speed is said ([`Chosen`]), for the play
//! screen to keep it with the piece.
//!
//! With no keyboard, or while the player hears his part first, that part is played for him
//! (`practice.rs`): there is no judge, so nothing is marked, counted nor kept, and a step of the ladder
//! stops at the end of its part. A keyboard unplugged pauses what was played on it; one plugged in
//! while a part is heard changes nothing of it until it stops.
//!
//! It holds the judge of the run too (`judge.rs`): each key from MIDI in goes to it with the
//! instant it arrived, and each tick tells it time moved on. Hands changed, the run starts again.
//! What the judge says is counted (`tally.rs`), the guide's steps one after the other,
//! and flashed (`flash.rs`: drawn by the play screen on the notes and the keys). How long the right keys
//! are held is followed here too (`hold.rs`): it adds a bonus to what is counted, and tells the judge nothing.
//!
//! When a run ends at the end of the piece, its end (`run_end.rs`) is made here, for the play
//! screen to show over the piece (and to keep with it: [`Ended`]): what it says, its stars, its
//! Rework. Whether the falling notes
//! were shown during the run, on a pause too (the aid, which the third star asks to be gone), is
//! followed here too, the play screen saying what it shows.
//!
//! A run the practice ladder leads (`rail.rs`) has no end and earns no star.
//!
//! Started by the player ([`Transport::begin`]), what does not wait for him comes two beats later, for his
//! hands to be on the keys. Nothing else has them: going on after a pause, the next round, what is heard first.
//! They are no time played: the clock stands at the first bar until they are over (`clock.rs`).
//!
//! While bars are repeated, the rounds without a mistake are counted (`rounds.rs`). Rework is an exercise
//! ([`Transport::rework`]): once it is learned it pauses, and leaving it comes back to the end it was
//! started from ([`Transport::leave_exercise`]), what the player had chosen before it given back.
//! [`Transport::whole_piece`] is the way out of anything else than the whole piece.
//!
//! What the player repeats himself (`repeat.rs`) is edited while it plays ([`Transport::edit`]): the music
//! goes on where it is while its bar is still repeated, else from the next passage, and the rounds are
//! counted again: one begun in its middle is none. It pauses once it is
//! learned, or after the rounds he asked for, a little before the clock comes round, for no note of one
//! more round to be heard; or goes on until he stops it.
//!
//! One passage repeated changes into the next here (`passage_change.rs`): the clock and the sound go on, and
//! the judge is told which keys were struck meanwhile.
//!
//! All of what is played of a piece of the library, and what the judge says of it, is told to its
//! recorder ([`Transport::record`], `sessions.rs`), which never makes the window wait.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::clock::{Clock, Spans, Wait, one_wrap};
use crate::coach::Drive;
use crate::daily;
use crate::events::{Bars, What};
use crate::flash::{self, Flashes};
use crate::hold::{self, Holds};
use crate::judge::{Grade, Judgement, Live, PlayedBy};
use crate::midi_in::{MidiIn, Played};
use crate::passage_change::{Change, Watch};
use crate::player::{Player, Sound};
use crate::practice::{self, Choice, Chosen, Playing, Practice};
use crate::progress::OneHand;
use crate::repeat::{Count, Goal, Passages, Repeat};
use crate::rounds::Rounds;
use crate::run_end::{self, Summary};
use crate::sessions::{self, Recorder};
use crate::soundfont::Stage;
use crate::tally::Tally;
use crate::timeline::{PartHand, Timeline};
use crate::wall_clock::WallClock;

/// How often the view looks at the clock while something moves.
const REFRESH: Duration = Duration::from_millis(33);

/// How long before the end of a part played for the player it is stopped, in real time: a little more
/// than a tick, so that the loop never comes round to its first note.
const PART_END_MS: f64 = 40.;

/// How many beats go by before what he starts.
const BEATS_BEFORE: f64 = 2.;

/// How long the app waits for the output to close when it quits.
const QUIT_WAIT: Duration = Duration::from_millis(500);

/// The speeds Rework slows to, among those offered (`play_view.rs`): from full speed it goes to half, not to 75 %.
const REWORK_SPEEDS: [u32; 2] = [25, 50];

/// The end of the run that ended last, and whether it is shown.
struct End {
    summary: Summary,
    /// Its judge's run: one more, and another run started.
    run: u64,
    shown: bool,
}

pub struct Transport {
    /// Keeps what is played, note by note; none for a file that is no piece of the library. Before the
    /// player, which takes its time to close: what is left to write is written meanwhile.
    recorder: Option<Recorder>,
    player: Player,
    /// Each measure's name as the score prints it, in the order of play; empty for a piece with
    /// no score, whose measures are counted.
    names: Vec<SharedString>,
    practice: Practice,
    /// The hands, the wait and the speed as the player set them for the piece, whatever is played: what is
    /// may be lent to him.
    own: Choice,
    /// Whether a keyboard is listened to is looked at here, for the wait.
    midi_in: MidiIn,
    wall: WallClock,
    /// What the player said last about its output (it was replaced), kept on screen.
    notice: Option<String>,
    /// The judge of the run; none while the player listens.
    judge: Option<Live>,
    /// The hand it judges, when the piece had notes for the other too as it was made: the parts may have
    /// been given to other hands since.
    hand: Option<OneHand>,
    /// Paused for something shown over the piece, or in its place: only the player plays it again.
    resting: bool,
    /// How many judges there were: the runs of each count from 0.
    judges: u64,
    /// The clock's counter of passes as it was last seen, while a part is played for the player.
    part_pass: Option<u32>,
    /// What the judge said, counted.
    tally: Tally,
    /// The right keys still down, and the bonus there was before the first of them.
    holds: Holds,
    held_from: u64,
    /// The judge's run the tally counts, and whether it is one of the guide's.
    tally_run: u64,
    tally_guided: bool,
    /// What the guide's runs before it earned, and what of it was there as the step started.
    banked: Counted,
    step_from: u64,
    /// What the judge said, shown.
    flashes: flash::Shared,
    /// What the settings measured, taken away from each key.
    latency_ms: f64,
    /// Whether the piece has a score: a MIDI file has none.
    engraved: bool,
    /// Whether the play screen shows the falling notes, whatever their strength.
    aid: bool,
    /// Whether they were shown since the judge's run [`Transport::aided_run`] began.
    aided: bool,
    /// Whether that run began: it played, be it paused since.
    begun: bool,
    aided_run: u64,
    end: Option<End>,
    /// The rounds of the bars repeated, as last looked at; none where nothing goes round or is judged.
    rounds: Option<Rounds>,
    /// How many rounds of his repeat were played, mistakes or not.
    count: Count,
    /// What the exercise or the repeat under way earned, once it is over: paused, until the player says
    /// what comes next.
    learned: Option<Counted>,
    /// When the last round asked for was stopped, a little before its end: its last notes can still be
    /// struck.
    stopped: Option<Instant>,
    /// The exercise or the repeat that is over, to be announced, and its last pass: its last notes can
    /// still be struck.
    repeated: Option<(What, u32)>,
    /// The hands the piece was heard with, to its end, with no keyboard: said until it plays again.
    heard: Option<Playing>,
    /// The step the ladder plays, or played last, as it is recorded.
    step: Option<sessions::Step>,
    /// The passages as they follow each other.
    passages: Watch,
    /// What the ladder played last, and how many times that was another step.
    driven: Option<Drive>,
    steps: u64,
    /// Where the clock stood at the last look, if it played.
    stood_ms: Option<f64>,
    _refresh: Task<()>,
}

/// The sessions not all written yet, each closed once it is: they outlive the piece, and the app
/// quitting waits for them.
#[derive(Default)]
struct Unwritten(Vec<async_channel::Receiver<()>>);

impl Global for Unwritten {}

/// What is closed once each session recorded until now is over and all of it is written.
#[cfg(test)]
pub fn unwritten(cx: &App) -> Vec<async_channel::Receiver<()>> {
    let left = cx.try_global::<Unwritten>();
    left.map(|left| left.0.clone()).unwrap_or_default()
}

/// A run ended and its end was made: said once, for the play screen to keep it with the piece
/// (`progress.rs`), as the recorder says it, and to be announced; and the hand it was played with, when it
/// was one of two.
pub struct Ended(
    pub Summary,
    pub sessions::Over,
    pub What,
    pub Option<OneHand>,
);

/// What the player just chose for himself. Alone: the rest of what is played may be lent to him.
impl EventEmitter<Chosen> for Transport {}
impl EventEmitter<Ended> for Transport {}

impl Transport {
    /// `practice` is put on the player at once; `latency_ms` is the settings'; `engraved` whether
    /// the piece has a score.
    pub fn new(
        player: Player,
        names: Vec<SharedString>,
        mut practice: Practice,
        midi_in: MidiIn,
        latency_ms: i32,
        engraved: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        practice.begin(&player);
        practice.set_keyboard(midi_in.listening_to_any(), &player);
        practice.apply(&player);
        let refresh = cx.spawn(async move |this, cx| {
            let mut played = false;
            loop {
                cx.background_executor().timer(REFRESH).await;
                let alive = this
                    .update(cx, |this, cx| {
                        let sound = this.player.sound();
                        // Said once by the player (the output was replaced), kept on screen.
                        if let Some(notice) = this.player.notice() {
                            this.notice = Some(notice);
                            cx.notify();
                        }
                        // The executor's clock: the tests' windows have one of their own, or the
                        // piece would move there by what the machine took.
                        let now = cx.background_executor().now();
                        this.player.tick(&mut this.wall, now);
                        if this.look(cx) {
                            cx.notify();
                        }
                        // A keyboard plugged in or out: the wait can be had, or not.
                        let keyboard = this.midi_in.listening_to_any();
                        if keyboard != this.practice.keyboard() {
                            this.keyboard_changed(keyboard, cx);
                            cx.notify();
                        }
                        // Idle, nothing changes: no frame to draw. That it stopped is told too: at its
                        // end nothing else says so when nothing was judged.
                        let plays = this.player.wants_to_play();
                        let stopped = std::mem::replace(&mut played, plays) && !plays;
                        if plays || stopped || sound == Sound::Preparing {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        // The app quitting does not drop the entities: a MIDI output is closed here, its keys
        // let go, or a note would go on sounding on the piano after the window is gone.
        cx.on_app_quit(|this, _| {
            // First, to be written meanwhile ([`Transport::record`] waits for it).
            this.recorder = None;
            this.player.shutdown(QUIT_WAIT);
            async {}
        })
        .detach();
        if let Some(daily) = daily::current(cx) {
            cx.observe(&daily, |_, _, cx| cx.notify()).detach();
        }
        let latency_ms = f64::from(latency_ms);
        let judge = Live::new(
            &player.timeline,
            practice.judged(),
            latency_ms,
            &player.clock,
        );
        let hand = hand_of(judge.as_ref(), &player.timeline);
        Self {
            recorder: None,
            hand,
            player,
            names,
            own: practice.choice(),
            practice,
            midi_in,
            wall: WallClock::default(),
            notice: None,
            judge,
            resting: false,
            judges: 0,
            part_pass: None,
            tally: Tally::default(),
            holds: Holds::default(),
            held_from: 0,
            tally_run: 0,
            tally_guided: false,
            banked: Counted::default(),
            step_from: 0,
            flashes: Rc::new(RefCell::new(Flashes::default())),
            latency_ms,
            engraved,
            aid: true,
            aided: false,
            begun: false,
            aided_run: 0,
            end: None,
            rounds: None,
            count: Count::default(),
            learned: None,
            stopped: None,
            repeated: None,
            heard: None,
            step: None,
            passages: Watch::default(),
            driven: None,
            steps: 0,
            stood_ms: None,
            _refresh: refresh,
        }
    }

    /// Records what is played from now on. The bars' names are given to `about` here. The app quitting
    /// waits for what is left to write, for as long as GPUI lets it, though the piece may be gone: a
    /// window closed takes it along before the app quits.
    pub fn record(
        &mut self,
        store: sessions::Store,
        about: sessions::About,
        cx: &mut Context<Self>,
    ) {
        let bars = self.names().iter().map(ToString::to_string).collect();
        // Nothing to say where each bar is played once, nor when they are not the ones played.
        let repeats = about.written.len() == self.player.timeline.measure_count()
            && about.written.iter().zip(0..).any(|(bar, at)| *bar != at);
        let written = if repeats { about.written } else { Vec::new() };
        let about = sessions::About {
            bars,
            written,
            ..about
        };
        match Recorder::start(store, about, self.setting()) {
            Ok(recorder) => {
                if !cx.has_global::<Unwritten>() {
                    App::on_app_quit(cx, |cx| {
                        let left = std::mem::take(&mut cx.default_global::<Unwritten>().0);
                        async move {
                            for over in left {
                                over.recv().await.ok();
                            }
                        }
                    })
                    .detach();
                }
                let left = &mut cx.default_global::<Unwritten>().0;
                left.retain(|over| !over.is_closed());
                left.push(recorder.over());
                self.recorder = Some(recorder);
            }
            Err(error) => eprintln!("gamme: what is played is not recorded: {error}"),
        }
    }

    /// [`Recorder::written`]; none when nothing is recorded.
    pub fn session(&self) -> Option<Receiver<String>> {
        self.recorder.as_ref().map(Recorder::written)
    }

    /// The run judged now, as it is announced once the piece ends.
    fn announced(&self) -> Option<What> {
        let judge = self.judge.as_ref()?;
        let said = judge.run().judgements();
        let first = said.iter().map(|one| one.measure as usize).min()?;
        let last = self.player.timeline.measure_count().saturating_sub(1);
        Some(What::RunEnded {
            bars: Bars::of(self.names(), first, last),
            hands: judge.playing(),
            speed: said.iter().map(percent).min()?,
            accuracy: self.tally.standing().accuracy(),
        })
    }

    /// The exercise or the repeat, as it is announced once it is over with the pass `last`: of its own
    /// rounds alone, all of them.
    fn announced_rounds(&self, last: u32) -> Option<What> {
        let spans = self.practice.spans();
        let bars = (spans.as_slice().first()?.0, spans.as_slice().last()?.1);
        Some(What::RunEnded {
            bars: Bars::of(self.names(), bars.0, bars.1),
            hands: self.judge.as_ref()?.playing(),
            // Another speed counts the rounds again: it is that of them all.
            speed: self.player.clock.speed().percent(),
            accuracy: self.accuracy_of_rounds(last),
        })
    }

    /// A last note not struck is missed, though the judge, whose clock stopped, never says it.
    fn accuracy_of_rounds(&self, last: u32) -> Option<u32> {
        let judge = self.judge.as_ref()?;
        let (mut notes, mut accurate) = (judge.open_in_rounds(last), 0);
        for one in judge.in_rounds(last).filter(|one| one.timed) {
            notes += usize::from(one.grade != Grade::Wrong);
            accurate += usize::from(matches!(one.grade, Grade::Perfect | Grade::Good));
        }
        u32::try_from((accurate * 100).checked_div(notes)?).ok()
    }

    /// Whether an exercise or a repeat that is over is still to be announced ([`Self::take_repeat`]).
    pub fn has_repeat(&self) -> bool {
        self.repeated.is_some()
    }

    /// The exercise or the repeat that is over, as it is announced: once.
    pub fn take_repeat(&mut self) -> Option<What> {
        self.repeated.take().map(|(what, _)| what)
    }

    /// Ends the recording, all of it written.
    #[cfg(test)]
    pub fn stop_recording(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            recorder.close().recv_blocking().ok();
        }
    }

    /// The step the ladder is about to play.
    pub fn set_step(&mut self, step: Option<sessions::Step>) {
        self.step = step;
    }

    /// How the piece is played now, as it is recorded.
    fn setting(&self) -> sessions::Setting {
        let (practice, clock) = (&self.practice, &self.player.clock);
        let piano = practice.keyboard();
        let measure = |index: usize| u32::try_from(index).unwrap_or(u32::MAX);
        let spans = practice.spans();
        let spans = spans.as_slice().iter();
        sessions::Setting {
            // Without a piano, those he would play.
            hands: match piano {
                true => practice.judged(),
                false => practice.playing(),
            },
            speed: clock.speed().percent(),
            wait: clock.wait() != Wait::Off,
            piano,
            looped: spans
                .map(|&(first, last)| (measure(first), measure(last)))
                .collect(),
            step: self.step.clone().filter(|_| practice.led().is_some()),
        }
    }

    fn tell_setting(&mut self) {
        if self.recorder.is_some() {
            let setting = self.setting();
            if let Some(recorder) = &mut self.recorder {
                recorder.set(setting);
            }
        }
    }

    /// Tells the measure the piece is in, once it moves on: a step that waits plays from the moment it
    /// is shown, and stands there.
    fn tell_bar(&mut self) {
        let clock = &self.player.clock;
        let stands = clock.playing().then(|| clock.position_ms());
        let before = std::mem::replace(&mut self.stood_ms, stands);
        let moved = stands
            .zip(before)
            .is_some_and(|(now, before)| now != before);
        if let Some(recorder) = self.recorder.as_mut().filter(|_| moved) {
            let measure = clock.measure(&self.player.timeline);
            recorder.bar(u32::try_from(measure).unwrap_or(u32::MAX));
        }
    }

    /// A key that is not for the judge nor the wait: it only started the step.
    pub fn pass_over(&mut self, played: Played) {
        self.tell_unjudged(played);
    }

    /// A key the judge said nothing of.
    fn tell_unjudged(&mut self, played: Played) {
        if let Some(recorder) = &mut self.recorder {
            let ms = self.player.clock.placed_at(played.at).ms;
            let measure = self.player.timeline.measure_at(ms);
            let measure = u32::try_from(measure).unwrap_or(u32::MAX);
            recorder.unjudged(played.key, played.velocity, played.at, measure, ms);
        }
    }

    /// Other input ports to listen to, for the tests of what a keyboard changes.
    #[cfg(test)]
    pub fn listen_to(&mut self, midi_in: MidiIn) {
        self.midi_in = midi_in;
    }

    /// Looks at where the clock stands: what the judge says of it, whether the run is aided, its end.
    /// At each tick, and wherever a run may end or start between two: what is there for less than a
    /// tick counts. Whether anything changed.
    fn look(&mut self, cx: &mut Context<Self>) -> bool {
        self.look_at_the_passage();
        let ended = self.look_at_the_end(PlayedBy::now(&self.player.clock), cx);
        let heard = self.look_at_what_is_heard();
        if let Some(judge) = &mut self.judge {
            judge.tick(&self.player.clock);
        }
        let judged = self.catch_up(None);
        let counted = self.count_rounds();
        self.tell_setting();
        self.tell_bar();
        self.follow_aid();
        self.look_for_the_end(cx) || judged || counted || ended || heard
    }

    /// Looks whether another passage is played: at each frame too, for its notes to start from where they
    /// were seen.
    pub fn look_at_the_passage(&mut self) {
        let names: &[SharedString] = match self.names.len() == self.player.timeline.measure_count()
        {
            true => &self.names,
            false => &[],
        };
        let (clock, timeline) = (&self.player.clock, &self.player.timeline);
        self.passages.look(clock, timeline, names, self.steps);
    }

    /// The passage that came last, be it long ago.
    pub fn passage(&self) -> Option<&Change> {
        self.passages.change()
    }

    /// Counts the rounds of the bars repeated, out of the ladder, which has its own count. The exercise
    /// pauses once it is learned. Whether anything changed.
    fn count_rounds(&mut self) -> bool {
        let round = self.practice.led().is_none() && !self.practice.spans().is_empty();
        let judge = self.judge.as_ref().filter(|_| round);
        let rounds = judge.map(Live::rounds);
        let changed = rounds != self.rounds;
        self.rounds = rounds;
        let learned = rounds.is_some_and(|rounds| rounds.learned);
        let ends = self.practice.exercising() || self.practice.goal() == Some(Goal::Clean);
        if learned && ends && self.learned.is_none() {
            self.finish(self.judge.as_ref().and_then(Live::played));
        }
        changed | self.count_all_rounds()
    }

    /// Counts the rounds of his repeat, mistakes or not, and pauses at the end of the last one asked for.
    /// Whether another round started, or it is over.
    fn count_all_rounds(&mut self) -> bool {
        let Some(goal) = self.practice.goal().filter(|_| self.learned.is_none()) else {
            return false;
        };
        let clock = &self.player.clock;
        let placed = clock.placed_at(clock.now());
        let spans = self.practice.spans();
        let spans = spans.as_slice();
        let Some(at) = self.passage_at(placed.published_ms) else {
            return false;
        };
        let round = self.count.look(placed.seeks, at, spans.len());
        let near = clock.playing()
            && at + 1 == spans.len()
            && self.count.is_last(goal)
            // A chord waited for near the end is struck first.
            && clock
                .owed_at(clock.now())
                .is_none_or(|owed| owed.pass != placed.seeks)
            && placed.ms + PART_END_MS * clock.speed().factor() >= self.end_of(spans[at].1);
        let now = clock.now();
        if near {
            self.count.end();
        }
        // Seen too late to stop before it came round, it stops there.
        let over = near || matches!(goal, Goal::Rounds(count) if self.count.over() >= count);
        if over {
            // A key of the round after may have been struck already.
            let last = self.judge.as_mut().and_then(|judge| {
                if near {
                    return Some(judge.pass());
                }
                // It came round: the judge is to see it too.
                judge.tick(&self.player.clock);
                judge.pass().checked_sub(1)
            });
            self.finish(last);
            self.stopped = near.then_some(now);
        }
        round || over
    }

    /// Where the bar `at` ends, in ms.
    fn end_of(&self, at: usize) -> f64 {
        let timeline = &self.player.timeline;
        let next = timeline.measure_start_ms(at + 1);
        next.unwrap_or_else(|| timeline.duration_ms())
    }

    /// The passage the clock plays at `ms`, by its place: on to the end of the first that ends after it.
    fn passage_at(&self, ms: f64) -> Option<usize> {
        let spans = self.practice.spans();
        let mut spans = spans.as_slice().iter();
        spans.position(|&(_, last)| ms < self.end_of(last))
    }

    /// The passage played now, by its place among those repeated; none where nothing is.
    pub fn passage_now(&self) -> Option<usize> {
        let clock = &self.player.clock;
        self.passage_at(clock.placed_at(clock.now()).published_ms)
    }

    /// The exercise or the repeat is over with the pass `last`, none when nothing is judged: paused.
    fn finish(&mut self, last: Option<u32>) {
        self.learned = Some(self.earned());
        self.repeated = last.and_then(|last| Some((self.announced_rounds(last)?, last)));
        self.stopped = None;
        self.resting = true;
        self.player.pause();
    }

    /// How many rounds of his repeat were played, mistakes or not.
    pub fn rounds_over(&self) -> u32 {
        self.count.over()
    }

    /// What is repeated is changed: `repeat`, or nothing. The piece goes on as it was, playing or paused,
    /// and the count starts again. It is sent to the start of the bar `from`; without one it stays where
    /// it is when its bar is still repeated, else it goes to the next passage, or to the start of the
    /// piece. With no bar left to play, it pauses.
    pub fn edit(&mut self, repeat: Option<Repeat>, from: Option<usize>, cx: &mut Context<Self>) {
        if bars_of(self.practice.repeat()) != bars_of(repeat.as_ref()) {
            self.take_back();
        }
        let goes_round = !self.practice.spans().is_empty() && self.learned.is_none();
        let here = self.bar_played();
        let passages = repeat.as_ref().map_or(&[][..], |it| it.passages.as_slice());
        let next = passages
            .iter()
            .find(|&&(_, last)| goes_round && last >= here);
        let next = next.or(passages.first()).copied();
        let to = match (from, next) {
            (Some(from), _) => Some(from),
            (None, Some(it)) if goes_round && holds(it, here) => None,
            (None, next) => Some(next.map_or(0, |(first, _)| first)),
        };
        // A note still to be struck as the bars change stays so.
        if let Some(judge) = &mut self.judge {
            judge.hold_open(&self.player.clock);
        }
        self.change(cx, |practice, player| {
            if next.is_none() {
                player.pause();
            }
            // The bars first, then the place: what is heard in between, less than a buffer, is of where
            // the piece stood, never of a mix of the two lists (`clock.rs`).
            practice.set_repeat(repeat, player);
            // The clock may have come round as the bars were looked at.
            let left = || {
                !practice
                    .spans()
                    .as_slice()
                    .iter()
                    .any(|&it| holds(it, bar_of(player)))
            };
            if let Some(to) = to.or_else(|| next.filter(|_| left()).map(|(first, _)| first)) {
                player.seek_measure(to);
            }
        });
        self.learned = None;
        self.count_again();
        cx.notify();
    }

    /// He chooses the bars himself: the hands, the wait and the speed are his again too, when they were lent to
    /// him with other bars. The guide and the hard bars are left for the whole piece first.
    fn take_back(&mut self) {
        let (own, practice) = (self.his(), &self.practice);
        let played = Choice::of(
            Some(practice.choice()),
            self.player.timeline.hands_with_notes(),
        );
        let lent = played != own || practice.heard().is_some();
        if !lent || practice.led().is_some() || practice.exercising() {
            return;
        }
        // What was played until now is judged by what it was played with.
        if let Some(judge) = &mut self.judge {
            judge.tick(&self.player.clock);
        }
        self.catch_up(None);
        let judged = self.practice.judged();
        self.practice.give_back(own, &self.player);
        if self.practice.judged() != judged {
            self.judge_anew(self.new_judge());
        }
    }

    /// The bar the clock plays, by the position it published: read ahead of it, the end of a passage is the
    /// bar after it already.
    fn bar_played(&self) -> usize {
        bar_of(&self.player)
    }

    /// The same bars, until `goal`: the count starts again.
    #[cfg(test)]
    pub fn set_goal(&mut self, goal: Goal, cx: &mut Context<Self>) {
        let Some(repeat) = self.practice.repeat().cloned() else {
            return;
        };
        if repeat.goal != goal {
            self.edit(Some(Repeat { goal, ..repeat }), None, cx);
        }
    }

    /// The rounds are counted from nothing, those without a mistake too. The clock and what is heard know
    /// nothing of it, and the points stay.
    fn count_again(&mut self) {
        self.count = self.new_count();
        if let Some(judge) = &mut self.judge {
            judge.tick(&self.player.clock);
            judge.count_again(self.count.is_midway());
        }
        self.catch_up(None);
        self.count_rounds();
        self.tell_setting();
    }

    /// A count of rounds from where the piece stands: past the start of the first bar, the round under way
    /// is not whole.
    fn new_count(&self) -> Count {
        let clock = &self.player.clock;
        let spans = self.practice.spans();
        let start = spans.as_slice().first();
        let start = start.and_then(|&(first, _)| self.player.timeline.measure_start_ms(first));
        let slack = PART_END_MS * clock.speed().factor();
        Count::midway(start.is_some_and(|start| clock.position_ms() > start + slack))
    }

    /// The rounds of the bars repeated; none where nothing goes round, or nothing is judged. Bars just
    /// given up have none, before the next look too.
    pub fn rounds(&self) -> Option<Rounds> {
        self.rounds.filter(|_| !self.practice.spans().is_empty())
    }

    /// What the exercise or the repeat earned, once it is over and waits for the player to say what comes
    /// next.
    pub fn learned(&self) -> Option<Counted> {
        self.learned
    }

    /// A part played for the player stops at its end, or where the piece has ended. Whether it did.
    fn look_at_what_is_heard(&mut self) -> bool {
        let clock = &self.player.clock;
        let now = clock.snapshot();
        if !self.practice.played_for_him() || !now.playing {
            let was_heard = self.part_pass.take().is_some();
            // All of it, to its end, and nobody could play: its end says so.
            let whole = self.practice.led().is_none() && self.practice.spans().is_empty();
            if was_heard && whole && clock.ended() && !self.practice.keyboard() {
                if self.practice.hearing() {
                    self.stop_hearing();
                }
                self.heard = Some(self.practice.followed());
                return true;
            }
            // The piece came to its end by itself.
            let over = self.practice.hearing() && !now.playing && !self.player.wants_to_play();
            if over {
                self.stop_hearing();
            }
            return over;
        }
        let Some((_, last)) = self.practice.led() else {
            // Bars that go round have no end: he is heard from the next time they start.
            let before = self.part_pass.replace(now.seeks);
            let round = self.practice.hearing()
                && !self.practice.spans().is_empty()
                && before.is_some_and(|before| one_wrap(before, now.seeks));
            if round {
                self.part_pass = None;
                self.practice.set_hearing(false, &self.player);
                self.judge_anew(self.new_judge());
            }
            return round;
        };
        let timeline = &self.player.timeline;
        let end = timeline.measure_start_ms(last + 1);
        let end = end.unwrap_or_else(|| timeline.duration_ms());
        let near = clock.position_ms() + PART_END_MS * now.speed.factor() >= end;
        let before = self.part_pass.replace(now.seeks);
        let round = before.is_some_and(|before| one_wrap(before, now.seeks));
        if near || round {
            self.stop_hearing();
        }
        near || round
    }

    /// What is played for the player stops. A step goes back to the start of its part, and waits for
    /// him there when that is what it does.
    fn stop_hearing(&mut self) {
        self.player.pause();
        self.part_pass = None;
        self.practice.set_hearing(false, &self.player);
        if let Some((first, _)) = self.practice.led() {
            self.player.seek_measure(first);
        }
        self.judge_anew(self.new_judge());
        self.wait_for_him();
    }

    /// A step that waits is always ready to be played: the clock stands on the first key it owes.
    fn wait_for_him(&mut self) {
        let waits = self.player.clock.wait() != Wait::Off;
        if self.practice.led().is_some() && waits && !self.resting {
            self.start();
        }
    }

    /// A keyboard was plugged in, or out. What was played before it is over first.
    fn keyboard_changed(&mut self, keyboard: bool, cx: &mut Context<Self>) {
        // What is heard next would be his to play: the end that offers it goes.
        self.heard = self.heard.filter(|_| !keyboard);
        let judged = self.practice.judged();
        self.change(cx, |practice, player| {
            let plays = player.wants_to_play() || player.clock.playing();
            let his = practice.playing() != Playing::Listen;
            if plays && his {
                match keyboard {
                    // Heard so far, it is heard to its end: nothing of it is marked nor kept.
                    true => practice.set_hearing(true, player),
                    // Paused before the wait goes, or the music would run on.
                    false if judged != Playing::Listen => player.pause(),
                    false => {}
                }
            }
            practice.set_keyboard(keyboard, player)
        });
        if self.practice.judged() == judged {
            return;
        }
        let shown = self.end.as_ref().is_some_and(|end| end.shown);
        self.judge_anew(self.new_judge());
        // The end of a run on screen stays there: it is another run that takes it away.
        let run = self.judge.as_ref().map_or(u64::MAX, Live::runs);
        if let Some(end) = self.end.as_mut().filter(|_| shown) {
            (end.run, end.shown) = (run, true);
        }
        self.wait_for_him();
    }

    /// The end of a run the judge has not said yet, though the clock may be elsewhere since: made
    /// before the judge looks at where the clock is now. The run was played `by`. Whether anything
    /// changed.
    fn look_at_the_end(&mut self, by: PlayedBy, cx: &mut Context<Self>) -> bool {
        let Some(judge) = &mut self.judge else {
            return false;
        };
        judge.tick_end(&self.player.clock, by);
        if !judge.ended() {
            return false;
        }
        let judged = self.catch_up(None);
        self.follow_aid();
        self.look_for_the_end(cx) || judged
    }

    /// [`Transport::look`], before the clock is sent elsewhere, what it plays by is changed or another
    /// judge is made: the piece may have ended since the last tick, and that run is over. While it plays, the next tick is soon
    /// enough.
    fn look_if_stopped(&mut self, cx: &mut Context<Self>) {
        if !self.player.clock.playing() {
            self.look(cx);
        }
        #[cfg(test)]
        tests::meanwhile();
    }

    /// Makes `change` of what the clock plays by: the speed, the wait or the loop. The piece may end
    /// between the look at whether it plays and the change: that run was played by what was there
    /// before.
    fn change<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Practice, &mut Player) -> T,
    ) -> T {
        self.look_if_stopped(cx);
        let before = PlayedBy::now(&self.player.clock);
        let changed = change(&mut self.practice, &mut self.player);
        self.look_at_the_end(before, cx);
        self.tell_setting();
        changed
    }

    /// How the player set the piece, as he chose it.
    pub fn own(&self) -> Choice {
        self.own
    }

    /// He had set it so when it was opened.
    pub fn set_own(&mut self, own: Choice) {
        self.own = own;
    }

    /// How it is played as he set it: with the hands that have notes.
    pub fn his(&self) -> Choice {
        Choice::of(Some(self.own), self.player.timeline.hands_with_notes())
    }

    /// Whether the play screen shows the falling notes from now on.
    pub fn set_aid(&mut self, aid: bool) {
        // The piece may have ended since the last tick: what is shown from now on is after the run.
        if let Some(judge) = &mut self.judge {
            let clock = &self.player.clock;
            judge.tick_end(clock, PlayedBy::now(clock));
            // Its end is still to be made, by the next look: the judge stays on that run.
            if !judge.ended() {
                judge.tick(&self.player.clock);
            }
        }
        self.aid = aid;
        self.follow_aid();
    }

    /// Whether the run being played was aided so far.
    #[cfg(test)]
    pub fn aided(&self) -> bool {
        self.aided
    }

    /// The run being played was aided once the falling notes were shown during it, while it played
    /// or on a pause. Shown before it began or once it ended, they are no aid.
    fn follow_aid(&mut self) {
        let run = self.judge.as_ref().map_or(0, Live::runs);
        if run != self.aided_run {
            self.aided_run = run;
            self.aided = false;
            self.begun = false;
        }
        self.begun |= self.player.clock.playing();
        let ended = self.judge.as_ref().is_some_and(Live::ended);
        self.aided |= self.aid && self.begun && !ended;
    }

    /// Makes the end of a run that just ended, and shows it; hides the one shown once another
    /// run started. Whether anything changed.
    fn look_for_the_end(&mut self, cx: &mut Context<Self>) -> bool {
        // The ladder's runs are its own (design §5.3): paused at the piece's very end, none is one.
        if self.practice.led().is_some() {
            return false;
        }
        let Some(judge) = &self.judge else {
            return false;
        };
        let run = judge.runs();
        if !judge.ended() {
            let started = self
                .end
                .as_ref()
                .is_some_and(|end| end.shown && end.run != run);
            if let Some(end) = self.end.as_mut().filter(|_| started) {
                end.shown = false;
            }
            return started;
        }
        if self.end.as_ref().is_some_and(|end| end.run == run) || judge.run().is_empty() {
            return false;
        }
        let mut summary = Summary::of(
            judge.run().judgements(),
            judge.owed(),
            judge.both(),
            self.aided,
            self.engraved,
            &REWORK_SPEEDS,
        )
        .judged_in(judge.run());
        // The judge knows nothing of it.
        summary.standing.bonus = self.tally.standing().bonus;
        // Before the next run, or another judge.
        let announced = self.announced();
        let recorder = self.recorder.as_mut();
        let over = recorder.map_or_else(sessions::Over::unrecorded, Recorder::run_over);
        // It has judgements: looked at above.
        if let Some(announced) = announced {
            cx.emit(Ended(summary.clone(), over, announced, self.one_hand()));
        }
        self.end = Some(End {
            summary,
            run,
            shown: true,
        });
        true
    }

    /// Rework of the run that ended, while its end is closed and nothing was played since: "More" offers it
    /// again.
    pub fn rework_at_hand(&self) -> Option<&run_end::Plan> {
        let judge = self.judge.as_ref()?;
        let end = self.end.as_ref()?;
        let since = !judge.ended() && !judge.run().is_empty();
        let at_hand = !since && !end.shown && self.practice.reworking().is_none();
        end.summary.rework.as_ref().filter(|_| at_hand)
    }

    /// The end of the run that ended last, and whether it is shown; none before one ended.
    pub fn end(&self) -> Option<(&Summary, bool)> {
        self.end.as_ref().map(|end| (&end.summary, end.shown))
    }

    /// The hands a piece was heard with to its end, with no keyboard, until it plays again.
    pub fn heard(&self) -> Option<Playing> {
        self.heard
    }

    /// The measures as the score prints them, in the order of play, when they fit the piece.
    pub fn names(&self) -> &[SharedString] {
        if self.names.len() == self.player.timeline.measure_count() {
            &self.names
        } else {
            &[]
        }
    }

    pub fn close_end(&mut self, cx: &mut Context<Self>) {
        if let Some(end) = &mut self.end {
            end.shown = false;
        }
        cx.notify();
    }

    /// The piece again from its start, as it was played: Rework ends.
    pub fn play_again(&mut self, cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let leaves = match self.end_exercise(cx) {
            // The whole piece, though he had repeated bars before the exercise.
            true => {
                self.practice.clear_loop(&self.player);
                true
            }
            false => {
                let learned = self.learned.take().is_some();
                if learned {
                    self.practice.whole(self.his(), &self.player);
                }
                learned
            }
        };
        if leaves {
            // A run of its own: nothing of the exercise is in it.
            self.player.clock.seek_ms(0.);
            self.judge_anew(self.new_judge());
        }
        self.close_end(cx);
        self.player.clock.seek_ms(0.);
        self.begin(cx);
    }

    /// The piece again from its start, at `percent` of its speed.
    pub fn play_again_at(&mut self, percent: u32, cx: &mut Context<Self>) {
        self.set_speed(percent, cx);
        self.play_again(cx);
    }

    /// The piece again from its start, these hands heard. The hands kept with the piece, those he
    /// chose to play, stay.
    pub fn play_again_with(&mut self, playing: Playing, cx: &mut Context<Self>) {
        self.change_playing(playing, cx);
        self.play_again(cx);
    }

    /// Rework of the run that ended: its measures most missed, looped, slowed, played at once. An
    /// exercise: neither its hands nor its wait are kept with the piece.
    pub fn rework(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.end.as_ref().and_then(|end| end.summary.rework.clone()) else {
            return;
        };
        self.close_end(cx);
        self.practice.rework(plan, &self.player);
        self.learned = None;
        self.to_the_first_bar();
        self.begin(cx);
    }

    /// What is played, from its first bar, at once: its count and its points at 0. A step of the ladder is
    /// the guide's to start.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        if self.practice.led().is_some() {
            return;
        }
        self.stop(cx);
        self.learned = None;
        self.close_end(cx);
        self.to_the_first_bar();
        self.judge_anew(self.new_judge());
        self.begin(cx);
    }

    /// To the start of the first of the bars repeated, or of the piece.
    fn to_the_first_bar(&self) {
        match self.practice.spans().as_slice().first() {
            Some(&(first, _)) => {
                self.player.seek_measure(first);
            }
            None => self.player.clock.seek_ms(0.),
        }
    }

    /// The whole piece, stopped at its start, as he set it: out of the ladder, of an exercise, of the hard bars
    /// and of what was repeated. A run that just ended, or a pass of the ladder's, is counted first.
    pub fn whole_piece(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.learned = None;
        self.practice.whole(self.his(), &self.player);
        self.player.clock.seek_ms(0.);
        self.judge_anew(self.new_judge());
        self.close_end(cx);
    }

    /// Out of the exercise, learned or stopped: paused at the end of the run it was started from, which is
    /// shown again with its figures.
    pub fn leave_exercise(&mut self, cx: &mut Context<Self>) {
        if !self.end_exercise(cx) {
            return;
        }
        // Where that run left the clock: what plays next is another run.
        self.player
            .clock
            .seek_ms(self.player.timeline.duration_ms());
        self.judge_anew(self.new_judge());
        let run = self.judge.as_ref().map_or(u64::MAX, Live::runs);
        if let Some(end) = &mut self.end {
            (end.run, end.shown) = (run, true);
        }
        cx.notify();
    }

    /// Pauses, and gives back what the player had chosen before the exercise. False, and nothing done,
    /// out of one.
    fn end_exercise(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.practice.exercising() {
            return false;
        }
        self.stop(cx);
        self.learned = None;
        self.practice.leave_exercise(&self.player)
    }

    /// The judgements, as the views draw them.
    pub fn flashes(&self) -> &flash::Shared {
        &self.flashes
    }

    /// Counts, records and flashes what the judge said since the last time, the key just `struck`, or let
    /// go, if one was; whether it said anything, or the keys held changed what is shown.
    fn catch_up(&mut self, struck: Option<Played>) -> bool {
        let run = self.judge.as_ref().map_or(self.tally_run, Live::runs);
        if run != self.tally_run {
            self.bank();
            self.tally_run = run;
            self.holds = Holds::default();
        }
        let Some(judge) = &self.judge else {
            return false;
        };
        let said = judge.run().judgements();
        let new = self.tally.follow(judge.runs(), said);
        if let Some(recorder) = &mut self.recorder {
            let notes = self.player.timeline.notes();
            for (at, judgement) in (said.len() - new.len()..).zip(new) {
                let early = judge.run().early(at);
                let note = judgement.note.or(early.map(|early| early.note));
                let hand = note.and_then(|note| notes.get(note)).map(|note| note.hand);
                let struck = struck.filter(|_| judgement.grade != Grade::Missed);
                let struck = struck.map(|played| (played.velocity, played.at));
                recorder.judged(judgement, early, judge.runs(), hand, struck);
            }
        }
        if let Some(played) = struck {
            let now = hold_now(&self.player.clock);
            if played.velocity == 0 {
                self.holds.look(now);
                self.holds.let_go(played.key, played.at);
            }
            let notes = self.player.timeline.notes();
            for (judged, judgement) in (said.len() - new.len()..).zip(new) {
                let right = !matches!(judgement.grade, Grade::Missed | Grade::Wrong);
                let note = judgement.note.filter(|_| right);
                let Some((note, of)) = note.and_then(|at| Some((at, notes.get(at)?))) else {
                    continue;
                };
                let held = hold::Struck {
                    judged,
                    key: judgement.key,
                    note,
                    hand: of.hand,
                    length_ms: of.off_ms - of.on_ms,
                };
                self.holds.start(held, played.at, now);
            }
        }
        let now = Instant::now();
        let mut flashes = self.flashes.borrow_mut();
        for judgement in new {
            flashes.add(judgement, now);
        }
        drop(flashes);
        !new.is_empty() | self.count_the_held()
    }

    /// Counts what the keys held earn, and has their notes glow while the piece plays. Whether either
    /// changed.
    fn count_the_held(&mut self) -> bool {
        let before = self.tally.standing().bonus;
        if self.flashes.borrow().held().is_empty() {
            self.held_from = before;
        }
        let mut held = Vec::new();
        if !self.holds.is_empty() {
            let now = hold_now(&self.player.clock);
            self.holds.look(now);
            self.tally.hold(self.holds.tell());
            held.extend(self.holds.held().filter(|_| now.playing));
        }
        self.flashes.borrow_mut().hold(held) | (self.tally.standing().bonus != before)
    }

    /// What the keys held now have earned since the first of them was struck; none while none has.
    pub fn held_now(&self) -> Option<u64> {
        let holds = !self.flashes.borrow().held().is_empty();
        let earned = self.tally.standing().bonus.saturating_sub(self.held_from);
        Some(earned).filter(|&earned| holds && earned > 0)
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    pub fn practice(&self) -> &Practice {
        &self.practice
    }

    /// A key from MIDI in, for the judge and the wait. The judge reads the clock first: the
    /// wait's release moves it on.
    pub fn key(&mut self, played: Played, cx: &mut Context<Self>) {
        self.look_at_the_passage();
        let clock = &self.player.clock;
        // As the judge takes it away.
        let latency_ms = match clock.wait() {
            Wait::Off => self.latency_ms,
            _ => 0.,
        };
        let changing = self.passages.moving(played.at, latency_ms, clock);
        let judge = self.judge.as_mut();
        let clock = &self.player.clock;
        let stopped = self.stopped.filter(|_| self.learned.is_some());
        let said = judge.and_then(|judge| match stopped {
            Some(stopped) => judge.key_after(played, clock, stopped),
            None => judge.key(played, clock, changing),
        });
        let judged = self.catch_up(Some(played));
        if stopped.is_some() && judged {
            self.learned = Some(self.earned());
            let last = self.repeated.as_ref().map(|&(_, last)| last);
            let anew = last.and_then(|last| self.accuracy_of_rounds(last));
            if let Some((What::RunEnded { accuracy, .. }, _)) = &mut self.repeated {
                *accuracy = anew.or(*accuracy);
            }
        }
        let counted = self.count_rounds();
        if said.is_none() {
            self.tell_unjudged(played);
        }
        let released =
            self.practice
                .key(played.key, played.velocity, played.at, &self.player.clock);
        if judged || released || counted {
            cx.notify();
        }
    }

    /// What the judge said, for the ladder: its run, all of that run's judgements, and the pass it
    /// last said over. None while the player listens.
    pub fn judged(&self) -> Option<(u64, &[Judgement], Option<u32>)> {
        let judge = self.judge.as_ref()?;
        let run = (self.judges << 32) | judge.runs();
        Some((run, judge.run().judgements(), judge.played()))
    }

    /// Pauses before another judge is made for the ladder, or out of it. A run played freely may
    /// have ended since the last tick: it is kept. The buffer being rendered may still end the piece
    /// after this look; coming back to the ladder paused it well before. A note missed since then is
    /// that judge's to count.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let before = PlayedBy::now(&self.player.clock);
        self.player.pause();
        self.look_at_the_end(before, cx);
        if let Some(judge) = &mut self.judge {
            judge.tick(&self.player.clock);
        }
        self.catch_up(None);
    }

    /// The piece, or what the ladder plays of it, is about to be left, and its judge hears no tick any
    /// more: what happened since the last one is looked at, a run that ended or a pass of the ladder's.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.look(cx);
        if let Some(judge) = &mut self.judge {
            judge.leave();
        }
    }

    /// Plays what the ladder asks, from its first measure, with a judge of its own.
    pub fn drive(&mut self, drive: &Drive, cx: &mut Context<Self>) {
        self.stop(cx);
        self.follow_step(drive);
        self.practice.lead(drive, &self.player);
        self.player.seek_measure(drive.measures.start);
        self.judge_anew(self.new_judge());
        self.step_from = self.banked.points;
        self.begin(cx);
    }

    /// The ladder is about to play `drive`.
    fn follow_step(&mut self, drive: &Drive) {
        if self.driven.as_ref() != Some(drive) {
            self.steps += 1;
            self.driven = Some(drive.clone());
        }
    }

    /// Plays what the ladder asks for the player to hear, once, before he plays it.
    pub fn hear(&mut self, drive: &Drive, cx: &mut Context<Self>) {
        self.stop(cx);
        self.follow_step(drive);
        self.practice.lead(drive, &self.player);
        self.practice.set_hearing(true, &self.player);
        self.player.seek_measure(drive.measures.start);
        self.judge_anew(self.new_judge());
        self.start();
        cx.notify();
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.resting = true;
        self.player.pause();
        cx.notify();
    }

    pub fn set_playing(&mut self, playing: Playing, cx: &mut Context<Self>) {
        self.change_playing(playing, cx);
        self.tell(Chosen::Playing(playing), cx);
    }

    /// Says what was chosen, to be kept with the piece: not in an exercise.
    fn tell(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        if !self.practice.exercising() {
            self.own = self.own.with(chosen);
            cx.emit(chosen);
        }
    }

    /// The same, without saying it: nothing keeps it.
    fn change_playing(&mut self, playing: Playing, cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let before = PlayedBy::now(&self.player.clock);
        self.practice.set_playing(playing, &self.player);
        let mut judge = self.new_judge();
        // Ended by now, the piece ended on the run before; later, its end is the new judge's, which
        // has looked at the clock already.
        if self.player.clock.ended() {
            self.look_at_the_end(before, cx);
            judge = self.new_judge();
        }
        self.judge_anew(judge);
        cx.notify();
    }

    /// The piece's parts given to `hands`: paused where it stands, on the same output, its run and
    /// what was said of it over.
    pub fn give_hands(&mut self, hands: &[PartHand], cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let before = PlayedBy::now(&self.player.clock);
        self.player.give_hands(hands);
        // Paused now, the piece ends no more; and before the ladder leads no more: a run it led has
        // no end.
        self.look_at_the_end(before, cx);
        self.practice.hands_given(self.his(), &self.player);
        self.learned = None;
        self.judge_anew(self.new_judge());
        self.end = None;
        *self.flashes.borrow_mut() = Flashes::default();
        cx.notify();
    }

    /// A judge of the hands played now, from where the piece stands.
    fn new_judge(&self) -> Option<Live> {
        Live::new(
            &self.player.timeline,
            self.practice.judged(),
            self.latency_ms,
            &self.player.clock,
        )
    }

    /// Other notes owed: another run, `judge`'s ([`Transport::new_judge`]).
    fn judge_anew(&mut self, judge: Option<Live>) {
        // An end left before is no end of the new judge's run.
        self.player.clock.take_end_left();
        self.bank();
        self.tally_run = judge.as_ref().map_or(0, Live::runs);
        self.tally_guided = self.practice.led().is_some();
        if !self.tally_guided {
            self.banked = Counted::default();
        }
        self.hand = hand_of(judge.as_ref(), &self.player.timeline);
        self.judge = judge;
        self.heard = None;
        self.judges += 1;
        self.tally = Tally::default();
        self.holds = Holds::default();
        self.flashes.borrow_mut().hold(Vec::new());
        self.rounds = None;
        self.count = self.new_count();
        self.aided_run = 0;
        self.aided = false;
        self.begun = false;
        // Made while the piece plays, its run starts with what is shown now.
        self.follow_aid();
        if let Some(end) = &mut self.end {
            // The new judge counts its runs from 0: the end shown is no run of it.
            end.run = u64::MAX;
            end.shown = false;
        }
        if let Some(recorder) = &mut self.recorder {
            recorder.judge_anew();
        }
        self.tell_setting();
    }

    /// A wait that cannot be had (listening, no keyboard) is not turned on.
    pub fn set_wait(&mut self, wait: bool, cx: &mut Context<Self>) {
        if self.change(cx, |practice, player| practice.set_wait(wait, player)) {
            self.count = self.new_count();
            // On for less than a tick, it counts.
            self.look(cx);
            self.tell(Chosen::Wait(wait), cx);
            cx.notify();
        }
    }

    pub fn set_speed(&mut self, percent: u32, cx: &mut Context<Self>) {
        self.change(cx, |practice, player| practice.set_speed(percent, player));
        self.count = self.new_count();
        self.tell(Chosen::Speed(percent), cx);
        cx.notify();
    }

    /// `a` and `b`: the loop starts, or ends, with the measure the piece is in.
    pub fn set_a(&mut self, cx: &mut Context<Self>) {
        self.take_back();
        self.change(cx, |practice, player| practice.set_a(player));
        self.count = self.new_count();
        cx.notify();
    }

    pub fn set_b(&mut self, cx: &mut Context<Self>) {
        self.take_back();
        self.change(cx, |practice, player| practice.set_b(player));
        self.count = self.new_count();
        cx.notify();
    }

    /// These measures again and again, the first and the last, from the first of them.
    #[cfg(test)]
    pub fn repeat(&mut self, (first, last): (usize, usize), cx: &mut Context<Self>) {
        let repeat = Repeat {
            passages: Passages::of([(first, last)]),
            goal: Goal::default(),
        };
        self.edit(Some(repeat), None, cx);
    }

    /// Starts what is played, asked by the player, unless it plays already: two beats go by before its
    /// first note, where the music does not wait for him.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        if self.player.wants_to_play() {
            return;
        }
        // The run that just ended is over before another starts.
        self.look_if_stopped(cx);
        let clock = &self.player.clock;
        if clock.ended() {
            clock.seek_ms(0.);
        }
        clock.set_lead(self.before_the_first_note());
        self.toggle(cx);
    }

    /// How long that is, in ms of the piece: nothing out of the start of what is played.
    fn before_the_first_note(&self) -> f64 {
        let (clock, timeline) = (&self.player.clock, &self.player.timeline);
        let at = clock.position_ms();
        let spans = self.practice.spans();
        let first = spans.as_slice().first().map_or(0, |&(first, _)| first);
        let starts = timeline.measure_start_ms(first);
        let starts = starts.is_some_and(|start| (start - at).abs() < 1.);
        let beat = timeline
            .beat_ms(at)
            .filter(|_| starts && clock.wait() == Wait::Off);
        beat.map_or(0., |beat| beat * BEATS_BEFORE)
    }

    /// Plays, or pauses. Until the piano is ready the clock starts at once and the wall clock
    /// moves it: the piece is seen going on, and heard from when the piano can.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        // The run that just ended is over before another starts.
        self.look_if_stopped(cx);
        if !self.player.wants_to_play() {
            self.start();
        } else if self.practice.hearing() {
            self.stop_hearing();
        } else {
            self.player.toggle();
        }
        // The run starts with what is shown now.
        self.look(cx);
        cx.notify();
    }

    /// Plays, when nothing does.
    fn start(&mut self) {
        if self.player.wants_to_play() {
            return;
        }
        self.resting = false;
        self.heard = None;
        // Nothing judged will say that another run started.
        if let Some(end) = self.end.as_mut().filter(|_| self.judge.is_none()) {
            end.shown = false;
        }
        self.player.toggle();
        // Even when the output fails at once, which takes the wish to play away: the piece still goes
        // on in silence.
        if self.player.sound() != Sound::Ready {
            self.player.clock.play();
        }
    }

    /// The measures the moves stay in: those of the ladder's passage, or of the exercise; none, all.
    fn kept_in(&self) -> Option<Spans> {
        let kept = self.practice.led().is_some() || self.practice.exercising();
        kept.then(|| self.practice.spans())
    }

    /// Back to the start of the measure, or to the one before when already there; never out of the
    /// passage the ladder plays, nor of the bars of an exercise.
    pub fn previous_measure(&mut self, cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let clock = &self.player.clock;
        let measure = clock.measure(&self.player.timeline);
        let start = self.player.timeline.measure_start_ms(measure).unwrap_or(0.);
        let target = if clock.position_ms() - start > 500. {
            measure
        } else {
            measure.saturating_sub(1)
        };
        let target = match self.kept_in() {
            None => target,
            // The nearest of them that is not after it, else the first.
            Some(spans) => {
                let spans = spans.as_slice();
                let before = spans.iter().rfind(|(first, _)| *first <= target);
                match before {
                    Some(&(_, last)) => target.min(last),
                    None => spans.first().map_or(target, |&(first, _)| first),
                }
            }
        };
        self.player.seek_measure(target);
        self.look_at_the_passage();
    }

    pub fn next_measure(&mut self, cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let next = self.player.clock.measure(&self.player.timeline) + 1;
        let next = match self.kept_in() {
            None => Some(next),
            Some(spans) => {
                let after = spans.as_slice().iter().find(|(_, last)| next <= *last);
                after.map(|&(first, _)| next.max(first))
            }
        };
        if let Some(next) = next {
            self.player.seek_measure(next);
            self.look_at_the_passage();
        }
    }
}

/// The speed `one` was made at.
fn percent(one: &Judgement) -> u32 {
    (one.speed * 100.).round() as u32
}

/// The bar the clock of `player` plays ([`Transport::bar_played`]).
fn bar_of(player: &Player) -> usize {
    let placed = player.clock.placed_at(player.clock.now());
    player.timeline.measure_at(placed.published_ms)
}

/// The hand `judge` judges alone on `timeline`, when the piece has notes for the other too.
fn hand_of(judge: Option<&Live>, timeline: &Timeline) -> Option<OneHand> {
    let judge = judge.filter(|judge| !judge.both())?;
    OneHand::of(judge.playing(), &timeline.hands())
}

/// `clock` as the keys held are told it.
fn hold_now(clock: &Clock) -> hold::Now {
    let at = clock.now();
    #[cfg(test)]
    let at = testing::held_until(at);
    let snapshot = clock.snapshot();
    hold::Now {
        at,
        playing: snapshot.playing,
        ms: clock.position_ms(),
        speed: snapshot.speed.factor(),
        seeks: snapshot.seeks,
    }
}

/// The bars `repeat` has go round; none when there is nothing to repeat, or no bar is chosen yet.
fn bars_of(repeat: Option<&Repeat>) -> &[(usize, usize)] {
    repeat.map_or(&[][..], |repeat| repeat.passages.as_slice())
}

/// Whether a passage has the bar `at`.
fn holds((first, last): (usize, usize), at: usize) -> bool {
    (first..=last).contains(&at)
}

/// What the game counts of what is played, for the screen to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub points: u64,
    /// What the keys held earned, which is not in the points: no best score has it.
    pub bonus: u64,
    /// The right keys in a row now, and the longest row.
    pub row: u32,
    pub longest: u32,
}

/// What is said of the sound or of a loop half made, over the bottom row.
pub struct Status {
    pub words: String,
    /// Whether a download is under way, which can be given up.
    pub cancel: bool,
}

impl Transport {
    /// The points, and the keys in a row. While guided they go on from one step to the next: they
    /// never go down. None where nothing is judged.
    pub fn counted(&self) -> Option<Counted> {
        self.judge.as_ref()?;
        Some(self.earned())
    }

    /// What was counted, though the keyboard may be gone since.
    pub fn earned(&self) -> Counted {
        let standing = self.tally.standing();
        Counted {
            points: self.banked.points + standing.score,
            bonus: self.banked.bonus + standing.bonus,
            row: standing.combo,
            longest: self.banked.longest.max(standing.best_combo),
        }
    }

    /// The hand he plays, when the piece has notes for the other too: its best scores are apart.
    pub fn one_hand(&self) -> Option<OneHand> {
        self.hand.clone()
    }

    /// The speed the run's score is kept under, the slowest it was played at; none once it was played
    /// with the wait on, or a note came again or one was passed over: no best score is kept of that.
    pub fn best_speed(&self) -> Option<u32> {
        let judge = self.judge.as_ref()?;
        let run = judge.run();
        let waits = self.player.clock.wait() != Wait::Off;
        if waits || run.waited() || run.again() || judge.skipped() {
            return None;
        }
        let now = self.player.clock.speed().percent();
        let said = run.judgements();
        let played = said.iter().map(|one| (one.speed * 100.).round() as u32);
        Some(played.fold(now, u32::min))
    }

    /// The points of the step played, since it started.
    pub fn step_points(&self) -> u64 {
        self.earned().points.saturating_sub(self.step_from)
    }

    /// The run counted so far is over: guided, it is added to what the steps before earned.
    fn bank(&mut self) {
        if !self.tally_guided {
            self.banked = Counted::default();
            return;
        }
        let standing = self.tally.standing();
        self.banked.points += standing.score;
        self.banked.bonus += standing.bonus;
        self.banked.longest = self.banked.longest.max(standing.best_combo);
    }

    /// What the player should hear of: a loop whose end is to be chosen, the sound being made ready,
    /// or why there is none. Nothing while all is well.
    pub fn status(&self) -> Option<Status> {
        if let Some(half) = self.practice.half_loop() {
            return Some(Status {
                words: practice::loop_text(None, Some(half), self.names()),
                cancel: false,
            });
        }
        let sound = self.player.sound();
        let progress = self.player.progress();
        if !matches!(sound, Sound::Preparing | Sound::Failed(_)) {
            let words = self.notice.clone()?;
            return Some(Status {
                words,
                cancel: false,
            });
        }
        let output = self.player.output_label();
        Some(Status {
            words: sound_text(
                &sound,
                progress.stage(),
                progress.bytes(),
                self.player.font(),
                output.as_deref(),
            ),
            cancel: sound == Sound::Preparing && progress.stage() == Stage::Downloading,
        })
    }

    pub fn cancel_download(&mut self, cx: &mut Context<Self>) {
        self.player.cancel_download();
        cx.notify();
    }
}

/// What the sound says of itself, from the state of its preparation. `output` is the MIDI
/// output the piece goes to, when it is not the built-in piano.
fn sound_text(
    sound: &Sound,
    stage: Stage,
    (done, total): (u64, u64),
    font: &crate::soundfont::Font,
    output: Option<&str>,
) -> String {
    let megabytes = |bytes: u64| format!("{:.1}", bytes as f64 / (1 << 20) as f64);
    match (sound, stage, output) {
        (Sound::Off, _, Some(output)) => format!("The piece plays on the {output}."),
        (Sound::Preparing, _, Some(output)) => format!("Opening the {output}…"),
        (Sound::Ready, _, Some(output)) => format!("Playing on the {output}."),
        (Sound::Failed(message), _, Some(output)) => {
            format!("The {output} could not be opened: {message}")
        }
        (Sound::Off, _, None) => format!(
            "The built-in piano ({}) is downloaded the first time you play or strike a key.",
            font.name
        ),
        (Sound::Preparing, Stage::Downloading, None) => format!(
            "Downloading the piano ({}): {} % ({} of {} MiB)",
            font.name,
            (done * 100).checked_div(total).unwrap_or(0),
            megabytes(done),
            megabytes(total),
        ),
        (Sound::Preparing, Stage::Verifying, None) => "Checking the download…".to_owned(),
        (Sound::Preparing, Stage::Unpacking, None) => "Unpacking the piano…".to_owned(),
        (Sound::Preparing, _, None) => "Opening the sound…".to_owned(),
        (Sound::Ready, _, None) => format!(
            "Built-in piano: {}, by {} ({})",
            font.name, font.author, font.licence
        ),
        (Sound::Failed(message), _, None) => {
            format!("The piano could not be made ready: {message}")
        }
    }
}

/// The time the keys are held, as a test moves it: the clock's own stands still there.
#[cfg(test)]
pub mod testing {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    thread_local! {
        static HELD_FOR: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    /// `now`, the keys held so far.
    pub fn held_until(now: Instant) -> Instant {
        now + HELD_FOR.get()
    }

    /// No key is held yet: a test before this one may have run on the same thread.
    pub fn hold_nothing() {
        HELD_FOR.set(Duration::ZERO);
    }

    /// The keys down are held `ms` more.
    pub fn hold_for(ms: u64) {
        HELD_FOR.set(HELD_FOR.get() + Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::any::Any;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use gpui_design_system::Identity;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, px,
        size,
    };

    use super::{
        Counted, Ended, REFRESH, REWORK_SPEEDS, Sound, Stage, Transport, sound_text, testing,
    };
    use crate::clock::Clock;
    use crate::coach::Drive;
    use crate::events::{Bars, What};
    use crate::judge::Grade;
    use crate::ladder::Step;
    use crate::midi_in::{MidiIn, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::piano::Hands;
    use crate::player::{Audio, Player};
    use crate::practice::{Choice, Playing, Practice};
    use crate::progress::{self, Outcome, Run};
    use crate::repeat::Goal;
    use crate::run_end::{Faults, Summary, rework};
    use crate::sessions;
    use crate::soundfont::{Error, Fetcher, Progress, SMALL_PIANO};
    use crate::timeline::testing::in_parts;
    use crate::timeline::{Hand, Note, PartHand, Timeline};
    use crate::wall_clock::WallClock;

    /// It draws nothing: these tests only need it in a window.
    impl Render for Transport {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    thread_local! {
        /// What the clock does right after the transport looked at whether it plays, before the
        /// change that look is for: the one order of the two that a test cannot wait for.
        static MEANWHILE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    pub(super) fn meanwhile() {
        let clock = MEANWHILE.with(RefCell::take);
        if let Some(clock) = clock {
            clock();
        }
    }

    /// The keys down are held `ms` more, and the transport looks.
    fn hold_for(t: &mut Transport, ms: u64, cx: &mut Context<Transport>) {
        testing::hold_for(ms);
        t.look(cx);
    }

    /// `key` let go once held so far.
    fn let_go(t: &mut Transport, key: u8, cx: &mut Context<Transport>) {
        let at = testing::held_until(t.player.clock.now());
        let velocity = 0;
        t.key(Played { key, velocity, at }, cx);
    }

    /// A piece of two notes of 1 s, the first at 0 and the second at 2 s, 4 s long, playing; the first
    /// key just struck.
    fn holding(cx: &mut TestAppContext) -> (Entity<Transport>, &mut VisualTestContext) {
        let note = |key, on_ms| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 1_000.,
            hand: Hand::Right,
            part: 0,
            measure: (on_ms / 2_000.) as u32,
            element: None,
        };
        testing::hold_nothing();
        let notes = vec![note(60, 0.), note(62, 2_000.)];
        let timeline = Timeline::new(notes, vec![0., 2_000.], 4_000.);
        let (view, cx) = transport_playing(cx, Arc::new(Nothing), timeline);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            t.look(cx);
            t.key(struck(&clock, 60), cx);
            assert_eq!(glowing(t), [60]);
        });
        (view, cx)
    }

    /// The keys whose notes glow.
    fn glowing(t: &Transport) -> Vec<u8> {
        let flashes = t.flashes.borrow();
        flashes.held().iter().map(|held| held.key).collect()
    }

    #[gpui_kit::test]
    fn a_key_held_raises_the_bonus_to_half_its_press_and_nothing_else(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            let press = t.earned();
            assert_eq!((press.points, press.bonus), (100, 0));
            for (bonus, glows) in [(25, 1), (50, 0), (50, 0)] {
                hold_for(t, 500, cx);
                assert_eq!(t.earned(), Counted { bonus, ..press });
                assert_eq!(glowing(t).len(), glows, "at {bonus}");
            }
            assert_eq!(
                t.judged().unwrap().1.len(),
                1,
                "the judge says nothing of it"
            );
        });
    }

    #[gpui_kit::test]
    fn a_key_let_go_early_is_no_mistake(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            let press = t.earned();
            hold_for(t, 500, cx);
            let_go(t, 60, cx);
            assert!(glowing(t).is_empty());
            hold_for(t, 500, cx);
            assert_eq!(t.earned(), Counted { bonus: 25, ..press });
            assert_eq!(t.judged().unwrap().1.len(), 1);
        });
    }

    #[gpui_kit::test]
    fn a_key_held_while_the_music_waits_earns_by_the_time_it_is_held(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.advance(&clock.snapshot(), 1_000_000);
            let_go(t, 60, cx);
            t.set_wait(true, cx);
            // To the second note, where the music stands.
            clock.advance(&clock.snapshot(), 2_000_000);
            let before = t.earned().bonus;
            assert!(clock.held());
            t.key(struck(&clock, 62), cx);
            assert_eq!(glowing(t), [62]);
            let stands = clock.position_ms();
            hold_for(t, 500, cx);
            assert_eq!(clock.position_ms(), stands);
            // Second in the row, under the wait: 100 for the press.
            assert_eq!(t.earned().bonus - before, 25);
            hold_for(t, 2_000, cx);
            assert_eq!(t.earned().bonus - before, 50);
        });
    }

    #[gpui_kit::test]
    fn the_bonus_goes_from_a_step_of_the_guide_to_the_next(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            for (playing, points, bonus) in [(Playing::Right, 100, 25), (Playing::Both, 200, 50)] {
                testing::hold_nothing();
                let drive = Drive {
                    measures: 0..1,
                    step: Step {
                        playing,
                        speed: 100,
                        wait: false,
                    },
                };
                t.drive(&drive, cx);
                let clock = t.player.clock.clone();
                t.key(struck(&clock, 60), cx);
                assert_eq!(glowing(t), [60]);
                hold_for(t, 500, cx);
                let_go(t, 60, cx);
                let earned = t.earned();
                assert_eq!(
                    (earned.points, earned.bonus),
                    (points, bonus),
                    "{playing:?}"
                );
            }
        });
    }

    #[gpui_kit::test]
    fn a_pause_stops_the_glow_and_the_bonus_until_the_piece_goes_on(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            hold_for(t, 250, cx);
            let before = t.earned();
            t.player.clock.pause();
            hold_for(t, 5_000, cx);
            assert_eq!((t.earned(), glowing(t)), (before, vec![]));
            t.player.clock.play();
            hold_for(t, 0, cx);
            hold_for(t, 250, cx);
            assert_eq!((t.earned().bonus, glowing(t)), (25, vec![60]));
        });
    }

    #[gpui_kit::test]
    fn the_piano_unplugged_while_a_key_is_held_leaves_nothing_held(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            hold_for(t, 250, cx);
            t.keyboard_changed(false, cx);
            assert!(glowing(t).is_empty() && t.holds.is_empty());
            // Its keys are let go as it goes: said late, that is for nothing.
            let_go(t, 60, cx);
            t.keyboard_changed(true, cx);
            t.player.clock.play();
            hold_for(t, 0, cx);
            hold_for(t, 500, cx);
            assert_eq!((t.earned().bonus, glowing(t)), (0, vec![]));
        });
    }

    #[gpui_kit::test]
    fn the_end_has_the_bonus_apart_from_the_score_it_keeps(cx: &mut TestAppContext) {
        let (view, cx) = holding(cx);
        view.update(cx, |t, cx| {
            hold_for(t, 1_000, cx);
            let clock = t.player.clock.clone();
            clock.advance(&clock.snapshot(), 2_000_000);
            t.look(cx);
            clock.advance(&clock.snapshot(), 2_000_000);
            t.look(cx);
            let summary = t.end().expect("the piece has ended").0.clone();
            assert_eq!((summary.standing.score, summary.standing.bonus), (100, 50));
            // The rest, the stars and the hardest bars among it, is what the judgements alone say.
            let run = t.judge.as_ref().unwrap().run();
            let alone = Summary::of(run.judgements(), 2, true, t.aided, true, &REWORK_SPEEDS);
            let mut without = summary.clone();
            without.standing.bonus = 0;
            assert_eq!(without, alone.judged_in(run));
            assert_eq!(Run::of(&summary, 0).score, 100, "what is kept");
        });
    }

    /// No sound and no download: these tests move the clock themselves.
    struct Nothing;

    impl Audio for Nothing {
        fn open(
            &self,
            _: &Path,
            _: &Timeline,
            _: &Clock,
            _: &Hands,
            _: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            Err("no output".into())
        }
    }

    impl Fetcher for Nothing {
        fn fetch(&self, _: &str, _: &Path, _: &Progress) -> Result<(), Error> {
            Err(Error::Cancelled)
        }
    }

    /// An output with no sound, that is being made ready until it is let go, as the built-in piano
    /// while it downloads.
    #[derive(Default)]
    struct Late {
        let_go: AtomicBool,
        /// Once let go, it plays the piece to its end before it is said to be ready.
        plays_it_out: bool,
    }

    impl Audio for Late {
        fn open(
            &self,
            _: &Path,
            _: &Timeline,
            clock: &Clock,
            _: &Hands,
            _: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            let started = Instant::now();
            while !self.let_go.load(Relaxed) {
                if started.elapsed() > Duration::from_secs(20) {
                    return Err("never let go".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if self.plays_it_out {
                clock.claim();
                assert!(clock.advance(&clock.snapshot(), 60_000_000));
            }
            Ok(Box::new(()))
        }

        fn needs_soundfont(&self) -> bool {
            false
        }
    }

    /// A piano plugged in, and listened to.
    fn piano() -> MidiIn {
        let ports = FakePorts::new(&[], &["Keys:Keys 1 20:0"]);
        let midi_in = MidiIn::start(Arc::new(ports), || None);
        let started = Instant::now();
        while !midi_in.listening_to_any() {
            assert!(started.elapsed() < Duration::from_secs(10), "no piano");
            std::thread::sleep(Duration::from_millis(1));
        }
        midi_in
    }

    /// How many notes the piece of [`transport`] has, one every 500 ms, the first at 0.
    const NOTES: usize = 10;

    /// The transport of a piece for the right hand, the wait off, in a window of GPUI's tests.
    fn transport(cx: &mut TestAppContext) -> (Entity<Transport>, &mut VisualTestContext) {
        transport_on(cx, Arc::new(Nothing))
    }

    /// [`transport`], sounded by `audio`.
    fn transport_on(
        cx: &mut TestAppContext,
        audio: Arc<dyn Audio>,
    ) -> (Entity<Transport>, &mut VisualTestContext) {
        transport_of(cx, audio, |_| Hand::Right)
    }

    /// [`transport_on`], each note given to a hand by its place. The piece has two measures, of
    /// five notes each.
    fn transport_of(
        cx: &mut TestAppContext,
        audio: Arc<dyn Audio>,
        hand: fn(usize) -> Hand,
    ) -> (Entity<Transport>, &mut VisualTestContext) {
        let notes = (0..NOTES)
            .map(|n| Note {
                key: 60 + n as u8,
                velocity: 80,
                on_ms: n as f64 * 500.,
                off_ms: n as f64 * 500. + 400.,
                hand: hand(n),
                part: 0,
                measure: (n / 5) as u32,
                element: None,
            })
            .collect();
        let timeline = Timeline::new(notes, vec![0., 2500.], NOTES as f64 * 500.);
        transport_playing(cx, audio, timeline)
    }

    /// [`transport_on`], of another piece.
    fn transport_playing(
        cx: &mut TestAppContext,
        audio: Arc<dyn Audio>,
        timeline: Timeline,
    ) -> (Entity<Transport>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_design_system::init(Identity::new("Gamme"), cx);
        });
        let player = Player::new(
            timeline,
            PathBuf::new(),
            SMALL_PIANO,
            Arc::new(Nothing),
            audio,
        );
        player.clock.hold_time();
        let choice = Choice {
            playing: Playing::Right,
            ..Choice::default()
        };
        let practice = Practice::new(choice, player.chords.clone());
        let midi_in = piano();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            Transport::new(player, Vec::new(), practice, midi_in, 0, true, cx)
        });
        cx.simulate_resize(size(px(1100.), px(760.)));
        cx.update(|window, cx| window.render_frame(cx));
        (view, cx)
    }

    /// Chooses 75 %, as the player does.
    fn choose_75(view: &Entity<Transport>, cx: &mut VisualTestContext) {
        view.update(cx, |t, cx| t.set_speed(75, cx));
    }

    /// `key` struck now, where `clock` stands.
    fn struck(clock: &Clock, key: u8) -> Played {
        Played {
            key,
            velocity: 90,
            at: clock.now(),
        }
    }

    #[gpui_kit::test]
    fn three_quarters_speed_is_chosen_and_the_clock_and_the_judge_run_at_it(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.read_with(cx, |t, _| assert_eq!(t.player.clock.speed().percent(), 100));
        choose_75(&view, cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert_eq!(clock.speed().percent(), 75);
            // 100 ms of real time are 75 of the piece.
            clock.play();
            let (mut wall, start) = (WallClock::default(), Instant::now());
            wall.tick_at(&clock, start);
            wall.tick_at(&clock, start + Duration::from_millis(100));
            assert_eq!(clock.snapshot().position_us, 75_000);
            // The first note, at 0, struck there: 100 ms late, not 75.
            t.key(struck(&clock, 60), cx);
            let run = t.judge.as_ref().unwrap().run().judgements();
            assert_eq!(run.len(), 1);
            assert_eq!(run[0].note, Some(0));
            assert_eq!(run[0].speed, 0.75);
            let late = run[0].offset_ms.unwrap();
            assert!(late >= 99.9, "{late}");
        });
    }

    /// [`transport`], its beats of half a second known.
    fn in_beats(cx: &mut TestAppContext) -> (Entity<Transport>, &mut VisualTestContext) {
        let note = |n: usize| Note {
            key: 60 + n as u8,
            velocity: 80,
            on_ms: n as f64 * 500.,
            off_ms: n as f64 * 500. + 400.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        let notes = (0..8).map(note).collect();
        let timeline = Timeline::new(notes, vec![0., 2_000.], 4_000.);
        let timeline = timeline.with_beats(vec![(0., 500.)]);
        transport_playing(cx, Arc::new(Nothing), timeline)
    }

    /// What is left before the first note, in ms.
    fn to_come(t: &Transport) -> u64 {
        t.player.clock.snapshot().lead_us / 1_000
    }

    #[gpui_kit::test]
    fn what_he_starts_comes_two_beats_later_and_nothing_else_does(cx: &mut TestAppContext) {
        let (view, cx) = in_beats(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            let on = |ms: u64| assert!(clock.advance(&clock.snapshot(), ms * 1_000));
            let step = |wait| Drive {
                measures: 1..2,
                step: Step {
                    playing: Playing::Right,
                    speed: 100,
                    wait,
                },
            };
            t.begin(cx);
            assert_eq!((to_come(t), clock.playing()), (1_000, true));
            on(1_100);
            assert_eq!(clock.position_ms(), 100.);
            // Going on after a pause, or sent to a bar.
            t.toggle(cx);
            t.toggle(cx);
            assert_eq!((to_come(t), clock.playing()), (0, true));
            t.next_measure(cx);
            assert_eq!((to_come(t), clock.position_ms()), (0, 2_000.));
            // Sent to the first one while it is stopped, he has only to go on.
            t.toggle(cx);
            t.previous_measure(cx);
            t.toggle(cx);
            assert_eq!((to_come(t), clock.position_ms()), (0, 0.));
            t.start_over(cx);
            assert_eq!(to_come(t), 1_000);
            // Bars repeated: before the first round alone.
            t.repeat((1, 1), cx);
            t.start_over(cx);
            assert_eq!((to_come(t), clock.position_ms()), (1_000, 2_000.));
            on(3_050);
            assert_eq!((to_come(t), clock.position_ms()), (0, 2_050.), "round 2");
            t.whole_piece(cx);
            t.begin(cx);
            on(5_000);
            t.look(cx);
            assert!(t.end().is_some_and(|(_, shown)| shown));
            // From the end, it is the start; no output is being made ready any more.
            t.player.pause();
            t.begin(cx);
            assert_eq!((to_come(t), clock.position_ms()), (1_000, 0.));
            for (wait, left) in [(false, 1_000), (true, 0)] {
                t.drive(&step(wait), cx);
                assert_eq!((to_come(t), clock.position_ms()), (left, 2_000.));
                assert!(clock.playing());
            }
            t.hear(&step(false), cx);
            assert_eq!((to_come(t), clock.playing()), (0, true), "it is heard");
        });
    }

    /// The beats are the piece's: at half speed they last twice as long.
    #[gpui_kit::test]
    fn the_two_beats_go_at_the_speed_chosen_and_none_is_there_with_the_wait(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = in_beats(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            t.set_speed(50, cx);
            t.begin(cx);
            let (mut wall, start) = (WallClock::default(), Instant::now());
            let at = |ms| start + Duration::from_millis(ms);
            wall.tick_at(&clock, at(0));
            wall.tick_at(&clock, at(1_900));
            assert_eq!((to_come(t), clock.position_ms()), (50, 0.));
            wall.tick_at(&clock, at(2_200));
            assert_eq!((to_come(t), clock.position_ms()), (0, 100.));
            t.set_wait(true, cx);
            t.start_over(cx);
            assert_eq!((to_come(t), clock.playing()), (0, true));
        });
    }

    #[gpui_kit::test]
    fn paused_before_the_first_note_he_goes_on_with_what_is_left(cx: &mut TestAppContext) {
        let (view, cx) = in_beats(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            t.begin(cx);
            assert!(clock.advance(&clock.snapshot(), 600_000));
            t.toggle(cx);
            t.look(cx);
            t.toggle(cx);
            assert_eq!((to_come(t), clock.position_ms()), (400, 0.));
            // Started again, he has them whole.
            t.toggle(cx);
            t.begin(cx);
            assert_eq!(to_come(t), 1_000);
            // A seek has none.
            t.previous_measure(cx);
            assert_eq!((to_come(t), clock.playing()), (0, true));
        });
    }

    /// Nothing is recorded of a time before the first note, whose key struck a little early is right, and held
    /// earns what any other does.
    #[gpui_kit::test]
    fn a_key_struck_before_the_first_note_is_recorded_from_its_start(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let store = sessions::Store::at(home.path().join("sessions"));
        let (view, cx) = in_beats(cx);
        testing::hold_nothing();
        view.update(cx, |t, cx| {
            let about = sessions::About {
                piece: PIECE.into(),
                ..Default::default()
            };
            t.record(store.clone(), about, cx);
            let clock = t.player.clock.clone();
            t.begin(cx);
            t.key(struck(&clock, 60), cx);
            assert_eq!(t.earned(), Counted::default(), "nothing is played yet");
            assert!(clock.advance(&clock.snapshot(), 900_000));
            t.key(struck(&clock, 60), cx);
            assert_eq!(t.earned().points, 70);
            assert_eq!(glowing(t), [60]);
            // To the end of its note, the key still down.
            assert!(clock.advance(&clock.snapshot(), 500_000));
            hold_for(t, 500, cx);
            assert_eq!(t.earned().bonus, 35, "half of its press");
            assert!(glowing(t).is_empty(), "held in full");
            let speed = t.best_speed();
            assert_eq!(speed, Some(100), "a best can be made of it");
            t.stop_recording();
        });
        let past = store.past(PIECE, None, |ms| ms).unwrap();
        let sessions = past.sessions.iter();
        let notes: Vec<_> = sessions
            .flat_map(|it| store.session(PIECE, &it.name).unwrap().notes)
            .map(|note| (note.grade, note.measure, note.ms, note.offset))
            .collect();
        let early = (Some(Grade::Good), 0, 0, Some(-100));
        assert_eq!(notes, [(None, 0, 0, None), early]);
    }

    /// The second bar alone, its first note on its first beat.
    #[gpui_kit::test]
    fn a_key_struck_a_little_early_as_a_passage_starts_again_is_for_its_first_note(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            t.repeat((1, 1), cx);
            clock.play();
            t.look(cx);
            let on = |ms: u64| assert!(clock.advance(&clock.snapshot(), ms * 1_000));
            for key in 65..70 {
                t.key(struck(&clock, key), cx);
                on(if key == 69 { 400 } else { 500 });
            }
            // 100 ms before the end, for the first note of the next time.
            t.key(struck(&clock, 65), cx);
            on(110);
            t.look(cx);
            assert_eq!(clock.position_ms(), 2_510.);
            let said = |t: &Transport| -> Vec<_> {
                let run = t.judge.as_ref().unwrap().run().judgements();
                run.iter().map(|one| (one.grade, one.pass)).collect()
            };
            let first = said(t)[0].1;
            assert_eq!(said(t).last(), Some(&(Grade::Good, first + 1)));
            // It changes nothing that another is struck as the notes take their place.
            t.key(struck(&clock, 90), cx);
            assert_eq!(said(t).len(), 6);
            on(400);
            t.key(struck(&clock, 90), cx);
            assert_eq!(said(t).last(), Some(&(Grade::Wrong, first + 1)));
            assert_eq!(said(t).len(), 7, "none missed");
        });
    }

    /// The second bar played over and over without a mistake, and the clock `ms` after it came round; the
    /// keys are heard `latency_ms` late.
    fn as_a_passage_starts_again(
        t: &mut Transport,
        latency_ms: f64,
        ms: u64,
        cx: &mut Context<Transport>,
    ) -> Clock {
        t.latency_ms = latency_ms;
        let judge = t.new_judge();
        t.judge_anew(judge);
        let clock = t.player.clock.clone();
        t.repeat((1, 1), cx);
        clock.play();
        t.look(cx);
        let on = |ms: u64| assert!(clock.advance(&clock.snapshot(), ms * 1_000));
        on(latency_ms as u64);
        for key in 65..70 {
            t.key(struck(&clock, key), cx);
            on(if key == 69 {
                500 - latency_ms as u64
            } else {
                500
            });
        }
        on(ms);
        t.look(cx);
        clock
    }

    #[gpui_kit::test]
    fn a_first_note_found_late_as_the_passage_changes_is_no_mistake(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = as_a_passage_starts_again(t, 0., 200, cx);
            assert_eq!(t.rounds().unwrap().clean, 1);
            t.key(struck(&clock, 65), cx);
            let last = *t.judge.as_ref().unwrap().run().judgements().last().unwrap();
            assert_eq!((last.grade, last.key), (Grade::Good, 65));
            assert_eq!(t.rounds().unwrap().fault, None);
            assert_eq!(t.rounds().unwrap().clean, 1);
            // The next, once the notes are in place, is late as anywhere.
            assert!(clock.advance(&clock.snapshot(), 500_000));
            t.key(struck(&clock, 66), cx);
            let last = *t.judge.as_ref().unwrap().run().judgements().last().unwrap();
            assert_eq!(last.grade, Grade::Late);
        });
    }

    #[gpui_kit::test]
    fn the_latency_is_taken_away_from_a_key_struck_as_the_passage_changes(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let count = |t: &Transport| t.judge.as_ref().unwrap().run().count(Grade::Wrong);
            let clock = as_a_passage_starts_again(t, 100., 50, cx);
            t.key(struck(&clock, 90), cx);
            assert_eq!(count(t), 1, "struck before the passage changed");
            // The time is held: each is another time the passage comes, seen that much after it did.
            let on = |ms: u64| assert!(clock.advance(&clock.snapshot(), ms * 1_000));
            on(2_400);
            on(500);
            t.key(struck(&clock, 90), cx);
            assert_eq!(count(t), 1, "350 ms after it came");
            on(2_000);
            on(600);
            t.key(struck(&clock, 90), cx);
            assert_eq!(count(t), 2, "450 ms after it came");
        });
    }

    /// A bar of 2 s whose last note is `before` ms from its end, asked for once, its first
    /// note struck; another bar follows.
    fn one_round_near_its_end(
        cx: &mut TestAppContext,
        before: f64,
        wait: bool,
    ) -> (Entity<Transport>, &mut VisualTestContext) {
        let notes = [(60, 0.), (62, 2_000. - before), (64, 3_000.)];
        let notes = notes.map(|(key, on_ms)| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 10.,
            hand: Hand::Right,
            part: 0,
            measure: u32::from(on_ms >= 2_000.),
            element: None,
        });
        let timeline = Timeline::new(notes.to_vec(), vec![0., 2_000.], 4_000.);
        let (view, cx) = transport_playing(cx, Arc::new(Nothing), timeline);
        view.update(cx, |t, cx| {
            t.practice.set_keyboard(true, &t.player);
            t.set_wait(wait, cx);
            t.repeat((0, 0), cx);
            t.set_goal(Goal::Rounds(1), cx);
            t.player.clock.play();
            t.look(cx);
            let clock = t.player.clock.clone();
            t.key(struck(&clock, 60), cx);
        });
        (view, cx)
    }

    #[gpui_kit::test]
    fn a_note_struck_late_as_the_last_round_stops_is_still_judged(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert!(clock.advance(&clock.snapshot(), 1_970_000));
            t.look(cx);
            assert!(!clock.playing(), "stopped a little before the end");
            let judged = |t: &Transport| t.judge.as_ref().unwrap().run().judgements().len();
            assert_eq!(judged(t), 1);
            let late = |key| Played {
                at: clock.now() + Duration::from_millis(20),
                ..struck(&clock, key)
            };
            t.key(late(90), cx);
            assert_eq!(judged(t), 1, "a key for nothing, once it is over");
            t.key(late(62), cx);
            assert_eq!(judged(t), 2);
            let offset = t.judge.as_ref().unwrap().run().judgements()[1].offset_ms;
            assert!((89. ..=91.).contains(&offset.unwrap()), "{offset:?}");
        });
    }

    #[gpui_kit::test]
    fn a_repeat_is_announced_with_its_last_note_struck_late(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            // From the start again, its first note missed.
            clock.seek_ms(0.);
            let judge = t.new_judge();
            t.judge_anew(judge);
            assert!(!t.has_repeat());
            assert!(clock.advance(&clock.snapshot(), 1_970_000));
            t.look(cx);
            assert!(t.has_repeat());
            // Heard once the round stopped, for its other note.
            let late = Played {
                at: clock.now() + Duration::from_millis(80),
                ..struck(&clock, 62)
            };
            t.key(late, cx);
            assert_eq!(t.take_repeat(), first_bar(50));
            assert_eq!(t.take_repeat(), None, "once");
        });
    }

    /// The bar of [`one_round_near_its_end`], as it is announced.
    fn first_bar(accuracy: u32) -> Option<What> {
        Some(What::RunEnded {
            bars: Bars::of(&[""; 2], 0, 0),
            hands: Playing::Right,
            speed: 100,
            accuracy: Some(accuracy),
        })
    }

    #[gpui_kit::test]
    fn the_last_note_of_a_repeat_never_struck_is_missed_as_it_is_announced(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert!(clock.advance(&clock.snapshot(), 1_970_000));
            t.look(cx);
            assert_eq!(t.take_repeat(), first_bar(50));
        });
    }

    #[gpui_kit::test]
    fn a_key_struck_for_a_round_after_the_last_is_not_announced(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert!(clock.advance(&clock.snapshot(), 1_900_000));
            t.key(struck(&clock, 62), cx);
            assert!(clock.advance(&clock.snapshot(), 20_000));
            t.look(cx);
            // 80 ms before the bar would come again: for its first note.
            t.key(struck(&clock, 60), cx);
            let run = t.judge.as_ref().unwrap().run();
            assert_eq!(run.judgements().last().unwrap().grade, Grade::Good);
            assert!(clock.advance(&clock.snapshot(), 50_000));
            t.look(cx);
            // The bar once more would have a note missed of its two: 75.
            assert_eq!(t.take_repeat(), first_bar(100), "a round too many");
        });
    }

    #[gpui_kit::test]
    fn a_repeat_is_announced_at_the_speed_chosen_as_its_first_bar_starts(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            // Its first note was struck at full speed.
            t.set_speed(50, cx);
            assert!(clock.advance(&clock.snapshot(), 1_990_000));
            t.look(cx);
            let Some(What::RunEnded { speed, .. }) = t.take_repeat() else {
                panic!("the round is not over");
            };
            assert_eq!(speed, 50);
        });
    }

    #[gpui_kit::test]
    fn a_repeat_that_ends_as_a_key_is_let_go_is_said_at_once(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 100., false);
        let said = Rc::new(std::cell::Cell::new(false));
        let says = said.clone();
        cx.update(|_, cx| cx.observe(&view, move |_, _| says.set(true)).detach());
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert!(clock.advance(&clock.snapshot(), 1_970_000));
            // Before any look: the judge says nothing of it.
            let_go(t, 90, cx);
            assert!(t.has_repeat());
        });
        assert!(said.get(), "nobody hears that it is over");
    }

    #[gpui_kit::test]
    fn a_repeat_is_announced_with_the_figures_of_all_its_rounds_and_of_them_alone(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_speed(50, cx);
            let clock = t.player.clock.clone();
            clock.play();
            t.look(cx);
            // The first bar and half of the second, nothing struck.
            go_to(&clock, 3_600);
            t.look(cx);
            let run = t.judge.as_ref().unwrap().run();
            assert!(run.count(Grade::Missed) >= 5);
            t.set_speed(100, cx);
            t.repeat((1, 1), cx);
            t.set_goal(Goal::Rounds(2), cx);
            clock.play();
            t.look(cx);
            let on = |ms: u64| assert!(clock.advance(&clock.snapshot(), ms * 1_000));
            for round in 0..2 {
                for key in 65..70 {
                    // One note of the second round is missed: 9 of 10.
                    if (round, key) != (1, 66) {
                        t.key(struck(&clock, key), cx);
                    }
                    on(if (round, key) == (1, 69) { 470 } else { 500 });
                    t.look(cx);
                }
            }
            assert!(!clock.playing(), "it is over");
            let rounds = What::RunEnded {
                bars: Bars::of(&[""; 2], 1, 1),
                hands: Playing::Right,
                speed: 100,
                accuracy: Some(90),
            };
            assert_eq!(t.take_repeat(), Some(rounds));
        });
    }

    #[gpui_kit::test]
    fn under_the_wait_the_last_round_is_not_over_before_its_last_chord(cx: &mut TestAppContext) {
        let (view, cx) = one_round_near_its_end(cx, 20., true);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            assert!(clock.advance(&clock.snapshot(), 1_980_000));
            t.look(cx);
            assert_eq!(clock.snapshot().position_us, 1_980_000);
            assert!(clock.playing(), "it waits for the last chord");
            assert_eq!(t.rounds_over(), 0);
            t.key(struck(&clock, 62), cx);
            t.look(cx);
            assert!(!clock.playing(), "struck, the round is over");
            assert_eq!(t.rounds_over(), 1);
        });
    }

    #[gpui_kit::test]
    fn a_whole_run_at_three_quarters_speed_and_ninety_percent_earns_two_stars(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        choose_75(&view, cx);
        view.update(cx, |t, cx| {
            // The score alone: two stars are the speed's, not the most a run with the aid earns.
            t.set_aid(false);
            let clock = t.player.clock.clone();
            let go_to = |ms: usize| {
                let from = clock.snapshot();
                assert!(clock.advance(&from, ms as u64 * 1000 - from.position_us));
            };
            clock.play();
            for n in 0..NOTES {
                go_to(n * 500);
                // One note of ten is missed.
                if n != 5 {
                    t.key(struck(&clock, 60 + n as u8), cx);
                }
            }
            go_to(NOTES * 500);
            assert!(!clock.playing());
            let judge = t.judge.as_mut().unwrap();
            judge.tick(&clock);
            assert_eq!(judge.run().count(Grade::Missed), 1);
            assert!(t.look_for_the_end(cx));
            let (summary, shown) = t.end().unwrap();
            assert!(shown);
            assert_eq!(summary.feat.speed, 75);
            assert_eq!(summary.feat.accuracy, Some(90));
            assert!(summary.feat.whole && !summary.feat.waited && !summary.feat.aided);
            assert_eq!(summary.stars, 2);
        });
    }

    /// A run without a fault, at full speed, the falling notes gone; `midway` is what happens
    /// halfway, `after` what does once the piece is over, before a tick sees it. The stars it
    /// earns.
    fn stars_of_a_run(
        cx: &mut TestAppContext,
        midway: impl FnOnce(&mut Transport, &Clock),
        after: impl FnOnce(&mut Transport),
    ) -> u8 {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            let clock = t.player.clock.clone();
            let go_to = |ms: usize| {
                let from = clock.snapshot();
                assert!(clock.advance(&from, ms as u64 * 1000 - from.position_us));
            };
            clock.play();
            t.follow_aid();
            let mut midway = Some(midway);
            for n in 0..NOTES {
                go_to(n * 500);
                t.key(struck(&clock, 60 + n as u8), cx);
                if n == NOTES / 2 {
                    midway.take().unwrap()(t, &clock);
                }
            }
            go_to(NOTES * 500);
            after(t);
            t.look(cx);
            t.end().expect("the run has its end").0.stars
        })
    }

    /// The transport saw the piece play, and sends it back once it has ended.
    #[gpui_kit::test]
    fn a_run_whose_piece_is_sent_back_the_instant_it_ends_is_kept(cx: &mut TestAppContext) {
        let back = |t: &mut Transport| t.player.clock.seek_ms(0.);
        assert_eq!(stars_of_a_run(cx, |_, _| {}, back), 3);
    }

    #[gpui_kit::test]
    fn the_notes_seen_once_the_piece_is_sent_back_from_its_end_cost_nothing(
        cx: &mut TestAppContext,
    ) {
        let back = |t: &mut Transport| {
            t.player.clock.seek_ms(0.);
            t.set_aid(true);
        };
        assert_eq!(stars_of_a_run(cx, |_, _| {}, back), 3);
    }

    /// Moves the piece on to `ms`.
    fn go_to(clock: &Clock, ms: usize) {
        let from = clock.snapshot();
        assert!(clock.advance(&from, ms as u64 * 1000 - from.position_us));
    }

    /// Plays from where the piece stands, at the note `first`, to its last note, not struck, without
    /// a fault: it still plays.
    fn play_to_the_last_note(t: &mut Transport, first: usize, cx: &mut Context<Transport>) {
        let clock = t.player.clock.clone();
        clock.play();
        t.follow_aid();
        for n in first..NOTES {
            go_to(&clock, n * 500);
            if n + 1 < NOTES {
                t.key(struck(&clock, 60 + n as u8), cx);
            }
        }
    }

    /// [`play_to_the_last_note`], the piece to end right after the transport next looks at whether
    /// it plays: before the change made then.
    fn ends_before_the_change(t: &mut Transport, first: usize, cx: &mut Context<Transport>) {
        play_to_the_last_note(t, first, cx);
        let clock = t.player.clock.clone();
        MEANWHILE.set(Some(Box::new(move || {
            assert!(clock.playing(), "seen playing");
            go_to(&clock, NOTES * 500);
            assert!(!clock.playing(), "the piece is over");
        })));
    }

    /// Whether the piece ended as [`ends_before_the_change`] has it.
    fn ended_meanwhile() -> bool {
        MEANWHILE.with(|clock| clock.borrow().is_none())
    }

    /// [`play_to_the_last_note`], then to the end of the piece: no tick saw the last note missed,
    /// nor the end.
    fn play_but_the_last_note(t: &mut Transport, first: usize, cx: &mut Context<Transport>) {
        play_to_the_last_note(t, first, cx);
        go_to(&t.player.clock, NOTES * 500);
        assert!(!t.player.clock.playing(), "the piece is over");
        let judge = t.judge.as_ref().unwrap();
        assert!(!judge.ended(), "not seen yet");
        assert_eq!(judge.run().count(Grade::Missed), 0, "not seen yet");
    }

    #[gpui_kit::test]
    fn the_wait_chosen_within_the_tick_that_ends_the_piece_is_not_its_run_s(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            t.practice.set_keyboard(true, &t.player);
            play_but_the_last_note(t, 0, cx);
            t.set_wait(true, cx);
            assert!(t.practice.choice().wait, "the wait is had");
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.feat.accuracy, Some(90));
            assert!(!summary.feat.waited);
            assert_eq!(summary.stars, 3);
        });
    }

    #[gpui_kit::test]
    fn the_speed_chosen_within_the_tick_that_ends_the_piece_is_not_its_run_s(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            play_but_the_last_note(t, 0, cx);
        });
        choose_75(&view, cx);
        view.update(cx, |t, cx| {
            assert_eq!(t.player.clock.speed().percent(), 75);
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.feat.accuracy, Some(90));
            assert_eq!(summary.feat.speed, 100);
            assert_eq!(summary.stars, 3);
        });
    }

    /// The piece plays to its end past a loop on its first measure.
    #[gpui_kit::test]
    fn a_loop_cleared_within_the_tick_that_ends_the_piece_leaves_its_run_whole(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_a(cx);
            t.set_b(cx);
            t.next_measure(cx);
            t.look(cx);
            play_but_the_last_note(t, NOTES / 2, cx);
            assert_eq!(t.practice.looped(), Some((0, 0)));
            clear_loop(t, cx);
            assert_eq!(t.practice.looped(), None);
            t.look(cx);
            // The run's own end: without its loop, the judge may be on another run already.
            let summary = t.end().expect("the run has its end").0;
            let missed: Vec<_> = summary
                .missed
                .iter()
                .map(|faults| (faults.measure, faults.missed))
                .collect();
            assert_eq!(missed, [(1, 1)], "the last note");
            assert_eq!(summary.feat.accuracy, Some(80));
        });
    }

    #[gpui_kit::test]
    fn the_wait_chosen_as_the_piece_ends_is_not_its_run_s(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            t.practice.set_keyboard(true, &t.player);
            ends_before_the_change(t, 0, cx);
            t.set_wait(true, cx);
            assert!(ended_meanwhile());
            assert!(t.practice.choice().wait, "the wait is had");
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.feat.accuracy, Some(90));
            assert!(!summary.feat.waited, "judged with the wait chosen since");
            assert_eq!(summary.stars, 3);
        });
    }

    /// A run played on a piano, which is unplugged as the piece ends: it was played, and is kept.
    #[gpui_kit::test]
    fn a_piano_unplugged_as_the_piece_ends_does_not_lose_its_run(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            ends_before_the_change(t, 0, cx);
            t.listen_to(MidiIn::start(Arc::new(FakePorts::new(&[], &[])), || None));
        });
        // The tick that sees it gone.
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        view.update(cx, |t, _| {
            assert!(ended_meanwhile());
            assert!(!t.practice.keyboard(), "the piano is gone");
            let (summary, shown) = t.end().expect("the run has its end");
            assert_eq!(summary.feat.accuracy, Some(90));
            assert_eq!(summary.stars, 3);
            assert!(shown, "its end stays on screen");
        });
    }

    #[gpui_kit::test]
    fn the_speed_chosen_as_the_piece_ends_is_not_its_run_s(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            ends_before_the_change(t, 0, cx);
        });
        choose_75(&view, cx);
        view.update(cx, |t, cx| {
            assert!(ended_meanwhile());
            assert_eq!(t.player.clock.speed().percent(), 75);
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.feat.accuracy, Some(90));
            assert_eq!(summary.feat.speed, 100, "judged at the speed chosen since");
            assert_eq!(summary.stars, 3);
        });
    }

    #[gpui_kit::test]
    fn a_loop_cleared_as_the_piece_ends_leaves_its_run_whole(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_a(cx);
            t.set_b(cx);
            t.next_measure(cx);
            t.look(cx);
            ends_before_the_change(t, NOTES / 2, cx);
            clear_loop(t, cx);
            assert!(ended_meanwhile());
            assert_eq!(t.practice.looped(), None);
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            let missed: Vec<_> = summary
                .missed
                .iter()
                .map(|faults| (faults.measure, faults.missed))
                .collect();
            assert_eq!(missed, [(1, 1)], "the last note");
            assert_eq!(summary.feat.accuracy, Some(80));
        });
    }

    /// The loop's next pass was owed already, and is never played: the piece goes on to its end.
    #[gpui_kit::test]
    fn a_loop_cleared_right_before_the_piece_ends_with_it_misses_nothing_more(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.next_measure(cx);
            t.set_a(cx);
            t.set_b(cx);
            t.look(cx);
            assert_eq!(t.practice.looped(), Some((1, 1)));
            play_to_the_last_note(t, NOTES / 2, cx);
            clear_loop(t, cx);
            go_to(&t.player.clock, NOTES * 500);
            assert!(!t.player.clock.playing(), "the piece is over");
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            let missed: Vec<_> = summary
                .missed
                .iter()
                .map(|faults| (faults.measure, faults.missed))
                .collect();
            assert_eq!(missed, [(1, 1)], "the last note");
            assert_eq!(summary.feat.accuracy, Some(80));
        });
    }

    /// The runs said to have ended, for the play screen to keep, once `change` is made of the hands
    /// as the piece ends.
    fn runs_kept(
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut Transport, &mut Context<Transport>),
    ) -> Vec<Summary> {
        let (view, cx) = transport(cx);
        let kept = Rc::new(RefCell::new(Vec::new()));
        let hands = Rc::new(RefCell::new(Vec::new()));
        let (keeps, played) = (kept.clone(), hands.clone());
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, ended: &Ended, _| {
                keeps.borrow_mut().push(ended.0.clone());
                if let What::RunEnded { hands, .. } = ended.2 {
                    played.borrow_mut().push(hands);
                }
            })
            .detach();
        });
        view.update(cx, |t, cx| {
            t.set_aid(false);
            ends_before_the_change(t, 0, cx);
            change(t, cx);
            assert!(ended_meanwhile());
            t.look(cx);
            assert!(t.end().is_none_or(|(_, shown)| !shown), "other hands now");
        });
        assert_eq!(hands.take(), [Playing::Right], "announced with other hands");
        kept.take()
    }

    #[gpui_kit::test]
    fn the_hands_chosen_as_the_piece_ends_do_not_lose_its_run(cx: &mut TestAppContext) {
        let kept = runs_kept(cx, |t, cx| t.set_playing(Playing::Both, cx));
        assert_eq!(kept.len(), 1, "the run is lost");
        assert_eq!(kept[0].feat.accuracy, Some(90));
        assert_eq!(kept[0].stars, 3);
    }

    /// The right hand alone, played to its end as its row is given to the left one: its best score is of the
    /// notes he played, not of those the right hand has now.
    #[gpui_kit::test]
    fn a_run_that_ends_as_the_rows_change_hands_is_kept_under_the_rows_it_was_played_with(
        cx: &mut TestAppContext,
    ) {
        use PartHand::{Left, Right};
        let (view, cx) = transport_playing(cx, Arc::new(Nothing), in_parts(2));
        let kept = Rc::new(RefCell::new(Vec::new()));
        let keeps = kept.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, ended: &Ended, _| {
                keeps.borrow_mut().push(ended.3.clone());
            })
            .detach();
        });
        view.update(cx, |t, cx| {
            assert_eq!(t.player.timeline.hands(), [Right, Left]);
            let clock = t.player.clock.clone();
            clock.play();
            for beat in [1, 2, 3, 5, 6, 7] {
                go_to(&clock, beat * 500);
                t.key(struck(&clock, 72 + (beat % 4) as u8), cx);
            }
            MEANWHILE.set(Some(Box::new(move || go_to(&clock, 4_000))));
            t.give_hands(&[Left, Right], cx);
            assert!(ended_meanwhile());
        });
        let played = progress::OneHand::of(Playing::Right, &[Right, Left]);
        assert!(played.is_some());
        assert_eq!(kept.take(), [played], "kept under the rows of other notes");
    }

    #[gpui_kit::test]
    fn the_parts_given_to_other_hands_as_the_piece_ends_do_not_lose_its_run(
        cx: &mut TestAppContext,
    ) {
        let kept = runs_kept(cx, |t, cx| t.give_hands(&[PartHand::Left], cx));
        assert_eq!(kept.len(), 1, "the run is lost");
        assert_eq!(kept[0].feat.accuracy, Some(90));
        assert_eq!(kept[0].stars, 3);
    }

    #[gpui_kit::test]
    fn a_piece_heard_to_its_end_without_a_piano_has_an_end_that_counts_nothing(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        let ended = Rc::new(std::cell::Cell::new(0));
        let count = ended.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, _: &super::Ended, _| {
                count.set(count.get() + 1)
            })
            .detach();
        });
        view.update(cx, |t, _| {
            t.listen_to(MidiIn::start(Arc::new(FakePorts::new(&[], &[])), || None));
        });
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        view.update(cx, |t, cx| t.toggle(cx));
        let to_the_end = |cx: &mut VisualTestContext| {
            for _ in 0..2 * NOTES {
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
            }
        };
        view.read_with(cx, |t, _| assert_eq!(t.heard(), None, "it only starts"));
        to_the_end(cx);
        view.read_with(cx, |t, _| {
            assert!(!t.player.clock.playing(), "the piece is over");
            assert_eq!(t.heard(), Some(Playing::Right));
            assert!(t.end().is_none() && t.counted().is_none());
        });
        assert_eq!(ended.get(), 0, "nothing is kept of it");

        // Heard again, with other hands and slower, then to its end once more.
        view.update(cx, |t, cx| {
            t.play_again_with(Playing::Both, cx);
            assert_eq!(t.heard(), None);
            t.play_again_at(50, cx);
            assert_eq!(t.player.clock.speed().percent(), 50);
        });
        to_the_end(cx);
        view.read_with(cx, |t, _| assert_eq!(t.heard(), Some(Playing::Both)));
    }

    /// A piece played to its end while its output is being made ready.
    fn ended_before_the_piano(
        cx: &mut TestAppContext,
    ) -> (Arc<Late>, Entity<Transport>, &mut VisualTestContext) {
        let piano = Arc::new(Late::default());
        let (view, cx) = transport_on(cx, piano.clone());
        view.update(cx, |t, cx| t.toggle(cx));
        for _ in 0..NOTES {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
        view.read_with(cx, |t, _| {
            assert_eq!(t.player.sound(), Sound::Preparing);
            assert!(!t.player.clock.playing(), "the piece is over");
            assert!(t.end().is_some_and(|(_, shown)| shown));
        });
        (piano, view, cx)
    }

    fn ready(piano: &Late, view: &Entity<Transport>, cx: &mut VisualTestContext) {
        piano.let_go.store(true, Relaxed);
        let started = Instant::now();
        while view.read_with(cx, |t, _| t.player.sound()) != Sound::Ready {
            assert!(started.elapsed() < Duration::from_secs(10), "not ready");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[gpui_kit::test]
    fn a_piece_that_ended_before_the_piano_was_ready_does_not_start_again_by_itself(
        cx: &mut TestAppContext,
    ) {
        let (piano, view, cx) = ended_before_the_piano(cx);
        ready(&piano, &view, cx);
        view.read_with(cx, |t, _| {
            assert!(!t.player.clock.playing(), "it started again by itself");
            assert!(!t.player.wants_to_play());
            assert_eq!(t.player.clock.snapshot().position_us, 5_000_000);
        });
    }

    #[gpui_kit::test]
    fn play_again_plays_while_the_piano_is_still_being_made_ready(cx: &mut TestAppContext) {
        let (piano, view, cx) = ended_before_the_piano(cx);
        view.update(cx, |t, cx| {
            t.play_again(cx);
            assert!(
                t.player.clock.playing(),
                "back at the start without playing"
            );
            assert_eq!(t.player.clock.snapshot().position_us, 0);
            assert!(!t.end().unwrap().1, "no end is shown as it plays");
        });
        ready(&piano, &view, cx);
        view.read_with(cx, |t, _| assert!(t.player.clock.playing()));
    }

    /// The output moves the piece from the moment it opens, a little before it is said to be ready.
    #[gpui_kit::test]
    fn a_piece_the_piano_ends_as_it_opens_does_not_start_again_by_itself(cx: &mut TestAppContext) {
        let piano = Arc::new(Late {
            plays_it_out: true,
            ..Late::default()
        });
        let (view, cx) = transport_on(cx, piano.clone());
        view.update(cx, |t, cx| t.toggle(cx));
        ready(&piano, &view, cx);
        view.read_with(cx, |t, _| {
            assert!(!t.player.clock.playing(), "it started again by itself");
            assert_eq!(t.player.clock.snapshot().position_us, 5_000_000);
        });
    }

    /// The piano ready right after the play asked of it, before the transport starts the clock.
    #[gpui_kit::test]
    fn a_play_asked_at_the_end_is_kept_however_soon_the_piano_is_ready(cx: &mut TestAppContext) {
        let (piano, view, cx) = ended_before_the_piano(cx);
        view.update(cx, |t, _| t.player.toggle());
        ready(&piano, &view, cx);
        view.read_with(cx, |t, _| {
            assert!(t.player.clock.playing(), "the play is lost");
            assert_eq!(t.player.clock.snapshot().position_us, 0);
        });
    }

    #[gpui_kit::test]
    fn a_run_without_the_notes_earns_the_third_star(cx: &mut TestAppContext) {
        assert_eq!(stars_of_a_run(cx, |_, _| {}, |_| {}), 3);
    }

    #[gpui_kit::test]
    fn the_notes_seen_once_the_piece_is_over_cost_nothing(cx: &mut TestAppContext) {
        assert_eq!(stars_of_a_run(cx, |_, _| {}, |t| t.set_aid(true)), 3);
    }

    #[gpui_kit::test]
    fn the_notes_brought_back_for_a_moment_cost_the_run_its_third_star(cx: &mut TestAppContext) {
        let midway = |t: &mut Transport, _: &Clock| {
            t.set_aid(true);
            t.set_aid(false);
        };
        let stars = stars_of_a_run(cx, midway, |_| {});
        assert_eq!(stars, 2);
    }

    #[gpui_kit::test]
    fn the_notes_brought_back_on_a_pause_cost_it_too(cx: &mut TestAppContext) {
        let midway = |t: &mut Transport, clock: &Clock| {
            clock.pause();
            t.set_aid(true);
            t.set_aid(false);
            clock.play();
        };
        let stars = stars_of_a_run(cx, midway, |_| {});
        assert_eq!(stars, 2);
    }

    /// The most one pass of the piece can earn: ten notes perfect, in a row.
    const ONE_PASS: u64 = 5_500;

    /// Goes to each of `notes` and strikes it.
    fn play_notes(t: &mut Transport, notes: std::ops::Range<usize>, cx: &mut Context<Transport>) {
        let clock = t.player.clock.clone();
        for n in notes {
            go_to(&clock, n * 500);
            t.key(struck(&clock, 60 + n as u8), cx);
        }
    }

    /// [`play_notes`], those `missed` left out.
    fn play_but(
        t: &mut Transport,
        notes: std::ops::Range<usize>,
        missed: &[usize],
        cx: &mut Context<Transport>,
    ) {
        for n in notes.filter(|n| !missed.contains(n)) {
            play_notes(t, n..n + 1, cx);
        }
    }

    /// Plays from the note `first` to the end of the piece, and looks at it.
    fn play_out(t: &mut Transport, first: usize, cx: &mut Context<Transport>) {
        play_notes(t, first..NOTES, cx);
        go_to(&t.player.clock, NOTES * 500);
        assert!(!t.player.clock.playing(), "the piece is over");
        t.look(cx);
    }

    /// What the run that just ended does to a piece whose best score at full speed was `before`, and
    /// the best score kept then.
    fn kept_over(before: u64, t: &Transport) -> (Outcome, u64) {
        let (summary, shown) = t.end().expect("the run has its end");
        assert!(shown);
        let mut progress = progress::Progress::default();
        progress.best.insert(100, before);
        let outcome = progress.add(Run::of(summary, 1_700_000_000));
        (outcome, progress.best[&100])
    }

    /// The run that just ended leaves the best score as it was, `before`, and says no new one.
    fn assert_no_best(before: u64, t: &Transport) {
        let (outcome, best) = kept_over(before, t);
        assert_eq!(best, before, "a best score the piece did not earn");
        assert!(!outcome.new_best && !outcome.counted);
        assert_eq!(
            t.best_speed(),
            None,
            "a best score is still shown beside it"
        );
    }

    fn assert_a_best(t: &Transport) {
        let (outcome, best) = kept_over(10, t);
        assert!(
            outcome.new_best && outcome.counted,
            "an earned best is lost"
        );
        assert_eq!(best, t.end().unwrap().0.standing.score);
        assert_eq!(t.best_speed(), Some(100));
    }

    /// The whole piece without a fault, the wait turned on between two notes and off once it has
    /// stopped the music at the next: each note is struck with the wait off.
    fn play_past_a_wait_turned_off(t: &mut Transport, cx: &mut Context<Transport>) {
        t.set_aid(false);
        let clock = t.player.clock.clone();
        clock.play();
        play_notes(t, 0..2, cx);
        go_to(&clock, 700);
        t.set_wait(true, cx);
        go_to(&clock, 1_500);
        t.look(cx);
        assert!(clock.held(), "the music waits");
        assert_eq!(clock.snapshot().position_us, 1_000_000);
        t.set_wait(false, cx);
        play_out(t, 2, cx);
        let judged = t.judge.as_ref().unwrap().run().judgements();
        assert_eq!(judged.len(), NOTES);
        assert!(judged.iter().all(|one| one.timed), "none under the wait");
    }

    #[gpui_kit::test]
    fn the_wait_turned_off_where_it_stopped_the_music_leaves_no_best_score(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            play_past_a_wait_turned_off(t, cx);
            assert_no_best(10, t);
        });
    }

    #[gpui_kit::test]
    fn the_wait_turned_off_where_it_stopped_the_music_leaves_no_star(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            play_past_a_wait_turned_off(t, cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.stars, 0);
            assert!(summary.feat.waited, "the end says why");
        });
    }

    #[gpui_kit::test]
    fn the_wait_turned_off_before_the_music_starts_costs_nothing(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            t.set_wait(true, cx);
            t.look(cx);
            t.set_wait(false, cx);
            t.player.clock.play();
            play_out(t, 0, cx);
            assert_a_best(t);
            assert_eq!(t.end().unwrap().0.stars, 3);
        });
    }

    /// Each key arrives a latency after it was struck: the window of the note at the pause is still
    /// open, and he strikes it as the music goes on.
    #[gpui_kit::test]
    fn the_wait_seen_on_a_pause_alone_costs_nothing_whatever_the_latency(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.latency_ms = 200.;
            t.judge = t.new_judge();
            let clock = t.player.clock.clone();
            clock.play();
            for n in 0..NOTES {
                if n == 5 {
                    go_to(&clock, n * 500 + 400);
                    clock.pause();
                    t.set_wait(true, cx);
                    t.look(cx);
                    t.set_wait(false, cx);
                    clock.play();
                } else {
                    go_to(&clock, n * 500 + 200);
                }
                t.key(struck(&clock, 60 + n as u8), cx);
            }
            go_to(&clock, NOTES * 500);
            t.look(cx);
            assert_a_best(t);
        });
    }

    /// Slower, the window of the note at the pause is shorter in the piece.
    #[gpui_kit::test]
    fn the_wait_and_a_speed_seen_on_a_pause_alone_cost_nothing(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            play_notes(t, 0..5, cx);
            go_to(&clock, 2_700);
            clock.pause();
            t.set_wait(true, cx);
            t.set_speed(50, cx);
            t.look(cx);
            t.set_speed(100, cx);
            t.set_wait(false, cx);
            clock.play();
            t.key(struck(&clock, 65), cx);
            play_out(t, 6, cx);
            assert_a_best(t);
        });
    }

    #[gpui_kit::test]
    fn no_best_shows_once_notes_are_passed_over_until_the_piece_is_played_again(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            play_notes(t, 0..3, cx);
            assert_eq!(t.best_speed(), Some(100));
            clock.seek_ms(2_500.);
            t.look(cx);
            assert_eq!(t.best_speed(), None, "two notes were passed over");
            play_out(t, 5, cx);
            assert_eq!(t.best_speed(), None);
            clock.seek_ms(0.);
            clock.play();
            t.look(cx);
            assert_eq!(t.best_speed(), Some(100), "another run");
        });
    }

    #[gpui_kit::test]
    fn the_wait_on_for_less_than_a_tick_leaves_no_best_score(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            play_notes(t, 0..NOTES / 2, cx);
            go_to(&clock, 2_200);
            t.set_wait(true, cx);
            t.set_wait(false, cx);
            play_out(t, NOTES / 2, cx);
            assert_no_best(10, t);
        });
    }

    #[gpui_kit::test]
    fn a_machine_that_stalls_changes_nothing_of_a_run(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            for n in 0..3 {
                go_to(&clock, n * 500);
                std::thread::sleep(Duration::from_millis(60));
                t.key(struck(&clock, 60 + n as u8), cx);
            }
            let said = t.judge.as_ref().unwrap().run().judgements();
            let offsets: Vec<_> = said.iter().map(|one| one.offset_ms).collect();
            assert_eq!(offsets, [Some(0.); 3], "judged by the machine's time");
        });
    }

    /// The piece from its start, its first measure played once for each of `passes`, looped when there
    /// are several, then the second: each a list of the notes missed, the others struck on time. The
    /// accuracy and the stars of the run.
    fn after_loops(
        t: &mut Transport,
        passes: &[&[usize]],
        second: &[usize],
        cx: &mut Context<Transport>,
    ) -> (Option<u32>, u8) {
        let clock = t.player.clock.clone();
        let (last, looped) = passes.split_last().expect("it is played");
        clock.seek_ms(0.);
        t.look(cx);
        if !looped.is_empty() {
            t.set_a(cx);
            t.set_b(cx);
        }
        clock.play();
        t.look(cx);
        for missed in looped {
            play_but(t, 0..NOTES / 2, missed, cx);
            go_to(&clock, 2_500);
            assert_eq!(clock.snapshot().position_us, 0, "round again");
            t.look(cx);
        }
        play_but(t, 0..NOTES / 2, last, cx);
        go_to(&clock, 2_200);
        clear_loop(t, cx);
        t.look(cx);
        play_but(t, NOTES / 2..NOTES, second, cx);
        go_to(&clock, NOTES * 500);
        t.look(cx);
        let summary = t.end().expect("the run has its end").0;
        assert!(summary.feat.whole);
        (summary.feat.accuracy, summary.stars)
    }

    #[gpui_kit::test]
    fn an_easy_passage_looped_raises_neither_the_accuracy_nor_the_stars(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            let plain = after_loops(t, &[&[]], &[6, 8], cx);
            assert_eq!(plain, (Some(80), 0));
            let looped = after_loops(t, &[&[], &[], &[]], &[6, 8], cx);
            assert_eq!(looped, plain, "the loop earned it");
        });
    }

    #[gpui_kit::test]
    fn a_bar_played_badly_then_looped_until_right_raises_neither(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            let plain = after_loops(t, &[&[1, 3]], &[], cx);
            assert_eq!(plain, (Some(80), 0));
            let looped = after_loops(t, &[&[1, 3], &[], &[]], &[], cx);
            assert_eq!(looped, plain, "the first time counts");
        });
    }

    #[gpui_kit::test]
    fn mistakes_made_only_in_a_later_pass_lower_neither(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            let plain = after_loops(t, &[&[]], &[], cx);
            assert_eq!(plain, (Some(100), 3));
            let looped = after_loops(t, &[&[], &[1, 3], &[1, 3]], &[], cx);
            assert_eq!(looped, plain, "the first time counts");
        });
    }

    /// The id of a piece of the library.
    const PIECE: &str = "0123456789abcdef01234567";

    /// The falling notes are hidden, and another step starts.
    fn another_step(t: &mut Transport, drive: &Drive, cx: &mut Context<Transport>) {
        t.set_aid(false);
        t.drive(drive, cx);
    }

    /// A step of the guide, its second note of three left out; `then` is done once its time has run
    /// out, before a tick sees it. What was counted, and the keys recorded as missed.
    fn missed_right_before(
        cx: &mut TestAppContext,
        then: fn(&mut Transport, &Drive, &mut Context<Transport>),
    ) -> (Counted, Vec<u8>) {
        cx.executor().allow_parking();
        let home = tempfile::tempdir().unwrap();
        let store = sessions::Store::at(home.path().join("sessions"));
        let notes = [(60, 0.), (61, 1_000.), (62, 1_200.)]
            .map(|(key, on_ms)| Note {
                key,
                velocity: 80,
                on_ms,
                off_ms: on_ms + 100.,
                hand: Hand::Right,
                part: 0,
                measure: 0,
                element: None,
            })
            .to_vec();
        let timeline = Timeline::new(notes, vec![0.], 4_000.);
        let (view, cx) = transport_playing(cx, Arc::new(Nothing), timeline);
        let counted = view.update(cx, |t, cx| {
            let about = sessions::About {
                piece: PIECE.into(),
                ..Default::default()
            };
            t.record(store.clone(), about, cx);
            let drive = Drive {
                measures: 0..1,
                step: Step {
                    playing: Playing::Right,
                    speed: 100,
                    wait: false,
                },
            };
            t.drive(&drive, cx);
            let clock = t.player.clock.clone();
            t.key(struck(&clock, 60), cx);
            go_to(&clock, 1_200);
            t.key(struck(&clock, 62), cx);
            t.look(cx);
            assert_eq!(t.earned().longest, 2, "the note between is not missed yet");
            go_to(&clock, 1_360);
            then(t, &drive, cx);
            t.stop_recording();
            t.earned()
        });
        let past = store.past(PIECE, None, |ms| ms).unwrap();
        let missed = past
            .sessions
            .iter()
            .flat_map(|it| store.session(PIECE, &it.name).unwrap().notes)
            .filter(|note| note.grade == Some(Grade::Missed))
            .map(|note| note.key)
            .collect();
        (counted, missed)
    }

    #[gpui_kit::test]
    fn a_note_missed_right_before_a_step_starts_ends_the_row(cx: &mut TestAppContext) {
        let (counted, _) = missed_right_before(cx, another_step);
        assert_eq!(counted.longest, 1, "the miss is not counted");
        assert_eq!(counted.points, 300, "no point is taken away");
    }

    #[gpui_kit::test]
    fn a_note_missed_right_before_a_step_starts_is_recorded(cx: &mut TestAppContext) {
        let (_, missed) = missed_right_before(cx, another_step);
        assert_eq!(missed, [61], "the miss is not recorded");
    }

    #[gpui_kit::test]
    fn a_note_missed_right_before_the_guide_is_left_is_recorded(cx: &mut TestAppContext) {
        let (_, missed) = missed_right_before(cx, |t, _, cx| {
            t.whole_piece(cx);
        });
        assert_eq!(missed, [61], "no tick saw it");
    }

    /// What is looped ends where it is, the piece going on.
    fn clear_loop(t: &mut Transport, cx: &mut Context<Transport>) {
        t.change(cx, |practice, player| practice.clear_loop(player));
    }

    /// The first measure played twice, looped, then the piece to its end.
    fn play_past_a_loop(t: &mut Transport, cx: &mut Context<Transport>) {
        t.set_a(cx);
        t.set_b(cx);
        t.look(cx);
        let clock = t.player.clock.clone();
        clock.play();
        play_notes(t, 0..NOTES / 2, cx);
        go_to(&clock, 2_500);
        assert_eq!(clock.snapshot().position_us, 0, "round again");
        t.look(cx);
        play_notes(t, 0..NOTES / 2, cx);
        go_to(&clock, 2_200);
        clear_loop(t, cx);
        t.look(cx);
        play_out(t, NOTES / 2, cx);
        let score = t.end().expect("the run has its end").0.standing.score;
        assert!(score > ONE_PASS, "{score}: the loop's notes are counted");
    }

    #[gpui_kit::test]
    fn a_passage_looped_on_the_way_sets_no_best_score(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            play_past_a_loop(t, cx);
            assert_no_best(ONE_PASS, t);
        });
    }

    #[gpui_kit::test]
    fn a_passage_gone_back_to_on_the_way_sets_no_best_score(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            clock.play();
            play_notes(t, 0..NOTES / 2, cx);
            clock.seek_ms(0.);
            t.look(cx);
            play_out(t, 0, cx);
            assert_no_best(ONE_PASS, t);
        });
    }

    /// What a run did to its best score is no more the next one's.
    #[gpui_kit::test]
    fn the_piece_played_again_after_a_loop_and_a_wait_can_set_a_best_score(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            let clock = t.player.clock.clone();
            let again = |t: &mut Transport, cx: &mut Context<Transport>| {
                clock.seek_ms(0.);
                clock.play();
                t.look(cx);
            };
            play_past_a_loop(t, cx);
            again(t, cx);
            play_out(t, 0, cx);
            assert_a_best(t);
            again(t, cx);
            play_past_a_wait_turned_off(t, cx);
            again(t, cx);
            play_out(t, 0, cx);
            assert_a_best(t);
        });
    }

    #[gpui_kit::test]
    fn one_hand_of_two_played_to_the_end_sets_its_own_best_score_alone(cx: &mut TestAppContext) {
        let in_turn = |n: usize| match n % 2 {
            0 => Hand::Right,
            _ => Hand::Left,
        };
        let (view, cx) = transport_of(cx, Arc::new(Nothing), in_turn);
        view.update(cx, |t, cx| {
            t.player.clock.play();
            for n in (0..NOTES).step_by(2) {
                play_notes(t, n..n + 1, cx);
            }
            go_to(&t.player.clock, NOTES * 500);
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.struck, (5, 5), "all of his hand");
            let run = Run::of(summary, 1_700_000_000);
            let (outcome, best) = kept_over(10, t);
            assert_eq!((best, outcome.counted), (10, false));
            assert_eq!(t.best_speed(), Some(100));
            let hand = t.one_hand().expect("it is one of two");
            let mut progress = progress::Progress::default();
            let kept = progress.add_with(run.clone(), Some(&hand)).one_hand;
            assert!(kept.is_some_and(|kept| kept.hand == Some(Hand::Right)));
            assert_eq!(progress.best_of(Some(&hand), 100), Some(run.score));
        });
    }

    #[test]
    fn rework_goes_to_half_speed_from_full_and_three_quarters_and_to_a_quarter_from_half() {
        let missed = [Faults {
            measure: 2,
            missed: 1,
            ..Faults::default()
        }];
        let slowed = |run| rework(&missed, run, &REWORK_SPEEDS).unwrap().speed;
        assert_eq!(slowed(100), 50);
        assert_eq!(slowed(75), 50);
        assert_eq!(slowed(50), 25);
    }

    #[test]
    fn the_download_shows_its_progress() {
        let text = sound_text(
            &Sound::Preparing,
            Stage::Downloading,
            (3 << 20, 6 << 20),
            &SMALL_PIANO,
            None,
        );
        assert_eq!(
            text,
            "Downloading the piano (Upright piano (small)): 50 % (3.0 of 6.0 MiB)"
        );
        let first = sound_text(&Sound::Off, Stage::Idle, (0, 0), &SMALL_PIANO, None);
        assert!(first.contains("first time you play"));
        assert!(
            sound_text(
                &Sound::Failed("no audio output".into()),
                Stage::Idle,
                (0, 0),
                &SMALL_PIANO,
                None
            )
            .ends_with("no audio output")
        );
    }

    #[test]
    fn a_midi_output_is_named_and_has_no_download() {
        let output = Some("MIDI output “Digital Piano”");
        let said = |sound: Sound, stage| sound_text(&sound, stage, (0, 0), &SMALL_PIANO, output);
        assert_eq!(
            said(Sound::Ready, Stage::Idle),
            "Playing on the MIDI output “Digital Piano”."
        );
        assert!(!said(Sound::Off, Stage::Idle).contains("downloaded"));
        assert!(said(Sound::Preparing, Stage::Idle).starts_with("Opening the MIDI output"));
    }
}
