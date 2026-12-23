//! The transport of a piece: play and pause, seek by measure, speed, practice (the hands the
//! player plays, the wait, the A–B loop: `practice.rs`), and what the built-in piano is doing
//! (its SoundFont's download, with its progress). A bar built from the kit's own components,
//! under the play screen (`play_screen.rs`).
//!
//! It holds the [`Player`], and moves its clock by the wall clock while the piano does not
//! (`wall_clock.rs`): a piece played before its SoundFont is there, or with no audio output,
//! goes on in silence. A change of the hands or of the wait is said ([`Choice`] as an event),
//! for the play screen to keep it with the piece.
//!
//! It holds the judge of the run too (`judge.rs`): each key from MIDI in goes to it with the
//! instant it arrived, and each tick tells it time moved on. Hands changed, the run starts again.
//! What the judge says is counted (`tally.rs`: score, combo, accuracy, said in the practice row)
//! and flashed (`flash.rs`: drawn by the play screen on the notes and the keys).
//!
//! When a run ends at the end of the piece, its end (`run_end.rs`) is made here, for the play
//! screen to show over the piece (and to keep with it: [`Ended`]): what it says, its stars, its
//! Rework. Whether the falling notes
//! were shown during the run, on a pause too (the aid, which the third star asks to be gone), is
//! followed here too, the play screen saying what it shows.
//!
//! While the practice ladder (`rail.rs`) is on screen, what it leads is not offered here: the hands,
//! the wait, the speed and the loop. A run it leads has no end and earns no star. Play is asked of
//! the play screen ([`Asked`]): the ladder may have something to start.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::{
    Button, Icon, Select, SelectOption, Switch, Type as _, icon, palette, space,
};
use gpui_kit::*;

use crate::coach::Drive;
use crate::daily;
use crate::flash::{self, Flashes};
use crate::icons;
use crate::judge::{Judgement, Live, PlayedBy};
use crate::midi_in::{MidiIn, Played};
use crate::pixel;
use crate::player::{Player, Sound};
use crate::practice::{self, Choice, Playing, Practice};
use crate::run_end::{self, Summary};
use crate::soundfont::Stage;
use crate::tally::{self, Tally};
use crate::timeline::PartHand;
use crate::wall_clock::WallClock;

/// How often the view looks at the clock while something moves.
const REFRESH: Duration = Duration::from_millis(33);

/// How long the app waits for the output to close when it quits.
const QUIT_WAIT: Duration = Duration::from_millis(500);

/// The speeds offered, in percent: the clock takes any from 25 to 100.
const SPEEDS: [u32; 4] = [25, 50, 75, 100];

/// The speeds Rework slows to, among [`SPEEDS`]: from full speed it goes to half, not to 75 %.
const REWORK_SPEEDS: [u32; 2] = [25, 50];

/// The end of the run that ended last, and whether it is shown.
struct End {
    summary: Summary,
    /// Its judge's run: one more, and another run started.
    run: u64,
    shown: bool,
}

pub struct Transport {
    player: Player,
    /// Each measure's name as the score prints it, in the order of play; empty for a piece with
    /// no score, whose measures are counted.
    names: Vec<SharedString>,
    practice: Practice,
    /// Whether a keyboard is listened to is looked at here, for the wait.
    midi_in: MidiIn,
    wall: WallClock,
    /// What the player said last about its output (it was replaced), kept on screen.
    notice: Option<String>,
    /// The judge of the run; none while the player listens.
    judge: Option<Live>,
    /// What the judge said, counted.
    tally: Tally,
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
    ladder: LadderAt,
    _refresh: Task<()>,
}

/// Where the piece's practice ladder is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LadderAt {
    /// The piece has none.
    #[default]
    Absent,
    /// On screen, beside the piece.
    Shown,
    /// Left, to play freely.
    Left,
}

/// What the bar's buttons ask of the play screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Play, or pause.
    Play,
    /// Back to the ladder.
    Ladder,
}

/// A run ended and its end was made: said once, for the play screen to keep it with the piece
/// (`progress.rs`).
pub struct Ended(pub Summary);

