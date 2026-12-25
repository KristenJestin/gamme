//! The settings, the colours and the channel of the updates changed elsewhere while the window is open: by a
//! command in a terminal, or in another window. The window takes them without a restart: it looks at their
//! files every [`EVERY`], off the main thread, and reads one only once it is another file than the last it
//! took.
//!
//! - **What is chosen in this window wins.** A look waits for its writes under way, and is forgotten when
//!   something else was chosen meanwhile ([`settings::asked`]): the next one finds it in the file. A choice
//!   that could not be written stays too, until the file is changed: from the first look on, which files
//!   were there being noted before the start reads them ([`Seen`]).
//! - **Nothing of the settings is taken under a piece**, which would change as it is played: they are at the
//!   first look once it is left or covered. The piece reads them by itself then (`play_screen.rs`). The
//!   colours change at once.
//! - A file that cannot be read changes nothing, and is said once.
//!
//! The exercises are looked at the same way, by `offers.rs`.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::{Context, Global, Task};

use crate::screens::Screens;
use crate::settings::{self, Folders};
use crate::{appearance, config};

/// How often the files are looked at: as the library's folder is (`shelf.rs`).
pub const EVERY: Duration = Duration::from_secs(1);

/// The MIDI input this window listens to, as the settings say it: MIDI in connects again each time it is
/// told one (`midi_in.rs`), so it is told only another one. None until the settings are first read.
#[derive(Clone, Default)]
pub struct Input(Arc<Mutex<Option<Option<String>>>>);

impl Global for Input {}

impl Input {
    pub fn set(&self, port: Option<String>) {
        *self.0.lock().expect("the input's lock") = Some(port);
    }

    /// Whether `port` is another than the one listened to; not while that one is not known.
    pub fn is_other(&self, port: Option<&str>) -> bool {
        let used = self.0.lock().expect("the input's lock");
        used.as_ref().is_some_and(|used| used.as_deref() != port)
    }
}

/// Which file is at a path, told from another put there: each write makes a new one
/// ([`config::write_private`]). None when there is none, or it cannot be known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(Option<(u64, i64, i64, u64)>);

impl Version {
    fn of(file: &Path) -> Self {
        let file = std::fs::metadata(file).ok();
        Self(file.map(|file| (file.ino(), file.ctime(), file.ctime_nsec(), file.len())))
    }
}

/// The file as it is now and what `read` finds in it; none when it is still the one `seen`.
pub fn look<T>(
    file: &Path,
    seen: Option<Version>,
    read: impl FnOnce() -> Result<T, String>,
) -> Option<(Version, Result<T, String>)> {
    // Before it is read: one that changes between the two is read again at the next look.
    let now = Version::of(file);
    (seen != Some(now)).then(|| (now, read()))
}

/// Which files the window knows: those it started with, then the last it took.
#[derive(Clone, Copy)]
pub struct Seen {
    settings: Version,
    colours: Version,
}

impl Seen {
    /// Those there now. Asked before the start reads any of them: what is changed once it did is then
    /// another file for the first look.
    pub fn now(folders: &Folders) -> Self {
        let version = |file: Option<PathBuf>| file.map_or(Version(None), |file| Version::of(&file));
        Self {
            // Red: no file is this one, and the first look takes what it finds.
            settings: Version(Some((0, 0, 0, 0))),
            colours: version(folders.state.as_deref().map(appearance::file)),
        }
    }
}

/// What a look found is to be taken, or why it cannot be read, which is said.
fn found<T>(seen: &mut Version, (version, read): (Version, Result<T, String>)) -> Option<T> {
    *seen = version;
    match read {
        Ok(kept) => Some(kept),
        Err(why) => {
            eprintln!("gamme: what was changed elsewhere cannot be read, and is not used: {why}");
            None
        }
    }
}

/// Watches the files of these folders for as long as the window is open; nothing without a folder. What
/// the start read is of the files `seen`, or of later ones.
pub fn start(folders: &Folders, seen: Seen, cx: &mut Context<Screens>) {
    let (config, state) = (folders.config.clone(), folders.state.clone());
    if config.is_none() && state.is_none() {
        return;
    }
    cx.spawn(async move |screens, cx| {
        let mut seen = seen;
        loop {
            cx.background_executor().timer(EVERY).await;
            let asked = screens.update(cx, |screens, cx| {
                let playing = screens.is_on_a_piece();
                (playing, settings::asked(cx), settings::under_way(cx))
            });
            let Ok((playing, asked, before)) = asked else {
                break;
            };
            let (config, state) = (config.clone().filter(|_| !playing), state.clone());
            let (settings, colours) = cx
                .background_executor()
                .spawn(async move {
                    settings::all_over(before).await;
                    let settings = config.and_then(|config| {
                        let file = config::file(&config);
                        look(&file, Some(seen.settings), || config::read(&config))
                    });
                    let colours = state.and_then(|state| {
                        let file = appearance::file(&state);
                        look(&file, Some(seen.colours), || appearance::read(&state))
                    });
                    (settings, colours)
                })
                .await;
            let taken = screens.update(cx, |screens, cx| {
                // Older than what was just chosen here.
                if settings::asked(cx) != asked {
                    return Task::ready(());
                }
                if let Some(kept) = colours.and_then(|it| found(&mut seen.colours, it)) {
                    appearance::take(kept, cx);
                }
                // A piece may have been opened meanwhile.
                if screens.is_on_a_piece() {
                    return Task::ready(());
                }
                if let Some(kept) = settings.and_then(|it| found(&mut seen.settings, it)) {
                    screens.take_settings(kept, cx);
                }
                screens.look_at_channel(cx)
            });
            match taken {
                Ok(channel) => channel.await,
                Err(_) => break,
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_again_only_once_it_is_another() {
        let folder = tempfile::tempdir().unwrap();
        let file = config::file(folder.path());
        let read = || config::read(folder.path());
        // None there is something to know too: the defaults.
        let (none, kept) = look(&file, None, read).unwrap();
        assert_eq!(kept, Ok(config::Settings::default()));
        assert!(look(&file, Some(none), read).is_none());

        config::change(folder.path(), None, |it| it.latency_ms = 12).unwrap();
        let (first, kept) = look(&file, Some(none), read).expect("it is there now");
        assert_eq!(kept.unwrap().latency_ms, 12);
        assert!(look(&file, Some(first), read).is_none());

        config::change(folder.path(), None, |it| it.latency_ms = 13).unwrap();
        let (_, kept) = look(&file, Some(first), read).expect("it is another");
        assert_eq!(kept.unwrap().latency_ms, 13);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_looked_at_again_until_it_changes() {
        let folder = tempfile::tempdir().unwrap();
        let file = config::file(folder.path());
        let read = || config::read(folder.path());
        std::fs::write(&file, "not settings").unwrap();
        let mut seen = Version(None);
        let damaged = look(&file, Some(seen), read).unwrap();
        assert_eq!(found(&mut seen, damaged), None);
        assert!(look(&file, Some(seen), read).is_none(), "said each second");
    }

    #[test]
    fn an_input_is_another_once_one_is_known() {
        let input = Input::default();
        assert!(!input.is_other(Some("Stage Keys")));
        input.set(None);
        assert!(input.is_other(Some("Stage Keys")) && !input.is_other(None));
        input.set(Some("Stage Keys".into()));
        assert!(!input.is_other(Some("Stage Keys")) && input.is_other(None));
    }
}
