"""The measures of docs/recording-to-score.md, to run again (never on a computer in use: it is heavy).

  prepare WORK            the recordings: free ones fetched, easy pieces of pieces/ played by a program
  transcribe MODEL WORK   audio to notes: basicpitch, bytedance, transkun or rubato (its score too)
  score WORK              notes to MusicXML, by simple rules written here (beats heard by beat_this)
  measure WORK            both compared with the right scores, as tables
  levels WORK             the difficulty of docs/pdmx.md, section 3, computed again

Needs ffmpeg, fluidsynth and, by command, the packages named where they are imported.
"""

import json
import re
import resource
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import zipfile
from bisect import bisect_right
from collections import Counter, defaultdict
from fractions import Fraction
from pathlib import Path

import numpy as np

ARCHIVE = "https://archive.org/download/"
BACH = "Kimiko Ishizaka - Bach- Well-Tempered Clavier, Book 1 - 01 Prelude No. 1 in C major, BWV 846.flac"
# Real performances, CC0, whose right score is in pieces/.
REAL = {
    "bach-bwv-846-prelude": "bach-well-tempered-clavier-book-1/" + BACH,
    "chopin-prelude-4": "musopen-chopin-complete-works-flac/Preludes, Op. 28 - No. 4 'Suffocation'.flac",
    "chopin-nocturne-op-72-1": "musopen-chopin-complete-works-flac/Nocturne in E minor, Op. posth. 72.flac",
}
# Played by a program from the score, at so many quarter notes a minute.
PLAYED = {
    "czerny-recreation-1": 100,
    "petzold-minuet-g": 110,
    "schumann-melody": 92,
    "mozart-k-2": 100,
    "schumann-wild-horseman": 150,
    "burgmuller-arabesque": 120,
}
# Made up here, so that no model learnt them: metre, sharps, minor, left hand, quarter notes a minute.
MADE_UP = {
    "invented-1": ("4/4", 0, False, "held", 96),
    "invented-2": ("3/4", 1, False, "waltz", 120),
    "invented-3": ("4/4", -1, False, "alberti", 108),
    "invented-4": ("6/8", 2, False, "rocking", 99),
    "invented-5": ("2/4", 0, True, "held", 80),
    "invented-6": ("4/4", -2, False, "broken", 100),
}
# Played on two pianos: Gamme's own small upright (CC0), and the grand of FluidR3 (MIT, Debian's package).
PIANOS = {"": "**/*.sf2", ".grand": "/usr/share/sounds/sf2/FluidR3_GM.sf2"}
# Heard again as through a telephone in a room.
POOR = ["bach-bwv-846-prelude", "petzold-minuet-g.grand"]
MODELS = ["basicpitch", "bytedance", "transkun", "rubato"]


def read_score(path):
    """The notes of a score (grace notes left out, ties joined, repeats not played) and its bars."""
    import partitura as pt

    path = Path(path)
    if path.suffix == ".mxl":
        with zipfile.ZipFile(path) as z:
            name = next(n for n in z.namelist() if n.endswith("xml") and "META-INF" not in n)
            path = path.with_suffix(".unpacked.musicxml") if path.parent.name != "scores" else Path("/tmp") / (path.stem + ".musicxml")
            path.write_bytes(z.read(name))
    # Rubato puts a hidden bar before the first, the silence before the music: it is not on the page.
    text = path.read_text(encoding="utf-8", errors="replace")
    if "rubato-playback-preroll" in text:
        path = Path("/tmp") / f"shown-{path.name}"
        path.write_text(re.sub(r'<measure [^>]*id="rubato-playback-preroll.*?</measure>', "", text, flags=re.S), encoding="utf-8")
    parts = pt.load_musicxml(str(path), force_note_ids=True).parts
    part = parts[0] if len(parts) == 1 else pt.score.merge_parts(parts, reassign="staff")
    quarter = lambda t: float(part.quarter_map(t))
    bars = [(quarter(m.start.t), quarter(m.end.t)) for m in part.iter_all(pt.score.Measure)]
    starts = [b[0] for b in bars]
    times = [(quarter(t.start.t), t.beats, t.beat_type) for t in part.iter_all(pt.score.TimeSignature)]
    keys = [k.fifths for k in part.iter_all(pt.score.KeySignature)]
    beats, unit = times[0][1:] if times else (4, 4)
    upbeat = max(0.0, beats * 4 / unit - (bars[0][1] - bars[0][0]))
    notes = {}
    for n in part.note_array(include_staff=True, include_pitch_spelling=True, include_grace_notes=True):
        if n["is_grace"]:
            continue
        on = float(n["onset_quarter"])
        bar = max(0, bisect_right(starts, on + 1e-4) - 1)
        note = dict(on=on, dur=float(n["duration_quarter"]), pitch=int(n["pitch"]), bar=bar,
                    pos=round(on - starts[bar] + (upbeat if bar == 0 else 0), 3), hand=int(n["staff"] > 1),
                    name=f"{n['step']}{n['alter']}")
        same = notes.get((round(on, 3), note["pitch"]))
        if not same or same["dur"] < note["dur"]:
            notes[round(on, 3), note["pitch"]] = note
    notes = sorted(notes.values(), key=lambda n: (n["on"], n["pitch"]))
    # The metre most bars are in, and how often it changes.
    of_bars = [next((f"{b}/{u}" for at, b, u in reversed(times) if at <= start + 1e-4), f"{beats}/{unit}") for start in starts]
    return dict(notes=notes, bars=bars, metre=Counter(of_bars).most_common(1)[0][0], key=keys[0] if keys else 0,
                changes=sum(x != y for x, y in zip(of_bars, of_bars[1:])))


