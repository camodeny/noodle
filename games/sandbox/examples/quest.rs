//! Quest / Android entry point (built as a cdylib by `./forge quest sandbox`).
use forge::bevy::prelude::*;

#[bevy_main]
fn main() {
    sandbox::main();
}
