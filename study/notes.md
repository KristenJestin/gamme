# Notes for docs/recording-to-score.md (throwaway branch only)

Measures: run 51791265798 (artifact `results`: work/measures.md, work/levels.md; 4 CPUs, AMD EPYC 7763).
Rubato's score figures there are WRONG (metre, bars alike, first bar): its hidden first bar was counted.
Corrected ones: artifact `again` of the last run of this branch. The same run opens the scores in Gamme
(artifact `captures`, log of job `gamme`) and tries Rubato in ONNX from Rust (log of job `rust`).

Speed, seconds of work for one of music, mean; memory: basic-pitch 0.02, 654 MB; bytedance 1.22, 1342 MB;
Transkun 0.65, 1532 MB; Rubato score mode 0.45, 5497 MB (both modes 1.18 together).
Rubato with 2 slots, batch 1: 114.1 s of audio in 47.1 s, 2,577,792 kB at most, same text.

Notes, F1 (Transkun / Rubato midi mode / bytedance / basic-pitch):
- Bach BWV 846, real: 0.999 / 0.998 / 0.995 / 0.732; heard through a telephone: 0.998 / 0.986 / 0.761 / 0.767
- Chopin prelude 4, real: 0.969 / 0.980 / 0.966 / 0.778; nocturne op. 72 no. 1, real: 0.959 / 0.956 / 0.883 / 0.745
- On Gamme's upright Rubato adds many notes, nearly all an octave or a fifth over a true one
  (invented-5 0.557, invented-1 0.784); Transkun 0.914 to 1.000 on the rows read so far.

Bars wholly right (place, hand, no note missed or added), means, not touched by the hidden bar:
- Transkun + DuET: known grand 63 %, upright 57 %; invented 76 %, 59 %; real 23 %; poor 42 %
- Transkun + MuseScore 4.7.8 import: known 36 %, 23 %; invented 28 %, 32 %; real 0 %; poor 33 %
- Transkun + my rules: known 12 %, 27 %; invented 5 %, 11 %; real 2 %; poor 28 %
- Exact notes (truth) + rules: known 27 %, invented 17 %; + DuET known 56 %; + MuseScore known 42 %:
  the writing of the score fails, not the hearing of the notes.
DuET took 8 to 69 s a piece on the CPU.

Licences read: Rubato code and checkpoint AGPL-3.0 (release notes of v1; 816,004,751 bytes; "Contact for
commercial use"). Transkun repository MIT, weights inside the package, no separate terms found yet; last push
2024-11-22. bytedance inference code MIT, weights CC BY 4.0 (Zenodo 4034264, 171,966,578 bytes). basic-pitch
Apache-2.0, last push 2025-11-13. beat_this code and weights MIT, some training files under copyright.
PM2S MIT, last push 2024-10-10. MIDI2ScoreTransformer: GitHub names no licence.
DuET: weights CC BY-NC-SA according to my earlier reading; LICENSING.md is not at the root now (404): read again.

Left: read `again`, `captures` and `rust`; levels; write the document; licences checked by another reader.
