//! A repository of pieces as it is published (`docs/repositories.md`), pure: its address, and the
//! list of its pieces, read from bytes that are never trusted. A list is taken whole or refused
//! whole, with a sentence that says what is wrong for whoever publishes it.

use std::collections::HashSet;
use std::net::IpAddr;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;
use unicode_security::skeleton;
use url::{Host, Url};

use crate::{piece_file, web};

/// The list's file, under the repository's address. A format this version cannot read goes under
/// another name, so that this one stays as it is for the versions that read it.
pub const LIST: &str = "pieces-1.json";

/// The format in that file.
const FORMAT: u64 = 1;

/// The most a list may weigh.
pub const MAX_LIST: u64 = 1024 * 1024;

/// The most pieces a list may hold.
pub const MAX_PIECES: usize = 1_000;

/// The most one piece's file may weigh.
pub const MAX_PIECE: u64 = 8 * 1024 * 1024;

/// The most all the files of a repository may weigh.
const MAX_ALL: u64 = 512 * 1024 * 1024;

/// How many levels there are (`docs/pdmx.md`, section 3).
pub const LEVELS: u8 = 5;

/// Where a repository is: an `https` address that ends with a `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address(Url);

/// Why what was typed is not an address of a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressError {
    Empty,
    NotHttps,
    Local,
    NotAnAddress,
}

impl std::fmt::Display for AddressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "Type the address of a repository first.",
            Self::NotHttps => "The address must start with https://.",
            Self::Local => "This address is on a private network: Gamme does not read it.",
            Self::NotAnAddress => "This is not the address of a repository.",
        })
    }
}

impl Address {
    /// What the player typed: with or without its `https://`, its last `/` and its list's name.
    pub fn parse(typed: &str) -> Result<Self, AddressError> {
        let typed = typed.trim();
        if typed.is_empty() {
            return Err(AddressError::Empty);
        }
        if typed.len() > 500 {
            return Err(AddressError::NotAnAddress);
        }
        let url = match typed.contains("://") {
            true => Url::parse(typed),
            false => Url::parse(&format!("https://{typed}")),
        };
        let mut url = url.map_err(|_| AddressError::NotAnAddress)?;
        if url.scheme() != "https" {
            return Err(AddressError::NotHttps);
        }
        let local = match url.host() {
            Some(Host::Ipv4(ip)) => !web::is_public(IpAddr::V4(ip)),
            Some(Host::Ipv6(ip)) => !web::is_public(IpAddr::V6(ip)),
            Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
            None => return Err(AddressError::NotAnAddress),
        };
        if local {
            return Err(AddressError::Local);
        }
        if url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(AddressError::NotAnAddress);
        }
        let path = url.path();
        let path = path.strip_suffix(LIST).unwrap_or(path);
        let path = format!("{}/", path.trim_end_matches('/'));
        url.set_path(&path);
        Ok(Self(url))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// As a row shows it: without its `https://` and its last `/`.
    pub fn short(&self) -> &str {
        let text = self.0.as_str();
        let text = text.strip_prefix("https://").unwrap_or(text);
        text.strip_suffix('/').unwrap_or(text)
    }

    /// The address of a file under this one. `path` is a [`file_path`], or the list's name.
    pub fn file(&self, path: &str) -> Url {
        let mut url = self.0.clone();
        url.set_path(&format!("{}{path}", self.0.path()));
        url
    }
}

/// One piece of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What names the piece in its repository, whatever becomes of its file and its title.
    pub key: String,
    pub title: String,
    pub composer: Option<String>,
    /// 1 to [`LEVELS`]; none when its repository gives none.
    pub level: Option<u8>,
    /// Where the score comes from, in the repository's words.
    pub source: String,
    pub licence: String,
    /// Its file, under the repository's address.
    pub file: String,
    pub bytes: u64,
    /// The sum of its file, in 64 hex digits.
    pub sha256: String,
}

/// A repository's list, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub name: String,
    pub description: Option<String>,
    /// Whom the pieces are owed to, when the repository says it for all of them.
    pub credit: Option<String>,
    /// In the order of the list.
    pub pieces: Vec<Entry>,
}

#[derive(Deserialize)]
struct RawList {
    format: u64,
    name: String,
    description: Option<String>,
    credit: Option<String>,
    pieces: Vec<RawEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: String,
    title: String,
    composer: Option<String>,
    level: Option<u8>,
    source: String,
    licence: String,
    file: String,
    bytes: u64,
    sha256: String,
}

