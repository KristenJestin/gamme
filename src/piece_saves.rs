//! What is kept of a piece while it is played or set, as it is written off the main thread: the saves on
//! their way, which outlive the page that asked for them ([`OnTheirWay`]), and what is said of one that
//! failed, with what the player can do about it ([`Unsaved`]).
//!
//! The play screen (`play_screen.rs`) says it itself, and tries again; the page of a piece
//! (`piece_page.rs`) in a toast ([`keep_given`]).

use std::io;

use gpui_design_system::{Toast, toast};
use gpui_kit::*;

use crate::last_writes;
use crate::library::{self, Library, Piece};
use crate::repositories::{self, Needs};

/// What of the player's could not be saved, for the screen to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    Run,
    Step,
    Hands,
    Practice,
    /// When the piece was last played.
    Played,
    /// The best result on the notes learned one by one.
    WarmUp,
}

impl Unsaved {
    /// How many there are.
    pub const COUNT: usize = 6;

    /// What was not saved, and what the player can do about `error`; `anew` for a piece to be put
    /// back.
    pub fn said(self, error: &io::Error, anew: &Anew) -> String {
        let (what, again) = match self {
            Unsaved::Run => ("This run was not saved", "play it again"),
            // It is saved with the next one; a piece opened again stands at it.
            Unsaved::Step => ("This step is not saved yet", "go on"),
            Unsaved::Hands => ("These hands were not saved", "change one again"),
            Unsaved::Practice => ("This practice choice was not saved", "choose again"),
            Unsaved::Played => ("The last time played was not saved", "play it again"),
            // As a step: with the next one.
            Unsaved::WarmUp => ("The notes you found are not saved yet", "learn them again"),
        };
        self.sentence(what, again, error, anew)
    }

    /// [`Unsaved::said`], once the piece is left: no next step saves the one that failed.
    pub fn said_once_left(self, error: &io::Error, anew: &Anew) -> String {
        match self {
            Unsaved::Step => self.sentence("This step was not saved", "play it again", error, anew),
            Unsaved::WarmUp => {
                let what = "The notes you found were not saved";
                self.sentence(what, "learn them again", error, anew)
            }
            _ => self.said(error, anew),
        }
    }

    fn sentence(self, what: &str, again: &str, error: &io::Error, anew: &Anew) -> String {
        // The piece's metadata has them, its progress file the rest.
        let in_library = matches!(self, Unsaved::Hands | Unsaved::Practice);
        // The system has errors of these kinds too, which say something else.
        let ours = error.raw_os_error().is_none();
        let damaged = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<library::Damaged>());
        let gone = error.kind() == io::ErrorKind::NotFound && ours && in_library;
        // Nothing of it comes back: what is lost goes without saying.
        if matches!(anew, Anew::Unlisted | Anew::NewPiece) && (damaged.is_some() || gone) {
            return format!("{what}: {}.", anew.then(None));
        }
        if let Some(library::Damaged { lost, .. }) = damaged
            && !lost.is_empty()
        {
            let lost = lost.join(" and ");
            return format!("{what}: {}; its {lost} may be lost.", anew.then(None));
        }
        let first = match error.kind() {
            io::ErrorKind::TimedOut if ours => "close the other Gamme window",
            io::ErrorKind::Unsupported if ours => "update Gamme",
            io::ErrorKind::InvalidData if damaged.is_some() => {
                return format!("{what}: {}.", anew.then(Some(again)));
            }
            io::ErrorKind::NotFound if gone => {
                let anew = anew.then(None);
                return format!("{what}: {anew}; its hands and practice are lost.");
            }
            io::ErrorKind::InvalidData if ours => {
                return format!("{what}: this piece's progress file is damaged.");
            }
            // Full, read-only, another user's, failing.
            _ => "check your disk",
        };
        format!("{what}: {first}, then {again}.")
    }
}

/// How a piece whose file in the library is damaged or gone comes back: it then takes back what can
/// still be read of that file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anew {
    /// The player imported it.
    Add,
    /// It comes from a repository, with what it needs first.
    Download(Needs),
    /// Its repository no longer lists it: it does not come back, and its file makes another piece.
    Unlisted,
    /// The same, but its repository has that file under another id.
    NewPiece,
}

impl Anew {
    /// The most characters of a repository's name that are said: a list may give it 80, and what is
    /// to be done after it has to be read in a narrow window too. An address in its place, one word,
    /// is said whole: it is all there is to add the repository back with.
    pub const NAME: usize = 32;

