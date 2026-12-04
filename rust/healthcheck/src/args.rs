use std::path::PathBuf;

pub const USAGE: &str = "\
Usage:
  healthcheck [OPTIONS] <CHECK>    run CHECK
  healthcheck [OPTIONS] list       list configured checks (with -q: only
                                   check that the config loads)

Options:
  -c, --config <PATH>    config file [default: /etc/healthcheck.yaml]
  -q, --quiet            no report, exit code only
  -h, --help
  -V, --version

Exit codes: 0 healthy, 1 unhealthy, 3 usage or config error.
";

#[derive(Debug, PartialEq)]
pub enum Command {
    Check(String),
    List,
    Help,
    Version,
}

#[derive(Debug, PartialEq)]
pub struct Args {
    pub command: Command,
    pub config: PathBuf,
    pub quiet: bool,
}

pub fn parse<I: IntoIterator<Item = String>>(argv: I) -> Result<Args, String> {
    let mut config = PathBuf::from(crate::DEFAULT_CONFIG);
    let mut quiet = false;
    let mut command = None;
    let mut positional = Vec::new();
    let mut argv = argv.into_iter();
    while let Some(arg) = argv.next() {
        match arg.as_str() {
            "-h" | "--help" => command = command.or(Some(Command::Help)),
            "-V" | "--version" => command = command.or(Some(Command::Version)),
            "-q" | "--quiet" => quiet = true,
            "-c" | "--config" => {
                config = PathBuf::from(argv.next().ok_or("--config requires a value")?);
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            _ => positional.push(arg),
        }
    }
    let command = match (command, positional.as_slice()) {
        (Some(command), _) => command,
        (None, [name]) if name == "list" => Command::List,
        (None, [name]) => Command::Check(name.clone()),
        (None, _) => return Err("expected <CHECK> or list".to_string()),
    };
    Ok(Args {
        command,
        config,
        quiet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn runs_a_check_by_default() {
        let parsed = args(&["ready"]).unwrap();
        assert_eq!(parsed.command, Command::Check("ready".into()));
        assert_eq!(parsed.config, PathBuf::from("/etc/healthcheck.yaml"));
        assert!(!parsed.quiet);
    }

    #[test]
    fn takes_options_in_any_position() {
        let parsed = args(&["-q", "ready", "-c", "/x.yaml"]).unwrap();
        assert_eq!(parsed.command, Command::Check("ready".into()));
        assert_eq!(parsed.config, PathBuf::from("/x.yaml"));
        assert!(parsed.quiet);
    }

    #[test]
    fn list_help_version() {
        assert_eq!(args(&["list"]).unwrap().command, Command::List);
        assert_eq!(args(&["--help"]).unwrap().command, Command::Help);
        assert_eq!(args(&["-V"]).unwrap().command, Command::Version);
        assert_eq!(args(&["ready", "-h"]).unwrap().command, Command::Help);
    }

    #[test]
    fn rejects_bad_usage() {
        assert!(args(&[]).is_err());
        assert!(args(&["a", "b"]).is_err());
        assert!(args(&["--nope", "ready"]).is_err());
        assert!(args(&["ready", "--config"]).is_err());
    }
}
