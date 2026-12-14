//! A file a plugin builds for the reader to save.
//!
//! A plugin's view can have a `view::Node::Download`: a button that carries an `Action` named
//! for the plugin. When the reader presses it, the core asks the plugin a request of that
//! name, with a `slot::Message`, as it sends a message. Unlike a message, the answer is used:
//! it is a `Saved`, which is a `File` or why there is none. The plugin builds the file only
//! then, never when it is asked for its view, and the core does not keep the answer.
//!
//! A plugin that needs data it has not been given yet reads it (`data`) and has no answer.
//! The core fetches what it read, gives it to the plugin and asks again, until the plugin
//! answers, or has no answer once all it read has arrived or could not be fetched. It is
//! asked up to 8 times for one press, so answering should change nothing: it should not keep
//! anything (`store`), or count presses.
//!
//! The core checks a file before the reader saves it (`answer`): its name is made one a file
//! can be saved as (`name`), a file larger than `MOST` is not saved, and its type is checked
//! (`mime`). The type is only what the core tells the browser the file is as it hands it over:
//! a type that is not one, or that a browser would run script in, is taken as
//! `application/octet-stream`. That does not make the file safe to open, which depends on what
//! is in it and what opens it.
//!
//! A `Saved` with a file larger than `MOST` is written as why there is none (`TOO_LARGE`), so a
//! plugin does not send the core what it would not save. A file is written with its name as
//! `name` makes it and its type as `mime` checks it, which are short. A file of text whose
//! JSON would be longer than a reply can be (`abi::REPLY_MOST`), as text of many characters
//! JSON escapes can be, is written as base64 of its UTF-8. So a file the core would save always
//! fits in a reply.
//!
//! As JSON, a file is `{"name": …, "mime": …, "text": …}`, or `"base64"` in place of
//! `"text"`, and why there is none is `{"error": …}`. An object with `"error"` is why there is
//! none, whatever else it has. Anything else is not an answer the core can use.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::borrow::Cow;

/// The most bytes a file can have.
pub const MOST: usize = 8 * 1024 * 1024;

/// The most characters a file's name can have.
pub const NAME_MOST: usize = 128;

/// The most bytes of UTF-8 a file's name can have, as most file systems allow.
pub const NAME_BYTES: usize = 255;

/// The longest extension that is kept when a name is cut short, with its dot.
const EXTENSION_MOST: usize = 16;

/// What a file is saved as when it has no name that can be used.
pub const NO_NAME: &str = "download";

/// What a file is when its type is not one, or is one a browser would run script in.
pub const NO_MIME: &str = "application/octet-stream";

/// Why a file larger than `MOST` is not saved, as the reader is told.
pub const TOO_LARGE: &str = "The file cannot be saved: it is larger than 8 MiB.";

/// What the reader is told of an answer that is not a file or why there is none.
pub const NOT_A_FILE: &str = "The plugin did not answer with a file.";

/// What the reader is told when a plugin says there is no file, and not why.
pub const NO_REASON: &str = "The plugin could not build the file.";

/// The most characters said of why there is no file.
pub const WHY_MOST: usize = 300;

/// A file a plugin builds for the reader to save. It has `text` or `base64`, and not both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    /// What it is saved as. The core makes it safe to save as (`name`).
    pub name: String,
    /// Its type, such as `text/plain` or `text/csv; charset=utf-8`.
    pub mime: String,
    /// What it holds, if it is text. It is saved as UTF-8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What it holds, as padded, canonical standard base64 (`encode`), if it is not text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
}

/// A file as it is saved: a name that can be saved as, a type that is one, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl File {
    /// A file that holds text.
    pub fn text(name: impl Into<String>, mime: impl Into<String>, text: impl Into<String>) -> File {
        File { name: name.into(), mime: mime.into(), text: Some(text.into()), base64: None }
    }

    /// A file that holds bytes, which are written as base64.
    pub fn bytes(name: impl Into<String>, mime: impl Into<String>, bytes: &[u8]) -> File {
        File { name: name.into(), mime: mime.into(), text: None, base64: Some(encode(bytes)) }
    }

    /// Whether it holds more than `MOST` bytes. Base64 is known by its length, without
    /// decoding it.
    pub fn too_large(&self) -> bool {
        self.text.as_ref().is_some_and(|text| text.len() > MOST) || self.base64.as_ref().is_some_and(|base64| decoded_len(base64) > MOST)
    }

    /// The file as it is saved, or why it cannot be, in a few words.
    pub fn ready(&self) -> Result<Ready, String> {
        self.clone().into_ready()
    }

    /// `ready`, taking the file, so that its text becomes the bytes without a copy, and its
    /// base64 is dropped once it is decoded.
    pub fn into_ready(self) -> Result<Ready, String> {
        if self.too_large() {
            return Err(LARGER.into());
        }
        let bytes = match (self.text, self.base64) {
            (Some(_), Some(_)) => return Err("it has both text and base64".into()),
            (None, None) => return Err("it has neither text nor base64".into()),
            (Some(text), None) => text.into_bytes(),
            (None, Some(base64)) => decode(&base64).ok_or("its base64 is not valid")?,
        };
        Ok(Ready { name: name(&self.name), mime: mime(&self.mime), bytes })
    }
}

/// Why a file larger than `MOST` is not saved, in a few words, as `TOO_LARGE` says it.
const LARGER: &str = "it is larger than 8 MiB";

