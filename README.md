# Gamme

*Learn the piano: the score first, the falling notes as a help that fades.*

Gamme is a native app for Linux, in Rust on GPUI, to learn the piano with a MIDI keyboard. The
score stays at the centre; falling notes over a keyboard are an aid that goes away as you master a
piece, because apps that only show falling notes teach to follow, not to read.

**Status: first notes.** What exists today is one window with the shared design system's look
(it follows the Omarchy theme), a home screen that says what to do now and carries on where you stopped, a page of your pieces and of others to download by level, a page for each piece where you choose to be guided, your hands or to listen, a play screen that shows a
piece engraved and falling over a keyboard and plays it with a built-in piano or a MIDI output,
your MIDI keyboard lighting and sounding its keys, practice with one hand or both (the piece
waiting for you, or looping over a few measures), every note you play judged as you play it, with a
combo and a score, the end of a run with its stars and the measures to rework, and the machinery to
publish, install and update the app, the stars and best scores kept per piece, the practice ladder,
which teaches a piece a few measures at a time, its falling notes fading as you master them, and the
fingerings of the score on the falling notes, with your hands drawn on the keys.

## The home screen

One piece and one button. The first time, a first piece, short and slow, whose first bars are shown
before it is downloaded; afterwards the piece you played last, at the place where you stopped: the
hand, the bars and the speed that come next, and how many of its parts you have learned. **Without a
piano** connected, the screen says so, and the button plays the piece for you to listen to, from that
place: it is not filled as the one that starts, and under it are what a piano is needed for and **How to
connect**. The card changes by itself when you plug one in, or out.

Under it are your daily goal once you have played (below), the pieces you played last, and the five
levels. A piece opens its page on a click; a level, "All your pieces" and "All pieces, or a file of yours" open
the page of the pieces.

### An exercise prepared for you

