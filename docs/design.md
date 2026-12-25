# Gamme: design

Gamme teaches one person to play the piano at home, with a MIDI keyboard plugged into their
computer. It shows the piece both ways at once, the engraved score and the notes falling over a
keyboard, plays the part the player is not playing, listens to what they play, and judges every
note. Its aim is a player who can read and play a piece from the score alone.

This document is the reference for what Gamme is and how it is built. Each milestone (§10) has its
issues; an issue that needs more than its own text gets a document of its own in `docs/`, linked
from here.

It describes the whole of Gamme, built or not. v0.1 is released; the game of v0.2 (§5) is built, in
the betas, and so is the method of v0.3 (§4); the pieces by level of v0.4 (§7) are not. What is built is described in the [README](../README.md).

## 1. What Gamme is, and what it is not

Gamme is:

- **a falling-notes player with a game layer**: notes fall over a keyboard toward the moment they
  are due, the player strikes them, and the game says how well, as it happens;
- **a practice method built in**: short passages, hands separately, slow, then the tempo raised
  step by step (§4);
- **a score reader in the making**: the score is always there, and the falling notes are an aid
  that fades as a piece is mastered (§4.2).

Gamme is not:

- a score editor, a recorder or a composition tool;
- an online service: no account, no leaderboard, no store. Everything stays on the machine;
- a teacher of posture, technique or expression. It says so (§4.4).

Linux only, on GPUI through `gpui-kit` and the shared `gpui-design-system`.

## 2. Vocabulary

| Word | Meaning |
|---|---|
| Piece | A score imported into the library: MusicXML or MEI (engraved), or MIDI (falling notes only). |
| Part | The notes of one hand: the right hand is the upper staff, the left hand the lower one. A MIDI file has no staves: its tracks and channels are given a hand. The player can correct the hand of each staff or track. |
| Passage | A few consecutive measures of a piece, the unit of practice (§4.1). |
| Run | One play of a piece or a passage, from start to stop, at one speed, with one setting of the aid. |
| Wait | A setting of a run: the clock stops at each note or chord until the player strikes it. |
| Speed | The tempo of a run, from 25 % to 100 % of the piece's own. |
| Loop | A passage played again and again (A–B), with no pause between runs. |
| Judgement | What the game says of one expected note: perfect, good, late, missed; and of a key struck when nothing was expected there: wrong. |
| Aid | The falling notes, at their current strength (§4.2). |
| Step | One rung of the practice ladder of a passage (§4.1). |
| Star | A mark of a piece mastered at a speed (§5.3). |

These are the words of this document and of the code. **The player reads others**, a teacher's, on
every screen redrawn since §8.1:

| Here | On screen |
|---|---|
| Measure | bar: "bars 9 to 12" |
| Passage | part: "2 of 6 parts learned", or its bars |
| Clean run | time without a mistake: "3 times without a mistake" |
| Run | time |
| Score, engraved | music, or sheet music |
| Repository | a list; more pieces from the web |
| Downloaded | kept for offline |
| MIDI keyboard, input, port | your piano |
| Slow, 50 % | slowly, half speed |
| Wait on | the music waits for you |

A file's kind (MusicXML, MEI, MIDI) is named only where a file is added.

## 3. Architecture

One process, one window, and one more process for each score while it is engraved
(`src/score_process.rs`): a fault of the engraver ends that one, never the window. The main thread
only draws and puts results in place; everything slow runs off it.

| Part | What it does | Built on |
|---|---|---|
| Library | imports pieces, keeps their files and metadata in the data folder | the file system |
| Engraving | the score as SVG pages, the timemap (when each note sounds), the notes per staff | Verovio (`crates/verovio-sys`: its sources and the bridge to them) |
| Rasterizing | SVG pages into images, once per size and zoom, off the main thread | `resvg` |
| Timeline | the notes of a piece in time, per hand, with their measure and their engraved element | Verovio's MIDI output and timemap; a MIDI file's own tracks (`midly`) |
| Clock | the play position, shared with the audio thread; stops in wait mode | atomics |
| Audio | the computer's part and the player's notes, through the built-in piano or MIDI out | `rustysynth`, `cpal`, `midir` |
| MIDI in | watches input ports, connects every one that appears (or only the one chosen in Settings), timestamps each note | `midir` |
| Judge | compares the notes played with the notes expected (§5.1) | Gamme |
| Progress | runs, best scores, stars and, from v0.3, the ladder's state, per piece | the state folder |

