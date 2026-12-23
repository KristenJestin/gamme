//! What updating looks like (`updates.rs`), from the kit's components: the dialog the main screen's
//! button opens, and the settings' rows about versions. Neither opens by itself. The main screen has one
//! line of it: a channel lost by the update before this start.

use std::time::{SystemTime, UNIX_EPOCH};

use gpui_design_system::{Button, Icon, Modal, Type as _, icon, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::doc_page::{Row, switch};
use crate::progress_bar::ProgressBar;
use crate::shelf_view::ago;
use crate::updates::{State, Updates, mib};

/// A click that does `act` on the updates.
fn on(
    updates: &Entity<Updates>,
    act: impl Fn(&mut Updates, &mut Context<Updates>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let updates = updates.clone();
    move |_, _, cx| updates.update(cx, |updates, cx| act(updates, cx))
}

/// A sentence with an id, so that it is found by its words.
fn line(id: &'static str, words: String) -> impl IntoElement {
    div()
        .id(id)
        .aria_label(SharedString::from(words.clone()))
        .min_w_0()
        .child(words)
        .test_support()
}

fn warned(id: &'static str, words: String, colour: Hsla) -> Div {
    div()
        .flex()
        .gap(space::SM)
        .child(icon(Icon::Warning).mt(px(3.)).text_color(colour))
        .child(line(id, words))
}

/// What went wrong, if anything did: a failure, its icon in the failure's colour, or what an update
/// that worked could not keep, which must not look like one.
fn wrong(failure: &'static str, warning: &'static str, updates: &Updates, cx: &App) -> Option<Div> {
    let p = palette(cx);
    match updates.failure() {
        Some(why) => Some(warned(failure, why, p.fail)),
        None => updates
            .warning()
            .map(|words| warned(warning, words.into(), p.mute)),
    }
}

/// On the main screen, what the update before this start could not keep.
pub fn lost_before(updates: &Updates, cx: &App) -> Option<Div> {
    let p = palette(cx);
    updates.lost_before().map(|words| {
        warned("home-channel-lost", words.into(), p.mute)
            .ui_text()
            .text_color(p.mute)
    })
}

fn bar(id: &'static str, updates: &Updates) -> Option<ProgressBar> {
    let share = updates.share()?;
    Some(ProgressBar::new(id, "The download", share))
}

/// What is new in the build found, and what can be done with it.
pub fn dialog(
    updates: &Entity<Updates>,
    open: bool,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Modal {
    let p = palette(cx);
    let it = updates.read(cx);
    let (version, notes, size) = match it.state() {
        State::Available(offer) | State::Downloading(offer) => {
            (offer.version.to_string(), offer.notes.clone(), offer.size)
        }
        State::Ready { version, notes } => (version.clone(), notes.clone(), None),
        State::Nothing | State::Older(_) => (String::new(), Vec::new(), None),
    };
    let shown = !version.is_empty();
    let ready = matches!(it.state(), State::Ready { .. });
    let title = if ready {
        format!("Gamme {version} is ready")
    } else {
        format!("Gamme {version} is available")
    };
    let mut sentence = it
        .here()
        .map(|here| format!("You have {}.", here.version()))
        .unwrap_or_default();
    if ready {
        sentence.push_str(" The new version is applied the next time Gamme starts.");
    } else if let Some(size) = size {
        sentence.push_str(&format!(" The download is {} MiB.", mib(size)));
    }
    let notes = if notes.is_empty() {
        div()
            .text_color(p.mute)
            .child(line("update-no-notes", "No notes for this version.".into()))
    } else {
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(div().semibold().child("What's new"))
            .children(notes.into_iter().map(|note| {
                div()
                    .flex()
                    .gap(space::SM)
                    .child(
                        div()
                            .flex_none()
                            .mt(px(8.))
                            .size(px(4.))
                            .rounded_full()
                            .bg(p.faint),
                    )
                    .child(div().flex_1().min_w_0().child(note))
            }))
    };
    let below = match it.state() {
        State::Downloading(_) => Some(
            div()
                .flex()
                .flex_col()
                .gap(space::SM)
                .text_color(p.mute)
                .children(bar("update-bar", it))
                .child(line(
                    "update-progress",
                    format!("Downloading: {}", it.progress()),
                )),
        ),
        _ => wrong("update-failure", "update-channel-lost", it, cx),
    };
    let action = match it.state() {
        State::Downloading(_) => Button::secondary("update-cancel", "Cancel download")
            .on_click(on(updates, |updates, _| updates.cancel())),
        State::Ready { .. } => Button::primary("update-restart", "Restart now")
            .disabled(!it.can_restart())
            .on_click(on(updates, Updates::restart)),
        _ => Button::primary(
            "update-download",
            if it.failure().is_some() {
                "Try again"
            } else {
                "Download"
            },
        )
        .on_click(on(updates, Updates::download)),
    };
    Modal::new("update", title)
        .sentence(sentence)
        .cancel_label("Close")
        .takes_focus()
        .open(open && shown)
        .on_close(on_close)
        .child(notes)
        .when_some(below, |modal, below| {
            modal.kept(div().pt(space::MD).child(below))
        })
        .action(action)
}

/// The settings' rows: the version that runs and what there is to install, whether new ones are taken
/// early (the beta channel), and whether they are looked for. `on_checks` keeps that last choice;
/// `can_choose` is false until the settings are read.
pub fn rows(
    updates: &Entity<Updates>,
    can_choose: bool,
    on_checks: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Vec<Row> {
    let p = palette(cx);
    let it = updates.read(cx);
    // A test's build has a version of its own.
    let number = it.here().map_or_else(
        || env!("GAMME_VERSION_NUMBER").to_owned(),
        |here| here.version().to_string(),
    );
    let version = |words: String| Row::new("settings-version", format!("Version {number}"), words);

    let Some(here) = it.here().filter(|here| !here.is_local()) else {
        let why = if it.here().is_some() {
            "Built on this computer, so it is not updated from here. To replace it with a published \
             version, run gamme update in a terminal."
        } else {
            "Gamme cannot tell where it is installed, so it is not updated from here."
        };
        return vec![version(why.to_owned())];
    };

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (words, action) = match it.state() {
        State::Available(offer) => (
            match offer.size {
                Some(size) => format!("Gamme {} is available ({} MiB).", offer.version, mib(size)),
                None => format!("Gamme {} is available.", offer.version),
            },
            Some(
                Button::secondary(
                    "settings-version-download",
                    if it.failure().is_some() {
                        "Try again"
                    } else {
                        "Download"
                    },
                )
                .on_click(on(updates, Updates::download)),
            ),
        ),
        State::Downloading(offer) => (
            format!("Downloading {}: {}", offer.version, it.progress()),
            Some(
                Button::quiet("settings-version-cancel", "Cancel")
                    .on_click(on(updates, |updates, _| updates.cancel())),
            ),
        ),
        State::Ready { version, .. } => (
            format!("Gamme {version} is ready: it is used the next time Gamme starts."),
            Some(
                Button::secondary("settings-version-restart", "Restart now")
                    .disabled(!it.can_restart())
                    .on_click(on(updates, Updates::restart)),
            ),
        ),
        State::Nothing | State::Older(_) => (it.standing(|at| ago(now, at)), None),
    };
    let check = (!it.is_busy()).then(|| {
        let button = match action {
            Some(_) => Button::quiet("settings-version-check", "Check now"),
            None => Button::secondary("settings-version-check", "Check now"),
        };
        button
            .disabled(it.checking())
            .on_click(on(updates, Updates::check))
    });
    let wrong = wrong(
        "settings-version-failure",
        "settings-version-channel-lost",
        it,
        cx,
    );
    let version = check
        .into_iter()
        .chain(action)
        .fold(version(words), Row::control);
    let version = bar("settings-version-bar", it)
        .into_iter()
        .fold(version, Row::below);
    let version = wrong
        .map(|wrong| wrong.ui_text().text_color(p.mute))
        .into_iter()
        .fold(version, Row::below);

    let followed = it
        .following()
        .map_or(here.channel(), |following| following.channel.as_str());
    let early = if followed == "alpha" {
        let follow = |id: &'static str, label: &'static str, channel: &'static str| {
            Button::secondary(id, label)
                .disabled(!it.can_choose())
                .on_click(on(updates, move |updates, cx| updates.follow(channel, cx)))
        };
        Row::new(
            "settings-early",
            "A trial of one change",
            "This version follows one change being made. Leave it for the tested versions, or the \
             early ones.",
        )
        .control(follow("settings-version-stable", "Tested", "stable"))
        .control(follow("settings-version-beta", "Early", "beta"))
    } else {
        let held = updates.clone();
        Row::new(
            "settings-early",
            "Try new things early",
            "New versions arrive sooner, and are less tested.",
        )
        .control(switch(
            "settings-version-channel",
            followed == "beta",
            !it.can_choose(),
            move |early, _, cx| {
                let channel = if early { "beta" } else { "stable" };
                held.update(cx, |updates, cx| updates.follow(channel, cx));
            },
        ))
    };
    let checks = Row::new(
        "settings-checks",
        "Look for new versions",
        "When Gamme starts, then every 6 hours, never while you play. Nothing is downloaded without a \
         click.",
    )
    .control(switch(
        "settings-version-checks",
        it.checks(),
        !can_choose,
        on_checks,
    ));
    vec![version, early, checks]
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::Identity;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, VisualTestContext, Window, div, px, size,
    };

    use super::{dialog, rows};
    use crate::update::testing::Fake;
    use crate::updates::Updates;

    /// The rows and the dialog, open, without the pages that hold them.
    struct Shown {
        updates: Entity<Updates>,
        open: bool,
    }

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .children(rows(&self.updates, true, |_, _, _| {}, cx))
                .child(dialog(&self.updates, self.open, |_, _| {}, cx))
        }
    }

    fn shown<'a>(
        fake: &Fake,
        open: bool,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Updates>, &'a mut VisualTestContext) {
        cx.update(|cx| gpui_design_system::init(Identity::new("Gamme"), cx));
        let (here, config) = (fake.here(), fake.config());
        let updates = cx.new(|cx| Updates::new(Some(here), Some(config), false, cx));
        let held = updates.clone();
        let (_, cx) = cx.add_window_view(move |_, cx| {
            cx.observe(&held, |_, _, cx| cx.notify()).detach();
            Shown {
                updates: held,
                open,
            }
        });
        cx.simulate_resize(size(px(900.), px(900.)));
        cx.run_until_parked();
        (updates, cx)
    }

    fn says(cx: &mut VisualTestContext, words: &str) -> bool {
        cx.update(|window, _| window.try_find_by_label(words).is_some())
    }

    fn times_said(cx: &mut VisualTestContext, words: &str) -> usize {
        cx.update(|window, _| window.find_all_by_label(words).len())
    }

    fn there(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.update(|window, cx| window.click(id, cx));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_dialog_leads_from_the_download_to_the_restart(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.4.0", "- Slow a loop down. (#7)");
        let (_, cx) = shown(&fake, true, cx);
        assert!(says(cx, "Gamme 0.4.0 is available"));
        click(cx, "update-download");
        assert_eq!(fake.installed(), "0.4.0");
        assert!(says(cx, "Gamme 0.4.0 is ready"));
        assert!(there(cx, "update-restart"));
    }

    const BETA_LOST: &str = "The update worked, but “Try new things early” was not kept: turn it \
                             on again in Settings after the restart.";

    #[gpui_kit::test]
    fn a_channel_lost_by_an_update_is_said_and_the_update_is_ready(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.keep_no_channel();
        let (_, cx) = shown(&fake, true, cx);
        assert!(!says(cx, BETA_LOST));
        click(cx, "update-download");
        assert_eq!(fake.installed(), "0.4.0");
        assert!(says(cx, "Gamme 0.4.0 is ready"));
        assert!(there(cx, "update-restart"));
        assert!(!there(cx, "update-failure"), "the update did not fail");
        // In Settings too: an update asked from there never shows the dialog.
        assert_eq!(times_said(cx, BETA_LOST), 2);
        // Not beside a build that does not start: it did not work.
        fake.break_installed("a library is missing");
        click(cx, "update-restart");
        assert!(there(cx, "update-failure"));
        assert_eq!(times_said(cx, BETA_LOST), 0);
    }

    #[gpui_kit::test]
    fn a_channel_kept_by_an_update_is_not_said_lost(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        let (_, cx) = shown(&fake, true, cx);
        click(cx, "update-download");
        assert!(says(cx, "Gamme 0.4.0 is ready"));
        assert!(!says(cx, BETA_LOST));
    }

    #[gpui_kit::test]
    fn a_channel_kept_before_an_update_is_not_said_lost(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.here().follow("beta").unwrap();
        // It cannot be written again, but it is there.
        fake.keep_no_channel();
        let (_, cx) = shown(&fake, true, cx);
        click(cx, "update-download");
        assert!(says(cx, "Gamme 0.4.0 is ready"));
        assert!(!says(cx, BETA_LOST));
    }

    #[gpui_kit::test]
    fn the_dialog_is_not_there_without_anything_to_install(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0", "stable", "main");
        fake.release("0.4.0", "");
        let (_, cx) = shown(&fake, true, cx);
        assert!(!there(cx, "update-download"));
    }

    #[gpui_kit::test]
    fn an_alpha_can_leave_its_branch_and_shows_no_switch(cx: &mut TestAppContext) {
        let fake = Fake::new("0.4.0-alpha.feat-x.3", "alpha", "feat/x");
        fake.release("0.4.0-alpha.feat-x.3", "");
        fake.release("0.3.0", "");
        let (updates, cx) = shown(&fake, false, cx);
        assert!(!there(cx, "settings-version-channel"));
        click(cx, "settings-version-stable");
        assert!(there(cx, "settings-version-channel"));
        updates.read_with(cx, |updates, _| {
            assert_eq!(updates.following().unwrap().channel, "stable");
        });
        assert!(says(
            cx,
            "Newer than the last tested version, 0.3.0: it stays until a newer one is out."
        ));
    }

    #[gpui_kit::test]
    fn a_local_build_shows_its_version_and_nothing_to_choose(cx: &mut TestAppContext) {
        let fake = Fake::new("0.1.0", "local", "");
        let (_, cx) = shown(&fake, false, cx);
        assert!(says(cx, "Version 0.1.0"));
        for id in [
            "settings-version-check",
            "settings-version-channel",
            "settings-version-checks",
            "settings-version-download",
        ] {
            assert!(!there(cx, id), "{id}");
        }
    }
}