impl EventEmitter<Choice> for Transport {}
impl EventEmitter<Ended> for Transport {}
impl EventEmitter<Asked> for Transport {}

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
        practice.set_keyboard(midi_in.listening_to_any(), &player);
        practice.apply(&player);
        let refresh = cx.spawn(async move |this, cx| {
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
                            this.change(cx, |practice, player| {
                                practice.set_keyboard(keyboard, player)
                            });
                            cx.notify();
                        }
                        // Idle, nothing changes: no frame to draw.
                        if this.player.wants_to_play() || sound == Sound::Preparing {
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
            practice.choice().playing,
            latency_ms,
            &player.clock,
        );
        Self {
            player,
            names,
            practice,
            midi_in,
            wall: WallClock::default(),
            notice: None,
            judge,
            tally: Tally::default(),
            flashes: Rc::new(RefCell::new(Flashes::default())),
            latency_ms,
            engraved,
            aid: true,
            aided: false,
            begun: false,
            aided_run: 0,
            end: None,
            ladder: LadderAt::Absent,
            _refresh: refresh,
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
        let ended = self.look_at_the_end(PlayedBy::now(&self.player.clock), cx);
        if let Some(judge) = &mut self.judge {
            judge.tick(&self.player.clock);
        }
        let judged = self.catch_up();
        self.follow_aid();
        self.look_for_the_end(cx) || judged || ended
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
        let judged = self.catch_up();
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
        change: impl FnOnce(&mut Practice, &Player) -> T,
    ) -> T {
        self.look_if_stopped(cx);
        let before = PlayedBy::now(&self.player.clock);
        let changed = change(&mut self.practice, &self.player);
        self.look_at_the_end(before, cx);
        changed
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
        let summary = Summary::of(
            judge.run().judgements(),
            judge.owed(),
            self.aided,
            self.engraved,
            &REWORK_SPEEDS,
        );
        cx.emit(Ended(summary.clone()));
        self.end = Some(End {
            summary,
            run,
            shown: true,
        });
        true
    }

    /// Rework of the run that ended, while its end is closed and no other run started: the
    /// practice row offers it again.
    fn rework_at_hand(&self) -> Option<&run_end::Plan> {
        let judge = self.judge.as_ref()?;
        let end = self.end.as_ref()?;
        let at_hand = judge.ended()
            && end.run == judge.runs()
            && !end.shown
            && self.practice.reworking().is_none();
        end.summary.rework.as_ref().filter(|_| at_hand)
    }

    /// The end of the run that ended last, and whether it is shown; none before one ended.
    pub fn end(&self) -> Option<(&Summary, bool)> {
        self.end.as_ref().map(|end| (&end.summary, end.shown))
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
        self.close_end(cx);
        if self.practice.reworking().is_some() {
            self.practice.clear_loop(&self.player);
        }
        self.player.clock.seek_ms(0.);
        if !self.player.wants_to_play() {
            self.toggle(cx);
        }
    }

    /// Rework of the run that ended: its measures most missed, looped, slowed, played at once.
    pub fn rework(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.end.as_ref().and_then(|end| end.summary.rework.clone()) else {
            return;
        };
        self.close_end(cx);
        self.practice.rework(plan, &self.player);
        if !self.player.wants_to_play() {
            self.toggle(cx);
        }
    }

    /// The judgements, as the views draw them.
    pub fn flashes(&self) -> &flash::Shared {
        &self.flashes
    }

    /// Counts and flashes what the judge said since the last time; whether it said anything.
    fn catch_up(&mut self) -> bool {
        let Some(judge) = &self.judge else {
            return false;
        };
        let new = self.tally.follow(judge.runs(), judge.run().judgements());
        let now = Instant::now();
        let mut flashes = self.flashes.borrow_mut();
        for judgement in new {
            flashes.add(judgement, now);
        }
        !new.is_empty()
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
        if let Some(judge) = &mut self.judge {
            judge.key(played, &self.player.clock);
        }
        let judged = self.catch_up();
        let released =
            self.practice
                .key(played.key, played.velocity, played.at, &self.player.clock);
        if judged || released {
            cx.notify();
        }
    }

    /// What the judge said, for the ladder: its run, all of that run's judgements, and the pass it
    /// last said over. None while the player listens.
    pub fn judged(&self) -> Option<(u64, &[Judgement], Option<u32>)> {
        let judge = self.judge.as_ref()?;
        Some((judge.runs(), judge.run().judgements(), judge.played()))
    }

    pub fn set_ladder(&mut self, ladder: LadderAt, cx: &mut Context<Self>) {
        if self.ladder != ladder {
            self.ladder = ladder;
            cx.notify();
        }
    }

    /// Pauses before another judge is made for the ladder, or out of it. A run played freely may
    /// have ended since the last tick: it is kept. The buffer being rendered may still end the piece
    /// after this look; coming back to the ladder paused it well before.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let before = PlayedBy::now(&self.player.clock);
        self.player.pause();
        self.look_at_the_end(before, cx);
    }

    /// The piece is about to be left, and no tick comes any more: what happened since the last one is
    /// looked at, a run that ended or a pass of the ladder's.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.look(cx);
        if let Some(judge) = self.judge.as_ref().filter(|judge| !judge.ended())
            && self.practice.led().is_none()
        {
            cx.emit(Ended(Summary::of(
                judge.run().judgements(),
                judge.owed(),
                self.aided,
                self.engraved,
                &REWORK_SPEEDS,
            )));
        }
    }

    /// Plays what the ladder asks, from its first measure, with a judge of its own.
    pub fn drive(&mut self, drive: &Drive, cx: &mut Context<Self>) {
        self.stop(cx);
        self.practice.lead(drive, &self.player);
        self.player.seek_measure(drive.measures.start);
        self.judge_anew(self.new_judge());
        self.toggle(cx);
    }

    /// Out of the ladder: paused where the piece stands, the player's own settings back.
    pub fn leave_ladder(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.practice.unlead(&self.player);
        self.judge_anew(self.new_judge());
        cx.notify();
    }

    /// Out of the ladder: the piece from its start, whole, with the player's own settings.
    pub fn play_whole(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.practice.unlead(&self.player);
        self.practice.clear_loop(&self.player);
        self.player.clock.seek_ms(0.);
        self.judge_anew(self.new_judge());
        self.toggle(cx);
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.player.pause();
        cx.notify();
    }

    pub fn set_playing(&mut self, playing: Playing, cx: &mut Context<Self>) {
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
        cx.emit(self.practice.choice());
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
        self.practice.hands_given(&self.player);
        self.judge_anew(self.new_judge());
        self.end = None;
        *self.flashes.borrow_mut() = Flashes::default();
        cx.notify();
    }

    /// A judge of the hands played now, from where the piece stands.
    fn new_judge(&self) -> Option<Live> {
        Live::new(
            &self.player.timeline,
            self.practice.playing(),
            self.latency_ms,
            &self.player.clock,
        )
    }

    /// Other notes owed: another run, `judge`'s ([`Transport::new_judge`]).
    fn judge_anew(&mut self, judge: Option<Live>) {
        // An end left before is no end of the new judge's run.
        self.player.clock.take_end_left();
        self.judge = judge;
        self.tally = Tally::default();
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
    }

    /// A wait that cannot be had (listening, no keyboard) is not turned on.
    pub fn set_wait(&mut self, wait: bool, cx: &mut Context<Self>) {
        if self.change(cx, |practice, player| practice.set_wait(wait, player)) {
            cx.emit(self.practice.choice());
            cx.notify();
        }
    }

    fn set_speed(&mut self, percent: u32, cx: &mut Context<Self>) {
        self.change(cx, |_, player| player.set_speed(percent));
        cx.notify();
    }

    /// `a` and `b`: the loop starts, or ends, with the measure the piece is in.
    pub fn set_a(&mut self, cx: &mut Context<Self>) {
        self.change(cx, Practice::set_a);
        cx.notify();
    }

    pub fn set_b(&mut self, cx: &mut Context<Self>) {
        self.change(cx, Practice::set_b);
        cx.notify();
    }

    pub fn clear_loop(&mut self, cx: &mut Context<Self>) {
        self.change(cx, Practice::clear_loop);
        cx.notify();
    }

    /// Plays, or pauses. Until the piano is ready the clock starts at once and the wall clock
    /// moves it: the piece is seen going on, and heard from when the piano can.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        // The run that just ended is over before another starts.
        self.look_if_stopped(cx);
        // Asked before: an output that fails at once takes the wish to play away with it, and the
        // piece still goes on in silence.
        let plays = !self.player.wants_to_play();
        self.player.toggle();
        if plays && self.player.sound() != Sound::Ready {
            self.player.clock.play();
        }
        // The run starts with what is shown now.
        self.look(cx);
        cx.notify();
    }

    /// The measure the piece is in, as the score names it, and how many measures it plays.
    fn measure_text(&self, index: usize) -> String {
        let count = self.player.timeline.measure_count();
        match self.names.get(index) {
            Some(name) if self.names.len() == count => {
                format!("Measure {name} ({} of {count})", index + 1)
            }
            _ => format!("Measure {} of {count}", index + 1),
        }
    }

    /// Back to the start of the measure, or to the one before when already there; never out of the
    /// passage the ladder plays.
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
        let first = self.practice.led().map_or(0, |(first, _)| first);
        self.player.seek_measure(target.max(first));
    }

    pub fn next_measure(&mut self, cx: &mut Context<Self>) {
        self.look_if_stopped(cx);
        let next = self.player.clock.measure(&self.player.timeline) + 1;
        if self.practice.led().is_none_or(|(_, last)| next <= last) {
            self.player.seek_measure(next);
        }
    }
}

