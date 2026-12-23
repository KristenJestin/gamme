//! The icons Gamme adds to the kit's: Lucide icons by their file names, embedded here, the kit's
//! own served after them.

use std::borrow::Cow;

use gpui_design_system::{Icon, Icons};
use gpui_kit::{AssetSource, Result, SharedString};

pub const DOWNLOAD: Icon = Icon::Lucide("download");
pub const MUSIC: Icon = Icon::Lucide("music");
pub const PAUSE: Icon = Icon::Lucide("pause");
pub const SKIP_BACK: Icon = Icon::Lucide("skip-back");
pub const SKIP_FORWARD: Icon = Icon::Lucide("skip-forward");
pub const STAR: Icon = Icon::Lucide("star");
pub const STAR_FILL: Icon = Icon::Lucide("star-fill");
pub const TROPHY: Icon = Icon::Lucide("trophy");
pub const TARGET: Icon = Icon::Lucide("target");
pub const FLAME: Icon = Icon::Lucide("flame");
pub const TODAY: Icon = Icon::Lucide("calendar-check");
pub const REPEAT: Icon = Icon::Lucide("repeat");
pub const LADDER: Icon = Icon::Lucide("list-ordered");
pub const UPDATE: Icon = Icon::Lucide("circle-arrow-down");
pub const HELP: Icon = Icon::Lucide("circle-question-mark");
pub const KEYBOARD: Icon = Icon::Lucide("keyboard-music");
pub const PLUG: Icon = Icon::Lucide("plug");
pub const DOWN: Icon = Icon::Lucide("chevron-down");
pub const LISTEN: Icon = Icon::Lucide("headphones");
pub const OPTIONS: Icon = Icon::Lucide("sliders-horizontal");
pub const GUIDE: Icon = Icon::Lucide("eye");
pub const HAND: Icon = Icon::Lucide("hand");
pub const LIGHT: Icon = Icon::Lucide("sparkles");
pub const SHOW: Icon = Icon::Lucide("book-open");

gpui_kit::assets::icon_assets!(
    Lucide,
    [
        Download,
        Music,
        Pause,
        SkipBack,
        SkipForward,
        Star,
        StarFill,
        Trophy,
        Target,
        Flame,
        CalendarCheck,
        Repeat,
        ListOrdered,
        CircleArrowDown,
        CircleQuestionMark,
        KeyboardMusic,
        Plug,
        ChevronDown,
        Headphones,
        SlidersHorizontal,
        Eye,
        Hand,
        Sparkles,
        BookOpen
    ]
);

/// Gamme's icons, then the kit's.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Lucide.load(path)? {
            Some(found) => Ok(Some(found)),
            None => Icons.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Icons.list(path)?;
        paths.extend(Lucide.list(path)?);
        Ok(paths)
    }
}
