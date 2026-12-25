# Practice sessions

Gamme keeps what was played of each piece of the library, note by note, with what the game said of it.
It stays on the computer: nothing is sent anywhere. This is the format, for a program that reads it;
`src/sessions.rs` writes it.

## Where

`$XDG_DATA_HOME/gamme/sessions/<piece>/<start>-<process>-<count>.jsonl` (`~/.local/share` when the
variable is not set):

- `<piece>` is the piece's id, the name of its folder in `$XDG_DATA_HOME/gamme/library`;
- `<start>` is when the session began, in ms since the epoch, by the computer's clock. When that is no
  later than the `<start>` of a file already there, of any piece, it is 1 more than the highest of them:
  the names sort the files in the order they were made, though the clock was wrong. A `<start>` of 2^62 or
  more is left out of this: no clock says it, a file was named so by hand, or by an older Gamme after
  one that was, and it sorts after all the others. Only when the file says itself that it was named so (its
  `place`) is it followed as any other: it was made after one named by hand just below. The date to show is
  `started`, in the file: `<start>` may be no date, and a file that cannot be
  read has none. The rest of the name only keeps two of them apart.

A session begins with the first thing played once a piece is opened, and ends when the piece is left.
Half an hour with nothing, 8 MiB written, or the sessions erased meanwhile: what comes next is another
session. A piece opened and not played has none. Folders are `0700`, files `0600`.

## A file

JSON Lines: each line is one object with one key, which says what the line is. The first is `session`,
the second `setting`. Times are whole milliseconds; `at` is since the session
began, the time the computer sleeps left out.

```json
{"session":{"version":1,"app":"0.5.0","piece":"0123456789abcdef01234567","file":"…64 hex digits…","started":1767200000000,"bars":["1","2","1","2","3"],"written":[0,1,0,1,2],"ends":true}}
{"setting":{"at":0,"hands":"both","speed":50,"wait":false,"piano":true,"loop":[[0,3]],"step":{"passage":"1-2","step":3}}}
{"bar":{"at":0,"measure":0}}
{"note":{"at":1012,"key":72,"velocity":80,"measure":0,"ms":500,"hand":"right","grade":"perfect","offset":12}}
{"note":{"at":1700,"key":49,"velocity":64,"measure":0,"ms":850,"grade":"wrong"}}
{"note":{"at":2350,"key":48,"measure":0,"ms":1000,"hand":"left","grade":"missed"}}
{"run":{"at":2400,"run":0,"ended":1767200002}}
{"end":{"at":9000}}
```

### `session`

| Key | What it is |
|---|---|
| `version` | The format: `1` |
| `app` | The version of Gamme that wrote it |
| `piece` | The piece's id |
| `file` | The SHA-256 of the piece's file as it was played. Another one may have other bars |
| `started` | When it began, in ms since the epoch, as the computer's clock said, right or wrong |
| `bars` | The bars as the score prints them, in the order of play: a repeated bar is there each time. Empty when the piece prints none (a MIDI file): they are counted from 1 |
| `written` | The bar of the written score each of `bars` is, from 0. A repeated bar has the same each time; two bars whose number is printed twice have not. Empty when nothing is repeated |
| `ends` | Whether this Gamme marks the end of the sessions it closes (see `end`). Left out by an older one |
| `place` | The `<start>` the file was given, when it is 2^62 or more. Left out for every other, and by an older Gamme |

### `setting`

How the piece is played from there on, until the next one.

| Key | What it is |
|---|---|
| `hands` | What the player plays: `right`, `left`, `both`, or `listen` (the computer plays) |
| `speed` | In percent of the piece's tempo |
| `wait` | Whether the music waits for the player |
| `piano` | Whether a piano is connected |
| `loop` | The measures looped, each stretch its first and last, as places in `bars` from 0. Left out for none |
| `step` | The step of the practice ladder, while it leads: its passage, and its place in the ladder from 0. Left out otherwise |

**Nothing is missed while `piano` is false or `hands` is `listen`**: no `missed` is written then,
whatever the piece went over, nor for the notes due just before a piano is plugged in, nor in the
quarter of a second before a piano unplugged is found gone.

### `bar`

The piece goes into a measure: `measure` is its place in `bars`, from 0.

### `note`

A key struck, or a note missed. When a key is let go is not kept.

