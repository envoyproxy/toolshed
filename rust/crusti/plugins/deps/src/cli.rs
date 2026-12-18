//! The `crusti-deps` command (cargo keeps `deps` for itself), which writes the files the plugin
//! reads.
//!
//! `crusti-deps bazel --checkout <dir>` reads a checkout's bazel modules (`bazel`) and writes the
//! file the plugin reads, `deps/bazel.json` under the site's data, to stdout. The checkout is of
//! the repository the modules are of, at the commit to show, such as Envoy's main:
//!
//! ```sh
//! set -euo pipefail
//! crusti-deps bazel --checkout envoy > bazel.json.new
//! mv bazel.json.new <data>/deps/bazel.json
//! ```
//!
//! The command fails if the checkout has no `MODULE.bazel` file, or one of its files or its
//! list of dependencies cannot be read, so it never writes a file in place of a good one.

use super::bazel;
use std::path::Path;

const USAGE: &str = "usage: crusti-deps bazel --checkout <dir>";

/// Runs the command with its arguments, at `now` (`YYYY-MM-DDTHH:MM:SSZ`), and gives what it
/// writes to stdout, or why it failed.
pub fn run(args: &[String], now: &str) -> Result<String, String> {
    match args {
        [command, flag, checkout] if command == "bazel" && flag == "--checkout" => {
            let collected = bazel::collect(Path::new(checkout), now)?;
            serde_json::to_string_pretty(&collected).map(|json| json + "\n").map_err(|problem| problem.to_string())
        }
        _ => Err(USAGE.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anything_else_is_told_how_to_use_it() {
        for args in [&[][..], &["bazel".to_string()][..], &["bazel".to_string(), "--envoy".to_string(), ".".to_string()][..]] {
            assert_eq!(run(args, "2099-01-02T03:04:05Z"), Err(USAGE.to_string()));
        }
    }

    #[test]
    fn a_checkout_is_written_as_the_plugin_reads_it() {
        let checkout = std::env::temp_dir().join(format!("crusti-deps-cli-{}", std::process::id()));
        std::fs::create_dir_all(&checkout).unwrap();
        std::fs::write(checkout.join("MODULE.bazel"), "bazel_dep(name = \"fmt\", version = \"12.2.1\")\n").unwrap();
        let said = run(&["bazel".into(), "--checkout".into(), checkout.to_string_lossy().to_string()], "2099-01-02T03:04:05Z");
        std::fs::remove_dir_all(&checkout).unwrap();
        let read: crate::Bazel = serde_json::from_str(&said.unwrap()).unwrap();
        assert_eq!(read.modules[0].name, "fmt");
        assert_eq!(read.modules[0].pins[0].version.as_deref(), Some("12.2.1"));
    }
}
