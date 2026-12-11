#[cfg(target_arch = "wasm32")]
fn main() {
    use crusti::plugins::{engflow, junit, oncall};
    crusti::app::start(vec![junit::app::plugin(), engflow::app::plugin(), oncall::app::plugin()]);
}

// The site is only built for the web: this is so that its tests build anywhere.
#[cfg(not(target_arch = "wasm32"))]
fn main() {}
