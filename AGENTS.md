# AGENTS.md — Gamme

Instructions for any coding agent working in this repository. Read this file first.
`CLAUDE.md` is a symbolic link to this file: there is one contract, not two that drift apart.

## Overview

Gamme is a native app for Linux, in Rust on GPUI, to learn the piano. The score stays at the
centre; falling notes over a keyboard are a help that fades with mastery (apps of this kind teach
to follow, not to read). It is built on the shared design system
([gpui-design-system](https://github.com/KristenJestin/gpui-design-system)), and its versions,
CI, install and update follow [Rature](https://github.com/KristenJestin/rature)'s, which follow
Flottille's.

**The [README](README.md) is the reference for behaviour**; [`docs/releases.md`](docs/releases.md)
for versions, CI, releases, install and update. This file is how to work.

Today it is one window, the design system's identity and theme (Omarchy's, followed), the home
screen and its library, the page of a piece, the play screen (the score, the falling notes and the built-in piano), MIDI
out and in, practice (hands, wait, A–B loop), the judge of every note with its latency calibration,
its judgements shown live with a combo and a score, the end of a run (its stars, the measures most
missed and Rework), the stars and best scores kept per piece, and the machinery above. The rest of the game layer, the method and the pieces come
as issues of their own.

## Commands

```
cargo fmt --check
tools/commit-message.sh --range origin/dev..HEAD
```

- **Nothing is compiled on the maintainer's machine**, which is in use while you work: no
  `cargo build`, `test`, `clippy`, `check` or `run`. Of the checks, only the two above run there.
- **The build, clippy and the tests are CI's** (`.github/workflows/ci.yml`), on a pull request
  only: a branch pushed without one runs nothing. **Open the pull request early, as a draft**
  (`gh pr create --draft --base dev`, its description ending with `Closes #<n>`): every check and
  the alpha run on a draft too. Mark it ready when the work is. On each push to it, `verify` runs `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and
  `cargo test --locked` on Rust 1.95, the crate's `rust-version`, then `tools/test-install.sh`
  and `tools/test-release.sh`, while `build` makes the release binary. `gh run list --branch <branch>` finds the run, `gh run view <run> --log-failed` says
  what failed.
- **A capture uses the binary CI published for the branch**, its alpha, there once the
  pull request's `verify`, `build` and `publish` passed (no pull request, no alpha; none either
  while it conflicts with `dev`). Take the branch's newest from `gh release list`, download it out of the
  repository, and name its binary in `GAMME_BIN` (`gamme --version` says the commit it was built
  from):

  ```
  gh release download v0.2.0-alpha.feat-12-search.4 --dir <folder>
  tar -xzf <folder>/gamme-0.2.0-alpha.feat-12-search.4-x86_64-linux.tar.gz -C <folder>
  GAMME_BIN=<folder>/gamme-0.2.0-alpha.feat-12-search.4/gamme tools/capture.sh <piece> <out.png>
  ```

  An empty `<piece>` (`""`) opens the home screen; the script's header lists its other settings.
  It needs bubblewrap and Weston 15, and stops without them. `tools/test-capture.sh` tests it (CI's
  `captures` job), with nothing built.
- **Verovio's C++ (`crates/verovio-sys`, its sources a git submodule) is long to compile, once per
  profile.** CI keeps it (`docs/releases.md`, "What CI does"); a run that finds none is that much
  longer, and any change in that folder makes one. `git submodule update --init --depth 1` fetches
  the sources, which `cargo` needs, and `tools/package.sh`; `cargo fmt --check` does not.
- **Verovio 6.2.1 found its elements' classes by name only on the main thread** (its registry was
  `thread_local`, filled at start-up; not tried again since), and Gamme's toolkit lives on another thread of its
  process (`score_process.rs`). An option that names classes, such as `svgAdditionalAttribute`, failed there
  ("ClassId for 'note' not found"): read what a note is from `get_mei` instead.
- **Keep `gpui-fast` at 0.1.10 in `Cargo.lock`** (`cargo update -p gpui-fast --precise 0.1.10`
  after any update): 0.1.11 breaks `gpui-base` 0.8.

## Where things live

`src/` is flat, one module per file:

| File | What it is |
|---|---|
| `main.rs` | The entry: arguments (`--help`, `--version`, `update`, `play`, the commands that read, a piece), the window and its theme |
| `cli.rs` | The commands that read what Gamme knows, without a window, as text or as JSON (`docs/cli.md`): they write nothing and take no lock, and their figures are the window's |
| `manage.rs` | The commands that change what Gamme keeps, without a window (`docs/cli.md`): pieces, repositories, settings, the daily goal, erasing sessions; by the window's own functions and in its turns, a yes asked before what removes |
| `history.rs` | What tells those commands what was played since a moment: what was written since, the session of a run, whether one is still recorded, what each run won; nothing guessed |
| `when.rs` | A moment as those commands take it (a date, a time, ms since the epoch) and say it |
| `events.rs` | What happens in a practice, announced to the other programs of the session (`docs/events.md`): the events, their names and data, when each leaves (pure), and the thread that sends them, which nothing waits for but the closing, one second at most |
| `screens.rs` | The window's screens and the way between them: home, the pieces, a piece played, the repositories, the help, the settings, the connection of a piano and About; the window's toasts |
| `home.rs` | The home screen (design §8.1): one piece and one button, by what the library holds and whether a piano is there; the notice without one, the daily goal, the pieces played last, the levels; the update's button (Help goes in a "⋯" menu while one is offered) |
| `exercises.rs` | The exercises prepared for the player (bars of a piece, a hand, a speed, the wait, why), kept in `$XDG_DATA_HOME/gamme/exercises`, changed in their turn among every window and command; what cannot be read of them is never lost. The word "exercise" on screen is for these alone |
| `offers.rs` | Those exercises as the window knows them: their file looked at each second, what the player does of one shown at once, then written |
| `exercise_card.rs` | What the home screen shows of them: which ones, the words of the main card, its bars, the rows of the others, the lines under it |
| `pieces_page.rs` | "Choose a piece": the pieces by level, then the player's own, the last played first; adding a file (its dialog, the picker, a drop), keeping a level or all of Gamme's pieces here; a restart waits for its imports and the downloads |
| `listening.rs` | A piece heard from its list, the page staying: read and played off the main thread, one at a time, downloaded first when it is not here, silenced as its row or the page goes; it writes nothing (no run, star, time or session) |
| `piece_list.rs` | The pieces as the pages list them, each once in a list, with what was done of it in words; what a click on one does; the card in two columns that makes and draws only those in view, waiting to be in the kit |
| `choice_bar.rs`, `notice.rs` | A bar of a few choices, a plain notice with one button: waiting to be in the kit |
| `piece_page.rs` | The page of a piece, before it is played: the whole piece first (the hands, the speed, the wait, Start), then the guide and a few bars to repeat; which hand plays each row, its best scores and its stars. What is chosen there is kept with the piece |
| `piece_saves.rs` | What is kept of a piece as it is written off the main thread: the saves on their way, those its page asks for, and what is said of one that failed, with what the player can do |
| `way.rs` | The ways into a piece, pure: what each has the play screen do as it opens (the ladder, the whole piece as the player set it, the bars looped, whether it plays) |
| `learning.rs` | Where the player stands in the pieces a page shows, without opening them: parts learnt, what comes next, in the words of the redesign; read off the main thread, one piece at a time, nothing while a piece is open |
| `excerpt.rs` | A few bars of a score, engraved apart on one line, or cut out of its page after the clefs of their line, drawn off the main thread at the size of their room; those of the notes to see again, marked |
| `display.rs` | The display sizes of the typeface, by the room the window has (`Air`), and the top of a page (`Hello`, centred, or `Heading`, over a list or a text), waiting to be in the kit |
| `doc_page.rs` | A page that is read or set (`Doc`), its groups (`Group`) and their rows (`Row`), waiting to be in the kit: the settings, the connection of a piano, About and the help are made of it |
| `connect.rs` | The page that helps to connect a piano: what to do, and what is found meanwhile (none, one, a key of it heard, unplugged) |
| `about.rs` | About: what Gamme is made with, by whom, under which licences; the only place that credits the piano's sound |
| `main_button.rs` | The large main button, one a page at most, and those beside it in its row, of its size without its colour, waiting to be in the kit |
| `glow.rs` | The light of the accent behind the main card of a page and round a star won, waiting to be in the kit |
| `top_bar.rs` | The top of a page: the mark, or the way back, then what the page gives |
| `piano_here.rs` | Whether a piano is connected, one answer for the window; the chip and the notice that say it, waiting to be in the kit; what hears a key for a page that only says so (`Ear`) |
| `week.rs`, `ring.rs` | The seven days of a week with their names, and a ring that fills, waiting to be in the kit |
| `shelf.rs` | The library and the repositories as the window knows them, one state for the home screen, the page of the pieces and the repositories' pages: what is here, what downloads, their work off the main thread |
| `shelf_view.rs` | What the pages say of the shelf's pieces beside their lists: their menus and dialogs (about, remove), the card of the download of several |
| `repositories_page.rs` | "More pieces from the web": the repositories, which the player reads as lists, adding one on the page (looked at, then a yes), removing one, the page of each |
| `repositories.rs` | The repositories in `$XDG_DATA_HOME/gamme/repositories`: Gamme's own (`OWN`) and those added, their lists kept, their pieces downloaded into the library, removal (`docs/repositories.md`) |
| `repository.rs` | A repository's address and list, checked, pure |
| `web.rs` | A file fetched from an address from outside: public `https` addresses only, redirects included, bounded |
| `curl.rs` | The user's `curl` as every download runs it: its protocols, killed with Gamme, its answer kept in memory, bounded |
| `library.rs` | The library in `$XDG_DATA_HOME/gamme/library`: import, list, remove, mark played, the hands and the practice kept per piece |
| `piece_file.rs` | What an imported file is: MusicXML, MEI or MIDI, its title and composer, why it is refused |
| `icons.rs` | The icons Gamme adds to the kit's (Lucide) |
| `update.rs` | `gamme update`: the channel's latest build, its sum checked, the binary replaced; the same check, notes, download and replacement for the window (`Here`), and the fake releases of the tests |
| `updates.rs` | Updating from the window: when it looks for a newer build, the download asked for, the channel chosen, the restart, nothing while a piece is open |
| `update_view.rs` | What it looks like: the dialog of the main screen's button and the settings' rows about versions |
| `progress_bar.rs` | A thin bar that fills, waiting to be in the kit |
| `desktop.rs` | The launcher entry and the icon, written by `update` as `install.sh` writes them |
| `paths.rs` | `$XDG_STATE_HOME/gamme`, `$XDG_CONFIG_HOME/gamme`, `$XDG_CACHE_HOME/gamme`, `$XDG_DATA_HOME`, `$XDG_DATA_HOME/gamme` and the library's folder |
| `config.rs` | The settings in `$XDG_CONFIG_HOME/gamme/settings.json` (piano, MIDI out and in, touch, latency, hit effects, the notes' names, the check for new versions), changed one at a time in their turn among every window and command (`change`), written atomically, and the output they choose (`Settings::audio`) |
| `settings.rs` | The settings page, in plain words, a row for each; the latency's calibration, played along with clicks; the window's writes of the settings and the colours, in the order asked |
| `settings_watch.rs` | The settings, the colours and the updates' channel changed elsewhere (a command, another window), taken by the open window without a restart: their files looked at each second, never over what was just chosen here, nor the settings under a piece |
| `touch.rs` | The touch of the player's keys on the built-in piano: the pure velocity curve (light, normal, heavy, fixed), applied before the keys enter `piano.rs`'s ring |
| `theme.rs` | Gamme's palette, "Nocturne", light and dark, on the kit's tokens |
| `appearance.rs` | Omarchy's colours or Gamme's: the choice, kept in the state folder, and its control |
| `end_page.rs` | The end of a piece as a page: the points beside the best score, the stars, the hardest bars drawn, what to do next; and that of a piece heard without a piano |
| `engraver.rs` | What Verovio makes of a score, its resources unpacked once into the cache: a piece's pages, timemap, MIDI, written notes, fingerings and slurs; the `Engraver` the window asks |
| `score_process.rs` | The process each score is engraved in: Gamme started again with a hidden argument, held to a limit of memory and of time, ended with the piece or with Gamme; its answer bounded and checked, and what is said when there is none |
| `score.rs` | A piece engraved: its pages, whose shapes are kept for the last few read, where its measures and notes sit, how each note is read, the cursor at each moment |
| `raster.rs` | The pages rasterized (resvg), off the main thread, in parts no higher than a graphics card takes |
| `score_view.rs` | The score as the play screen holds it, whole pages or a strip of one system, the notes of the hand not played fainter, bars framed; the cursor, the sounding notes and the judgements on their notes drawn over it every frame, or the note asked with its column; the `Playhead` the clock feeds |
| `timeline.rs` | The notes of a piece in time, each with its hand, its measure, its engraved note and the finger written on it (from Verovio's MIDI, or a MIDI file's tracks), and where its measures start |
| `passages.rs` | A piece cut into passages of about 4 measures, along its phrases, then joined two by two (design §4.1), pure: for the practice ladder (`ladder.rs`) |
| `passage_change.rs` | The change from one passage repeated to the next, or to another step of the guide: when it is one, how long it shows, its name; the clock and the sound know nothing of it |
| `coach.rs` | What leads the player up the ladder while a piece is played, pure: what the judge says handed to `ladder.rs` (its new runs, its passes over), and what to play, keep or pause of it |
| `rail.rs` | The guide of a piece: the ladder and its coach as the play screen holds them, what is kept of them, what the page of the steps and the pause between two steps are told; what it asks of the play screen is an event |
| `instruction.rs` | What is said beside the key to press while the music waits, pure: the key and its finger, a wrong key, where to put the hands, a hand that moves |
| `strip.rs` | The strip over the music: what is played by its name (the whole piece, bars repeated, a step, an exercise), its line and its figures, and the way back to the whole piece; its words are pure |
| `play_view.rs` | What stands around the music on the play screen: its top, and the row at the bottom where every choice is in sight |
| `play_panels.rs` | What opens over the piece: "More", all the steps ("Where you are"), "Why this?" of an exercise, the pause between two steps |
| `play_parts.rs` | The controls of the play screen the kit has not yet (a choice of a few, the play button, the marks of the times without a mistake), waiting to be in it |
| `warm_up.rs` | The notes of a passage learnt one by one (design §4.5), pure: which are asked and in what order, the keys struck for them, those that come back, those missed, slow or shown |
| `notes_view.rs` | What it looks like, "Learn the notes one by one", a page over the piece: the question, a wrong key, the key shown without a piano, the end; what the score and the keyboard light |
| `fingering.rs` | Which finger plays each note and where the hand sits (design §4.3), pure: the score's fingers kept, the others computed around them as suggestions, the cheapest way through the piece |
| `score_fingers.rs` | The fingers suggested, on the score: where each goes, once a piece, where its page has no ink, and their figures drawn into the pages' images |
| `hand.rs` | The hand drawn on the keys (design §4.3), pure: from the keys of a place and those that play to the outline of a hand and the numbers of its fingers, or the numbers alone with the ends of a bracket; the slide between two, what keeps it from blinking, the poses kept |
| `hand_view.rs` | The hands of the play screen: where each is at a frame, its slide, the moves said ahead (a thumb that passes under too), its poses worked out off the main thread before they are needed; `falling.rs` paints them |
| `spelling.rs` | A written note in words, pure: its name (C D E, or do ré mi), its place on the staff, how far a wrong key was |
| `help.rs` | The help page: the words of the play screen in six pictures (the steps, the times without a mistake, the points, the notes that fade, the fingers, the stars), what a teacher adds; the pictures are what the screens show, still, and must change with them |
| `ladder.rs` | The practice ladder (design §4.1), pure: the steps, the 3 clean runs in a row that pass one, the order the passages are climbed in, going back to an earlier step, the sentence that says where the player stands |
| `aid.rs` | The aid that fades (design §4.2), pure: how strong the falling notes are at the ladder's step played, how faint and how late a note is at a strength |
| `play_screen.rs` | The play screen: a piece opened, its three views (score and falling notes, falling notes, score), the hands of the piece's parts (staves, or a MIDI file's tracks), the keys played (lit, sounded, kept, handed to the wait), and the guide of a piece of the library (`rail.rs`): what it asks is played, paused or kept from here; the page of the notes one by one in its place; the exercise it was opened for (`exercises.rs`), whether it is what is played, and that it is done. What is drawn around the piece is `strip.rs`'s, `play_view.rs`'s and `play_panels.rs`'s |
| `practice.rs` | Practice: the hands the player plays (the computer plays the others), the player's chords, the judge of the wait (`Waiter`), the A–B loop chosen, or Rework in its place; the ladder's step in the place of all of them while it leads; without a piano, his part played for him and nothing judged |
| `bars_page.rs` | The choice of the bars to repeat, in the place of the piece: the whole music scrolled (a cell for each bar without a score), the bars clicked, dragged over or pulled by an end of their frame, other groups, until when; what is chosen and where each bar is are pure; only the lines in view are drawn |
| `repeat.rs` | What a repeat the player edits is made of, pure: its passages (in order, joined where they touch, 64 at most), when it ends, and the count of its rounds |
| `judge.rs` | The judge of every note (perfect, good, late, missed, wrong), pure, on the piece's time laid end to end across the loop's passes; `Live` feeds it from the clock, the run's judgements kept in order |
| `latency.rs` | The latency calibration's clicks and its pure measure, the offset the judge takes away |
| `tally.rs` | The run's score, combo and accuracy (design §5.2), pure, counted in the piece's order (a miss is said late) |
| `hold.rs` | How long the right keys are held (design §5.2), pure: up to their notes' written lengths, across a pause and a seam; the bonus is the tally's, the judge knows nothing of it |
| `stars.rs` | The stars a run earns (design §5.3), pure, from its `Feat` (slowest speed, accuracy, wait, whole piece, aid): for the end of a run and the progress (`progress.rs`) |
| `last_writes.rs` | What is still being written as Gamme quits (#360): the order in which it closes, and how long its process stays, out of sight, for the last of it |
| `sessions.rs` | The practice sessions note by note (#39): the file of each in `$XDG_DATA_HOME/gamme/sessions`, written by a thread of its own as the piece is played (`Recorder`), its format (`docs/sessions.md`), the past sessions of a piece summed up by day, bar and hand, erasing them, the room they take; `transport.rs` tells it what is played |
| `progress.rs` | What a piece's runs earned (design §5.4): stars (never lowered), best score per speed, the last 200 runs, the ladder's steps passed and the best results on the notes per passage, one file per piece in `$XDG_STATE_HOME/gamme/progress`, read leniently and written atomically; the home screen's stars, the end's "New best" |
| `daily.rs` | The daily goal and the days played (#28): what counts, when a day ends, the streak, pure; their file, `daily.json` in the progress folder, changed under its lock; `Daily`, one for the window, told of each key struck by the play screen, saves them as they go |
| `goal_card.rs` | The daily goal as it is seen: the home screen's card (the offer, today and the week), and the settings' select of its length |
| `goal_page.rs` | The page of the daily goal, over the home screen: how long each day, or no goal |
| `rounds.rs` | The rounds of bars repeated played without a mistake in a row, pure, from the passes and the judgements of the judge |
| `run_end.rs` | What a run came to, pure: the measures most missed and Rework's plan; `end_page.rs` shows it |
| `flash.rs` | The judgements on screen, fading (pure), and every colour and size they are drawn with, from the palette |
| `effects.rs` | The hit effects of the judgements (#48), "Light and sparks", on until turned off: each a pure function of a flash's or a key's age, drawn over the falling notes in at most `MOST` quads, nothing kept or allocated from one frame to the next; the choice, kept in the settings and held as a GPUI global |
| `effects_preview.rs` | The hit effects on fake judgements, without a keyboard: alone with `gamme effects`, which can hold one moment still for a capture |
| `meter.rs` | What painting the falling notes costs, said every 300 frames with `GAMME_TIMING`, and what drawing a page of pieces does, said each time |
| `figures.rs` | What the game wins, as it is drawn, in the kit's icons: the stars, and a lock for one still to win where they are the reward |
| `falling.rs` | The falling notes over the keyboard, painted every frame in one canvas, in plain rounded shapes, the fingers written on the notes, the judgements flashing on the notes and keys, their words on the keys; what guides the player there (`Guide`: the keys' names, the bars, the other hand fainter, a bubble at a key, the hands on the keys with their numbers) |
| `keyboard.rs` | The on-screen keyboard's keys and places, and the keys lit from outside (MIDI in) |
| `wall_clock.rs` | The clock moved by the wall clock while no sound moves it (the piano not ready, no output) |
| `clock.rs` | The play position shared with the audio thread (atomics): play, pause, seek, speed; the chords it waits at and the loop it goes round (spans of measures, apart or not), obeyed by whoever steps it (`step`, `commit`); where the piece stood at a key's instant (`position_at`) |
| `soundfont.rs` | The SoundFonts of the built-in piano and their resumable, checked download |
| `piano.rs` | The built-in piano: the audio callback's logic (`Renderer`), the player's keys on their lock-free way to it (`LiveKeys`), and the `cpal` output |
| `player.rs` | A piece being played: timeline, clock, and its output (an `Audio`: the built-in piano or MIDI out) made ready on its own thread; the fallback to the built-in piano |
| `midi_out.rs` | MIDI out as an `Audio`: a thread paces the clock by the wall clock and sends the notes; `midir` is behind `Ports` and `Wire` so no test opens a port (inputs included) |
| `midi_in.rs` | MIDI in: one thread watches the input ports (every one, or the one chosen) and connects them as they appear; each key timestamped on arrival, counted per port, handed to the play screen's `Keys` |
| `transport.rs` | What the play screen's controls act on (play, seek by measure, speed, the hands played, the wait, the loop), nothing drawn but the SoundFont's progress; it holds the player, its practice and the judge of the run, its tally and its flashes, and makes the end of a run |

Besides `src/`:

- `crates/verovio-sys/`: Verovio, compiled from its sources (`verovio/`, a git submodule never
  changed here) with a few corrections, and the bridge to it; its README says what is whose and how to
  move to another version.
- `tests/score_process.rs`: the hidden argument of `score_process.rs`, on the program itself.
- `tests/read_commands.rs`: the commands of `cli.rs`, on the program itself and invented data; each is
  held to leave every file as it was.
- `tests/manage_commands.rs`: those of `manage.rs`, the same way: what each leaves, and what it refuses.
- `tests/fixtures/`: the small scores the library's tests import (written by hand, free to
  redistribute): one of each kind, and broken ones; and the pieces the score's, the timeline's and the play screen's tests read (a
  piece with repeats, one on three staves, a MIDI file of three tracks), written for them (CC0).
- `pieces/`: Gamme's own repository of pieces, read by the app from the `dev` branch
  (`docs/repositories.md`): what is merged there reaches every player.
- `build.rs`: the version `gamme --version` prints (`docs/releases.md`, "The version").
- `assets/help/`: the hand of the help's picture of the fingers.
- `assets/brand/`: the mark (the pixel note), alone, in one colour and in the accent.
- `packaging/linux/`: the desktop entry and the icon (the pixel note on a violet tile, an SVG and
  a PNG at each size), installed by `install.sh` and packaged by `tools/package.sh`. **The mark,
  the icon and the palette are the maintainer's decision** (README, "Brand"): an agent never
  redraws them or picks other colours.
- `tools/`:
  - `capture.sh`: the window captured into a PNG, in a nested headless Weston isolated from the
    desktop, and `test-capture.sh`, its tests; `xkeys.py` types
    keys and clicks into its display;
  - `brand.py`: writes the mark's SVGs and the icon's SVG and PNGs from one pixel grid; edit the
    grid there and run `python3 tools/brand.py`, never a generated file;
  - `version.sh`, `changelog.sh`, `package.sh`: the version, the notes and the archive of a
    build (`docs/releases.md`);
  - `test-install.sh`: `install.sh` and `gamme update` run against fake releases from a local
    server, in temporary `HOME` and XDG folders; the `gamme update` part needs a binary,
    of any version and channel: `verify` runs it with a `local` one, `build` with the one to publish;
  - `test-release.sh`: the version, the notes, the workflows' own scripts that make an alpha and
    choose the old betas, on throwaway repositories with a fake `gh`; it builds nothing;
  - `commit-message.sh`, `branch-guard.sh`: the checks of `.githooks/` (see Git and pull
    requests).
- `.github/workflows/`: `ci.yml`, `release.yml`, `alpha-cleanup.yml`, `beta-cleanup.yml` (it only
  lists, for now) (`docs/releases.md`) and `pull-request.yml` (the `shape` job).

## Rules of the code

- **Every screen is built from the design system's components.** A second, slightly different
  version of one of them is a defect: when something is missing, it is added to the kit (or to a
  module of `src/` that says it is waiting to be, as Rature's `kit.rs`), never drawn by hand.
- **Slow work stays off the main thread**; the main thread only puts the result in place.
- **The audio callback never blocks, locks or allocates** (`piano.rs`): it talks to the window
  through atomics (`clock.rs`) and owns its buffers.
- **Gamme's state goes only to `$XDG_STATE_HOME/gamme`**, the folder `0700`, its files `0600`.
  The library of pieces is data, not state: `$XDG_DATA_HOME/gamme/library`.
  What it downloads or keeps (the library, the SoundFonts) goes only to `$XDG_DATA_HOME/gamme`,
  with the same modes; its configuration to `$XDG_CONFIG_HOME/gamme`. One note of its state is there
  too, `update-channel-lost.json`: it says that the state folder could not be written.
- **Linux only.**
- Code, identifiers, comments and docs are in English. Rust 2024. A comment says why, not what.
- Touch only what the task needs; match the existing style.
- A new dependency of weight is said in the pull request.

## Testing

- **Tests never use the real config, state or home**: a temporary `HOME` and temporary XDG
  folders.
- **Never open a window on the user's screen.** No test opens one (GPUI's tests use its own test
  platform). A screenshot, or a look at the running window, goes through `tools/capture.sh` (with
  CI's binary, see Commands): a nested headless Weston with its own bus, `HOME` and XDG folders,
  in a sandbox (bubblewrap) whose `/tmp` and `/run/user` are its own, never the user's session.
  **Every headless run is isolated this way**: one that shares `/tmp` can take, then remove, the
  desktop's X11 display.

## How the work is organised

| Who | What |
|---|---|
| The maintainer | decides what is built, tries each milestone on their machine, and merges what they have not delegated |
| The lead agent | turns the maintainer's decisions into issues, launches the developing agents, reviews their work, keeps the tracker honest, and never hides a failure |
| Developing agents | implement one issue each, with its verification and a pull request; they never merge |
| CI | `verify`, `commit-messages` and `shape` on every pull request |

- **Issues are the tickets, and a ticket stands alone**: the what, the where, the "how to verify"
  and the base branch, with no local path. If one of them is missing, ask rather than guess.
- **`dev` is the integration branch and the default branch**; `main` holds released versions.

## Git and pull requests (non-negotiable)

`git config core.hooksPath .githooks`, once per clone: the `commit-msg` hook runs
`tools/commit-message.sh`, the `pre-commit` hook `tools/branch-guard.sh`.

- **Never commit, merge, rebase, push or force-push on `main` or `dev` directly.** On one of
  them, create a branch first. The `pre-commit` hook refuses it.
- **A branch starts from `origin/dev`**, as `feat/<n>-<topic>` or `fix/<n>-<topic>` (`<n>` the
  issue), and its pull request targets `dev`. **These two prefixes are the only ones**, whatever
  the commit's type: a documentation change goes on `feat/<n>-<topic>` or `fix/<n>-<topic>`, and
  its squash keeps its `docs(...)` type.
- Never rewrite published history. **No `--no-verify`.**
- **One commit = one intent.** No `wip` commits. Don't mix formatting and logic in one commit.
- The author is the maintainer's, whoever wrote the change. **No `Co-Authored-By` trailer and no
  mention of an agent** in a commit, an issue or a pull request.
- The subject is `<type>(<scope>): <subject>`: the **scope is required**, the subject is 72
  characters at most, starts lowercase, has no final period, and the type is one of `feat`,
  `fix`, `refactor`, `test`, `docs`, `chore`, `build`, `ci`, `perf`. `tools/commit-message.sh` is
  the judge (the `commit-msg` hook and CI's `commit-messages` job run it; `--range
  origin/dev..HEAD` checks a branch). It reads the scopes from the line below.
- Scopes: `repo`, `ci`, `app`, `ui`, `score`, `audio`, `midi`, `play`, `game`, `library`,
  `install`.
- **Subjects and bodies are in English**: the release notes are made from them.
- **Pull requests into `dev` are merged by squash only**, by the lead. The title is a plain
  Angular subject, since it becomes the commit; the description is written in the first person
  as the maintainer and ends with `Closes #<n>`. CI's `shape` job (`pull-request.yml`) is red
  without it, and copies the issue's labels and milestone onto the pull request.
- **A pull request the player can see has a line `Note: <one sentence, what the player can do
  now>`** in its description, at the start of its line (`Note: Slow a piece down to 75 %.`); a fix
  says what no longer goes wrong. The release's notes give those lines first. Leave it out when the
  player cannot see the change; `shape` warns of a `feat` or `fix` of the app without one.
- **`main` gets no squash and no merge commit**: the release pull request `dev -> main` is opened
  for review, and the `Release` workflow (`release.yml`, run from `dev`), not the merge button,
  closes it by moving `main` forward to a commit of `dev`. Only that workflow moves `main`.
- The versions, the alphas and betas, the first publication and the releases are in
  `docs/releases.md` ("Branches", "First publication", "Releasing"). In short: each push to the
  pull request of a `feat/` or `fix/` branch publishes its alpha (a branch without a pull request
  publishes nothing), each squash into `dev` a beta; no `feat/` or `fix/` branch is pushed before `dev` is GitHub's default branch; no tag is pushed by hand; the
  version is computed from the commits' types (`feat` bumps the minor, `fix` and `perf` the
  patch, a `!` after the type or a `BREAKING CHANGE:` footer the major, each one level less
  before 1.0); the squash that brings the CI into `dev` ends with `Release-As: 0.1.0`.

## Public repository

This repository is public. No private path, host, account or token goes into the code, an
issue, a pull request, a commit or an example. Examples use invented data.

## When done

Run the two local checks of Commands (`cargo fmt --check`, `tools/commit-message.sh`), push the
branch and wait for CI's verdict on its last commit (`verify`, `build`, and the pull request's
`commit-messages` and `shape`), do the checks the issue asks for, and report their real output. If
something fails, say so; don't claim green before CI is.
