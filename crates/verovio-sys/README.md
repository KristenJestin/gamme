# verovio-sys

[Verovio](https://www.verovio.org), the engraver of Gamme's scores, compiled from its sources, with
its fonts and the bridge Rust calls it by. It is Gamme's own copy of the crate of that name: the
published one stops at Verovio 6.2.1, which draws notes in the wrong clef after some clef changes.

| Part | From |
|---|---|
| `verovio/` | Verovio 6.5.0, [rism-digital/verovio](https://github.com/rism-digital/verovio), a git submodule at the commit of its tag `version-6.5.0` |
| `src/lib.rs` (but for `DATA`; `get_place_of_tempo` is Gamme's), `src/vrv_bridge.cpp`, `include/vrv_bridge.h` | [verovio-rs](https://github.com/ro-ag/verovio-rs) 0.3.6, copyright (C) 2026 Rodrigo Agurto and contributors |
| `build.rs`, `kept.rs` | written for Gamme, after verovio-rs's and Verovio's `cmake/CMakeLists.txt` |

`git submodule update --init --depth 1` fetches the sources. GCC 13.3 or newer compiles them (they
use C++20's `<format>`, which GCC 13.1 does not evaluate as they need).

**Verovio is compiled with a few corrections**, made by `build.rs` on a copy of four files
(`CORRECTED`, each says why); the submodule is never changed. When Verovio has one, take it out
there. It is compiled **without its reader of Humdrum**, which runs the tools a score names.

**What the bridge calls on a score returns a `Result`**: an exception Verovio does not catch (a number
it cannot read, say) is an error in Rust, where it would end the process. A toolkit that gave one is
not used again.

**`VEROVIO_LIBS`** names a folder to keep the compiled archives in. They are taken from it when it
says they are of these very sources and corrections, made by this very compiler with these very flags
(`made-of.txt`), and compiled again when not.

## Moving to another version of Verovio

1. `git -C crates/verovio-sys/verovio fetch --depth 1 origin tag version-<x.y.z>`, then check it out.
2. `version` in `Cargo.toml`, and the version in this file.
3. `build.rs` against its `cmake/CMakeLists.txt`: folders, definitions, libraries.
4. The licences of `external/`, below and in `tools/package.sh`.

## Licences

Verovio and verovio-rs are LGPL-3.0-or-later (`LICENSE`; the GPL it adds to is `verovio/COPYING`).
Verovio holds HarfBuzz (Old MIT), WOFF2, Brotli, pugixml, JSON for Modern C++, tuning-library and
miniz-cpp (MIT), midifile and humlib (BSD-2-Clause) and a public domain CRC: their licences are
beside them, in `verovio/external/`. Its fonts, Leipzig, Bravura and Tinos, are under the SIL Open
Font License 1.1. Gamme's archive has all of them in `LICENSE-verovio.txt`.
