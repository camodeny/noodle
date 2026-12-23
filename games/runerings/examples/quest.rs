//! Quest / Android entry point (built as a cdylib by `./forge quest runerings`).
use forge::bevy::prelude::*;

#[bevy_main]
fn main() {
    runerings::main();
}
