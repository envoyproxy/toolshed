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

    pub paths: Vec<PathBuf>,
}