An **exercise** is a few bars of one of your pieces, with a hand, a speed, the music waiting or not, and a sentence
that says why. It is prepared from the command line ([`docs/cli.md`](docs/cli.md#preparing-an-exercise)),
by you or by another program, and then takes the large card: **Start the exercise** opens the piece on
those bars, and carrying on where you stopped is one line under it. Where you stand in the piece does
not change. The bars you choose to repeat by yourself while you play are not an exercise.

- **No thanks** puts it aside for good, with **Undo** until you leave the page. To keep it for later, do nothing.
- With several, the first prepared comes first; three are shown, and **Show 2 more** the others.
- One that arrives while you look at the page is said at the bottom, and nothing moves; one that arrives
  while you play waits for you on the home screen.
- When its piece was removed, a line says so, with **Get it back** or **Add the file**. When the piece was
  updated, the exercise opens on the bars it names, or says that it cannot be played any more.
- Without a piano, you can listen to it, which does not start it; the card says that a piano is needed to
  play it.

On the play screen, it has a tab of its own beside **Guide me** and **I’ll choose**, and **Why this?** says
what it is, why, and when it is done: once you play it **three times in a row without a mistake**, with its
bars, its hand, its speed and its wait. Change one of them and you play for yourself, the exercise waiting:
its tab puts everything back, and the three times start from nothing. Once it is done, a page says so and
offers the next exercise, or the piece you had stopped in. Played again, it stays done.

Without any exercise, none of this shows.

## The page of a piece

A piece you click, there or in a list, opens on its page, which shows the bars that come next, how many
of its parts you have learned, and the ways in, side by side:

- **Guide me**, with the large button, is the one to take first: a few bars at a time, one hand, the
  other, then both (The practice ladder, below), from where you stopped. When the music waits for you, it
  starts at once. Once every part is learned, it is the whole piece at full speed.
- **I’ll choose**: **Right hand**, **Left hand** or **Both hands** open the whole piece at half speed,
  ready to start, the music not waiting; the computer plays the other hand. **Just listen** plays it all
  for you. A piece written for one hand offers no other.

Under them are your **best scores**, of the whole piece with both hands, one for each speed, then what
the three stars are for and those you have earned. Whatever you choose can be changed while you play, and
choosing here does not change what the piece keeps (Practice, below).

**Without a piano**, the same ways are for listening: the next bars, again and again, with the hand that
is to be learned alone, or the whole piece, one hand on its own or both. Nothing is judged. The page
changes as soon as a piano is found.

## The library

The page of the pieces, "Choose a piece", has all of them, at five levels, from first pieces to
advanced. After the levels, **Your pieces** has those you played, the files you added and those with no
level, the last played first; it is there when you have one. A piece is once in each list. A click on a piece opens its page, downloaded first if it is not here. Beside it is what you did of it:
its stars and what earned them, or how many of its parts you have learned.

**The play button** of a piece plays it from its start, both hands at full speed, and the page stays: the
same button stops it, and another piece takes its place. One that is not here is downloaded first; if it
cannot be heard, its row says why. It stops when you open a piece, show another level, leave the page or
close the window. Nothing of it counts: no run, no star, no time for the daily goal, nothing recorded. **Tab** goes from
one of these buttons to the next, **Shift+Tab** back, **Enter** or **Space** presses it.

**Add my own music** adds a file, chosen or dropped on the window: MusicXML (`.mxl`,
`.musicxml`) and MEI are engraved, MIDI (`.mid`, `.midi`) has falling notes only. The file is
copied, with its title and composer, into `$XDG_DATA_HOME/gamme/library` (`~/.local/share/gamme/library`
by default). A piece is removed from its "⋯" menu, which shows under the pointer (a right click opens
it too) and leaves the original file alone. A piece added or removed in another Gamme window shows so
in the lists within moments.
A file that is not a score is refused with a sentence that says why. A piece whose own file in the
library is damaged is not listed: added (or downloaded) again, it takes back the hands and the practice chosen for
it when they can still be read, and the damaged file is kept beside. If the repository it was downloaded
from was removed since, add that one back first; if it is still there but no longer lists the piece,
the piece's file, if you have it, makes a new piece.

Once here, a piece needs no network. **Keep for offline**, in its menu, downloads it without opening
it; under the list, one button does so for the level, the pieces of the lists you added included, and
another for all of Gamme's pieces. Those that do not arrive are said until they do, or you put them
away: **Try again** asks for all of them. "About
this piece…", in its menu, says its source, its licence and whom it is owed to.

Gamme's own pieces are sixty, twelve for each level, all in the public domain and offered one by one
or all at once; [`docs/pdmx.md`](docs/pdmx.md) says how each was chosen and checked. Their credit:

> Scores selected from PDMX (Long, Novack, Berg-Kirkpatrick, McAuley),
> https://doi.org/10.5281/zenodo.15571083, dataset under CC BY 4.0. The scores themselves were
> transcribed by MuseScore contributors and released under CC0 1.0. Files modified by Gamme.
>
> P. Long, Z. Novack, T. Berg-Kirkpatrick, J. McAuley, *PDMX: A Large-Scale Public Domain MusicXML
> Dataset for Symbolic Music Processing*, https://arxiv.org/abs/2409.10831.

**More pieces from the web** has the lists the pieces come from: Gamme's own, always there, and those
you add. Paste the `https` address of one and look at it: Gamme says what it holds, and adds it once you
say yes. Its pieces then join yours, at their levels. A list is read again once a day at most, and
when you click **Look for new pieces**. Removing a list keeps
its downloaded pieces and their progress, unless you choose otherwise. A piece whose file changes
in its list keeps its stars, its scores and its ladder. Gamme has not checked the pieces
of the lists you add: it takes score files only, each held to the sum its list gives.
[`docs/repositories.md`](docs/repositories.md) says how to publish one.

What a piece's runs earned is kept in `$XDG_STATE_HOME/gamme/progress` (`~/.local/state/gamme/progress`
by default), one private file per piece, never sent anywhere: the stars (the best a run ever
earned, never lowered), the best score at each speed, the history of the last 200 runs, the
steps passed on the practice ladder and the best results on its passages' notes. A piece removed and imported again gets them all back, as it is
the same piece. Two Gamme windows on the same piece both keep what they add, and a file of a format
this version does not know is shown as far as it can be read, never changed: what is then played on
that piece is not kept.

What you play of a piece of the library is recorded too, note by note, with what the game said of it, so
that you can see later where it goes wrong: in `$XDG_DATA_HOME/gamme/sessions`
(`~/.local/share/gamme/sessions` by default), private files that are never sent anywhere. With no piano
connected, or when you only listen, the record says so and counts no mistake. Past 256 MiB for all the
pieces, the oldest sessions go. Removing a list with its pieces' progress removes their sessions.
[`docs/sessions.md`](docs/sessions.md) has the format, for a program that reads it.

## The daily goal

Off until you set it. Once you have played a first piece, a card under the main button offers a goal of a
few minutes a day (10 suggested; 5, 15, 20 or 30); **No thanks** removes the offer for good, and the
settings keep the choice. With a goal, the card shows today's minutes, how many days in a row you
played, and the week from Monday to Sunday, a tick on each day you played (on today once its goal is reached);
**Change** opens the goal's page, to pick another length, or **No goal**, which hides the days and keeps them.

- **What counts** is the keys you strike on your MIDI keyboard with a piece open: each keeps the
  time going for 30 seconds, so the ladder's waits, its notes learned one by one and a short pause count, while
  listening, or a piece left open, does not. Nothing is counted while there is no goal.
- **A day** is in the streak from one minute played, goal reached or not, and ends at 4:00 in the
  morning, local time. It keeps its date if your clock or your time zone changes.
- **One day off** keeps the streak, two in a row start a new one. The best one stays.

While a piece is open nothing is said of it: the end of a run says today's minutes. The days stay on this computer, in `daily.json` beside the pieces'
progress, with the same care: two windows both add to it, and count once the keys they both hear.

## Playing a piece

The play screen says **one thing at a time**, in a large sentence over the music: the key to press
and the finger for it, that you play along, or what you are listening to. The line under it says
how, or what a mistake changes. Around it:

- **At the top**, the way back, to the page of the piece when you came from there, else home; then
  **Guide me** or **I’ll choose**: the steps lead you (The practice ladder, below), or
  you play as you like (Practice, below). A chip says whether a piano is connected.
- **At the bottom**, the hands, **Start** or **Pause**, and the speed.
- **More** holds the rest, only what can be used now: the wait, a few bars to repeat, the notes to
  learn one by one, the falling notes brought back, what is shown, the hands of a piece to correct,
  the help.

The settings, the help and the page that connects a piano, opened from there, come back to the piece, paused
as you left it; a key struck
meanwhile is not for the piece. If you changed the piano's sound, its output, its touch or the latency, the
piece is opened again, its points of the moment lost, where the ladder stands or, out of it, where the music was.

**Without a piano**, nothing waits and nothing is counted: no point, no mistake, no step, no run
kept. The part you would play is played for you, and the screen says so. Unplugged while you play,
the piece pauses. Plugged in while a part is played for you, it is heard to its end, uncounted, and
you play from the next start.

The piece is seen in one of three ways, under **More**, **Show**: **Both** (the default: the music, its
cursor and the notes that sound, over the falling notes), **Falling notes** and **Music**. They share
one clock: changing keeps the place. A MIDI piece has no score, so it shows the falling notes only.
The hand you do not play is drawn fainter in both, its keys too. A hand you listen to on its own is named, and the
other one is faint, its keys still.

While the music waits for you, a wrong key is named beside itself, and the right one beside its own. A note away from where
your hand just was, or among the other hand's keys, says which hand plays it and which way it goes: “Right hand, lower”.

The notes fall toward the keys that play them, from three seconds of the piece ahead to ten in a
tall window, the right hand in violet and the left in cyan; a key lights in its hand's colour while
the piece plays it, with its name. The keyboard shows the piece's octaves, with more keys around them where the
window has the room, up to the 88 of a piano.
Where the score writes a **fingering**, the falling note carries it too, 1 (the thumb) to 5, at the
end that reaches the key. A note too short for its figure has it just above; when that would touch
another note, as on a key struck again at once, the finger is on the score only. A note without a
fingering has one **suggested** by Gamme, without the white circle of those the score writes, a MIDI
piece too. The score shows those suggested as well, small and in the hand's colour, over the staff for
the right hand and under it for the left, where nothing is in their way; its own stay as they are
printed. A piece no hand can play as written has none.

**Your hands are drawn on the keys**, only those you play, with the number of each finger on its tip.
Before you play, they lie where they start, and the sentence says where to put them. Then the finger
to use stands out, and the hand slides to its next place, said about three beats ahead: where it goes,
or that the thumb passes under. Where a chord is too wide for the hand to be drawn, its numbers stay,
with a bracket under the keys. With reduced motion asked for by the system, nothing slides. **More**,
**Hands and fingers** hides all of it, and the choice is kept.

Repeats are played through, and the score's cursor goes back with them. The piece slows down to 75,
50 or 25 %, and moves by measure with the arrow keys. Until the
piano is ready (its first download), or with no audio output, the piece goes on in silence.

Hands come from the score's staves: the upper staff is the right hand, the lower the left (of three
or more, the upper half is the right hand, the middle one included; a lone staff goes by its average pitch). A MIDI
file has no staves: its tracks (or the channels of a track) are given a hand by their names, or
else by their pitch, the higher ones the right hand. **The hands are mixed up?**, under **More**, corrects them, staff by staff or
track by track (right, left, or both split at the middle C). The piece pauses where it is, its score
stays in place, and the choice is kept with a piece of the library. On the practice ladder, a step
that was not needed because its hand had no note opens again if it now has some; the steps you
passed stay passed.

