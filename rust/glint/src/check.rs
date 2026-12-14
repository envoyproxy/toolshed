use anyhow::{Context, Result};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// How many empty lines there are at the end of the file, beyond the single
/// final newline. `a\n` has none, `a\n\n` has one, `a\n\n\n` has two.
pub fn trailing_blank_lines(path: &Path) -> Result<usize> {
    let mut file = File::open(path).context("Failed to open file")?;
    let size = file.metadata()?.len();
    if size == 0 {
        return Ok(0); // An empty file has no trailing blank lines
    }
    // Read the run of newline bytes at the very end of the file, from the end
    // backwards, so a large file is not read whole.
    let mut newlines: u64 = 0;
    let mut buf = [0u8; 4096];
    let mut pos = size;
    'outer: while pos > 0 {
        let chunk = std::cmp::min(buf.len() as u64, pos);
        pos -= chunk;
        file.seek(SeekFrom::Start(pos))?;
        let slice = &mut buf[..chunk as usize];
        file.read_exact(slice)?;
        for &byte in slice.iter().rev() {
            if byte == b'\n' {
                newlines += 1;
            } else {
                break 'outer;
            }
        }
    }
    // One trailing newline is the proper final newline; any more are blank lines.
    Ok(newlines.saturating_sub(1) as usize)
}

pub fn final_newline(path: &Path) -> Result<bool> {
    let mut file = File::open(path).context("Failed to open file")?;
    let size = file.metadata()?.len();
    if size == 0 {
        return Ok(false); // An empty file has no last line to end
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last_byte = [0u8; 1];
    file.read_exact(&mut last_byte)?;
    Ok(last_byte[0] != b'\n')
}

pub fn trailing_whitespace(path: &Path) -> Result<Vec<usize>> {
    let file = File::open(path).context("Failed to open file")?;
    let reader = BufReader::new(file);
    let mut lines_with_trailing = Vec::new();
    for (line_num, line) in reader.lines().enumerate() {
        let line = line?;
        if line.ends_with(' ') || line.ends_with('\t') {
            lines_with_trailing.push(line_num + 1); // 1-based line numbers
        }
    }
    Ok(lines_with_trailing)
}

pub fn mixed_indentation(path: &Path) -> Result<bool> {
    let file = File::open(path).context("Failed to open file")?;
    let reader = BufReader::new(file);
    let mut has_tab_indent = false;
    let mut has_space_indent = false;
    for line in reader.lines() {
        let line = line?;
        if line.starts_with('\t') {
            has_tab_indent = true;
        } else if line.starts_with(' ') {
            has_space_indent = true;
        }
        if has_tab_indent && has_space_indent {
            return Ok(true);
        }
    }
    Ok(false)
}