/// A text from outside as the window can show it ([`piece_file::shown`]); the error is what is
/// wrong with it.
fn words(text: &str, most: usize) -> Result<String, &'static str> {
    let shown = piece_file::shown(text);
    match shown.chars().count() {
        0 => Err("is empty"),
        count if count > most => Err("is too long"),
        _ => Ok(shown),
    }
}

/// “Gamme”, and the words that add nothing of its own to a name that has it: whose it is, or what
/// any repository is. Not “for”: “Pieces for Gamme” is an honest name.
const SAYS_NOTHING: [&str; 27] = [
    "gamme's",
    "gamme",
    "the",
    "own",
    "by",
    "from",
    "of",
    "pieces",
    "piece",
    "scores",
    "score",
    "music",
    "piano",
    "library",
    "repository",
    "repo",
    "collection",
    "list",
    "app",
    "team",
    "project",
    "original",
    "official",
    "officiel",
    "officielle",
    "verified",
    "certified",
];

/// How the words start that say a thing is Gamme's own, in a few languages.
const CLAIMS: [&str; 6] = ["offici", "ofici", "offizi", "uffici", "verifi", "certifie"];

/// Whether `text`, read by [`as_read`], is made of [`SAYS_NOTHING`]'s words only, one after the other.
fn says_nothing(text: &str) -> bool {
    text.is_empty()
        || SAYS_NOTHING.iter().any(|word| {
            text.strip_prefix(alike(word).as_str())
                .is_some_and(says_nothing)
        })
}

/// Whether `name` passes for one of Gamme's own names, which no other repository may take. With
/// the word “Gamme” in it, it does when:
///
/// - the rest is only words that say nothing of its own ([`SAYS_NOTHING`]), or there is no rest;
/// - or it says that it is Gamme's: “Gamme's”, “official” and the like ([`CLAIMS`]).
///
/// Any other name keeps the word: “gamme” is French for a scale, and “Gamme majeure” or “Gammes”
/// (its plural) are honest.
///
/// It is read whatever its case, its spaces, its punctuation and what does not show in it, and with
/// the characters that look like those letters: those of Unicode's own table (UTS #39), and a few
/// it leaves out ([`small_letter`]). No table of these is whole. A symbol may be there for the
/// letters it looks like or beside them (“Gamme™”): the name is read both ways.
pub fn is_gammes(name: &str) -> bool {
    [true, false]
        .into_iter()
        .any(|symbols| passes_for_gammes(&as_read(name, symbols)))
}

/// [`is_gammes`], of a name as it is read.
fn passes_for_gammes(read: &str) -> bool {
    let words: Vec<_> = read
        .split(' ')
        .map(|word| word.trim_matches('\''))
        .collect();
    // Its spaces are put anywhere, or nowhere.
    let whole = words.concat();
    if matches!(whole.replace('\'', "").as_str(), "gamme" | "gammespieces") {
        return true;
    }
    let claims = |word: &str| {
        CLAIMS
            .iter()
            .any(|claim| word.starts_with(alike(claim).as_str()))
    };
    let named = words.contains(&"gamme");
    // “GammeOfficial”, “OfficialGamme”, whatever comes beside.
    let glued = |word: &&str| {
        word.strip_prefix("gamme").is_some_and(claims) || (word.ends_with("gamme") && claims(word))
    };
    words.contains(&"gamme's")
        || words.iter().any(glued)
        || (named && words.iter().any(|word| claims(word)))
        || (whole.contains("gamme") && says_nothing(&whole))
}

/// A name as the eye reads it ([`alike`]): its words apart, its apostrophes kept, and its symbols
/// the letters they look like (`symbols`) or spaces.
fn as_read(name: &str, symbols: bool) -> String {
    let mut name = piece_file::shown(name);
    // “TM” and “SM” in raised letters: the mark, letter by letter.
    for first in ['\u{1d40}', '\u{1d57}', '\u{2e2}'] {
        for m in ['\u{1d39}', '\u{1d50}'] {
            name = name.replace(&format!("{first}{m}"), "\u{2122}");
        }
    }
    let letters: String = name
        .chars()
        .filter(|c| !piece_file::is_unseen(*c) && !is_combining_mark(*c))
        .map(|c| letters(c, symbols))
        .collect();
    alike(&letters)
}

/// Small plain letters with those that look the same made one: 0 and o, 1, l and i (a capital i),
/// rn and m.
fn alike(text: &str) -> String {
    text.replace("rn", "m")
        .replace("''", "'")
        .replace('0', "o")
        .replace(['1', 'l'], "i")
}