Keys: `Space` plays and pauses, `v` changes the view, `←` and `→` move by measure, `+`, `-` and
`0` zoom the score, `h`, `w`, `a`, `b` and `l` practise (Practice, below), `n` brings the notes back
(The practice ladder, below), `Escape` closes what is open over the piece, else goes back.

## The practice ladder

A piece of the library opens guided, on its **ladder**, where you stood: the step is one line under the
sentence (“Step 3 of 8”), and a click on it opens **Where you are**, all the steps and the parts of the
piece. The piece is cut into parts of about 4 measures, and
each climbs the same eight steps: right hand, left hand, then both hands at half speed, the piece
waiting for you; both hands without the wait; then 60, 75, 90 and 100 %.

- **Start** (or `Space`) loops the part with the step's hands, speed and wait; a step that waits for you
  has started already when you come from the piece's page. Guided, the ladder
  leads them: `h`, `w`, `a`, `b` and `l` do nothing, and choosing hands or a speed at the bottom
  leaves the guide.
- **Three times in a row without a mistake** pass the step: no note missed, no wrong key and, once the piece no
  longer waits, no late note. A mistake starts the three again, and your points stay. A run you leave midway (a move by
  measure) counts for nothing and takes nothing away; a pause changes nothing.
- **A step passed** pauses the piece on a page that says what it gave and what comes next, until you
  go on (`Space`), play it again or stop there. It is kept with the piece; the count of tries is not.
