//! Writes the site's labels as the core gives them to plugins:
//!
//!   labels < labels.yaml > labels.json
//!
//! reads the labels the site has, and what has which (`crusti_sdk::labels::Labels`), checks
//! them, and writes them. Anything that is not what it should be fails, with where it is.

use crusti_sdk::labels::Labels;
use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().len() > 1 {
        eprintln!("usage: labels < labels.yaml > labels.json");
        return ExitCode::from(2);
    }
    let mut text = String::new();
    if let Err(problem) = std::io::stdin().read_to_string(&mut text) {
        eprintln!("the labels cannot be read: {problem}");
        return ExitCode::FAILURE;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let now = crusti_sdk::model::time_of(now as i64);
    let written = serde_yaml::from_str::<Labels>(&text).map_err(|problem| format!("the labels are not as they are written: {problem}"));
    match written.and_then(|written| Labels::checked(written, &now)).and_then(|labels| serde_json::to_string(&labels).map_err(|problem| problem.to_string())) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}