def right_score(piece, work):
    return work / f"invented/{piece}.musicxml" if piece in MADE_UP else Path(f"pieces/scores/{piece}.mxl")


def engrave(hands, metre, sharps, out):
    """MusicXML of two hands, each {start: (pitches, end)} in quarter notes from the first bar."""
    import music21 as m21

    bar = m21.meter.TimeSignature(metre).barDuration.quarterLength
    length = int(np.ceil(max(float(end) for hand in hands for _, end in hand.values()) / bar - 1e-6)) * bar
    staves = []
    for clef, hand in zip((m21.clef.TrebleClef(), m21.clef.BassClef()), hands):
        staff = m21.stream.PartStaff()
        for first in (clef, m21.key.KeySignature(sharps), m21.meter.TimeSignature(metre)):
            staff.insert(0, first)
        for on, (pitches, end) in sorted(hand.items()):
            chord = m21.note.Note(pitches[0]) if len(pitches) == 1 else m21.chord.Chord(pitches)
            chord.quarterLength = end - on
            staff.insert(on, chord)
        staff.makeRests(refStreamOrTimeRange=(0, length), fillGaps=True, inPlace=True)
        staves.append(staff.makeNotation())
    whole = m21.stream.Score(staves)
    whole.insert(0, m21.layout.StaffGroup(staves, symbol="brace"))
    whole.write("musicxml", str(out))