- **Without a piano**, a step is played for you once and passes nothing.
- **The falling notes fade** as you climb, so that you come to read the score: whole for the first
  three steps, then fainter and seen less far ahead at each step, their fingers with them, and gone at
  the last. A note is never shorter: its length says how long to hold the key. The keyboard, its lit
  keys and the judgements stay. **Bring back the falling notes** (`n`), under **More**, shows them whole
  whenever you need them, and turned off gives the fading back. With no score on screen there is
  nothing to read instead, so the notes never fade when they are shown alone, nor in a MIDI piece.
  Seeing them whole takes nothing from the step: it is passed all the same.
- The passages come in order, the later ones locked. Once learnt they are joined two by two, from
  “both hands” without the wait, up to the whole piece. **Where you are** shows
  them all: click one to see its steps, and a step you passed to practise it again.
- **I’ll choose** plays freely with your own settings, the falling
  notes whole again; **Guide me** comes back. Stars are earned there, on the whole piece, not on the ladder.

**Learn its notes one by one**, under **More** while you are guided, has you read the passage before you
play it. It is a page of its own: a note of the hand you practise lights on the score, out of order,
sharps and flats included, and you find its key. There is no clock: a note waits for you. A wrong key is
named with the right one, which lights on the keyboard, and the note comes back a little later; **Show
me** lights it too, and the note comes back as well. With no piano, each key is shown and **Next note**
goes on: nothing is counted then. The end names the notes that came back and those that took you more
than 4 seconds, and marks them on their bars; with none to mark, it shows every bar you read. **Now play
them** (or `Space`) goes on with the step, **Once more** asks them again. Your best result is kept for
each passage and hand; it gives no star and passes no step. A long passage asks twenty notes. **Back to
playing** (or `Escape`) gives everything back as it was. Another sound output chosen meanwhile in the
settings leaves you on the same note. The notes are named C D E, or do ré mi if you choose so in the
settings. A MIDI piece has no score to read, so no notes to learn.

The ladder listens to a MIDI keyboard: with none plugged in, no step can be passed. A file opened
without importing it has no ladder, as nothing is kept of it.

## The help

**Help**, on the home screen, is one page read in about two minutes, in six pictures: the eight steps,
the three times without a mistake, the points and the keys in a row, the falling notes that fade, the
numbers of the fingers, the three stars. Then it says what Gamme cannot see (how you sit, how your
hands move) and what needs a teacher. The button at its top says where it goes back to, and `Escape`
goes there too.

## Practice

Once **I’ll choose** is on, you say what you play:

- **The hands**, at the bottom: **Right hand**, **Left hand**, **Both hands** or **Just listen**, the
  computer playing the piece (`h` goes round them). The computer plays the hand you do not, and never yours: your
  hand's notes still fall and light, but only your keyboard sounds them.
- **Wait for me** (`w`), under **More**: the piece stops at each note or chord of your hands until you strike it,
  every key of it down together, from your MIDI keyboard. The computer's hand waits with it and
  plays on with your chord. A wrong key releases nothing, and a key you held from before is struck
  again. Striking up to 200 ms (of real time) before the chord counts, so that being a little
  ahead does not make you play it twice; earlier than that counts for nothing.
