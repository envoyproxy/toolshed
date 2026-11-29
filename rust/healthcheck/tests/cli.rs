use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn healthcheck(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_healthcheck"))
        .args(args)
        .output()
        .unwrap()
}

fn is_root() -> bool {
    fs::metadata("/proc/self").unwrap().uid() == 0
}

fn write_config(dir: &TempDir, mode: u32) -> String {
    let present = dir.path().join("present");
    fs::write(&present, "x").unwrap();
    let config = dir.path().join("healthcheck.yaml");
    fs::write(
        &config,
        format!(
            "checks:\n  up: {{file: {{path: {0}}}}}\n  down: {{file: {{path: {1}}}}}\n  both: {{all: [{{file: {{path: {0}}}}}, {{not: {{file: {{path: {1}}}}}}}]}}\n",
            present.display(),
            dir.path().join("absent").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&config, fs::Permissions::from_mode(mode)).unwrap();
    config.to_str().unwrap().to_string()
}

#[test]
fn usage_errors_exit_3() {
    let output = healthcheck(&[]);
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage:"));
    assert_eq!(healthcheck(&["--bogus", "x"]).status.code(), Some(3));
}

#[test]
fn help_and_version() {
    let output = healthcheck(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("Usage:"));
    let output = healthcheck(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("healthcheck "));
}

#[test]
fn nobody_listening_is_not_a_crash() {
    use std::process::Stdio;
    // Output going nowhere must not turn an answer into an abort.
    for args in [&["--help"][..], &["--version"], &[]] {
        let closed = std::fs::OpenOptions::new().write(true).open("/dev/full");
        let Ok(full) = closed else { return };
        let status = Command::new(env!("CARGO_BIN_EXE_healthcheck"))
            .args(args)
            .stdout(Stdio::from(full.try_clone().unwrap()))
            .stderr(Stdio::from(full))
            .status()
            .unwrap();
        let expected = if args.is_empty() { 3 } else { 0 };
        assert_eq!(status.code(), Some(expected), "{args:?}");
    }
}

#[test]
fn arguments_that_are_not_text_are_a_usage_error() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let status = Command::new(env!("CARGO_BIN_EXE_healthcheck"))
        .arg(OsStr::from_bytes(b"\xff\xfe"))
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(3));
}

#[test]
fn missing_config_exits_3() {
    let output = healthcheck(&["-c", "/nonexistent/healthcheck.yaml", "up"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
}

#[test]
fn refuses_a_config_the_caller_controls() {
    if is_root() {
        return;
    }
    let dir = TempDir::new().unwrap();
    for mode in [0o644, 0o444] {
        let config = write_config(&dir, mode);
        let output = healthcheck(&["-c", &config, "up"]);
        assert_eq!(output.status.code(), Some(3), "mode {mode:o}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("refusing config"), "{stderr}");
        fs::remove_file(Path::new(&config)).unwrap();
    }
}

/// Run the binary as an unprivileged user. Only root can do this.
fn healthcheck_as_nobody(args: &[&str]) -> Output {
    use std::os::unix::process::CommandExt;
    Command::new(env!("CARGO_BIN_EXE_healthcheck"))
        .args(args)
        .uid(65534)
        .gid(65534)
        .output()
        .unwrap()
}

/// A config only root can create: owned by root, readable by anyone.
#[test]
fn runs_checks_from_a_trusted_config() {
    if !is_root() {
        return;
    }
    let dir = TempDir::new().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    let config = write_config(&dir, 0o644);

    for run in [healthcheck, healthcheck_as_nobody] {
        let output = run(&["-c", &config, "up"]);
        assert_eq!(output.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&output.stdout).starts_with("up > file "));

        let output = run(&["-c", &config, "down"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stdout).contains("FAIL (not found)"));

        let output = run(&["-c", &config, "-q", "down"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());

        // Quietly, listing is only a check that the config loads.
        let output = run(&["-c", &config, "-q", "list"]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stdout.is_empty());

        let output = run(&["-c", &config, "list"]);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "both\ndown\nup\n");

        assert_eq!(run(&["-c", &config, "nope"]).status.code(), Some(3));
    }

    // The environment changes nothing: here it would stop any thread
    // from starting, were it listened to.
    let output = Command::new(env!("CARGO_BIN_EXE_healthcheck"))
        .args(["-c", &config, "both"])
        .env("RUST_MIN_STACK", "99999999999999999")
        .env("LOCALDOMAIN", "invalid")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // Once anyone may write it, only root will still load it.
    fs::set_permissions(&config, fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(healthcheck(&["-c", &config, "up"]).status.code(), Some(0));
    let output = healthcheck_as_nobody(&["-c", &config, "up"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("refusing config"));
}
