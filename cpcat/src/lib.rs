//! CopyCat core library. The `cpcat` CLI and the `CopyCat` GUI shim are thin
//! wrappers around [`run`] and [`run_gui_handler`].

pub mod app;
pub mod cli;
pub mod clipboard;
pub mod config;
pub mod config_cmd;
pub mod engine;
pub mod format;
pub mod install;
pub mod notify;
pub mod tree;
pub mod util;
pub mod walk;

pub use app::{run, run_gui_handler};