- **Repeat a few bars**, under the sentence or **More**: click their numbers, or drag over them in the
  music. The title then holds them, **Repeating** Bar 2, Bar 6, Bar 13, the one being played outlined, and you
  change them there while you play: the cross takes one out, its name makes it longer or shorter (**From
  bar**, **to bar**), **Add bars** adds others. They are played in the order of the piece, bars side by side as one
  passage, 64 passages at most. Under the title, **how many rounds**: 3 without a mistake (with a piano), a
  number from 1 to 20, mistakes or not, or no end. The music goes on where it is while its bar is still
  repeated, else from the next passage; any change starts the count again, and a round already begun is not
  counted. **Stop repeating** (`l`) brings the whole piece back, with the same hand and speed, and offers the
  repeat again for a few seconds. By the keys, `a` and `b` set the first and the last bar
  where the piece is (move there with `←` and `→`). The bars play
  again and again: at the end the piece goes on from the first with no gap, the notes still
  sounding let go. They are framed in the music, and named as the score prints them. Measures count
  in the order they are played, so one played again by a repeat is another. Made while the piece is
  outside it, the loop starts at its first measure.
  Above the keys come only the bars that will be played, in their order, with a line between two passages
  that names the bar that follows, and says where the repeat starts again. The passage still to come is
  fainter and more spread out: as it starts, its notes close up in 0.4 seconds and its bars are named (“Bar
  6”), without a pause in the music. A key you press meanwhile is never a mistake. If your system asks
  for less motion, the bars are only named. The times without a mistake
  are counted as on the ladder (“1 of 3 times without a mistake”), a time being all the bars once, from
  their start; a mistake, other hands, another speed or the wait changed start the count again. Bars
  you chose go on until you stop them, unless you ask for a number of rounds.

What you play and the wait are kept with the piece; the loop is not.

Known limits:

- the wait listens to a MIDI keyboard only (the keys on the screen cannot be clicked): with none
  plugged in, or while you listen, it cannot be turned on and the piece does not wait;
- a chord is the notes of your hands that start within 30 ms of each other: a rolled chord written
  as separate notes is waited for note by note.

## Judgements

While you play a hand, every note of it is judged by when you strike its key, in real time
(whatever the speed):

| Judgement | When |
|---|---|
| perfect | within 50 ms of the note, early or late |
| good | within 120 ms, early or late |
| late | 120 to 250 ms after |
| missed | not struck within 250 ms |

A key struck where none of your notes is due is **wrong**. In the 0.4 seconds in which one passage
changes into the next, such a key is not counted, and a note is good where it would be late. Each note of a chord is judged on its
own; a key repeated fast goes to each of its notes in turn. With **Wait for me** on there is no
timing: a note is perfect when you strike it, a wrong key is wrong. Each time the loop comes round,
or after a seek, the notes are owed again and judged afresh; changing the hands you play, or
playing again after the end, starts the count again. Under the wait, a key you strike again
because your chord was not all down at once is not counted against you. The latency measured in
the settings is taken away from each key.

Each judgement shows as it is made, for a moment, in its colour: on the falling note and on its
key (perfect pink, good green, late amber, missed grey), with its word on the key, and
in a ring around the note on the score, which has the word too when it is shown alone. While the music waits for you there is no timing to say: a right key
says the points it earned. A wrong key flashes red on the key. A miss is said once the note's
time is past, so it shows a little after the note has gone by.

**Light and sparks** show when you press a right key, until you turn them off, under **More** or in the settings: light
and sparks from the key, a wave along the keys at 10, 25, 50… in a row, and the edge of the keys lit
while the row goes on. Each lasts 0.9 seconds at most. A wrong key or a missed note throws nothing.
They change nothing of the clock, the judgements, the points or the sound.

The run's account stands on both sides of the sentence, the points on the left, the notes in a row on
the right:

- **Points**: a note is worth 100 when perfect, 70 when good, 30 when late, nothing when missed,
  times the combo, up to ×10. It never goes down: when a miss is said after notes struck since, it
  waits there until your next notes catch it up.
- **Keys held**: while you hold a right key, its light stays and a bonus rises beside the points, up to the
  note's written length: half of what the press earned at most. Let go early, it earns less, and that is
  never a mistake. A note under 0.4 seconds has none, and the pedal does not hold a key. The bonus is apart
  from the points: a best score never has it.
- **In a row**: the notes struck in a row, which a note missed or a wrong key ends; a late note
  keeps it going. In the whole piece it says how many times the points it is worth. Under two, the
  longest row is said instead.
- **Best**, on the whole piece with both hands: the best score kept at this speed, while the run can
  still beat it: not once it started after the first note, or passed over some.
- **Accuracy**, which the stars ask for: the share of the notes judged that were perfect or good. A wrong key is no note:
  it breaks the combo but leaves the accuracy. A note you play again, in a loop or going back, counts there as
  it did the first time.

Under **Wait for me** there is no timing: a note you play there is worth 50, times the combo, and
stays out of the accuracy.

## The end of a run

When the piece reaches its end, a page takes its place: your points beside your best score at that speed, the
piece's stars, how many notes you played, your longest row, the bonus of the keys you held, the hardest bars, and one large button with
what to do next (`Space`). **Finish**, or `Escape`, leaves the piece. A run that could not be saved says so there.

**Without a piano**, the page says that nothing was counted, and offers other hands to hear.