/// Why a file cannot be saved, as the reader is told, from a few words of it.
pub fn cannot(why: &str) -> String {
    format!("The file cannot be saved: {why}.")
}

/// What a plugin answers when the reader presses a `Download`: a file, or why there is none,
/// which is said beside the button. A file larger than `MOST` is written as why there is none
/// (`TOO_LARGE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    File(File),
    Error(String),
}

impl From<File> for Saved {
    fn from(file: File) -> Saved {
        Saved::File(file)
    }
}

/// The fields a file has as JSON.
const FIELDS: [&str; 4] = ["name", "mime", "text", "base64"];

impl Saved {
    /// Why there is no file.
    pub fn error(why: impl Into<String>) -> Saved {
        Saved::Error(why.into())
    }

    /// An answer as JSON, read without copying what the file holds. An object with `"error"`
    /// is why there is none, and the text of it if it is text. Otherwise it must be a file:
    /// `name` and `mime` as text, `text` or `base64` as text or null, and nothing else.
    /// `Err` is what the reader is told of anything else.
    pub fn from_value(answer: Value) -> Result<Saved, String> {
        let Value::Object(mut answer) = answer else { return Err(NOT_A_FILE.into()) };
        if let Some(error) = answer.remove("error") {
            return Ok(Saved::Error(match error {
                Value::String(error) => error,
                _ => NO_REASON.into(),
            }));
        }
        if answer.keys().any(|key| !FIELDS.contains(&key.as_str())) {
            return Err(NOT_A_FILE.into());
        }
        let mut text = |field: &str, needed: bool| match answer.remove(field) {
            Some(Value::String(text)) => Ok(Some(text)),
            None | Some(Value::Null) if !needed => Ok(None),
            _ => Err(NOT_A_FILE.to_string()),
        };
        let (name, mime) = (text("name", true)?.unwrap_or_default(), text("mime", true)?.unwrap_or_default());
        Ok(Saved::File(File { name, mime, text: text("text", false)?, base64: text("base64", false)? }))
    }
}

/// How many bytes text is as a JSON string, with its quotes, as `serde_json` writes it.
fn escaped_len(text: &str) -> usize {
    let escaped = text.bytes().map(|b| match b {
        b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
        0..0x20 => 6,
        _ => 1,
    });
    escaped.sum::<usize>() + 2
}

/// Room for what a file has as JSON besides its name, its type and what it holds: its braces,
/// the names of its fields and their quotes.
const FRAME: usize = 64;

/// A file as `Saved` writes it, with what it holds borrowed where it can be.
#[derive(Serialize)]
struct Written<'a> {
    name: String,
    mime: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base64: Option<Cow<'a, str>>,
}

impl Serialize for Saved {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Error<'a> {
            error: &'a str,
        }
        match self {
            // Not sent: the core would not save it.
            Saved::File(file) if file.too_large() => Error { error: TOO_LARGE }.serialize(to),
            Saved::File(file) => {
                let (name, mime) = (name(&file.name), mime(&file.mime));
                let long = |text: &str| FRAME + escaped_len(&name) + escaped_len(&mime) + escaped_len(text) > crate::abi::REPLY_MOST as usize;
                let (text, base64) = match (&file.text, &file.base64) {
                    // As base64, which is never more than 4 bytes for 3, and fits.
                    (Some(text), None) if long(text) => (None, Some(Cow::Owned(encode(text.as_bytes())))),
                    (text, base64) => (text.as_deref(), base64.as_deref().map(Cow::Borrowed)),
                };
                Written { name, mime, text, base64 }.serialize(to)
            }
            Saved::Error(error) => Error { error }.serialize(to),
        }
    }
}

impl<'de> Deserialize<'de> for Saved {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Saved, D::Error> {
        Saved::from_value(Value::deserialize(from)?).map_err(serde::de::Error::custom)
    }
}

/// The file a plugin answered, ready to save, or what the reader is told of why there is none.
pub fn answer(answer: Value) -> Result<Ready, String> {
    match Saved::from_value(answer)? {
        Saved::File(file) => file.into_ready().map_err(|why| cannot(&why)),
        Saved::Error(why) => Err(said(&why)),
    }
}

/// Why a plugin says there is no file, as the reader is told, cut short if it is long.
pub fn said(why: &str) -> String {
    let why = why.trim();
    if why.is_empty() {
        return NO_REASON.into();
    }
    match why.char_indices().nth(WHY_MOST) {
        Some((at, _)) => format!("{}…", why[..at].trim_end()),
        None => why.to_string(),
    }
}

/// Whether the core asks a plugin for a file by this name: it is named for the plugin, as
/// `<plugin>/…`, and the plugin lists it in `takes`.
pub fn taken(plugin: &str, takes: &[String], name: &str) -> bool {
    let named = name.strip_prefix(plugin).and_then(|rest| rest.strip_prefix('/')).is_some_and(|rest| !rest.is_empty());
    named && takes.iter().any(|takes| takes == name)
}

/// Whether a character is not seen as itself: a format character (Unicode's `Cf`), such as
/// one of zero width, a soft hyphen, a tag or one that changes the direction of the text, one
/// that separates lines or paragraphs, a variation selector, the combining grapheme joiner, or
/// a Hangul filler. Such a
/// character could make a name look as though it ends with another extension than it does.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}' | '\u{e0020}'..='\u{e007f}'
        // Variation selectors, the combining grapheme joiner, and Hangul fillers.
        | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' | '\u{180b}'..='\u{180d}' | '\u{180f}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
}

