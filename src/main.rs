// The GUI binary has no console window in release builds; the CLI binary in
// src/bin keeps its own console.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

fn main() {
    ferrispass::app::run();
}
