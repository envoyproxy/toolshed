use super::stream::{Conn, Plain, io_error};
use super::{Context, Failure, Outcome, tcp, tls, unix};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::io::ErrorKind;

/// Most of a response that is ever read.
const MAX_RESPONSE: usize = 64 * 1024;
/// Most that can be looked for in one.
const MAX_WANTED: usize = 4096;

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    #[default]
    Get,
    Head,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Status {
    One(u16),
    Many(Vec<u16>),
}

impl Status {
    fn codes(&self) -> &[u16] {
        match self {
            Status::One(code) => std::slice::from_ref(code),
            Status::Many(codes) => codes,
        }
    }

    fn matches(&self, code: u16) -> bool {
        match self {
            Status::One(wanted) => *wanted == code,
            Status::Many(wanted) => wanted.contains(&code),
        }
    }
}

/// The handshake of RFC 6455, section 1.3. The key need not be secret, so
/// a fixed one is sent and the answer to it is known in advance.
const WEBSOCKET_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const WEBSOCKET_ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

/// An HTTP/1.1 request, over TCP or a unix socket and optionally TLS, whose
/// response status (and optionally body) matches. Redirects are not
/// followed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Http {
    /// Unix socket to connect to, instead of `host`/`port`.
    pub unix: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    #[serde(default = "root")]
    pub path: String,
    #[serde(default)]
    pub method: Method,
    /// `Host` header to send, when it should differ from the target.
    pub authority: Option<String>,
    /// Extra request headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Accepted status code, or list of codes. Defaults to 200, or to 101
    /// for a websocket.
    pub status: Option<Status>,
    /// Open a websocket: ask to upgrade the connection, and require the
    /// server to complete the handshake. Nothing is sent over it.
    #[serde(default)]
    pub websocket: bool,
    /// Speak TLS: `true`, or options for how the server is verified.
    pub tls: Option<tls::Setting>,
    /// Substring the response body must contain.
    pub body_contains: Option<String>,
}

fn root() -> String {
    "/".to_string()
}

/// Whether `byte` may appear in an HTTP field name (RFC 9110 `tchar`).
fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_control())
}

