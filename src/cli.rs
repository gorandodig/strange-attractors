//! Command-line parsing. Small enough that a hand-rolled parser beats a dependency.

use std::path::PathBuf;

use crate::attractor::Attractor;
use crate::error::AppError;
use crate::gpu::MAX_TEXTURE_SIDE;
use crate::palette::Palette;
use crate::scene::{MAX_PARTICLES, MIN_PARTICLES, Settings, Spawn};

/// The `--help` text. Names and limits come from the code, so the list cannot go stale.
pub fn usage() -> String {
    let defaults = Settings::default();
    format!(
        "\
Strange attractors on the GPU: about a million particles integrated by a wgpu compute shader.

USAGE:
    strange-attractors [OPTIONS]                     open the window
    strange-attractors --screenshot <PNG> [OPTIONS]  render offscreen to a PNG and exit
    strange-attractors --capture <PNG> [OPTIONS]     open the window, save it after --frames, print
                                                     frame timings, exit

OPTIONS:
    --attractor <NAME>    {attractors} (default {attractor})
    --palette <NAME>      {palettes} (default {palette})
    --spawn <MODE>        drop (default): one ink drop that chaos spreads; cloud: fill the space
    --particles <N>       {MIN_PARTICLES} to {MAX_PARTICLES} (default {particles})
    --frames <N>          frames before --screenshot or --capture saves (default 600)
    --size <WxH>          --screenshot size in pixels (default 1600x1000)
    -h, --help            print this help

WINDOW CONTROLS:
    drag to orbit, scroll or pinch to zoom, Space pause, R reseed, D drop, C cloud, A auto-rotate,
    P next palette, 1-{count} choose the attractor, S save a PNG, H hide the panel",
        attractors = Attractor::names(),
        attractor = defaults.attractor.slug(),
        palettes = Palette::names(),
        palette = defaults.palette.name().to_lowercase(),
        particles = defaults.particle_count,
        count = Attractor::ALL.len(),
    )
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Window(WindowOptions),
    Screenshot(ScreenshotOptions),
    Help,
}

#[derive(Debug, PartialEq)]
pub struct WindowOptions {
    pub settings: Settings,
    /// Save the window to a PNG after this many frames, then close.
    pub capture: Option<Capture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub path: PathBuf,
    pub after_frames: u32,
}

#[derive(Debug, PartialEq)]
pub struct ScreenshotOptions {
    pub path: PathBuf,
    pub settings: Settings,
    pub size: [u32; 2],
    pub frames: u32,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, AppError> {
    let mut settings = Settings::default();
    let mut screenshot = None;
    let mut capture = None;
    let mut size = [1600, 1000];
    let mut frames = 600;

    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| AppError::Usage(format!("`{flag}` needs a value")))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--screenshot" => screenshot = Some(PathBuf::from(value()?)),
            "--capture" => capture = Some(PathBuf::from(value()?)),
            "--attractor" => {
                let name = value()?;
                settings.attractor = Attractor::from_name(&name).ok_or_else(|| {
                    AppError::Usage(format!(
                        "unknown attractor `{name}`; expected one of {}",
                        Attractor::names()
                    ))
                })?;
            }
            "--palette" => {
                let name = value()?;
                settings.palette = Palette::from_name(&name).ok_or_else(|| {
                    AppError::Usage(format!(
                        "unknown palette `{name}`; expected one of {}",
                        Palette::names()
                    ))
                })?;
            }
            "--spawn" => {
                let name = value()?;
                settings.spawn = Spawn::from_name(&name).ok_or_else(|| {
                    AppError::Usage(format!(
                        "unknown spawn mode `{name}`; expected drop or cloud"
                    ))
                })?;
            }
            "--particles" => {
                settings.particle_count =
                    parse_in_range(&value()?, "--particles", MIN_PARTICLES, MAX_PARTICLES)?;
            }
            "--frames" => frames = parse_in_range(&value()?, "--frames", 1, 100_000)?,
            "--size" => size = parse_size(&value()?)?,
            other => {
                return Err(AppError::Usage(format!(
                    "unknown argument `{other}`; see --help"
                )));
            }
        }
    }

    Ok(match (screenshot, capture) {
        (Some(_), Some(_)) => {
            return Err(AppError::Usage(
                "use either --screenshot or --capture, not both".to_owned(),
            ));
        }
        (Some(path), None) => Command::Screenshot(ScreenshotOptions {
            path,
            settings,
            size,
            frames,
        }),
        (None, capture) => Command::Window(WindowOptions {
            settings,
            capture: capture.map(|path| Capture {
                path,
                after_frames: frames,
            }),
        }),
    })
}

fn parse_in_range(text: &str, flag: &str, min: u32, max: u32) -> Result<u32, AppError> {
    match text.parse::<u32>() {
        Ok(n) if (min..=max).contains(&n) => Ok(n),
        _ => Err(AppError::Usage(format!(
            "`{flag}` must be a whole number from {min} to {max}, got `{text}`"
        ))),
    }
}

fn parse_size(text: &str) -> Result<[u32; 2], AppError> {
    let (w, h) = text.split_once(['x', 'X']).ok_or_else(|| {
        AppError::Usage(format!("`--size` must look like 1600x1000, got `{text}`"))
    })?;
    Ok([
        parse_in_range(w, "--size width", 16, MAX_TEXTURE_SIDE)?,
        parse_in_range(h, "--size height", 16, MAX_TEXTURE_SIDE)?,
    ])
}

#[cfg(test)]
#[expect(clippy::panic, reason = "tests report failures by panicking")]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Command, AppError> {
        parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn no_arguments_opens_the_window_with_defaults() {
        assert_eq!(
            run(&[]).ok(),
            Some(Command::Window(WindowOptions {
                settings: Settings::default(),
                capture: None
            }))
        );
    }

    #[test]
    fn capture_uses_the_frame_count() {
        let Ok(Command::Window(opts)) = run(&["--capture", "w.png", "--frames", "90"]) else {
            panic!("expected a window command");
        };
        assert_eq!(
            opts.capture,
            Some(Capture {
                path: PathBuf::from("w.png"),
                after_frames: 90
            })
        );
        assert!(run(&["--capture", "a.png", "--screenshot", "b.png"]).is_err());
    }

    #[test]
    fn screenshot_takes_every_option() {
        let Ok(Command::Screenshot(opts)) = run(&[
            "--screenshot",
            "out.png",
            "--attractor",
            "Lorenz",
            "--palette",
            "ice",
            "--particles",
            "4096",
            "--frames",
            "10",
            "--size",
            "320x200",
        ]) else {
            panic!("expected a screenshot command");
        };
        assert_eq!(opts.path, PathBuf::from("out.png"));
        assert_eq!(opts.settings.attractor, Attractor::Lorenz);
        assert_eq!(opts.settings.palette, Palette::Ice);
        assert_eq!(opts.settings.particle_count, 4096);
        assert_eq!((opts.frames, opts.size), (10, [320, 200]));
    }

    #[test]
    fn bad_values_are_rejected() {
        assert!(run(&["--attractor", "henon"]).is_err());
        assert!(run(&["--frames", "0"]).is_err());
        assert!(run(&["--size", "1600"]).is_err());
        assert!(run(&["--size", "99999x10"]).is_err());
        assert!(run(&["--particles", "-5"]).is_err());
        assert!(run(&["--screenshot"]).is_err());
        assert!(run(&["--frobnicate"]).is_err());
        assert!(run(&["--spawn", "everywhere"]).is_err());
    }
}
