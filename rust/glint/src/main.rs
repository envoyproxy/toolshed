mod args;
mod check;
mod files;
mod fix;

use anyhow::{Context, Result};
use clap::Parser;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use crate::args::{Args, Format};
use crate::files::{FileIssues, find_files, process_file, should_exclude};
use crate::fix::fix_file;

/// Build the list of input paths: those on the command line, plus any from
/// --files-from (a file, or stdin with `-`), split by newline or, with --null,
/// by NUL, so `git ls-files -z | glint -0 --files-from -` works.
fn input_paths(args: &Args) -> Result<Vec<PathBuf>> {
    let mut paths = args.paths.clone();
    if let Some(from) = &args.files_from {
        let data = if from.as_os_str() == "-" {
            let mut s = String::new();
            std::io::stdin()
                .read_to_string(&mut s)
                .context("Failed to read the file list from stdin")?;
            s
        } else {
            std::fs::read_to_string(from)
                .with_context(|| format!("Failed to read the file list: {}", from.display()))?
        };
        if args.null {
            paths.extend(
                data.split('\0')
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            );
        } else {
            paths.extend(
                data.lines()
                    .map(|l| l.trim_end_matches('\r'))
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            );
        }
    }
    Ok(paths)
}

/// One line per issue, for `./lint` scripts. Files are listed in a stable order.
fn print_issues_text(result: &LintResult) {
    let mut paths: Vec<&String> = result.files.keys().collect();
    paths.sort();
    for path in paths {
        let issues = &result.files[path];
        for line in &issues.trailing_whitespace {
            println!("{path}:{line}: trailing whitespace");
        }
        if issues.mixed_indentation {
            println!("{path}: mixed tabs and spaces");
        }
        if issues.no_final_newline {
            println!("{path}: no final newline");
        }
        if issues.trailing_blank_lines > 0 {
            let n = issues.trailing_blank_lines;
            let s = if n == 1 { "" } else { "s" };
            println!("{path}: {n} blank line{s} at end of file");
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct LintResult {
    files: HashMap<String, FileIssues>,
    summary: Summary,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Serialize, Deserialize)]
struct Summary {
    total_files: usize,
    files_with_issues: usize,
    total_issues: usize,
    #[serde(skip_serializing_if = "is_zero")]
    skipped: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct FixResult {
    files: HashMap<String, FixedFileInfo>,
    summary: FixSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FixedFileInfo {
    trailing_whitespace_fixed: usize,
    indentation_fixed: usize,
    final_newline_added: bool,
    trailing_blank_lines_removed: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mixed_unfixed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct FixSummary {
    total_files: usize,
    files_fixed: usize,
    total_fixes: usize,
    #[serde(skip_serializing_if = "is_zero")]
    skipped: usize,
}

fn main() -> Result<()> {
    let args = Args::parse();

    if args.spaces == Some(0) || args.tabs == Some(0) {
        eprintln!("A width of 0 is not allowed: give --spaces/--tabs a width of 1 or more");
        std::process::exit(2);
    }

    let paths = input_paths(&args)?;
    if paths.is_empty() {
        // An empty --files-from list (e.g. a glob that matched nothing) is not an
        // error: there is simply nothing to check. No paths at all is a usage error.
        if args.files_from.is_some() {
            return Ok(());
        }
        eprintln!("No paths given: pass paths, or --files-from <FILE>");
        std::process::exit(2);
    }

    let mut all_files = Vec::new();
    let mut missing = false;
    for path in &paths {
        if !path.exists() {
            eprintln!("Error: path does not exist: {}", path.display());
            missing = true;
            continue;
        }
        all_files.extend(find_files(path)?);
    }

    if all_files.is_empty() {
        // A named path that does not exist fails the run, so a typo in a lint
        // script is caught rather than passing for ever.
        if missing {
            std::process::exit(1);
        }
        eprintln!("No files to process");
        return Ok(());
    }

    // Binary files are skipped quietly; a file that cannot be read is a real
    // error and fails the run.
    let mut files = Vec::new();
    let mut skipped = 0;
    let mut read_error = false;
    for file in all_files {
        match files::is_binary(&file) {
            Ok(true) => skipped += 1,
            Ok(false) => files.push(file),
            Err(e) => {
                eprintln!("Error reading {}: {}", file.display(), e);
                read_error = true;
            }
        }
    }
    let all_files = files;

    if args.fix {
        let style = args.indent_style();
        let mut fixed_files = HashMap::new();
        let mut error_count = 0;
        let mut mixed_unfixed_any = false;
        let mut total_files_checked = 0;

        for file in &all_files {
            if should_exclude(file) {
                continue;
            }

            total_files_checked += 1;

            match fix_file(file, style) {
                Ok(outcome) => {
                    if let Some(result) = outcome.result {
                        fixed_files.insert(
                            file.display().to_string(),
                            FixedFileInfo {
                                trailing_whitespace_fixed: result.trailing_whitespace_fixed,
                                indentation_fixed: result.indentation_fixed,
                                final_newline_added: result.final_newline_added,
                                trailing_blank_lines_removed: result.trailing_blank_lines_removed,
                                mixed_unfixed: outcome.mixed_unfixed,
                            },
                        );
                    }
                    if outcome.mixed_unfixed {
                        // glint flags the mix but won't settle it either way on
                        // its own; the choice is the caller's, so the run fails
                        // until one is made.
                        eprintln!(
                            "Warning: {} mixes preceding tabs and spaces; \
                             pass --spaces or --tabs to settle it",
                            file.display()
                        );
                        mixed_unfixed_any = true;
                    }
                }
                Err(e) => {
                    eprintln!("Error fixing {}: {}", file.display(), e);
                    error_count += 1;
                }
            }
        }

        if !fixed_files.is_empty() || skipped > 0 {
            let files_fixed = fixed_files.len();
            let total_fixes: usize = fixed_files
                .values()
                .map(|f| {
                    f.trailing_whitespace_fixed
                        + f.indentation_fixed
                        + if f.final_newline_added { 1 } else { 0 }
                        + f.trailing_blank_lines_removed
                })
                .sum();

            let result = FixResult {
                files: fixed_files,
                summary: FixSummary {
                    total_files: total_files_checked,
                    files_fixed,
                    total_fixes,
                    skipped,
                },
            };

            match args.format {
                Format::Json => println!("{}", serde_json::to_string_pretty(&result)?),
                Format::Text => {
                    let mut paths: Vec<&String> = result.files.keys().collect();
                    paths.sort();
                    for path in paths {
                        println!("{path}: fixed");
                    }
                }
            }
        }

        if error_count > 0 || read_error || mixed_unfixed_any || missing {
            std::process::exit(1);
        }

        return Ok(());
    }

    let file_issues = Mutex::new(HashMap::new());
    let had_error = AtomicBool::new(false);

    all_files
        .par_iter()
        .for_each(|file| match process_file(file) {
            Ok(Some((path, issues))) => {
                let mut map = file_issues.lock().unwrap();
                map.insert(path, issues);
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("Error processing {}: {}", file.display(), e);
                had_error.store(true, Ordering::Relaxed);
            }
        });

    let files = file_issues.into_inner().unwrap();
    let total_files = all_files.len();
    let files_with_issues = files.len();
    let total_issues: usize = files.values().map(|f| f.total_issues()).sum();

    let result = LintResult {
        files,
        summary: Summary {
            total_files,
            files_with_issues,
            total_issues,
            skipped,
        },
    };

    match args.format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&result)?),
        Format::Text => print_issues_text(&result),
    }
    if files_with_issues > 0 || had_error.load(Ordering::Relaxed) || read_error || missing {
        std::process::exit(1);
    }
    Ok(())
}
