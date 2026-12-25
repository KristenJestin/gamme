//! Where the window's colours come from, and the control that chooses: the kit's own mechanism
//! (`gpui_design_system::appearance`), as the other applications on the kit use it. The colours
//! are the desktop's Omarchy theme, or Gamme's own, Nocturne, light or dark. Gamme keeps the choice
//! in its state folder, and uses it again at the next start. A choice made elsewhere (a command, another
//! window) is used too, without a restart (`settings_watch.rs`).
//!
//! The control is on the settings page (`settings.rs`), where Omarchy's theme is the desktop's. The choice stays here, in the state
//! folder, not with the settings in the config folder: it is the kit's appearance state, kept
//! where the other applications on the kit keep theirs.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_design_system::appearance::{self, Appearance, Source};
use gpui_design_system::theme::Shade as KitShade;
use gpui_design_system::{Select, SelectOption};
use gpui_kit::{App, px};
use serde::{Deserialize, Serialize};

use crate::{config, paths, settings, theme};

/// The id of the kit's Omarchy desktop source.
const OMARCHY: &str = "omarchy";

/// Where the colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colours {
    /// The Omarchy theme of the desktop, followed as it changes. Off Omarchy, or when its theme
    /// cannot be read, the kit shows Gamme's own instead.
    Omarchy,
    /// Gamme's own, Nocturne: what is shown until the user chooses Omarchy's.
    #[default]
    Gamme,
}

/// Gamme's shade: the desktop's theme has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shade {
    Light,
    #[default]
    Dark,
}

/// The choice, as it is kept: `appearance.json` in the state folder. Absent, or a key missing:
/// Gamme's own colours, and the dark shade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Kept {
    pub colours: Colours,
    pub shade: Shade,
}

impl Kept {
    /// The kit's way of saying it.
    pub fn appearance(self) -> Appearance {
        Appearance {
            source: match self.colours {
                Colours::Omarchy => Source::Desktop(OMARCHY.into()),
                Colours::Gamme => Source::Theme(theme::ID.into()),
            },
            shade: match self.shade {
                Shade::Light => KitShade::Light,
                Shade::Dark => KitShade::Dark,
            },
        }
    }

    /// The window's control chose `chosen`: the shade is Gamme's own, and the desktop's colours leave it as
    /// it was kept.
    fn choose(&mut self, chosen: Kept) {
        self.colours = chosen.colours;
        if chosen.colours == Colours::Gamme {
            self.shade = chosen.shade;
        }
    }

    /// What the kit shows, as a choice.
    fn of(shown: &Appearance) -> Self {
        Self {
            colours: match shown.source {
                Source::Desktop(_) => Colours::Omarchy,
                Source::Theme(_) => Colours::Gamme,
            },
            shade: match shown.shade {
                KitShade::Light => Shade::Light,
                KitShade::Dark => Shade::Dark,
            },
        }
    }
}

/// Where the choice is in the folder `state`.
pub fn file(state: &Path) -> PathBuf {
    state.join("appearance.json")
}

/// The choice kept: the default when there is no file, and why when there is one that cannot be
/// read.
pub fn read(state: &Path) -> Result<Kept, String> {
    let bytes = match std::fs::read(file(state)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Kept::default()),
        Err(error) => return Err(format!("appearance.json: {error}")),
    };
    serde_json::from_slice(&bytes).map_err(|error| format!("appearance.json: {error}"))
}

/// Keeps `kept`: the folder `0700`, the file `0600`, written beside and renamed over the old one,
/// so that it is the old choice or the new one, never half of one.
pub fn save(state: &Path, kept: Kept) -> std::io::Result<()> {
    config::write_private(state, "appearance.json", &serde_json::to_vec(&kept)?)
}

/// Makes one change of the choice kept in the folder `state`, as it is there now, and gives what is kept
/// then: as [`config::change`] does of the settings. A file that cannot be read is an error, and is left
/// as it is. It reads and writes files, and may wait: never on the main thread.
pub fn change(state: &Path, change: impl FnOnce(&mut Kept)) -> io::Result<Kept> {
    change_within(config::OTHERS, state, None, change)
}

/// [`change`], waiting for another Gamme for `wait` at most, and made on `if_unreadable`, if it is given,
/// where the file cannot be read.
fn change_within(
    wait: Duration,
    state: &Path,
    if_unreadable: Option<Kept>,
    change: impl FnOnce(&mut Kept),
) -> io::Result<Kept> {
    let _turn = config::turn(state, wait)?;
    let mut kept = match (read(state), if_unreadable) {
        (Ok(kept), _) => kept,
        (Err(_), Some(shown)) => shown,
        (Err(why), None) => return Err(io::Error::other(why)),
    };
    change(&mut kept);
    save(state, kept)?;
    Ok(kept)
}

