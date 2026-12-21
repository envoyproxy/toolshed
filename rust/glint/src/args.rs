use clap::{Parser, ValueEnum};
use std::path::PathBuf;

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// A JSON report (the default).
    Json,
    /// One line per issue, for `./lint` scripts.
    Text,
}

#[derive(Parser, Debug)]
#[command(name = "glint")]
#[command(about = "Lint files for whitespace issues", long_about = None)]
pub struct Args {
    #[arg(short, long)]
    pub fix: bool,

    /// How to report: `json` (the default) or `text`, one line per issue.
    #[arg(long, value_enum, default_value_t = Format::Json)]
    pub format: Format,

    /// Read the list of files from this file, one per line, or from stdin with `-`.
    /// Useful with `git ls-files`.
    #[arg(long, value_name = "FILE")]
    pub files_from: Option<PathBuf>,

    /// Paths from --files-from are separated by NUL, not newline (for `git ls-files -z`).
    #[arg(short = '0', long)]
    pub null: bool,

    /// Settle a file that mixes preceding tabs and spaces to spaces, N per tab
    /// (`--spaces` alone means 4, or give `--spaces=N`). Only touches files that
    /// are actually mixed, but in those it turns every leading tab into spaces,
    /// a Makefile's recipe tabs included. Needs --fix.
    #[arg(long, value_name = "N", num_args = 0..=1, require_equals = true,
          default_missing_value = "4", conflicts_with = "tabs", requires = "fix")]
    pub spaces: Option<usize>,

    /// Settle a file that mixes preceding tabs and spaces to tabs, one per N
    /// spaces (`--tabs` alone means 4, or give `--tabs=N`). Only touches files
    /// that are actually mixed. A leading run that isn't a whole number of tabs
    /// keeps the remaining spaces. Needs --fix.
    #[arg(long, value_name = "N", num_args = 0..=1, require_equals = true,
          default_missing_value = "4", requires = "fix")]
    pub tabs: Option<usize>,

    pub paths: Vec<PathBuf>,
}

/// How `--fix` should settle a file that mixes preceding tabs and spaces.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    /// Leave the indentation as it is (the default): glint only flags the mix.
    Leave,
    /// Make the indentation spaces, this many per tab.
    Spaces(usize),
    /// Make the indentation tabs, one per this many spaces.
    Tabs(usize),
}

impl Args {
    pub fn indent_style(&self) -> IndentStyle {
        match (self.spaces, self.tabs) {
            (Some(n), _) => IndentStyle::Spaces(n),
            (_, Some(n)) => IndentStyle::Tabs(n),
            _ => IndentStyle::Leave,
        }
    }
}
