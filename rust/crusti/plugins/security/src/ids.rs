//! Every GHSA and CVE id in a text that someone who reads it would find, however it is written.
//! `linked::ids_in` finds those that are written as the forge writes them, which is what says
//! that a commit names its advisory. This is for what must not be given away, so it finds too
//! much before it finds too little.

/// The most characters between two parts of an id that are written apart, as by a new line, a
/// comment mark and an indent.
const APART: usize = 40;

/// How a dash, a space or an underscore is written where it cannot be as it is: in an address, in
/// HTML, in a string of code and in an email.
const ESCAPED: [&str; 25] = [
    "%2D", "%5F", "%20", "&#45;", "&#X2D;", "&#95;", "&#32;", "&#8208;", "&#8209;", "&#8211;", "&#8212;", "&#X2010;", "&#X2011;", "&#X2013;", "&HYPHEN;", "&DASH;", "&NDASH;", "&MDASH;", "&MINUS;", "&LOWBAR;", "&NBSP;", "&SHY;", "=2D", "=5F", "=20",
];

/// The ids, without duplicates, as the forge writes them.
pub fn every(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    scan(text, &mut found);
    // An email can break a line anywhere, with a `=` at its end.
    if text.contains("=\n") {
        scan(&text.replace("=\n+", "").replace("=\n", ""), &mut found);
    }
    for text in unpacked(text) {
        scan(&text, &mut found);
    }
    found
}

fn add(found: &mut Vec<String>, id: String) {
    if !found.contains(&id) {
        found.push(id);
    }
}

/// Finds the ids in a text as it is.
fn scan(text: &str, found: &mut Vec<String>) {
    let plain = folded(text);
    if let Some(text) = unescaped(&plain) {
        of_plain(&text, found);
    }
    of_plain(&plain, found);
}

fn of_plain(plain: &str, found: &mut Vec<String>) {
    for (at, _) in plain.match_indices("GHSA") {
        let rest = &plain[at + 4..];
        if let Some(id) = ghsa(rest).or_else(|| ghsa(&joined(rest))) {
            add(found, id);
        }
    }
    for (at, _) in plain.match_indices("CVE") {
        let rest = &plain[at + 3..];
        let ids = cves(rest);
        // One that a line's end cuts in two is not whole without the next line.
        let ids = if ids.is_empty() { cves(&joined(rest)) } else { ids };
        ids.into_iter().for_each(|id| add(found, id));
    }
}

/// A text in capitals, with each dash and underscore as `-`, and without what is not seen.
fn folded(text: &str) -> String {
    let unseen = |c: &char| matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}');
    let plain = |c: char| match c {
        '_' | '\u{58a}' | '\u{2010}'..='\u{2015}' | '\u{2043}' | '\u{207b}' | '\u{208b}' | '\u{2212}' | '\u{2500}' | '\u{30fc}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}' | '\u{ff3f}' => '-',
        // The wide letters and digits.
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c).to_ascii_uppercase(),
        c => c.to_ascii_uppercase(),
    };
    text.chars().filter(|c| !unseen(c)).map(plain).collect()
}

/// A text in capitals with what `ESCAPED` has as `-`, if it has any of it.
fn unescaped(text: &str) -> Option<String> {
    let mut text = text.contains(['%', '&', '=', '\\']).then(|| text.to_string())?;
    for escaped in ESCAPED {
        text = text.replace(escaped, "-");
    }
    for code in ["2D", "5F", "20", "AD", "2010", "2011", "2012", "2013", "2014", "2015", "2212"] {
        for escaped in [format!("\\U{code:0>4}"), format!("\\U{{{code}}}"), format!("\\X{code}")] {
            text = text.replace(&escaped, "-");
        }
    }
    Some(text)
}

