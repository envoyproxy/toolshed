/// The file's lines, each without its trailing newline. Byte-based, so a file
/// that is not UTF-8 is handled rather than erroring. A `\r` before a `\n` is
/// kept on the line; callers strip it where the carriage return doesn't matter.
/// The empty remainder after a final newline is not a line, and an empty file
/// has no lines.
fn lines(content: &[u8]) -> Vec<&[u8]> {
    if content.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<&[u8]> = content.split(|&b| b == b'\n').collect();
    if content.last() == Some(&b'\n') {
        parts.pop();
    }
    parts
}

/// A line without a trailing carriage return (the `\r` of a `\r\n` ending).
fn without_cr(line: &[u8]) -> &[u8] {
    if line.last() == Some(&b'\r') {
        &line[..line.len() - 1]
    } else {
        line
    }
}

/// Whether the file is missing a final newline.
pub fn final_newline_missing(content: &[u8]) -> bool {
    !content.is_empty() && content.last() != Some(&b'\n')
}

/// The 1-based numbers of lines whose content, ignoring a `\r\n` carriage
/// return, ends in a space or a tab.
pub fn trailing_whitespace(content: &[u8]) -> Vec<usize> {
    lines(content)
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(without_cr(line).last(), Some(b' ') | Some(b'\t')))
        .map(|(i, _)| i + 1)
        .collect()
}

/// How many empty lines there are at the end of the file, beyond the single
/// final newline. `a\n` has none, `a\n\n` has one, `a\r\n\r\n` has one.
pub fn trailing_blank_lines(content: &[u8]) -> usize {
    lines(content)
        .iter()
        .rev()
        .take_while(|line| without_cr(line).is_empty())
        .count()
}

/// Whether the file mixes tab and space indentation across its lines (some line
/// starts with a tab and some other line starts with a space).
pub fn mixed_indentation(content: &[u8]) -> bool {
    let mut has_tab = false;
    let mut has_space = false;
    for line in lines(content) {
        match line.first() {
            Some(b'\t') => has_tab = true,
            Some(b' ') => has_space = true,
            _ => {}
        }
        if has_tab && has_space {
            return true;
        }
    }
    false
}
