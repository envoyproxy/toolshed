use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

#[derive(Debug)]
pub struct FixResult {
    pub trailing_whitespace_fixed: usize,
    pub tabs_converted: usize,
    pub final_newline_added: bool,
    pub trailing_blank_lines_removed: usize,
}

struct Line<'a> {
    body: &'a [u8],
    ending: &'a [u8],
}

/// Split content into lines, keeping each line's ending (`\r\n`, `\n`, or none
/// on a last line with no final newline) so a fix preserves it.
fn split_lines(content: &[u8]) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    if content.is_empty() {
        return lines;
    }
    let ends_nl = content.last() == Some(&b'\n');
    let segments: Vec<&[u8]> = content.split(|&b| b == b'\n').collect();
    let n = segments.len();
    for (i, seg) in segments.into_iter().enumerate() {
        let is_last = i == n - 1;
        if is_last && ends_nl {
            // The empty remainder after the final newline is not a line.
            continue;
        }
        let has_newline = !(is_last && !ends_nl);
        if has_newline && seg.last() == Some(&b'\r') {
            lines.push(Line { body: &seg[..seg.len() - 1], ending: b"\r\n" });
        } else if has_newline {
            lines.push(Line { body: seg, ending: b"\n" });
        } else {
            lines.push(Line { body: seg, ending: b"" });
        }
    }
    lines
}

pub fn fix_file(path: &Path) -> Result<Option<FixResult>> {
    let content =
        fs::read(path).with_context(|| format!("Failed to read file: {}", path.display()))?;
    if content.is_empty() {
        return Ok(None);
    }

    let lines = split_lines(&content);

    // Drop blank lines at the end of the file, so it ends with a single final
    // newline and no trailing blank lines.
    let mut end = lines.len();
    while end > 0 && lines[end - 1].body.is_empty() {
        end -= 1;
    }
    let trailing_blank_lines_removed = lines.len() - end;
    let mut changed = trailing_blank_lines_removed > 0;

    // What to end an added final newline with: match the file's own endings.
    let final_ending: &[u8] = if end >= 2 { lines[end - 2].ending } else { b"\n" };

    let mut out: Vec<u8> = Vec::with_capacity(content.len());
    let mut trailing_whitespace_fixed = 0;
    let mut tabs_converted = 0;
    let mut final_newline_added = false;

    for (i, line) in lines[..end].iter().enumerate() {
        let mut body = line.body.to_vec();

        let tabs = body.iter().filter(|&&b| b == b'\t').count();
        if tabs > 0 {
            body = body
                .iter()
                .flat_map(|&b| if b == b'\t' { vec![b' '; 4] } else { vec![b] })
                .collect();
            tabs_converted += tabs;
            changed = true;
        }

        let trimmed_len = body
            .iter()
            .rposition(|&b| b != b' ' && b != b'\t')
            .map_or(0, |p| p + 1);
        if trimmed_len < body.len() {
            body.truncate(trimmed_len);
            trailing_whitespace_fixed += 1;
            changed = true;
        }

        out.extend_from_slice(&body);
        if i == end - 1 && line.ending.is_empty() {
            // The last line had no final newline: add one, in the file's style.
            out.extend_from_slice(final_ending);
            final_newline_added = true;
            changed = true;
        } else {
            out.extend_from_slice(line.ending);
        }
    }

    if changed {
        fs::write(path, &out)
            .with_context(|| format!("Failed to write file: {}", path.display()))?;

        Ok(Some(FixResult {
            trailing_whitespace_fixed,
            tabs_converted,
            final_newline_added,
            trailing_blank_lines_removed,
        }))
    } else {
        Ok(None)
    }
}
