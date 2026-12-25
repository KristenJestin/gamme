# The events

Gamme tells the other programs of the same user, on the same computer, what happens in a practice: a
piece opened, a practice that begins or ends. It does not know who listens, or whether anybody does.
Nothing leaves the computer. `src/events.rs` has the events, their names and their data.

**An event is the ring, the command line has the detail** ([`cli.md`](cli.md)): an event about something
saved leaves only once it is on the disk, so that `gamme history` gives it at once.

They are sent with [bugle](https://github.com/KristenJestin/bugle), from the source `app.gamme`: on
Linux, each is a signal of the D-Bus session bus, of the path `/app/gamme` and the interface
`app.gamme`, with one string, its data in JSON.

## The events

| Event | When | Its own keys |
|---|---|---|
| `PieceOpened` | A piece is opened. Alone, it does not mean that something was played | None |
| `PracticeStarted` | The first key is struck on it, or the first one after a `PracticeEnded` that was `idle` | None |
| `RunEnded` | A run reaches the end of the piece, or of the bars repeated once they are over; not each turn of a loop, and never for a loop with no end chosen | `from_bar`, `to_bar`, `hands`, `speed`, `accuracy` |
| `StepPassed` | A step of the practice ladder is passed | `from_bar`, `to_bar`, `step` |
| `GoalReached` | The daily goal is reached, once a day | `minutes`, `goal` |
| `PracticeEnded` | The piece is left, Gamme closes, or no key was struck for five minutes | `minutes`, `reason` |
| `ExerciseStarted` | An exercise prepared for the player ([`cli.md`](cli.md#preparing-an-exercise)) is opened to be played, the first time | `exercise` |
| `ExerciseFinished` | It is played three times in a row without a mistake, the first time | `exercise` |
| `ExercisePutAside` | The player does not want it: it is not offered any more | `exercise` |
| `ExercisePutBack` | He undid that: it is offered again | `exercise` |

A piece only listened to, an exercise too, gives `PieceOpened` and nothing else. There is no event for each note.

## The data

An invented `RunEnded`:

```json
{
  "version": 1,
  "at": "2027-01-05T18:42:10Z",
  "piece": "example-minuet",
  "session": "example-minuet/example-session",
  "from_bar": 1,
  "to_bar": 8,
  "hands": "both",
  "speed": 60,
  "accuracy": 92
}
```

Every event has the first four keys:

| Key | What it is |
|---|---|
| `version` | `1`. A key may be added without changing it: ignore those you do not know. One renamed, removed or given another meaning raises it |
| `at` | When it happened, in UTC (RFC 3339): the event may leave later |
| `piece` | The piece's id in the library, which `gamme pieces show` takes; `null` for a file outside the library, or when no piece is open (a goal lowered to what was played) |
| `session` | The recorded session's id, whole, as `gamme sessions show` takes it: the piece's id, a `/`, then the session's own; `null` when nothing is recorded, or nothing could be written in time, and for an event about an exercise |
| `exercise` | The exercise's id, as `gamme exercises show` takes it, which has the sessions it was played in |
| `from_bar`, `to_bar` | The first and the last bar, numbered as on the score (12 for `12a`), counted from 1 where it has no numbers; `null` for a bar whose name does not begin with a number |
| `hands` | Those the player played: `right`, `left` or `both` |
| `speed` | In whole percent of the piece's own tempo, the slowest of the run; for bars repeated, that of their rounds |
| `accuracy` | In whole percent; `null` when nothing was timed. For bars repeated, over all their rounds and nothing played before them; for the piece, a note played again counts as it was the first time |
| `step` | The step's place in the practice ladder, from 0, as `gamme progress show` has it |
| `minutes` | Whole minutes played: today for `GoalReached`; in this practice for `PracticeEnded`, a wait between two keys counted for 30 seconds at most |
| `goal` | The daily goal, in minutes |
| `reason` | Why the practice ended: `left` (the piece was left), `closed` (Gamme was closed), `idle` (five minutes without a key) |

**There is never a path nor a file name.** Read an event as news, not as an order: any program of the
user can send one under any name.

## What to expect

- **They come in order**, but `GoalReached`: the minutes are saved every 15 seconds, so that it may come
  after a `PracticeEnded` that was later. Those about an exercise come in order among themselves, not
  among the others: `ExerciseFinished` may come before the `RunEnded` of the same bars, and
  `ExerciseStarted` before `PieceOpened`. Their `at` tells.
- **They come a little late**: what is played is written every 2 seconds, and an event waits for it.
- **An event may be missing.** They are live: one that nobody was listening for is gone. Some are dropped
  when the bus does not answer (for 5 seconds each time) or when too many wait, and an event about
  something that could not be saved is not sent. None is sent twice. `gamme history --since` gives
  everything back.
- **As Gamme closes**, each of its last events leaves once what it tells is on the disk, just after the
  window is gone. The whole quit has 5 seconds, the writes first; the events have what is left of them,
  and one second at most. On a disk that takes it all, or a bus that hangs, some do not leave, though
  what they tell may have been saved.
- **After a crash, there is no `PracticeEnded`**, nor when the computer stops before Gamme is done.
  `gamme sessions` says how a session ended (`closed`).
- **A `StepPassed` may be missing** when the step could not be saved at first: it is saved later, and not
  told then.
- **A `GoalReached` may have no `session`** though one is recorded: it has that of the last
  `PracticeStarted`, `null` when the practice began with the notes learnt one by one, which are not
  recorded.
- **A `GoalReached` may be missing** when Gamme closes at the very moment the minutes are saved. There is
  none for a goal lowered with the command line to what was played already.
- `idle` is told as of five minutes after the last key, and the session goes on being recorded: the keys
  struck next may be of the same one.
