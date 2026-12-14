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

pub fn fix_file(path: &Path) -> Result<Option<FixResult>> {
    let content = fs::read_to_string(path)
        .with_context(|| format!("Failed to read file: {}", path.display()))?;

    let all_lines: Vec<&str> = content.lines().collect();

    // Drop blank lines at the end of the file (empty or whitespace-only), so the
    // file ends with a single final newline and no trailing blank lines.
    let mut end = all_lines.len();
    while end > 0 && all_lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let trailing_blank_lines_removed = all_lines.len() - end;

    let mut fixed_lines = Vec::new();
    let mut trailing_whitespace_fixed = 0;
    let mut tabs_converted = 0;
    let mut changed = trailing_blank_lines_removed > 0;

    for line in &all_lines[..end] {
        let mut fixed_line = line.to_string();

        let tab_count = fixed_line.chars().filter(|&c| c == '\t').count();

        if tab_count > 0 {
            fixed_line = fixed_line.replace('\t', "    ");
            tabs_converted += tab_count;
            changed = true;
        }

        let trimmed = fixed_line.trim_end();
        if trimmed.len() < fixed_line.len() {
            fixed_line = trimmed.to_string();
            trailing_whitespace_fixed += 1;
            changed = true;
        }

        fixed_lines.push(fixed_line);
    }

    let needs_final_newline = !content.is_empty() && !content.ends_with('\n');
    let mut fixed_content = fixed_lines.join("\n");

    // Any file with content left ends with exactly one newline.
    if !fixed_content.is_empty() {
        fixed_content.push('\n');
    }
    if needs_final_newline {
        changed = true;
    }

    if changed {
        fs::write(path, fixed_content)
            .with_context(|| format!("Failed to write file: {}", path.display()))?;

        Ok(Some(FixResult {
            trailing_whitespace_fixed,
            tabs_converted,
            final_newline_added: needs_final_newline,
            trailing_blank_lines_removed,
        }))
    } else {
        Ok(None)
    }
}
