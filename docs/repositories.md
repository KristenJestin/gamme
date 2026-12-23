# Repositories of pieces

A repository is a list of pieces and their files at an `https` address, on any static hosting: a
folder of a public Git repository read raw, a plain web site. There is no server of Gamme's own, and
Gamme sends a repository nothing but its requests for files.

Gamme's own is the [`pieces/`](../pieces) folder of this Git repository, read from the `dev` branch:
its pieces can change without a new version of the app. Its address is one constant (`OWN`,
`src/repositories.rs`). It holds sixty pieces, twelve for each level, the first of level 1 being the
one offered to start with; [`pdmx.md`](pdmx.md), section 5, says where each comes from and how its
rights were checked. A test of `src/repository.rs` reads the list and every file as the app does: run
`sha256sum` and `wc -c` again on a file that changes. Another, of `src/score.rs`, engraves them and
holds each note to its file: the clef it is read under and the key it is played on.

## Publishing one

The address the player adds is a folder. Gamme reads `pieces-1.json` in it:

```json
{
  "format": 1,
  "name": "Example Études",
  "description": "Short studies for two hands, by level.",
  "credit": "Written by A. Writer.",
  "pieces": [
    {
      "id": "study-1",
      "title": "Study No. 1",
      "composer": "A. Writer",
      "level": 1,
      "source": "Written for this list",
      "licence": "CC BY 4.0",
      "file": "scores/study-1.mxl",
      "bytes": 8123,
      "sha256": "…64 hex digits…"
    }
  ]
}
```

| Field | What it is |
|---|---|
| `format` | `1` |
| `name` | The repository's name, 80 characters at most. One that passes for Gamme's own is not used: the repository is shown under its address (see below) |
| `description`, `credit` | May be left out: a sentence on what it holds (300 at most), whom its pieces are owed to (1,000) |
| `id` | The piece's own name in the list, never changed nor given to another piece: 1 to 64 lowercase letters, digits and `-`. The player's stars, scores and practice go with it, whatever becomes of the file or the title |
| `title`, `source`, `licence` | What the app shows (200, 500 and 200 characters at most) |
| `composer`, `level` | May be left out; a level is 1 to 5 ([`pdmx.md`](pdmx.md), section 3), and a piece without one is not listed by level |
| `file` | Its path under the address: `.mxl`, `.musicxml`, `.mei`, `.mid` or `.midi`, in letters, digits, `.`, `-` and `_` |
| `bytes`, `sha256` | The size and the sum of the file (`sha256sum`): another file is refused |

A `name` passes for Gamme's own when it has the word “Gamme” and either nothing else that is its own
(“Gamme”, “The Gamme library”, “Pieces by Gamme”), or a word that says it is Gamme's (“Gamme's études”,
“Gamme (official)”, “Gamme études, verified”). Any other name stays, the word in it or not: “Gamme
majeure”, “Gammes et arpèges”, “Pieces for Gamme”. The case, the punctuation, the accents, and
the characters that only look the same (Unicode's table of them, UTS #39) change nothing (`is_gammes`,
`src/repository.rs`).

What does not show in a text, or changes its direction, is taken out of it before it is shown. The
joiners and the variation selectors stay after a letter of a script that needs them.

A list holds 1,000 pieces and weighs 1 MiB at most, a file 8 MiB, all of them 512 MiB. Keys Gamme does
not know are ignored. A list with one wrong piece is refused whole, and the window says which.

A change this version could not read is a new format, under a new name (`pieces-2.json`), beside this
one, which stays for the versions that read it.

## What Gamme does with it

- **The list** is read when the repository is added, then at most once a day. The last one read is
  kept: with no network, or when the address stops answering, it is still shown.
- **A piece** is downloaded into the library, whole and checked, with what the list says of it. It
  then needs no network.
- **A file that changes** is shown as changed, and "Download all" fetches it with what is missing. The
  piece keeps its stars, its best scores, its ladder and the hands chosen: its id in the library comes
  from the repository and the piece's `id`, not from the file. A repository that moves to another
  address is another repository.
- **Removing** a repository leaves its pieces and their progress, unless the player asks otherwise. It is whole or not at all: one that fails leaves everything as it was, and one that a crash interrupts is undone at the next start.

## What is never trusted

A list and a file come from outside. `src/web.rs` asks only `https` addresses, redirects included,
and only public ones: a name is resolved first, refused if any of its addresses is on a private
network, and `curl` is held to those. It does not use the player's `~/.curlrc` nor their proxy. Each
answer is bounded in size and in time. `src/repository.rs` checks the list, no path of which can
leave the repository's folder. Before the library sees a file, it has the size and the sum the list
says, it is a score, of 32 MiB, 2 million XML nodes and no entity at most, once unpacked; a compressed one is
kept as the score it holds, so that nothing opens the archive again. What is written goes only under `$XDG_DATA_HOME/gamme`, under names Gamme makes.