- **Stars**: one at 50 % speed, two at 75 %, three at 100 % with the falling notes not shown (the
  **Score** view), not even for a moment or on a pause; each needs 90 % accuracy with **Wait for me** off, on the whole piece (every
  note of your hands judged, struck or missed). A run counts at the slowest speed it was played
  at. A MIDI piece has no score, so it stops at two. The page says that they are your
  reward for the piece and what wins the next one, with a lock in the place of each star still to win. They are kept with the piece, and never lost.
- **New best score** is said when the run beat the one kept at its speed; else the page says what is left
  to reach it. A best score counts only for a
  run over the whole piece, both hands, with the wait off from its first note to its last (a piece written
  for one hand is played whole by that hand), and no passage played twice: once you looped or went back,
  play it again from its start after its end.
- **The hardest bars**: the three that weigh most, a note missed or a wrong key weighing
  two and a late note one, every time through the loop counted. They are named as the score prints
  them, one that a repeat plays again named once, and drawn where there is a score.
- **Practise these bars** loops them, slowed (100 % and 75 % to 50 %, 50 % to 25 %): measures 3 and 7
  play 3, 7, 3, 7… with no gap between them, measures side by side as one. It takes the loop's
  place. You are guided there, whatever you had chosen before: **Guide me** is lit, and the sentence
  says why these bars (“Where you missed the most”). The steps of the ladder do not move. Three times in
  a row without a mistake, and it pauses on a page that says they are learned: play the whole piece
  again (`Space`), practise them once more, or go back. That page, **Stop repeating** and `Escape` come back to
  the end of the run, with its figures, and your hands, wait and speed are what they were before it.
  **I’ll choose** keeps the bars and gives you the hand: they go round until you stop them, and the
  slower speed stays. The hands or the wait changed meanwhile are not kept with the piece.
  Without a mistake in the run, the large button offers the speed of the next
  star instead. **Play it all again** plays the piece from its start.

## Install

```
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/dev/install.sh | sh -s -- --channel beta
```

No Rust and no root: Linux x86_64 with `curl`, `tar`, `sha256sum` and GNU `sort`. It puts `gamme`
in `~/.local/bin` and adds Gamme, with its icon, to the application launcher. `main` has an
`install.sh` once the first stable release is out; until then take `dev`'s. The window needs the
system's fontconfig, freetype, xkbcommon (and xkbcommon-x11), wayland-client or libxcb, and a
Vulkan loader with a driver.

```
gamme --version            # the version, the channel and the commit
gamme piece.musicxml       # opens a piece without importing it
gamme piece.mxl --at 30 --play --view falling   # from 0:30, playing, falling notes only
gamme effects --show combo --strength medium    # the light and sparks, on fake judgements
gamme update               # the latest build of the channel you are on
gamme update --channel beta
gamme update --channel alpha --branch feat/2-play
gamme pieces               # the library, without a window
gamme sessions --since 2026-01-31 --json   # what was played since, for a program
gamme pieces add song.musicxml   # adds a file to the library
gamme settings set touch heavy   # changes one setting
```

`gamme history`, `pieces`, `progress`, `sessions`, `exercises`, `goal`, `settings`, `repositories` and `midi` read what Gamme
knows, as text or as JSON, and change nothing. Others do from a terminal what the window does, but for the
playing, even while it is open: add, download, update and remove pieces, add, check and remove repositories,
change the settings and the daily goal, erase recorded sessions. `gamme exercises prepare` prepares an exercise
for the home screen. [`docs/cli.md`](docs/cli.md) describes them all.

The first piece opened unpacks Verovio's music fonts (about 1.3 MB) into `$XDG_CACHE_HOME/gamme`
(`~/.cache/gamme`), once.

Each score is drawn by a process of its own, `gamme` again, which may take 2 GiB of memory and
two minutes. When it fails or goes past them, Gamme says that the score cannot be drawn, and stays open.
It ends once the score is drawn, or sooner when you leave the piece or close Gamme.

The window does it too: when a newer version is out, an **Update** button comes on the main screen,
left of **Settings**, in the place of **Help**, which goes in the "⋯" menu beside them meanwhile. It
says what is new; nothing is downloaded before you click **Download**, and the new version is used
the next time Gamme starts, or at once with **Restart now**. Nothing about it shows while a piece is
open. **Settings**, **Gamme**, shows the version you run; **Try new things early** follows the beta
channel instead of the stable one, and **Look for new versions** turns the check off (it is made when
Gamme starts, then every 6 hours).

The beta channel gives the last beta, or the latest stable release when that one is newer; you stay
on beta either way. Releases, channels, `install.sh` and `gamme update` are described in
[`docs/releases.md`](docs/releases.md).

## The built-in piano

Gamme plays the piece itself, with a SoundFont synthesizer on the default audio output. The
SoundFont is **not bundled**: it is downloaded the first time you play, into
`$XDG_DATA_HOME/gamme/soundfonts` (`~/.local/share/gamme/soundfonts`), with its progress shown. The
download is resumable (HTTP `Range` on a `.part` file, using your `curl`), and checked by its size
and SHA-256 before anything is unpacked.

