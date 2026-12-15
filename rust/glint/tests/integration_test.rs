use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tempfile::TempDir;

/// The compiled glint binary. Running it directly (rather than `cargo run`)
/// keeps the tests from racing on the build lock when they run in parallel.
fn glint() -> Command {
    Command::new(env!("CARGO_BIN_EXE_glint"))
}

fn run_glint_test(fixture_name: &str, expect_success: bool) {
    let mut cmd = glint();

    // Get the path to the test fixture
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(fixture_name);

    cmd.arg(&fixture_path);

    let output = cmd.output().expect("Failed to execute glint");

    // Check exit code
    if expect_success {
        assert!(
            output.status.success(),
            "Expected glint to exit with zero status for {}, got {:?}",
            fixture_name,
            output.status.code()
        );
    } else {
        assert!(
            !output.status.success(),
            "Expected glint to exit with non-zero status for {}",
            fixture_name
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "Expected exit code 1 for {}",
            fixture_name
        );
    }

    // Parse the actual JSON output
    let stdout = String::from_utf8_lossy(&output.stdout);
    let actual_json: Value = serde_json::from_str(&stdout).expect(&format!(
        "Failed to parse JSON output for {}: {}",
        fixture_name, stdout
    ));

    // Load expected JSON
    let expected_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(format!("{}.expected.json", fixture_name));

    let expected_content = fs::read_to_string(&expected_path).expect(&format!(
        "Failed to read expected file: {:?}",
        expected_path
    ));

    let mut expected_json: Value = serde_json::from_str(&expected_content).expect(&format!(
        "Failed to parse expected JSON for {}",
        fixture_name
    ));

    // Normalize file paths in expected JSON to match actual output
    if let Some(files) = expected_json
        .get_mut("files")
        .and_then(|f| f.as_object_mut())
    {
        let mut normalized_files = serde_json::Map::new();
        for (key, value) in files.iter() {
            // Convert relative path in expected to absolute path
            let absolute_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(key)
                .to_string_lossy()
                .to_string();
            normalized_files.insert(absolute_path, value.clone());
        }
        *files = normalized_files;
    }

    // Compare JSON
    assert_eq!(
        actual_json,
        expected_json,
        "JSON output mismatch for {}.\nActual:\n{}\nExpected:\n{}",
        fixture_name,
        serde_json::to_string_pretty(&actual_json).unwrap(),
        serde_json::to_string_pretty(&expected_json).unwrap()
    );
}

