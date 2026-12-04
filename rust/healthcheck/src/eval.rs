use crate::config::{Config, Node};
use crate::probe::{Context, Outcome, Probe};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

/// How many probes one run has under way at once, however wide or deeply
/// nested the check. A blocking probe takes a second thread while it runs.
const MAX_THREADS: usize = 32;

/// The result of one node, and of the children that decided it.
///
/// The report of a named check is shared by everything that refers to it,
/// so a report is a graph the size of the config, not a tree of every path
/// through it.
#[derive(Debug)]
pub struct Report {
    pub label: String,
    pub pass: bool,
    /// It did not pass, and not because the answer was found to be no:
    /// something could not be told. Never set when `pass` is.
    pub error: bool,
    pub detail: Option<String>,
    pub children: Vec<Arc<Report>>,
}

impl Report {
    /// Render the report as an indented tree. What a named check found is
    /// shown where it is first referenced, and only its result after that.
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.render_into(&mut out, 0, &mut BTreeSet::new());
        out
    }

    fn render_into(&self, out: &mut String, depth: usize, shown: &mut BTreeSet<*const Report>) {
        let state = match (self.pass, self.error) {
            (true, _) => "ok",
            (false, false) => "FAIL",
            (false, true) => "ERROR",
        };
        let indent = depth * 2;
        let _ = write!(out, "{:indent$}{}: {state}", "", self.label);
        if let Some(detail) = &self.detail {
            let _ = write!(out, " ({detail})");
        }
        let repeated = self
            .children
            .iter()
            .any(|child| Arc::strong_count(child) > 1 && !shown.insert(Arc::as_ptr(child)));
        if repeated {
            out.push_str(" (shown above)\n");
            return;
        }
        out.push('\n');
        for child in &self.children {
            child.render_into(out, depth + 1, shown);
        }
    }
}

/// Run the named check, once.
///
/// Its probes are run first, a bounded number at a time, and what they
/// found is then put together. No thread is spent waiting on another, so
/// the number at work does not depend on how the check is nested.
pub fn check(config: &Config, name: &str) -> Result<Report, String> {
    let node = config
        .checks
        .get(name)
        .ok_or_else(|| format!("unknown check: {name}"))?;
    let mut probes = Vec::new();
    collect(config, node, &mut probes, &mut BTreeSet::new());
    let found = run(config, &probes);
    let outcomes = probes
        .iter()
        .zip(found)
        .map(|((probe, _), outcome)| (std::ptr::from_ref(*probe), outcome))
        .collect();
    let mut report = assemble(config, node, &outcomes, &mut BTreeMap::new());
    report.label = format!("{name} > {}", report.label);
    Ok(report)
}

/// The probes under `node`, each once however it is reached.
fn collect<'a>(
    config: &'a Config,
    node: &'a Node,
    probes: &mut Vec<(&'a Probe, Duration)>,
    visited: &mut BTreeSet<&'a str>,
) {
    match node {
        Node::Probe { probe, timeout } => probes.push((probe, *timeout)),
        Node::All(nodes) | Node::Any { nodes, .. } => nodes
            .iter()
            .for_each(|node| collect(config, node, probes, visited)),
        Node::Not(inner) => collect(config, inner, probes, visited),
        // References are resolved when the config is loaded.
        Node::Ref(name) => {
            if visited.insert(name) {
                collect(config, &config.checks[name], probes, visited);
            }
        }
    }
}