| Piano | Download | On disk | Licence |
|---|---|---|---|
| Upright piano, small (the default) | 5.8 MiB (`.7z`) | 9 MiB | CC0 1.0 |
| Concert grand (Salamander Grand Piano) | 296 MiB (`.tar.xz`, unpacked by your `tar`) | 1.2 GiB, all of it in memory once played | CC BY 3.0 |

`gamme play <piece> [--piano small|grand]` opens a piece with the piano of your choice.

## Your MIDI keyboard

Gamme listens to every MIDI input port as it appears, a keyboard plugged in while the window is
open included, and again after it was unplugged and plugged back; or only to the port chosen in the
settings. On the play screen the keys you strike light up on the keyboard (in the hit colour) and
sound on the piece's output, whether the piece plays or not, with your sustain pedal: the built-in
piano, at the shortest buffer the audio device takes (256 frames, about 5 ms, when it can), or the
MIDI output. On the built-in piano your keys and pedal are apart from the piece's notes: a key you
hold is not cut by the piece ending its own note on that key, by a pause or by a seek, a key you
let go does not cut the piece's note on it, and your pedal holds your notes only. The keys held
and the pedal down on a keyboard that is unplugged are let go, within about a fifth of a second. Each key and each
move of the pedal is stamped with the instant it arrived: the judge places each key on the
piece's clock at that instant (Judgements, below).

The built-in piano is opened with the piece when its SoundFont is there already; otherwise the
first key you strike (or **Play**) downloads it. A digital piano that is both your keyboard and the
MIDI output sounds its own keys: they are not sent back to it. Gamme's own ports are never
listened to, and ALSA's **Midi Through** only when it is the port chosen.

Known limits:

- a keyboard unplugged is seen within about a fifth of a second, so its keys and pedal are let go
  up to that late; one that goes and comes back faster still (a loose cable) may stay silent, what
  was held on it still held, until it is unplugged longer or connected to again from the settings:
  **Look again** does it, for the input chosen or for every port;
- on a MIDI output your sustain pedal goes on the piece's channel, so while you hold it the
  piece's notes ring on too, as they would on the piano itself. On a pause, a seek or the end of
  the piece it is let up for you, which also ends the notes you hold by the pedal alone (a key you let
  go in the pause included), and it is down again once the piece plays on, or you strike a key or
  move the pedal. The pedal of the very piano the piece
  goes to is its own: it may still hold the piece's notes until you let it up, and another
  keyboard's pedal moved while it is down may reach the piano only once it goes up.

## MIDI out and the settings

The piece can sound on a **MIDI output** (a piano with its own speakers) instead of the built-in
piano: the notes the computer plays go to the port, timed by the piece's clock. Whatever sounds is
let go on a pause, a seek, the end of the piece and when the port is changed (a note-off for each
key, then All Notes Off). If the port is not there when the piece starts, or goes while it plays
(a USB piano unplugged), the built-in piano takes over where the piece stood and the window says so.
The port is looked for five times a second: a piano that goes and comes back faster than that may
stay silent, until the piece is opened again.

The **settings page** (the Settings button of the home screen) chooses:

- **Your piano**: the input the keys are read from (*Any piano*, every port, or one; the change
  applies at once, and the line lights up when a key is heard) and **Where the sound comes from**, the
  output the piece sounds on (*This computer*, the built-in piano, until a port is chosen), as ALSA
  lists them. The lists follow a piano that comes or goes; **Look again** makes them anew, and
  connects again to the input chosen, or to every one. A port is kept by its name, not
  by the numbers ALSA changes at each start. Two identical devices (the same name once the numbers
  are gone) are both listed: the first by ALSA's numbers keeps the name, the next ones are
  *Name (2)*, *Name (3)*, and each can be chosen, for the output and the input alike. A name kept
  by an older version still chooses the first. The choice holds across a restart and a replug as
  long as the devices come in the same order, whatever numbers ALSA gives them; ALSA gives a device
  nothing of its own to tell it by, so when the first of two is unplugged the one left is listed
  under the first's name, and *Name (2)* shows as not connected until both are there;
- **Do your notes count as late?**, the latency, shown while a piano is connected: **Measure** plays 16
  clicks on the output the piece plays on (the built-in piano
  made ready first if it must be); you listen to the first 4, then strike any key with each click.
  The mean of how far your keys land from the clicks, early or late, is your own offset (the sound
  reaching you, your hand, the key coming back): it is kept and taken away when your keys are
  judged. Slips (more than 100 ms from the others) do not count, fewer than 6 keys measure nothing,
  and what is kept stays within ±250 ms. It says which output
  it measured (this computer when a MIDI output could not be used). A value missing, or one
  this version cannot take, reads as 0;
