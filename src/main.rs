mod about;
mod aid;
mod appearance;
mod bars_page;
mod choice_bar;
mod cli;
mod clock;
mod coach;
mod config;
mod connect;
mod curl;
mod daily;
mod desktop;
mod display;
mod doc_page;
mod effects;
mod effects_preview;
mod end_page;
mod engraver;
mod events;
mod excerpt;
mod exercise_card;
mod exercises;
mod falling;
mod figures;
mod fingering;
mod flash;
mod glow;
mod goal_card;
mod goal_page;
mod hand;
mod hand_view;
mod help;
mod history;
mod hold;
mod home;
mod icons;
mod instruction;
mod judge;
mod keyboard;
mod ladder;
mod last_writes;
mod latency;
mod learning;
mod library;
mod listening;
mod main_button;
mod manage;
mod meter;
mod midi_in;
mod midi_out;
mod notes_view;
mod notice;
mod offers;
mod passage_change;
mod passages;
mod paths;
mod piano;
mod piano_here;
mod piece_file;
mod piece_list;
mod piece_page;
mod piece_saves;
mod pieces_page;
mod play_panels;
mod play_parts;
mod play_screen;
mod play_view;
mod player;
mod practice;
mod progress;
mod progress_bar;
mod rail;
mod raster;
mod repeat;
mod repositories;
mod repositories_page;
mod repository;
mod ring;
mod rounds;
mod run_end;
mod score;
mod score_fingers;
mod score_process;
mod score_view;
mod screens;
#[allow(
    dead_code,
    reason = "the screen of a piece's past sessions reads them by day (#226)"
)]
mod sessions;
mod settings;
mod settings_watch;
mod shelf;
mod shelf_view;
mod soundfont;
mod spelling;
mod stars;
mod strip;
mod tally;
mod theme;
mod timeline;
mod top_bar;
mod touch;
mod transport;
mod update;
mod update_view;
mod updates;
mod wall_clock;
mod warm_up;
mod way;
mod web;
mod week;
mod when;

use gpui_kit::*;

const USAGE: &str = "usage: gamme
       gamme <piece> [--at <seconds>] [--play] [--view both|falling|score]
       gamme play <piece> [--piano small|grand]
       gamme effects [--show <what>] [--strength off|light|medium|strong] [--only <effect>] [--at <ms>]
       gamme update [--channel stable|beta|alpha] [--branch <name>] [--version X.Y.Z[-pre]] [--force]
       gamme history | gamme pieces | gamme progress | gamme sessions
       gamme goal | gamme settings | gamme repositories | gamme midi
       gamme pieces add|download|update|remove | gamme repositories add|check|remove
       gamme settings set | gamme goal set|off | gamme sessions erase
       gamme exercises | gamme exercises prepare|remove
       gamme --version

Learn the piano: the score at the centre, falling notes as a help that fades with mastery.
`gamme <piece>` opens a piece (MusicXML, MEI or MIDI) without importing it: its score over its
falling notes, or the view --view names, at --at, playing with --play.
`gamme play` opens it as well, its built-in piano chosen: its SoundFont is downloaded the first
time (`--piano grand` is the concert grand, 296 MiB; the default is the settings' choice, a small
upright of 6 MiB at first). Either way the piece sounds on the MIDI output the settings choose,
if they choose one.
`gamme effects` shows the light and sparks of the keys on fake judgements: perfect, good, late, missed,
wrong, combo, key or run, at a strength (the settings' choice), one effect only or all of them, one
moment held still with --at.
`gamme update` replaces this binary with the channel's latest build (`gamme update --help`).
`gamme pieces` and those beside it read what Gamme knows, as text or as JSON, without a window
(`gamme pieces --help`). `gamme pieces add` and those beside it change it, as the window does.";

/// What `--version` prints: the version, the channel and the commit (`build.rs`).
fn version() -> String {
    format!("gamme {}", env!("GAMME_VERSION"))
}

fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let mut opening = None;
    match args.next().as_deref() {
        None => {}
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return std::process::ExitCode::SUCCESS;
        }
        Some("-V" | "--version") => {
            println!("{}", version());
            return std::process::ExitCode::SUCCESS;
        }
        // Gamme's own, for a score: no window, nothing of the player's, no update (`score_process.rs`).
        Some(score_process::ARGUMENT) => return score_process::run(),
        Some("update") => return update_command(args.collect()),
        // Before a piece: `play` is a command, as `update` is.
        Some("play") => return play_command(args.collect()),
        Some("effects") => return effects_command(args),
        Some(command) if cli::is_command(command) => return cli::run(command, args.collect()),
        Some(piece) if !piece.starts_with('-') => {
            match play_screen::Opening::parse(piece.to_owned(), args) {
                Ok(piece) => opening = Some(piece),
                Err(error) => {
                    eprintln!("gamme: {error}");
                    return std::process::ExitCode::from(2);
                }
            }
        }
        Some(other) => {
            eprintln!("gamme: unknown argument {other} (see gamme --help)");
            return std::process::ExitCode::from(2);
        }
    }
    play(opening)
}