fn run_glint_fix_test(fixture_name: &str) {
    // Create a temp directory and copy the test file
    let temp_dir = TempDir::new().expect("Failed to create temp directory");
    let temp_file = temp_dir.path().join(fixture_name);

    // Copy the fixture to temp location
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(fixture_name);

    fs::copy(&fixture_path, &temp_file).expect(&format!(
        "Failed to copy fixture {} to temp location",
        fixture_name
    ));

    // First run glint to check if the file has issues
    let mut check_cmd = glint();
    check_cmd.arg(&temp_file);

    let check_output = check_cmd.output().expect("Failed to execute glint check");
    let has_issues = !check_output.status.success();

    // Run glint --fix
    let mut cmd = glint();
    cmd.arg("--fix");
    cmd.arg(&temp_file);

    let output = cmd.output().expect("Failed to execute glint --fix");

    // A file that mixes preceding tabs and spaces can't be settled by --fix
    // alone, so the run fails for it; every other fixture fixes cleanly.
    let expect_fix_json_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(format!("{}.expected_fix.json", fixture_name));
    let mixed = fs::read_to_string(&expect_fix_json_path)
        .map(|s| s.contains("\"mixed_unfixed\": true"))
        .unwrap_or(false);
    assert_eq!(
        output.status.success(),
        !mixed,
        "Unexpected glint --fix exit for {}, got {:?}\nOutput: {}",
        fixture_name,
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    // If the file had issues, we should get JSON output
    let stdout = String::from_utf8_lossy(&output.stdout);
    if has_issues {
        // Parse the JSON output
        let actual_json: Value = serde_json::from_str(&stdout).expect(&format!(
            "Expected JSON output for {} but got: {}",
            fixture_name, stdout
        ));

        // Load expected fix JSON
        let expected_fix_json_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(format!("{}.expected_fix.json", fixture_name));

        if expected_fix_json_path.exists() {
            let expected_json_content =
                fs::read_to_string(&expected_fix_json_path).expect(&format!(
                    "Failed to read expected fix JSON: {:?}",
                    expected_fix_json_path
                ));

            let mut expected_json: Value = serde_json::from_str(&expected_json_content).expect(
                &format!("Failed to parse expected fix JSON for {}", fixture_name),
            );

            // Normalize file paths in expected JSON to match actual output
            if let Some(files) = expected_json
                .get_mut("files")
                .and_then(|f| f.as_object_mut())
            {
                let mut normalized_files = serde_json::Map::new();
                for (_key, value) in files.iter() {
                    // The actual output will have the temp file path
                    let temp_file_str = temp_file.to_string_lossy().to_string();
                    normalized_files.insert(temp_file_str, value.clone());
                }
                *files = normalized_files;
            }

            // Compare JSON output
            assert_eq!(
                actual_json,
                expected_json,
                "Fix JSON output mismatch for {}.\nActual:\n{}\nExpected:\n{}",
                fixture_name,
                serde_json::to_string_pretty(&actual_json).unwrap(),
                serde_json::to_string_pretty(&expected_json).unwrap()
            );
        }
    } else {
        // If no issues, there should be no output
        assert!(
            stdout.is_empty(),
            "Expected no output for clean file {}, but got: {}",
            fixture_name,
            stdout
        );
    }

    // Read the fixed content
    let fixed_content = fs::read_to_string(&temp_file)
        .expect(&format!("Failed to read fixed file for {}", fixture_name));

    // Read the expected fixed content
    let expected_fixed_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(format!("{}.expected_fixed", fixture_name));

    let expected_fixed_content = fs::read_to_string(&expected_fixed_path).expect(&format!(
        "Failed to read expected fixed file: {:?}",
        expected_fixed_path
    ));

    // Compare the fixed content with expected
    assert_eq!(
        fixed_content, expected_fixed_content,
        "Fixed content mismatch for {}.\nActual:\n{}\nExpected:\n{}",
        fixture_name, fixed_content, expected_fixed_content
    );
}

#[test]
fn test_bad_txt() {
    run_glint_test("bad.txt", false);
}

#[test]
fn test_bad2_txt() {
    run_glint_test("bad2.txt", false);
}

#[test]
fn test_bad3_txt() {
    run_glint_test("bad3.txt", false);
}

#[test]
fn test_good_txt() {
    run_glint_test("good.txt", true);
}

#[test]
fn test_bad4_txt() {
    run_glint_test("bad4.txt", false);
}

#[test]
fn test_empty_txt() {
    run_glint_test("empty.txt", true);
}

#[test]
fn test_bad5_txt() {
    run_glint_test("bad5.txt", false);
}

// A binary file is skipped quietly and counted, not linted as text.
#[test]
fn test_binary_bin() {
    run_glint_test("binary.bin", true);
}

// A binary file alongside a text file with issues: the binary is skipped and
// the text file is still reported, and the run fails for the text file.
#[test]
fn test_binary_skipped_beside_text() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("image.bin"), b"\x89PNG\x00\x00bytes\x00").unwrap();
    fs::write(dir.path().join("code.txt"), "trailing \nok\n").unwrap();

    let output = glint()
        .args([dir.path().to_str().unwrap()])
        .output()
        .expect("run glint");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected failure for the text file"
    );
    let json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).expect("json output");
    assert_eq!(json["summary"]["skipped"], 1, "the binary file is skipped");
    assert_eq!(
        json["summary"]["total_files"], 1,
        "only the text file is checked"
    );
    assert_eq!(json["summary"]["files_with_issues"], 1);
    let files = json["files"].as_object().unwrap();
    assert_eq!(files.len(), 1);
    assert!(files.keys().next().unwrap().ends_with("code.txt"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("image.bin"), "skipping is quiet: {stderr}");
}

// A CRLF file: check flags the trailing blank line, and --fix keeps the CRLF.
#[test]
fn test_crlf_preserved_on_fix() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("w.txt");
    fs::write(&f, b"a\r\nb\r\n\r\n").unwrap();

    let output = glint()
        .args([f.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert_eq!(output.status.code(), Some(1));
    let json: Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).unwrap();
    let issues = json["files"].as_object().unwrap().values().next().unwrap();
    assert_eq!(
        issues["trailing_blank_lines"], 1,
        "the CRLF blank line is flagged"
    );

    let fixed = glint()
        .args(["--fix", f.to_str().unwrap()])
        .output()
        .expect("run glint --fix");
    assert!(fixed.status.success());
    assert_eq!(
        fs::read(&f).unwrap(),
        b"a\r\nb\r\n",
        "line endings are kept"
    );
}

// A text file that isn't UTF-8 is checked, not errored on.
#[test]
fn test_non_utf8_is_checked() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("latin1.txt");
    fs::write(&f, b"caf\xe9 \n").unwrap(); // 'é' in latin-1, with a trailing space

    let output = glint()
        .args([f.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert_eq!(
        output.status.code(),
        Some(1),
        "trailing whitespace is flagged"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("Failed to"), "no read error: {stderr}");
    let json: Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).unwrap();
    let issues = json["files"].as_object().unwrap().values().next().unwrap();
    assert_eq!(issues["trailing_whitespace"], serde_json::json!([1]));
}

