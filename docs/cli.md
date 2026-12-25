# The commands that read

What Gamme knows can be read from the command line, by a person or by another program: the pieces, the
progress, the recorded sessions, the daily goal, the settings, the repositories and the MIDI ports.
`src/cli.rs` has these commands.

**They change nothing.** No window opens, no file is made nor written, no lock is taken, and nothing is
asked of the network. They can run while Gamme is open, and it never waits for them.

| Command | What it gives | Example |
|---|---|---|
| `gamme history` | All that was played, of every piece, in order | `gamme history --since 2026-01-31 --json` |
| `gamme pieces` | The library, the last played first, then what the lists have that is not downloaded | `gamme pieces --json` |
| `gamme pieces show <piece>` | One piece: its file, where it comes from, its licence | `gamme pieces show 0123456789abcdef01234567` |
| `gamme progress show <piece>` | Its stars, best scores, parts learned, steps passed and runs | `gamme progress show 0123456789abcdef01234567` |
| `gamme sessions` | The recorded sessions, the oldest first | `gamme sessions --piece 0123456789abcdef01234567 --since 2026-01-31` |
| `gamme sessions show <session>` | One session summed up by bar and by hand; `--notes` adds each note | `gamme sessions show 0123456789abcdef01234567/1767200000000-77-0 --notes` |
| `gamme goal` | The daily goal, today, the streak and the week | `gamme goal` |
| `gamme settings` | The settings | `gamme settings --json` |
| `gamme repositories` | Gamme's own repository, then those added | `gamme repositories` |
| `gamme midi` | The keyboards and the MIDI outputs the computer has now | `gamme midi` |

- `<piece>` is what `gamme pieces` names a piece by: its id in the library (24 hex digits), or
  `<repository>/<key>` for one a list has. A piece removed since is still known by its id where its
  progress or its sessions are asked for.
