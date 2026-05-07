// Hide the console window on Windows release builds.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use compression_lab::ui::App;

fn main() -> eframe::Result<()> {
    App::run()
}