/// The small plain letters `c` looks like, or stands for (a ligature, a letter in a circle...). A
/// letter that looks like none is itself, in small, and what is no letter is a space; so is a
/// symbol that looks like letters, but for `symbols`. An apostrophe is always one.
fn letters(c: char, symbols: bool) -> String {
    // Those are letters, though some are symbols to Unicode.
    let letter = small_letter(c);
    if letter != c {
        return letter.to_string();
    }
    let small: String = c.to_lowercase().collect();
    if c.is_ascii() {
        return match c {
            '\'' | '`' => "'".to_owned(),
            _ if c.is_ascii_alphanumeric() => small,
            _ => " ".to_owned(),
        };
    }
    let itself = c.to_string();
    let capital: String = c.to_uppercase().collect();
    // A small letter may look like none when its capital does.
    let looks = [&small, &itself, &capital].map(|c| skeleton(c).collect::<String>());
    let stands_for: String = itself.nfkd().collect();
    looks
        .iter()
        .chain([&stands_for])
        .find_map(|form| plain(form))
        .filter(|plain| symbols || c.is_alphanumeric() || plain.bytes().all(|b| b == b'\''))
        .unwrap_or_else(|| match c.is_alphanumeric() {
            true => small,
            false => " ".to_owned(),
        })
}

/// `form` in small plain letters without its accents, or `None` when it has others.
fn plain(form: &str) -> Option<String> {
    let plain: String = form
        .chars()
        .filter(|c| !is_combining_mark(*c))
        .map(small_letter)
        .collect();
    let all = plain
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'\'');
    (all && !plain.is_empty()).then(|| plain.to_ascii_lowercase())
}

/// The letter `c` is, for what Unicode's table takes for letters of their own: small capitals, one
/// that it has other alphabets' m look like, those with a hook, a bar and the like of “Gamme” and
/// of the start of [`CLAIMS`], and the letters between parentheses, in dark circles, in squares
/// and of flags.
fn small_letter(c: char) -> char {
    const CAPITALS: &str = "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘʀꜱᴛᴜᴠᴡʏᴢ";
    const LETTERS: &str = "abcdefghijklmnoprstuvwyz";
    let nth = |first: char| char::from(b'a' + (c as u32 - first as u32) as u8);
    match c {
        '\u{1d8f}' | '\u{2c65}' => 'a',
        '\u{188}' | '\u{255}' | '\u{a794}' => 'c',
        // The first is a c with a bar, which other alphabets' e look like.
        '\u{a793}' | '\u{1d92}' | '\u{2c78}' | '\u{ab33}' | '\u{ab34}' => 'e',
        '\u{1d82}' => 'f',
        '\u{a7a1}' | '\u{ab36}' => 'g',
        '\u{1d96}' => 'i',
        '\u{28d}' | '\u{1d86}' | '\u{ab3a}' => 'm',
        '\u{2c7a}' | '\u{a74d}' => 'o',
        '\u{27e}' | '\u{1d89}' | '\u{a7a7}' => 'r',
        '\u{2c71}' | '\u{2c74}' | '\u{a75f}' => 'v',
        '\u{249c}'..='\u{24b5}' => nth('\u{249c}'),
        '\u{1f110}'..='\u{1f129}' => nth('\u{1f110}'),
        '\u{1f150}'..='\u{1f169}' => nth('\u{1f150}'),
        '\u{1f170}'..='\u{1f189}' => nth('\u{1f170}'),
        '\u{1f1e6}'..='\u{1f1ff}' => nth('\u{1f1e6}'),
        c => CAPITALS
            .chars()
            .zip(LETTERS.chars())
            .find_map(|(capital, letter)| (capital == c).then_some(letter))
            .unwrap_or(c),
    }
}

/// The start of a message that may quote what is outside, as it can be shown.
pub fn message(text: &str) -> String {
    let start: String = text.chars().take(200).collect();
    words(&start, 200).unwrap_or_else(|_| "it cannot be read".into())
}

/// The same for a text that may be left out: an empty one is.
fn maybe(text: Option<&str>, most: usize) -> Result<Option<String>, &'static str> {
    match text.map(|text| words(text, most)) {
        None | Some(Err("is empty")) => Ok(None),
        Some(Ok(text)) => Ok(Some(text)),
        Some(Err(why)) => Err(why),
    }
}

