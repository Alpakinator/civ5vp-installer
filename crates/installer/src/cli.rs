//! Command-line arguments.
//!
//! Hand-rolled rather than pulled from a crate: there are three options, not worth a
//! dependency.

use std::path::PathBuf;

pub const USAGE: &str = "\
Vox Populi Launcher - install, update and play Vox Populi and Civ 5 mods

USAGE:
    civ5vp-installer                          Open the window
    civ5vp-installer --screenshot <dir>       Render every screen to PNG and exit

OPTIONS:
    --screenshot <dir>   Directory to write the PNGs into (created if missing)
    --size <WxH>         Window size in points, e.g. 900x990. Repeat for several sizes.
                         Default: 900x990
    --scale <factor>     DPI scale, e.g. 1.5. Repeat for several scales. Default: 1
    --game-art <dir>     Draw the screens over the game art in this Civilization V folder
    -h, --help           Show this message
";

/// The default window size, in points.
pub const DEFAULT_SIZE: [f32; 2] = [900.0, 990.0];

/// The smallest window the player can drag it to, in points. The width is the one the layout
/// is drawn for; the height is free, as the page scrolls. It was [`DEFAULT_SIZE`] until 1.2.0,
/// which a Windows player could not shrink at all (2026-12-08): 990 points is taller than a
/// 1080p screen at 125% (864) or 150% (720), and than any 768-pixel laptop. 560 fits each of
/// them under the taskbar and the title bar, and still holds the folder picker whole.
pub const MIN_SIZE: [f32; 2] = [900.0, 560.0];

// The smallest window fits below Windows' taskbar (48 points) and a title bar (32) on a
// 768-pixel screen at 100% and a 1080-pixel one at 150%, and across a 1366-pixel one at 125%.
const _: () = {
    assert!(MIN_SIZE[1] <= 768.0 - 48.0 - 32.0);
    assert!(MIN_SIZE[1] <= 1080.0 / 1.5 - 48.0 - 32.0);
    assert!(MIN_SIZE[0] <= 1366.0 / 1.25);
};

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenshotOptions {
    pub directory: PathBuf,
    /// Sizes in points. Every screen is rendered at every size and every scale.
    pub sizes: Vec<[f32; 2]>,
    pub scales: Vec<f32>,
    /// A Civilization V folder to read the skin's game art from. Without it the screens are
    /// drawn as on a machine with no game: a plain navy page and no fans.
    pub game_art: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    RunApp,
    Screenshot(ScreenshotOptions),
    Help,
}

/// Parse arguments, excluding the program name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut directory: Option<PathBuf> = None;
    let mut sizes: Vec<[f32; 2]> = Vec::new();
    let mut scales: Vec<f32> = Vec::new();
    let mut game_art: Option<PathBuf> = None;

    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--screenshot" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--screenshot needs a directory".to_owned())?;
                directory = Some(PathBuf::from(value));
            }
            "--size" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--size needs a value like 900x990".to_owned())?;
                sizes.push(parse_size(&value)?);
            }
            "--scale" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--scale needs a value like 1.5".to_owned())?;
                scales.push(parse_scale(&value)?);
            }
            "--game-art" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--game-art needs a Civilization V folder".to_owned())?;
                game_art = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    match directory {
        Some(directory) => Ok(Command::Screenshot(ScreenshotOptions {
            directory,
            sizes: if sizes.is_empty() {
                vec![DEFAULT_SIZE]
            } else {
                sizes
            },
            scales: if scales.is_empty() { vec![1.0] } else { scales },
            game_art,
        })),
        None if !sizes.is_empty() || !scales.is_empty() || game_art.is_some() => {
            Err("--size, --scale and --game-art only apply to --screenshot".to_owned())
        }
        None => Ok(Command::RunApp),
    }
}

fn parse_size(value: &str) -> Result<[f32; 2], String> {
    let (width, height) = value
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("expected a size like 900x990, got {value}"))?;
    let width: f32 = width
        .trim()
        .parse()
        .map_err(|_| format!("bad width in {value}"))?;
    let height: f32 = height
        .trim()
        .parse()
        .map_err(|_| format!("bad height in {value}"))?;
    if width <= 0.0 || height <= 0.0 {
        return Err(format!("size must be positive, got {value}"));
    }
    Ok([width, height])
}

fn parse_scale(value: &str) -> Result<f32, String> {
    let scale: f32 = value
        .trim()
        .parse()
        .map_err(|_| format!("expected a number like 1.5, got {value}"))?;
    if scale <= 0.0 {
        return Err(format!("scale must be positive, got {value}"));
    }
    Ok(scale)
}