impl Transport {
    /// Whose chord the clock waits for, while it does.
    fn waiting(&self, cx: &App) -> Option<Stateful<Div>> {
        self.player.clock.held().then(|| {
            div()
                .id("transport-waiting")
                .flex_none()
                .ui_text()
                .text_color(palette(cx).acc)
                .whitespace_nowrap()
                .child(format!("Waiting for {}…", self.practice.playing().words()))
        })
    }

    /// Today's minutes of the daily goal, on a pause alone: nothing is said while the piece plays or
    /// waits.
    fn today(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        if self.player.wants_to_play() || self.player.clock.playing() {
            return None;
        }
        let (minutes, reached) = daily::current(cx)?.read(cx).today()?;
        let p = palette(cx);
        let said = match reached {
            true => format!("Goal reached: {minutes}"),
            false => minutes,
        };
        let tick = reached.then(|| icon(Icon::Check).text_color(p.ok));
        Some(
            div()
                .id("transport-goal")
                .aria_label(said.clone())
                .flex_none()
                .flex()
                .items_center()
                .gap(space::SM)
                .ui_text()
                .text_color(p.text)
                .whitespace_nowrap()
                .children(tick)
                .child(said)
                .test_support(),
        )
    }

    /// The run as it stands: score, combo, accuracy, once something was judged.
    fn tally_text(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let p = palette(cx);
        let said = self
            .judge
            .as_ref()
            .map(|_| tally::readout(&self.tally.standing()))
            .unwrap_or_default();
        (!said.is_empty()).then(|| {
            div()
                .id("transport-judged")
                .flex()
                .items_center()
                .gap(space::MD)
                .children(said.into_iter().map(|(what, value)| {
                    // The game's own figures are in pixel art, what else is said is text.
                    let value = match what {
                        "Score" | "Combo" | "Accuracy" => {
                            pixel::figure(&value, p.text).into_any_element()
                        }
                        _ => div()
                            .text_color(p.text)
                            .semibold()
                            .child(value)
                            .into_any_element(),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(space::XS)
                        .ui_text()
                        .whitespace_nowrap()
                        .child(div().text_color(p.mute).child(what))
                        .child(value)
                }))
                .test_support()
        })
    }

    /// The hands the player plays, the wait, and the loop, from the kit's components.
    fn practice_row(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let this = cx.entity();
        let choice = self.practice.choice();
        // Four choices: the kit's Segmented takes three at most, a Select the rest.
        let hands = {
            let this = this.clone();
            Select::new(
                "transport-hands",
                [
                    SelectOption::new("listen", "Listen").line("The computer plays the piece"),
                    SelectOption::new("right", "Right hand").line("The computer plays the left"),
                    SelectOption::new("left", "Left hand").line("The computer plays the right"),
                    SelectOption::new("both", "Both hands").line("The computer plays nothing"),
                ],
                choice.playing.index(),
            )
            .width(px(180.))
            .on_choose(move |index, _, cx| {
                this.update(cx, |t, cx| t.set_playing(Playing::ALL[index], cx))
            })
        };
        let wait = {
            let this = this.clone();
            let switch = Switch::new("transport-wait", choice.wait, "Wait for me (w)")
                .disabled(!self.practice.can_wait());
            let switch = if self.practice.keyboard() {
                switch
            } else {
                switch.hint("Plug in a MIDI keyboard: the wait listens to it")
            };
            switch.on_click(move |_, _, cx| {
                this.update(cx, |t, cx| {
                    let wait = !t.practice.choice().wait;
                    t.set_wait(wait, cx);
                })
            })
        };
        let waiting = self.waiting(cx);
        // Names that do not fit the measures played are not used (as `measure_text`).
        let names = self.names();
        let (looped, half) = (self.practice.looped(), self.practice.half_loop());
        let reworking = self.practice.reworking();
        let label = match reworking {
            Some(plan) => run_end::rework_text(plan, names),
            None => practice::loop_text(looped, half, names),
        };
        let looped = looped.is_some() || reworking.is_some();
        let tally = self.tally_text(cx);
        let ladder = (self.ladder == LadderAt::Left).then(|| {
            Button::secondary("transport-ladder", "Back to the ladder")
                .leading(icons::LADDER)
                .tooltip("Practise the piece step by step")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Asked::Ladder)))
        });
        let rework = self.rework_at_hand().map(|plan| {
            let this = this.clone();
            Button::secondary("transport-rework", format!("Rework at {} %", plan.speed))
                .leading(icons::REPEAT)
                .tooltip(format!(
                    "Loop {}, slowed",
                    run_end::measures_text(&plan.measures, names)
                ))
                .on_click(move |_, _, cx| this.update(cx, |t, cx| t.rework(cx)))
        });
        let set_a = {
            let this = this.clone();
            Button::secondary("transport-loop-a", "A")
                .tooltip("Loop from this measure (a)")
                .on_click(move |_, _, cx| this.update(cx, |t, cx| t.set_a(cx)))
        };
        let set_b = {
            let this = this.clone();
            Button::secondary("transport-loop-b", "B")
                .tooltip("Loop to this measure (b)")
                .on_click(move |_, _, cx| this.update(cx, |t, cx| t.set_b(cx)))
        };
        let clear = (looped || half.is_some()).then(|| {
            let this = this.clone();
            Button::quiet("transport-loop-clear", "Clear")
                .tooltip("No loop (l)")
                .on_click(move |_, _, cx| this.update(cx, |t, cx| t.clear_loop(cx)))
        });
        let looping = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(space::MD)
            .ml_auto()
            .children(ladder)
            .child(
                div()
                    .id("transport-loop")
                    .ui_text()
                    .text_color(if looped { p.text } else { p.mute })
                    .whitespace_nowrap()
                    .child(label),
            )
            .children(rework)
            .child(set_a)
            .child(set_b)
            .children(clear);
        // The loop and its buttons go under the rest where a run's figures leave them no room.
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(space::MD)
            .gap_y(space::SM)
            .child(
                div()
                    .ui_text()
                    .text_color(p.mute)
                    .whitespace_nowrap()
                    .child("You play (h)"),
            )
            .child(hands)
            .child(wait)
            .children(waiting)
            .children(tally)
            .child(looping)
    }
}