| Key | What it is |
|---|---|
| `at` | When it was struck. For a note missed, when the game said so, some 350 ms after |
| `key` | The MIDI key, 60 the middle C |
| `velocity` | 1 to 127. Left out for a note missed |
| `measure` | Where in the performance: a place in `bars`, from 0. The bar the player sees is `bars[measure]`. For a key struck too early, that of its note, as `pass` and `ms` |
| `run`, `pass` | Which time over it was: another `run` each time the piece ends or other hands play, another `pass` of it at each turn of the loop and each jump. Left out for 0 |
| `ms` | Where in the piece, at its own tempo: the moment of the note, or where a key for no note was struck |
| `hand` | `right` or `left`: the note's, or the only one played. Left out for a wrong key while both play: the game does not say whose it is; and for a key with no `grade` |
| `grade` | What the game said: `perfect` and `good` (right), `late`, `missed`, `wrong`. Left out when it said nothing of that key: on a pause, while the computer plays, struck again for a chord the music waits for, only to start a step long before its first note, or for no note as one passage repeated changed into the next. A note struck then is `good` where it would be `late` |
| `offset` | How far after its note it was struck, before when negative, in real time, the keyboard's delay taken away. Left out when the timing does not count: the music waits, or the key is for no note |

- **Early** is a `wrong` with an `offset`: a key struck 120 to 250 ms before the next note of that key,
  whose `hand`, `measure`, `pass` and `ms` it has. For the game it is wrong, and the note is still to be
  played: `missed` unless it is struck again, on a line of its own. A `wrong` without an `offset` is for
  no note. While the music waits there is no timing, and nothing is early.
- **Notes in unison** (one key on two staves) are two lines for one strike.
- **The order** is the one the game said them in: a note missed comes after keys struck later than it.

### `run`

The piece was played to its end: that run is over. It is in the file that was written then, that of its
last notes unless the piece went on after half an hour of pause without any.

| Key | What it is |
|---|---|
| `run` | Which one, as the notes have it |
| `ended` | When, in **seconds** since the epoch: the run that `gamme progress show` gives with that `ended` (there in ms) |

One that the player stopped midway has no such line, nor has what is played while the practice ladder
leads, nor any run of an older Gamme.

### `end`

The session is over, and nothing comes after it: the piece was left, or another session follows. `at` is
when it was closed, which may be long after the last thing played.

Gamme quitting, in the middle of a run too, writes what was played last and this mark together: its
window goes at once, and its process waits until they are on the disk, for 5 seconds at most (a disk that
hangs in the middle of a write may hold it longer: the system ends no process there). The file is locked
until then: a Gamme opened again meanwhile writes its own, and takes this one neither for cut nor
for an old one.

A file without it was **cut** (a crash, a power cut, Gamme stopped by the system or before a slow disk was
done), but only when all three are true:

- its first line has `"ends": true`: an older Gamme marked no end;
- it is not being written: none holds its lock (where files cannot be locked, that says nothing);
- it was read after that was known: it may have been closed just before.

## Reading

- A line that is not JSON, or whose key is not known, is skipped: a power cut may leave the last one
  cut, and later versions may add some. Keys that are not known are ignored.
- A file whose `version` is above the one known is not read. Gamme itself leaves it as it is.
- A file being written grows at its end, every two seconds, and holds a lock (`flock`). Read it as it
  is; never write in it.

## What can still be lost

- **A crash or a power cut** costs what was played since the last write: about two seconds, more on a
  slow disk.
- **Gamme quitting on a disk that does not answer within 5 seconds** (it hangs, it is full, another Gamme
  keeps the folder) costs the same: what was not on the disk by then is lost, and the session is cut.
- **The computer shutting down** may stop Gamme before these 5 seconds are over.

What was written before is never touched by any of them.

## How long they are kept

256 MiB for all the pieces. Past that, the oldest sessions are removed whole when another begins,
whatever their piece; one being recorded never is, and may go over by its own 8 MiB. The files of a
newer format are neither counted nor removed. Where files cannot be locked (some network folders), it
cannot be told which are being recorded: none is removed, and the limit does not hold. When the lock of a
file fails only as the file is made, it is tried again every two seconds until it is had or the piece is left: only until then
may another Gamme that makes room take that session for an old one. A network folder that does not answer
that lock holds up neither what is written of the session nor Gamme quitting.

The oldest is the one whose name has the lowest `<start>`, or `started` in its place from 2^62 on, unless the
file has that `place`. A session dated in the future by a wrong clock
is thus older than those played after it, and one dated in the past newer than those played before it.
The files an older Gamme writes have the clock's word alone: a wrong date among them stays wrong, and one
written once a file is dated in the future is taken for older than that one and those that follow it.

The player may erase the sessions of a piece, or all of them, while one is recorded too: what was
played before never comes back. `sessions/erased.json` says when it was, for the windows open then: in
ms since the computer started, for `all` and for each of `pieces`, and the name of that start (`boot`). The stars, the best scores and the parts
learnt are kept elsewhere and stay.