    /// Blocking.
    pub fn of(library: &Library, piece: &Piece) -> Self {
        let Some(source) = &piece.source else {
            return Self::Add;
        };
        match repositories::needs(library, source) {
            // The player had imported that very file first: added again, it is this piece.
            Needs::Listing | Needs::NewPiece if piece.id == library::id_of(&source.sha256) => {
                Self::Add
            }
            Needs::Listing => Self::Unlisted,
            Needs::NewPiece => Self::NewPiece,
            needs => Self::Download(needs),
        }
    }

    /// What the player does, in order, and `last` after it.
    fn then(&self, last: Option<&str>) -> String {
        let first = match self {
            Self::Download(Needs::Repository(Some(name))) => {
                let most = match name.contains(' ') {
                    true => Self::NAME,
                    false => usize::MAX,
                };
                let mut said: String = name.chars().take(most).collect();
                if said.len() < name.len() {
                    said.truncate(said.trim_end().len());
                    said.push('…');
                }
                Some(format!("add the repository “{said}” back"))
            }
            Self::Download(Needs::Repository(None)) => Some("add its repository back".to_owned()),
            Self::Download(_) | Self::Add | Self::Unlisted | Self::NewPiece => None,
        };
        let piece = match self {
            Self::Add => "add this piece again",
            Self::Download(_) => "download this piece again",
            Self::Unlisted => {
                "this piece's repository no longer lists it; if you have its file, add it as a new \
                 piece"
            }
            Self::NewPiece => {
                "this piece's repository now lists it as another one; download it as a new piece"
            }
        };
        match (first, last) {
            (None, None) => piece.to_owned(),
            (None, Some(last)) => format!("{piece}, then {last}"),
            (Some(first), None) => format!("{first}, then {piece}"),
            (Some(first), Some(last)) => format!("{first}, {piece}, then {last}"),
        }
    }
}

/// What a save came to, with its number: of two of a kind, the one of the higher number wrote the
/// later choice. None when another save took what this one had to write, and says how it went.
pub type Written<T> = Option<(u64, io::Result<T>)>;

/// The saves on their way, each with its piece's id, closed once written, whatever came of it: they
/// outlive the screen that asked for them, and the piece opened again meanwhile has them for its own.
#[derive(Default)]
pub struct OnTheirWay(pub Vec<(String, Unsaved, async_channel::Receiver<()>)>);

impl Global for OnTheirWay {}

impl OnTheirWay {
    /// A save of `what`, of the piece `id`, is asked for: it holds the first of what this gives until it is
    /// written, whatever comes of it, which closes the other.
    pub fn sets_out(
        id: String,
        what: Unsaved,
        cx: &mut App,
    ) -> (async_channel::Sender<()>, async_channel::Receiver<()>) {
        let (writing, over) = async_channel::bounded::<()>(1);
        let saves = &mut cx.default_global::<Self>().0;
        saves.retain(|(_, _, over)| !over.is_closed());
        saves.push((id, what, over.clone()));
        (writing, over)
    }
}

/// Has `keep` write what the library was given last of `piece`, off the main thread: its hands or its
/// setting, as `what` says. The app quitting waits for it, and a failure is a toast: the page that asked
/// may be gone.
pub fn keep_given(
    library: &Library,
    piece: &Piece,
    what: Unsaved,
    keep: fn(&Library, &str) -> io::Result<bool>,
    cx: &mut App,
) {
    let (writing, over) = OnTheirWay::sets_out(piece.id.clone(), what, cx);
    let quit = cx.on_app_quit(move |_| {
        let over = over.clone();
        async move {
            over.recv().await.ok();
        }
    });
    let title = piece.title.clone();
    let (library, piece) = (library.clone(), piece.clone());
    let write = async move {
        let _writing = writing;
        keep(&library, &piece.id).map_err(|error| {
            eprintln!("gamme: {what:?} not saved: {error}");
            what.said_once_left(&error, &Anew::of(&library, &piece))
        })
    };
    let written = last_writes::spawn(write, cx);
    cx.spawn(async move |cx| {
        let _quit = quit;
        if let Ok(Err(said)) = written.recv().await {
            cx.update(|cx| {
                let failure = Toast::failure("Not saved: ").quoted_title(&title);
                toast(failure.detail(said), cx);
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::Anew;
    use crate::repositories::Needs;

    /// A repository whose list takes Gamme's name is named by its address, which is all there is to
    /// add it back with.
    #[test]
    fn a_repository_named_by_its_address_is_said_whole() {
        let address = "scores.example.org/someone/piano-studies/pieces";
        let anew = Anew::Download(Needs::Repository(Some(address.into())));
        let said = anew.then(None);
        assert!(said.contains(&format!("“{address}”")), "{said}");
    }
}
