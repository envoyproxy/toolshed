//! `oncall`: who is on-call from a rotation, what the site and calendars read of it, changing
//! who is in it, and what whoever is has to do. See `crusti::plugins::oncall::cli`.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    match crusti::plugins::oncall::cli::run(&args, &crusti::model::time_of(now as i64)) {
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