/// Whether `path` names a score under the repository's address and nothing else: plain names
/// between its `/`, none of which starts with a dot.
fn file_path(path: &str) -> Result<(), &'static str> {
    let plain = |name: &str| {
        !name.is_empty()
            && !name.starts_with('.')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    if path.len() > 200 || !path.split('/').all(plain) {
        return Err("is not a plain path (letters, digits, “.”, “-”, “_” and “/”)");
    }
    let kind = path.rsplit_once('.').map(|(_, kind)| kind);
    match kind {
        Some("mxl" | "musicxml" | "mei" | "mid" | "midi") => Ok(()),
        _ => Err("is not a score (.mxl, .musicxml, .mei, .mid or .midi)"),
    }
}

fn is_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn entry(raw: RawEntry) -> Result<Entry, String> {
    let said = |field: &str, why: &str| format!("its “{field}” {why}");
    if !is_key(&raw.id) {
        return Err(said(
            "id",
            "is not 1 to 64 lowercase letters, digits and “-”",
        ));
    }
    file_path(&raw.file).map_err(|why| said("file", why))?;
    if raw
        .level
        .is_some_and(|level| !(1..=LEVELS).contains(&level))
    {
        return Err(said("level", "is not 1 to 5"));
    }
    if !(1..=MAX_PIECE).contains(&raw.bytes) {
        return Err(said(
            "bytes",
            "is not a size a score may have (8 MiB at most)",
        ));
    }
    if raw.sha256.len() != 64 || !raw.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(said("sha256", "is not 64 hex digits"));
    }
    Ok(Entry {
        title: words(&raw.title, 200).map_err(|why| said("title", why))?,
        composer: maybe(raw.composer.as_deref(), 200).map_err(|why| said("composer", why))?,
        source: words(&raw.source, 500).map_err(|why| said("source", why))?,
        licence: words(&raw.licence, 200).map_err(|why| said("licence", why))?,
        key: raw.id,
        level: raw.level,
        file: raw.file,
        bytes: raw.bytes,
        sha256: raw.sha256.to_ascii_lowercase(),
    })
}

