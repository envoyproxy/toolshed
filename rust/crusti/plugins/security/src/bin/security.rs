//! `security` builds the security plugin's data files from the forge's API output. See
//! `crusti_security::cli`.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    match crusti_security::cli::run(&args, std::io::stdin().lock(), &crusti_sdk::model::time_of(now as i64)) {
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