/// `m:ss`.
fn time_text(ms: f64) -> String {
    let seconds = (ms.max(0.) / 1e3) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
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

impl Render for Transport {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let this = cx.entity();
        let player = &self.player;
        let timeline = &player.timeline;
        let position = player.clock.position_ms();
        let measure = timeline.measure_at(position);
        let playing = player.wants_to_play();
        let speed = player.clock.speed().percent();
        let chosen = SPEEDS
            .iter()
            .position(|&s| s == speed)
            .unwrap_or(SPEEDS.len() - 1);

        let play = {
            let this = this.clone();
            Button::round(
                "transport-play",
                if playing { icons::PAUSE } else { Icon::Play },
                if playing {
                    "Pause (Space)"
                } else {
                    "Play (Space)"
                },
            )
            .on_click(move |_, _, cx| this.update(cx, |_, cx| cx.emit(Asked::Play)))
        };
        let previous = {
            let this = this.clone();
            Button::icon("transport-previous", icons::SKIP_BACK, "Previous measure").on_click(
                move |_, _, cx| {
                    this.update(cx, |t, cx| {
                        t.previous_measure(cx);
                        cx.notify();
                    })
                },
            )
        };
        let next = {
            let this = this.clone();
            Button::icon("transport-next", icons::SKIP_FORWARD, "Next measure").on_click(
                move |_, _, cx| {
                    this.update(cx, |t, cx| {
                        t.next_measure(cx);
                        cx.notify();
                    })
                },
            )
        };
        // Four choices, as the hands: a Select.
        let speeds = {
            let this = this.clone();
            Select::new(
                "transport-speed",
                SPEEDS.map(|speed| SelectOption::new(speed.to_string(), format!("{speed} %"))),
                chosen,
            )
            .width(px(104.))
            .on_choose(move |index, _, cx| this.update(cx, |t, cx| t.set_speed(SPEEDS[index], cx)))
        };

        let progress = player.progress();
        let state = player.sound();
        let output = player.output_label();
        let sound = sound_text(
            &state,
            progress.stage(),
            progress.bytes(),
            player.font(),
            output.as_deref(),
        );
        let downloading = progress.stage() == Stage::Downloading && state == Sound::Preparing;
        let cancel = downloading.then(|| {
            let this = this.clone();
            Button::quiet("transport-cancel-download", "Cancel").on_click(move |_, _, cx| {
                this.update(cx, |t, cx| {
                    t.player.cancel_download();
                    cx.notify();
                })
            })
        });
        let place = format!(
            "{}  ·  {} / {}",
            self.measure_text(measure),
            time_text(position),
            time_text(timeline.duration_ms()),
        );
        // The ladder leads: its rail says the hands, the wait and the speed. The run's figures have a
        // line of their own, as beside the rail the first has no room for them all; it is there
        // before them, so that nothing moves as they come and go, and asks for a keyboard meanwhile.
        // What the piece waits for goes under them, where it moves nothing either.
        let led = self.ladder == LadderAt::Shown;
        let practice = (!led).then(|| self.practice_row(cx));
        let speed = (!led).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(space::MD)
                .child(
                    div()
                        .ui_text()
                        .text_color(p.mute)
                        .whitespace_nowrap()
                        .child("Speed"),
                )
                .child(speeds)
        });
        let waiting = led.then(|| self.waiting(cx)).flatten();
        let figures = led.then(|| {
            let tally = self.tally_text(cx);
            let keyboard = (tally.is_none() && !self.practice.keyboard()).then(|| {
                div()
                    .id("transport-keyboard")
                    .ui_text()
                    .text_color(p.text)
                    .child("Plug in a MIDI keyboard: the ladder and the warm-up listen to it.")
            });
            div()
                .flex()
                .items_center()
                // As high as a figure.
                .min_h(px(6. * pixel::CELL))
                .children(tally)
                .children(keyboard)
        });

        div()
            .id("transport")
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(space::SM)
            .px(space::XL)
            .py(space::MD)
            .border_t_1()
            .border_color(p.line)
            .bg(p.bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(previous)
                    .child(play)
                    .child(next)
                    .child(
                        div()
                            .id("transport-position")
                            .ui_text()
                            .text_color(p.text)
                            .whitespace_nowrap()
                            .child(place),
                    )
                    .child(div().flex_1())
                    .children(self.today(cx))
                    .children(speed),
            )
            .children(practice)
            .children(figures)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(
                        div()
                            .id("transport-sound")
                            .flex_1()
                            // A long error wraps in the bar, which grows, not past the window.
                            .min_w_0()
                            .ui_text()
                            .text_color(p.mute)
                            .child(sound),
                    )
                    .children(waiting)
                    .children(cancel),
            )
            .children(
                self.notice
                    .clone()
                    .map(|notice| div().id("transport-notice").ui_text().child(notice)),
            )
            .test_support()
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

    use gpui_design_system::color::contrast;
    use gpui_design_system::motion::{ENTER, HOVER};
    use gpui_design_system::omarchy::palette_from_toml;
    use gpui_design_system::{Button, Identity, Palette, Theme, palette};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div, px, size,
    };

    use super::{Ended, REFRESH, REWORK_SPEEDS, Sound, Stage, Transport, sound_text, time_text};
    use crate::clock::Clock;
    use crate::judge::Grade;
    use crate::midi_in::{MidiIn, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::piano::Hands;
    use crate::player::{Audio, Player};
    use crate::practice::{Choice, Playing, Practice};
    use crate::run_end::{Faults, Summary, rework};
    use crate::soundfont::{Error, Fetcher, Progress, SMALL_PIANO};
    use crate::timeline::{Hand, Note, PartHand, Timeline};
    use crate::wall_clock::WallClock;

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

    /// How many notes the piece of [`transport`] has, one every 500 ms, the first at 0.
    const NOTES: usize = 10;

    /// The transport of a piece for the right hand, the wait off, in a window of GPUI's tests.
    fn transport(cx: &mut TestAppContext) -> (Entity<Transport>, &mut VisualTestContext) {
        transport_on(cx, Arc::new(Nothing))
    }

    /// [`transport`], sounded by `audio`. Its piece has two measures, of five notes each.
    fn transport_on(
        cx: &mut TestAppContext,
        audio: Arc<dyn Audio>,
    ) -> (Entity<Transport>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_design_system::init(Identity::new("Gamme"), cx);
            crate::pixel::register(cx);
        });
        let notes = (0..NOTES)
            .map(|n| Note {
                key: 60 + n as u8,
                velocity: 80,
                on_ms: n as f64 * 500.,
                off_ms: n as f64 * 500. + 400.,
                hand: Hand::Right,
                part: 0,
                measure: (n / 5) as u32,
                element: None,
            })
            .collect();
        let timeline = Timeline::new(notes, vec![0., 2500.], NOTES as f64 * 500.);
        let player = Player::new(
            timeline,
            PathBuf::new(),
            SMALL_PIANO,
            Arc::new(Nothing),
            audio,
        );
        let choice = Choice {
            playing: Playing::Right,
            wait: false,
        };
        let practice = Practice::new(choice, player.chords.clone());
        let midi_in = MidiIn::start(Arc::new(FakePorts::new(&[], &[])), || None);
        let (view, cx) = cx.add_window_view(move |_, cx| {
            Transport::new(player, Vec::new(), practice, midi_in, 0, true, cx)
        });
        cx.simulate_resize(size(px(1100.), px(760.)));
        cx.update(|window, cx| window.render_frame(cx));
        (view, cx)
    }

    /// Lets `by` go in the window, frame by frame.
    fn frames(cx: &mut VisualTestContext, by: Duration) {
        let step = Duration::from_millis(16);
        let mut gone = Duration::ZERO;
        while gone < by {
            cx.executor().advance_clock(step);
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            gone += step;
        }
    }

    /// Chooses 75 % in the bar, as the player does.
    fn choose_75(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.click("transport-speed", cx));
        frames(cx, HOVER * 2);
        cx.update(|window, cx| window.click("transport-speed-75", cx));
        frames(cx, ENTER * 2);
    }

    fn struck(key: u8) -> Played {
        Played {
            key,
            velocity: 90,
            at: Instant::now(),
        }
    }

    #[gpui_kit::test]
    fn three_quarters_speed_is_chosen_and_the_clock_and_the_judge_run_at_it(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        view.read_with(cx, |t, _| assert_eq!(t.player.clock.speed().percent(), 100));
        choose_75(cx);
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
            t.key(struck(60), cx);
            let run = t.judge.as_ref().unwrap().run().judgements();
            assert_eq!(run.len(), 1);
            assert_eq!(run[0].note, Some(0));
            assert_eq!(run[0].speed, 0.75);
            let late = run[0].offset_ms.unwrap();
            assert!(late >= 99.9, "{late}");
        });
    }

    #[gpui_kit::test]
    fn a_whole_run_at_three_quarters_speed_and_ninety_percent_earns_two_stars(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = transport(cx);
        choose_75(cx);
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
                    t.key(struck(60 + n as u8), cx);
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
                t.key(struck(60 + n as u8), cx);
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
                t.key(struck(60 + n as u8), cx);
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
        // The list is open before the piece ends: the choice alone falls within the tick.
        cx.update(|window, cx| window.click("transport-speed", cx));
        frames(cx, HOVER * 2);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            play_but_the_last_note(t, 0, cx);
        });
        cx.update(|window, cx| window.click("transport-speed-75", cx));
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
            t.clear_loop(cx);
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

    /// The wait was chosen with a keyboard, unplugged since: plugged in again, it is had again.
    #[gpui_kit::test]
    fn the_wait_a_keyboard_brings_back_as_the_piece_ends_is_not_its_run_s(cx: &mut TestAppContext) {
        let ports = FakePorts::new(&[], &["Keys:Keys 1 20:0"]);
        let midi_in = MidiIn::start(Arc::new(ports), || None);
        let started = Instant::now();
        while !midi_in.listening_to_any() {
            assert!(started.elapsed() < Duration::from_secs(10), "no keyboard");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (view, cx) = transport(cx);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            t.practice.set_keyboard(true, &t.player);
            t.set_wait(true, cx);
            t.practice.set_keyboard(false, &t.player);
            ends_before_the_change(t, 0, cx);
            t.listen_to(midi_in);
        });
        // The tick that sees the keyboard.
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        view.update(cx, |t, cx| {
            assert!(ended_meanwhile());
            assert!(t.practice.keyboard(), "the keyboard is seen");
            assert!(t.practice.choice().wait, "the wait is had");
            t.look(cx);
            let summary = t.end().expect("the run has its end").0;
            assert_eq!(summary.feat.accuracy, Some(90));
            assert!(!summary.feat.waited, "judged with the wait had since");
            assert_eq!(summary.stars, 3);
        });
    }

    #[gpui_kit::test]
    fn the_speed_chosen_as_the_piece_ends_is_not_its_run_s(cx: &mut TestAppContext) {
        let (view, cx) = transport(cx);
        cx.update(|window, cx| window.click("transport-speed", cx));
        frames(cx, HOVER * 2);
        view.update(cx, |t, cx| {
            t.set_aid(false);
            ends_before_the_change(t, 0, cx);
        });
        cx.update(|window, cx| window.click("transport-speed-75", cx));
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
            t.clear_loop(cx);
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
            t.clear_loop(cx);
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
        let keeps = kept.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, ended: &Ended, _| {
                keeps.borrow_mut().push(ended.0.clone());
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
        kept.take()
    }

    #[gpui_kit::test]
    fn the_hands_chosen_as_the_piece_ends_do_not_lose_its_run(cx: &mut TestAppContext) {
        let kept = runs_kept(cx, |t, cx| t.set_playing(Playing::Both, cx));
        assert_eq!(kept.len(), 1, "the run is lost");
        assert_eq!(kept[0].feat.accuracy, Some(90));
        assert_eq!(kept[0].stars, 3);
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

    /// An invented light theme of the desktop.
    fn light_desktop() -> Palette {
        palette_from_toml(
            "background = \"#f5f5fb\"\nforeground = \"#1a1830\"\naccent = \"#7c5cff\"\n",
        )
        .unwrap()
    }

    /// The loop's buttons on the bar's ground.
    struct LoopButtons;

    impl Render for LoopButtons {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .bg(palette(cx).bg)
                .child(Button::secondary("transport-loop-a", "A"))
                .child(Button::secondary("transport-loop-b", "B"))
        }
    }

    #[gpui_kit::test]
    fn the_loop_s_buttons_read_with_a_light_theme_of_the_desktop(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let light = Theme::new("light", "Light", |_| light_desktop());
            gpui_design_system::init(Identity::new("Gamme").themes([light]), cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| LoopButtons);
        cx.run_until_parked();
        let ink = light_desktop().text;
        let grounds: Vec<_> = cx
            .update(|window, _| window.painted_quads())
            .iter()
            .filter_map(|quad| quad.background.as_solid())
            .filter(|ground| ground.a > 0.1)
            .collect();
        assert!(!grounds.is_empty());
        // Whatever is painted under their words, the words read on it.
        for ground in grounds {
            assert!(contrast(ink, ground) >= 4.5, "{ground:?}");
        }
    }

    #[test]
    fn time_reads_minutes_and_seconds() {
        assert_eq!(time_text(0.), "0:00");
        assert_eq!(time_text(61_999.), "1:01");
        assert_eq!(time_text(-5.), "0:00");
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