/// Whether a character is a slash, or looks like one: a fraction, division or fullwidth slash,
/// and the like.
fn slash(c: char) -> bool {
    matches!(c,
        '/' | '\\' | '\u{2044}' | '\u{2215}' | '\u{2216}' | '\u{2571}' | '\u{2572}' | '\u{27cb}' | '\u{27cd}' | '\u{29f5}'
        | '\u{29f8}' | '\u{29f9}' | '\u{fe68}' | '\u{ff0f}' | '\u{ff3c}' | '\u{1735}')
}

/// Whether a name with this before its first dot is one Windows keeps for a device, as `CON`,
/// `conin$` or `com1` is, whatever follows it.
pub fn reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| base.strip_prefix(prefix).is_some_and(|rest| matches!(rest, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

/// A name a file can be saved as. It loses slashes and what looks like one, characters that
/// are not seen as themselves (`unseen`), control characters, and `:*?"<>|`, which Windows
/// does not allow. Each run of spaces is one space, and dots and spaces at the start and the
/// end go. A name Windows keeps for a device is given a `_` before it. It is cut to
/// `NAME_MOST` characters and `NAME_BYTES` bytes of UTF-8, keeping a short extension, and
/// never in the middle of a character. A name with nothing left is `NO_NAME`.
pub fn name(name: &str) -> String {
    let mut kept = String::with_capacity(name.len());
    for c in name.chars().filter(|c| !c.is_control() && !unseen(*c) && !slash(*c) && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        if !c.is_whitespace() {
            kept.push(c);
        } else if !kept.ends_with(' ') {
            kept.push(' ');
        }
    }
    let ends = |c: char| c == '.' || c == ' ';
    let kept = kept.trim_matches(ends);
    if kept.is_empty() {
        return NO_NAME.into();
    }
    let kept = if reserved(kept) { format!("_{kept}") } else { kept.to_string() };
    if kept.chars().count() <= NAME_MOST && kept.len() <= NAME_BYTES {
        return kept;
    }
    // The start is not a dot, so an extension is after something.
    let extension = kept.rfind('.').map(|at| &kept[at..]).filter(|extension| extension.chars().count() <= EXTENSION_MOST && !extension.contains(' ')).unwrap_or("");
    let stem = &kept[..kept.len() - extension.len()];
    let (mut chars, mut bytes) = (NAME_MOST - extension.chars().count(), NAME_BYTES - extension.len());
    let cut: String = stem
        .chars()
        .take_while(|c| {
            let fits = chars > 0 && c.len_utf8() <= bytes;
            if fits {
                chars -= 1;
                bytes -= c.len_utf8();
            }
            fits
        })
        .collect();
    format!("{}{extension}", cut.trim_end_matches(ends))
}

/// Whether text is a token of a type: letters, digits and `!#$%&'*+-.^_`|~`.
fn token(text: &str) -> bool {
    !text.is_empty() && text.len() <= 127 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Whether a browser runs script in a file of this type (`type/subtype`, in lowercase) when
/// it is opened: a page, XML, which can hold a page, or script.
fn scripted(essence: &str) -> bool {
    const PAGES: [&str; 10] = [
        "text/html",
        "text/xml",
        "application/xml",
        "text/xsl",
        "application/x-shockwave-flash",
        "application/hta",
        "text/x-component",
        "multipart/x-mixed-replace",
        "multipart/related",
        "message/rfc822",
    ];
    const SCRIPTS: [&str; 5] = ["javascript", "ecmascript", "jscript", "vbscript", "livescript"];
    PAGES.contains(&essence) || essence.ends_with("+xml") || SCRIPTS.iter().any(|script| essence.contains(script))
}

/// A file's type, as the core tells the browser it is: `type/subtype` in lowercase, with any
/// parameters after it as `; name=value`, each part a token. Anything else, and a type a
/// browser would run script in, such as `text/html` or `image/svg+xml`, is `NO_MIME`. This
/// does not make the file safe to open.
pub fn mime(mime: &str) -> String {
    let mut parts = mime.split(';');
    let essence = parts.next().unwrap_or_default().trim();
    let Some((kind, sub)) = essence.split_once('/').filter(|(kind, sub)| token(kind) && token(sub)) else { return NO_MIME.into() };
    let mut typed = format!("{kind}/{sub}").to_ascii_lowercase();
    if scripted(&typed) {
        return NO_MIME.into();
    }
    for parameter in parts {
        let Some((name, value)) = parameter.trim().split_once('=').filter(|(name, value)| token(name) && token(value)) else { return NO_MIME.into() };
        typed.push_str(&format!("; {}={value}", name.to_ascii_lowercase()));
    }
    typed
}

/// The standard base64 alphabet.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// What a byte is not, in `VALUES`.
const NOT: u8 = 0xff;

/// The value of each byte in the alphabet, by the byte, and `NOT` for any other.
const VALUES: [u8; 256] = {
    let mut values = [NOT; 256];
    let mut at = 0;
    while at < 64 {
        values[ALPHABET[at] as usize] = at as u8;
        at += 1;
    }
    values
};

/// Bytes as standard base64, with padding.
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let all = u32::from(chunk[0]) << 16 | u32::from(*chunk.get(1).unwrap_or(&0)) << 8 | u32::from(*chunk.get(2).unwrap_or(&0));
        for at in 0..4 {
            if at <= chunk.len() {
                text.push(char::from(ALPHABET[(all >> (18 - 6 * at) & 63) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// How many bytes standard base64 of this length holds, at most.
fn decoded_len(text: &str) -> usize {
    let padding = text.bytes().rev().take_while(|b| *b == b'=').count().min(2);
    (text.len() / 4 * 3 + (text.len() % 4) * 3 / 4).saturating_sub(padding)
}

/// The bytes padded, canonical standard base64 holds, as `encode` writes it. None for
/// anything else: a character outside the alphabet, a length that is not a multiple of 4,
/// padding that is not at the end or is more than the length needs, or bits after the last
/// byte that are not 0.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let unpadded = text.strip_suffix("==").or_else(|| text.strip_suffix('=')).unwrap_or(text);
    if unpadded.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(unpadded.len() / 4 * 3 + 2);
    for chunk in unpadded.as_bytes().chunks(4) {
        let mut all = 0u32;
        for (at, b) in chunk.iter().enumerate() {
            let value = VALUES[usize::from(*b)];
            if value == NOT {
                return None;
            }
            all |= u32::from(value) << (18 - 6 * at);
        }
        // The bits a short chunk has after its last byte.
        let after = match chunk.len() {
            2 => 0xffff,
            3 => 0xff,
            _ => 0,
        };
        if all & after != 0 {
            return None;
        }
        bytes.extend_from_slice(&all.to_be_bytes()[1..chunk.len()]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{self, Plugin, answered};
    use crate::data::{self, Fetched, Given};
    use crate::slot::Message;
    use crate::view::{Action, Node, View, own};
    use serde_json::json;

    #[test]
    fn base64_is_written_as_the_standard_has_it() {
        // The examples of RFC 4648.
        for (bytes, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).as_deref(), Some(bytes.as_bytes()), "{text}");
            assert_eq!(decoded_len(text), bytes.len(), "{text}");
            // Not without its padding.
            if text.ends_with('=') {
                assert_eq!(decode(text.trim_end_matches('=')), None, "{text}");
            }
        }
        assert_eq!(encode(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert_eq!(decode("+/+/"), Some(vec![0xfb, 0xff, 0xbf]));
    }

    #[test]
    fn every_byte_survives_base64() {
        let all: Vec<u8> = (0..=255).collect();
        for len in 0..all.len() {
            let of = &all[all.len() - len..];
            let text = encode(of);
            assert_eq!(text.len(), len.div_ceil(3) * 4);
            assert_eq!(decode(&text).as_deref(), Some(of));
            assert!(decoded_len(&text) == len);
        }
        // Each character of the alphabet stands for its place, and no other byte for any.
        for b in 0..=255u8 {
            assert_eq!(VALUES[usize::from(b)] != NOT, ALPHABET.contains(&b), "{b}");
        }
    }

    #[test]
    fn what_is_not_base64_is_not_decoded() {
        for not in ["Z", "Zm9vY", "Zg=", "Z===", "=Zg=", "Zg==Zg==", "Zm 9v", "Zm9v\n", "Zm-_", "Zm9v=", "Zg=a", "é", "Zm9v\0"] {
            assert_eq!(decode(not), None, "{not:?}");
        }
    }

    #[test]
    fn base64_with_bits_after_its_bytes_or_padding_that_is_not_as_written_is_not_decoded() {
        // `Zg==` is "f": `Zh==` has the same byte and bits after it that are not 0.
        for not in ["Zh==", "Zh", "Zm9=", "Zm9", "Zg===", "Zm8==", "Zm9v====", "Zm9v==", "Zg====", "====", "Zg", "Zm8", "Zm9vYg", "Zm9vYmE"] {
            assert_eq!(decode(not), None, "{not:?}");
        }
        assert_eq!(decode("Zm8="), Some(b"fo".to_vec()));
    }

    #[test]
    fn a_name_is_one_a_file_can_be_saved_as() {
        for (given, saved) in [
            ("notes.txt", "notes.txt"),
            ("../../etc/passwd", "etcpasswd"),
            ("a\\b/c.txt", "abc.txt"),
            (".hidden", "hidden"),
            (" . .notes.txt ", "notes.txt"),
            ("a\nb\tc\u{7f}\u{0}.txt", "abc.txt"),
            ("report\u{202e}txt.exe", "reporttxt.exe"),
            ("", NO_NAME),
            ("../", NO_NAME),
            ("...", NO_NAME),
            ("\u{1}", NO_NAME),
            ("naïve résumé.csv", "naïve résumé.csv"),
        ] {
            assert_eq!(name(given), saved, "{given:?}");
        }
    }

    #[test]
    fn a_name_loses_what_is_not_seen_as_itself() {
        // Format characters: zero width, the byte order mark, a soft hyphen, tags, the
        // direction of text, and those that separate lines and paragraphs.
        for unseen in ['\u{180b}', '\u{180c}', '\u{180d}', '\u{180f}', '\u{34f}', '\u{fe0f}', '\u{fe00}', '\u{e0100}', '\u{e01ef}', '\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}', '\u{ad}', '\u{e0001}', '\u{e0041}', '\u{e007f}', '\u{202e}', '\u{2067}', '\u{61c}', '\u{180e}', '\u{2028}', '\u{2029}', '\u{600}', '\u{fff9}', '\u{1d173}'] {
            assert_eq!(name(&format!("a{unseen}b.txt")), "ab.txt", "{:x}", unseen as u32);
        }
        // Slashes, and what looks like one.
        for slash in ['/', '\\', '\u{2215}', '\u{2044}', '\u{ff0f}', '\u{ff3c}', '\u{29f8}', '\u{29f9}', '\u{2216}', '\u{29f5}', '\u{fe68}', '\u{2571}', '\u{2572}'] {
            assert_eq!(name(&format!("..{slash}a{slash}b.txt")), "ab.txt", "{:x}", slash as u32);
        }
        // What Windows does not allow.
        assert_eq!(name("a:b*c?d\"e<f>g|h.txt"), "abcdefgh.txt");
    }

    #[test]
    fn a_name_has_no_dots_or_spaces_at_its_ends_and_one_space_at_a_time() {
        for (given, saved) in [
            ("notes.txt.", "notes.txt"),
            ("notes.txt . . ", "notes.txt"),
            ("a   b\u{a0}\u{3000} c.txt", "a b c.txt"),
            ("a \n b.txt", "a b.txt"),
            (" \u{2003} ", NO_NAME),
            ("a.\u{200b}.", "a"),
        ] {
            assert_eq!(name(given), saved, "{given:?}");
        }
    }

    #[test]
    fn a_name_windows_keeps_for_a_device_is_given_a_mark() {
        for given in ["CONIN$", "conout$.txt", "ConIn$ .log", "CON", "con", "Con.txt", "PRN.tar.gz", "aux", "NUL.txt", "COM1", "com9.log", "LPT1", "lpt9.txt", "COM0", "COM¹", "CON .txt", "con."] {
            let saved = name(given);
            assert!(saved.starts_with('_'), "{given:?} is {saved:?}");
            assert_eq!(&saved[1..], given.trim_end_matches('.'), "{given:?}");
        }
        for not in ["CONIN", "CONOUT", "CONIN$$", "CONOUT$X.txt", "CONS.txt", "console", "COM10", "LPT", "COM", "a.CON", "NULL", "_CON"] {
            assert_eq!(name(not), not, "{not:?}");
        }
    }

    #[test]
    fn a_long_name_is_cut_short_and_keeps_its_extension() {
        let long = format!("{}.csv", "a".repeat(300));
        let cut = name(&long);
        assert_eq!(cut.chars().count(), NAME_MOST);
        assert!(cut.ends_with("aaa.csv"));
        // Counted in characters, which are not cut in two.
        let wide = "é".repeat(100);
        assert_eq!(name(&wide), wide);
        // An extension that is not short is cut with the rest.
        let odd = format!("a.{}", "b".repeat(200));
        assert_eq!(name(&odd).chars().count(), NAME_MOST);
        assert!(name(&odd).starts_with("a.bbb"));
        // Spaces and dots where it was cut are not kept.
        let spaced = format!("{} b.txt", "a".repeat(NAME_MOST - 5));
        assert_eq!(name(&spaced), format!("{}.txt", "a".repeat(NAME_MOST - 5)));
        let dotted = format!("{}.. b.txt", "a".repeat(NAME_MOST - 6));
        assert_eq!(name(&dotted), format!("{}.txt", "a".repeat(NAME_MOST - 6)));
        assert_eq!(name(&"a".repeat(NAME_MOST)), "a".repeat(NAME_MOST));
        // A name with a mark is cut to the most too.
        let device = format!("CON.{}", "b".repeat(200));
        assert_eq!(name(&device).chars().count(), NAME_MOST);
        assert!(name(&device).starts_with("_CON.bbb"));
    }

    #[test]
    fn a_long_name_is_cut_to_the_most_bytes_too_on_a_character() {
        // Two bytes each: 128 characters would be 256 bytes.
        assert_eq!(name(&"é".repeat(200)), "é".repeat(127));
        assert_eq!(name(&"é".repeat(128)), "é".repeat(127));
        // Four bytes each, keeping the extension.
        let cut = name(&format!("{}.txt", "😀".repeat(100)));
        assert_eq!(cut, format!("{}.txt", "😀".repeat(62)));
        assert!(cut.len() <= NAME_BYTES && cut.chars().count() <= NAME_MOST);
        // Mixed, so that a character that would not fit is left out, not cut in two.
        let mixed = format!("{}{}.csv", "a".repeat(249), "😀".repeat(10));
        let cut = name(&mixed);
        assert_eq!(cut, format!("{}.csv", "a".repeat(124)));
        let mixed = format!("{}{}.csv", "a".repeat(100), "€".repeat(100));
        let cut = name(&mixed);
        assert_eq!(cut, format!("{}{}.csv", "a".repeat(100), "€".repeat(24)));
        let mixed = format!("{}{}.csv", "a".repeat(20), "€".repeat(200));
        let cut = name(&mixed);
        // 20 + 3 × 77 + 4 bytes: one more would be past 255.
        assert_eq!(cut, format!("{}{}.csv", "a".repeat(20), "€".repeat(77)));
        // A long extension is cut with the rest, by bytes too.
        let odd = format!("a.{}", "é".repeat(200));
        assert_eq!(name(&odd), format!("a.{}", "é".repeat(126)));
        for given in [&"€".repeat(300), &format!("{}.tar.gz", "ü".repeat(300)), &format!("x{}", "😀".repeat(300))] {
            let cut = name(given);
            assert!(cut.len() <= NAME_BYTES && cut.chars().count() <= NAME_MOST, "{cut}");
        }
    }

    #[test]
    fn a_type_must_be_one() {
        for (given, typed) in [
            ("text/plain", "text/plain"),
            ("Text/CSV", "text/csv"),
            ("text/csv; charset=utf-8", "text/csv; charset=utf-8"),
            ("text/csv;Charset=utf-8", "text/csv; charset=utf-8"),
            ("application/vnd.example+json", "application/vnd.example+json"),
            ("application/json", "application/json"),
            (" image/png ", "image/png"),
        ] {
            assert_eq!(mime(given), typed, "{given:?}");
        }
        for not in ["", "text", "text/", "/plain", "text/plain/x", "text/pl ain", "text/html\r\nx: y", "text/plain; charset", "text/plain; a=\"b\"", "téxt/plain", "text/plain;", "a/b\u{0}"] {
            assert_eq!(mime(not), NO_MIME, "{not:?}");
        }
        assert_eq!(mime(&format!("text/{}", "a".repeat(128))), NO_MIME);
    }

    #[test]
    fn a_type_a_browser_runs_script_in_is_not_kept() {
        for scripted in [
            "text/html",
            "TEXT/HTML; charset=utf-8",
            "application/xhtml+xml",
            "image/svg+xml",
            "text/xml",
            "application/xml",
            "application/rss+xml",
            "text/xsl",
            "application/xslt+xml",
            "text/javascript",
            "application/javascript",
            "application/x-javascript",
            "application/ecmascript",
            "text/jscript",
            "text/vbscript",
            "application/hta",
            "application/x-shockwave-flash",
            "text/x-component",
            "multipart/x-mixed-replace",
            "multipart/related",
            "Message/RFC822",
        ] {
            assert_eq!(mime(scripted), NO_MIME, "{scripted}");
        }
    }

    #[test]
    fn a_file_is_ready_with_text_or_base64_and_not_both() {
        let text = File::text("../notes.txt", "text/plain", "one\ntwo\n");
        assert_eq!(text.ready(), Ok(Ready { name: "notes.txt".into(), mime: "text/plain".into(), bytes: b"one\ntwo\n".to_vec() }));
        assert_eq!(text.clone().into_ready(), text.ready());
        let bytes = File::bytes("a.bin", "nonsense", &[0, 1, 2, 255]);
        assert_eq!(bytes.base64.as_deref(), Some("AAEC/w=="));
        assert_eq!(bytes.ready(), Ok(Ready { name: "a.bin".into(), mime: NO_MIME.into(), bytes: vec![0, 1, 2, 255] }));
        let both = File { base64: Some("Zg==".into()), ..text.clone() };
        assert_eq!(both.ready(), Err("it has both text and base64".into()));
        assert_eq!(File::default().ready(), Err("it has neither text nor base64".into()));
        let invalid = File { base64: Some("Zh==".into()), ..File::default() };
        assert_eq!(invalid.ready(), Err("its base64 is not valid".into()));
        // Empty is a file too.
        assert_eq!(File::text("", "", "").ready().map(|ready| (ready.name, ready.bytes)), Ok((NO_NAME.into(), Vec::new())));
    }

    #[test]
    fn a_file_larger_than_the_most_is_not_ready() {
        assert_eq!(TOO_LARGE, cannot(LARGER));
        assert_eq!(MOST, 8 * 1024 * 1024, "{TOO_LARGE}");
        let large = Err(LARGER.to_string());
        assert_eq!(File::text("a", "text/plain", "a".repeat(MOST)).ready().map(|ready| ready.bytes.len()), Ok(MOST));
        assert_eq!(File::text("a", "text/plain", "a".repeat(MOST + 1)).ready(), large);
        assert_eq!(File::bytes("a", "", &vec![7; MOST]).ready().map(|ready| ready.bytes.len()), Ok(MOST));
        assert_eq!(File::bytes("a", "", &vec![7; MOST + 1]).ready(), large);
        // Known from its length, before it is decoded: this is not base64, and is too large.
        assert_eq!(File { base64: Some("!".repeat(MOST * 2)), ..File::default() }.ready(), large);
        // Too large is said before both.
        assert_eq!(File { base64: Some("a".into()), ..File::text("a", "", "a".repeat(MOST + 1)) }.ready(), large);
    }

    #[test]
    fn a_file_larger_than_the_most_is_written_as_why_there_is_none() {
        let large = Saved::from(File::text("a", "text/plain", "\"".repeat(MOST + 1)));
        assert_eq!(serde_json::to_value(&large).unwrap(), json!({"error": TOO_LARGE}));
        let large = Saved::from(File::bytes("a", "", &vec![0; MOST + 1]));
        assert_eq!(serde_json::to_value(&large).unwrap(), json!({"error": TOO_LARGE}));
        assert_eq!(answer(serde_json::to_value(&large).unwrap()), Err(TOO_LARGE.into()));
        // The most there can be is sent, and fits in a reply, escaped or as base64.
        let most = Saved::from(File::bytes("a", "", &vec![0xff; MOST]));
        let json = serde_json::to_vec(&most).unwrap();
        assert!(json.len() < abi::REPLY_MOST as usize, "{}", json.len());
        assert_eq!(answer(serde_json::from_slice(&json).unwrap()).map(|ready| ready.bytes.len()), Ok(MOST));
        // Text whose JSON would not fit is written as base64, and is the same file.
        for text in ["\u{1}".repeat(MOST), "\"".repeat(MOST), format!("{}é", "\\".repeat(MOST - 2))] {
            let json = serde_json::to_vec(&Saved::from(File::text("a.txt", "text/plain", text.clone()))).unwrap();
            assert!(json.len() < abi::REPLY_MOST as usize, "{}", json.len());
            let read: Value = serde_json::from_slice(&json).unwrap();
            assert!(read["text"].is_null() && read["base64"].is_string());
            assert_eq!(answer(read).map(|ready| ready.bytes), Ok(text.into_bytes()));
        }
        // A name and a type of any length are written as they are made and checked, so they
        // are short, and the file still fits.
        let file = File { name: format!("{}notes.txt", "\u{1}".repeat(3 * 1024 * 1024)), mime: format!("text/plain; a={}", "\u{1}".repeat(3 * 1024 * 1024)), ..File::text("", "", "\"".repeat(MOST)) };
        assert!(escaped_len(&file.name) > 18 * 1024 * 1024 && escaped_len(&file.mime) > 18 * 1024 * 1024);
        let json = serde_json::to_vec(&Saved::from(file)).unwrap();
        assert!(json.len() < abi::REPLY_MOST as usize, "{}", json.len());
        let ready = answer(serde_json::from_slice(&json).unwrap()).unwrap();
        assert_eq!((ready.name.as_str(), ready.mime.as_str(), ready.bytes.len()), ("notes.txt", NO_MIME, MOST));
        // Text whose JSON fits is written as text, however much is escaped.
        let quotes = "\"".repeat(7 * 1024 * 1024);
        let json = serde_json::to_vec(&Saved::from(File::text("a.txt", "text/plain", quotes.clone()))).unwrap();
        assert!(json.len() < abi::REPLY_MOST as usize);
        let read: Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(read["text"].as_str(), Some(quotes.as_str()));
        // How long it is as JSON is worked out as `serde_json` writes it.
        for text in ["", "a", "\"\\\n\r\t\u{8}\u{c}", "\u{0}\u{1f}\u{7f}é😀"] {
            assert_eq!(escaped_len(text), serde_json::to_string(text).unwrap().len(), "{text:?}");
        }
    }

    #[test]
    fn what_is_saved_is_a_file_or_why_there_is_none_as_json() {
        let file = File::text("notes.txt", "text/plain", "hi");
        assert_eq!(serde_json::to_value(Saved::from(file.clone())).unwrap(), json!({"name": "notes.txt", "mime": "text/plain", "text": "hi"}));
        assert_eq!(serde_json::to_value(Saved::File(File::bytes("a", "b/c", b"hi"))).unwrap(), json!({"name": "a", "mime": "b/c", "base64": "aGk="}));
        assert_eq!(serde_json::to_value(Saved::error("no notes")).unwrap(), json!({"error": "no notes"}));
        let read = |json: &str| serde_json::from_str::<Saved>(json).ok();
        assert_eq!(read(r#"{"name": "notes.txt", "mime": "text/plain", "text": "hi"}"#), Some(Saved::File(file.clone())));
        assert_eq!(read(r#"{"name": "a", "mime": "b/c", "base64": "aGk=", "text": null}"#), Some(Saved::File(File::bytes("a", "b/c", b"hi"))));
        assert_eq!(read(r#"{"error": "no notes"}"#), Some(Saved::error("no notes")));
        // Each survives being written and read.
        for saved in [Saved::from(file), Saved::error("why"), Saved::from(File::bytes("a", "b/c", &[1, 2]))] {
            assert_eq!(read(&serde_json::to_string(&saved).unwrap()), Some(saved));
        }
    }

    #[test]
    fn an_answer_with_an_error_is_why_there_is_no_file() {
        let read = |answer: Value| Saved::from_value(answer);
        // Whatever its value, and whatever else is there.
        assert_eq!(read(json!({"error": 5})), Ok(Saved::error(NO_REASON)));
        assert_eq!(read(json!({"error": null})), Ok(Saved::error(NO_REASON)));
        assert_eq!(read(json!({"error": {"why": "x"}})), Ok(Saved::error(NO_REASON)));
        assert_eq!(read(json!({"error": "no", "name": "a", "mime": "b/c", "text": "hi"})), Ok(Saved::error("no")));
        assert_eq!(read(json!({"error": "no", "other": 1})), Ok(Saved::error("no")));
        assert_eq!(answer(json!({"error": "no", "name": "a", "mime": "b/c", "text": "hi"})), Err("no".into()));
        assert_eq!(answer(json!({"error": 5})), Err(NO_REASON.into()));
    }

    #[test]
    fn an_answer_that_is_not_a_file_is_refused() {
        for not in [
            json!(5),
            json!("a"),
            json!(null),
            json!([]),
            json!(["a", "b/c", "hi"]),
            json!({}),
            json!({"name": "a"}),
            json!({"mime": "b/c", "text": "hi"}),
            json!({"name": 5, "mime": "b/c", "text": "hi"}),
            json!({"name": "a", "mime": null, "text": "hi"}),
            json!({"name": "a", "mime": "b/c", "text": 5}),
            json!({"name": "a", "mime": "b/c", "base64": ["aGk="]}),
            json!({"name": "a", "mime": "b/c", "text": "hi", "size": 2}),
            json!({"File": {"name": "a", "mime": "b/c", "text": "hi"}}),
        ] {
            assert_eq!(Saved::from_value(not.clone()), Err(NOT_A_FILE.into()), "{not}");
            assert_eq!(answer(not.clone()), Err(NOT_A_FILE.into()), "{not}");
            assert!(serde_json::from_value::<Saved>(not.clone()).is_err(), "{not}");
        }
    }

    #[test]
    fn an_answer_is_a_file_ready_to_save_or_what_the_reader_is_told() {
        assert_eq!(answer(json!({"name": "../a.csv", "mime": "text/csv", "text": "a,b"})), Ok(Ready { name: "a.csv".into(), mime: "text/csv".into(), bytes: b"a,b".to_vec() }));
        assert_eq!(answer(json!({"name": "a", "mime": "b/c", "text": "x", "base64": "eA=="})), Err("The file cannot be saved: it has both text and base64.".into()));
        assert_eq!(answer(json!({"name": "a", "mime": "b/c"})), Err("The file cannot be saved: it has neither text nor base64.".into()));
        assert_eq!(answer(json!({"name": "a", "mime": "b/c", "base64": "Zh=="})), Err("The file cannot be saved: its base64 is not valid.".into()));
        assert_eq!(answer(json!({"name": "a", "mime": "b/c", "base64": "A".repeat(MOST / 3 * 4 + 8)})), Err(TOO_LARGE.into()));
        assert_eq!(answer(json!({"error": "  "})), Err(NO_REASON.into()));
    }

    #[test]
    fn why_there_is_no_file_is_cut_short_if_it_is_long() {
        assert_eq!(said(" No notes. "), "No notes.");
        assert_eq!(said(""), NO_REASON);
        let long = format!("{} {}", "é".repeat(WHY_MOST - 1), "b".repeat(50));
        assert_eq!(said(&long), format!("{}…", "é".repeat(WHY_MOST - 1)));
        assert_eq!(said(&"a".repeat(WHY_MOST)), "a".repeat(WHY_MOST));
    }

    #[test]
    fn only_a_name_of_the_plugin_that_it_takes_is_asked_for_a_file() {
        let takes = ["notes/save".to_string(), "crusti/changed".to_string()];
        assert!(taken("notes", &takes, "notes/save"));
        for (plugin, name) in [("notes", "notes/other"), ("notes", "crusti/changed"), ("other", "notes/save"), ("note", "notes/save"), ("notes", "notes/"), ("notes", "notes")] {
            assert!(!taken(plugin, &takes, name), "{plugin} {name}");
        }
        assert!(!taken("notes", &[], "notes/save"));
    }

    #[test]
    fn a_download_keeps_only_an_action_of_its_plugin() {
        let download = |name: &str| Node::Download { text: "Save".into(), title: None, act: Action { name: name.into(), args: json!({"day": 1}) } };
        let mut view: View = vec![download("notes/save"), download("other/save"), download("crusti/changed"), Node::Group(vec![download("other/save")])];
        own(&mut view, "notes");
        assert_eq!(view[0], download("notes/save"));
        // The others stay, with an action that names nothing, which the core draws disabled.
        assert_eq!(view[1], Node::Download { text: "Save".into(), title: None, act: Action::default() });
        assert_eq!(view[2], Node::Download { text: "Save".into(), title: None, act: Action::default() });
        assert_eq!(view[3], Node::Group(vec![Node::Download { text: "Save".into(), title: None, act: Action::default() }]));
        let json = serde_json::to_string(&view[..1]).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view[..1]);
        // A download with fields missing is still read.
        let read: View = serde_json::from_str(r#"[{"Download": {"text": "Save"}}]"#).unwrap();
        assert_eq!(read, vec![Node::Download { text: "Save".into(), title: None, act: Action::default() }]);
    }

    /// A made-up plugin that saves its notes as text, once it has read them.
    static NOTES: Plugin = Plugin { takes: &[("notes/save", save), ("notes/large", large)], data: &[("notes/list", "notes/list")], ..Plugin::named("notes") };

    fn save(args: &Value) -> Option<Value> {
        answered(args, |message: &Message| match data::fetched::<Vec<String>>("notes/list", "") {
            // Read, so the core fetches it and asks again.
            Fetched::Loading => None,
            Fetched::Loaded(notes) => {
                let heading = message.args["heading"].as_str().unwrap_or("Notes");
                Some(Saved::from(File::text("notes.txt", "text/plain; charset=utf-8", format!("{heading}\n{}\n", notes.join("\n")))))
            }
            _ => Some(Saved::error("The notes could not be fetched.")),
        })
    }

    fn large(args: &Value) -> Option<Value> {
        answered(args, |_: &Message| Some(Saved::from(File::text("large.txt", "text/plain", "a".repeat(MOST + 1)))))
    }

    #[test]
    fn a_plugin_builds_a_file_once_it_has_what_it_reads() {
        assert_eq!(NOTES.manifest().takes, ["notes/save", "notes/large"]);
        let message = serde_json::to_value(Message { args: json!({"heading": "Mine"}), now: "2026-12-13T00:00:00.000Z".into() }).unwrap();
        // Nothing yet, and what it read is noted, for the core to fetch.
        data::read();
        assert_eq!(NOTES.ask("notes/save", &message), None);
        assert_eq!(data::read(), [("notes/list".to_string(), String::new())]);
        data::give("notes/list", "", Given::Loaded(r#"["one", "two"]"#.into()));
        let ready = answer(NOTES.ask("notes/save", &message).unwrap());
        assert_eq!(ready, Ok(Ready { name: "notes.txt".into(), mime: "text/plain; charset=utf-8".into(), bytes: b"Mine\none\ntwo\n".to_vec() }));
        data::give("notes/list", "", Given::Failed);
        assert_eq!(NOTES.ask("notes/save", &message), Some(json!({"error": "The notes could not be fetched."})));
        // A file too large to save is answered as why there is none.
        assert_eq!(NOTES.ask("notes/large", &message), Some(json!({"error": TOO_LARGE})));
    }
}
