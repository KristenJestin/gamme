# From a piano recording to a score

A study for issue #41, before any code (issue #453): can a recording of solo piano become a score a
beginner can play? Measured and read on 25 December 2026. **The parts on licences are a reading of
public sources, not legal advice.**

## In short

**Go for a smaller goal: a draft, made by a separate command, that a person corrects before Gamme
teaches it. Do not build "give a recording, get a piece to learn".**

- **The notes are nearly solved.** On three real performances, the best models agree with the score
  at 0.96 to 1.00 (F1, section 3).
- **The writing is not.** With the only model that fits Gamme's licence and writes a score, Rubato, 20 to
  38 % of the bars are right on a clean grand piano sound, and 1 to 4 % on the small upright.
  On the three real performances: 86 %, 8 % and 0 %.
- **Many of the mistakes are one mistake.** The bar lines fall in the wrong place, or every value is
  half or double what it should be, for the whole piece. Without counting those, 60 to 68 % of the
  bars are right on the grand. That is why a corrected draft is worth trying.
- **It can run without Python**: Rubato ran from Rust, on a plain CPU, and gave the same text.

A wrong score is worse here than no score: Gamme teaches to read, and a beginner cannot tell that a
bar is wrong. **The first ticket is a test that can end the project** (section 7).

## 1. Audio to notes: which models

"Measured" is this study's (section 3). The rest was read, on the page linked.

