//! `crusti-deps` builds the deps plugin's data files from a checkout. See `crusti_deps::cli`.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    match crusti_deps::cli::run(&args, &crusti_sdk::model::time_of(now as i64)) {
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

// The command does not run on the web. This empty `main` lets the site build for wasm.
#[cfg(target_arch = "wasm32")]
fn main() {}
