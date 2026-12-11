//! `oncall tasks`: what whoever is on-call has to do, worked out from what GitHub's API gave, which
//! is fetched by whatever runs it, as it fetches nothing itself.

use crate::plugins::oncall::{Given, Rules, Tasks};
use std::path::Path;

/// The options, each of which has a value.
#[derive(Default)]
struct Options {
    repo: Option<String>,
    pulls: Option<String>,
    issues: Option<String>,
    deploys: Option<String>,
    reviews: Option<String>,
    maintainers: Option<String>,
    out: Option<String>,
    now: Option<String>,
    rules: Rules,
}

/// A check required of pull requests into a branch, as `<branch>:<check>`, as a branch cannot
/// have a colon in its name.
fn required(option: &str, value: &str) -> Result<(String, String), String> {
    value
        .split_once(':')
        .filter(|(branch, check)| !branch.is_empty() && !check.is_empty())
        .map(|(branch, check)| (branch.to_string(), check.to_string()))
        .ok_or_else(|| format!("{option} is not <branch>:<check>: \"{value}\""))
}

fn hours(option: &str, value: &str) -> Result<u32, String> {
    value.parse().map_err(|_| format!("{option} is not a number of hours: \"{value}\""))
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.iter();
        while let Some(option) = args.next() {
            let value = args.next().filter(|value| !value.starts_with('-')).ok_or_else(|| format!("{option} needs a value"))?.clone();
            let rules = &mut options.rules;
            match option.as_str() {
                "--repo" => options.repo = Some(value),
                "--pulls" => options.pulls = Some(value),
                "--issues" => options.issues = Some(value),
                "--deploys" => options.deploys = Some(value),
                "--reviews" => options.reviews = Some(value),
                "--maintainers" => options.maintainers = Some(value),
                "--out" => options.out = Some(value),
                "--now" => options.now = Some(value),
                "--skip-author" => rules.skip_authors.push(value),
                "--waiting-label-prefix" => rules.waiting_prefix = Some(value),
                "--owned-label" => rules.owned_label = Some(value),
                "--ci-waiting-check" => rules.ci.waiting.push(value),
                "--ci-required-check" => rules.ci.required.push(required(option, &value)?),
                "--slo-hours" => rules.slo_hours = hours(option, &value)?,
                "--slo-monday-hours" => rules.slo_monday_hours = hours(option, &value)?,
                "--stalled-after-hours" => rules.stalled_after_hours = hours(option, &value)?,
                _ => return Err(format!("Unknown option of tasks: {option}\n\n{}", super::USAGE)),
            }
        }
        Ok(options)
    }
}

fn needed<'a>(option: &'a Option<String>, name: &str) -> Result<&'a str, String> {
    option.as_deref().ok_or_else(|| format!("tasks needs --{name}\n\n{}", super::USAGE))
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path} could not be read: {e}"))
}

