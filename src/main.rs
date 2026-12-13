//! Strange attractors on the GPU: about a million particles integrated with RK4 in a wgpu
//! compute shader, drawn as glowing trails into an HDR buffer, with live egui controls.
// No console window next to the app on Windows; see `win_console`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod attractor;
mod camera;
mod cli;
mod error;
mod gpu;
mod headless;
mod identity;
#[cfg(target_os = "macos")]
mod macos;
mod palette;
mod scene;
#[cfg(windows)]
mod win_console;

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(windows)]
    win_console::attach_parent_console();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), error::AppError> {
    match cli::parse(std::env::args().skip(1)).map_err(error::AppError::Usage)? {
        cli::Command::Help => {
            println!("{}", cli::USAGE);
            Ok(())
        }
        cli::Command::Screenshot(opts) => headless::render_to_png(&opts),
        cli::Command::Window(opts) => app::run(opts),
    }
}
