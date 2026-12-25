`crossed-fingers.musicxml`: two measures where a note could take another's finger (an 8va, sharps, two
voices on one key, a tie), written by hand for the timeline's tests (`src/timeline.rs`). CC0.

`stacked-fingers.musicxml`: two measures with fingers in brackets and several fingers on one note,
alone or in a chord, written by hand for the timeline's tests (`src/timeline.rs`). CC0.

`octave-lines.mei`: four measures under an 8va and 8vb that the notes themselves do not say, written
by hand for the timeline's tests (`src/timeline.rs`). CC0.

`fake.7z`: a 7z of one file, `fake/fake.sf2` ("RIFF 7z stand-in"), compressed with BZip2 as the
small piano's own archive is, made with
`bsdtar --format 7zip --options 7zip:compression=bzip2 -cf fake.7z fake/fake.sf2`. It stands for
that archive in the SoundFont install tests (`src/soundfont.rs`, `src/player.rs`).

`round-and-back.musicxml`: three measures for two hands, the first two repeated, with a chord, a
sharp and a tie, written by hand for the timeline's tests (`src/timeline.rs`). CC0.

`slow-upbeat.musicxml`: three slow measures for two hands, a repeat sign inside the second, before a
64th note, written by hand for the timeline's tests (`src/timeline.rs`). CC0.

`tempo-between-ticks.musicxml`: the same measures, each at its own tempo, which changes between two
ticks of the MIDI, written by hand for the tests of the timeline and of the loops (`src/timeline.rs`,
`src/practice.rs`). CC0.

`five-fingers.musicxml`: three measures for two hands, the first two repeated, with fingerings on
chords, black keys, a tied note and very short notes, a change of finger, and notes with none, written
by hand for the fingers' tests (`src/timeline.rs`, `src/score.rs`, `src/falling.rs`). CC0.

`clefs-between-voices.musicxml`: five measures of two voices on one staff, their clefs given away from
the notes they are for, written for the clefs' tests (`src/score.rs`). CC0.

`octave-line-voices.musicxml`: two measures of two voices on one staff, under one 8va, written for
the octave lines' tests (`src/score.rs`). CC0.

`notes-to-read.musicxml`: eight measures in G major for two hands, the first four after a minuet in
the public domain, then dense chords with accidentals over a left hand that rests, for the warm-up
on a passage's notes (`src/play_screen.rs`, `src/score.rs`). CC0.

`three-staves.musicxml`: eight measures on three staves, a melody, a middle voice for the left hand
and a bass that rests in the first four, written by hand for the hands of an engraved piece
(`src/play_screen.rs`). CC0.

`far-ledger-lines.musicxml`: four measures for two hands, both far under their staff, for the height a
tall score leaves to the keys (`src/play_screen.rs`). Written for Gamme's tests, CC0.

`three-voices.mid`: a conductor track, then three note tracks with no names, the left hand first
(a bass, a melody, an inner voice), for the hands of a MIDI file (`src/timeline.rs`). Written
byte by byte for Gamme's tests, CC0.
