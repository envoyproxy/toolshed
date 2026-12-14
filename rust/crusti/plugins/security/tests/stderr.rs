//! What the command says of the advisories it leaves out, which goes to a log that may be public.

use std::io::Write;
use std::process::{Command, Stdio};

/// What `security advisories` says, given an advisory of no known state and one that is published.
fn said(more: &[&str]) -> String {
    let given = r#"[{"ghsa_id": "GHSA-abcd-1234-wxyz", "state": "SECRET"}, {"ghsa_id": "GHSA-aaaa-aaaa-aaaa", "state": "published", "created_at": "2099-01-01T00:00:00Z", "published_at": "2099-01-01T00:00:00Z"}]"#;
    let mut command = Command::new(env!("CARGO_BIN_EXE_security"));
    command.args(["advisories", "--repo", "acme/widget"]).args(more).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut running = command.spawn().unwrap();
    running.stdin.take().unwrap().write_all(given.as_bytes()).unwrap();
    let done = running.wait_with_output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stderr).unwrap()
}

#[test]
fn that_an_unpublished_advisory_was_left_out_is_said_only_if_asked_for() {
    assert_eq!(said(&[]), "");
    let said = said(&["--unpublished"]);
    assert!(said.contains("advisory 1 (GHSA-abcd-1234-wxyz) was left out") && !said.contains("SECRET"), "{said}");
}