// --fix alone warns about a file that mixes preceding tabs and spaces and
// leaves the indentation (and so the mix) as it found it.
#[test]
fn test_fix_mixed_warns_and_leaves_tabs() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("m.txt");
    fs::write(&f, b"\tx\n y\n").unwrap();

    let output = glint()
        .args(["--fix", f.to_str().unwrap()])
        .output()
        .expect("run glint --fix");
    assert_eq!(
        output.status.code(),
        Some(1),
        "--fix alone fails on an unsettled mix"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("mixes preceding tabs and spaces"));
    assert_eq!(fs::read(&f).unwrap(), b"\tx\n y\n", "the tab is left alone");

    // The mix is still flagged by a plain check.
    let check = glint()
        .args([f.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert_eq!(check.status.code(), Some(1));
}

// --fix --spaces settles a mixed file to spaces, and leaves a consistent file
// alone.
#[test]
fn test_fix_spaces_settles_mixed() {
    let dir = TempDir::new().expect("temp dir");
    let mixed = dir.path().join("m.txt");
    fs::write(&mixed, b"\tx\n y\n").unwrap();
    let output = glint()
        .args(["--fix", "--spaces=4", mixed.to_str().unwrap()])
        .output()
        .expect("run glint --fix --spaces");
    assert!(output.status.success());
    assert_eq!(
        fs::read(&mixed).unwrap(),
        b"    x\n y\n",
        "the tab becomes 4 spaces"
    );
    // Settled: a plain check now passes.
    let check = glint()
        .args([mixed.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert!(check.status.success(), "no mix remains");

    // A consistent (all-tabs) file is not touched by --spaces.
    let consistent = dir.path().join("t.txt");
    fs::write(&consistent, b"\tx\n\ty\n").unwrap();
    let output = glint()
        .args(["--fix", "--spaces", consistent.to_str().unwrap()])
        .output()
        .expect("run glint --fix --spaces");
    assert!(output.status.success());
    assert_eq!(
        fs::read(&consistent).unwrap(),
        b"\tx\n\ty\n",
        "consistent tabs are kept"
    );
}

// --fix --tabs settles a mixed file the other way.
#[test]
fn test_fix_tabs_settles_mixed() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("m.txt");
    fs::write(&f, b"    x\n\ty\n").unwrap();
    let output = glint()
        .args(["--fix", "--tabs=4", f.to_str().unwrap()])
        .output()
        .expect("run glint --fix --tabs");
    assert!(output.status.success());
    assert_eq!(
        fs::read(&f).unwrap(),
        b"\tx\n\ty\n",
        "the 4 spaces become a tab"
    );
}

// A named path that does not exist fails the run, so a typo in a lint script
// is caught rather than passing silently.
#[test]
fn test_missing_path_fails() {
    let dir = TempDir::new().expect("temp dir");
    let missing = dir.path().join("nope.txt");
    let output = glint()
        .args([missing.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert_eq!(output.status.code(), Some(1), "a missing path fails");
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not exist"));
}

// A missing path fails the run even when other, valid paths are given, so a
// typo in a lint script is caught rather than hidden by the files beside it.
#[test]
fn test_missing_path_among_valid_fails() {
    let dir = TempDir::new().expect("temp dir");
    let good = dir.path().join("good.txt");
    fs::write(&good, b"clean\n").unwrap();
    let missing = dir.path().join("nope.txt");
    let output = glint()
        .args([good.to_str().unwrap(), missing.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert_eq!(
        output.status.code(),
        Some(1),
        "a missing path fails beside a good one"
    );
}

// A width of 0 would delete the indentation; it is refused.
#[test]
fn test_zero_width_refused() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("m.txt");
    fs::write(&f, b"\ta\n b\n").unwrap();
    for arg in ["--spaces=0", "--tabs=0"] {
        let output = glint()
            .args(["--fix", arg, f.to_str().unwrap()])
            .output()
            .expect("run glint");
        assert!(!output.status.success(), "{arg} is refused");
        assert_eq!(fs::read(&f).unwrap(), b"\ta\n b\n", "{arg} changes nothing");
    }
}

// --spaces/--tabs without --fix is a usage error, not a silent no-op.
#[test]
fn test_indent_style_requires_fix() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("m.txt");
    fs::write(&f, b"\ta\n b\n").unwrap();
    let output = glint()
        .args(["--spaces=4", f.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert!(
        !output.status.success(),
        "--spaces without --fix is rejected"
    );
}

// An empty --files-from list is not an error: there is just nothing to check.
#[test]
fn test_empty_files_from_is_ok() {
    let dir = TempDir::new().expect("temp dir");
    let list = dir.path().join("list.txt");
    fs::write(&list, b"").unwrap();
    let output = glint()
        .args(["--files-from", list.to_str().unwrap()])
        .output()
        .expect("run glint");
    assert!(output.status.success(), "an empty --files-from list is ok");
}

// A directory walk doesn't descend into .git.
#[test]
fn test_walk_skips_dot_git() {
    let dir = TempDir::new().expect("temp dir");
    fs::create_dir(dir.path().join(".git")).unwrap();
    fs::write(
        dir.path().join(".git").join("COMMIT_EDITMSG"),
        "trailing \n",
    )
    .unwrap();
    fs::write(dir.path().join("clean.txt"), "fine\n").unwrap();

    let output = glint()
        .args([dir.path().to_str().unwrap()])
        .output()
        .expect("run glint");

    assert!(output.status.success(), "the .git file must not be checked");
    let json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).expect("json output");
    assert_eq!(
        json["summary"]["total_files"], 1,
        "only clean.txt is walked"
    );
}

// `--format text` prints one line per issue, not JSON.
#[test]
fn test_format_text() {
    let dir = TempDir::new().expect("temp dir");
    let f = dir.path().join("x.txt");
    fs::write(&f, "bad \n\n\n").unwrap();

    let output = glint()
        .args(["--format", "text", f.to_str().unwrap()])
        .output()
        .expect("run glint");

    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("x.txt:1: trailing whitespace"), "got: {text}");
    assert!(text.contains("2 blank lines at end of file"), "got: {text}");
    assert!(
        !text.trim_start().starts_with('{'),
        "text mode must not be JSON"
    );
}

// --files-from - reads the file list from stdin, for `git ls-files | glint`.
#[test]
fn test_files_from_stdin() {
    use std::io::Write;
    use std::process::Stdio;

    let dir = TempDir::new().expect("temp dir");
    let good = dir.path().join("a.txt");
    fs::write(&good, "ok\n").unwrap();
    let bad = dir.path().join("b.txt");
    fs::write(&bad, "oops \n").unwrap();
    let list = format!("{}\n{}\n", good.display(), bad.display());

    let mut child = glint()
        .args(["--files-from", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn glint");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(list.as_bytes())
        .unwrap();
    let output = child.wait_with_output().expect("wait glint");

    assert_eq!(
        output.status.code(),
        Some(1),
        "b.txt has trailing whitespace"
    );
    let json: Value =
        serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).expect("json output");
    assert_eq!(json["summary"]["total_files"], 2);
    assert_eq!(json["summary"]["files_with_issues"], 1);
}

// A file that cannot be read fails the run, rather than only warning.
#[test]
fn test_unreadable_file_fails() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("secret.txt");
    fs::write(&path, "data\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

    // Readable by root regardless of mode; skip the assertion when running as root.
    let readable = fs::File::open(&path).is_ok();
    let output = glint()
        .args([path.to_str().unwrap()])
        .output()
        .expect("run glint");
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));

    if !readable {
        assert_eq!(
            output.status.code(),
            Some(1),
            "an unreadable file fails the run"
        );
        assert!(
            !String::from_utf8_lossy(&output.stderr).is_empty(),
            "it says why"
        );
    }
}

// Fix tests
#[test]
fn test_fix_bad_txt() {
    run_glint_fix_test("bad.txt");
}

#[test]
fn test_fix_bad2_txt() {
    run_glint_fix_test("bad2.txt");
}

#[test]
fn test_fix_bad3_txt() {
    run_glint_fix_test("bad3.txt");
}

#[test]
fn test_fix_bad4_txt() {
    run_glint_fix_test("bad4.txt");
}

#[test]
fn test_fix_good_txt() {
    run_glint_fix_test("good.txt");
}

#[test]
fn test_fix_empty_txt() {
    run_glint_fix_test("empty.txt");
}

#[test]
fn test_fix_bad5_txt() {
    run_glint_fix_test("bad5.txt");
}

// To add more tests, just create:
// 1. A fixture file: tests/fixtures/badN.txt
// 2. An expected file: tests/fixtures/badN.txt.expected.json
// 3. An expected fixed file: tests/fixtures/badN.txt.expected_fixed
// 4. An expected fix JSON file: tests/fixtures/badN.txt.expected_fix.json
// 5. Test functions:
// #[test]
// fn test_badN_txt() {
//     run_glint_test("badN.txt", false);
// }
// #[test]
// fn test_fix_badN_txt() {
//     run_glint_fix_test("badN.txt");
// }
