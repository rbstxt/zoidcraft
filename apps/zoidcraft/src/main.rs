#![forbid(unsafe_code)]
// Windows opens a console window next to every program that is not marked as a window program.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    zoidcraft::run_desktop()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
