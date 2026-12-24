//! Moments as the command line takes and says them (`docs/cli.md`), in ms since the epoch: a date and a
//! time where the computer is, unless they say how far they are from UTC.

use crate::daily;

const DAY: i64 = 24 * 60 * 60;

/// Fewer than this, in ms (March 1973), a whole number is no moment but a date typed without its `-`.
const FIRST: u64 = 100_000_000_000;

/// A date (`2026-01-31`, its first moment), a date and a time (`2026-01-31T18:05`, the seconds and
/// `Z` or `+01:00` after it if any), or ms since the epoch, as the commands' JSON gives them.
pub fn parse(text: &str) -> Option<u64> {
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().ok().filter(|ms| *ms >= FIRST);
    }
    let (date, rest) = text.split_at_checked(10)?;
    let days = daily::days_to(date)?;
    let (ms, ahead) = match rest.strip_prefix(['T', 't', ' ']) {
        None if rest.is_empty() => (0, None),
        None => return None,
        Some(rest) => {
            let (time, ahead) = zone(rest)?;
            (clock(time)?, ahead)
        }
    };
    let at = days * DAY + ms.div_euclid(1_000);
    let ahead = ahead.unwrap_or_else(|| daily::ahead(at - daily::ahead(at)));
    u64::try_from((at - ahead) * 1_000 + ms.rem_euclid(1_000)).ok()
}

/// A time apart from how far ahead of UTC it is, in seconds, when it says so.
fn zone(text: &str) -> Option<(&str, Option<i64>)> {
    if let Some(time) = text.strip_suffix(['Z', 'z']) {
        return Some((time, Some(0)));
    }
    let Some(at) = text.rfind(['+', '-']) else {
        return Some((text, None));
    };
    let (hours, minutes) = text[at + 1..].split_once(':')?;
    let ahead = two(hours, 23)? * 3_600 + two(minutes, 59)? * 60;
    let ahead = if text[at..].starts_with('-') {
        -ahead
    } else {
        ahead
    };
    Some((&text[..at], Some(ahead)))
}

/// The ms since midnight of `18:05`, `18:05:09` or `18:05:09.250`.
fn clock(text: &str) -> Option<i64> {
    let (time, part) = match text.split_once('.') {
        Some((time, part)) => (time, Some(part)),
        None => (text, None),
    };
    let mut parts = time.split(':');
    let (hours, minutes) = (two(parts.next()?, 23)?, two(parts.next()?, 59)?);
    let seconds = parts.next();
    if parts.next().is_some() || (part.is_some() && seconds.is_none()) {
        return None;
    }
    let seconds = seconds.map_or(Some(0), |seconds| two(seconds, 59))?;
    let ms = match part {
        None => 0,
        Some(part) if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) => return None,
        Some(part) => format!("{part:0<3}")[..3].parse().ok()?,
    };
    Some(((hours * 60 + minutes) * 60 + seconds) * 1_000 + ms)
}

/// A number of two digits, `most` at most.
fn two(text: &str, most: i64) -> Option<i64> {
    let digits = text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit());
    let number: i64 = digits.then(|| text.parse().ok())??;
    (number <= most).then_some(number)
}

/// "2026-01-31 18:05", where the computer is.
pub fn shown(ms: u64) -> String {
    let at = (ms / 1_000) as i64;
    let at = at + daily::ahead(at);
    let minutes = at.rem_euclid(DAY) / 60;
    let date = daily::date(at.div_euclid(DAY));
    format!("{date} {:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-01-01T00:00:00Z.
    const NEW_YEAR: u64 = 1_767_225_600_000;

    #[test]
    fn a_moment_is_read_as_it_may_be_written() {
        let hour = 3_600_000;
        for (text, ms) in [
            ("2026-01-01T00:00Z", NEW_YEAR),
            ("2026-01-01t02:00:00+02:00", NEW_YEAR),
            ("2025-12-31T22:30:00-01:30", NEW_YEAR),
            ("2026-01-01T01:00:09.25Z", NEW_YEAR + hour + 9_250),
            ("2026-01-01 01:00:09.123456Z", NEW_YEAR + hour + 9_123),
            ("1767225600000", NEW_YEAR),
        ] {
            assert_eq!(parse(text), Some(ms), "{text}");
        }
        // Where the computer is, the first moment of a day is one it shows so.
        let day = parse("2026-01-01").unwrap();
        assert_eq!(shown(day), "2026-01-01 00:00");
        assert_eq!(parse("2026-01-01T00:00"), Some(day));
    }

    #[test]
    fn what_is_no_moment_is_refused() {
        for text in [
            "",
            "yesterday",
            "20260101",
            "2026-1-1",
            "2026-02-30",
            "2026-01-01T",
            "2026-01-01T24:00",
            "2026-01-01T10",
            "2026-01-01T10:00:00.",
            "2026-01-01T10:00.5",
            "2026-01-01T10:00+1",
            "2026-01-01x10:00",
            "2026-01-0é",
            "99999999999999999999999",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_moment_beyond_any_date_is_shown_without_harm() {
        assert!(!shown(u64::MAX).is_empty());
    }
}