/// Run every probe, up to `MAX_THREADS` at a time, each with its own
/// timeout from when it starts.
fn run(config: &Config, probes: &[(&Probe, Duration)]) -> Vec<Outcome> {
    let found: Vec<OnceLock<Outcome>> = probes.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some((probe, timeout)) = probes.get(index) else {
                break;
            };
            let ctx = Context::new(config.allow_remote, *timeout);
            // A probe that panics has found nothing out, and is no reason
            // for the rest to go unreported.
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| probe.run(&ctx)))
                .unwrap_or_else(|_| Err("probe failed unexpectedly".into()));
            let _ = found[index].set(outcome);
        }
    };
    thread::scope(|scope| {
        // This thread does its share, and all of it if no other can be had.
        for _ in 1..probes.len().min(MAX_THREADS) {
            let _ = thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    found
        .into_iter()
        .map(|outcome| outcome.into_inner().expect("every probe was run"))
        .collect()
}

/// Put together what the probes under `node` found.
fn assemble<'a>(
    config: &'a Config,
    node: &'a Node,
    outcomes: &BTreeMap<*const Probe, Outcome>,
    named: &mut BTreeMap<&'a str, Arc<Report>>,
) -> Report {
    let children = |nodes: &'a [Node], named: &mut BTreeMap<&'a str, Arc<Report>>| {
        nodes
            .iter()
            .map(|node| Arc::new(assemble(config, node, outcomes, named)))
            .collect::<Vec<_>>()
    };
    match node {
        Node::Probe { probe, .. } => {
            let outcome = &outcomes[&std::ptr::from_ref(&**probe)];
            Report {
                label: probe.to_string(),
                pass: outcome.is_ok(),
                error: outcome.as_ref().is_err_and(|failure| !failure.known),
                detail: outcome.as_ref().err().map(|failure| failure.reason.clone()),
                children: vec![],
            }
        }
        Node::All(nodes) => {
            let children = children(nodes, named);
            // A child that failed settles it. Short of that, one that
            // could not tell leaves it unsettled.
            let pass = children.iter().all(|c| c.pass);
            let failed = children.iter().any(|c| !c.pass && !c.error);
            Report {
                label: "all".to_string(),
                pass,
                error: !pass && !failed,
                detail: None,
                children,
            }
        }
        Node::Any { min, nodes } => {
            let children = children(nodes, named);
            let passed = children.iter().filter(|c| c.pass).count();
            // Enough might have passed, had they all been able to tell.
            let unsure = children.iter().filter(|c| c.error).count();
            Report {
                label: "any".to_string(),
                pass: passed >= *min,
                error: passed < *min && passed + unsure >= *min,
                detail: Some(format!("{passed} of {}, need {min}", children.len())),
                children,
            }
        }
        Node::Not(inner) => {
            let child = assemble(config, inner, outcomes, named);
            // Only a child found to be false makes this true. One that
            // could not tell is no more "not so" than it is "so".
            Report {
                label: "not".to_string(),
                pass: !child.pass && !child.error,
                error: child.error,
                detail: None,
                children: vec![Arc::new(child)],
            }
        }
        Node::Ref(name) => {
            // Put together once, and shared by everything that refers to it.
            let child = match named.get(name.as_str()) {
                Some(child) => child.clone(),
                None => {
                    let child = Arc::new(assemble(config, &config.checks[name], outcomes, named));
                    named.insert(name, child.clone());
                    child
                }
            };
            Report {
                label: format!("check {name}"),
                pass: child.pass,
                error: child.error,
                detail: None,
                children: vec![child],
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::MAX_BLOCKED;
    use std::fs;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    fn config(dir: &TempDir, yaml: &str) -> Config {
        Config::parse(&yaml.replace("$DIR", dir.path().to_str().unwrap())).unwrap()
    }

    fn pass(config: &Config, name: &str) -> bool {
        check(config, name).unwrap().pass
    }

    #[test]
    fn all_any_not_and_references() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("a"), "x").unwrap();
        let config = config(
            &dir,
            r#"
checks:
  a: {file: {path: $DIR/a}}
  b: {file: {path: $DIR/b}}
  all_pass: {all: [{check: a}, {not: {check: b}}]}
  all_fail: {all: [{check: a}, {check: b}]}
  any_pass: {any: [{check: a}, {check: b}]}
  any_fail: {any: [{check: b}, {file: {path: $DIR/c}}]}
  two_of: {any: [{check: a}, {check: b}, {check: all_pass}], min: 2}
  three_of: {any: [{check: a}, {check: b}, {check: all_pass}], min: 3}
  nested: {all: [{any: [{check: b}, {all: [{check: a}, {check: any_pass}]}]}]}
"#,
        );
        assert!(pass(&config, "a"));
        assert!(!pass(&config, "b"));
        assert!(pass(&config, "all_pass"));
        assert!(!pass(&config, "all_fail"));
        assert!(pass(&config, "any_pass"));
        assert!(!pass(&config, "any_fail"));
        assert!(pass(&config, "two_of"));
        assert!(!pass(&config, "three_of"));
        assert!(pass(&config, "nested"));
        assert!(check(&config, "missing").is_err());
    }

    #[test]
    fn not_does_not_make_a_pass_of_an_error() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("file"), "x").unwrap();
        // Under a file, so that looking for it fails with "not a
        // directory"... which is absent. Under a FIFO as a pidfile, it
        // cannot be read in time: nobody can say.
        let fifo = dir.path().join("fifo");
        let cpath = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: cpath is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);
        let config = config(
            &dir,
            r#"
checks:
  absent: {file: {path: $DIR/none}}
  stuck: {process: {pidfile: $DIR/fifo}, timeout: 100ms}
  not_absent: {not: {check: absent}}
  not_stuck: {not: {check: stuck}}
  not_not_stuck: {not: {not: {check: stuck}}}
  all_stuck: {all: [{file: {path: $DIR/file}}, {check: stuck}]}
  all_failed: {all: [{check: absent}, {check: stuck}]}
  any_stuck: {any: [{check: absent}, {check: stuck}]}
  any_passed: {any: [{file: {path: $DIR/file}}, {check: stuck}]}
  any_short: {any: [{check: absent}, {check: absent}, {check: stuck}], min: 2}
"#,
        );
        let state = |name: &str| {
            let report = check(&config, name).unwrap();
            assert!(!(report.pass && report.error), "{name}");
            (report.pass, report.error)
        };
        const OK: (bool, bool) = (true, false);
        const FAIL: (bool, bool) = (false, false);
        const ERROR: (bool, bool) = (false, true);
        assert_eq!(state("absent"), FAIL);
        assert_eq!(state("stuck"), ERROR);
        assert_eq!(state("not_absent"), OK);
        assert_eq!(state("not_stuck"), ERROR);
        assert_eq!(state("not_not_stuck"), ERROR);
        assert_eq!(state("all_stuck"), ERROR);
        assert_eq!(state("all_failed"), FAIL);
        assert_eq!(state("any_stuck"), ERROR);
        assert_eq!(state("any_passed"), OK);
        assert_eq!(state("any_short"), FAIL);
        let rendered = check(&config, "not_stuck").unwrap().render();
        assert!(
            rendered.starts_with("not_stuck > not: ERROR\n"),
            "{rendered}"
        );
        assert!(rendered.contains(": ERROR (timed out)"), "{rendered}");
    }

    #[test]
    fn report_names_what_failed() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("a"), "x").unwrap();
        let config = config(
            &dir,
            "checks: {ready: {all: [{file: {path: $DIR/a}}, {any: [{file: {path: $DIR/b}}]}]}}",
        );
        let report = check(&config, "ready").unwrap();
        assert!(!report.pass);
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        assert_eq!(
            report.render(),
            format!(
                "ready > all: FAIL\n  file {}: ok\n  any: FAIL (0 of 1, need 1)\n    file {}: FAIL (not found)\n",
                a.display(),
                b.display()
            )
        );
    }

    #[test]
    fn a_referenced_check_runs_once() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = Config::parse(&format!(
            "checks: {{up: {{tcp: {{port: {port}}}}}, twice: {{all: [{{check: up}}, {{check: up}}, {{any: [{{check: up}}]}}]}}}}"
        ))
        .unwrap();
        assert!(pass(&config, "twice"));
        let mut connections = 0;
        while listener.accept().is_ok() {
            connections += 1;
        }
        assert_eq!(connections, 1);
    }

    #[test]
    fn shared_checks_are_reported_once() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("a"), "x").unwrap();
        let config = config(
            &dir,
            "checks: {a: {file: {path: $DIR/a}}, b: {all: [{check: a}, {check: a}, {not: {check: a}}]}}",
        );
        let a = dir.path().join("a");
        assert_eq!(
            check(&config, "b").unwrap().render(),
            format!(
                "b > all: FAIL\n  check a: ok\n    file {}: ok\n  check a: ok (shown above)\n  not: FAIL\n    check a: ok (shown above)\n",
                a.display()
            )
        );
    }

    #[test]
    fn deep_shared_references_stay_small() {
        // Each check references its predecessor twice: 2^60 paths.
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("a"), "x").unwrap();
        let mut yaml = "checks:\n  c00: {file: {path: $DIR/a}}\n".to_string();
        for i in 1..=60 {
            let prev = i - 1;
            yaml +=
                &format!("  c{i:02}: {{all: [{{check: c{prev:02}}}, {{check: c{prev:02}}}]}}\n");
        }
        let config = config(&dir, &yaml);
        let start = Instant::now();
        let report = check(&config, "c60").unwrap();
        assert!(report.pass);
        // Three lines for each of the 60 checks referred to, and the root.
        assert_eq!(report.render().lines().count(), 181);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_wide_check_is_evaluated_in_full() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("a"), "x").unwrap();
        let count = MAX_THREADS * 3 + 5;
        let probes = vec!["{file: {path: $DIR/a}}"; count].join(", ");
        let config = config(
            &dir,
            &format!(
                "checks: {{wide: {{all: [{probes}]}}, one: {{any: [{probes}, {{file: {{path: $DIR/b}}}}], min: {count}}}}}"
            ),
        );
        let report = check(&config, "wide").unwrap();
        assert!(report.pass);
        assert_eq!(report.children.len(), count);
        assert!(pass(&config, "one"));
    }

    /// Run as a child of the test below, in a process with nothing else
    /// going on in it to count.
    #[test]
    #[ignore = "run by nesting_does_not_multiply_the_threads"]
    fn counts_the_threads_of_a_nested_check() {
        // Twenty groups of twenty probes, each waiting on a server that
        // never answers: 400 at once, were each to have a thread.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let probe = format!("{{http: {{port: {port}}}, timeout: 50ms}}");
        let group = format!("{{all: [{}]}}", vec![probe; 20].join(", "));
        let config = Config::parse(&format!(
            "checks: {{deep: {{all: [{}]}}}}",
            vec![group; 20].join(", ")
        ))
        .unwrap();
        let threads = || {
            fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find_map(|line| line.strip_prefix("Threads:")?.trim().parse::<usize>().ok())
                .unwrap()
        };
        let before = threads();
        let started = Instant::now();
        let peak = thread::scope(|scope| {
            let run = scope.spawn(|| check(&config, "deep").unwrap());
            let mut peak = 0;
            while !run.is_finished() {
                peak = peak.max(threads());
                thread::sleep(Duration::from_millis(5));
            }
            let report = run.join().unwrap();
            assert!(!report.pass);
            assert_eq!(report.children.len(), 20);
            peak
        });
        // The one that ran the check, and those it shared the probes with.
        // Each probe has one more out while it looks up where to connect,
        // which it leaves behind if that takes longer than the probe has,
        // as it can here. Those have a limit of their own.
        assert!(
            peak <= before + MAX_THREADS + MAX_BLOCKED,
            "{peak} threads, from {before}"
        );
        // And they are kept busy: one at a time this would take 20s.
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn nesting_does_not_multiply_the_threads() {
        // In this process the other tests have threads of their own.
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--ignored",
                "--test-threads=1",
                "eval::tests::counts_the_threads_of_a_nested_check",
            ])
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{output}");
        assert!(output.contains("1 passed"), "{output}");
    }

    #[test]
    fn siblings_run_concurrently() {
        // Accepts connections but never answers, so each probe uses its
        // whole timeout.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let probes = vec![format!("{{http: {{port: {port}}}, timeout: 300ms}}"); 8].join(", ");
        let config = Config::parse(&format!("checks: {{slow: {{all: [{probes}]}}}}")).unwrap();
        let start = Instant::now();
        assert!(!pass(&config, "slow"));
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
        // Run one after another they would take 2.4s.
        assert!(elapsed < Duration::from_millis(2000), "{elapsed:?}");
    }
}