impl Http {
    pub fn validate(&self) -> Result<(), String> {
        match (&self.unix, &self.host, self.port) {
            (Some(path), None, None) => unix::validate(path)?,
            (Some(_), _, _) => return Err("http: unix excludes host and port".to_string()),
            (None, host, Some(port)) => {
                tcp::validate(host.as_deref().unwrap_or(tcp::LOCALHOST), port)
                    .map_err(|e| format!("http: {e}"))?
            }
            (None, _, None) => return Err("http: one of unix or port is required".to_string()),
        }
        // What may be sent as it is in a request line: the characters of a
        // path and query, with anything else to be written percent-encoded.
        let sendable = |c: char| c.is_ascii_graphic() && !"\"#<>\\^`{|}".contains(c);
        if !self.path.starts_with('/') || !self.path.chars().all(sendable) {
            return Err(
                "http: path must start with / and be as it is sent, percent-encoded where needed"
                    .to_string(),
            );
        }
        // A host, and perhaps a port, as in a URL.
        let hostlike = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
        if self
            .authority
            .as_ref()
            .is_some_and(|authority| authority.is_empty() || !authority.chars().all(hostlike))
        {
            return Err("http: authority must be a host, or a host and port".to_string());
        }
        // Names are the same name however they are capitalised.
        let mut names: Vec<String> = self
            .headers
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        names.sort();
        if names.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("http: a header is set more than once".to_string());
        }
        if names.iter().any(|name| name == "upgrade") {
            return Err("http: upgrade cannot be set, use websocket".to_string());
        }
        // A body that is asked to be searched is asked for as it is.
        let coded = self.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("accept-encoding") && !value.eq_ignore_ascii_case("identity")
        });
        if self.body_contains.is_some() && coded {
            return Err("http: accept-encoding cannot be set with body_contains".to_string());
        }
        if self
            .body_contains
            .as_ref()
            .is_some_and(|wanted| wanted.len() > MAX_WANTED)
        {
            return Err("http: body_contains must be at most 4096 bytes".to_string());
        }
        let headers = self.headers.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        for (name, value) in headers {
            if name.is_empty() || !name.bytes().all(is_token) {
                return Err("http: a header name is not valid".to_string());
            }
            if name.eq_ignore_ascii_case("host") {
                return Err("http: set the Host header with authority".to_string());
            }
            // No body is ever sent, so a server told to expect one waits.
            if ["content-length", "transfer-encoding", "expect"]
                .iter()
                .any(|body| name.eq_ignore_ascii_case(body))
            {
                return Err(
                    "http: content-length, transfer-encoding and expect cannot be set, \
                     as no body is sent"
                        .to_string(),
                );
            }
            // Printable, and with nothing around it to be trimmed away.
            if has_control(value) || !value.is_ascii() || value.trim() != value {
                return Err("http: a header value is not valid".to_string());
            }
        }
        if let Some(options) = self.tls.as_ref().and_then(tls::Setting::options) {
            let name = match &self.unix {
                Some(_) => "localhost",
                None => self.host.as_deref().unwrap_or(tcp::LOCALHOST),
            };
            options
                .validate_for(name)
                .map_err(|e| format!("http: {e}"))?;
        }
        if self.body_contains.as_deref() == Some("") {
            return Err("http: body_contains must not be empty".to_string());
        }
        // A status that never has a body cannot have this in it.
        if self.body_contains.is_some()
            && self
                .status
                .as_ref()
                .is_some_and(|status| status.codes().iter().all(|c| matches!(c, 101 | 204 | 304)))
        {
            return Err("http: body_contains needs a status that has a body".to_string());
        }
        match &self.status {
            Some(Status::Many(codes)) if codes.is_empty() => {
                return Err("http: status must not be an empty list".to_string());
            }
            // Of the 1xx, only 101 is ever a final answer.
            Some(status) if !status.codes().iter().all(|c| matches!(c, 101 | 200..=599)) => {
                return Err("http: status must be 101, or between 200 and 599".to_string());
            }
            _ => {}
        }
        if self.websocket {
            // The handshake is the test: it ends in a 101, or has failed.
            if self.method != Method::Get || self.body_contains.is_some() || self.status.is_some() {
                return Err("http: websocket excludes method, status and body_contains".to_string());
            }
            let reserved = |name: &String| {
                let name = name.to_ascii_lowercase();
                name == "connection" || name == "upgrade" || name.starts_with("sec-websocket-")
            };
            if self.headers.keys().any(reserved) {
                return Err(
                    "http: websocket sets connection, upgrade and sec-websocket-* itself"
                        .to_string(),
                );
            }
        }
        if self.method == Method::Head && self.body_contains.is_some() {
            return Err("http: body_contains cannot be used with HEAD".to_string());
        }
        Ok(())
    }

    fn request(&self) -> String {
        let method = match self.method {
            Method::Get => "GET",
            Method::Head => "HEAD",
        };
        let authority = match (&self.authority, &self.unix) {
            (Some(authority), _) => authority.clone(),
            (None, Some(_)) => "localhost".to_string(),
            (None, None) => {
                let host = self.host.as_deref().unwrap_or(tcp::LOCALHOST);
                let port = self.port.unwrap_or_default();
                if host.contains(':') {
                    format!("[{host}]:{port}")
                } else {
                    format!("{host}:{port}")
                }
            }
        };
        let mut request = format!("{method} {} HTTP/1.1\r\nHost: {authority}\r\n", self.path);
        let sets = |name: &str| self.headers.keys().any(|k| k.eq_ignore_ascii_case(name));
        if self.websocket {
            request.push_str(&format!(
                "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {WEBSOCKET_KEY}\r\n"
            ));
        } else if !sets("connection") {
            request.push_str("Connection: close\r\n");
        }
        if !sets("user-agent") {
            request.push_str("User-Agent: toolshed-healthcheck\r\n");
        }
        for (name, value) in &self.headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        request
    }

    pub fn run(&self, ctx: &Context) -> Outcome {
        let (stream, name) = match &self.unix {
            Some(path) => (Plain::Unix(unix::connect(path, ctx)?), "localhost"),
            None => {
                let host = self.host.as_deref().unwrap_or(tcp::LOCALHOST);
                let stream = tcp::connect(host, self.port.unwrap_or_default(), ctx)?;
                (Plain::Tcp(stream), host)
            }
        };
        let answer = match self.tls.as_ref().and_then(tls::Setting::options) {
            Some(options) => {
                let mut stream = tls::connect(stream, &options, name, ctx)?;
                self.exchange(stream.as_mut(), ctx)
            }
            None => self.exchange(&mut { stream }, ctx),
        };
        match answer? {
            Answer::Yes => Ok(()),
            Answer::No(reason) => Err(Failure::no(reason)),
        }
    }

    fn exchange(&self, stream: &mut dyn Conn, ctx: &Context) -> Result<Answer, String> {
        // Each write, like each read below, gets only the time that is
        // left, so a peer that keeps making slow progress cannot outlast
        // the deadline.
        let request = self.request();
        let mut unsent = request.as_bytes();
        while !unsent.is_empty() {
            stream.limit(ctx)?;
            match stream.write(unsent) {
                Ok(0) => return Err("connection closed before the request was sent".to_string()),
                Ok(n) => unsent = &unsent[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error(e)),
            }
        }

        let mut incoming = Incoming {
            stream,
            ctx,
            read: 0,
        };
        let mut received = Vec::new();
        let head = loop {
            if let Some(end) = find(&received, b"\r\n\r\n") {
                let head = Head::parse(&received[..end])?;
                received.drain(..end + 4);
                // Interim responses (100 Continue, 103 Early Hints) precede
                // the real one. 101 is final: the protocol has changed.
                if (100..200).contains(&head.code) && head.code != 101 {
                    continue;
                }
                break head;
            }
            if incoming.more(&mut received)? {
                return Err("connection closed before a response".to_string());
            }
        };
        // Where its body ends is part of what a response says of itself,
        // and one that does not say so in a way that can be read is not
        // well formed, whether or not the body is then looked at.
        let framing = Framing::of(&head)?;
        let expected = match &self.status {
            Some(status) => status.matches(head.code),
            None if self.websocket => head.code == 101,
            None => head.code == 200,
        };
        if !expected {
            return Ok(Answer::No(format!("status {}", head.code)));
        }
        if self.websocket {
            return Ok(if head.is_websocket_upgrade() {
                Answer::Yes
            } else {
                Answer::No("not a websocket handshake".to_string())
            });
        }
        let Some(wanted) = &self.body_contains else {
            return Ok(Answer::Yes);
        };

        // The body is searched as it was sent, so it has to have been sent
        // as it is.
        if head
            .list("content-encoding")
            .any(|coding| !coding.is_empty() && !coding.eq_ignore_ascii_case("identity"))
        {
            return Err("unsupported content coding".to_string());
        }
        // And only once all of it is here, whichever way that is told: what
        // is found in part of a body says nothing of a body that then turns
        // out to be cut short, or not to be one.
        let body = loop {
            let (body, complete) = framing.body(&received)?;
            if complete {
                break body;
            }
            if incoming.more(&mut received)? {
                // The end of the connection is the end of a body that has
                // no other, and the loss of the rest of one that has.
                if framing == Framing::Close {
                    break received;
                }
                return Err("connection closed before the body ended".to_string());
            }
        };
        Ok(if find(&body, wanted.as_bytes()).is_some() {
            Answer::Yes
        } else {
            Answer::No("body does not match".to_string())
        })
    }
}

/// What an exchange established. Failing to complete one is neither.
enum Answer {
    Yes,
    No(String),
}

/// A response as it arrives: read a piece at a time, each within the time
/// that is left, and no more of it than `MAX_RESPONSE` in all.
struct Incoming<'a> {
    stream: &'a mut dyn Conn,
    ctx: &'a Context,
    read: usize,
}