| | [Rubato](https://github.com/nctamer/rubato-transcription) v1.0.1 | [Transkun](https://github.com/Yujia-Yan/Transkun) V2 | [ByteDance's](https://github.com/qiuqiangkong/piano_transcription_inference) | [Basic Pitch](https://github.com/spotify/basic-pitch) |
|---|---|---|---|---|
| Gives | notes, or a score | notes | notes | notes (any instrument) |
| Licence of the code | AGPL-3.0 | MIT | MIT | Apache-2.0 |
| Licence of the weights | [AGPL-3.0](https://github.com/nctamer/rubato-transcription/releases/tag/v1), said for the checkpoint itself | **not said**: they come inside the MIT package; [two](https://github.com/Yujia-Yan/Transkun/issues/43) [questions](https://github.com/Yujia-Yan/Transkun/issues/45) about them have no answer | [CC BY 4.0](https://zenodo.org/records/4034264) | in the Apache-2.0 repository, no other terms seen |
| Weights | 816 MB | not measured | 172 MB | not measured |
| Memory, measured | 5.8 GB; 2.6 GB with its smallest settings | 1.6 GB | 1.4 GB | 0.7 GB |
| Seconds of work for one of music, measured | 0.50 for a score, 0.68 for notes | 0.65 | 1.22 | 0.02 |
| Without Python | **yes, measured** | not tried | not tried | an ONNX file is published, and was the one measured, from Python |
| Last push | November 2026 | November 2024 | November 2026 | November 2025 |

Speed and memory are those of free CI machines with 4 cores and no graphics card. Speed is the mean over
29 recordings. **Each model ran on another processor** (AMD EPYC 7763 for Rubato, 9V45 for Transkun, 9V74
for ByteDance's, Intel Xeon 8573C for Basic Pitch), so the speeds give an order of size, not a ranking.

**Rubato from Rust.** Its two halves were exported to ONNX (487 and 302 MB) and run by a program of 54
lines with the `ort` crate. On the first 40 seconds of Chopin's prelude, all 245 tokens are those of
Python, in 6.6 s and 2.8 GB. A version reduced to 8 bits (302 MB in all) was faster but differed from the first token;
whether its score is good was not measured. The program was given the sound already
prepared: reading the audio, joining the windows and writing MusicXML are still to be written.

**A doubt on every one of the first three.** Rubato ([its paper](https://arxiv.org/abs/2605.24291)),
Transkun (its README) and ByteDance's ([its training code's README](https://github.com/bytedance/piano_transcription)) learnt from [MAESTRO](https://magenta.tensorflow.org/datasets/maestro), which is CC BY-NC-SA 4.0. Whether that
binds the weights is not settled; their authors published them all the same. Rubato's terms are
at least explicit, and are Gamme's own.

Rubato is young: published in November 2026, 17 stars, one release of its weights.

Not measured: [Aria-AMT](https://github.com/EleutherAI/aria-amt), whose code is Apache-2.0 and whose weights' terms were not checked.

## 2. Notes to a score

Two ways exist: one model that writes the score from the sound (Rubato), or notes first, then
something that finds the beats, the metre, the values and the hands.

| What writes the score | Licence | Verdict |
|---|---|---|
| Rubato, from the sound | AGPL-3.0, weights too | **usable**; measured |
| MuseScore Studio 4.7.8, importing MIDI | GPL-3.0; the player's own program | usable beside Gamme; measured |
| Simple rules written for this study, on the beats heard by [beat_this](https://github.com/CPJKU/beat_this) | beat_this: MIT, weights too; some of its training files are under copyright, its README says | usable; measured, the weakest |
| [DuET](https://github.com/wei-zeng98/DuET) | code MIT, **[weights CC BY-NC 4.0](https://github.com/wei-zeng98/DuET/blob/main/docs/LICENSING.md)** | **not usable**: a non-commercial limit cannot go with the AGPL's freedoms. Measured to know what is possible |
| [MIDI2ScoreTransformer](https://github.com/TimFelixBeyer/MIDI2ScoreTransformer) | none stated | not usable; not measured |
| [PM2S](https://github.com/cheriell/PM2S) | MIT, weights not checked | gave no result in my runs, and I did not look further |

How they fail, by what matters to a player:

- **Bars.** The commonest failure. The metre is a near one (4/4 for 2/4, 12/8 for 6/8), or all values are
  halved or doubled.
- **Rhythm.** Good once the scale is set aside: Rubato has 97 to 99 % of the steps from one chord
  to the next right on the grand.
- **Hands.** 98 to 99 % right for Rubato on the grand, 88 to 94 % for my rules.
- **Names of the notes** (F sharp or G flat): 99 to 100 % right for Rubato on the grand.
- **Slow, free playing** breaks everything that hears beats first: MuseScore's import has no bar right on
  the real performances.

The writing fails on its own, whatever the hearing: given the **exact** notes, MuseScore's import still
has only 42 % of the bars right on the known pieces and 25 % on the invented ones; my rules, 27 % and 17 %.

## 3. How good is it really

### The recordings

29 in all. None is anyone's private file, and none is in the repository.

| | What | Licence |
|---|---|---|
| 3 real performances | Bach, prelude BWV 846, by [Kimiko Ishizaka](https://archive.org/details/bach-well-tempered-clavier-book-1); Chopin, prelude op. 28 no. 4 and nocturne op. 72 no. 1, from [Musopen's Chopin](https://archive.org/details/musopen-chopin-complete-works-flac) | CC0, as their pages say (the Bach's says CC0 in words, and links to the Public Domain Mark) |
| 6 known easy pieces, played by a program on 2 pianos | from [`pieces/`](../pieces): Czerny, Petzold, Schumann (2), Mozart, Burgmüller | scores CC0 |
| 6 invented pieces of 16 bars, on the same 2 pianos | made by the script, so that no model can have learnt them | made here |
| 2 of the above, spoilt | the Bach and the Petzold, heard as through a telephone in a room, with hiss | as above |

The two pianos are Gamme's small upright ([CC0](https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html))
and the grand of the FluidR3 sound bank (MIT). The program plays unevenly, as a person does: the speed drifts and no two notes fall together.

**Two warnings.** Rubato learnt from PDMX, where Gamme's own pieces come from: its results on
the known pieces and the real performances may flatter it. Only the invented ones cannot. And **no home recording of a
real, ordinary piano was measured**: I found none that was free with a known score.

### The notes

F1 joins the notes missed and the notes added into one figure; 1 is perfect. It is taken against the score,
so an ornament played but not written counts as added.

| | Transkun | Rubato | ByteDance's | Basic Pitch |
|---|---:|---:|---:|---:|
| Bach, real | 0.999 | 0.998 | 0.995 | 0.732 |
| Chopin's prelude, real | 0.969 | 0.980 | 0.966 | 0.778 |
| Chopin's nocturne, real | 0.959 | 0.956 | 0.883 | 0.745 |
| Bach, spoilt | 0.998 | 0.986 | 0.761 | 0.767 |
| 12 pieces on the grand, mean | 0.994 | 0.959 | 0.977 | 0.847 |
| 12 pieces on the upright, mean | 0.971 | **0.745** | 0.832 | 0.869 |

**Rubato invents notes on the small upright**: 1,446 added for 2,054 written. All but 33 (counted
afterwards, from the same files) stand over a note really played, higher by an octave, two octaves, an octave and a fifth,
two octaves and a third, or two octaves and a fifth: it hears the overtones as notes. Transkun
adds 73 on the same recordings. Whether a real upright does the same is the first thing to find out.

### The score

A bar is **right** when no note is missed or added, and each starts at its place in the bar and is given to the
correct hand. **How long each note is held is not counted**: with it, Rubato falls from 38 to 36 % and from 20 to 15 % on the
grand, and from 86 to 83 % on the Bach. A bar is **right but for the bar lines** when only the bar lines, or one factor
on all the values, are wrong. Means over the pieces of each group.

| | Rubato: right | but for the bar lines | Transkun + MuseScore: right | but for the bar lines | Transkun + DuET (not usable): right | but for the bar lines |
|---|---:|---:|---:|---:|---:|---:|
| 6 invented, grand | 38 % | 60 % | 28 % | 50 % | 76 % | 79 % |
| 6 known, grand | 20 % | 68 % | 36 % | 64 % | 63 % | 96 % |
| 6 invented, upright | 1 % | 1 % | 32 % | 39 % | 59 % | 60 % |
| 6 known, upright | 4 % | 16 % | 23 % | 43 % | 57 % | 82 % |
| 3 real | 31 % | 54 % | 0 % | 0 % | 23 % | 58 % |

The means hide a wide spread. Rubato on the six invented pieces, on the grand: 94, 88, 38, 6, 0 and
0 %. The three real ones: Bach 86 %, Chopin's prelude 8 %, the nocturne 0 %. The measure is
hard on the nocturne: Rubato writes it in 12/8, where Gamme's file has triplets in 4/4, which is a
fair way to write it.

### In Gamme

Every score made was given to Gamme (0.2.0-beta.153), 210 in all. It engraved the 181 that
Rubato did not write. **It refused 18 of Rubato's 29**: "a tempo of it is too slow or too fast to
be played". Rubato writes the player's exact speed at each note, and a hidden bar for the silence before the music. With both taken out, **all
29 open**. So this is a matter of writing our own MusicXML, not a limit of the model.

### What a beginner would see

**Good.** The first invented piece, 4/4 in C major, on the grand: 15 bars of 16 right, both hands on their
own staff, plain chords in the left hand. It reads as a beginner's piece.

**Nearly good.** The fourth, in 6/8, comes out in 12/8:

| | Bar 1 | Bar 2 |
|---|---|---|
| Written | 6/8: ♪ ♪ ♪ ♩. | 6/8: ♩ ♪ ♩ ♪ |
| Made | 12/8: ♪ ♪ ♪ ♩. ♩ ♪ ♩ ♪ | (in bar 1) |

Every note, hand and value of these two bars is right, and one choice, "6/8", would mend them. In the whole piece it
would leave 12 bars of 16 right; the others have a note missed or added.

**Misleading.** Petzold's Minuet in G, on the grand, has all its 204 notes found, and yet no bar right:

| | Metre | First bar, right hand |
|---|---|---|
| Written | 3/4 | D ♩, G A B C ♪♪♪♪ |
| Made | 4/4, then 6/8, then 3/4 | D ♪, G A B C in sixteenths, D G G ♪♪♪ |

The values are halved, two bars are put in one, and the metre changes twice. The keys and their
order are right, and the reading it teaches is wrong.

**Lost.** The fifth, in 2/4, on the grand: 30 notes added to 105, one bar right.

## 4. Difficulty

It can be computed. The six criteria of [`pdmx.md`](pdmx.md), section 3, were written again and
run on the 60 published pieces: **50 get their published level, 10 are one level off**, none further. Three of the
published levels had been changed by hand, so not all of the ten are errors.

This is not independent proof: the levels came from the same criteria, and no teacher has reviewed them.

**It is only as good as the score.** Computed on the scores made, against the same measure on the right
score, the level is the same for 15 of 29 by Transkun and MuseScore, and for 6 of 29 by Rubato, where it is most often
too high: notes added and values halved both look like difficulty. So the level is to be computed after
the correction, never before.

An explanation by passage was not tried.

## 5. What a person would correct, and the smallest useful version

In the order they pay:

1. **For the whole piece:** the metre, values twice or half as long, where the first bar starts.
   On the grand, that takes Rubato at best from 20 to 68 % of the bars on the known pieces, from 38 to 60 % on the invented.
2. **Notes added** over a real one, an octave or more above. A second model, or a rule, could mark them; neither was tried.
3. **Bar by bar:** the third of the bars that is left, on a good recording. On a poor
   one, nearly all of them, and typing the score afresh is quicker.

The smallest useful version is a **command outside the window**: a recording in, a MusicXML draft out,
with the three choices of point 1 as options. The person corrects the rest in a score editor such as MuseScore,
then adds the file to Gamme, which already takes it. No editor in Gamme, no promise to a beginner; the
user is a teacher, or a player who reads music.

## 6. Costs and risks

- **Size:** 816 MB to download, for one feature. It cannot come with the app: it would be asked for, as the larger pianos are.
- **Memory:** 2.6 to 2.8 GB while it works. Time is not a problem: under a minute for a piece of two minutes.
- **A heavy dependency:** ONNX Runtime. The test program, which holds little else, weighs 27 MB.
- **To be written in Rust:** the reading of the audio, the joining of the 40-second windows, and Rubato's text turned
  into MusicXML. None is hard to test, since Python's answer is known.
- **One young project.** If Rubato stops, there is no replacement with clear terms today.
- **The training data** (section 1): a claim against the weights would end the feature.
- **The rights on the music.** A recording is often under copyright, and so is the piece. A draft for one's own use is
  the player's affair; Gamme must neither send nor share it.

**What would change my mind.**
Towards a full "go": a score writer as good as DuET under terms Gamme can take. DuET's
figures show that most of the gap can be closed; its authors could also be asked for other terms.
Towards "stop": the first ticket below failing.

## 7. The tickets that would follow

In this order; each waits for the one before, but the last, which stands alone.

1. **Test Rubato on home recordings of easy pieces, and decide.** At least ten recordings of levels 1 and 2, on ordinary
   pianos, with a telephone, free or made for it. **Go on only if half of them have 3 bars in 4 right but
   for the bar lines.** Today the middle of the 12 pieces on the grand is at 76 %, and of the 12 on the upright at 0 %. In the
   same ticket: try to remove the overtones heard as notes.
2. **Make a draft from a recording, as a separate command**: Rubato's ONNX files, the audio read, the
   windows joined, MusicXML written without tempos that Gamme refuses.
3. **Choose the metre, the scale of the values and the first bar of a draft**, as options of that command.
4. **Mark the bars to check in a draft**: metre changes, notes that look like overtones, bars unlike their neighbours.
5. **Compute the level of any piece of the library**, from the criteria of `pdmx.md`. It is useful
   without recordings.

An editor of scores in Gamme, and recordings in its window, are left out on purpose until 1 to 4 have been used.

## 8. How to run the measures again

The figures come from the temporary workflow of pull request #454, which is never merged. Its script,
workflow, Rust program and export are at commit `f3c73a8` there
(`docs/recording-to-score.py`, `.github/workflows/study.yml`, `study/`). They are not kept here:
the script is over 600 lines long. The check of all 210 scores in Gamme is the older `study/gamme.sh` of commit `ce2de5e`;
at `f3c73a8` it takes Rubato's 29 only, without their tempos.

| Run | What it gave |
|---|---|
| 51791265798 | the recordings, the notes, the scores, speed and memory |
| 51802980321 | Rubato from Rust; the 210 scores in Gamme |
| 51806094981 | the tables of section 3 and the levels; Rubato's scores in Gamme without their tempos |

To run all of it, take out the `if: false` lines and the `run-id` of the downloads in the workflow. The results the runs
keep are deleted after a few days; the figures are in this page.

A fault was found and corrected on the way: Rubato's hidden first bar was first read as its metre. The tables
here come from the last run, after the correction.