Files: config in `$XDG_CONFIG_HOME/gamme`, the library and the SoundFonts in
`$XDG_DATA_HOME/gamme`, progress and the choice of colours in `$XDG_STATE_HOME/gamme` (folder
`0700`, files `0600`), Verovio's resources in `$XDG_CACHE_HOME/gamme`, unpacked once.

### 3.1 What the prototype taught

A prototype proved the stack (Verovio, resvg, rustysynth, midir, wait mode). Its traps, to keep in
mind:

- **usvg's absolute bounding boxes are wrong for Verovio's SVG**: a `<use>` offset is applied twice
  and empty groups pull boxes to the origin. Compose the group transforms yourself to place a note.
- **Verovio's timemap plays repeats through with copied ids**: map them back to the engraved notes
  (`notated_id_for_element`).
- **Verovio's `midi_values_for_element` re-rendered the timemap at every call** (20 s for a
  rag): take the notes from Verovio's MIDI output instead (one track per staff, ties joined,
  ~135 ms).
- Build one toolkit per process, with its resources in the cache folder, unpacked once. It takes
  about 35 ms, at each score since each has its own process.
- **A new Verovio can move every clef, note and text of every score**: before taking one, engrave
  pieces with clef changes, and read each note in the clef drawn before it (`score.rs`'s tests).
- Rasterizing three pages takes 100–150 ms: fine on resize or zoom, never per frame. The cursor and
  the highlights are GPUI overlays drawn every frame.
- Verovio's text font is embedded as woff2, which resvg cannot load: tempo marks lose their glyph.

## 4. How one learns with Gamme

Falling-notes apps teach note-matching and memorising, not reading: the common objection of piano
teachers, and what a Royal College of Music study of an AR piano app measured (its pupils learnt
pieces without staff notation, and their sight-reading developed more slowly). Gamme keeps their
pull (the game, the immediate answer) and works against their flaw.

This section is v0.3's (§10): the ladder, the aid that fades, the fingerings on the falling notes and
the help are built.

### 4.1 The practice ladder

A piece is cut into passages of a few measures (by default 4, along the piece's phrases when the
score marks them). Each passage climbs the same ladder:

1. right hand, slow, wait on;
2. left hand, slow, wait on;
3. both hands, slow, wait on;
4. both hands, slow, wait off;
5. both hands, the tempo raised by steps (60 %, 75 %, 90 %, 100 %).

That is eight steps, each speed of the last line being one. Slow is 50 %.

A step is passed when the passage is played **3 times in a row without a fault** (no missed or
wrong note; at step 4 and above, nothing late either). Below that, the passage loops at the same
step. Then passages are joined two by two, and so on up to the whole piece.

- **In order**: every short passage first, in the order of play, then the joined ones, level by
  level. The later passages and steps are locked. A passage played again by a repeat is climbed
  once.
- **Joined**: a joined passage starts at step 4 (both hands, wait off), not at the first: its hands
  were learnt apart already.
- **The count**: a fault starts it again at once. A run stopped midway (left, restarted, or a seek)
  does not count, and does not start it again. A pause is not a stop: resumed where it stood, the
  run is the same, and counts. The count is not kept: on reopening, the step is, and the count is
  at 0.
- **A passed step** pauses the piece until the player goes on.
- **A step already passed** can be played again, of any passage: nothing is lost, and going on comes
  back to where the player stood.
- **Passed over**: a step whose hand has no note in the passage, and a step that only repeats an
  earlier one of the passage (both hands, slow, wait on, when one hand has no note). It is not kept
  as passed: if the player corrects the hands of a piece, engraved or MIDI, and there is now
  something to play in it, the step opens again and comes first. The steps really passed stay
  passed, later ones included.
- **Leaving** the ladder to play freely is always possible. Stars are earned on the whole piece only
  (§5.3).

Opening a piece says where the player stands: "measures 9–12, both hands, 75 %". Guided there from the
piece's page (§8.2), a step that waits starts at once; another stands ready, for the hands to be placed.

The ladder is one line under the sentence of the play screen (§8.1): the three clean runs and the step.
The passage, its eight steps and the map of the passages open on demand. While it leads, the hands,
the wait, the speed and the loop are its own; out of it, the player's are back.
Without a piano it passes nothing: the step is played for the player, once.
Its progress is kept with a piece of the library: a file opened without importing it has no ladder.

### 4.2 The aid that fades

The score is always on screen. The falling notes are an aid whose strength follows the mastery of
the passage: full on the first steps, fainter and later as steps are passed, gone at the last.
The player can bring it back at any time; the third star is only earned without it (§5.3).

- **The strength** is the played step's (§4.1), an earlier step played again included:

  | Step | 1, 2, 3 | 4 | 5 | 6 | 7 | 8 |
  |---|---|---|---|---|---|---|
  | Strength | 100 % | 80 % | 60 % | 45 % | 30 % | none |

  A joined passage starts at step 4, so at 80 %.
- **What it does**: a note takes that share of its colour, its finger with it, and is seen that share
  of the three seconds ahead. It is never shorter: its length says how long to hold the key.
- **What stays**: the keyboard, the keys that sound and those struck, the judgements. A faint note is
  whole again while its judgement flashes on it.
- **"Bring back the falling notes"**, under "More", has them whole at once, and gives the fading back. It
  is there when the step fades them under the score, but while the panel of the hands hides them in a low window
  (§6), and is not kept once the piece is left.
- **Never faded**: the falling notes with no score on screen, as nothing would be left to read (a MIDI
  piece, and the "Falling notes" view at every step), and any piece out of the ladder.
- **The third star**: a run in which the falling notes were seen whole, even for a moment or on a
  pause, on the ladder or off it, is played with the aid: no third star. Gone before the run starts,
  they cost nothing; still there as it starts, they do, however soon they go. Going back to the start midway is still the same run. A step is passed all the same. Today a run on the ladder earns no star at all
  (§4.1): this holds whatever becomes of that.

### 4.3 Fingerings

MusicXML carries fingerings; Verovio engraves them. Gamme also writes them on the falling notes,
so that the hand learns them from the start.

- **The score's own come first**, and are never changed: each note of a chord has its own finger, a
  passage played again by a repeat has the same ones, and notes tied are one, with the finger of the
  first. Of a change of finger on a held note ("3-2"),
  the falling note says the first, which strikes it; the score says both. A finger in brackets,
  "(3)", is read as the others.
- **One text of several lines on a chord** ("3" over "1") with as many fingers as the chord has notes is
  the whole chord's: the top line is the highest note's, and so on down, whichever note it is written
  on. The falling notes say none of them when the order is in doubt: fingers that go neither up nor
  down the hand ("3", "5", "1"), two notes on one key, or another voice of the same staff that strikes
  a note without a finger at the same moment, as one of the lines may be its own.
- **Several fingerings on one note**, or one text of several lines that is not a whole chord's, are a
  change of finger when every other note of its chord, and every note another voice of the same staff
  strikes at the same moment, has its own: the first is kept. When one of those notes has none, one of
  the fingers may be its own, and nothing in what Verovio gives tells the two apart: the falling notes
  say none for the note they are written on, and the score has them all.
- **At the foot of the note**, the end that reaches the key, in the game's figures, on a plate of the
  note's outline, so that it reads the same on both hands' colours. It is as large as the note allows.
- **A note too short** has the figure just above it, bare, in the text's ink: without a plate it
  cannot be taken for a note. Where it would touch another note, it is not drawn: a finger never
  hides a note, and is never half hidden by one. The score still has it.

Most scores write few fingers, or none. For the notes they leave without one, Gamme computes a finger
(`src/fingering.rs`), **always marked as a suggestion**: it is one good way to play, not the only one.
On the falling notes a written finger is on a white plate, a suggested one has none, and **More** says which
is which. On the score engraved, its own fingers are as it prints them, and those suggested are in the
window's letters and the hand's colour, only where the page has room (`src/score_fingers.rs`).

- **How**: each hand takes the cheapest way through the whole piece. It stays in place while it can,
  and moves as a whole when it must, rather than stretch the thumb far from its fingers. The fingers
  written in the score are fixed, and the others are chosen around them.
- **The place of the hand** is computed with the fingers: the five keys under them, and each time it
  moves, to where and after which note.
- **A MIDI file** has suggestions too, each part going to the hand it is given.
- **Nothing rather than something wrong**: a chord of more than five keys or out of a hand's reach has no
  suggestion, nor have the notes beside written fingers that are in no order of a hand, nor a hand of
  more than 20 000 notes.
- **How good it is** is measured on Gamme's own pieces: the fingers they write are hidden, computed and
  compared, on pieces kept apart, which its settings were not tuned on. 60 % are the same in single
  notes, and 68 % in chords (190 of 279). Another finger is not always a wrong one, as editors differ
  too, but some are; a test keeps these shares from falling.

**The hand on the keys** says where to put the fingers (`src/hand.rs`, #311): a hand seen from above, soft
and see-through, laid on the on-screen keyboard, with the number of each finger on its tip. Its shape
and its limits were approved on a mockup. What the play screen does with it is `src/hand_view.rs`'s.

- **Where it belongs**: on the keyboard of the play screen, on the keys themselves, the wrist under them. Each
  hand played has its own, over the place computed with the fingers. It sits still while the hand does,
  and slides whole to the next place.
- **The hand at rest** is drawn on neighbouring keys. When they are too far apart for it, it gives way to a
  hand between that one and one open over an octave. An octave always has its hand.
- **Only the fingers that play** must be on their keys. A finger at rest has a number only when it is on
  its key. While nothing plays, the hand lies on the five keys of its place, or on the outer two when it
  cannot reach them all. A key held too far from those struck is let go, as in the computed fingers.
- **The numbers alone**, past what a hand can show without looking broken (a tenth, as a rule): those of
  the keys that play, and a bracket under these, from the first to the last, that says why. Without the
  bracket where the window leaves keys too low for a hand.
- **Never a crossed hand**: when the thumb passes under, or a finger over it, the hand drawn is that of the
  next place, and the sentence says to pass the thumb under.
- **No blinking**: once the hand has given way to its numbers, it comes back only when the next two moments
  can be drawn. The hand fades out, then the bracket comes; the numbers never leave.
- **The left hand** is the mirror of the right one. On narrower keys the hand is the same, smaller.
- **Worked out once** for each place and size, then kept; a slide blends two ready outlines. It is done off
  the main thread and ahead of the music; until a hand is ready, it is not drawn, and nothing waits for it.
- **Before playing**, the hand lies where the piece, or the bars repeated, start, with the names of its
  fingers, and the sentence says where to put it. While the music waits, it is on the keys asked.
- **A finger is lit as its note, or the first of its chord, reaches the keyboard**, never before, and as
  long as the music waits for it. A finger with two keys in a chord plays them in turn.
  A key struck early sends the hand on, not the colour: the finger before keeps it until its note ends or
  the next is due. A finger that plays twice in a row, or a key played twice, goes out in between, 120 ms
  of the piece, or half the time between two faster notes. Before playing, the first note's finger is lit.
- **A move is said three beats ahead**, taken as three quarters of the bar: a band over the keys to come, and
  the sentence. The hand slides just before the note is due; where the music waits, once it is sent there.
  With the system's reduced motion it does not slide.
- **A thumb passes under** no farther than a fourth, as in a broken chord; beyond it, the whole hand moves.
- **Nothing hides anything**: the numbers stay below the notes and above the names of the keys, the words give
  way to the notes and the bubbles, and two thumbs on one key have their numbers side by side.
- **Its two shapes are traced from photographs**; the four long fingers of the first are redrawn, and no
  photograph is in Gamme:
  - at rest: R. M. Breithaupt, *Natural Piano-Technic, vol. II, School of Weight-Touch*, C. F. Kahnt
    Nachfolger, Leipzig, 1909, fig. XII c, page 35 ([scan at the Internet
    Archive](https://archive.org/details/naturalpianotech02breiuoft)). Taken to be in the public domain in
    the United States and the European Union: published in 1909, its author died in 1945. The photographer
    is not named.
  - open: "Hupfeld piano played", CC0, on [Wikimedia
    Commons](https://commons.wikimedia.org/wiki/File:Hupfeld_piano_played_(2018-10-04_@pxhere_1546039).jpg),
    its left hand set flat, then mirrored.

### 4.4 What Gamme does not teach

Posture, technique, the weight of the hand, pedalling and expression need a teacher or a good
video course. Gamme says so in its help, and does not pretend otherwise.

### 4.5 The notes of a passage, one by one

To read the notes of the passage practised before playing them, on a page of its own: one light on the
score, one question, and the player finds its key.

- **Out of order**, so that the tune does not say them, each once, as it is written: a key on two
  staves, or under two names, is two notes. Twenty at most, a first guess. The hand is the ladder's
  step's; the other's when that one has no note.
- **No clock** is shown. A note found after more than 4 seconds (a first guess too) is right, and
  named at the end as one that took longer.
- **A wrong key** is named, and so is the note, whose key lights: the note waits for it, and comes back
  a little later. A sharp or a flat forgotten is said by where it is written, the same note an octave
  away by how far it was.
- **Show me** lights the key: the note comes back, as after a wrong one.
- **Without a piano**, each key is shown and the player goes on by himself: nothing comes back and nothing
  is counted. A piano plugged in then finds the note shown missed.
- **The end** marks the notes missed and the slow ones on their bars, then offers to play them.
- **Its best result** is kept for each passage and hand, when every note was asked on a piano. It gives
  no star, is no run and passes no step; leaving it gives the ladder back as it was.
- **Where**: under "More", while the guide leads, for a piece with a score.
- **The names** are C D E, or do ré mi, as Settings says.

## 5. The game

### 5.1 Judgements

Each expected note is judged once, by the timing of the key struck for it (wait off):

| Judgement | Timing |
|---|---|
| perfect | within ±50 ms |
| good | within ±120 ms |
| late | 120–250 ms after |
| missed | not struck within 250 ms |

A key struck where no note is expected within the window is **wrong**. With wait on, there is no
timing: a note is perfect when struck, a wrong key is wrong. While one passage changes into the next
(§8.1), a key for no note is not judged, and no note is late. The judgement shows on the note
itself, on the falling note, the engraved one and the key, and is animated.

### 5.2 Score and combo

Points per judgement (perfect 100, good 70, late 30, missed and wrong 0), multiplied by the combo
(consecutive notes without missed or wrong, ten at most). With wait on, there is no timing: a right
key is worth 50, multiplied the same way. The score shown never goes down.

Accuracy is the share of notes judged perfect or good; those played with wait on are not in it.

**A right key held** glows and earns a bonus while it stays down, up to the note's written length at the
speed chosen, by the time it is held, where the music waits too. Held in full, it adds half of what its
press earned; let go early, less. It is no judgement: the row, the accuracy, the stars and the hardest bars
do not know of it, and the pedal is no key held. A note shorter than 400 ms at the speed played has none,
and the piece's end ends every hold: a last note struck late earns a little less than in full.
Half, and 400 ms, are defaults to be judged by playing.

The bonus is **kept apart from the points**: shown beside them, and on its own at the end of a run. The
best scores are the points alone, so those saved before there was a bonus stay comparable. With the
effects off, it still rises and nothing glows. A note held stands out more from the ground than at rest, in its
own hand's colour: made lighter over a dark ground, deeper (toward the night) over a light one, where lighter
would fade. Never in that of its judgement, which would grey the left hand's; the key keeps its judgement's.

### 5.3 The end of a run

A page in the place of the piece: the points beside the best score, the stars, and **the measures most
missed**, with a loop on them, slowed, as the thing to do next. That loop is guided: it says why
these bars, ends after 3 times in a row without a mistake, moves no step of the ladder, and leads back to
this page, the player's own choices given back. Heard without a piano, it says why nothing
was counted. Stars per piece: one at 50 % speed, two at 75 %, three at 100 % with the aid
gone; each needs at least 90 % accuracy with wait off. The page says beside them that they are the
player's reward for the piece and what wins the next one; a star still to win is a lock, never an empty
star, which would look like a rating to give.

### 5.4 Progress

The best score is that of the whole piece, both hands, wait off, one per speed. A piece written for one
hand can set one with that hand. A run of any other kind sets none, and none is ever lowered: neither one
played with the wait on for a part of it, nor one where a note was judged twice (a passage looped, or gone
back to), whose points count it twice.

Per piece: best score per speed, stars, the ladder's state (from v0.3), the best results on its notes (§4.5), the
history of runs. Kept
locally, never sent anywhere.

## 6. Playing a piece

- **Views**: score and falling notes together (the default), falling notes only, score only.
- **Hands**: listen (the computer plays all), right hand, left hand, both. The computer plays the
  part the player does not. Which hand plays each staff (or each track of a MIDI file) is guessed,
  and corrected with "The hands are mixed up?": right, left, or both split at the middle C, kept with the piece. Hands
  kept for a score that has other staves now are not used: the panel says so, and they stay kept
  until one is changed. In a low window, while the panel is shown, the falling notes under the score
  leave it their room, for a whole system to be read, and it is drawn smaller if it must; for the
  third star (§4.2) they count as shown.
- **Wait**, **speed** (25, 50, 75 or 100 %), **loop** A–B on measures, seek by measure.
- **Sound**: the built-in piano, a SoundFont downloaded on first use into the data folder, with
  its progress shown (a small piano by default; a large concert grand as an option); or MIDI out
  to a piano with its own speakers.
- **MIDI in**: every input port connected as it appears, or only the one chosen in Settings; a key
  latency calibration in Settings.

## 7. The library

Pieces are imported by file (MusicXML `.mxl`/`.musicxml`, MEI, MIDI) or dropped on the window.
MIDI pieces have no score: falling notes only, and no star beyond the second. The home screen
has the pieces played last; all of them, the levels, the imports and the downloads are one click
further, on a page of their own.

From v0.4, a curated selection of public-domain piano pieces from PDMX (a public-domain MusicXML
dataset drawn from MuseScore, with a complexity score per piece), sorted by level. Its licence is
checked first: its paper says both CC0 and CC-BY. The licence, the selection and the levels proposed
are in [`pdmx.md`](pdmx.md).

## 8. The window

Every screen is built from `gpui-design-system`'s components; a component it lacks is added to the
kit, not drawn in Gamme. Everything that moves is animated. The theme follows the desktop
(Omarchy) unless the player chooses one.

Screens: home, choose a piece (the library, the levels, the repositories), the piece (§8.2), play, with the end of a
run as a dialog over it, settings (the piano, the sound, the colours, the goal, the versions), the connection of a piano, About,
help (§4.4).

### 8.1 One step at a time

The rules of every screen, chosen from a mockup by the maintainer (#229, #230) and applied one
screen at a time. The home screen, the choice of a piece, its page, the lists of the web and the play
screen follow them; the others do as their issues are done.

**Hierarchy**

- A screen answers **one question**, in one large sentence at its top, centred, with a line under it
  that says how. The home screen's is "what do I do now?".
- **A page that is a list** (the pieces, the lists of the web) has its title on the left, 36 px, the
  way back above it, and no large button. Each thing is in it once. In "Choose a piece", a small button
  at the start of each row plays the piece from there, to choose by ear: it is no practice, and keeps
  nothing (`listening.rs`).
- **One large main button** a screen at most (`main_button.rs`). It says what it does in two or three
  words, and those change with what is there: "Start here", "Carry on", "Listen to it". The buttons
  beside it in a row have its height and its text (`MainButton::beside`): it stands out by its colour.
- What the sentence is about is in one card, lit from above by the accent (`glow.rs`). The rest is
  quiet: plain cards, secondary or quiet buttons of the kit, links.
- What is secondary is put away, one click further, never lost. A thing is in one place only.
- Nothing is offered before it has a use: no daily goal before the first practice.
- A sign is always written beside: the stars with what earned them, the days with their names.

**Without a piano**, every screen says so at the same place (the chip at the top), and the pages one
starts from say it in full, once, with what can be done now (`piano_here.rs`). The main button
changes its words, and does what they say: nothing waits, nothing is marked. On the home screen, that
button only listens, so it is not filled: it has the look of those beside a main one. What a piano is
needed for is right under it, with the way to connect one, and is said nowhere else on the page.

**Sizes** follow the window (`display.rs`): a low window has the same things with less air, a large
one the same page larger.

| Window | Sentence | Its line | Title of a card | Main button | Column |
|---|---|---|---|---|---|
| up to 600 px high | 29 px | 16 px | 23 px | 46 px | 1080 px |
| up to 760 px high | 34 px | 16 px | 23 px | 52 px | 1080 px |
| usual | 44 px | 18 px | 27 px | 52 px | 1080 px |
| from 1600 by 900 px | 54 px | 20 px | 31 px | 52 px | 1280 px |

A section's title is 20 px, the body 15 px, what is said beside it 13.5 px. The sentence and the
main button are in view without a scroll from 900 by 560 px on.

**Spacing**: the page's sides are 32 px, 24 px between two cards that go together, 48 px above a
section, 12 px between the cards of a row. Corners: 28 px for the main card, 20 px and 18 px for the
others, 16 px for a notice, 14 px for the main button.

**Drawing**: no pixel art anywhere. The game (the falling notes, the keyboard, the judgements, the
run's figures and the stars of its end) is drawn as the rest; the mark alone keeps its pixels, as the
brand's. Round shapes, the kit's icons, the
engraved score itself for a picture of a piece. The colours are the palette's (Nocturne): the accent
is for what to do and what is on, green for what is done, amber for a piano that is missing. On a
light page the cards are white, not the palette's grey, with the palette's line around them: every
redesigned page takes them from one place (`surface`, in `display.rs`).

**Bars drawn** beside a sentence that names bars are the ones it names: when only three of four fit on
their line, it says "bars 9 to 11".

**On the play screen** there is no column at the side: the step is one line near the music, and all
the steps open on demand. From top to bottom: the way back, "Guide me" or "I'll choose", the piano's
chip and "More"; the sentence, its line and the step; the music, one system whole in a strip; the
falling notes and the keyboard; the hands, the one play button and the speed. "More" shows only what
can be used now.

- **The height is shared for both to be read** (#410): the falling notes and their keyboard have 104 px at
  least, and a score too tall for that is drawn smaller, whole, at one size for the whole piece. That size
  comes from the window alone: neither what is said over the music nor the next system changes it.
- **From one passage to the next** (a repeat, or the guide that moves) nothing is added to the time: the beat
  goes on, and the change is seen over the first notes of the new passage. Before, they are fainter and
  further apart; then they close up in 0.4 seconds, fast at first, each note at its key when it is due.
  The bars are named for 0.8 seconds. A key struck while the notes move is for its note, never late, or for
  nothing: it is no mistake. With reduced motion, only the name.
- **What the player repeats is edited in the title** (#313): it holds the passages, the one played outlined,
  and each change counts at once. The title and the row under it keep their height whatever they say, and
  a number keeps its room between its "-" and its "+": nothing moves under the pointer, nor the keyboard.
  A long list scrolls between two arrows. The music goes on where it is while its bar is still repeated; the
  rounds are counted again, without the one under way. What is said of a change stands at the top of the
  falling notes, never over the keys.
- **The sentence** says what to do now, and changes only when that does (`instruction.rs`). A mistake
  is said by the key struck and the one to press, and what it keeps before what it starts again.
- **A piano unplugged** while it is played pauses the piece: a run is never marked on keys that
  cannot come. One plugged in while a part is heard changes nothing before the next start, or
  before the bars repeated come round. A run taken up again midway is not the whole piece: it earns
  no star and no best score.

**A page that is read or set** (`doc_page.rs`: the settings, the connection of a piano, About, the help) has
its title at the left, 36 px, and a line under it, 17 px, in a column of 860 px, 980 px in a large
window; then groups of rows, each a few plain words, a line that says what they do, and one control at
the right. Its way back says where it leads, which is where it was opened from.

**Words**: no technical one where the player reads (MIDI, port, latency, channel). What is chosen is
named by what it changes: "Where the sound comes from", "Do your notes count as late?".

**The game** (§5) is no mode apart: it is in the guided steps, in what the player chooses alone and in
the whole piece. Its points and its best score are §5's.

- **The sentence comes first.** The game's figures are smaller, beside it, never in it.
- **The keys and the falling notes are what reads best.** An effect starts at the edge of the
  keyboard, stays within a hand's width of its key and lasts 0.7 s at most, 0.9 s when a number of keys
  in a row is reached. In the music, it is a ring around the note and nothing else.
- **Points never go down.** A fault ends the keys in a row, and is said with no figure at zero. The
  screen also says what does start again: the 3 times without a mistake, from the first bar of the
  part.
- **A step passed** shows three things: the 3 times without a mistake, the points it gave, the most
  keys in a row. Points never decide whether a step is passed.
- **Stars are apart from the best score**: they say how well the piece was played (9 notes in 10 on time), and at
  which speed.
- **Without a piano**, nothing is counted and no figure is shown; the reason is written.
- **"Light and sparks"** can be turned off, in Settings and under "More": points and words stay. A
  system set to reduce motion has no sparks.

### 8.2 The page of a piece

Between the choice of a piece and the play screen, it answers "be guided, or choose?". Its ways in are
side by side, and each opens the play screen as it says (`way.rs`):

| Way in | With a piano | Without |
|---|---|---|
| Guide me, lit, with the main button | the ladder, where the player stands (§4.1); once all is learnt, the whole piece, both hands, 100 % | the bars of that step looped, its hand alone, at its speed; once all is learnt, the whole piece, 100 % |
| Right hand, left hand | the whole piece, 50 %, wait off, ready to start; the computer plays the other hand | the whole piece, 50 %, that hand alone |
| Both hands | the same, both the player's | the whole piece, 50 % |
| Just listen | the whole piece, 50 % | not there: every way listens |

- **The wait is off** for a hand chosen: a best score asks it (§5.4). The game is no way in apart (§8.1).
- **What is chosen here is not kept** with the piece, unlike the hands chosen as it plays (§6).
- **What was done** is in words: the parts learned, the best score at each speed, the stars earned.
- **The way back** goes where the page was opened from. The home screen's main button goes on with a
  piece begun without this page.

## 9. Releases

As Flottille's: versions computed from the commits, alpha per push to the pull
request of a `feat/` or `fix/` branch, beta per `dev` commit, stable by the release workflow; `install.sh` and `gamme update`. See
[`releases.md`](releases.md).

## 10. Milestones

The plan is cut into GitHub milestones. Each is a real version: several issues, released together,
and accepted when the maintainer does on his machine what its line below says.

1. **v0.1 - First notes** (#1 releases, #10 library, #11 score, #12 falling notes, #13 clock and
   built-in piano, #14 MIDI in, #15 hands, wait and loop, #16 MIDI out and settings, #8 brand):
   he installs Gamme with `install.sh`, imports a MusicXML piece, sees it engraved and falling,
   plays the right hand at 50 % with wait on his MIDI keyboard, loops measures 5–8, and hears the
   built-in piano or his own. *Released as 0.1.0.*
2. **v0.2 - Game** (#17 judge and latency, #18 live judgements, #19 end of run, #20 stars and
   progress): every note judged as he plays, combo and score, an end screen that names the
   measures he missed and reworks them in one click, stars and best scores kept after a restart.
   *These four are built, in the betas; the version to release is 0.2.0.*
3. **v0.3 - Method** (#21 passages, #22 ladder, #23 fading aid, #5 fingerings, #24 help): a new
   piece led up the ladder of its first passage to 100 %, the falling notes fading as he masters
   it, fingerings read, and on reopening he is told where he stands.
4. **v0.4 - Pieces and reading** (#25 PDMX research, #26 pieces by level, #27 note reading, #28
   daily goal): pieces by level at the first launch, a note-reading exercise, a daily goal and a
   streak. #27 and #28 are ideas, designed with him before any code.

**Feedback**, beside them: the maintainer's feedback, bugs and ideas, tied to no version.

## 11. Defaults taken, to confirm

- Judgement windows ±50 / ±120 / 250 ms (§5.1), before latency calibration.
- Passages of 4 measures, 3 clean runs to pass a step, the tempo steps of §4.1, 50 % for slow.
- Stars at 50 / 75 / 100 % speed, 90 % accuracy, wait off; the third without the aid.
- A small piano SoundFont by default, the large one as an option.
- MIDI pieces stop at two stars.
