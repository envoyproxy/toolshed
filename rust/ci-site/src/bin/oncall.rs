//! `oncall`: who is on-call from a rotation, what the site and calendars read of it, and
//! changing who is in it. See `ci_site::cli`.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let today = ci_site::model::day_numbered((now / 86_400) as i64);
    match ci_site::cli::run(&args, &today) {
        Ok(said) => {
            print!("{said}");
            std::process::ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            std::process::ExitCode::FAILURE
        }
    }
}

// It is not for the web: this is so that the site builds there.
#[cfg(target_arch = "wasm32")]
fn main() {}
