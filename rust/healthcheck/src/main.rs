use std::io::{self, Write};
use std::process::exit;
use toolshed_healthcheck::args::{self, Command};
use toolshed_healthcheck::config::{Config, Trust};
use toolshed_healthcheck::{EXIT_ERROR, EXIT_HEALTHY, EXIT_UNHEALTHY, eval};

/// Write to stdout. Nobody listening is not a reason to change the answer,
/// which is the exit code.
fn say(text: &str) {
    let _ = io::stdout().write_all(text.as_bytes());
}

fn fail(message: &str) -> ! {
    let _ = writeln!(io::stderr(), "healthcheck: {message}");
    exit(EXIT_ERROR);
}

fn main() {
    // Nothing is taken from the environment, and nothing it links is to be
    // either: the resolver, for one, can be redirected through it.
    // All at once, whatever is in it: an entry that is not a name and a
    // value is not one that can be removed by name.
    // SAFETY: nothing else is running yet to read it.
    unsafe { libc::clearenv() };
    let argv: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().ok())
        .collect();
    let args = argv
        .ok_or_else(|| "arguments must be text".to_string())
        .and_then(args::parse)
        .unwrap_or_else(|e| {
            let _ = write!(io::stderr(), "healthcheck: {e}\n\n{}", args::USAGE);
            exit(EXIT_ERROR);
        });
    let name = match &args.command {
        Command::Help => return say(args::USAGE),
        Command::Version => {
            let tls = if cfg!(feature = "tls") { " +tls" } else { "" };
            return say(&format!("healthcheck {}{tls}\n", env!("CARGO_PKG_VERSION")));
        }
        Command::List => None,
        Command::Check(name) => Some(name),
    };
    let config = Config::load(&args.config, Trust::Enforce).unwrap_or_else(|e| fail(&e));
    let Some(name) = name else {
        // Quietly, this is a way to ask only whether the config will load.
        if !args.quiet {
            for name in config.checks.keys() {
                say(&format!("{name}\n"));
            }
        }
        return;
    };
    let report = eval::check(&config, name).unwrap_or_else(|e| fail(&e));
    if !args.quiet {
        say(&report.render());
    }
    exit(if report.pass {
        EXIT_HEALTHY
    } else {
        EXIT_UNHEALTHY
    });
}