/// Writes what there is to do, as of `now` unless it is said when, and says how much of each.
pub fn run(args: &[String], now: &str) -> Result<String, String> {
    let mut options = Options::parse(args)?;
    let (repo, out) = (needed(&options.repo, "repo")?, needed(&options.out, "out")?);
    let texts = [("pulls", &options.pulls), ("issues", &options.issues), ("deploys", &options.deploys)]
        .map(|(name, path)| needed(path, name).and_then(read));
    let [pulls, issues, deploys] = texts;
    let (pulls, issues, deploys) = (pulls?, issues?, deploys?);
    let reviews = options.reviews.as_deref().map(read).transpose()?;
    let given = Given { pulls: &pulls, issues: &issues, deploys: &deploys, reviews: reviews.as_deref() };
    options.rules.maintainers = read(needed(&options.maintainers, "maintainers")?)?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from)
        .collect();
    let mut warned = Vec::new();
    let tasks = Tasks::warned(repo, options.now.as_deref().unwrap_or(now), &given, &options.rules, &mut warned)?;
    // What GitHub could not give, which is left out, as it often cannot, said, but not failed of.
    for warning in &warned {
        eprintln!("Warning: {warning}");
    }
    let json = serde_json::to_string_pretty(&tasks).map_err(|e| e.to_string())?;
    let out = Path::new(out);
    if let Some(directory) = out.parent().filter(|directory| !directory.as_os_str().is_empty()) {
        std::fs::create_dir_all(directory).map_err(|e| format!("{} could not be made: {e}", directory.display()))?;
    }
    std::fs::write(out, format!("{json}\n")).map_err(|e| format!("{} could not be written: {e}", out.display()))?;
    Ok(format!(
        "unassigned {}, stalled {}, triage {}, deploys {}\n",
        tasks.unassigned.len(),
        tasks.stalled.len(),
        tasks.triage.len(),
        tasks.deploys.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-08T12:00:00Z";

    /// What it is given, as files of their own, which are removed with what is beside them.
    struct Kept(std::path::PathBuf);

    impl Kept {
        fn new(name: &str) -> Kept {
            let directory = std::env::temp_dir().join(format!("oncall-tasks-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&directory).unwrap();
            let files = [
                ("pulls.json", r#"[{"number": 1, "title": "Old", "user": {"login": "eve"}, "updated_at": "2026-12-01T00:00:00Z", "assignees": [{"login": "ann"}]}]
                                  [{"number": 2, "title": "New", "user": {"login": "bot[bot]"}, "updated_at": "2026-12-08T00:00:00Z", "head": {"sha": "abc"}}]"#),
                ("issues.json", "[]"),
                ("deploys.json", r#"{"workflow_runs": [{"id": 9, "created_at": "2026-12-08T09:00:00Z", "head_sha": "abc"}]}"#),
                ("maintainers", "# Who may be assigned\nann\n\n"),
            ];
            for (name, text) in files {
                std::fs::write(directory.join(name), text).unwrap();
            }
            Kept(directory)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).display().to_string()
        }

        fn run(&self, more: &[&str]) -> Result<String, String> {
            let mut args = vec!["--repo".to_string(), "envoyproxy/envoy".into(), "--out".into(), self.path("out/tasks.json")];
            for name in ["pulls", "issues", "deploys"] {
                args.extend([format!("--{name}"), self.path(&format!("{name}.json"))]);
            }
            args.extend(["--maintainers".into(), self.path("maintainers")]);
            args.extend(more.iter().map(|arg| arg.to_string()));
            run(&args, NOW)
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn tasks_are_written() {
        let kept = Kept::new("written");
        assert_eq!(kept.run(&[]).unwrap(), "unassigned 1, stalled 1, triage 0, deploys 1\n");
        let written: Tasks = serde_json::from_str(&std::fs::read_to_string(kept.path("out/tasks.json")).unwrap()).unwrap();
        assert_eq!(written.generated, NOW);
        assert_eq!(written.unassigned[0].number, 2);
        assert_eq!(written.stalled[0].assignees, vec!["ann"]);
        assert_eq!((written.deploys[0].number, written.deploys[0].run), (2, 9));
        let said = kept.run(&["--ci-waiting-check", "authorize", "--ci-required-check", "main:Envoy/Checks", "--skip-author", "bot[bot]", "--stalled-after-hours", "200", "--now", "2026-12-09T00:00:00Z"]).unwrap();
        assert_eq!(said, "unassigned 0, stalled 0, triage 0, deploys 1\n");
        // How the reviews are going, if it is given.
        let reviews = r#"{"data": {"repository": {"pullRequests": {"nodes": [{"number": 1, "reviewDecision": "APPROVED", "comments": {"totalCount": 2}, "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}}]}}}}"#;
        std::fs::write(kept.path("reviews.json"), reviews).unwrap();
        kept.run(&["--reviews", &kept.path("reviews.json")]).unwrap();
        let written: Tasks = serde_json::from_str(&std::fs::read_to_string(kept.path("out/tasks.json")).unwrap()).unwrap();
        assert_eq!((written.stalled[0].comments, written.stalled[0].review), (Some(2), Some(crate::plugins::oncall::Decision::Approved)));
    }

    #[test]
    fn what_is_wrong_is_said() {
        let kept = Kept::new("wrong");
        assert_eq!(kept.run(&["--slo-hours", "soon"]).unwrap_err(), "--slo-hours is not a number of hours: \"soon\"");
        assert_eq!(kept.run(&["--owned-label"]).unwrap_err(), "--owned-label needs a value");
        assert_eq!(kept.run(&["--ci-required-check", "Envoy/Checks"]).unwrap_err(), "--ci-required-check is not <branch>:<check>: \"Envoy/Checks\"");
        assert!(kept.run(&["--loudly", "yes"]).unwrap_err().starts_with("Unknown option of tasks: --loudly\n"));
        assert!(kept.run(&["--now", "today"]).unwrap_err().contains("is not a time"));
        assert!(run(&["--repo".into(), "a/b".into()], NOW).unwrap_err().starts_with("tasks needs --out\n"));
        std::fs::remove_file(kept.path("issues.json")).unwrap();
        assert!(kept.run(&[]).unwrap_err().contains("issues.json could not be read"));
    }
}
