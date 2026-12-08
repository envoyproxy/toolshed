#[cfg(target_arch = "wasm32")]
fn main() {
    crusti::app::start();
}

// The site is only built for the web: this is so that its tests build anywhere.
#[cfg(not(target_arch = "wasm32"))]
fn main() {}