/// Uses `kept` from now on, changed elsewhere.
pub fn take(kept: Kept, cx: &mut App) {
    appearance::appear(kept.appearance(), cx);
}

/// Uses the choice kept, once the kit is started. A file that cannot be read is said, and the
/// default is used.
pub fn restore(cx: &mut App) {
    let Some(state) = paths::state() else {
        return;
    };
    match read(&state) {
        Ok(kept) => appearance::appear(kept.appearance(), cx),
        Err(why) => {
            eprintln!("gamme: the kept appearance cannot be read, the default is used: {why}")
        }
    }
}

/// Uses `chosen` at once, and keeps it in the folder `state` off the main thread, in its turn among the
/// writes of the settings. A file that cannot be read is replaced.
fn choose(chosen: Kept, state: Option<PathBuf>, cx: &mut App) {
    take(chosen, cx);
    let Some(state) = state else {
        return;
    };
    let keep = move |state: &Path| {
        change_within(config::OTHERS, state, Some(chosen), |kept| {
            kept.choose(chosen)
        })
    };
    let failed = |error: &io::Error, _: &mut App| {
        eprintln!("gamme: the appearance was not kept: {error}");
    };
    settings::write(state, keep, failed, cx);
}

/// The control, and what it does in a line: Gamme's colours, dark or light, or the desktop's, offered
/// only where they can be used. It reads what the kit shows on every frame, so a choice made elsewhere
/// shows here too. The choice is kept in the folder `state`.
pub fn control(state: Option<PathBuf>, cx: &App) -> (Select, String) {
    let shown = Kept::of(&appearance::shown(cx));
    let refused = appearance::refused(OMARCHY, cx);
    let gamme = |shade| Kept {
        colours: Colours::Gamme,
        shade,
    };
    let desktop = Kept {
        colours: Colours::Omarchy,
        ..shown
    };
    let mut choices = vec![
        (gamme(Shade::Dark), SelectOption::new("dark", "Dark")),
        (gamme(Shade::Light), SelectOption::new("light", "Light")),
    ];
    if refused.is_none() || shown == desktop {
        let option = SelectOption::new("desktop", "As my desktop");
        choices.push((desktop, option.line("Follows its theme as it changes")));
    }
    let line = match refused {
        Some(why) if shown == desktop => why,
        Some(_) => "Gamme’s own, dark or light.".to_owned(),
        None => "Gamme’s own, dark or light, or those of your desktop.".to_owned(),
    };
    let chosen = choices.iter().position(|(kept, _)| *kept == shown);
    let (kept, options): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    let select = Select::new("appearance-colours", options, chosen.unwrap_or(0))
        .width(px(160.))
        .on_choose(move |index, _, cx| choose(kept[index], state.clone(), cx));
    (select, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own in the temporary one, removed on drop: never the real state.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("gamme-appearance-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The kit started, with Gamme's own theme and no desktop's.
    fn kit(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let nocturne = gpui_design_system::Theme::new(theme::ID, "Gamme", theme::nocturne);
            let identity = gpui_design_system::Identity::new("Gamme").themes([nocturne]);
            gpui_design_system::init(identity, cx);
        });
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn nothing_kept_is_gamme_and_dark() {
        let state = Temp::new("default");
        let kept = read(&state.0).unwrap();
        assert_eq!(kept, Kept::default());
        assert_eq!(kept.colours, Colours::Gamme);
        assert_eq!(kept.shade, Shade::Dark);
        assert_eq!(
            kept.appearance(),
            Appearance {
                source: Source::Theme(theme::ID.into()),
                shade: KitShade::Dark
            }
        );
    }

    #[test]
    fn every_choice_is_kept_and_read_again() {
        let state = Temp::new("roundtrip");
        for colours in [Colours::Omarchy, Colours::Gamme] {
            for shade in [Shade::Light, Shade::Dark] {
                let kept = Kept { colours, shade };
                save(&state.0, kept).unwrap();
                assert_eq!(read(&state.0).unwrap(), kept);
                assert_eq!(Kept::of(&kept.appearance()), kept);
            }
        }
    }

    #[test]
    fn a_new_choice_replaces_the_last() {
        let state = Temp::new("replace");
        save(
            &state.0,
            Kept {
                colours: Colours::Omarchy,
                shade: Shade::Dark,
            },
        )
        .unwrap();
        let gamme = Kept {
            colours: Colours::Gamme,
            shade: Shade::Light,
        };
        save(&state.0, gamme).unwrap();
        assert_eq!(read(&state.0).unwrap(), gamme);
        let leftovers: Vec<_> = std::fs::read_dir(&state.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["appearance.json"], "no temporary file is left");
    }

    #[test]
    fn a_change_is_made_on_what_the_file_holds_by_then() {
        let state = Temp::new("change");
        change(&state.0, |kept| kept.shade = Shade::Light).unwrap();
        let kept = change(&state.0, |kept| kept.colours = Colours::Omarchy).unwrap();
        assert_eq!(
            kept,
            Kept {
                colours: Colours::Omarchy,
                shade: Shade::Light
            }
        );
        assert_eq!(read(&state.0).unwrap(), kept);
    }

    #[test]
    fn a_folder_another_gamme_holds_gives_timed_out_and_changes_nothing() {
        let state = Temp::new("change-held");
        save(&state.0, Kept::default()).unwrap();
        let other = std::fs::File::open(&state.0).unwrap();
        other.lock().unwrap();
        let soon = Duration::from_millis(50);
        let changed = change_within(soon, &state.0, None, |kept| kept.shade = Shade::Light);
        assert_eq!(
            changed.map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert_eq!(read(&state.0).unwrap(), Kept::default());
    }

    #[gpui_kit::test]
    fn a_file_that_cannot_be_read_is_left_by_a_change_but_not_by_the_window_s_control(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let state = Temp::new("change-damaged");
        kit(cx);
        std::fs::create_dir_all(&state.0).unwrap();
        std::fs::write(file(&state.0), "not json").unwrap();
        let changed = change(&state.0, |kept| kept.shade = Shade::Light);
        assert!(changed.is_err(), "it is changed all the same");
        let text = std::fs::read_to_string(file(&state.0)).unwrap();
        assert_eq!(text, "not json");

        let chosen = Kept {
            colours: Colours::Gamme,
            shade: Shade::Light,
        };
        cx.update(|cx| choose(chosen, Some(state.0.clone()), cx));
        cx.run_until_parked();
        assert_eq!(read(&state.0), Ok(chosen));
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let state = Temp::new("change-nowhere");
        // A file stands where the folder should be.
        std::fs::write(&state.0, "").unwrap();
        let changed = change(&state.0.join("gamme"), |_| {});
        let _ = std::fs::remove_file(&state.0);
        assert!(changed.is_err());
    }

    #[gpui_kit::test]
    fn the_desktop_chosen_in_the_window_leaves_the_shade_kept(cx: &mut gpui_kit::TestAppContext) {
        let state = Temp::new("desktop");
        kit(cx);
        // Chosen elsewhere: the window shows the dark one still.
        change(&state.0, |kept| kept.shade = Shade::Light).unwrap();
        let desktop = Kept {
            colours: Colours::Omarchy,
            shade: Shade::Dark,
        };
        let folder = state.0.clone();
        cx.update(|cx| choose(desktop, Some(folder), cx));
        cx.run_until_parked();
        assert_eq!(
            read(&state.0).unwrap(),
            Kept {
                colours: Colours::Omarchy,
                shade: Shade::Light
            }
        );
    }

    #[test]
    fn the_folder_is_0700_and_the_file_0600() {
        let state = Temp::new("modes");
        save(&state.0, Kept::default()).unwrap();
        assert_eq!(mode(&state.0), 0o700);
        assert_eq!(mode(&file(&state.0)), 0o600);
    }

    #[test]
    fn the_kit_is_told_gamme_by_its_theme() {
        let kept = Kept {
            colours: Colours::Gamme,
            shade: Shade::Light,
        };
        assert_eq!(
            kept.appearance(),
            Appearance {
                source: Source::Theme(theme::ID.into()),
                shade: KitShade::Light
            }
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_a_reason_and_a_missing_key_is_its_default() {
        let state = Temp::new("unreadable");
        std::fs::create_dir_all(&state.0).unwrap();
        for text in ["not json", r#"{"colours":"neon"}"#, r#"{"colour":"gamme"}"#] {
            std::fs::write(file(&state.0), text).unwrap();
            let why = read(&state.0).unwrap_err();
            assert!(why.starts_with("appearance.json: "), "{text}: {why}");
        }
        // A key missing is that key's default: the colours here, the shade there.
        std::fs::write(file(&state.0), r#"{"colours":"omarchy"}"#).unwrap();
        assert_eq!(
            read(&state.0).unwrap(),
            Kept {
                colours: Colours::Omarchy,
                shade: Shade::Dark
            }
        );
        std::fs::write(file(&state.0), r#"{"shade":"light"}"#).unwrap();
        assert_eq!(
            read(&state.0).unwrap(),
            Kept {
                colours: Colours::Gamme,
                shade: Shade::Light
            }
        );
    }
}
