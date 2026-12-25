# Releases

Every branch that matters publishes its own build, with a version computed from its commits,
never typed. CI makes the tags and the releases itself: no tag is pushed by hand. It follows
Flottille's (KristenJestin/flottille, `docs/releases.md`).

| Branch | Channel | Version (example) | Published as |
|---|---|---|---|
| `main` | stable | `0.2.0` | release `v0.2.0`, latest |
| `dev` | beta | `0.2.0-beta.12` | pre-release `v0.2.0-beta.12` |
| `feat/*`, `fix/*` with a pull request | alpha | `0.2.0-alpha.feat-12-search.4` | a pre-release per push to the pull request, all deleted with the branch; without a pull request, nothing |

Nothing is published anywhere but GitHub's releases of the repository. A published version is
never replaced, its tag never moved nor its files changed: each build is its own release, an
alpha's too.

## Branches

`dev` is the default and integration branch. Branches start from `origin/dev` and reach it by
squash. `main` only gets releases, and stays an ancestor of `dev`.

## First publication

GitHub runs a branch's `delete` workflow, and lets a workflow be started by hand, from the
default branch's own files only. While `main`, which has neither, is the default,
`alpha-cleanup.yml` does not run when a branch is deleted, so its alphas stay, and `release.yml`
cannot be started. So the first time, in this order:

1. Push `dev`.
2. Make `dev` the default branch on GitHub (the repository's settings, "Default branch").
3. Only then open pull requests from `feat/` and `fix/` branches, or delete them.

## Releasing

A release does not squash nor merge: **`main` moves forward to a commit of `dev`** (a
fast-forward), and is then that very commit.

- **The pull request `dev → main` is opened for review**, and never merged with the button. The
  `release` workflow (`.github/workflows/release.yml`) closes it: started by hand
  (`gh workflow run release.yml --ref dev`, or "Run workflow" from `dev`), with the commit of
  `dev` to release as its input, a full SHA or `dev` for its head (the default). Once `main` is
  the pull request's head, GitHub shows it merged.
- **What it checks**: it runs from `dev` only; the input is a full SHA or `dev`; the commit is on
  `dev`; `main` is its ancestor. Then it moves `main` through GitHub's API, not forced, so GitHub
  refuses anything but a fast-forward. Any of these refused, nothing moves and the run fails,
  saying why. Its job runs no code of any branch: no checkout, no git, only `gh`.
- **Then the stable build**: a ref moved with the workflow's own token starts no `push` run, so
  the `release` workflow starts `ci.yml` on `main` itself. Run again when `main` is already the
  commit, it moves nothing and builds again, which publishes nothing already published.
- **The tag `vX.Y.Z` is put on the released commit**, the same on `main` and on `dev`.
- **The stable version is the one `dev` already had**: its beta's without the pre-release
  (`0.2.0-beta.12` releases `0.2.0`). Its changelog lists the commits of `dev` since the previous
  stable tag.
- A push to `main` that is not a commit of `dev` publishes nothing and fails its run.

## The version

`tools/version.sh stable|beta|alpha [--branch <name>] [--at <commit>]`, for HEAD by default:

- **It counts from the last release**: the highest stable tag `vX.Y.Z`, compared as versions,
  from its own commit on. Pre-release tags do not count. Without a stable tag, from `0.0.0` and
  the first commit. When nothing was committed since, the commit is the release's own: every
  channel exits 3, printing nothing, and CI publishes nothing (a beta or an alpha of it would be
  the next version, on the commit already released).
- **The next version** follows the Angular commits counted, merges left out: `feat` bumps the
  minor, `fix` and `perf` the patch, a `!` after the type or a `BREAKING CHANGE:` footer the
  major; nothing that bumps is the next patch. **Before 1.0, everything bumps one level less**: a
  breaking change the minor, a `feat` the patch.
- **`Release-As: X.Y.Z`**, a footer of a commit since the last release, sets the next version
  when it is above the computed one (equal changes nothing; with several, the highest wins). A
  value below it, or not `X.Y.Z`, makes `tools/version.sh` exit 1 naming the commit, and so fails
  the build. The squash that brought CI into `dev` ends with `Release-As: 0.1.0`: the first
  release is `0.1.0`.
- **First parents only**: the commits counted, the types that bump and the changelog follow the
  build's own line, a merge being one commit of it.
- **The beta and alpha numbers** count those commits: each squash into `dev` makes the next beta,
  and the first one after a release is `-beta.1`.
- **An alpha names its branch**: each byte of the name but ASCII letters, digits and dashes is a
  dash, `feat/12-search` giving `alpha.feat-12-search.<n>`. CI and its cleanup follow that one
  rule; `feat/a_b` and `feat/a-b` share their alphas. A force-push numbers its alpha by the
  commits it holds: with fewer than before, the number is lower, and `install.sh`, taking the
  highest, installs a former alpha above it. When that version is already published (as many
  commits as before, or as few as an earlier push), nothing is published: the release stays the
  former commit's until a push gives a version not yet published.

### The notes

`tools/changelog.sh [--at <rev> | <range>]` writes a release's notes, since the last release:

- **`### What's new`**, what the player can do now: the `Note: <one sentence>` line of the
  description of each merged `feat`, `fix` and `perf` pull request, oldest first, with its number.
  The line starts with `Note:`, and the first one counts. It is read through the API (`gh`), by the
  number the squash kept, when the build runs: a note corrected after the merge is in the next
  build's notes, never in those already published.
- **`### All changes`**, every Angular commit, grouped (breaking changes, features, fixes,
  performance, other), `- **<scope>**: <subject>`, in the commits' own language.

Only the note of a pull request by the repository's owner, a member or a collaborator is read
(`author_association`): the author of any other can edit its description after the merge. A pull
request without a note is in the full list only. One that cannot be read fails the build rather
than publish notes that lack it. A note is text all the way: printed, written into a file, and
given to `gh` as that file.

CI's `shape` job warns, never fails, when a `feat` or `fix` that changes the app (`src/`,
`assets/`, `packaging/`, `install.sh`) has no note.