- `<session>` is what `gamme sessions` names it by.
- `--since` takes a date (`2026-01-31`, from its first moment), a date and a time (`2026-01-31T18:05`,
  seconds if any), or ms since the epoch, as the JSON gives them. A time is the computer's own unless
  it ends with `Z` or `+01:00`. See [Catching up](#catching-up).
- `--help` after a command says how it is used.
- A file named as a command (`goal`) is opened by its path: `gamme ./goal`.

**Exit codes**, as `gamme update`: 0 done, 1 failed (a piece or a session that is not there, or that
cannot be read), 2 wrong use.

**What cannot be read**, damaged or written by a newer Gamme, is said on the error output. The rest is
given, and the code is 0. A detail of a piece that is damaged (its composer, when it was last played, the
hands of its parts, how it is practised) is said there by `gamme pieces`, `gamme pieces show` and
`gamme progress show`, and is given as if the piece had none.

## Catching up

A program that was not running finds everything again with `gamme history --json`, then with `--since`
and the `next` of the answer before. `gamme sessions` takes and gives the same; a `next` is for the
command that gave it, with the same `--piece`.

- `--since` gives **what was played at that moment or after, and what was written since**: a session is
  written a little after it is played, and longer after when a write failed. A session still recorded is
  given whatever the moment.
- `next` is a minute before the answer, or the last write of a session still recorded, so that its end
  is told too, or of a progress that a crash set aside until Gamme starts again. **The same thing may come again, with the same `id`**, and what was added to it: keep the
  last one.
- A piece's progress is one file, and so are the days: when one was saved since, all its runs, steps and
  results, or all the days, are given in the JSON. The text leaves the older ones out.
- Moments are those of the computer's clock: set back, it may hide what is played until it is there
  again.

**What has no time** is not in the history: the steps passed and the best results on the notes one by
one that an older Gamme kept, without saying when. The answer says so in `undated`, with the pieces that
have some and whose progress was saved since: `gamme progress show` gives them all as they are now.

**What is not kept, or no longer**, is found nowhere:

- a file played from outside the library;
- the sessions the player erased, and the oldest ones past 256 MiB ([`sessions.md`](sessions.md));
- the runs of a piece before its last 200;
- the minutes of a day while no goal is set: they are not counted. The sessions give the time played
  whatever the goal (`played_ms`);
- the moment a goal was reached, for a day played with an older Gamme: only its day is kept;
- the best results on the notes one by one before the one there is now;
- a run stopped midway is no run: only its session has it.

## The JSON

With `--json`, each command writes one object: `version`, which is `1`, and one key for what was asked.
Keys may be added without another `version`: ignore those you do not know. A key described here is always there,
`null` when there is nothing to say. Moments are whole ms since the epoch, speeds and accuracies whole
percents. The text without `--json` is for people, and may change.

### `gamme history`: `history`, `next`, `undated`

`history` is a list in order of time. Every entry has a `kind`, an `id` that is always the same, and
`at`, when it was; `null` when that is not known. Ignore the kinds you do not know: there may be more.

| `kind` | What it is |
|---|---|
| `session` | A session, with the keys of `gamme sessions`. `at` is when it began |
| `run` | A run to the end of the piece: `piece`, `title`, the keys of a run (see `gamme progress show`), and `session`, `hands` and `bars` |
| `best` | That run set the best score of its speed: `piece`, `title`, `speed`, `score`, and `before`, the one it beat |
| `stars` | That run gave the piece more stars: `piece`, `title`, `stars`, and `before`, `null` for none |
| `step` | A step of the practice ladder was passed: `piece`, `title`, `passage` (by its bars) and `step`, its place from 0 |
| `reading` | The best result there is on the notes one by one was set: `piece`, `title`, `passage`, `hand`, `right` notes of how many (`of`). A better one later has another `id` |
| `day` | A day with a goal: `date`, `played_ms`, `minutes` (its goal, `null` for none), `reached`, and `reached_at`, when. `at` is `null`, and it is put at the end of the day |

- **The session of a run** is the one that says so. An older Gamme did not write it: the session is then
  told by the time the run ended, from the start of the session to a minute after the last thing played. It is
  `null` when two sessions may have the run, or none.
- `hands` (`right`, `left`, `both`) and `bars` (those something was judged in) are kept with the run, and
  stay when its session is erased. For a run of an older Gamme, they come from the notes its session
  recorded, and are `null` when there is none, or it does not say which run it was: the computer slept,
  or its clock was set, during the session, or its file was written again since (a copy). A run paused
  for half an hour goes on in another session, which has only the bars played from there.
- `reached_at` is when the last minute the goal asked was played, or when the goal was lowered to what
  was played already. It is `null` when the goal was not reached, and when the moment is not known: an
  older Gamme counted it, or minutes were saved late.
- `best` and `stars` are the runs kept, added again as the window adds them. When some may be gone (a
  piece has 200, or some are of an older Gamme), no `stars` is given, and `best` is only the best score
  there is now of each speed, with the first run kept that has it: one that is gone may have had the
  same. `before` is `null` then.

`next` is what to give `--since` next time, in ms. `undated` is what the history has no time for:
`kinds`, the names `gamme progress show` gives them (`steps`, `reading`), `command`, that command, and
`pieces`, those to ask it for.

### `gamme pieces`: `pieces`

A list of:

| Key | What it is |
|---|---|
| `piece` | What the commands name it by |
| `title`, `composer` | As the window shows them |
| `kind` | `musicxml`, `mei` or `midi`; `null` when it is not downloaded |
| `level` | 1 to 5, as the lists of the window have it; `null` for none |
| `downloaded` | Whether it is in the library |
| `lists` | The repositories whose list has it: `repository` (its id), `name`, `key` (its name in that list) and `newer_file` (that list has another file than the one here) |
| `stars` | 0 to 3 |
| `begun` | Whether a progress is kept of it |
| `added`, `last_played` | `null` when it is not downloaded, or was never played |

### `gamme pieces show`: `piece`

The same keys, and:

| Key | What it is |
|---|---|
| `file` | The path of its score; `null` when it is not downloaded |
| `source` | Where it was downloaded from, or can be: `repository`, `name`, `key`, `origin`, `licence`, `credit`. `null` for a file the player added |

### `gamme progress show`: `progress`

| Key | What it is |
|---|---|
| `piece`, `title` | As above; no `title` is known of a piece removed since |
| `stars` | 0 to 3 |
| `best` | The best score at each speed: `speed`, `score` |
| `parts` | `learned` of `count`, and `next`: what comes next, in the window's words (`hands`, `bars`, `how`), `null` once all is learned. See below |
| `steps` | The steps passed of each passage: `passage`, by its bars, and `passed`, their places in the practice ladder from 0 |
| `reading` | The best result on the notes one by one: `passage`, `hand`, `right` notes of how many (`of`) |
| `runs` | The last 200 runs, the oldest first |

A run is `ended`, `speed` (its slowest), `score`, `accuracy` (as it was kept when the run ended; `null`
when nothing was timed), `best_combo`, `stars`, `waited` (the music waited for the player),
`falling_notes` (they were shown), `whole` (the whole piece, once) and `both_hands` (`null` for a run kept
before Gamme said it).

The `bars` of `next` are those the window draws and names: the first of the part when they do not all fit
on a line. They are `null`, and the error output says so, when they could not be engraved to know it.

`parts` needs the score to be engraved, as the window does. That takes a moment, and Verovio's resources
in Gamme's cache folder. The command does not put them there: until a piece has been opened in the
window with this version of Gamme, `parts` is `null` and the error output says why. A MIDI file needs
none of this.

### `gamme sessions`: `sessions`, `next`

`next` is what to give `--since` next time. `sessions` is a list of:

| Key | What it is |
|---|---|
| `session` | What the commands name it by: `<piece>/<file>`, the file as [`sessions.md`](sessions.md) names it, without its `.jsonl` |
| `piece`, `title` | The piece's id, and its title when it is in the library |
| `started`, `ended` | `ended` is when the last thing played was told, the time the computer slept left out. One being recorded is given as far as it is written, at most a few seconds late, and its `ended` moves on |
| `recording` | Whether it is being recorded; `null` when that cannot be known: the system does not say (in a container), or Gamme has its file open and not locked (it is just beginning or ending, or files cannot be locked there). `false` for one that ended, and for one a crash cut: `closed` tells them apart |
| `closed` | `true` when Gamme closed it, `false` when something cut it (a crash, a power cut, Gamme stopped by the system or before a slow disk was done). `null` when that is not known: it is or may be still recorded, or it is of an older Gamme, which did not say |
| `played_ms` | The time played, long waits left out |
| `hands`, `speeds`, `bars` | Those it went through, each once |
| `judged` | Whether the game judged anything |
| `counts` | How many notes were `right`, `late`, `missed`, `wrong` and struck too `early` |

### `gamme sessions show`: `session`

The same keys, and:

| Key | What it is |
|---|---|
| `runs` | The runs to the end of the piece that ended during the session, as above |
| `by_bar` | What was said of each bar: `bar` (as the score prints it), `measure`, then `right_hand`, `left_hand` and `either_hand`, each as `counts`. `either_hand` has the wrong keys struck while both hands play: the game does not say whose they are |
| `most_missed` | The bars with the most mistakes, three at most, the worst first: `bar`, `measure`, `missed`, `wrong`, `late`. As at the end of a run, a missed or wrong note weighs two and a late one, one; a key struck too early is a wrong one there |
| `notes` | With `--notes` only: each key struck and each note missed |

- **The accuracy is that of the `runs`**, kept as each one ended. A session has none of its own.
  `runs` is empty when they were all stopped midway, when they are no longer among the last 200 of the
  piece, and for those that another session may have (see `gamme history`).
- **The counts by bar and by hand come from the grades recorded** note by note
  ([`sessions.md`](sessions.md)), every pass counted, stopped runs included. They are not what the accuracy was counted from.
- `measure` is the bar's first place in the order of play, from 0: it tells apart two bars printed with
  the same number. A bar that a repeat plays again is counted once, with all that was said of it. In
  `notes`, it is the place where the note was played.
- A note has the keys of [`sessions.md`](sessions.md) (`at`, `key`, `velocity`, `measure`, `run`,
  `pass`, `ms`, `hand`, `grade`, `offset`), `null` or 0 where the file leaves them out, and `bar`.

### `gamme goal`: `goal`

| Key | What it is |
|---|---|
| `minutes` | The goal; `null` for none |
| `today` | `date`, `played_ms`, `reached`. What an open window has not saved yet, 15 seconds at most, is not there |
| `streak`, `best_streak` | In days; one day off does not end a streak |
| `week` | The seven days from Monday: `date`, `day` (`Mon`), `mark` (`played`, `today`, `open`) and `played_ms` |

A day ends at four in the morning.

### `gamme settings`: `settings`

| Key | What it is |
|---|---|
| `piano` | The id of the built-in piano's sound |
| `midi_out`, `midi_in` | The MIDI output and the keyboard chosen, by the names `gamme midi` gives; `null` for the built-in piano, and for every keyboard |
| `touch` | `light`, `normal`, `heavy`, `fixed` |
| `latency_ms` | How late the player's keys land |
| `effects` | `strength` (`off`, `light`, `medium`, `strong`), and those left out (`without`) |
| `note_names` | `letters` (C D E) or `syllables` (do ré mi) |
| `key_names` | Whether the piano's keys carry their names |
| `check_updates` | Whether Gamme looks for new versions |
| `colours`, `shade` | `gamme` or `omarchy`; `light` or `dark` |

### `gamme repositories`: `repositories`

A list of `repository` (its id), `name`, `address`, `own` (Gamme's own), `added`, `read` (when its list
was last read), `pieces` (how many it lists; `null` when its list was never read) and `downloaded` (how many of
them are here).

### `gamme midi`: `midi`

| Key | What it is |
|---|---|
| `inputs` | The ports keys may come from: `name`, and `listened`, whether Gamme listens to it with these settings |
| `outputs` | The ports a piece may sound on: `name`, and `chosen` |

Both are `null` when the system's MIDI cannot be asked. The ports are listed, never opened.