impl Incoming<'_> {
    /// Read more onto `received`. `true` at the end of the connection.
    fn more(&mut self, received: &mut Vec<u8>) -> Result<bool, String> {
        let mut buf = [0u8; 4096];
        loop {
            self.stream.limit(self.ctx)?;
            match self.stream.read(&mut buf) {
                Ok(0) => return Ok(true),
                Ok(n) => {
                    self.read += n;
                    // Counted once it is over, so that a response of just
                    // the size allowed can still be seen to end.
                    if self.read > MAX_RESPONSE {
                        return Err("response too large".to_string());
                    }
                    received.extend_from_slice(&buf[..n]);
                    return Ok(false);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error(e)),
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Optional whitespace, as HTTP has it: spaces and tabs, and nothing else.
fn trim_ows(mut bytes: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = bytes {
        bytes = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = bytes {
        bytes = rest;
    }
    bytes
}

fn trim_end_ows(mut bytes: &[u8]) -> &[u8] {
    while let [rest @ .., b' ' | b'\t'] = bytes {
        bytes = rest;
    }
    bytes
}

/// The status line and header fields of a response, once they are known to
/// be well formed. Everything that is asked of a response's headers is
/// asked of this, so that nothing is asked of a line that is not one.
#[derive(Debug, PartialEq)]
struct Head {
    /// HTTP/1.1, as against 1.0.
    current: bool,
    code: u16,
    /// Names in lower case, values with the whitespace around them gone.
    fields: Vec<(String, String)>,
}

impl Head {
    fn parse(head: &[u8]) -> Result<Head, String> {
        let malformed = || "malformed response".to_string();
        let mut lines = Vec::new();
        let mut rest = head;
        while let Some(end) = find(rest, b"\r\n") {
            lines.push(&rest[..end]);
            rest = &rest[end + 2..];
        }
        lines.push(rest);
        // Lines end in CR LF, and neither is found anywhere else.
        if lines
            .iter()
            .any(|line| line.contains(&b'\r') || line.contains(&b'\n'))
        {
            return Err(if lines[0].contains(&b'\r') || lines[0].contains(&b'\n') {
                "malformed status line".to_string()
            } else {
                malformed()
            });
        }
        let (current, code) = status_line(lines[0])?;
        let mut fields = Vec::new();
        for line in &lines[1..] {
            // A name, a colon directly after it, and a value. A line that
            // begins with whitespace is the continuation of the one before
            // in a form long since done away with, and is refused with the
            // rest of what is not this.
            let colon = line.iter().position(|b| *b == b':').ok_or_else(malformed)?;
            let (name, value) = (&line[..colon], trim_ows(&line[colon + 1..]));
            if name.is_empty() || !name.iter().all(|b| is_token(*b)) || value.contains(&0) {
                return Err(malformed());
            }
            fields.push((
                String::from_utf8_lossy(name).to_ascii_lowercase(),
                String::from_utf8_lossy(value).into_owned(),
            ));
        }
        Ok(Head {
            current,
            code,
            fields,
        })
    }

    /// The values of the header `name`, which is given in lower case.
    fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.fields
            .iter()
            .filter(move |(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of the header `name`, if it is there once and only once.
    fn only<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        let mut values = self.values(name);
        let first = values.next()?;
        values.next().is_none().then_some(first)
    }

    /// The members of the lists that the headers `name` between them hold.
    fn list<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.values(name)
            .flat_map(|value| value.split(','))
            .map(|member| member.trim_matches([' ', '\t']))
    }

    /// Whether this completes the websocket handshake that was asked for
    /// (RFC 6455, section 4.1): a 101 from HTTP/1.1, the upgrade and the
    /// answer to the key each said once and rightly, and nothing chosen
    /// that was not offered.
    fn is_websocket_upgrade(&self) -> bool {
        self.current
            && self.code == 101
            && self
                .only("upgrade")
                .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
            && self
                .list("connection")
                .any(|token| token.eq_ignore_ascii_case("upgrade"))
            && self.only("sec-websocket-accept") == Some(WEBSOCKET_ACCEPT)
            && self.values("sec-websocket-protocol").next().is_none()
            && self.values("sec-websocket-extensions").next().is_none()
    }
}

/// Read `HTTP/1.1 200`, then a space and whatever the server cares to say,
/// which need not be text and is not read.
fn status_line(line: &[u8]) -> Result<(bool, u16), String> {
    let malformed = || "malformed status line".to_string();
    let (current, rest) = match (
        line.strip_prefix(b"HTTP/1.1 "),
        line.strip_prefix(b"HTTP/1.0 "),
    ) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ => return Err(malformed()),
    };
    let (code, after) = rest.split_at(rest.len().min(3));
    if code.len() != 3
        || !code.iter().all(u8::is_ascii_digit)
        || !matches!(after.first(), None | Some(b' '))
    {
        return Err(malformed());
    }
    let code = code
        .iter()
        .fold(0u16, |code, digit| code * 10 + u16::from(digit - b'0'));
    // There are no others.
    if !(100..=599).contains(&code) {
        return Err(malformed());
    }
    Ok((current, code))
}

/// How a response says where its body ends.
#[derive(Debug, PartialEq)]
enum Framing {
    Chunked,
    Length(usize),
    /// Neither: the body runs to the end of the connection.
    Close,
}

impl Framing {
    fn of(head: &Head) -> Result<Framing, String> {
        // These never have a body, whatever their headers say.
        if matches!(head.code, 100..=199 | 204 | 304) {
            return Ok(Framing::Length(0));
        }
        // A transfer coding comes before any length, as it does for a
        // server. Chunked alone is all that is understood: under any other
        // the body is not what was sent, and under none that ends in
        // chunked there is no telling where it ends. HTTP/1.0 has no
        // transfer codings, and a response that claims one is not to be
        // relied on for where it ends.
        let mut codings = head.list("transfer-encoding").peekable();
        if codings.peek().is_some() {
            return match (codings.next(), codings.next()) {
                (Some(coding), None) if head.current && coding.eq_ignore_ascii_case("chunked") => {
                    Ok(Framing::Chunked)
                }
                _ => Err("unsupported transfer coding".to_string()),
            };
        }
        // A length that cannot be read, or two that disagree, leaves no
        // telling where the body ends: better no answer than a guess.
        let mut length = None;
        for value in head.list("content-length") {
            let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
            match (
                digits.then(|| value.parse::<usize>().ok()).flatten(),
                length,
            ) {
                (Some(new), Some(old)) if new != old => {
                    return Err("malformed response".to_string());
                }
                (Some(new), _) => length = Some(new),
                (None, _) => return Err("malformed response".to_string()),
            }
        }
        Ok(length.map_or(Framing::Close, Framing::Length))
    }

    /// The body within what has been `received` after the headers, and
    /// whether that is all of it.
    fn body(&self, received: &[u8]) -> Result<(Vec<u8>, bool), String> {
        Ok(match self {
            Framing::Chunked => dechunk(received)?,
            Framing::Length(length) => {
                let end = received.len().min(*length);
                (received[..end].to_vec(), received.len() >= *length)
            }
            Framing::Close => (received.to_vec(), false),
        })
    }
}

/// Decode a chunked body as far as it has arrived, and say whether it has
/// ended, at its last chunk. One that is not well formed is an error:
/// where it ends, and what it holds, cannot then be told.
fn dechunk(mut raw: &[u8]) -> Result<(Vec<u8>, bool), String> {
    /// A size, and whatever extensions a chunk may carry, fit well within.
    const MAX_LINE: usize = 256;
    let malformed = || "malformed response".to_string();
    let mut body = Vec::new();
    loop {
        let Some(eol) = find(raw, b"\r\n") else {
            // More of the line to come, unless it has run on too long.
            return if raw.len() > MAX_LINE {
                Err(malformed())
            } else {
                Ok((body, false))
            };
        };
        // Hex digits, with nothing before them, and at most a space
        // between them and whatever extension follows. However many
        // noughts lead them, they are no more of a number.
        let size = raw[..eol].split(|b| *b == b';').next().unwrap_or_default();
        let size = match raw[..eol].len() == size.len() {
            true => size,
            false => trim_end_ows(size),
        };
        if size.is_empty() || !size.iter().all(u8::is_ascii_hexdigit) {
            return Err(malformed());
        }
        let significant = size.iter().position(|b| *b != b'0');
        let size = &size[significant.unwrap_or(size.len() - 1)..];
        if size.len() > 8 {
            return Err(malformed());
        }
        let size = std::str::from_utf8(size)
            .ok()
            .and_then(|size| usize::from_str_radix(size, 16).ok())
            .ok_or_else(malformed)?;
        if size == 0 {
            return Ok((body, true));
        }
        let start = eol + 2;
        let end = start.checked_add(size).ok_or_else(malformed)?;
        if raw.len() < end {
            body.extend_from_slice(&raw[start..]);
            return Ok((body, false));
        }
        body.extend_from_slice(&raw[start..end]);
        // Each chunk ends as its size line did, or it is not a chunk.
        match &raw[end..raw.len().min(end + 2)] {
            b"\r\n" => raw = &raw[end + 2..],
            b"" | b"\r" => return Ok((body, false)),
            _ => return Err(malformed()),
        }
    }
}

impl fmt::Display for Http {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.unix {
            Some(path) => write!(f, "http unix:{path} {}", self.path)?,
            None => write!(
                f,
                "http {}:{}{}",
                self.host.as_deref().unwrap_or(tcp::LOCALHOST),
                self.port.unwrap_or_default(),
                self.path
            )?,
        }
        if self.tls.as_ref().and_then(tls::Setting::options).is_some() {
            write!(f, " tls")?;
        }
        if self.websocket {
            write!(f, " websocket")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;
    use tempfile::TempDir;

    fn ctx() -> Context {
        Context::new(false, Duration::from_secs(2))
    }

    fn read_request<S: Read>(stream: &mut S) -> String {
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while find(&request, b"\r\n\r\n").is_none() {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        String::from_utf8(request).unwrap()
    }

    /// Serve `response` once on loopback, returning the port and the request.
    fn serve(response: &'static [u8]) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            stream.write_all(response).unwrap();
            tx.send(request).ok();
        });
        (port, rx)
    }

    fn probe(yaml: &str) -> Http {
        let probe: Http = serde_yaml::from_str(yaml).unwrap();
        probe.validate().unwrap();
        probe
    }

    #[test]
    fn matches_status_over_tcp() {
        let (port, requests) = serve(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok");
        assert_eq!(
            probe(&format!("{{port: {port}, path: /ready}}")).run(&ctx()),
            Ok(())
        );
        let request = requests.recv().unwrap();
        assert!(request.starts_with("GET /ready HTTP/1.1\r\n"), "{request}");
        assert!(request.contains(&format!("\r\nHost: 127.0.0.1:{port}\r\n")));
        assert!(request.contains("\r\nConnection: close\r\n"));
        assert!(request.contains("\r\nUser-Agent: toolshed-healthcheck\r\n"));
    }

    #[test]
    fn reports_only_the_status_on_mismatch() {
        let (port, _) = serve(b"HTTP/1.1 503 Service Unavailable\r\n\r\nsecret detail");
        let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
        assert_eq!(err, "status 503");
    }

    #[test]
    fn skips_interim_responses() {
        let (port, _) = serve(
            b"HTTP/1.1 103 Early Hints\r\nLink: </x>\r\n\r\nHTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n\r\nLIVE",
        );
        let yaml = format!("{{port: {port}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));

        let (port, _) = serve(b"HTTP/1.1 103 Early Hints\r\n\r\nHTTP/1.1 503 Nope\r\n\r\n");
        let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
        assert_eq!(err, "status 503");

        let (port, _) = serve(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
        let yaml = format!("{{port: {port}, status: 101}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
    }

    #[test]
    fn completes_a_websocket_handshake() {
        let (port, requests) = serve(
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nsec-websocket-accept:  s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
        );
        let yaml = format!("{{port: {port}, path: /ws, websocket: true}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        let request = requests.recv().unwrap();
        assert!(request.starts_with("GET /ws HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("\r\nConnection: Upgrade\r\n"));
        assert!(request.contains("\r\nUpgrade: websocket\r\n"));
        assert!(request.contains("\r\nSec-WebSocket-Version: 13\r\n"));
        assert!(request.contains("\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"));
        assert!(!request.contains("Connection: close"));
    }

    #[test]
    fn a_websocket_needs_the_handshake_completed() {
        // An upgrade the server did not actually negotiate.
        let (port, _) = serve(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
        let yaml = format!("{{port: {port}, websocket: true}}");
        assert_eq!(
            probe(&yaml).run(&ctx()).unwrap_err(),
            "not a websocket handshake"
        );

        let (port, _) = serve(
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: bm90IHRoZSBhbnN3ZXI=\r\n\r\n",
        );
        let yaml = format!("{{port: {port}, websocket: true}}");
        assert_eq!(
            probe(&yaml).run(&ctx()).unwrap_err(),
            "not a websocket handshake"
        );

        // The right answer, but without the upgrade it answers.
        for missing in [
            &b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"[..],
            &b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: h2c\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"[..],
            &b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: close\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"[..],
        ] {
            let (port, _) = serve(missing);
            let yaml = format!("{{port: {port}, websocket: true}}");
            assert_eq!(
                probe(&yaml).run(&ctx()).unwrap_err(),
                "not a websocket handshake"
            );
        }

        let (port, _) = serve(
            b"HTTP/1.1 101 Switching Protocols\r\nUPGRADE: WebSocket\r\nconnection: keep-alive, upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
        );
        let yaml = format!("{{port: {port}, websocket: true}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));

        let (port, _) = serve(b"HTTP/1.1 101 Switching Protocols\r\n\r\n");
        let yaml = format!("{{port: {port}, websocket: true}}");
        assert_eq!(
            probe(&yaml).run(&ctx()).unwrap_err(),
            "not a websocket handshake"
        );

        // An endpoint that serves plain HTTP instead.
        let (port, _) = serve(b"HTTP/1.1 200 OK\r\n\r\n");
        let yaml = format!("{{port: {port}, websocket: true}}");
        assert_eq!(probe(&yaml).run(&ctx()).unwrap_err(), "status 200");
    }

    #[test]
    fn reads_the_status_whatever_the_server_says_after_it() {
        for response in [
            &b"HTTP/1.1 200 Caf\xe9\r\n\r\n"[..],
            &b"HTTP/1.1 200\r\n\r\n"[..],
            &b"HTTP/1.1 200 \r\n\r\n"[..],
            &b"HTTP/1.0 200 all of this  is ignored\r\n\r\n"[..],
        ] {
            let (port, _) = serve(response);
            assert_eq!(probe(&format!("port: {port}")).run(&ctx()), Ok(()));
        }
        // A response that is not one is not a status that does not match.
        let (port, _) = serve(b"HTTP/1.1 999 Nope\r\n\r\n");
        let failure = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
        assert!(!failure.known, "{failure}");
    }

    #[test]
    fn a_websocket_may_not_choose_what_was_not_offered() {
        for chosen in [
            "Sec-WebSocket-Protocol: chat",
            "sec-websocket-extensions: permessage-deflate",
        ] {
            let response: &'static [u8] = Box::leak(
                format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n{chosen}\r\n\r\n"
                )
                .into_bytes()
                .into_boxed_slice(),
            );
            let (port, _) = serve(response);
            let yaml = format!("{{port: {port}, websocket: true}}");
            assert_eq!(
                probe(&yaml).run(&ctx()).unwrap_err(),
                "not a websocket handshake",
                "{chosen}"
            );
        }
    }

    #[test]
    fn a_configured_connection_header_replaces_the_default() {
        let (port, requests) = serve(b"HTTP/1.1 200 OK\r\n\r\n");
        let yaml = format!("{{port: {port}, headers: {{connection: keep-alive}}}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        let request = requests.recv().unwrap();
        assert!(request.contains("\r\nconnection: keep-alive\r\n"));
        assert!(!request.contains("Connection: close"));
    }

    #[cfg(feature = "tls")]
    #[test]
    fn speaks_tls() {
        use crate::probe::tls::tests::enabled::{CA, serve};
        let response = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nLIVE";
        let slow = || Context::new(false, Duration::from_secs(5));

        let port = serve(response);
        let yaml = format!("{{port: {port}, tls: {{ca: {CA}}}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&slow()), Ok(()));
        assert!(probe(&yaml).to_string().ends_with(" tls"));

        // Verified by default, and the system does not trust the test CA.
        let port = serve(response);
        let err = probe(&format!("{{port: {port}, tls: true}}"))
            .run(&slow())
            .unwrap_err();
        assert!(err.starts_with("tls: "), "{err}");

        let port = serve(response);
        let yaml = format!("{{port: {port}, tls: {{allow_untrusted: true}}}}");
        assert_eq!(probe(&yaml).run(&slow()), Ok(()));

        // A body that runs to the end of the connection.
        let port = serve(b"HTTP/1.1 200 OK\r\n\r\nDOWN");
        let yaml = format!("{{port: {port}, tls: {{ca: {CA}}}, body_contains: LIVE}}");
        assert_eq!(
            probe(&yaml).run(&slow()).unwrap_err(),
            "body does not match"
        );

        let port = serve(b"HTTP/1.1 503 Service Unavailable\r\n\r\n");
        let yaml = format!("{{port: {port}, tls: {{ca: {CA}}}}}");
        assert_eq!(probe(&yaml).run(&slow()).unwrap_err(), "status 503");
    }

    #[cfg(feature = "tls")]
    #[test]
    fn a_trickled_tls_record_cannot_outlast_the_deadline() {
        use crate::probe::tls::tests::enabled::{CA, trickle};
        // Each byte arrives well within the timeout, but the whole record
        // would take several seconds.
        let response = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nLIVE";
        let port = trickle(response, Duration::from_millis(60));
        let yaml = format!("{{port: {port}, tls: {{ca: {CA}}}}}");
        let short = Context::new(false, Duration::from_millis(400));
        let start = std::time::Instant::now();
        assert_eq!(probe(&yaml).run(&short), Err("timed out".into()));
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "{:?}",
            start.elapsed()
        );
    }

    #[cfg(feature = "tls")]
    #[test]
    fn opens_a_websocket_over_tls() {
        use crate::probe::tls::tests::enabled::{CA, serve};
        let port = serve(
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
        );
        let yaml = format!("{{port: {port}, tls: {{ca: {CA}}}, websocket: true}}");
        let slow = Context::new(false, Duration::from_secs(5));
        assert_eq!(probe(&yaml).run(&slow), Ok(()));
    }

    #[cfg(not(feature = "tls"))]
    #[test]
    fn a_build_without_tls_refuses_it() {
        let probe: Http = serde_yaml::from_str("{port: 1, tls: true}").unwrap();
        assert!(probe.validate().unwrap_err().contains("healthcheck-tls"));
        let probe: Http = serde_yaml::from_str("{port: 1, tls: false}").unwrap();
        assert!(probe.validate().is_ok());
    }

    #[test]
    fn accepts_a_list_of_statuses() {
        let (port, _) = serve(b"HTTP/1.1 204 No Content\r\n\r\n");
        let yaml = format!("{{port: {port}, status: [200, 204]}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
    }

    #[test]
    fn sends_method_authority_and_headers() {
        let (port, requests) = serve(b"HTTP/1.1 200 OK\r\n\r\n");
        let yaml = format!(
            "{{port: {port}, method: HEAD, authority: svc.local, headers: {{x-probe: 'yes', user-agent: custom}}}}"
        );
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        let request = requests.recv().unwrap();
        assert!(request.starts_with("HEAD / HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("\r\nHost: svc.local\r\n"));
        assert!(request.contains("\r\nx-probe: yes\r\n"));
        assert!(request.contains("\r\nuser-agent: custom\r\n"));
        assert!(!request.contains("toolshed-healthcheck"));
    }

    #[test]
    fn matches_a_plain_body() {
        let (port, _) = serve(b"HTTP/1.1 200 OK\r\n\r\nstate: LIVE\n");
        let yaml = format!("{{port: {port}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));

        let (port, _) = serve(b"HTTP/1.1 200 OK\r\n\r\nstate: DRAINING\n");
        let yaml = format!("{{port: {port}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()).unwrap_err(), "body does not match");
    }

    #[test]
    fn matches_a_body_without_waiting_for_the_connection_to_close() {
        for response in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nLIVE"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nLIVE\r\n0\r\n\r\n"[..],
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (done, hold) = mpsc::channel::<()>();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                read_request(&mut stream);
                stream.write_all(response).unwrap();
                // Keep the connection open until the probe has returned.
                hold.recv().ok();
            });
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            let slow = Context::new(false, Duration::from_secs(10));
            let start = std::time::Instant::now();
            assert_eq!(probe(&yaml).run(&slow), Ok(()));
            assert!(start.elapsed() < Duration::from_secs(5));
            done.send(()).unwrap();
            server.join().unwrap();
        }
    }

    #[test]
    fn matches_a_body_split_across_chunks() {
        let (port, _) = serve(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nLI\r\n2;ext=1\r\nVE\r\n0\r\n\r\n",
        );
        let yaml = format!("{{port: {port}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
    }

    #[test]
    fn works_over_a_unix_socket() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("h.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            tx.send(request).ok();
        });
        let yaml = format!("{{unix: {}, path: /ready}}", path.display());
        assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        assert!(rx.recv().unwrap().contains("\r\nHost: localhost\r\n"));
    }

    #[test]
    fn fails_on_bad_responses() {
        let (port, _) = serve(b"");
        let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
        assert!(err.contains("closed") || err.contains("reset"), "{err}");

        for garbage in [
            &b"SSH-2.0-OpenSSH\r\n\r\n"[..],
            &b"HTTP/1.1 +20 OK\r\n\r\n"[..],
            &b"HTTP/1.1 20 OK\r\n\r\n"[..],
            &b"HTTP/1.1  200 OK\r\n\r\n"[..],
            &b"HTTP/2 200\r\n\r\n"[..],
            &b"HTTP/1.x 200 OK\r\n\r\n"[..],
            &b"HTTP/1.1 000 OK\r\n\r\n"[..],
            &b"HTTP/1.1 099 OK\r\n\r\n"[..],
            &b"HTTP/1.1 600 OK\r\n\r\n"[..],
            &b"HTTP/1.1 999 OK\r\n\r\n"[..],
            &b"HTTP/1.1 2000 OK\r\n\r\n"[..],
            &b"HTTP/1.1 200OK\r\n\r\n"[..],
            &b"http/1.1 200 OK\r\n\r\n"[..],
        ] {
            let (port, _) = serve(garbage);
            let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
            assert_eq!(err, "malformed status line");
        }

        let (port, _) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 4, 9\r\n\r\nLIVE");
        let yaml = format!("{{port: {port}, body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()).unwrap_err(), "malformed response");
    }

    #[test]
    fn times_out_on_a_silent_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let slow = Context::new(false, Duration::from_millis(100));
        let err = probe(&format!("port: {port}")).run(&slow).unwrap_err();
        assert_eq!(err, "timed out");
        drop(listener);
    }

    #[test]
    fn refuses_a_remote_host() {
        let err = probe("{host: 192.0.2.1, port: 80}")
            .run(&ctx())
            .unwrap_err();
        assert!(err.contains("not an address of this host"), "{err}");
    }

    #[test]
    fn validates() {
        let invalid = |yaml: &str| {
            serde_yaml::from_str::<Http>(yaml)
                .map_err(|e| e.to_string())
                .and_then(|p| p.validate())
                .is_err()
        };
        assert!(invalid("path: /"));
        assert!(invalid("{unix: /s, port: 1}"));
        assert!(invalid("{unix: /s, host: x}"));
        assert!(invalid("{port: 1, path: nope}"));
        assert!(invalid("{port: 1, path: '/a b'}"));
        assert!(invalid("{port: 1, path: \"/a\\r\\nX: y\"}"));
        assert!(invalid("{port: 1, headers: {'a:b': c}}"));
        assert!(invalid("{port: 1, headers: {Host: svc.local}}"));
        assert!(invalid("{port: 1, headers: {host: svc.local}}"));
        assert!(!invalid("{port: 1, authority: svc.local}"));
        assert!(invalid("{port: 1, headers: {'a b': c}}"));
        assert!(invalid("{port: 1, headers: {'x/probe': c}}"));
        assert!(invalid("{port: 1, headers: {'x(probe)': c}}"));
        assert!(invalid("{port: 1, headers: {'h\u{e9}': c}}"));
        assert!(invalid("{port: 1, headers: {'': c}}"));
        assert!(!invalid("{port: 1, headers: {x-probe_1.a: c}}"));
        assert!(invalid("{port: 1, headers: {a: \"b\\r\\nc: d\"}}"));
        assert!(invalid("{port: 1, authority: \"a\\nb\"}"));
        assert!(invalid("{port: 1, method: POST}"));
        assert!(invalid("{port: 1, method: HEAD, body_contains: x}"));
        assert!(invalid("{port: 1, websocket: true, method: HEAD}"));
        assert!(invalid("{port: 1, websocket: true, body_contains: x}"));
        assert!(invalid(
            "{port: 1, websocket: true, headers: {Upgrade: h2c}}"
        ));
        assert!(invalid(
            "{port: 1, websocket: true, headers: {sec-websocket-key: x}}"
        ));
        assert!(!invalid(
            "{port: 1, websocket: true, headers: {origin: 'http://x'}}"
        ));
        assert!(invalid("{unix: /s, websocket: true, status: [101, 200]}"));
        assert!(invalid("{unix: /s, websocket: true, status: 101}"));
        assert!(!invalid("{unix: /s, websocket: true}"));
        assert!(invalid("{port: 1, body_contains: ''}"));
        assert!(invalid("{port: 1, body_contains: x, status: 204}"));
        assert!(invalid("{port: 1, body_contains: x, status: [204, 304]}"));
        assert!(!invalid("{port: 1, body_contains: x, status: [200, 204]}"));
        assert!(invalid("{host: '[::1]', port: 1}"));
        assert!(invalid("{host: '127.0.0.1:80', port: 1}"));
        assert!(invalid("{host: 'fe80::1%eth0', port: 1}"));
        assert!(!invalid("{host: '::1', port: 1}"));
        assert!(invalid("{port: 1, status: []}"));
        assert!(invalid("{port: 1, status: 99}"));
        assert!(invalid("{port: 1, status: [200, 600]}"));
        assert!(invalid("{port: 1, status: 100}"));
        assert!(invalid("{port: 1, status: [103, 200]}"));
        assert!(!invalid("{port: 1, status: [101, 200, 599]}"));
        assert!(invalid("{unix: relative.sock}"));
        assert!(invalid("{port: 1, headers: {Content-Length: '5'}}"));
        assert!(invalid("{port: 1, headers: {transfer-encoding: chunked}}"));
        assert!(invalid("{port: 1, headers: {Expect: 100-continue}}"));
        assert!(invalid("{host: 'a b', port: 1}"));
        // A path as it is sent.
        for path in [
            "/a#b", "/a\u{e9}", "/a\"b", "/a<b>", "/a\\\\b", "/a{b}", "/a|b",
        ] {
            assert!(invalid(&format!("{{port: 1, path: \"{path}\"}}")), "{path}");
        }
        assert!(!invalid(
            "{port: 1, path: '/a/b.c?d=e&f=%20;g:h@i!$()*+,~'}"
        ));
        // An authority that is one.
        for authority in ["'a b'", "'a,b'", "''", "'a/b'"] {
            assert!(
                invalid(&format!("{{port: 1, authority: {authority}}}")),
                "{authority}"
            );
        }
        assert!(!invalid("{port: 1, authority: 'svc.local:8080'}"));
        assert!(!invalid("{port: 1, authority: '[::1]:8080'}"));
        // The same header twice, however it is written.
        assert!(invalid(
            "{port: 1, headers: {Connection: close, connection: keep-alive}}"
        ));
        assert!(invalid(
            "{port: 1, headers: {User-Agent: a, user-agent: b}}"
        ));
        assert!(invalid("{port: 1, headers: {upgrade: h2c}}"));
        assert!(invalid("{port: 1, headers: {x: ' padded '}}"));
        assert!(invalid("{port: 1, headers: {x: 'caf\u{e9}'}}"));
        assert!(invalid(
            "{port: 1, body_contains: x, headers: {Accept-Encoding: gzip}}"
        ));
        assert!(!invalid("{port: 1, headers: {Accept-Encoding: gzip}}"));
        assert!(!invalid(
            "{port: 1, body_contains: x, headers: {Accept-Encoding: identity}}"
        ));
        assert!(invalid(&format!(
            "{{port: 1, body_contains: {}}}",
            "x".repeat(4097)
        )));
        assert!(!invalid(&format!(
            "{{port: 1, body_contains: {}}}",
            "x".repeat(4096)
        )));
        assert!(!invalid("{port: 1}"));
        assert!(!invalid("{unix: '@abstract'}"));
    }

    #[test]
    fn dechunk_tolerates_truncation() {
        let done = |body: &[u8]| Ok((body.to_vec(), true));
        let more = |body: &[u8]| Ok((body.to_vec(), false));
        let bad = Err("malformed response".to_string());
        assert_eq!(dechunk(b"3\r\nabc\r\n0\r\n\r\n"), done(b"abc"));
        assert_eq!(dechunk(b"3\r\nabc\r\n0\r\n\r\nLIVE"), done(b"abc"));
        assert_eq!(dechunk(b"3;x=y\r\nabc\r\n0;z\r\n"), done(b"abc"));
        assert_eq!(dechunk(b"3 ;x=y\r\nabc\r\n0\r\n"), done(b"abc"));
        assert_eq!(dechunk(b"0000000003\r\nabc\r\n000000000\r\n"), done(b"abc"));
        assert_eq!(dechunk(b"3 \r\nabc\r\n0\r\n"), bad);
        assert_eq!(dechunk(b" 3\r\nabc\r\n0\r\n"), bad);
        assert_eq!(dechunk(b"100000000\r\n"), bad);
        assert_eq!(dechunk(b"A\r\n0123456789\r\n0\r\n"), done(b"0123456789"));
        // Not all here yet.
        assert_eq!(dechunk(b"3\r\nabc\r\n"), more(b"abc"));
        assert_eq!(dechunk(b"3\r\nabc\r"), more(b"abc"));
        assert_eq!(dechunk(b"3\r\nabc"), more(b"abc"));
        assert_eq!(dechunk(b"5\r\nab"), more(b"ab"));
        assert_eq!(dechunk(b"3"), more(b""));
        assert_eq!(dechunk(b""), more(b""));
        // Not chunks at all.
        assert_eq!(dechunk(b"zz\r\nabc"), bad);
        assert_eq!(dechunk(b"\r\nabc"), bad);
        assert_eq!(dechunk(b"-3\r\nabc"), bad);
        assert_eq!(dechunk(b"+3\r\nabc"), bad);
        assert_eq!(dechunk(b"0x3\r\nabc"), bad);
        assert_eq!(dechunk(b"fffffffff\r\nabc"), bad);
        assert_eq!(dechunk(b"2\r\nLIxx2\r\nVE\r\n0\r\n\r\n"), bad);
        assert_eq!(dechunk(b"2\r\nLI\n2\r\nVE\r\n"), bad);
        assert_eq!(dechunk(&[b'1'; 300]), bad);
    }

    fn framing(head: &str) -> Result<Framing, String> {
        Framing::of(&Head::parse(head.as_bytes())?)
    }

    #[test]
    fn finds_the_framing() {
        let of = |head: &str| framing(head).unwrap();
        assert_eq!(of("HTTP/1.1 200 OK"), Framing::Close);
        assert_eq!(
            of("HTTP/1.1 200 OK\r\nContent-Length: 4"),
            Framing::Length(4)
        );
        assert_eq!(
            of("HTTP/1.1 200 OK\r\ncontent-length:0"),
            Framing::Length(0)
        );
        assert_eq!(
            of("HTTP/1.1 200 OK\r\nContent-Length:\t4 \t"),
            Framing::Length(4)
        );
        assert_eq!(of("HTTP/1.1 200 OK\r\nX-Content-Length: 4"), Framing::Close);
        assert_eq!(
            of("HTTP/1.1 200 OK\r\nContent-Length: 4, 4"),
            Framing::Length(4)
        );
        assert_eq!(
            of("HTTP/1.1 200 OK\r\nContent-Length: 4\r\ncontent-length: 4"),
            Framing::Length(4)
        );
        assert_eq!(
            of("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nTransfer-Encoding: Chunked"),
            Framing::Chunked
        );
        // No body, whatever the headers say.
        for code in [100, 101, 103, 199, 204, 304] {
            let head = format!("HTTP/1.1 {code} x\r\nContent-Length: 4\r\nTransfer-Encoding: gzip");
            assert_eq!(framing(&head), Ok(Framing::Length(0)), "{code}");
        }
        for bad in [
            "Content-Length: lots",
            "Content-Length: -4",
            "Content-Length: +4",
            "Content-Length: 4, 5",
            "Content-Length: 4\r\nContent-Length: 5",
            "Content-Length: ",
            "Content-Length: 4,",
            "Content-Length: 99999999999999999999999999",
        ] {
            let head = format!("HTTP/1.1 200 OK\r\n{bad}");
            assert_eq!(
                framing(&head),
                Err("malformed response".to_string()),
                "{bad}"
            );
        }
        // Any coding but chunked alone, and the body is not there to read.
        for coding in [
            "notchunked",
            "gzip",
            "gzip, chunked",
            "chunked, gzip",
            "chunked, chunked",
            "chunked,",
            "",
            "chunked\r\nTransfer-Encoding: gzip",
        ] {
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nTransfer-Encoding: {coding}");
            assert_eq!(
                framing(&head),
                Err("unsupported transfer coding".to_string()),
                "{coding:?}"
            );
        }
        // HTTP/1.0 has none, and one that claims to is not to be believed.
        assert_eq!(
            framing("HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked"),
            Err("unsupported transfer coding".to_string())
        );
    }

    #[test]
    fn a_header_block_is_well_formed_or_it_is_nothing() {
        let parse = |head: &str| Head::parse(head.as_bytes());
        let head = parse("HTTP/1.1 200 OK\r\nA: 1\r\na:\t2 \r\nB-c_d.1:  x y \r\nE:").unwrap();
        assert_eq!(head.code, 200);
        assert!(head.current);
        assert_eq!(head.values("a").collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(head.values("b-c_d.1").collect::<Vec<_>>(), ["x y"]);
        assert_eq!(head.values("e").collect::<Vec<_>>(), [""]);
        assert_eq!(head.list("a").collect::<Vec<_>>(), ["1", "2"]);
        assert!(!parse("HTTP/1.0 200 OK").unwrap().current);
        for bad in [
            // Whitespace before the colon, or instead of a name.
            "HTTP/1.1 200 OK\r\nContent-Length : 4",
            "HTTP/1.1 200 OK\r\n: 4",
            "HTTP/1.1 200 OK\r\n Content-Length: 4",
            // A line carried over onto the next, as was once allowed.
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n 2",
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\t2",
            // Lines that are not ended as lines are.
            "HTTP/1.1 200 OK\r\nX: a\nContent-Length: 4",
            "HTTP/1.1 200 OK\r\nX: a\rContent-Length: 4",
            // Not a header at all.
            "HTTP/1.1 200 OK\r\nno colon here",
            "HTTP/1.1 200 OK\r\nBad Name: x",
            "HTTP/1.1 200 OK\r\nX: a\u{0}b",
            "HTTP/1.1 200 OK\r\n",
        ] {
            assert_eq!(parse(bad), Err("malformed response".to_string()), "{bad:?}");
        }
        for bad in [
            "HTTP/1.1 200\rjunk",
            "HTTP/1.1 200 OK\nX: y",
            "",
            "HTTP/1.1",
        ] {
            assert_eq!(
                parse(bad),
                Err("malformed status line".to_string()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_response_with_headers_that_are_not_is_an_error_whatever_its_status() {
        // Neither a pass nor a status that does not match.
        for (response, status) in [
            (&b"HTTP/1.1 200 OK\r\nno colon here\r\n\r\n"[..], 200),
            (&b"HTTP/1.1 503 Nope\r\nContent-Length : 0\r\n\r\n"[..], 200),
            (&b"HTTP/1.1 200\rjunk\r\n\r\n"[..], 200),
            // Nor one that cannot be told where it ends.
            (
                &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n"[..],
                200,
            ),
            (
                &b"HTTP/1.1 503 Nope\r\nTransfer-Encoding: gzip, chunked\r\n\r\n"[..],
                200,
            ),
            (&b"HTTP/1.1 200 OK\r\nContent-Length: junk\r\n\r\n"[..], 200),
            (
                &b"HTTP/1.1 503 Nope\r\nContent-Length: junk\r\n\r\n"[..],
                200,
            ),
            (
                &b"HTTP/1.1 503 Nope\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"[..],
                200,
            ),
            (&b"HTTP/1.1 200 OK\nX: y\r\n\r\n"[..], 503),
        ] {
            let (port, _) = serve(response);
            let failure = probe(&format!("{{port: {port}, status: {status}}}"))
                .run(&ctx())
                .unwrap_err();
            assert!(!failure.known, "{failure}");
        }
    }

    #[test]
    fn a_body_is_judged_whole_and_as_it_was_sent() {
        let outcome = |response: &'static [u8]| {
            let (port, _) = serve(response);
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            probe(&yaml).run(&ctx()).map_err(|f| (f.known, f.reason))
        };
        // Found, in a body that then is cut short or is not one: no answer.
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nLIVE"),
            Err((false, "connection closed before the body ended".to_string()))
        );
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nLIVExx"),
            Err((false, "malformed response".to_string()))
        );
        // Compressed, what is looked for may be there and not be seen.
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 4\r\n\r\nDOWN"),
            Err((false, "unsupported content coding".to_string()))
        );
        assert_eq!(
            outcome(
                b"HTTP/1.1 200 OK\r\nContent-Encoding: identity\r\nContent-Length: 4\r\n\r\nLIVE"
            ),
            Ok(())
        );
        // A length with a space before its colon is not a length.
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nContent-Length : 4\r\n\r\nDOWNLIVE"),
            Err((false, "malformed response".to_string()))
        );
        // Exactly as much as may be read, and no more than that.
        static FULL: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
            let mut response = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
            response.resize(MAX_RESPONSE, b'x');
            response
        });
        assert_eq!(
            outcome(&FULL),
            Err((true, "body does not match".to_string()))
        );
    }

    #[test]
    fn matches_only_the_body_the_response_declares() {
        for response in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nDOWNLIVE"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nDOWN\r\n0\r\n\r\nLIVE"[..],
        ] {
            let (port, _) = serve(response);
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            assert_eq!(probe(&yaml).run(&ctx()).unwrap_err(), "body does not match");
        }
    }

    #[test]
    fn a_status_without_a_body_has_nothing_to_match() {
        let (port, _) = serve(b"HTTP/1.1 204 No Content\r\nContent-Length: 4\r\n\r\nLIVE");
        let yaml = format!("{{port: {port}, status: [200, 204], body_contains: LIVE}}");
        assert_eq!(probe(&yaml).run(&ctx()).unwrap_err(), "body does not match");
    }

    #[test]
    fn a_body_that_is_not_chunked_as_it_says_is_an_error() {
        // Neither of these may count as LIVE being there, or as it not
        // being: a `not` over them must not pass.
        for response in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nDOWN"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nLIxx2\r\nVE\r\n0\r\n\r\n"
                [..],
        ] {
            let (port, _) = serve(response);
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            let failure = probe(&yaml).run(&ctx()).unwrap_err();
            assert_eq!(failure, "malformed response");
            assert!(!failure.known);
        }
    }

    #[test]
    fn a_body_not_seen_whole_is_not_known_to_mismatch() {
        let outcome = |response: &'static [u8]| {
            let (port, _) = serve(response);
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            let failure = probe(&yaml).run(&ctx()).unwrap_err();
            (failure.known, failure.reason)
        };
        // Cut short of what was declared.
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nDOWN"),
            (false, "connection closed before the body ended".to_string())
        );
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\nDOWN"),
            (false, "connection closed before the body ended".to_string())
        );
        // All there, to its declared end or the end of the connection.
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nDOWN"),
            (true, "body does not match".to_string())
        );
        assert_eq!(
            outcome(b"HTTP/1.1 200 OK\r\n\r\nDOWN"),
            (true, "body does not match".to_string())
        );
        // Too much to look through.
        static HUGE: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
            let mut response = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
            response.resize(MAX_RESPONSE + 4096, b'x');
            response
        });
        assert_eq!(outcome(&HUGE), (false, "response too large".to_string()));
        // A status that is wrong is known to be, body or no body.
        let (port, _) = serve(b"HTTP/1.1 503 Nope\r\nContent-Length: 8\r\n\r\n");
        let failure = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
        assert!(failure.known);
    }

    #[test]
    fn a_complete_body_that_does_not_match_fails_at_once() {
        for response in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nDOWN"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nDOWN\r\n0\r\n\r\n"[..],
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (done, hold) = mpsc::channel::<()>();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                read_request(&mut stream);
                stream.write_all(response).unwrap();
                // Keep the connection open until the probe has returned.
                hold.recv().ok();
            });
            let yaml = format!("{{port: {port}, body_contains: LIVE}}");
            let slow = Context::new(false, Duration::from_secs(10));
            let start = std::time::Instant::now();
            assert_eq!(probe(&yaml).run(&slow).unwrap_err(), "body does not match");
            assert!(start.elapsed() < Duration::from_secs(5));
            done.send(()).unwrap();
            server.join().unwrap();
        }
    }
}