/// What follows the start of an id, with its first lines as one: without their ends, and what
/// each starts with.
fn joined(rest: &str) -> String {
    let near: String = rest.chars().take(4 * APART).collect();
    let mut lines = near.lines();
    let first = lines.next().unwrap_or_default().trim_end().to_string();
    lines.fold(first, |text, line| text + line.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-').trim_end())
}

/// A part of an id, and what is after it: what is between it and the one before, then as many
/// letters and digits as it has.
fn part(rest: &str, length: usize) -> Option<(&str, &str, &str)> {
    let at = rest.char_indices().take(APART + 1).find(|(_, c)| c.is_alphanumeric()).map(|(at, _)| at)?;
    let (between, rest) = rest.split_at(at);
    let part = rest.get(..length).filter(|part| part.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    Some((between, part, &rest[length..]))
}

/// The GHSA id that starts before this, if one does.
fn ghsa(rest: &str) -> Option<String> {
    let (mut rest, mut parts, mut dashed) = (rest, Vec::new(), true);
    for _ in 0..3 {
        let (between, found, after) = part(rest, 4)?;
        dashed &= between == "-";
        parts.push(found.to_ascii_lowercase());
        rest = after;
    }
    // No id has a word in it, as the forge uses no vowels. Text after `GHSA` can have three words
    // of four letters, so if there are no dashes none may look like one.
    let vowel = |b: u8| b"aeiou".contains(&b);
    let word = |part: &String| part.bytes().all(|b| b.is_ascii_lowercase()) && part.bytes().any(vowel) && !part.bytes().all(vowel);
    (dashed || !parts.iter().any(word)).then(|| format!("GHSA-{}", parts.join("-")))
}

/// The CVE ids that start before this: one, or several of a year, as `CVE-2099-1234/5678`.
fn cves(rest: &str) -> Vec<String> {
    // `CVE-ID: 2099-1234`, `CVE number 2099-1234`, and `CVEs 2099-1234 and 2099-5678`.
    let many = rest.strip_prefix('S');
    let mut rest = many.unwrap_or(rest).trim_start_matches([' ', '-', '.']);
    for word in ["IDENTIFIERS", "IDENTIFIER", "NUMBERS", "NUMBER", "IDS", "ID", "NO"] {
        rest = rest.strip_prefix(word).unwrap_or(rest);
    }
    let mut found = year_of(rest);
    let mut after = rest;
    while many.is_some() && let Some(at) = after.find(|c: char| c.is_ascii_digit()) {
        // The next of the list, after the last one's two numbers.
        let digit = |c: char| c.is_ascii_digit() || c == '-';
        after = after[at..].trim_start_matches(digit).trim_start_matches([' ', ',', '&']);
        after = after.strip_prefix("AND ").or_else(|| after.strip_prefix("OR ")).unwrap_or(after);
        let more = if after.starts_with(|c: char| c.is_ascii_digit()) { year_of(after) } else { Vec::new() };
        if more.is_empty() {
            break;
        }
        found.extend(more);
    }
    found
}

/// The CVE ids whose year this starts with.
fn year_of(rest: &str) -> Vec<String> {
    let Some((_, year, rest)) = part(rest, 4).filter(|(_, year, _)| year.bytes().all(|b| b.is_ascii_digit())) else { return Vec::new() };
    let number = |rest: &str| rest.bytes().take_while(u8::is_ascii_digit).count();
    // What is between the year and the number is as short as between any two parts.
    let Some((between, _, _)) = part(rest, 1) else { return Vec::new() };
    let mut rest = &rest[between.len()..];
    let mut found = Vec::new();
    loop {
        let length = number(rest);
        // After the first, a date can follow.
        if length < 4 || (!found.is_empty() && rest[length..].starts_with('-')) {
            return found;
        }
        found.push(format!("CVE-{year}-{}", &rest[..length]));
        match rest[length..].strip_prefix(['/', ',', '|', '+', '&']) {
            Some(after) => rest = after,
            None => return found,
        }
    }
}

/// What is written in base64 in a text, as far as it is text: in one word, or over several lines.
fn unpacked(text: &str) -> Vec<String> {
    let of = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '-' | '_');
    let mut runs: Vec<String> = Vec::new();
    // The word that the last line ended with, which the next one can go on with.
    let mut open = String::new();
    for line in text.lines() {
        let line = line.strip_prefix('+').unwrap_or(line).trim();
        let words: Vec<&str> = line.split(|c: char| !of(c)).filter(|word| !word.is_empty()).collect();
        let whole = words.len() == 1 && words[0].len() >= line.trim_end_matches('=').len();
        if !(whole && !open.is_empty()) {
            runs.push(std::mem::take(&mut open));
        }
        if let Some((last, before)) = words.split_last() {
            runs.extend(before.iter().map(|word| word.to_string()));
            open.push_str(last);
        }
    }
    runs.push(open);
    // The shortest id is 13 characters, which are 18 of base64.
    runs.iter().filter(|run| run.len() >= 18).map(|run| String::from_utf8_lossy(&decoded(run)).into_owned()).collect()
}

/// The bytes of base64, in either of its alphabets.
pub fn decoded(text: &str) -> Vec<u8> {
    let (mut bytes, mut all, mut bits) = (Vec::new(), 0u32, 0);
    for b in text.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        all = (all << 6 | u32::from(value)) & 0xff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((all >> bits) as u8);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cve_is_found_however_it_is_written() {
        for text in [
            "CVE-2099-12345", "cve_2099_12345", "TEST(Header, CVE_2099_12345) {", "tests/cve_2099_12345_test.cc", "Cve2099_12345Test", "CVE 2099 12345", "CVE 2099-12345", "CVE: 2099-12345", "CVE209912345", "?cve=2099-12345", "CVE-209912345", "CVE.2099.12345", "cve/2099/12345", "cves/2099/12xxx/CVE-2099-12345.json", "[CVE][2099][12345]",
            "CVE\u{2011}2099\u{2013}12345", "CVE\u{2212}2099\u{ff0d}12345", "\u{ff23}\u{ff36}\u{ff25}-\u{ff12}099-12345", "CVE-\u{200b}2099\u{ad}-12345", "CVE-20\u{200b}99-12\u{ad}345", "**CVE**-2099-**12345**", "CVE\\-2099\\-12345", "CVE\\_2099\\_12345",
            "CVE%2D2099%2d12345", "CVE&#45;2099&#x2d;12345", "CVE&ndash;2099&ndash;12345", "CVE\\u002d2099\\x2D12345", "CVE\\u{2d}2099-12345",
            "\"CVE-\" \"2099-12345\"", "\"CVE-2099-\" + \"12345\"", "the CVE-2099-\n12345", "the CVE-\n+    // 2099-12345", "the CVE\n 2099-12345", "CVE-2099-12\n+345", "CVE-20\n99-12345", "CVE-2099-\r\n12345",
            "CVE=2D2099=2D12345", "CVE-2099-12=\n345", "CV=\nE-2099-12345", "+CV=\n+E-2099-12345",
            "Q1ZFLTIwOTktMTIzNDU=", "\"data\": \"Q1ZFLTIwOTktMTIzNDU\"", "+VGhpcyBmaXhlcyBDVk\n+UtMjA5OS0xMjM0NS4=\n",
        ] {
            assert_eq!(every(text), ["CVE-2099-12345"], "{text}");
        }
        for text in ["CVE-ID: 2099-12345", "CVE ID 2099-12345", "CVE number: 2099-12345", "CVE no. 2099-12345", "CVEs 2099-12345", "CVE IDs: 2099-12345"] {
            assert_eq!(every(text), ["CVE-2099-12345"], "{text}");
        }
        assert_eq!(every("CVEs 2099-12345, 2099-5678 and 2098-1234, 2099-01-05"), ["CVE-2099-12345", "CVE-2099-5678", "CVE-2098-1234"]);
        assert_eq!(every("CVE-2099-12345, 2099-5678"), ["CVE-2099-12345"]);
        assert_eq!(every("CVE-2099-1234/5678 and CVE-2098-{1234,5678}"), ["CVE-2099-1234", "CVE-2099-5678", "CVE-2098-1234", "CVE-2098-5678"]);
    }

    #[test]
    fn a_ghsa_is_found_however_it_is_written() {
        for text in ["GHSA-cccc-2f3g-xwvr", "ghsa_cccc_2f3g_xwvr", "GhsaCccc2f3gXwvrTest", "GHSA cccc 2f3g xwvr", "ghsa/cccc/2f3g/xwvr", "GHSA\u{2011}cccc\u{2011}2f3g\u{2011}xwvr", "GHSA-cccc-\n+ * 2f3g-xwvr", "GHSA-cc\ncc-2f3g-xwvr", "GHSA%2Dcccc%2D2f3g%2Dxwvr", "GHSA-cccc-2f=\n3g-xwvr", "R0hTQS1jY2NjLTJmM2cteHd2cg=="] {
            assert_eq!(every(text), ["GHSA-cccc-2f3g-xwvr"], "{text}");
        }
        assert_eq!(every("ghsa_aaaa_aaaa_aaaa"), ["GHSA-aaaa-aaaa-aaaa"]);
    }

    #[test]
    fn other_text_has_no_id() {
        for text in [
            "GHSA with this text", "The GHSA says that when", "ghsaAdvisories", "GHSA-xxxx-xxxx", "GHSA-xxxx-xxxx-xx", "CVE-2099-123", "CVE-209-1234", "CVE-20999-1234", "CVE 2099", "A CVE in 12 of 2099 cases", "receive_2099_1234", "CVEs of 2099: 1234", "CVE-YYYY-NNNN",
            "Q1ZFLTIwOTktMTIz",
        ] {
            assert_eq!(every(text), Vec::<String>::new(), "{text}");
        }
        // What follows one is not of it.
        assert_eq!(every("Fixes CVE-2099-1234\n5 others, 2099-01-05"), ["CVE-2099-1234"]);
        assert_eq!(every("Fixes CVE-2099-1234,2099-01-05"), ["CVE-2099-1234"]);
        assert_eq!(every("CVE-2099-1234-5678"), ["CVE-2099-1234"]);
    }
}