impl List {
    /// Reads a list. The error is for whoever publishes it.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_LIST {
            return Err("it is larger than 1 MiB".into());
        }
        // The format first: one from another version may have another shape.
        #[derive(Deserialize)]
        struct Format {
            format: u64,
        }
        // What `serde` quotes of the list is from outside too.
        let shown = |error: serde_json::Error| message(&error.to_string());
        let Format { format } = serde_json::from_slice(bytes).map_err(shown)?;
        if format != FORMAT {
            return Err(format!("its format is {format}, and Gamme reads {FORMAT}"));
        }
        let raw: RawList = serde_json::from_slice(bytes).map_err(shown)?;
        debug_assert_eq!(raw.format, FORMAT);
        if raw.pieces.is_empty() {
            return Err("it has no piece".into());
        }
        if raw.pieces.len() > MAX_PIECES {
            return Err(format!("it has more than {MAX_PIECES} pieces"));
        }
        let mut pieces = Vec::with_capacity(raw.pieces.len());
        let mut keys = HashSet::new();
        for (index, raw) in raw.pieces.into_iter().enumerate() {
            let entry = entry(raw).map_err(|why| format!("piece {}: {why}", index + 1))?;
            if !keys.insert(entry.key.clone()) {
                return Err(format!(
                    "piece {}: its “id” is another piece's too",
                    index + 1
                ));
            }
            pieces.push(entry);
        }
        if pieces.iter().map(|entry| entry.bytes).sum::<u64>() > MAX_ALL {
            return Err("its pieces weigh more than 512 MiB in all".into());
        }
        Ok(Self {
            name: words(&raw.name, 80).map_err(|why| format!("its “name” {why}"))?,
            description: maybe(raw.description.as_deref(), 300)
                .map_err(|why| format!("its “description” {why}"))?,
            credit: maybe(raw.credit.as_deref(), 1_000)
                .map_err(|why| format!("its “credit” {why}"))?,
            pieces,
        })
    }

    /// What all its files weigh.
    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(|entry| entry.bytes).sum()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn piece() -> Value {
        json!({
            "id": "study-1", "title": "Study No. 1", "composer": "A. Writer", "level": 1,
            "source": "Written for this list", "licence": "CC0 1.0",
            "file": "scores/study-1.musicxml", "bytes": 1200, "sha256": "ab".repeat(32),
        })
    }

    fn list(pieces: Vec<Value>) -> Value {
        json!({"format": 1, "name": "Example Études", "pieces": pieces})
    }

    fn parse(value: &Value) -> Result<List, String> {
        List::parse(value.to_string().as_bytes())
    }

    /// The list's one piece with `field` changed.
    fn with(field: &str, value: Value) -> Result<List, String> {
        let mut piece = piece();
        piece[field] = value;
        parse(&list(vec![piece]))
    }

    #[test]
    fn an_address_is_read_as_the_player_types_it() {
        for typed in [
            "https://example.org/etudes/",
            "https://example.org/etudes",
            " example.org/etudes ",
            "https://EXAMPLE.org/etudes/pieces-1.json",
        ] {
            let address = Address::parse(typed).unwrap();
            assert_eq!(address.as_str(), "https://example.org/etudes/", "{typed}");
            assert_eq!(address.short(), "example.org/etudes");
        }
        let root = Address::parse("example.org").unwrap();
        assert_eq!(root.as_str(), "https://example.org/");
        assert_eq!(
            root.file(LIST).as_str(),
            "https://example.org/pieces-1.json"
        );
    }

    #[test]
    fn an_address_that_is_not_https_or_not_public_is_refused() {
        for (typed, why) in [
            ("  ", AddressError::Empty),
            ("http://example.org/", AddressError::NotHttps),
            ("file:///etc/passwd", AddressError::NotHttps),
            ("https://localhost/", AddressError::Local),
            ("https://127.0.0.1/", AddressError::Local),
            ("192.168.1.10/pieces", AddressError::Local),
            ("https://[::1]/", AddressError::Local),
            ("https://name:word@example.org/", AddressError::NotAnAddress),
            ("https://example.org/?list=1", AddressError::NotAnAddress),
            ("https://", AddressError::NotAnAddress),
            ("not an address", AddressError::NotAnAddress),
        ] {
            assert_eq!(Address::parse(typed), Err(why), "{typed}");
        }
    }

    #[test]
    fn a_list_gives_its_pieces_in_order() {
        let mut second = piece();
        second["id"] = "study-2".into();
        second.as_object_mut().unwrap().remove("composer");
        second.as_object_mut().unwrap().remove("level");
        let mut both = list(vec![piece(), second]);
        // A key this version does not know is no fault.
        both["later"] = json!({"any": "thing"});
        let read = parse(&both).unwrap();
        assert_eq!(read.name, "Example Études");
        assert_eq!(read.bytes(), 2400);
        let keys: Vec<_> = read.pieces.iter().map(|entry| &entry.key).collect();
        assert_eq!(keys, ["study-1", "study-2"]);
        assert_eq!(read.pieces[0].level, Some(1));
        assert_eq!(read.pieces[1].level, None);
        assert_eq!(read.pieces[1].composer, None);
    }

    #[test]
    fn a_broken_list_is_refused_whole_and_says_where() {
        let mut missing = piece();
        missing.as_object_mut().unwrap().remove("file");
        let error = parse(&list(vec![piece(), missing])).unwrap_err();
        assert!(error.contains("missing field `file`"), "{error}");
        let error = parse(&list(vec![piece(), piece()])).unwrap_err();
        assert!(error.starts_with("piece 2:"), "{error}");
        for broken in ["", "<html></html>", "[]", "{}", "{\"format\": 1}"] {
            assert!(List::parse(broken.as_bytes()).is_err(), "{broken}");
        }
        assert!(parse(&list(vec![])).is_err());
        let newer = json!({"format": 2, "anything": true});
        assert!(parse(&newer).unwrap_err().contains("format is 2"));
    }

    #[test]
    fn a_file_never_leaves_the_repository_and_is_always_a_score() {
        for file in [
            "../secret.mxl",
            "scores/../../x.mxl",
            "/etc/x.mxl",
            "//example.com/x.mxl",
            "https://example.com/x.mxl",
            "scores//x.mxl",
            "scores/.hidden.mxl",
            "scores\\x.mxl",
            "%2e%2e/x.mxl",
            "x.mxl?y=1",
            "x.mxl#y",
            "x.sh",
            "mxl",
            "",
        ] {
            assert!(with("file", file.into()).is_err(), "{file}");
        }
        assert!(with("file", "a/b/c-1_2.mid".into()).is_ok());
    }

    #[test]
    fn every_size_and_count_is_bounded() {
        assert!(with("bytes", 0.into()).is_err());
        assert!(with("bytes", (MAX_PIECE + 1).into()).is_err());
        assert!(with("bytes", (-1).into()).is_err());
        assert!(with("level", 0.into()).is_err());
        assert!(with("level", 6.into()).is_err());
        assert!(with("sha256", "ab".into()).is_err());
        assert!(with("id", "../x".into()).is_err());
        assert!(with("title", "x".repeat(201).into()).is_err());
        assert!(with("title", " \n ".into()).is_err());
        let many = |count: usize, bytes: u64| {
            let pieces = (0..count).map(|index| {
                let mut piece = piece();
                piece["id"] = format!("p-{index}").into();
                piece["bytes"] = bytes.into();
                piece
            });
            parse(&list(pieces.collect()))
        };
        assert!(many(MAX_PIECES, 1).is_ok());
        assert!(many(MAX_PIECES + 1, 1).is_err());
        assert!(many(65, MAX_PIECE).is_err());
        assert!(List::parse(&vec![b' '; MAX_LIST as usize + 1]).is_err());
    }

    #[test]
    fn a_text_from_outside_cannot_reorder_or_hide_what_is_shown() {
        let read = with("title", "Study\u{202e}\n No.\u{200b} 1".into()).unwrap();
        assert_eq!(read.pieces[0].title, "Study No. 1");
        assert!(with("title", "\u{3164}\u{61c}\u{e0041}".into()).is_err());
    }

    #[test]
    fn a_name_that_passes_for_gammes_is_told_from_one_that_holds_the_word() {
        for name in [
            "Gamme (official)",
            "Official Gamme",
            "GammeOfficial",
            "gamme_official",
            "GAMME – the official pieces",
            "Gamme Official Études",
            "Gamme (officiel)",
            "Gamme [verified]",
            "The Gamme library",
            "Pieces by Gamme",
            "Gamme Team",
            "Gamme app",
            "Gamme's own pieces",
            "Gamme\u{2019}s études",
            "Gammes pieces",
            "“Gamme”",
            // Cyrillic letters, and an accent put on after its letter.
            "G\u{430}mm\u{435} (\u{43e}ffi\u{441}i\u{430}l)",
            "Gamme\u{301} official",
            // Accents of one piece with their letter, and an apostrophe that is a letter.
            "\u{11e}amme",
            "G\u{101}mm\u{11b}",
            "Gamme\u{2bb}s pieces",
            "GammeOfficial Études",
            "Études OfficialGamme",
        ] {
            assert!(is_gammes(name), "{name}");
        }
        for name in [
            "Gamme majeure",
            "La gamme",
            "Gammes",
            "Gammes et arpèges",
            "Gammes officielles",
            "Gammes du piano",
            "Gamme de do",
            "Do, ré, mi : la gamme en 24 études",
            "Pieces for Gamme",
            "Programme officiel",
            "Gamme et certificat de piano",
            "Official pieces",
            "The piano library",
            "Example Études",
        ] {
            assert!(!is_gammes(name), "{name}");
        }
    }

    #[test]
    fn a_name_in_letters_that_look_like_gammes_passes_for_it() {
        let names = [
            // Ligatures, and an i without its dot.
            "Gamme o\u{fb03}cial",
            "Gamme o\u{fb00}icial",
            "Gamme of\u{fb01}cial",
            "Gamme off\u{131}cial",
            "Gamme ver\u{131}\u{fb01}ed",
            // Other alphabets: Cherokee, Armenian, Cyrillic, Greek, and Latin's own variants.
            "\u{13c0}amme",
            "\u{581}amme",
            "Gamm\u{454}",
            "Gamm\u{25b}",
            "\u{260}amme",
            "\u{1e5}amme",
            "Gam\u{271}e",
            "Gamme o\u{17f}\u{17f}icial",
            "Gamme o\u{a730}\u{a730}icial",
            // Letters of numbers, in circles, in squares and of flags.
            "Ga\u{217f}\u{217f}e",
            "\u{24d6}\u{24d0}\u{24dc}\u{24dc}\u{24d4}",
            "\u{1f156}\u{1f150}\u{1f15c}\u{1f15c}\u{1f154}",
            "\u{1f176}\u{1f170}\u{1f17c}\u{1f17c}\u{1f174}",
            "\u{1f1ec}\u{1f1e6}\u{1f1f2}\u{1f1f2}\u{1f1ea}",
            // Plain letters and digits.
            "Garnme",
            "Gamme 0fficial",
            "Gamme offlcial",
            "Gamme off1cial",
            // Another apostrophe.
            "Gamme\u{55a}s études",
        ];
        let honest: Vec<_> = names.into_iter().filter(|name| !is_gammes(name)).collect();
        assert!(honest.is_empty(), "not taken for Gamme's: {honest:?}");
    }

    #[test]
    fn a_symbol_beside_gammes_name_does_not_make_it_another() {
        let names = [
            "Gamme\u{2122}",
            "Gamme \u{2122}",
            "The Gamme\u{2122} library",
            "Gamme\u{2122} official",
            "Gamme\u{2019}s\u{2122}",
            "Gamme\u{2120}",
            "\u{2502}Gamme\u{2502}",
            "Gamme\u{2502}official",
            "Gamme\u{ff5c}",
            "\u{2016}Gamme\u{2016}",
            "Gamme\u{d7}",
            "\u{a1}Gamme!",
            "Gamme\u{1d100}",
            "\u{1f1ec}\u{1f1e6}\u{1f1f2}\u{1f1f2}\u{1f1ea}\u{2122}",
        ];
        let honest: Vec<_> = names.into_iter().filter(|name| !is_gammes(name)).collect();
        assert!(honest.is_empty(), "not taken for Gamme's: {honest:?}");
        assert!(!is_gammes("Gamme \u{d7} Études"));
    }

    #[test]
    fn a_name_in_hooked_or_barred_letters_passes_for_gammes() {
        let names = [
            "Ga\u{1d86}\u{1d86}e",
            "Ga\u{ab3a}\u{ab3a}e",
            "\u{a7a1}amme",
            "\u{a7a0}AMME",
            "G\u{2c65}mme",
            "G\u{23a}MME",
            "G\u{1d8f}mme",
            "Gamm\u{1d92}",
            "Gamm\u{2c78}",
            "Gamm\u{ab34}",
            "Gamm\u{ab33}",
            "\u{ab36}amme",
            "Gamme o\u{1d82}\u{1d82}icial",
            "Gamme off\u{1d96}cial",
            "Gamme offi\u{188}ial",
            "Gamme offi\u{a794}ial",
        ];
        let honest: Vec<_> = names.into_iter().filter(|name| !is_gammes(name)).collect();
        assert!(honest.is_empty(), "not taken for Gamme's: {honest:?}");
    }

    #[test]
    fn a_trade_mark_in_raised_letters_does_not_make_gammes_name_another() {
        let names = [
            "Gamme\u{1d40}\u{1d39}",
            "Gamme \u{1d40}\u{1d39}",
            "The Gamme\u{1d40}\u{1d39} library",
            "Gamme\u{1d57}\u{1d50}",
            "Gamme\u{2e2}\u{1d50}",
            "Gamme\u{2e2}\u{1d39}",
            "Gamme\u{1d40}\u{1d50}",
            "Gamme\u{1d57}\u{1d39}",
        ];
        let honest: Vec<_> = names.into_iter().filter(|name| !is_gammes(name)).collect();
        assert!(honest.is_empty(), "not taken for Gamme's: {honest:?}");
        // Raised letters that are no mark are read as any other.
        for name in [
            "Gamme n\u{1d52} 1",
            "Gamme\u{2e2}",
            "Gamme 1\u{2b3}\u{1d49}",
        ] {
            assert!(!is_gammes(name), "{name}");
        }
    }

    #[test]
    fn a_name_in_letters_between_parentheses_passes_for_gammes() {
        let names = [
            "\u{24a2}\u{249c}\u{24a8}\u{24a8}\u{24a0}",
            "\u{1f116}\u{1f110}\u{1f11c}\u{1f11c}\u{1f114}",
        ];
        let honest: Vec<_> = names.into_iter().filter(|name| !is_gammes(name)).collect();
        assert!(honest.is_empty(), "not taken for Gamme's: {honest:?}");
    }

    #[test]
    fn a_blank_hieroglyph_is_a_space_in_a_repositorys_name() {
        let kept: Vec<_> = ['\u{13441}', '\u{13442}']
            .into_iter()
            .filter(|c| named(&format!("Example{c}1")).as_deref() != Ok("Example 1"))
            .collect();
        assert!(kept.is_empty(), "still in a name: {kept:?}");
    }

    /// The name a list of this name has.
    fn named(name: &str) -> Result<String, String> {
        let mut list = list(vec![piece()]);
        list["name"] = name.into();
        parse(&list).map(|list| list.name)
    }

    #[test]
    fn what_does_not_show_leaves_a_repositorys_name() {
        let unseen = ['\u{fff9}', '\u{fffa}', '\u{fffb}', '\u{34f}', '\u{2065}']
            .into_iter()
            .chain('\u{1d173}'..='\u{1d17a}');
        let kept: Vec<_> = unseen
            .filter(|c| named(&format!("Exam{c}ple")).as_deref() != Ok("Example"))
            .collect();
        assert!(kept.is_empty(), "still in a name: {kept:?}");
    }

    #[test]
    fn a_blank_that_is_no_space_is_one_in_a_repositorys_name() {
        let blanks = ['\u{2800}', '\u{1d159}'];
        let kept: Vec<_> = blanks
            .into_iter()
            .filter(|c| {
                named(&format!("{c}Example{c}{c}Études")).as_deref() != Ok("Example Études")
                    || named(&c.to_string()).is_ok()
            })
            .collect();
        assert!(kept.is_empty(), "still in a name: {kept:?}");
    }

    #[test]
    fn an_ordinary_name_stays_as_it_is_in_any_script() {
        for name in [
            "Études à l’œuvre",
            "Gamme n° 1",
            "Gamme 0 à 10",
            "Łódź: ćwiczenia",
            "Işıklı parçalar",
            "Гаммы и арпеджио",
            "Κλίμακες για πιάνο",
            "音階練習",
            "피아노 음계",
            "סולמות לפסנתר",
            "سلالم البيانو",
            "บันไดเสียง",
        ] {
            assert_eq!(named(name).as_deref(), Ok(name));
            assert!(!is_gammes(name), "{name}");
        }
    }

    #[test]
    fn what_a_script_needs_stays_in_a_name_and_nowhere_else() {
        let needed = [
            // Persian, its letters kept apart; the mark of its years, its letter joined to nothing.
            "\u{6af}\u{627}\u{645}\u{647}\u{200c}\u{647}\u{627}",
            "\u{6f1}\u{6f4}\u{6f0}\u{6f0} \u{647}\u{200d}.",
            // Hindi and Sinhala, with a joiner after the sign that takes the vowel away.
            "\u{915}\u{94d}\u{200d}\u{937}",
            "\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}",
            // Mongolian, its last vowel apart, and a Japanese name with its own form of a letter.
            "\u{182d}\u{180e}\u{1820}",
            "\u{845b}\u{e0100}",
        ];
        let broken: Vec<_> = needed
            .into_iter()
            .filter(|name| named(name).as_deref() != Ok(*name))
            .collect();
        assert!(broken.is_empty(), "changed: {broken:?}");
        // One is enough, and Latin letters need none.
        for (name, shown) in [
            (
                "\u{647}\u{200c}\u{200c}\u{200d}\u{627}",
                "\u{647}\u{200c}\u{627}",
            ),
            ("\u{845b}\u{e0100}\u{e0101}", "\u{845b}\u{e0100}"),
            ("\u{200d}Exam\u{200c}ple\u{fe00} 1\u{200d}", "Example 1"),
        ] {
            assert_eq!(named(name).as_deref(), Ok(shown));
        }
        assert!(is_gammes("Gam\u{200d}me"));
        assert!(is_gammes("Gam\u{fff9}me official"));
    }

    /// Gamme's own repository, as it is published from this one: the list the default address
    /// gives is this file, and one wrong piece would have every player's app refuse it whole.
    /// Each file is read as a download is.
    #[test]
    fn gammes_own_list_reads_and_its_files_are_the_ones_it_says() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces");
        let list = List::parse(&std::fs::read(root.join(LIST)).unwrap()).unwrap();
        for entry in &list.pieces {
            let bytes = std::fs::read(root.join(&entry.file)).unwrap();
            assert_eq!(bytes.len() as u64, entry.bytes, "{}", entry.key);
            assert_eq!(crate::library::sum(&bytes), entry.sha256, "{}", entry.key);
            let (read, score) = crate::piece_file::read_untrusted(&entry.file, &bytes)
                .unwrap_or_else(|why| panic!("{} {why}", entry.key));
            assert!(read.kind.engraved(), "{}", entry.key);
            assert_eq!(read.title.as_ref(), Some(&entry.title), "{}", entry.key);
            assert_eq!(read.composer, entry.composer, "{}", entry.key);
            // Nothing left of the page the score was uploaded to.
            let score = String::from_utf8(score).unwrap().to_lowercase();
            assert!(!score.contains("musescore"), "{}", entry.key);
        }
        for level in 1..=LEVELS {
            let count = list
                .pieces
                .iter()
                .filter(|e| e.level == Some(level))
                .count();
            assert_eq!(count, 12, "level {level}");
        }
        assert!(list.credit.is_some());
    }
}
