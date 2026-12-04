//! `CopyCat` — headless shim for OS file associations.
//!
//! On Windows this is built with the GUI subsystem so double-clicking a
//! `.cpcat` file never flashes a console window. It behaves exactly like
//! `cpcat --gui-handler <files...>`.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    copycat_core::run_gui_handler()
}