`Cargo.toml` keeps its own version. CI gives the computed one to the build
(`GAMME_BUILD_VERSION` and `GAMME_BUILD_CHANNEL`, read by `build.rs`).
`gamme --version` says the version, the channel and the commit:
`gamme 0.2.0-beta.12 (beta, 3f2a9c1d7b44)`. A build CI did not make is `local`:
`gamme 0.1.0 (local, 3f2a9c1d7b44)`.

## What CI does

`.github/workflows/ci.yml` runs on every pull request, a draft too, on a push to `main` and `dev`,
and by hand. A push to a branch without a pull request runs nothing. A newer push cancels the older runs of its ref. On `dev` and `main`,
whose runs publish, a run that started is never cancelled, but one still waiting is, by GitHub,
when a newer one is queued: its commit gets no build, and the newer run publishes the tip.

- **`verify`**: `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and
  `cargo test --locked`, on Rust 1.95. No test opens a window. Then `cargo build --locked` makes
  a `local` `gamme`, never published, and `tools/test-install.sh` runs with it: `install.sh` and
  `gamme update` against fake releases. `tools/test-release.sh` tests the version, the notes, the
  scripts that make and publish an alpha and the choice of the old betas, on throwaway
  repositories. On a pull request, all of it runs on the merge with its base. `publish` waits for `verify`, so an update
  broken there is not published. The fake archives are made by `tools/package.sh`; what only a
  published build has (its channel and branch) is tested in `build`.
- **`build`**, on a push (and on `main` when the `release` workflow starts it), and on a pull
  request from a `feat/` or `fix/` branch of this repository, never of a fork: with a token that
  can only read, on Ubuntu 22.04, old enough a C library (glibc 2.35) that the binary runs on
  current Arch and Debian stable. It computes the channel (`main` stable, `dev` beta, any other
  branch alpha) and the version, builds with `cargo build --release --locked`, packages with
  `tools/package.sh` and writes the notes: the version, the channel, the commit, the install
  line, the window's system libraries and the changelog. Then `tools/test-install.sh` runs again,
  with a copy of that very binary: its version, its default channel and, for an alpha, its branch.
  An alpha is built from the head of the
  pull request's branch, not from its merge commit. A pull request that conflicts with its base
  has no run, so no alpha, until the conflict is solved. A branch whose name holds another
  character than ASCII letters, digits and `._/-` fails the run, and nothing is published: the
  name goes as it is into the notes and the API's addresses.
- **`publish`**, once `verify` and `build` passed: the only job that writes. It runs no code of
  the repository, no git, only `gh`. The version comes from `build`, which runs the branch's code, so
  it is checked first: `main` publishes `X.Y.Z` only, `dev` its betas, a branch its own alphas. It
  reads the branch's tip again then: a branch that moved
  or was deleted publishes nothing. A version already published stays as it is; a draft left by a
  failed upload is made again. Stable releases are marked latest, the others pre-releases.

**Verovio's C++** (`crates/verovio-sys`, its sources a git submodule that `verify` and `build`
fetch) is long to compile. Each job keeps its compiled archives in a cache of their own, named after
the content of that folder, the submodule's commit included, and its compilers' versions, and saves
them as soon as they are made. A run compiles it only when that folder or a compiler changed and
neither its branch nor `dev` has it yet.
`build` compiles with GCC 14, from Ubuntu's `ubuntu-toolchain-r/test`: Verovio needs GCC 13.3 or
newer, and Ubuntu 22.04 stops at GCC 12. That GCC's C++ library goes into the binary, as Debian 12
and Ubuntu 22.04 have an older one: `build` fails if the binary needs the system's, or a C library
or a libgcc newer than Ubuntu 22.04's.

`.github/workflows/alpha-cleanup.yml` deletes a branch's alphas, with their tags, when the branch
is deleted.

`.github/workflows/beta-cleanup.yml` keeps the last ten betas of each version: the older ones go,
with their tags, the oldest first, thirty at most in a run. It names published `v<X.Y.Z>-beta.<N>`
pre-releases and nothing else, never a release nor an alpha. The version does not count the betas'
tags, so it does not change. **It deletes nothing for now**: started by hand from `dev`
(`gh workflow run beta-cleanup.yml --ref dev`), it lists what it would delete, and its token can
only read. Turning it on is a change of that file, once the maintainer agrees: `DELETE: "true"`,
`contents: write` and a `schedule`, with the tests of `tools/test-release.sh` that hold it off.

## The archive

`tools/package.sh <version> <binary> <out folder>` makes `gamme-<version>-x86_64-linux.tar.gz`:
one folder `gamme-<version>/` with `gamme`, `LICENSE`, `LICENSE-fonts.txt`, `LICENSE-verovio.txt`
(Verovio's, and those of what it holds) and `share/` (the
desktop entry and the icons of `packaging/linux`), the same bytes from the same files. Its
`.sha256` beside it is read by `sha256sum --check`. Linux x86_64 only.

## Installing

```
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/dev/install.sh | sh -s -- --channel beta
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/dev/install.sh | sh -s -- --channel alpha --branch feat/12-search
curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/dev/install.sh | sh -s -- --version 0.2.0-beta.12
```

`main` has an `install.sh` once the first stable release is out; until then take `dev`'s, or
the line each release's notes give, of its own commit. From a clone, `./install.sh` does the
same. No Rust and no root are needed: `curl`, `tar`, `sha256sum`, GNU `sort` (it compares
versions), `sync` and `uname`, on Linux x86_64, all checked first. Its body is one function called on its
last line, so a download cut short runs nothing. It follows Flottille's `install.sh`.

- **Which release**, read from GitHub's API (`/releases/latest`, `/releases/tags/v<version>`,
  `/releases`) with `curl`, `sed`, `awk`, `tr` and `sort`, no `jq`. The list is read whole, a page
  of 100 after another up to an empty one, so that a build is found however many were published
  after it; a page that fails fails the install. A release deleted while the list is read moves the
  next ones up, and one of them can fall between two pages, unseen: an older build may then be
  taken, or none found. Running the command again, `install.sh` or `gamme update`, is enough:
  - stable (the default): the latest release;
  - `--channel beta`: the higher version of two, so that beta never lags behind stable: the
    latest beta, which is the `-beta.` pre-release **published last**, not the highest (a draft is never offered), and the latest stable release (`0.2.0` is above
    `0.2.0-beta.12`). When it is the stable release, the beta channel is kept for `gamme update`
    ("Updating"), as that binary says stable;
  - `--channel alpha --branch <name>`: the **highest version** among the branch's alphas,
    `*-alpha.<slug>.<n>`, the slug made as CI makes it and matched
    whole, so `feat-a` never takes `feat-a-b`'s. A branch without one is said.
  - `--version X.Y.Z[-pre]`: that release exactly, of any channel, checked as a version before it
    goes into an address, and refused with `--channel` or `--branch`. One that is not there is
    said with up to five close versions.

  `--branch` goes with `--channel alpha` only. An option without its value, or an unknown one,
  exits 2. A release that is not there (404), the network failing and GitHub failing are said
  apart.
- **The sum first**: the archive and its `.sha256` go to a `mktemp -d` folder removed on exit,
  and `sha256sum --check` runs before anything is installed: a mismatch installs nothing. The
  `.sha256` must be one line naming that archive, or nothing is installed either: `sha256sum`
  checks the file a line names, which could be another.
- **Installed**: the binary is written beside, in a folder of its own, then renamed over
  `gamme`, so a window already open keeps its own file, and the former version until it is
  closed. It is flushed to the disk before the rename, and the folder after it, as `gamme update`
  does ("Updating", "A power cut"). It puts in place what it was asked for, whatever is there,
  an older build too, unless the build that was there when it started was uninstalled meanwhile. The desktop entry and the icon go from the archive's `share/` to `$XDG_DATA_HOME`
  (`~/.local/share` by default), the entry's `Exec=` naming the binary's real path, quoted and
  escaped as the Desktop Entry spec says when it holds another character than letters, digits
  and `/._+-`. The launcher's files failing is said, not undone.
- **Then** `~/.local/bin/gamme --version` is run and printed. A binary that does not answer (a
  system library missing) stays installed, and that is said; one uninstalled just before is said to be. It also says when `~/.local/bin` is
  not in `PATH`.
- **What a killed update left** beside the binary is removed ("Updating", "Leftovers").
- **`--uninstall`** needs no clone, no archive and no network: it removes `gamme`,
  `applications/gamme.desktop` and the icon (`icons/hicolor/*/apps/gamme.svg` and `.png`), and
  what a killed update or install left ("Updating", "Leftovers"; the launcher's files half written,
  `.gamme.desktop.new`, `.gamme.svg.new` and `.gamme.png.new`, too), and keeps the config and the state.
  It waits, a minute at most, for an update or an install that is replacing the binary, then removes what that one put
  in place ("Updating", "Two updates at once"). One still downloading or unpacking is not waited for:
  it finds the binary it was to replace gone, says so, exits 1 and puts nothing back. A first install,
  which had no binary to replace when it started, installs its own. **When `~/.local/bin/gamme` is a link**, only the link is
  removed: the binary it leads to is the player's, and stays. It waits for an update of that binary too, a minute at
  most again. One still downloading or unpacking goes on and replaces that binary, but does not put the
  launcher's files back: an update that finds the entry gone, when it was there as it began (as the
  window was opened, from there), writes none. With no entry to begin with, nothing tells it of the
  uninstall: it writes them.

`GAMME_RELEASES` names another root of the API than
`https://api.github.com/repos/KristenJestin/gamme`, for tests: `tools/test-install.sh` serves
fake releases and archives on `127.0.0.1` (with `python3`) and runs `install.sh` in a temporary
`HOME`, `XDG_DATA_HOME` and `TMPDIR`, under `dash` when it is installed (`TEST_SH` names another
shell).

## The launcher entry

Gamme is in the desktop's application launcher with its icon, without root, in the user's XDG
data folder (`$XDG_DATA_HOME`, `~/.local/share` by default):

- `applications/gamme.desktop`: it runs `gamme` by the installed binary's full path (so it works
  when the launcher's `PATH` lacks `~/.local/bin`; a path with a space is quoted), with
  `Terminal=false` and `StartupWMClass=gamme`, the window's app id, which is how the desktop
  finds the entry's icon for the window.
- `icons/hicolor/scalable/apps/gamme.svg`, and `icons/hicolor/<n>x<n>/apps/gamme.png` for n =
  16, 32, 48, 64, 128, 256 and 512: the pixel note on a violet tile (README, "Brand"). Both are
  written by `tools/brand.py` from one pixel grid, never by hand.

The package holds them under `share/`, from `packaging/linux/`: every file of its `icons`
folder, so a size added there is packaged, installed and updated with no other change. The entry of the package says `Exec=gamme`; `install.sh`
and `gamme update` write it with the binary's real path (symbolic links resolved, so that the two
write the same line whatever the way the home is reached). **A path that holds a `"`, a backtick,
`$`, `\` or `%`** is written by `install.sh`, escaped as the format asks, and refused by `gamme
update`, which leaves the entry as it is; both refuse a newline. The install or the update goes on
and says that the entry was not written. When the launcher's files cannot be
written (a data folder that is read-only, a full disk), the install and the update still
succeed, since the binary is in place, and say that the entry was not written. After writing an
icon, the `icons/hicolor` folder is dated now, so that a desktop's cache of the icon theme, stale
once the folder is newer than it, is read again.

**The entry and the icon are Gamme's.** `gamme update` rewrites them from the package, so a
local edit of the entry is lost at the next update that finds it different; to start Gamme
another way, make your own entry under another name. `gamme update` writes both again when they
differ from the new package's, and points the entry's `Exec` at the binary it runs from, so a
binary that moved is followed; a build that has none yet gets them. Nothing is rewritten that is
already right. When there is nothing to update, the entry's path is still fixed if it is wrong.

## Updating

`gamme update [--channel stable|beta|alpha] [--branch <name>] [--version <X.Y.Z[-pre]>]
[--force]` replaces the binary it runs from with the channel's latest build, as `flottille update`
does (without its rc and next lines, which Gamme does not have): by default the channel last
chosen with `--channel` (and, for alpha, its branch), else the one it was built on (a `local`
build takes stable) and, for an alpha, the branch it was built from (`GAMME_BUILD_BRANCH`, given
by CI). It reads the releases as `install.sh` does (stable: the latest release; beta: the higher
of the `-beta.` pre-release published last and the latest release; alpha: the highest version of the branch's alphas), with the
user's own `curl` spawned without a shell, checks the archive's SHA-256 sum (a wrong one replaces
nothing), unpacks it with `tar` in a folder beside the binary, its owner's alone (`0700`, the
archive `0600`), and, once the new binary has answered `--version`, renames it over the
old one: the file is the old one or the new one, never half of one. A window open keeps the
former binary until it is closed.

- **The channel is remembered.** `--channel` (with its branch for an alpha) is kept once the
  update succeeds, in `$XDG_STATE_HOME/gamme/update-channel.json` (`~/.local/state/gamme/`), a
  file `0600` in a folder `0700`: it is Gamme's own memory, not a setting. An alpha asked without
  `--branch` keeps the branch it used, so that another build follows it too. A plain `gamme update` stays on it, so `--channel alpha
  --branch feat/specs` then `--channel beta` goes there and back. **A stable release taken on
  the beta channel leaves the player on beta**: the channel is kept then too, even when it came
  from the build and not from `--channel`. `install.sh` follows the same rule: the channel it
  installs is the one followed from then on. It removes what was remembered, as the binary says its
  own channel, and keeps beta when `--channel beta` gives a stable release. Its `--version` leaves
  the memory as it is.
- **`--version <X.Y.Z[-pre]>` installs that release exactly**, of any channel, as `install.sh
  --version` does, and goes without `--channel` and `--branch`. A version that does not exist is
  refused with the nearest published ones, and nothing is downloaded. It does not touch the
  channel remembered.
- **The same version is not installed again**: it says so and replaces nothing. **An older one
  is refused**, whether it is the latest of the channel (a numbering change left it below this
  build) or the version asked for. `--force` installs either.
- **Two updates at once**: from the moment it reads which build is in place and which channel is
  followed until it has written both, an update holds the binary's folder locked, so another waits
  for its turn (a minute at most, then it fails and changes nothing). **The channel followed is
  so always that of the last build put in place.** What it does then:
  - **a newer build put there since it looked stays**: it says so in one sentence, and exits 0. It
    is replaced all the same when the channel was changed on purpose, that is when `--channel` asks
    for one that does not give such a build (`--channel stable` over a beta; the beta channel gives
    stable releases too), or with `--force`;
  - **a plain update, without `--channel` nor `--version`, never undoes a switch to another channel**
    made while it ran: any build put there meanwhile stays, an older one too, as an alpha can be
    below the beta it was bringing; and when another channel was chosen it replaces nothing. It says
    so and exits 0; the next one follows that channel. `--force` is about versions: it replaces the
    build, not when another channel was chosen;
  - a build in place that does not say its version is replaced;
  - **no build in place any more**, uninstalled meanwhile: nothing is put back, with `--force` or from the
    window too. It says so and exits 1.

  From the window, any build put there since it started stays, and so does a channel chosen since
  the build was found: the window then looks at that channel. A channel chosen in Settings waits for
  its turn too. `install.sh` takes the same lock to rename its binary, keep its channel and write the
  launcher's files, when a `flock` that can wait (`-w`, which BusyBox's lacks) is there, goes on without it after a minute, and installs what it
  was asked for (but over a build uninstalled meanwhile, as above). `install.sh --uninstall` takes it too, before it removes anything and until all is
  removed (with that of the binary's folder when `gamme` is a link), and goes on without it in the same cases. On a file
  system without locks, both are read again all the same.
- **A power cut**: the new binary is flushed to the disk before it is renamed over the old one, and
  the folder after. A binary that cannot be flushed replaces nothing. A folder that cannot be is
  said, not undone: a power cut then leaves the old binary or the new one, whole.
- **Leftovers**: an update killed midway leaves its folder beside the binary. The next `gamme
  update`, even one with nothing to install, `install.sh` once it has a build to install, or
  `install.sh --uninstall` removes it, and only it: a folder named exactly
  `.gamme-update-<pid>-<n>`, the user's own and no link, whose process is gone and which no
  running update holds locked. An install killed midway leaves the same, named by its own
  process. One made by an older `install.sh` left `.gamme.new`: `gamme update` removes it once it
  is an hour old, as its name says no process, and so does `--uninstall`. In doubt a leftover stays (`install.sh` needs `flock` to tell). A home
  shared with another machine, or with a container, that shares neither its locks nor its process
  ids is the one case it cannot see: an update running there can lose its folder and fail, the
  binary installed unchanged.
- A wrong use of the options exits 2, `--channel alpha` when no branch is known among them (none
  given, remembered or built from); a failure exits 1.

### From the window

The window updates with the code of `gamme update` (`src/update.rs`): the same channel, the same
sum checked before anything is replaced, no downgrade. `src/updates.rs` says when,
`src/update_view.rs` what it looks like.

- **It looks** for what a plain `gamme update` would take when it starts, then every 6 hours, and on
  **Check now** (Settings, Gamme). **Look for new versions**, there, turns it off (`check_updates`
  in `settings.json`): no request is made then but by **Check now**. A value it cannot read, or
  settings it cannot read, mean off.
- **An `Update` button** comes in the main screen's header when there is a newer build, and nothing
  otherwise. It opens a dialog, which never opens by itself: the notes of what this build lacks
  ("What's new" of the stable releases passed on the way and of the build found, less those of the
  installed build's release), and **Download**. Settings, Gamme, offers the same.
- **Nothing is downloaded without a click.** The archive is read in memory, no larger than its
  release says, with its progress; **Cancel** stops it, while it waits for another update to end
  too, and nothing was written. Its sum checked, it
  is unpacked beside the binary and renamed over it once it has answered `--version`, as
  `gamme update` does: a build that does not start here replaces nothing. Closing Gamme stops it as
  **Cancel** does; one being put in place already is waited for, 5 seconds at most.
- **Applied at the next start**: an open window goes on from the file it was started from, and the
  next start is the new one. **Restart now** closes the window and starts it again, on the main
  screen, once the new binary has answered `--version`; when it does not, the window stays and says
  why. It waits for an import to end.
- **While a piece is open**, nothing is looked for, said or restarted: a check under way stops, and
  is made, as one that comes due, on the way back to the pieces. A download already asked for goes on, silently.
- **A failure is said where it is looked at**, never in a toast: a check's in Settings, a download's
  in the dialog and in Settings.
- **A beta channel that could not be kept** after a stable release taken on it (the state folder
  cannot be written) is said beside the update that is ready, in the dialog and in Settings: the
  update worked, and Beta is to be chosen again after the restart, or stable is followed. **The next
  start says it too**, once, on the main screen (after the piece, when it opens on one) and in
  Settings, until Gamme is closed or a channel is chosen (elsewhere, it is seen about a second
  later, or on the way back from a piece). As the state folder is the one that failed, the update leaves
  a note in `$XDG_DATA_HOME/gamme/update-channel-lost.json`, which names the very file it put in
  place (its inode and when it last changed). The note is removed as it is read, and says nothing in
  doubt: when that file is not the one that runs (Gamme was installed again since), when a channel is
  kept or may be, or when the note cannot be removed. A choice of stable that could not be kept, before
  the update or since, takes the note's place, so that no loss is said. When the note cannot be
  written either, the next start says nothing. A window of a Gamme from before the note knows nothing
  of it: stable chosen there after the update, and not kept, is the one choice that is not seen.
- **The channel** is chosen in Settings, beta with **Try new things early** on and stable with it off,
  and remembered as `--channel` does. A build
  newer than the channel's latest stays until a newer one is out. An alpha follows its branch, and
  **Tested** (stable) or **Early** (beta) leaves it; another alpha is chosen from the command line.
- **A local build** is neither checked nor replaced from its window: `gamme update` does it.
- When `gamme update` replaced the binary while a window was open, the window's next check says that
  build is ready, and downloads nothing over it.

When the channel was last read is kept in `$XDG_STATE_HOME/gamme/update-check.json`.

`curl` follows `https` alone, redirections included, for the window and for `gamme update`, but when
`GAMME_RELEASES` names an `http` root (the tests').

### For tests

`GAMME_RELEASES`, as for `install.sh`, names the API's root for tests; `tools/test-install.sh`
runs the real binary's `update` against the same fake server, in CI's `verify` job (a `local`
build) and its `build` job (the build to publish).

## What only a real push proves

The version and changelog scripts, and the scripts of the workflows' steps that make an alpha and
choose the old betas, are tested on throwaway repositories (`tools/test-release.sh`); the archive
is made from a binary, and `install.sh` runs against a fake API. What cannot run off GitHub is the
workflows themselves: a pull request publishing its alpha, a second push the next beside it, a
branch without a pull request and a fork's pull request publishing none; deleting the branch removing them; the first squash into `dev`
publishing `0.1.0-beta.N`; the first `release` run moving `main` with the workflow's token, the
pull request shown merged, `ci.yml` started on `main`, `v0.1.0` tagged on the commit released
and marked latest, its binary starting without Rust; a run from another branch or of a commit
not on `dev` moving nothing and saying why; GitHub's API answering as `install.sh` reads it, and
the curl lines installing the stable, a beta and a branch's alpha on a machine without Rust,
`gamme --version` printing each one's version and channel; `gamme update` doing the same from a
binary it replaces, and the first run of `ci.yml` on `dev` paying for Verovio's C++, the next
ones (and the branches, which restore `dev`'s cache) not.
