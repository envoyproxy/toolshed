//! Writes the site's labels as the core gives them to plugins:
//!
//!   labels [--unpublished] < labels.yaml > labels.json
//!
//! reads the labels the site has, and what has which (`crusti_sdk::labels::Labels`), checks
//! them, and writes them. Anything that is not what it should be fails, with where it is and not
//! what it is: the line and column, or the place of the label or of what has it.
//!
//! A label on a security advisory names the advisory, which may not be published. So if anything
//! of a `security/` kind has a label, this fails without `--unpublished`, by which the caller says
//! that the file is kept only where nobody else can read it. The file has no mark of it: a reader
//! refuses a field it does not know, and the kind is there to be seen.

use crusti_sdk::labels::Labels;
use std::io::Read;
use std::process::ExitCode;

/// What the kinds of thing that may be under embargo start with: those of the security plugin.
/// All of them, so that one that is not written right is not let through.
const EMBARGOED: &str = "security/";

/// Fails if the labels name what may be under embargo, unless the caller said that they do.
fn allowed(labels: Labels, unpublished: bool) -> Result<Labels, String> {
    match labels.given.iter().any(|given| given.kind.starts_with(EMBARGOED)) && !unpublished {
        true => Err(format!("there are labels of {EMBARGOED} things, which may not be published: give --unpublished, and keep the file only where nobody else can read it")),
        false => Ok(labels),
    }
}

/// Reads the labels as they are written. The parser's message can quote them, so of a problem
/// only where it is is said.
fn read(text: &str) -> Result<Labels, String> {
    serde_yaml::from_str(text).map_err(|problem| {
        let at = problem.location().map(|at| format!(": line {} column {}", at.line(), at.column())).unwrap_or_default();
        format!("the labels are not a valid labels file{at}")
    })
}

/// The file, from the labels as they are written.
fn made(text: &str, unpublished: bool, now: &str) -> Result<String, String> {
    let labels = allowed(Labels::checked(read(text)?, now)?, unpublished)?;
    serde_json::to_string(&labels).map_err(|problem| problem.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let unpublished = args == ["--unpublished"];
    if !args.is_empty() && !unpublished {
        eprintln!("usage: labels [--unpublished] < labels.yaml > labels.json");
        return ExitCode::from(2);
    }
    let mut text = String::new();
    if let Err(problem) = std::io::stdin().read_to_string(&mut text) {
        eprintln!("the labels cannot be read: {problem}");
        return ExitCode::FAILURE;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let now = crusti_sdk::model::time_of(now as i64);
    match made(&text, unpublished, &now) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_is_said_by_where_it_is() {
        for text in ["labels:\n- name: [SECRET]\n", "labels: []\nSECRET: 1\n", "given:\n- {kind: a/b, id: x, label: y, SECRET: z}\n", "labels: SECRET\n", "given:\n- id: \"SECRET\n"] {
            let problem = read(text).unwrap_err();
            assert!(problem.starts_with("the labels are not a valid labels file: line ") && problem.contains(" column ") && !problem.contains("SECRET"), "{problem}");
        }
        assert!(read("labels: []\ngiven: []\n").is_ok());
    }

    #[test]
    fn labels_of_advisories_need_to_be_asked_for() {
        let of = |kind: &str, unpublished| made(&format!("labels: [{{name: ok, on: [{kind}]}}]\ngiven: [{{kind: {kind}, id: SECRET, label: ok}}]\n"), unpublished, "2099-01-01T00:00:00Z");
        assert!(of("tasks/task", false).unwrap().contains("\"kind\":\"tasks/task\""));
        for kind in ["security/advisory", "security/advisories"] {
            assert!(of(kind, true).unwrap().contains(kind));
            let problem = of(kind, false).unwrap_err();
            assert!(problem.contains("give --unpublished") && !problem.contains("SECRET"), "{problem}");
        }
    }
}
