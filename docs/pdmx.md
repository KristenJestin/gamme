# PDMX: its licence, and a selection of piano pieces

Research for the pieces by level of v0.4 ([`design.md`](design.md) §7, issue #25; issue #26 will use
it). Read on 22 December 2026. **This is a reading of public sources, not legal advice.**

In short:

- **CC0 and CC BY do not contradict each other: they cover different things.** CC BY 4.0 is on the
  dataset, CC0 or the Public Domain Mark on each score. Neither frees a composition still under
  copyright.
- **Gamme may ship a chosen set of these files**, if each is CC0, its own text claims nothing else,
  and its composer has been dead for 100 years. A credit to PDMX is enough.
- **254,077 scores leave 493 candidates**, from which 60 are proposed over 5 levels, about 1 MB in all.
- **PDMX's complexity score is too coarse to give the levels**: three useful values, and two uploads
  of one piece can differ. The levels come from measures of the score instead.

## 1. The licence

### Sources

| Source | Version read | What it says |
|---|---|---|
| [Paper, arXiv 2409.10831](https://arxiv.org/html/2409.10831v2) | v2, 17 March 2025 | "PDMX is released under a CC-BY license"; and "a large-scale set comprised entirely of CC-0 / Public Domain MusicXML files" |
| [Zenodo 13763756](https://zenodo.org/records/13763756) | the first version, 15 September 2024 (through its API) | Licence field: `cc-by-4.0` |
| [Zenodo 15571083](https://zenodo.org/records/15571083) | the newest version, 1 June 2025 (through its API) | Licence field: `cc-by-4.0`. "31,221 (12.29% of) songs" carry a copyright text inside the file; "We recommend using the `no_license_conflict` subset" |
| [Repository pnlong/PDMX](https://github.com/pnlong/PDMX) | commit `7abbd6d`, 4 August 2026 | `LICENSE` is MIT, for the code. A score is kept only if MuseScore gives its licence as the Public Domain Mark or CC0 (`wrangling/full.py`) |
| [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/legalcode.en) | legal code | Waives the rights of the person who applies it; "disclaims responsibility for clearing rights of other persons" (4.c) |
| [Public Domain Mark 1.0](https://creativecommons.org/publicdomain/mark/1.0/) | deed | "This work has been identified as being free of known restrictions"; whoever says so "makes no warranties" |
| [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/legalcode.en) | legal code | Licenses only what "the Licensor has authority to license" (1.g); asks for attribution when the material is shared (3.a) |

**The version used here is 15571083, not the 13763756 the issue names.** The first version is one
archive of 1.59 GB, and its description mentions neither MusicXML files to download nor the
conflict of licences. The newest one, the ninth, splits the archive, adds the MusicXML, PDF and
MIDI files, and adds the `license_conflict` column. The first version's archive was not opened.

### Three things, three rights

1. **The dataset** (the choice of scores, the table, the authors' own files) is CC BY 4.0. Its
   authors can license only what is theirs. They did not write the scores.
2. **Each transcription** belongs, if it is protected at all, to the person who typed it. The CSV
   gives 210,364 scores under the Public Domain Mark and 43,713 under CC0. They are not
   equivalent: **CC0 is a waiver by the uploader; the Mark is only a statement** that the work was
   already free, and gives nothing up. An arrangement is protected as an original work ([Berne
   Convention](https://www.wipo.int/wipolex/en/text/283698), article 2(3)), so the Mark on an
   uploader's own arrangement leaves a doubt that CC0 removes.
3. **The composition** has its own copyright, which no uploader can waive for its author. PDMX is
   full of the trap: among its CC0 or "public domain" scores are songs by The Beatles, Coldplay
   and Adele, *Take Five*, and themes from recent films and games.

The arranger comes under 3 as well: an old work arranged by a recent musician is not free. The
metadata sometimes hides it; section 2 counts what the files revealed.

### Conclusion

**May Gamme bundle these files, or download them? Yes to both, for the files selected here.** The
same holds for an app under the GPL or under a proprietary licence: CC0 sets no condition on
either, and the scores are data beside the program, not part of its code.

**With which attribution?** CC0 asks for none. CC BY 4.0 asks for one when its material is shared.
Sixty files out of 254,077 are probably not a "substantial portion" of the database (its section
4), but the credit is cheap and fair, so give it anyway, in the README and in the app:

> Scores selected from PDMX (Long, Novack, Berg-Kirkpatrick, McAuley),
> https://doi.org/10.5281/zenodo.15571083, dataset under CC BY 4.0. The scores themselves were
> transcribed by MuseScore contributors and released under CC0 1.0. Files modified by Gamme.

The last sentence stays only if the files are changed (section 4, decision 7). The dataset's authors
also ask for their paper to be cited.

### What stays uncertain

- **An uploader may have been wrong**, or have copied a protected edition. Nobody guarantees the
  CC0. In the EU a critical edition of a free work can be protected for up to 30 years
  ([Directive 2006/116/EC](https://www.legislation.gov.uk/eudr/2006/116/article/5), article 5). Few
  files name the edition they were typed from.
- **MuseScore's terms of use were not verified**: the site refuses automated reads. They bind its
  users; whether they touch someone who takes the files from Zenodo is open.
- PDMX took each licence from the site at the time it was collected. Whether an uploader has changed
  it since was not verified. CC0 is irrevocable by its own terms.
- Whether a plain transcription of a free work is protected at all depends on the country.

The remedy is practical: a small list, each file read, and a file removed at the first serious claim.

## 2. The selection

### The method

It uses two files of version 15571083: `PDMX.csv` (225 MB, MD5 `30392ccf38bb63ce70e7afae70f9c88c`)
and `metadata.tar.gz` (159 MB), joined on the CSV's `metadata` column. The candidates' own files
were then read from `mxl.tar.gz` (1.89 GB, MD5 checked against the record's,
`49ffd75ecf5489c0be6d41182eb11ff7`).

| # | Filter | Left |
|---|---|---:|
| | All of PDMX | 254,077 |
| 1 | One part (`score.parts` = 1), `tracks` = `0` (one track, General MIDI piano) | 178,056 |
| 2 | The one instrument is "Piano" (`score.instruments`) | 177,580 |
| 3 | `license_url` is CC0 | 11,460 |
| 4 | `subset:all_valid`, downloadable, no paywall, not blocked in a country, fewer than 5 lyric tokens | 9,575 |
| 5 | `complexity` is 1, 2 or 3 (0 is "not given") | 8,530 |
| 6 | `rating` of 4.5 or more, from 3 people or more | 2,837 |
| 7 | 8 to 200 measures, 15 seconds to 8 minutes | 2,536 |
| 8 | A composer from a fixed list, dead in or before 1925, named in the composer, artist or title fields | 663 |
| 9 | No arrangement, reduction or easy version named in the title, subtitle or composer | 587 |
| | *From here on, the MusicXML file itself is read (one of the 587 was not)* | 586 |
| 10 | The rights text inside the file is empty or says public domain or CC0 | 551 |
| 11 | One part on two staves, both with notes | 532 |
| 12 | No arranger printed in the file | 508 |
| 13 | The composer's name is in the file too | **493** |

What the filters taught:

- **Filter 1 is not "piano" yet.** Many one-line folk tunes are declared as piano and pass it. The metadata cannot tell one staff from two; the file can.
- **PDMX's `license_conflict` flag marks any text, not a conflict.** Following the authors' advice
  and dropping every flagged score would lose 178 of the 587, Joplin and Clementi above all. Of the
  177 read, 144 say "Public Domain" or the like, which agrees with CC0. Reading the text is better.
- **35 of the 586 files were left out for their rights text** (33 flagged, 2 not). Some contradict
  CC0 outright (a "©" and a recent year, "Henle Verlag, München", "Edition Peters"); the others are
  unclear (a bare year, a site's name) and were dropped as well.
- **24 files name an arranger or carry arrangement wording that the metadata does not**: Busoni,
  Godowsky, Balakirev, Moszkowski, and names whose dates are unknown. A few are false alarms, such as an original
  title with the word "faciles".
- **PDMX's own deduplication is not usable here**: one cluster of `best_path` holds 51,550 scores.
  The rule used instead is one file per work, the one with the most ratings that passes every check.

### The public domain, and for which countries

The rule is **every person who wrote the music died in or before 1925**. On this date that covers:

- the EU and the UK, life plus 70 years ([Directive 2006/116/EC, article
  1](https://www.legislation.gov.uk/eudr/2006/116/article/1)), with a margin of 30 years for the
  countries that add war years or keep an older, longer term;
- a country with a term of life plus 100 years. Mexico is said to have the longest; its law could not
  be fetched, so this is **not verified**;
- the United States by another road: there the date of publication counts, and works published before
  1 January 1931 are free ([Circular 15A](https://www.copyright.gov/circs/circ15a.pdf), revised April
  2026).

It sets aside Ravel (died 1937), Rachmaninoff (1943) and Bartók (1945), whose 70 years are over: they
can come later under a looser rule, their dates of publication checked for the United States.

**A dead composer is not enough in the United States when the work came out late.** Satie's
[*Gnossiennes*](https://en.wikipedia.org/wiki/Gnossiennes) 4 to 6 were first published in 1968, so
only the first three may be used. For the same
reason Chopin's Waltz in A minor B. 150 and Nocturne in C minor B. 108 are left out until their
first publication is checked. **The first publication of the 60 was not verified one by one.** Those to
check first are those thought to have come out after their composer's death, among them Bach's
preludes and his wife's notebook, Mozart K. 2 and K. 397, *Für Elise*, Scarlatti K. 32, Schubert
D. 915 and Chopin Op. 72.

### The proposed list

The last step, from 493 candidates to 60, is a choice by hand: known works, varied composers, 12 per
level, original piano or harpsichord music. All 60 are CC0, on two staves, and their file's composer
and printed title agree with the metadata, but for *La fille aux cheveux de lin*, whose page says only
"VIII", its number in the first book of Préludes. "Id" is the MuseScore score number, which ends the CSV's
`metadata` path (`./metadata/<n>/<Id>.json`) and leads to the file through its `mxl` column. "Cx" is
PDMX's complexity, "Score" the measure of section 3. A star marks a level changed by hand.

**Level 1**

| Composer | Title | Id | Cx | Rating (votes) | Score |
|---|---|---:|---:|---|---:|
| Carl Czerny | Progressive Recreations No. 1 | 4645051 | 1 | 4.88 (6) | 1.00 |
| Carl Czerny | Progressive Recreations No. 2 | 4645281 | 1 | 4.93 (12) | 1.00 |
| James Hook | Minuet in C major | 5872782 | 1 | 4.77 (6) | 1.25 |
| Carl Czerny | Progressive Recreations No. 3 | 4687086 | 1 | 4.87 (5) | 1.75 |
| J.-B. Duvernoy | Étude Op. 176 No. 2 | 149033 | 1 | 4.87 (13) | 1.75 |
| Johann Krieger | Menuett in A minor | 3430201 | 1 | 4.66 (3) | 1.75 |
| Robert Schumann | A Little Piece, Op. 68 No. 5 | 5872697 | 1 | 4.87 (27) | 1.75 |
| W. A. Mozart | Minuet in F major, K. 2 | 2084571 | 1 | 4.69 (113) | 1.75 |
| Christian Petzold | Minuet in G major, BWV Anh. 114 | 6261339 | 1 | 4.80 (12) | 2.00 |
| Ludwig van Beethoven | Sonatina in G major, Anh. 5: I (attributed) | 5907036 | 1 | 4.92 (10) | 2.00 |
| Robert Schumann | Melody, Op. 68 No. 1 | 5837129 | 1 | 4.73 (87) | 2.00 |
| Robert Schumann | Short Study, Op. 68 No. 14 | 5940010 | 1 | 4.87 (37) | 2.00 |

**Level 2**

| Composer | Title | Id | Cx | Rating (votes) | Score |
|---|---|---:|---:|---|---:|
| Domenico Scarlatti | Sonata (Aria) in D minor, K. 32 | 5351471 | 1 | 4.72 (77) | 2.25 |
| Anonymous (Bach notebook) | Minuet in D minor, BWV Anh. 132 | 2086036 | 1 | 4.77 (193) | 2.25 |
| J. S. Bach | Prelude in C major, BWV 846 | 5650363 | 1 | 4.78 (79) | 2.25 |
| J.-B. Duvernoy | Étude Op. 176 No. 1 | 144446 | 1 | 4.80 (28) | 2.25 |
| Anatoly Lyadov | Prelude Op. 40 No. 3 | 5827322 | 1 | 4.89 (7) | 2.50 |
| Carl Reinecke | Sonatina in A minor, Op. 136 No. 4 | 5332692 | 2 | 4.83 (3) | 2.50 |
| François Couperin | Les Tambourins | 6254817 | 1 | 4.85 (4) | 2.50 |
| G. F. Handel | Sarabande, HWV 437 | 6400891 | 1 | 4.79 (7) | 2.50 |
| Henry Lemoine | Étude enfantine, Op. 37 No. 4 | 6187835 | 1 | 4.90 (8) | 2.50 |
| Anonymous (Bach notebook) | Musette in D major, BWV Anh. 126 | 2086211 | 1 | 4.81 (435) | 2.50 |
| Robert Schumann | The Wild Horseman, Op. 68 No. 8 | 2965526 | 1 | 4.88 (168) | 2.50 |
| Robert Schumann | The Merry Farmer, Op. 68 No. 10 | 2965546 | 2 | 4.84 (61) | 2.50 |

**Level 3**

| Composer | Title | Id | Cx | Rating (votes) | Score |
|---|---|---:|---:|---|---:|
| J. S. Bach | Prelude in C minor, BWV 999 | 4526 | 1 | 4.77 (594) | 2.75 |
| J. S. Bach | Invention No. 2 in C minor, BWV 773 | 164278 | 2 | 4.57 (34) | 2.75 |
| Edvard Grieg | Elfin Dance, Op. 12 No. 4 | 5219569 | 2 | 4.84 (41) | 3.00 |
| Friedrich Burgmüller | Arabesque, Op. 100 No. 2 | 5849868 | 2 | 4.83 (269) | 3.00 |
| Ludwig van Beethoven | Für Elise, WoO 59 | 4053926 | 2 | 4.86 (453) | 3.00 |
| Muzio Clementi | Sonatina in C major, Op. 36 No. 1 | 2052071 | 2 | 4.76 (648) | 3.00 |
| Pyotr Ilyich Tchaikovsky | Italian Song, Op. 39 No. 15 | 5400397 | 1 | 4.83 (44) | 3.00 |
| Erik Satie | Gnossienne No. 3 | 3138556 | 1 | 4.81 (145) | 3.25 |
| Friedrich Kuhlau | Sonatina in C major, Op. 55 No. 1 | 5314825 | 2 | 4.79 (147) | 3.25 |
| C. P. E. Bach | Solfeggietto, H. 220 | 5856100 | 2 | 4.78 (62) | 3.25 |
| Pyotr Ilyich Tchaikovsky | October (The Seasons), Op. 37a No. 10 | 5333841 | 2 | 4.82 (247) | 3.25 |
| Frédéric Chopin | Prelude in E minor, Op. 28 No. 4 | 1156331 | 2 | 4.79 (1,429) | 3.50 \* |

**Level 4**

| Composer | Title | Id | Cx | Rating (votes) | Score |
|---|---|---:|---:|---|---:|
| W. A. Mozart | Sonata in C major, K. 545: I | 539 | 2 | 4.81 (1,210) | 3.00 \* |
| Claude Debussy | Première Arabesque | 5077352 | 2 | 4.87 (454) | 3.50 |
| Felix Mendelssohn | Venetian Gondola Song, Op. 19 No. 6 | 5367027 | 2 | 4.81 (35) | 3.50 |
| Franz Schubert | Allegretto in C minor, D. 915 | 4040956 | 2 | 4.72 (19) | 3.50 |
| Frédéric Chopin | Nocturne in E minor, Op. 72 No. 1 | 5037212 | 2 | 4.78 (205) | 3.50 |
| John Field | Nocturne in E-flat major, H. 24 | 5685852 | 2 | 4.78 (25) | 3.50 |
| W. A. Mozart | Fantasy in D minor, K. 397 | 5962353 | 3 | 4.80 (72) | 3.50 |
| Claude Debussy | La fille aux cheveux de lin | 5125937 | 2 | 4.86 (288) | 3.75 |
| Frédéric Chopin | Nocturne in B-flat minor, Op. 9 No. 1 | 6306868 | 2 | 4.86 (96) | 3.75 |
| Franz Liszt | Consolation No. 3, S. 172 | 1128841 | 2 | 4.86 (580) | 4.00 |
| J. S. Bach | Adagio, BWV 974 (after Marcello) | 53267 | 2 | 4.76 (533) | 4.00 |
| Scott Joplin | The Entertainer | 529126 | 2 | 4.82 (1,228) | 4.25 \* |

**Level 5**

| Composer | Title | Id | Cx | Rating (votes) | Score |
|---|---|---:|---:|---|---:|
| Claude Debussy | Clair de lune | 4794868 | 3 | 4.80 (17) | 4.25 |
| Claude Debussy | Reflets dans l'eau | 4190771 | 3 | 4.87 (128) | 4.25 |
| Edvard Grieg | Puck, Op. 71 No. 3 | 5233397 | 2 | 4.77 (59) | 4.25 |
| Franz Liszt | Liebestraum No. 3 | 6282292 | 3 | 4.77 (58) | 4.25 |
| Frédéric Chopin | Waltz in D-flat major, Op. 64 No. 1 | 5305991 | 2 | 4.80 (253) | 4.25 |
| Frédéric Chopin | Waltz in C-sharp minor, Op. 64 No. 2 | 6110150 | 2 | 4.86 (277) | 4.25 |
| Felix Mendelssohn | Song Without Words, Op. 19 No. 3 | 5361920 | 3 | 4.89 (24) | 4.50 |
| Frédéric Chopin | Nocturne in D-flat major, Op. 27 No. 2 | 4910730 | 2 | 4.87 (311) | 4.50 |
| Scott Joplin | Maple Leaf Rag | 529121 | 2 | 4.85 (309) | 4.50 |
| Johannes Brahms | Ballade Op. 10 No. 1 | 6348501 | 2 | 4.64 (14) | 4.75 |
| Alexander Scriabin | Étude in D-sharp minor, Op. 8 No. 12 | 6325171 | 3 | 4.90 (50) | 5.00 |
| Frédéric Chopin | Polonaise in A-flat major, Op. 53 | 1800506 | 3 | 4.78 (279) | 5.00 |

Choices worth knowing:

- **Left out although it passed**: Satie's *Gymnopédie* No. 1 (id 2904571, 467 ratings). Its chords
  are all on the lower staff, the hands left to the player, while Gamme takes the staff for the hand.
  Albéniz's *Triana* (5817955), because its page says it builds on another person's version, used
  with permission. Mozart K. 3 (5930203), whose file is titled as another minuet.
- The Minuet Anh. 132 and the Musette Anh. 126 are from Anna Magdalena Bach's notebook, and their
  composer is unknown; K. 2 may be by Leopold Mozart; the Sonatina Anh. 5 is only attributed to
  Beethoven. BWV 999 was written for the lute.
- Of the 60 files, 11 have no title in their MusicXML fields (it is only printed on the page), and a
  few have a useless one ("VIII", "4", "end prelude"). 12 give no tempo, 15 have fingerings, and 24
  hold a link to the uploader's account.

## 3. The levels

### Five levels

| Level | Name | What it asks | Score | Of the 493 |
|---|---|---|---|---:|
| 1 | First pieces | one note per hand, small moves, slow | up to 2 | 50 |
| 2 | Beginner | both hands moving, short chords, first jumps | up to 2.5 | 57 |
| 3 | Lower intermediate | longer pieces, faster runs, octaves | up to 3.25 | 132 |
| 4 | Upper intermediate | chords and jumps together, harder keys | up to 4 | 147 |
| 5 | Advanced | speed, wide chords and jumps at once | above 4 | 107 |

Five is enough for a player to feel the next step, and leaves about a dozen pieces in each.

### What is measured

Six criteria are read from the MusicXML, each marked 1 to 5 by the four thresholds beside it:

| Criterion | Measured as | Thresholds |
|---|---|---|
| Speed | notes struck per second in the busiest passages (95th percentile, two quarter notes at a time), at the marked tempo, or 120 without one | 4, 6.5, 10, 15 |
| Hand span | semitones struck at once on one staff (98th percentile) | 7, 9, 12, 14 |
| Chords | share of a hand's attacks with more than one note | 8, 20, 40, 60 % |
| Jumps | semitones between two attacks of one hand (95th percentile) | 7, 10, 14, 19 |
| Key | sharps or flats in the key signature | 1, 2, 3, 4 |
| Length | notes in the piece | 200, 450, 900, 1,800 |

**The score is the mean of the four highest marks**, so that a piece hard in four ways is not saved by
two easy ones. The thresholds were set by looking at well-known pieces. They are **not calibrated
against a graded syllabus, and no teacher has reviewed them**.

Three levels were corrected by hand, by one step each:

- Chopin's Prelude in E minor, 4 to 3: a slow melody over repeated chords, marked up for the chords.
- Mozart's K. 545, 3 to 4: its scales must be even, and nothing here measures evenness.
- *The Entertainer*, 5 to 4: many chords and jumps, but at a moderate pace, in the same pattern.

What the measure does not see: fingering, independence of voices, ornaments, pedalling, expression.
It believes the marked tempo, which an uploader may have chosen, and takes 120 when there is none:
that overstates a slow piece such as the Adagio of BWV 974. Bach's three-part inventions come out too
easy.

### Where PDMX's complexity misleads

- **It has three useful values.** Of the 254,077 scores, 168,033 are 1, 8,094 are 2, 609 are 3, and
  77,341 are 0. The sources read do not say how it is computed; the values were taken as easy,
  medium, hard and not given.
- **Each value spreads over most levels:**

  | Complexity | Level 1 | 2 | 3 | 4 | 5 |
  |---|---:|---:|---:|---:|---:|
  | 1 | 50 | 38 | 43 | 18 | 1 |
  | 2 | 0 | 19 | 88 | 114 | 62 |
  | 3 | 0 | 0 | 1 | 15 | 44 |

- **Two uploads of one piece differ.** Chopin's Prelude Op. 28 No. 4 is 2 in one file (1156331) and 1
  in another (5664123); No. 20 is 2 (6279391) and 1 (1098156).
- **It misses real difficulty.** Chopin's Étude Op. 10 No. 1 (6040694) is 2, as is Schumann's *Merry
  Farmer* (2965546), a piece for children.

It is good for one thing: a first sort, 1 against 3.

## 4. What the maintainer decides

| # | Decision | Recommendation |
|---|---|---|
| 1 | Bundle the pieces or download them | **Bundle.** The 60 files weigh 1.0 MB. Zenodo offers no single file, only the 1.89 GB archive, so a download would need a host of Gamme's own |
| 2 | CC0 only, or the Public Domain Mark too | **CC0 only.** The Mark gives nothing up, and CC0 leaves enough pieces |
| 3 | How strict the public domain is | **Dead in or before 1925**, and first published before 1931. #26 checks the publication of the late ones, or replaces them |
| 4 | Follow PDMX's `license_conflict` flag, or read the text | **Read the text**, and leave out whatever is not plainly free |
| 5 | How many levels | **Five**, as in section 3 |
| 6 | The list and its levels | **Take it as a first version**, once the maintainer has tried two or three pieces of each level. A player's ear corrects a threshold better than another formula |
| 7 | Change the files or leave them as they are | **Change them**: remove the uploader's link, and keep title, composer, level and source in a list of Gamme's own. The files' titles are not reliable enough to show |
| 8 | The credit | **The text of section 1**, in the README and in the app |

## 5. Not verified

- The scores were read by a program, not played or proofread. Wrong notes are possible. None was
  opened in Gamme: Verovio's engraving of them is to be tried in #26.
- The first publication of each work, MuseScore's terms, and Mexico's term (sections 1 and 2).
- The levels, by a teacher or a graded syllabus.