- **Sound**: which piano the built-in one plays (the table above), and **How hard you press**, the
  touch of your keys on it: *Light* (the default: soft keys sound louder), *Normal* (the velocity as you play it),
  *Heavy* (a firmer touch is needed) or *Fixed* (every key at one volume). It shapes the keys you
  strike on the built-in piano, not the piece and not a MIDI output, whose own touch setting
  applies; a value this version does not know reads as *Light*;
- **On screen**: the **colours**, Gamme's Nocturne, dark or light, or your desktop's (Omarchy's theme,
  see Brand), the **note names**, C D E or do ré mi, the **names on the piano keys**, shown around
  the keys of your piece or not (the page of the notes one by one keeps them), and **Light and sparks**,
  on or off. A strength
  (`light`, `medium`, `strong`) or effects left out that an earlier version kept still hold;
- **Daily goal**: how many minutes a day, or none;
- **Gamme**: its version and how it is updated (above), and **About**, which says who made the piano's
  sound, the scores and the typefaces, and under which licences.

Without a piano, **How to connect** opens a page of its own: what to do, and what Gamme finds
meanwhile, said as it happens: no piano yet, one found, a key of it heard, or unplugged.

The choices apply at once and are kept in `$XDG_CONFIG_HOME/gamme/settings.json` (`~/.config/gamme`,
the folder `0700`, the file `0600`, written atomically), except the colours, which stay in the state
folder. `gamme play` uses them too. Changed by another window or by a command, they show here about a second
later, or once the piece on screen is left.

Saving never loses what this version does not understand: a key it does not know (one a newer
Gamme wrote) is written back as it was, a `touch`, `latency_ms` or `effects` it cannot read stays as the file
had it until you change that setting, and a file it cannot read at all (broken JSON, a port of the
wrong type) is kept as `settings.json.unreadable` before a choice in the window
replaces it with the defaults; `gamme settings set` leaves it and says so.

## Brand

**The mark is a pixel note**, an 8-bit eighth note on a grid of 7 by 8 cells, crisp down to 16
pixels (`assets/brand/mark.svg`, in one colour, and `mark-accent.svg`, its head in the accent).
The icon is that note on a violet tile (`packaging/linux/icons/`: an SVG and a PNG at 16, 32, 48,
64, 128, 256 and 512 pixels, each cut from the pixel grid without smoothing; 16 and 48 have grids
of their own). `python3 tools/brand.py` writes all of them, so they never drift apart.

The colours are **Nocturne**, as a theme of the design system (`src/theme.rs`), light and dark:

| | |
|---|---|
| Accent, the primary | `#7C5CFF` violet |
| Second, the running state | `#20B2C8` cyan |
| Hit, a note that was played | `#FF7AB6` pink (the kit has no role for it yet) |
| Paper, the light page | `#F6F5FB` |
| Night, the dark page | `#13132A` |

On the settings page, **Colours** chooses where the window's colours come from: *Dark* or *Light*, which
are Nocturne's (dark until chosen), or *As my desktop* (Omarchy's theme, followed as it changes). Off
Omarchy that last one is not offered; chosen before, the window shows Nocturne and the line says why.
The choice applies at once and is kept in `$XDG_STATE_HOME/gamme/appearance.json`.

**The game is drawn as the rest**: the falling notes, the keyboard, the judgements' flashes and
words, the figures of the score, the combo and the accuracy, and the stars (`src/falling.rs`,
`src/figures.rs`) are plain rounded shapes in Nocturne's colours, with the design system's typeface and
icons. The score stays engraved. The keyboard's black keys are the night's colour on a light ground and a
slate on a dark one: at least 3:1 with the ground above them and with the white keys.

## Building

```
git submodule update --init --depth 1
nice -n 19 cargo build --release
```

Rust 1.95 or newer and GCC 13.3 or newer: Gamme engraves scores with [Verovio](https://www.verovio.org),
whose sources are that submodule and whose C++ is long to compile the first time. `AGENTS.md` says how to work on it.

## Licence

AGPL-3.0-only (see `LICENSE`). The bundled Geist and Geist Mono fonts, from the design system,
are under the SIL Open Font License (`assets/fonts/OFL.txt`), and so is Bravura,
the score's music font
(`assets/fonts/Bravura-OFL.txt`). Verovio is LGPL-3.0-or-later
(`crates/verovio-sys/LICENSE`; what it holds is in `NOTICES.txt` beside it). The
SoundFonts are downloaded, not distributed with Gamme: the small upright is the FreePats project's
*Upright Piano KW* (CC0 1.0), the concert grand is Alexander Holm's *Salamander Grand Piano*,
packed by FreePats (CC BY 3.0: credit to Alexander Holm).
