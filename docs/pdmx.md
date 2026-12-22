# PDMX: its licence, and a selection of piano pieces

Research for the pieces by level of v0.4 ([`design.md`](design.md) §7, issue #25), and what
issue #26 made of it (section 5). Read on 22 December 2026. **This is a reading of public sources, not legal advice.**

In short:

- **CC0 and CC BY do not contradict each other: they cover different things.** CC BY 4.0 is on the
  dataset, CC0 or the Public Domain Mark on each score. Neither frees a composition still under
  copyright.
- **Gamme may ship a chosen set of these files**, if each is CC0, its own text claims nothing else,
  and its composer has been dead for 100 years. A credit to PDMX is enough.
- **254,077 scores leave 493 candidates**, from which 60 were chosen over 5 levels, under 1 MB in all.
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
first publication is checked. That of each piece that ships is in section 5.

### The proposed list

**This is the list as proposed; section 5 says what replaced ten of its files.**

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

## 5. The sixty that ship

Issue #26 took the list of section 2, checked each piece, and put it in [`pieces/`](../pieces), where
the app reads it ([`repositories.md`](repositories.md)). Its level comes from section 3.

### What was replaced

A file in which a note is wrong, or a measure missing, was replaced by another transcription of the
same work when a good one exists, and otherwise by another work of the same level. Two transcriptions
were compared note by note wherever PDMX holds a second one.

| Proposed | Ships instead | Why |
|---|---|---|
| Czerny, Recreation No. 2 (4645281) | Duvernoy, Étude Op. 176 No. 3 (154426) | Measure 7 differs from its return at measure 23, under the same fingering |
| Hook, Minuet in C (5872782) | Anonymous, Minuet Anh. 113 (5799384) | It is not in the collection it was thought to come from, and no first publication was found; of Anh. 113, two files have the same notes |
| Petzold, Minuet Anh. 114 (6261339) | the same work (5653587) | A wrong note at measure 26, against four other files |
| Bach, Invention BWV 773 (164278) | Diabelli, Sonatina Op. 168 No. 1 (6334153) | B flat for B natural at measure 2, against its own answer in canon; no second file |
| *Für Elise* (4053926) | the same work (5938638) | A wrong note at measure 36 |
| Schubert, D. 915 (4040956) | Beethoven, *Moonlight* Sonata: I (5313318) | A doubtful chord at measure 53, no second file; the *Moonlight* was looked at with three files, which agree |
| Debussy, *Reflets dans l'eau* (4190771) | Debussy, Sarabande (6168143) | Bass notes read in the wrong clef at measures 27, 28, 31, 76 and 77 |
| Chopin, Waltz Op. 64 No. 1 (5305991) | Joplin, *Magnetic Rag* (2582006) | Every one of the five files has more than three notes that the others contradict |
| Chopin, Waltz Op. 64 No. 2 (6110150) | the same work (4914020) | More than three wrong notes against the other files |
| Chopin, Polonaise Op. 53 (1800506) | Brahms, Waltz Op. 39 No. 15 (675591) | A measure missing; of the two other files, one has a measure too many and one more than three doubtful notes. The waltz has the notes of its first publisher's edition ([Rieter-Biedermann, plate 524](https://archive.org/details/31761040750861)), read measure by measure |

### Notes corrected

A single wrong note was corrected only where an independent transcription confirms the right one, three
to a piece at most:

| Piece | Measure | In the file | Corrected to | Confirmed by |
|---|---|---|---|---|
| Mozart, K. 545: I (539) | 27, left hand | G4 twice in one chord | G4 once | 6112246 |
| | 41, left hand | G3 twice in one chord | G3 once | 6112246 |
| | 68, left hand, last chord | E3 | F♯3 | 6112246 |
| Chopin, Nocturne Op. 72 No. 1 (5037212) | 34, right hand | C5, A4 | C♯5, A♯4 | 3671966, 6115539 |
| Debussy, Sarabande (6168143) | 34, left hand, second chord | E3 | F♯3 | 5451653 |

Chopin's *Fantaisie-Impromptu* and Étude Op. 10 No. 3 were tried for the last place and set aside: old
printed editions ([Peters](https://archive.org/details/balladenundimpro00chop),
[Breitkopf & Härtel](https://archive.org/details/imslp-op10-chopin-frdric)) contradict more than three
notes of every file tried. His Étude Op. 10 No. 12 has four accidentals missing and no second file.

### What else was changed in the files

- **Removed**: the uploader's name, link and page texts, the layout, chord symbols, stray numbers,
  letters, brackets and lines, frames round words, three fingerings that were on the wrong note, a repeat that never
  closed, an empty measure before the start, a tie from a small note to its main one (*Magnetic Rag*,
  measure 62: the engraver took it to measure 94), the second of two 3s under one beam (Brahms's waltz).
- **Set right**: misspelt words, clefs written away from the notes they are for (Debussy's Sarabande,
  Brahms's Ballade, Field's Nocturne), an 8va line that ended in the wrong measure, hairpins drawn one on
  the other (Brahms's waltz), rests drawn on another voice's note, accidentals written on a hidden
  note only, slurs whose end the file gives before their start (*Clair de lune* had one 26 measures long),
  and four measures where a second voice's notes, given after an 8va they sound before, were drawn an
  octave low (Chopin's Op. 72 No. 1, 37; the *Consolation*, 56; the cadenza of *Liebestraum*; Scriabin's
  Étude, 53): the same notes, in another order.
- **Tempos**: an uploader's steps through a rubato were replaced by one mark for each section, the speed
  the file holds longest there, or on average in Debussy's first Arabesque. *La fille aux cheveux de lin*
  is played at the 66 it prints, not at 56. The words over them were compared with old printed editions
  for [Kuhlau and Clementi](https://archive.org/details/sonatinaalbumcol00kh), [Mozart's
  Fantasy](https://archive.org/details/twelvepiecesforp00moza) and the Arabesque
  ([Durand](https://archive.org/details/premirearabesque01debu)): they agree, and none of the four gives a
  metronome figure, so the speeds are the uploaders'.
- **Not touched**: every other note and rest. A program compared each file with the original one: pitch,
  length, voice, staff and place are the same, but for the corrections above and two measures of
  Chopin's Op. 9 No. 1, whose left hand began 1/480 of a beat late.

### Their rights

All sixty are CC0, with no text of their own that says otherwise. Every composer known died in or before
1925, and every work was first published before 1931. The unknown ones are those of a notebook begun in
1725, and of the sonatina given to Beethoven, whose real author is not known. "At the latest" is the
date of the earliest edition found, when that of the first is not known.

**Level 1**

| Piece | Composer | Died | First published | PDMX entry |
|---|---|---|---|---:|
| Progressive Recreation No. 1 | Carl Czerny | 1857 | [1839, Simrock, Bonn](https://imslp.org/wiki/100_Progressive_Recreations_%28Czerny,_Carl%29) | 4645051 |
| Étude, Op. 176 No. 3 | Jean-Baptiste Duvernoy | 1880 | [1848 or before](https://imslp.org/wiki/Ecole_primaire,_Op.176_%28Duvernoy,_Jean-Baptiste%29) | 154426 |
| Minuet in F major, BWV Anh. 113 | Anonymous (Anna Magdalena Bach's notebook) | unknown | [1894 at the latest, Bach-Gesellschaft Ausgabe 43.2, p. 25](https://en.wikipedia.org/wiki/List_of_compositions_by_Johann_Sebastian_Bach) | 5799384 |
| Progressive Recreation No. 3 | Carl Czerny | 1857 | [1839, Simrock, Bonn](https://imslp.org/wiki/100_Progressive_Recreations_%28Czerny,_Carl%29) | 4687086 |
| Étude, Op. 176 No. 2 | Jean-Baptiste Duvernoy | 1880 | [1848 or before](https://imslp.org/wiki/Ecole_primaire,_Op.176_%28Duvernoy,_Jean-Baptiste%29) | 149033 |
| Menuett in A minor | Johann Krieger | 1735 | [1697, in Sechs musicalische Partien, Endter, Nuremberg](https://imslp.org/wiki/6_Musicalische_Partien_%28Krieger,_Johann%29) | 3430201 |
| A Little Piece, Op. 68 No. 5 | Robert Schumann | 1856 | [1849, Schuberth, Hamburg](https://imslp.org/wiki/Album_für_die_Jugend,_Op.68_%28Schumann,_Robert%29) | 5872697 |
| Minuet in F major, K. 2 | Wolfgang Amadeus Mozart | 1791 | [1878 at the latest](https://imslp.org/wiki/Minuet_in_F_major,_K.2_%28Mozart,_Wolfgang_Amadeus%29) | 2084571 |
| Minuet in G major, BWV Anh. 114 | Christian Petzold | 1733 | [1894 at the latest, Bach-Gesellschaft Ausgabe 43.2, p. 26](https://en.wikipedia.org/wiki/List_of_compositions_by_Johann_Sebastian_Bach) | 5653587 |
| Sonatina in G major, Anh. 5 No. 1: I | Ludwig van Beethoven (attributed) | 1827 (attributed) | [1888 at the latest, Breitkopf & Härtel, complete edition, series 16](https://imslp.org/wiki/2_Sonatinas_for_Piano,_Anh.5_%28Beethoven,_Ludwig_van%29) | 5907036 |
| Melody, Op. 68 No. 1 | Robert Schumann | 1856 | [1849, Schuberth, Hamburg](https://imslp.org/wiki/Album_für_die_Jugend,_Op.68_%28Schumann,_Robert%29) | 5837129 |
| Short Study, Op. 68 No. 14 | Robert Schumann | 1856 | [1849, Schuberth, Hamburg](https://imslp.org/wiki/Album_für_die_Jugend,_Op.68_%28Schumann,_Robert%29) | 5940010 |

**Level 2**

| Piece | Composer | Died | First published | PDMX entry |
|---|---|---|---|---:|
| Sonata (Aria) in D minor, K. 32 | Domenico Scarlatti | 1757 | [1739, XLII Suites de Pièces, Cooke, London](https://imslp.org/wiki/42_Suites_de_Pièces_pour_le_Clavecin,_K.1-42_%28Scarlatti,_Domenico%29) | 5351471 |
| Minuet in D minor, BWV Anh. 132 | Anonymous (Anna Magdalena Bach's notebook) | unknown | [1894 at the latest, Bach-Gesellschaft Ausgabe 43.2, p. 48](https://en.wikipedia.org/wiki/List_of_compositions_by_Johann_Sebastian_Bach) | 2086036 |
| Prelude in C major, BWV 846 | Johann Sebastian Bach | 1750 | [1801, Hoffmeister, Vienna](https://imslp.org/wiki/Das_wohltemperierte_Klavier_I,_BWV_846-869_%28Bach,_Johann_Sebastian%29) | 5650363 |
| Étude, Op. 176 No. 1 | Jean-Baptiste Duvernoy | 1880 | [1848 or before](https://imslp.org/wiki/Ecole_primaire,_Op.176_%28Duvernoy,_Jean-Baptiste%29) | 144446 |
| Prelude, Op. 40 No. 3 | Anatoly Lyadov | 1914 | [1897](https://imslp.org/wiki/Etude_et_3_Preludes,_Op.40_%28Lyadov,_Anatoly%29) | 5827322 |
| Sonatina in A minor, Op. 136 No. 4: I | Carl Reinecke | 1910 | [1875, Breitkopf & Härtel, Leipzig](https://imslp.org/wiki/6_Sonatinas,_Op.136_%28Reinecke,_Carl%29) | 5332692 |
| Les Tambourins | François Couperin | 1733 | [1730, in the fourth book of Pièces de clavecin, Paris](https://imslp.org/wiki/Pièces_de_clavecin,_Livre_4_%28Couperin,_François%29) | 6254817 |
| Sarabande, HWV 437 | George Frideric Handel | 1759 | [1733, in Suites de Pièces, Walsh, London](https://imslp.org/wiki/Suites_de_Pièces,_HWV_434-442_%28Handel,_George_Frideric%29) | 6400891 |
| Étude enfantine, Op. 37 No. 4 | Henry Lemoine | 1854 | [1841, Lemoine, Paris](https://imslp.org/wiki/Études_enfantines,_Op.37_%28Lemoine,_Henry%29) | 6187835 |
| Musette in D major, BWV Anh. 126 | Anonymous (Anna Magdalena Bach's notebook) | unknown | [1894 at the latest, Bach-Gesellschaft Ausgabe 43.2, p. 35](https://en.wikipedia.org/wiki/List_of_compositions_by_Johann_Sebastian_Bach) | 2086211 |
| The Wild Horseman, Op. 68 No. 8 | Robert Schumann | 1856 | [1849, Schuberth, Hamburg](https://imslp.org/wiki/Album_für_die_Jugend,_Op.68_%28Schumann,_Robert%29) | 2965526 |
| The Merry Farmer, Op. 68 No. 10 | Robert Schumann | 1856 | [1849, Schuberth, Hamburg](https://imslp.org/wiki/Album_für_die_Jugend,_Op.68_%28Schumann,_Robert%29) | 2965546 |

**Level 3**

| Piece | Composer | Died | First published | PDMX entry |
|---|---|---|---|---:|
| Prelude in C minor, BWV 999 | Johann Sebastian Bach | 1750 | [1843](https://imslp.org/wiki/Prelude_in_C_minor,_BWV_999_%28Bach,_Johann_Sebastian%29) | 4526 |
| Sonatina in F major, Op. 168 No. 1: I | Anton Diabelli | 1858 | [1839, Diabelli, Vienna](https://imslp.org/wiki/7_Piano_Sonatinas,_Op.168_%28Diabelli,_Anton%29) | 6334153 |
| Elfin Dance, Op. 12 No. 4 | Edvard Grieg | 1907 | [1867, Horneman, Copenhagen](https://imslp.org/wiki/Lyric_Pieces,_Op.12_%28Grieg,_Edvard%29) | 5219569 |
| Arabesque, Op. 100 No. 2 | Friedrich Burgmüller | 1874 | [1851, Benoît aîné, Paris](https://imslp.org/wiki/25_Études_faciles_et_progressives,_Op.100_%28Burgmüller,_Friedrich%29) | 5849868 |
| Für Elise, WoO 59 | Ludwig van Beethoven | 1827 | [1867, in Nohl's Neue Briefe Beethovens, Cotta, Stuttgart](https://imslp.org/wiki/Für_Elise,_WoO_59_%28Beethoven,_Ludwig_van%29) | 5938638 |
| Sonatina in C major, Op. 36 No. 1 | Muzio Clementi | 1832 | [1797, Longman & Broderip, London](https://imslp.org/wiki/6_Piano_Sonatinas,_Op.36_%28Clementi,_Muzio%29) | 2052071 |
| Italian Song, Op. 39 No. 15 | Pyotr Ilyich Tchaikovsky | 1893 | [1878, Jurgenson, Moscow](https://imslp.org/wiki/Children's_Album,_Op.39_%28Tchaikovsky,_Pyotr%29) | 5400397 |
| Gnossienne No. 3 | Erik Satie | 1925 | [1893](https://imslp.org/wiki/Gnossiennes_%28Satie,_Erik%29) | 3138556 |
| Sonatina in C major, Op. 55 No. 1 | Friedrich Kuhlau | 1832 | [1823, Richter, Bechmann & Milde, Copenhagen](https://imslp.org/wiki/6_Sonatinas,_Op.55_%28Kuhlau,_Friedrich%29) | 5314825 |
| Solfeggietto, H. 220 | Carl Philipp Emanuel Bach | 1788 | [1770, in Musikalisches Vielerley](https://imslp.org/wiki/Solfeggio_in_C_minor,_H.220_%28Bach,_Carl_Philipp_Emanuel%29) | 5856100 |
| October, Op. 37a No. 10 | Pyotr Ilyich Tchaikovsky | 1893 | [1876, Bernard, St Petersburg](https://imslp.org/wiki/The_Seasons,_Op.37a_%28Tchaikovsky,_Pyotr%29) | 5333841 |
| Prelude in E minor, Op. 28 No. 4 | Frédéric Chopin | 1849 | [1839](https://imslp.org/wiki/Preludes,_Op.28_%28Chopin,_Frédéric%29) | 1156331 |

**Level 4**

| Piece | Composer | Died | First published | PDMX entry |
|---|---|---|---|---:|
| Sonata in C major, K. 545: I | Wolfgang Amadeus Mozart | 1791 | [1805](https://imslp.org/wiki/Piano_Sonata_No.16_in_C_major,_K.545_%28Mozart,_Wolfgang_Amadeus%29) | 539 |
| Première Arabesque | Claude Debussy | 1918 | [1891, Durand, Paris](https://imslp.org/wiki/2_Arabesques,_CD_74_%28Debussy,_Claude%29) | 5077352 |
| Venetian Gondola Song, Op. 19 No. 6 | Felix Mendelssohn | 1847 | [1832, Novello, London](https://imslp.org/wiki/Lieder_ohne_Worte,_Op.19b_%28Mendelssohn,_Felix%29) | 5367027 |
| Moonlight Sonata, Op. 27 No. 2: I | Ludwig van Beethoven | 1827 | [1802, Cappi, Vienna](https://imslp.org/wiki/Piano_Sonata_No.14,_Op.27_No.2_%28Beethoven,_Ludwig_van%29) | 5313318 |
| Nocturne in E minor, Op. 72 No. 1 | Frédéric Chopin | 1849 | [1855](https://imslp.org/wiki/Nocturne_in_E_minor,_Op.72_No.1_%28Chopin,_Frédéric%29) | 5037212 |
| Nocturne No. 1 in E-flat major, H. 24 | John Field | 1837 | [1859 at the latest, Schuberth, Leipzig](https://imslp.org/wiki/Nocturne_in_E-flat_major,_H_24_%28Field,_John%29) | 5685852 |
| Fantasy in D minor, K. 397 | Wolfgang Amadeus Mozart | 1791 (ending attributed to A. E. Müller, d. 1817) | [1804](https://imslp.org/wiki/Fantasia_in_D_minor,_K.397/385g_%28Mozart,_Wolfgang_Amadeus%29) | 5962353 |
| La fille aux cheveux de lin | Claude Debussy | 1918 | [1910, Durand, Paris](https://imslp.org/wiki/Préludes,_Livre_1,_CD_125_%28Debussy,_Claude%29) | 5125937 |
| Nocturne in B-flat minor, Op. 9 No. 1 | Frédéric Chopin | 1849 | [1832–33](https://imslp.org/wiki/Nocturnes,_Op.9_%28Chopin,_Frédéric%29) | 6306868 |
| Consolation No. 3, S. 172 | Franz Liszt | 1886 | [1850](https://imslp.org/wiki/Consolations,_S.172_%28Liszt,_Franz%29) | 1128841 |
| Adagio, BWV 974 (after Marcello) | Johann Sebastian Bach | 1750 | [1894 at the latest, Bach-Gesellschaft Ausgabe 42 (Marcello, d. 1747: 1716)](https://imslp.org/wiki/Oboe_Concerto_in_D_minor,_S.Z799_%28Marcello,_Alessandro%29) | 53267 |
| The Entertainer | Scott Joplin | 1917 | [1902, Stark, St. Louis](https://imslp.org/wiki/The_Entertainer_%28Joplin,_Scott%29) | 529126 |

**Level 5**

| Piece | Composer | Died | First published | PDMX entry |
|---|---|---|---|---:|
| Clair de lune | Claude Debussy | 1918 | [1905, Fromont, Paris](https://imslp.org/wiki/Suite_bergamasque,_CD_82_%28Debussy,_Claude%29) | 4794868 |
| Sarabande, from Pour le piano | Claude Debussy | 1918 | [1901, Fromont, Paris](https://imslp.org/wiki/Pour_le_piano,_CD_95_%28Debussy,_Claude%29) | 6168143 |
| Puck, Op. 71 No. 3 | Edvard Grieg | 1907 | [1901, Peters, Leipzig](https://imslp.org/wiki/Lyric_Pieces,_Op.71_%28Grieg,_Edvard%29) | 5233397 |
| Liebestraum No. 3, S. 541 | Franz Liszt | 1886 | [1850, Kistner, Leipzig](https://imslp.org/wiki/Liebesträume,_S.541_%28Liszt,_Franz%29) | 6282292 |
| Magnetic Rag | Scott Joplin | 1917 | [1914, Joplin, New York](https://imslp.org/wiki/Magnetic_Rag_%28Joplin,_Scott%29) | 2582006 |
| Waltz in C-sharp minor, Op. 64 No. 2 | Frédéric Chopin | 1849 | [1847, Brandus, Paris](https://imslp.org/wiki/Waltzes,_Op.64_%28Chopin,_Frédéric%29) | 4914020 |
| Song Without Words, Op. 19 No. 3 | Felix Mendelssohn | 1847 | [1832, Novello, London](https://imslp.org/wiki/Lieder_ohne_Worte,_Op.19b_%28Mendelssohn,_Felix%29) | 5361920 |
| Nocturne in D-flat major, Op. 27 No. 2 | Frédéric Chopin | 1849 | [1837](https://imslp.org/wiki/Nocturnes,_Op.27_%28Chopin,_Frédéric%29) | 4910730 |
| Maple Leaf Rag | Scott Joplin | 1917 | [1899, Stark, Sedalia](https://imslp.org/wiki/Maple_Leaf_Rag_%28Joplin,_Scott%29) | 529121 |
| Ballade in D minor, Op. 10 No. 1 | Johannes Brahms | 1897 | [1856, Breitkopf & Härtel, Leipzig](https://imslp.org/wiki/4_Ballades,_Op.10_%28Brahms,_Johannes%29) | 6348501 |
| Étude in D-sharp minor, Op. 8 No. 12 | Alexander Scriabin | 1915 | [1895](https://imslp.org/wiki/12_Etudes,_Op.8_%28Scriabin,_Aleksandr%29) | 6325171 |
| Waltz in A-flat major, Op. 39 No. 15 | Johannes Brahms | 1897 | [1866, Rieter-Biedermann, Leipzig and Winterthur](https://imslp.org/wiki/16_Waltzes,_Op.39_%28Brahms,_Johannes%29) | 675591 |

## 6. Not verified

- **Wrong notes are still possible.** Every page of the sixty was looked at as Gamme engraves it, and
  each file with a second transcription in PDMX was compared with it, but only Brahms's waltz was proofread
  against a printed edition, and none was played by a person. Where two transcriptions disagree and nothing says which is right, the
  file was left as it is: single measures of Scarlatti's K. 32, Mozart's
  K. 545, Mendelssohn's Op. 19 No. 6, *Liebestraum* and *October*.
- **The file of BWV 999 (4526) may copy another upload**: it names score 96880 as its source, which is
  neither in PDMX nor online any more.
- MuseScore's terms, and Mexico's term (sections 1 and 2).
- The levels, by a teacher or a graded syllabus.