fn play_command(args: Vec<String>) -> std::process::ExitCode {
    let fail = |message: String| {
        eprintln!("gamme: {message}");
        std::process::ExitCode::from(2)
    };
    let mut file = None;
    let mut font = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--piano" => match args.next().as_deref() {
                Some("small") => font = Some(soundfont::SMALL_PIANO),
                Some("grand") => font = Some(soundfont::CONCERT_GRAND),
                _ => return fail("--piano is small or grand".into()),
            },
            _ if file.is_none() && !arg.starts_with('-') => file = Some(arg),
            _ => return fail(format!("unknown argument {arg} (see gamme --help)")),
        }
    }
    let Some(file) = file else {
        return fail("gamme play needs a piece (see gamme --help)".into());
    };
    play(Some(play_screen::Opening {
        font,
        ..play_screen::Opening::file(file)
    }))
}

fn effects_command(args: impl Iterator<Item = String>) -> std::process::ExitCode {
    match effects_preview::Asked::parse(args) {
        Ok(asked) => {
            window(asked.effects, move |_, cx| {
                cx.new(|_| effects_preview::Preview::alone(asked))
            });
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gamme: {error}");
            std::process::ExitCode::from(2)
        }
    }
}

fn update_command(args: Vec<String>) -> std::process::ExitCode {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{}", update::USAGE);
        return std::process::ExitCode::SUCCESS;
    }
    let request = match update::parse(args) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("gamme: {error}");
            return std::process::ExitCode::from(2);
        }
    };
    update::run(request).unwrap_or_else(|error| {
        eprintln!("gamme: {error}");
        std::process::ExitCode::FAILURE
    })
}

/// Opens the window on the home screen, or on `opening` played. When it closes for a restart
/// (`updates.rs`), this process becomes the build in place, on its home screen.
fn play(opening: Option<play_screen::Opening>) -> std::process::ExitCode {
    // Before anything replaces the binary.
    let here = update::Here::new();
    // Before the window reads any of them.
    let seen = settings_watch::Seen::now(&settings::Folders::own());
    let events = events::Events::start();
    let shared = events.clone();
    let left = window(None, move |window, cx| {
        cx.set_global(shared);
        cx.new(|cx| screens::Screens::new(opening, here, seen, window, cx))
    });
    // Before the restart too, which would take its thread away.
    events.close(left);
    if let Some(binary) = updates::restart_asked() {
        use std::os::unix::process::CommandExt as _;
        // It returns only when it fails.
        let error = std::process::Command::new(&binary).exec();
        eprintln!("gamme: {} cannot start: {error}", binary.display());
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

/// Opens the window on what `build` makes, with the hit effects `effects`, or the settings'. It returns
/// once the window is gone and what was played is written, or was waited for long enough
/// (`last_writes.rs`): what comes next may end the process. It gives how long that may still take.
fn window<V: Render>(
    effects: Option<effects::Effects>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> std::time::Duration {
    let app = gpui_kit::application().with_assets(icons::Assets);
    let start = move |cx: &mut App| {
        let desktop = gpui_design_system::omarchy::Omarchy::from_system();
        let identity = gpui_design_system::Identity::new("Gamme")
            .themes([gpui_design_system::Theme::new(
                theme::ID,
                "Gamme",
                theme::nocturne,
            )])
            .desktop(desktop);
        gpui_design_system::init(identity, cx);
        appearance::restore(cx);
        match effects {
            Some(effects) => cx.set_global(effects),
            None => effects::restore(cx),
        }
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("gamme".into()),
            icon: Some(desktop::window_icon()),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, build);
        if let Err(error) = opened {
            eprintln!("gamme: the window cannot open: {error}");
            cx.quit();
        }
    };
    let left = last_writes::run(app, start, last_writes::BOUND);
    if left.is_none() {
        eprintln!("gamme: the disk does not answer: what was played last may not be kept");
    }
    left.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use super::version;

    #[test]
    fn the_version_names_its_channel_and_commit() {
        let number = env!("GAMME_VERSION_NUMBER");
        let channel = env!("GAMME_CHANNEL");
        let rest = version()
            .strip_prefix(&format!("gamme {number} ({channel}"))
            .expect("the number, then the channel")
            .to_owned();
        let commit = rest
            .strip_prefix(", ")
            .and_then(|rest| rest.strip_suffix(')'));
        match commit {
            Some(commit) => {
                assert_eq!(commit.len(), 12, "{commit}");
                assert!(commit.bytes().all(|b| b.is_ascii_hexdigit()), "{commit}");
            }
            None => assert_eq!(rest, ")"),
        }
        // A build CI did not make is a local one, at the crate's version.
        if option_env!("GAMME_BUILD_CHANNEL").is_none_or(str::is_empty) {
            assert_eq!(channel, "local");
        }
        if option_env!("GAMME_BUILD_VERSION").is_none_or(str::is_empty) {
            assert_eq!(number, env!("CARGO_PKG_VERSION"));
        }
    }
}