def invent(seed, metre, sharps, minor, left, out):
    """A beginner's piece of 16 bars: a tune by steps over the plainest chords, in phrases that come back."""
    import music21 as m21

    rng = np.random.default_rng(100 + seed)
    scale = m21.key.KeySignature(sharps).asKey("minor" if minor else "major")
    note = lambda step, octave: m21.pitch.Pitch(scale.pitchFromDegree(step % 7 + 1).name + str(octave + step // 7))
    tonic = scale.tonic.pitchClass
    low, high = (3 if tonic < 6 else 2), (5 if tonic < 6 else 4)
    F = Fraction
    bar, tunes = {
        "4/4": (4, [[1, 1, 1, 1], [1, 1, 2], [F(3, 2), F(1, 2), 1, 1], [F(1, 2)] * 4 + [1, 1], [2, 1, F(1, 2), F(1, 2)]]),
        "3/4": (3, [[1, 1, 1], [2, 1], [F(1, 2), F(1, 2), 1, 1], [F(3, 2), F(1, 2), 1]]),
        "2/4": (2, [[1, 1], [F(1, 2)] * 4, [F(1, 4), F(1, 4), F(1, 2), 1], [F(3, 4), F(1, 4), 1]]),
        "6/8": (3, [[F(3, 2), F(3, 2)], [1, F(1, 2)] * 2, [F(1, 2)] * 3 + [F(3, 2)], [1, F(1, 2), F(3, 2)]]),
    }[metre]
    lefts = {
        "held": [(0, bar, (0, 2, 4))],
        "waltz": [(0, 1, (0,)), (1, 1, (2, 4)), (2, 1, (2, 4))],
        "alberti": [(F(i, 2), F(1, 2), (s,)) for i, s in enumerate((0, 4, 2, 4) * 2)],
        "rocking": [(F(i, 2), F(1, 2), (s,)) for i, s in enumerate((0, 2, 4) * 2)],
        "broken": [(i, 1, (s,)) for i, s in enumerate((0, 2, 4, 2))],
    }[left]
    chords = [0, 3, 4, 0, 5, 3, 4, 4, 0, 3, 4, 0, 3, 4, 0, 0]
    rhythms = [tunes[i] for i in rng.integers(len(tunes), size=3)]
    right_hand, left_hand, at = {}, {}, int(rng.integers(0, 5))
    for b, root in enumerate(chords):
        if b == 15:
            right_hand[F(b * bar)] = ([note(0, high)], F((b + 1) * bar))
            left_hand[F(b * bar)] = ([note(s, low) for s in (0, 2, 4)], F((b + 1) * bar))
            break
        for start, long, steps in lefts:
            left_hand[F(b * bar) + start] = ([note(root % 7 - (7 if root > 3 else 0) + s, low) for s in steps], F(b * bar) + start + long)
        on = F(b * bar)
        for i, long in enumerate(rhythms[[0, 1, 0, 2][b % 4]]):
            at += int(rng.choice([-2, -1, -1, 1, 1, 2]))
            at = min(max(at, -1), 8)
            if i == 0:  # a note of the chord on the first beat
                at = min((s for s in range(-1, 9) if (s - root) % 7 in (0, 2, 4)), key=lambda s: abs(s - at))
            right_hand[on] = ([note(at, high)], on + long)
            on += long
    engrave((right_hand, left_hand), metre, sharps, out)


def write_midi(notes, path):
    import pretty_midi

    midi = pretty_midi.PrettyMIDI()
    piano = pretty_midi.Instrument(0)
    piano.notes = [pretty_midi.Note(int(v), int(p), float(a), float(max(b, a + 0.03))) for a, b, p, v in notes]
    midi.instruments.append(piano)
    midi.write(str(path))


def read_midi(path):
    import pretty_midi

    notes = [n for i in pretty_midi.PrettyMIDI(str(path)).instruments for n in i.notes]
    return sorted((n.start, n.end, n.pitch, n.velocity) for n in notes)


def play(score, bpm, seed):
    """The notes in seconds, unevenly as a person plays: the speed drifts, no two notes are together."""
    rng = np.random.default_rng(seed)
    end = max(n["on"] + n["dur"] for n in score["notes"])
    first = min(n["on"] for n in score["notes"])
    grid = np.arange(np.floor(first), end + 2)
    drift = np.convolve(rng.normal(0, 0.06, len(grid) + 8), np.ones(5) / 5 * 2, "same")[: len(grid)]
    seconds = np.concatenate([[0], np.cumsum(60 / bpm * (1 + drift[:-1]))]) + 0.5
    at = lambda q: float(np.interp(q, grid, seconds))
    out = []
    for n in score["notes"]:
        late = rng.normal(0, 0.012)
        loud = np.clip(rng.normal([76, 62][n["hand"]], 7), 30, 110)
        out.append((max(0, at(n["on"]) + late), at(n["on"] + n["dur"] * 0.93) + late, n["pitch"], int(loud)))
    return sorted(out)


def prepare(work):
    (work / "audio").mkdir(parents=True, exist_ok=True)
    (work / "truth").mkdir(exist_ok=True)
    ffmpeg = ["ffmpeg", "-loglevel", "error", "-y", "-i"]
    for piece, address in REAL.items():
        urllib.request.urlretrieve(ARCHIVE + urllib.parse.quote(address), work / "raw.flac")
        subprocess.run([*ffmpeg, work / "raw.flac", "-ac", "1", "-ar", "44100", work / f"audio/{piece}.wav"], check=True)
    (work / "invented").mkdir(exist_ok=True)
    for seed, (piece, (metre, sharps, minor, left, _)) in enumerate(MADE_UP.items()):
        invent(seed, metre, sharps, minor, left, right_score(piece, work))
    for seed, (piece, bpm) in enumerate({**PLAYED, **{piece: made[-1] for piece, made in MADE_UP.items()}}.items()):
        write_midi(play(read_score(right_score(piece, work)), bpm, seed), work / f"truth/{piece}.mid")
        for name, font in PIANOS.items():
            font = font if font.startswith("/") else next(work.glob(font))
            subprocess.run(["fluidsynth", "-niq", "-g", "0.7", "-R", "0", "-C", "0", "-r", "44100", "-F", work / "raw.wav",
                            font, work / f"truth/{piece}.mid"], check=True, stderr=subprocess.DEVNULL)
            subprocess.run([*ffmpeg, work / "raw.wav", "-ac", "1", work / f"audio/{piece}{name}.wav"], check=True)
    room = "[0:a]highpass=f=200,lowpass=f=3800,aecho=0.8:0.7:35|80:0.35|0.2[a];[a][1:a]amix=inputs=2:duration=first:normalize=0"
    for piece in POOR:
        hiss = ["-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.02:sample_rate=44100"]
        subprocess.run([*ffmpeg, work / f"audio/{piece}.wav", *hiss, "-filter_complex", room, "-b:a", "48k", work / "raw.mp3"], check=True)
        subprocess.run([*ffmpeg, work / "raw.mp3", "-ac", "1", "-ar", "44100", work / f"audio/{piece}.poor.wav"], check=True)


def transcribe(model, work):
    import soundfile

    began = time.time()
    if model == "basicpitch":
        import basic_pitch
        from basic_pitch.inference import Model, predict

        net = Model(str(next(Path(basic_pitch.__file__).parent.glob("saved_models/**/nmp.onnx"))))
        run = lambda wav: [(a, b, p, 127 * v) for a, b, p, v, _ in predict(str(wav), net)[2]]
    elif model == "bytedance":
        import librosa
        from piano_transcription_inference import PianoTranscription

        net = PianoTranscription(device="cpu")

        def run(wav):
            found = net.transcribe(librosa.load(wav, sr=16000)[0], None)["est_note_events"]
            return [(n["onset_time"], n["offset_time"], n["midi_note"], n["velocity"]) for n in found]
    elif model == "rubato":
        from rubato import Rubato
        from rubato.convert import convert_file

        net = Rubato.load(str(work / "rubato.ckpt"), device="cpu")
        (work / "scores").mkdir(exist_ok=True)

        def run(wav):
            for mode, out in (("score", work / f"scores/{wav.stem}.audio.rubato.musicxml"), ("midi", work / "rubato/raw.mid")):
                started = time.time()
                text = work / f"rubato/{wav.stem}.{mode}.txt"
                text.write_text(net.transcribe_file(str(wav), mode=mode) + "\n")
                print(wav.stem, mode, round(time.time() - started, 1), "s", flush=True)
                said.setdefault("by mode", {}).setdefault(mode, []).append(time.time() - started)
                try:
                    convert_file(str(text), str(out), mode)
                except Exception as error:
                    print("not converted", out, repr(error)[:300])
            return read_midi(out)
    else:
        import moduleconf
        import torch
        import transkun
        from transkun.transcribe import readAudio

        torch.set_grad_enabled(False)
        at = Path(transkun.__file__).parent / "pretrained"
        conf = moduleconf.parseFromFile(str(at / "2.0.conf"))
        net = conf["Model"].module.TransKun(conf=conf["Model"].config)
        kept = torch.load(at / "2.0.pt", map_location="cpu")
        net.load_state_dict(kept.get("best_state_dict", kept.get("state_dict")), strict=False)
        net.eval()

        def run(wav):
            found = net.transcribe(torch.from_numpy(readAudio(str(wav))[1]))
            return [(n.start, n.end, n.pitch, n.velocity) for n in found if n.pitch > 0]
    said = {"load": time.time() - began}
    (work / model).mkdir(exist_ok=True)
    for wav in sorted((work / "audio").glob("*.wav")):
        began = time.time()
        notes = run(wav)
        said[wav.stem] = [time.time() - began, soundfile.info(wav).duration]
        write_midi(notes, work / model / f"{wav.stem}.mid")
        print(wav.stem, len(notes), "notes", said[wav.stem], flush=True)
    said["memory"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    (work / model / "time.json").write_text(json.dumps(said))


def split_hands(groups):
    """For each group of notes struck together, how many of its lowest are the left hand's: the
    cheapest way through, a hand spanning an octave or so and moving little."""
    best, back = {(55.0, 72.0): (0.0, None)}, []
    for pitches in groups:
        step = {}
        for (left, right), (cost, _) in best.items():
            for cut in range(len(pitches) + 1):
                c, l, r = cost, left, right
                for hand, held in ((0, pitches[:cut]), (1, pitches[cut:])):
                    if held:
                        middle, was = (held[0] + held[-1]) / 2, (left, right)[hand]
                        c += abs(middle - was) ** 1.2 / 6 + 4 * max(0, held[-1] - held[0] - 12)
                        l, r = (middle * 0.6 + was * 0.4, r) if hand == 0 else (l, middle * 0.6 + was * 0.4)
                c += 6 if l > r else 0
                key = (round(l), round(r))
                if key not in step or c < step[key][0]:
                    step[key] = (c, ((left, right), cut))
        best = dict(sorted(step.items(), key=lambda s: s[1][0])[:60])
        back.append(best)
    state, cuts = min(best, key=lambda s: best[s][0]), []
    for step in reversed(back):
        state, cut = step[state][1]
        cuts.append(cut)
    return cuts[::-1]


def to_score(notes, beats, downbeats, out, hands=None):
    """MusicXML from notes in seconds and the beats heard."""
    import music21 as m21
    import partitura as pt

    gap = np.median(np.diff(beats))
    before = np.arange(beats[0] - gap, notes[0][0] - gap, -gap)[::-1]
    after = np.arange(beats[-1] + gap, notes[-1][1] + 2 * gap, gap)
    beats = np.concatenate([before, beats, after])
    ones = [int(np.argmin(abs(beats - d))) for d in downbeats]
    metre = Counter(np.diff(ones)).most_common(1)[0][0] if len(ones) > 1 else 4
    metre = int(metre) if metre in (2, 3, 4, 6) else 4
    first = Counter(o % metre for o in ones).most_common(1)[0][0] if ones else 0
    at = lambda t: float(np.interp(t, beats, np.arange(len(beats)))) - first + metre
    # Notes struck together.
    groups = []
    for n in notes:
        if groups and n[0] - groups[-1][0][0] < 0.045:
            groups[-1].append(n)
        else:
            groups.append([n])
    # The finest division each beat needs, a simple one preferred.
    where = [at(np.mean([n[0] for n in g])) for g in groups]
    by_beat = defaultdict(list)
    for w in where:
        by_beat[int(np.floor(w + 0.12))].append(w)
    cost = lambda ws, d: sum((w * d - round(w * d)) ** 2 / d**2 for w in ws) / 0.07**2 + {1: 0, 2: 1, 3: 3, 4: 3, 6: 8, 8: 9}[d]
    grid = {b: min((1, 2, 3, 4, 6, 8), key=lambda d: cost(ws, d)) for b, ws in by_beat.items()}
    snap = lambda w, d: Fraction(round(w * d), d)
    onsets = [snap(w, grid[int(np.floor(w + 0.12))]) for w in where]
    if hands is None:
        ordered = [sorted(g, key=lambda n: n[2]) for g in groups]
        hands = {n: int(i < cut) for g, cut in zip(ordered, split_hands([[n[2] for n in g] for g in ordered])) for i, n in enumerate(g)}
    held = [defaultdict(dict), defaultdict(dict)]
    for on, group in zip(onsets, groups):
        for n in group:
            held[hands[n]][on][n[2]] = max(at(n[1]), held[hands[n]][on].get(n[2], 0))
    flat = [(float(on), p) for hand in held for on, chord in hand.items() for p in chord]
    table = np.array([(on, 1.0, p, 64) for on, p in sorted(flat)],
                     dtype=[("onset_beat", "f4"), ("duration_beat", "f4"), ("pitch", "i4"), ("velocity", "i4")])
    found = pt.musicanalysis.estimate_key(table)
    key = m21.key.Key(re.sub("b$", "-", found.rstrip("m")), "minor" if found.endswith("m") else "major")
    spelt = pt.musicanalysis.estimate_spelling(table)
    names = {(on, p): (s["step"], int(s["alter"]), int(s["octave"])) for (on, p), s in zip(sorted(flat), spelt)}
    length = int(np.ceil(max(float(max(hand)) if hand else 0 for hand in held) / metre + 1e-6)) * metre
    written = ({}, {})
    for hand, lines in zip(held, written):
        order = sorted(hand)
        for on, after in zip(order, [*order[1:], Fraction(length)]):
            ends = max(snap(max(hand[on].values()), 4), on + Fraction(1, 4))
            end = after if ends >= on + (after - on) / 2 or after - on <= Fraction(1, 2) else ends
            pitches = []
            for p in sorted(hand[on]):
                step, alter, octave = names[float(on), p]
                pitches.append(m21.pitch.Pitch(step=step, octave=octave, accidental=alter))
            lines[on] = (pitches, end)
    engrave(written, f"{metre}/4", key.sharps, out)


def score(work):
    from beat_this.inference import File2Beats

    listen, heard = File2Beats(checkpoint_path="final0", device="cpu"), {}
    try:
        from pm2s import RNNHandPartProcessor

        hand_model = RNNHandPartProcessor()
    except ImportError:
        hand_model = None
    began = time.time()
    for wav in sorted((work / "audio").glob("*.wav")):
        heard[wav.stem] = [list(map(float, x)) for x in listen(str(wav))]
    print("beats heard in", round(time.time() - began), "s")
    (work / "beats.json").write_text(json.dumps(heard))
    for source in ["truth", *MODELS[:3]]:
        for midi in sorted((work / source).glob("*.mid")):
            notes = [tuple(map(float, n[:2])) + (int(n[2]), int(n[3])) for n in read_midi(midi)]
            by_model = None
            if hand_model:
                rows = np.array([(p, a, b - a, v) for a, b, p, v in notes])
                by_model = dict(zip(notes, map(int, hand_model.process_note_seq(rows))))
            for name, hands in (("rules", None), ("pm2s", by_model)):
                out = work / "scores" / f"{midi.stem}.{source}.{name}.musicxml"
                out.parent.mkdir(exist_ok=True)
                if name == "rules" or hands:
                    try:
                        to_score(notes, *map(np.array, heard[midi.stem]), out, hands)
                    except Exception as error:
                        print("failed", out.name, repr(error)[:300])


def together(times, pitches, within):
    groups = []
    for t, p in zip(times, pitches):
        if groups and t - groups[-1][0] <= within:
            groups[-1][1].add(p)
        else:
            groups.append((t, {p}))
    return groups


def align(a, b, within_a, within_b, window):
    """Which note of `a` is which of `b`, both (time, pitch) in order: the chords matched first, by
    the cheapest way through both, then the notes, at most `window` from where those chords say."""
    ga, gb = together(*zip(*a), within_a), together(*zip(*b), within_b)
    cost = np.zeros((len(ga) + 1, len(gb) + 1))
    cost[:, 0], cost[0, :] = np.arange(len(ga) + 1) * 0.55, np.arange(len(gb) + 1) * 0.55
    alike = np.array([[2 * len(x & y) / (len(x) + len(y)) for _, y in gb] for _, x in ga])
    for i in range(1, len(ga) + 1):
        for j in range(1, len(gb) + 1):
            cost[i, j] = min(cost[i - 1, j - 1] + 1 - alike[i - 1, j - 1], cost[i - 1, j] + 0.55, cost[i, j - 1] + 0.55)
    i, j, pins = len(ga), len(gb), []
    while i and j:
        if cost[i, j] == cost[i - 1, j - 1] + 1 - alike[i - 1, j - 1]:
            i, j = i - 1, j - 1
            if alike[i, j] >= 0.5:
                pins.append((ga[i][0], gb[j][0]))
        elif cost[i, j] == cost[i - 1, j] + 0.55:
            i -= 1
        else:
            j -= 1
    pins = pins[::-1]
    if len(pins) < 2:
        return {}
    xs, ys = map(np.array, zip(*pins))
    slope = (ys[-1] - ys[0]) / (xs[-1] - xs[0])

    def there(t):
        if t < xs[0] or t > xs[-1]:
            end = 0 if t < xs[0] else -1
            return ys[end] + (t - xs[end]) * slope
        return np.interp(t, xs, ys)

    free = defaultdict(list)
    for j, (t, p) in enumerate(b):
        free[p].append((t, j))
    close = sorted((abs(there(t) - u), i, j) for i, (t, p) in enumerate(a) for u, j in free[p] if abs(there(t) - u) <= window)
    pairs, taken = {}, set()
    for _, i, j in close:
        if i not in pairs and j not in taken:
            pairs[i] = j
            taken.add(j)
    return pairs


def compare(right, made):
    """How a score made compares with the right one, in shares of the right one's notes or bars."""
    r, m = right["notes"], made["notes"]
    pairs = align([(n["on"], n["pitch"]) for n in r], [(n["on"], n["pitch"]) for n in m], 0.01, 0.01, 0.5)
    chords = sorted({n["on"] for n in r})
    place = {}
    for i, j in pairs.items():
        place.setdefault(r[i]["on"], m[j]["on"])
    steps = [(b - a, place[b] - place[a]) for a, b in zip(chords, chords[1:]) if a in place and b in place]
    scale = max((1, 2, 0.5, 1.5, 2 / 3, 3, 1 / 3), key=lambda s: sum(abs(x - y * s) < 0.02 for x, y in steps))
    ok = lambda what: sum(map(what, pairs.items())) / len(r)
    good_place = lambda ij: abs(r[ij[0]]["pos"] - m[ij[1]]["pos"]) < 0.02
    good_hand = lambda ij: r[ij[0]]["hand"] == m[ij[1]]["hand"]
    good_length = lambda ij: abs(r[ij[0]]["dur"] - m[ij[1]]["dur"]) < 0.02
    of_bar, extra = defaultdict(list), Counter(m[j]["bar"] for j in set(range(len(m))) - set(pairs.values()))
    for i, n in enumerate(r):
        of_bar[n["bar"]].append(i)
    clean, exact, loose = 0, 0, 0
    spare = [m[j]["on"] for j in set(range(len(m))) - set(pairs.values())]
    for notes in of_bar.values():
        # Right but for the bar lines and one factor on every value: what one choice for the piece would mend.
        inside = [c for c in chords if r[notes[0]]["on"] <= c <= r[notes[-1]]["on"]]
        inside += [c for c in chords if c > inside[-1]][:1]
        if all(i in pairs and good_hand((i, pairs[i])) for i in notes) and all(c in place for c in inside):
            loose += all(abs(b - a - (place[b] - place[a]) * scale) < 0.02 for a, b in zip(inside, inside[1:])) and not any(
                place[inside[0]] <= on < max(place[inside[-1]], place[inside[0]] + 0.01) for on in spare)
        there = {m[pairs[i]]["bar"] for i in notes if i in pairs}
        fine = all(i in pairs and good_place((i, pairs[i])) and good_hand((i, pairs[i])) for i in notes)
        fine = fine and len(there) == 1 and not extra[min(there)]
        clean += fine
        exact += fine and all(good_length((i, pairs[i])) for i in notes)
    return dict(metre=made["metre"], changes=made["changes"], bars=len(made["bars"]), key=made["key"], missed=len(r) - len(pairs), added=len(m) - len(pairs),
                scale=scale, rhythm=sum(abs(x - y * scale) < 0.02 for x, y in steps) / max(1, len(chords) - 1),
                place=ok(good_place), length=ok(lambda ij: abs(r[ij[0]]["dur"] - m[ij[1]]["dur"] * scale) < 0.02),
                hand=ok(good_hand), name=ok(lambda ij: r[ij[0]]["name"] == m[ij[1]]["name"]),
                clean=clean / len(of_bar), exact=exact / len(of_bar), loose=loose / len(of_bar))


def measure(work):
    rights = {piece: read_score(right_score(piece, work)) for piece in [*REAL, *PLAYED, *MADE_UP]}
    print("\n## Speed\n\n| Model | Loading, s | Memory, MB | Seconds of work for one of music |\n|---|---:|---:|---|")
    for model in MODELS:
        said = json.loads((work / model / "time.json").read_text())
        if "by mode" in said:
            print(model, {mode: round(sum(s) / sum(v[1] for v in said.values() if isinstance(v, list)), 2) for mode, s in said["by mode"].items()})
        rates = [v[0] / v[1] for v in said.values() if isinstance(v, list)]
        print(f"| {model} | {said['load']:.1f} | {said['memory']:.0f} | {min(rates):.2f} to {max(rates):.2f}, mean {np.mean(rates):.2f} |")
    print("\n## Notes\n\n| Recording | Model | Notes in the score | Found | Missed | Added | F1 | Added, not an octave or a fifth over a true one | F1 against the notes played |\n|---|---|---:|---:|---:|---:|---:|---:|---:|")
    for wav in sorted((work / "audio").glob("*.wav")):
        piece = wav.stem.split(".")[0]
        right = [(n["on"], n["pitch"]) for n in rights[piece]["notes"]]
        for model in MODELS:
            found = [(n[0], n[2]) for n in read_midi(work / model / f"{wav.stem}.mid")]
            pairs = align(right, found, 0.01, 0.05, 0.25)
            hit, spare = len(pairs), [found[j] for j in set(range(len(found))) - set(pairs.values())]
            real = lambda n: not any(abs(n[0] - t) < 0.1 and n[1] - p in (12, 19, 24, 28, 31) for t, p in found)
            line = f"{2 * hit / (len(right) + len(found)):.3f} | {sum(map(real, spare))} | "
            if piece not in REAL:
                played = [(n[0], n[2]) for n in read_midi(work / "truth" / f"{piece}.mid")]
                near = sorted((abs(t - u), i, j) for i, (t, p) in enumerate(played) for j, (u, q) in enumerate(found) if p == q and abs(t - u) <= 0.05)
                left, there = set(), set()
                for _, i, j in near:
                    if i not in left and j not in there:
                        left.add(i), there.add(j)
                line += f"{2 * len(left) / (len(played) + len(found)):.3f}"
            print(f"| {wav.stem} | {model} | {len(right)} | {hit} | {len(right) - hit} | {len(spare)} | {line} |")
    print("\n## Scores\n\n| Recording | Notes from | Written by | Metre | Bars | Sharps | Missed | Added | Values times | Rhythm | Place in the bar | Length | Hand | Name | Bars right | Lengths too | But for the bar lines |")
    print("|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    means = defaultdict(list)
    for path in sorted((work / "scores").glob("*.musicxml")):
        *stem, source, way, _ = path.name.split(".")
        right = rights[stem[0]]
        try:
            c = compare(right, read_score(path))
        except Exception as error:
            print(f"| {'.'.join(stem)} | {source} | {way} | failed: {repr(error)[:80]} |")
            continue
        kind = "poor" if "poor" in stem else "real" if stem[0] in REAL else "invented" if stem[0] in MADE_UP else "known"
        kind += " " + ("grand" if "grand" in stem else "upright") if kind in ("invented", "known") and source != "truth" else ""
        c["wrong"] = (c["missed"] + c["added"]) / len(right["notes"])
        c["metre right"], c["key right"], c["bars alike"] = c["metre"] == right["metre"], c["key"] == right["key"], abs(c["bars"] - len(right["bars"])) <= 1
        means[kind, source, way].append(c)
        shares = " | ".join(f"{100 * c[k]:.0f} %" for k in ("rhythm", "place", "length", "hand", "name", "clean", "exact", "loose"))
        print(f"| {'.'.join(stem)} | {source} | {way} | {c['metre']} ({right['metre']}), {c['changes']} changes | {c['bars']} ({len(right['bars'])}) | {c['key']} ({right['key']}) | {c['missed']} | {c['added']} | {c['scale']:.2g} | {shares} |")


    names = ("wrong", "rhythm", "place", "length", "hand", "name", "clean", "exact", "loose")
    print("\n## Means\n\n| Recordings | Notes from | Written by | Files | Metre right | Sharps right | Bars alike | Missed or added | Rhythm | Place in the bar | Length | Hand | Name | Bars right | Lengths too | But for the bar lines |")
    print("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for (kind, source, way), all_of in sorted(means.items()):
        counts = " | ".join(str(sum(c[k] for c in all_of)) for k in ("metre right", "key right", "bars alike"))
        print(f"| {kind} | {source} | {way} | {len(all_of)} | {counts} | " + " | ".join(f"{100 * np.mean([c[k] for c in all_of]):.0f} %" for k in names) + " |")


def level(path, bpm=None):
    """The mark of docs/pdmx.md, section 3, and its six criteria."""
    import partitura as pt

    s = read_score(path)
    notes = s["notes"]
    if not bpm:
        text = Path(path).read_text(errors="replace") if Path(path).suffix != ".mxl" else ""
        if not text:
            with zipfile.ZipFile(path) as z:
                text = z.read(next(n for n in z.namelist() if n.endswith("xml") and "META-INF" not in n)).decode()
        said = re.search(r'<sound[^>]*tempo="([\d.]+)"', text)
        bpm = float(said[1]) if said else 120
    ons = np.array([n["on"] for n in notes])
    rates = [np.sum((ons >= t) & (ons < t + 2)) / (2 * 60 / bpm) for t in np.arange(ons.min(), ons.max() + 0.01, 1)]
    spans, leaps, chords, attacks = [], [], 0, 0
    for hand in (0, 1):
        struck = defaultdict(list)
        for n in notes:
            if n["hand"] == hand:
                struck[n["on"]].append(n["pitch"])
        line = [struck[t] for t in sorted(struck)]
        spans += [max(c) - min(c) for c in line]
        chords, attacks = chords + sum(len(c) > 1 for c in line), attacks + len(line)
        leaps += [max(abs(max(y) - max(x)), abs(min(y) - min(x))) if len(x) > 1 and len(y) > 1 else min(abs(p - q) for p in x for q in y)
                  for x, y in zip(line, line[1:])]
    values = [np.percentile(rates, 95), np.percentile(spans, 98), 100 * chords / attacks, np.percentile(leaps, 95), abs(s["key"]), len(notes)]
    marks = [1 + sum(v > t for t in ts) for v, ts in zip(values, [(4, 6.5, 10, 15), (7, 9, 12, 14), (8, 20, 40, 60), (7, 10, 14, 19), (1, 2, 3, 4), (200, 450, 900, 1800)])]
    mark = np.mean(sorted(marks)[2:])
    return 1 + sum(mark > t for t in (2, 2.5, 3.25, 4)), mark, values


def levels(work):
    listed = {p["id"]: p["level"] for p in json.loads(Path("pieces/pieces-1.json").read_text())["pieces"]}
    print("\n## Levels\n\n| Piece | Published | Computed | Mark | Notes a second | Span | Chords % | Leap | Sharps | Notes |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    off = Counter()
    for piece, published in listed.items():
        got, mark, values = level(f"pieces/scores/{piece}.mxl")
        off[got - published] += 1
        print(f"| {piece} | {published} | {got} | {mark:.2f} | " + " | ".join(f"{v:.1f}" for v in values) + " |")
    print("\nComputed less published:", dict(sorted(off.items())))
    print("\n| Score made | Published | Of the right score | Of the one made | Mark, right | Mark, made |\n|---|---:|---:|---:|---:|---:|")
    for path in sorted((work / "scores").glob("*.musicxml")):
        piece = path.name.split(".")[0]
        # The speed it was played at, so that only the notes and their writing differ.
        bpm = PLAYED.get(piece) or MADE_UP.get(piece, [None])[-1]
        right = level(right_score(piece, work), bpm)
        try:
            got = level(path, bpm)
            print(f"| {path.name} | {listed.get(piece, 'none')} | {right[0]} | {got[0]} | {right[1]:.2f} | {got[1]:.2f} |")
        except Exception as error:
            print(f"| {path.name} | failed: {repr(error)[:80]} |")


if __name__ == "__main__":
    command, *rest = sys.argv[1:]
    dict(prepare=prepare, transcribe=transcribe, score=score, measure=measure, levels=levels)[command](*rest[:-1], Path(rest[-1]))
