//! Writes the index of each year there are reports of, beside the reports:
//!
//!   yearindex <data>
//!
//! reads the reports of months, `<data>/stats/month/<YYYY-MM>.json`, and writes
//! `<data>/stats/year/<YYYY>.json` for each year of them (`crusti_sdk::model::year_index`),
//! with the MD5 of each report in base64, as a bucket and the manifest give it.
//! Run it after the reports are written and before the manifest is, so that the manifest lists
//! the indexes. A report that cannot be read is warned of and left out: the site then fetches
//! that month's report, and says it cannot read it, as it would without an index. Each index
//! is written to a file beside it and renamed into place, and an index of a year that has no
//! reports any more is removed.

use crusti_sdk::model::{MonthReport, Report, is_year, year_index, years_of};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data] = args.as_slice() else {
        eprintln!("usage: yearindex <data>");
        return ExitCode::from(2);
    };
    match write(Path::new(data)) {
        Ok(written) => {
            for path in written {
                println!("{path}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("yearindex: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the index of each year, and says which files it wrote.
fn write(data: &Path) -> Result<Vec<String>, String> {
    let dir = data.join("stats/month");
    let mut reports: Vec<(String, Report, String)> = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let Some(month) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else { continue };
        if years_of([month]).is_empty() {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        match serde_json::from_slice::<Report>(&bytes) {
            Ok(report) => reports.push((month.to_string(), report, base64(&md5(&bytes)))),
            Err(error) => eprintln!("yearindex: {}: {error}: left out of the index", path.display()),
        }
    }
    let months: Vec<MonthReport> = reports.iter().map(|(month, report, hash)| MonthReport { month, report, hash }).collect();
    let out = data.join("stats/year");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let years = years_of(months.iter().map(|m| m.month));
    let mut written = Vec::new();
    for year in &years {
        let path = out.join(format!("{year}.json"));
        let json = serde_json::to_string(&year_index(*year, &months)).map_err(|e| e.to_string())?;
        // Renamed into place, so that what serves it never has half of one.
        let partial = out.join(format!(".{year}.json.partial"));
        std::fs::write(&partial, json).map_err(|e| format!("{}: {e}", partial.display()))?;
        std::fs::rename(&partial, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(path.display().to_string());
    }
    // An index of a year whose reports are all gone would still be drawn, and what a run that
    // failed left half written would be served. Nothing else here is touched.
    for entry in std::fs::read_dir(&out).map_err(|e| format!("{}: {e}", out.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", out.display()))?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let gone = match name.strip_suffix(".json") {
            Some(year) => is_year(year) && year.parse().is_ok_and(|year: i32| !years.contains(&year)),
            None => name.strip_prefix('.').and_then(|n| n.strip_suffix(".json.partial")).is_some_and(is_year),
        };
        if gone {
            std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(written)
}

/// MD5 (RFC 1321), which is what a bucket and the manifest say a file is by.
fn md5(bytes: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    // The table of RFC 1321, as written there, so that it does not depend on how `sin` rounds.
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af,
        0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa,
        0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8,
        0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244, 0x432aff97,
        0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
        0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391
    ];
    let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut message = bytes.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((bytes.len() as u64).wrapping_mul(8)).to_le_bytes());
    for block in message.chunks(64) {
        let words: Vec<u32> = block.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let rotated = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(words[g]).rotate_left(SHIFTS[(i / 16) * 4 + i % 4]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(rotated);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0; 16];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(text: &str) -> String {
        base64(&md5(text.as_bytes()))
    }

    #[test]
    fn hashes_are_md5_in_base64() {
        assert_eq!(hash(""), "1B2M2Y8AsgTpgAmY7PhCfg==");
        assert_eq!(hash("abc"), "kAFQmDzST7DWlj99KOF/cg==");
        assert_eq!(hash(&"a".repeat(1000)), "yr5F3MmuW2a6hmAMymuLqA==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
    }

    #[test]
    fn writes_an_index_of_each_year() {
        let data = std::env::temp_dir().join(format!("yearindex-test-{}", std::process::id()));
        let month = data.join("stats/month");
        std::fs::create_dir_all(&month).unwrap();
        let november = r#"{"generated": "2026-11-30T00:00:00Z", "branches": {"main": {"commits_with_ci": 2, "commits_not_green": 1}}}"#;
        std::fs::write(month.join("2026-11.json"), november).unwrap();
        std::fs::write(month.join("2025-12.json"), r#"{"branches": {}}"#).unwrap();
        std::fs::write(month.join("notes.json"), "not a report").unwrap();
        let written = write(&data).unwrap();
        assert_eq!(written.len(), 2);
        let index: serde_json::Value = serde_json::from_slice(&std::fs::read(data.join("stats/year/2026.json")).unwrap()).unwrap();
        assert_eq!(index["hashes"]["2026-11"], hash(november));
        assert_eq!(index["months"]["2026-11"]["branches"]["main"]["commits_not_green"], 1);
        // The same reports give the same bytes.
        let before = std::fs::read(data.join("stats/year/2026.json")).unwrap();
        write(&data).unwrap();
        assert_eq!(std::fs::read(data.join("stats/year/2026.json")).unwrap(), before);
        // A report that cannot be read is left out, and the rest are still indexed.
        std::fs::write(month.join("2026-10.json"), "{").unwrap();
        assert_eq!(write(&data).unwrap().len(), 2);
        let index: serde_json::Value = serde_json::from_slice(&std::fs::read(data.join("stats/year/2026.json")).unwrap()).unwrap();
        assert!(index["months"].get("2026-10").is_none());
        assert_eq!(index["months"]["2026-11"]["branches"]["main"]["commits_not_green"], 1);
        // The index of a year with no reports left is removed, as is what a failed run left,
        // and nothing else.
        std::fs::remove_file(month.join("2025-12.json")).unwrap();
        std::fs::write(data.join("stats/year/.2024.json.partial"), "{").unwrap();
        std::fs::write(data.join("stats/year/0.json"), "{}").unwrap();
        assert_eq!(write(&data).unwrap().len(), 1);
        assert!(!data.join("stats/year/2025.json").exists());
        assert!(data.join("stats/year/0.json").exists());
        assert!(std::fs::read_dir(data.join("stats/year")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".partial")));
        std::fs::remove_dir_all(&data).unwrap();
    }
}
