use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

use crate::args::IndentStyle;
use crate::check;

#[derive(Debug)]
pub struct FixResult {
    pub trailing_whitespace_fixed: usize,
    pub indentation_fixed: usize,
    pub final_newline_added: bool,
    pub trailing_blank_lines_removed: usize,
}

#[derive(Debug)]
pub struct FixOutcome {
    /// Present when the file was changed on disk.
    pub result: Option<FixResult>,
    /// The file mixes preceding tabs and spaces and no `--spaces`/`--tabs` was
    /// given, so glint left the indentation as it found it.
    pub mixed_unfixed: bool,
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
            lines.push(Line {
                body: &seg[..seg.len() - 1],
                ending: b"\r\n",
            });
        } else if has_newline {
            lines.push(Line {
                body: seg,
                ending: b"\n",
            });
        } else {
            lines.push(Line {
                body: seg,
                ending: b"",
            });
        }
    }
    lines
}

/// The length of the leading whitespace (spaces and tabs) of a line body.
fn indent_len(body: &[u8]) -> usize {
    body.iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count()
}

/// Rewrite a run of leading whitespace in the chosen style. Spaces makes every
/// tab `n` spaces; Tabs makes every `n` leading spaces a tab, keeping a shorter
/// trailing run of spaces and any tabs. Returns None when nothing changes.
fn settle_indent(indent: &[u8], style: IndentStyle) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(indent.len());
    match style {
        IndentStyle::Leave => return None,
        IndentStyle::Spaces(n) => {
            for &b in indent {
                if b == b'\t' {
                    out.extend(std::iter::repeat_n(b' ', n));
                } else {
                    out.push(b' ');
                }
            }
        }
        IndentStyle::Tabs(n) => {
            let mut spaces = 0;
            for &b in indent {
                if b == b' ' {
                    spaces += 1;
                    if n != 0 && spaces == n {
                        out.push(b'\t');
                        spaces = 0;
                    }
                } else {
                    out.extend(std::iter::repeat_n(b' ', spaces));
                    spaces = 0;
                    out.push(b'\t');
                }
            }
            out.extend(std::iter::repeat_n(b' ', spaces));
        }
    }
    if out == indent { None } else { Some(out) }
}

pub fn fix_file(path: &Path, style: IndentStyle) -> Result<FixOutcome> {
    let content =
        fs::read(path).with_context(|| format!("Failed to read file: {}", path.display()))?;
    if content.is_empty() {
        return Ok(FixOutcome {
            result: None,
            mixed_unfixed: false,
        });
    }

    // glint only settles the indentation of a file that actually mixes
    // preceding tabs and spaces; a file that is consistent is left alone.
    let mixed = check::mixed_indentation(&content);
    let settle = if mixed { style } else { IndentStyle::Leave };
    let mixed_unfixed = mixed && style == IndentStyle::Leave;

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
    let final_ending: &[u8] = if end >= 2 {
        lines[end - 2].ending
    } else {
        b"\n"
    };

    let mut out: Vec<u8> = Vec::with_capacity(content.len());
    let mut trailing_whitespace_fixed = 0;
    let mut indentation_fixed = 0;
    let mut final_newline_added = false;

    for (i, line) in lines[..end].iter().enumerate() {
        let mut body = line.body.to_vec();

        if settle != IndentStyle::Leave {
            let len = indent_len(&body);
            if let Some(new_indent) = settle_indent(&body[..len], settle) {
                let mut rebuilt = new_indent;
                rebuilt.extend_from_slice(&body[len..]);
                body = rebuilt;
                indentation_fixed += 1;
                changed = true;
            }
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

    let result = if changed {
        fs::write(path, &out)
            .with_context(|| format!("Failed to write file: {}", path.display()))?;
        Some(FixResult {
            trailing_whitespace_fixed,
            indentation_fixed,
            final_newline_added,
            trailing_blank_lines_removed,
        })
    } else {
        None
    };

    Ok(FixOutcome {
        result,
        mixed_unfixed,
    })
}
