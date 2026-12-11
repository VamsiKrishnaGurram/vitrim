use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Result, VitrimError};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

// In release builds (`cargo build --release`), pack FFmpeg directly inside vitrim.exe
#[cfg(not(debug_assertions))]
const EMBEDDED_FFMPEG: &[u8] = include_bytes!("../../bin/ffmpeg.exe");

#[cfg(not(debug_assertions))]
const EMBEDDED_FFPROBE: &[u8] = include_bytes!("../../bin/ffprobe.exe");

#[derive(Debug, Clone)]
pub struct MediaBinaries {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl MediaBinaries {
    pub fn locate() -> Result<Self> {
        #[cfg(debug_assertions)]
        {
            // Fast path during `cargo run`: use the bin/ folder directly
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let ffmpeg = manifest_dir.join("bin").join("ffmpeg.exe");
            let ffprobe = manifest_dir.join("bin").join("ffprobe.exe");

            if !ffmpeg.is_file() {
                return Err(VitrimError::BinaryNotFound("ffmpeg.exe".to_string()));
            }
            if !ffprobe.is_file() {
                return Err(VitrimError::BinaryNotFound("ffprobe.exe".to_string()));
            }

            Ok(Self { ffmpeg, ffprobe })
        }

        #[cfg(not(debug_assertions))]
        {
            // Release path: unpack embedded binaries once into the user's AppData folder
            let cache_dir = app_bin_dir();
            std::fs::create_dir_all(&cache_dir)?;

            let ffmpeg = ensure_extracted(&cache_dir, "ffmpeg.exe", EMBEDDED_FFMPEG)?;
            let ffprobe = ensure_extracted(&cache_dir, "ffprobe.exe", EMBEDDED_FFPROBE)?;

            Ok(Self { ffmpeg, ffprobe })
        }
    }
}

#[cfg(not(debug_assertions))]
fn app_bin_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("vitrim").join("bin")
}

#[cfg(not(debug_assertions))]
fn ensure_extracted(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let target = dir.join(name);

    // Skip writing if already extracted with the exact same byte size
    let already_valid = std::fs::metadata(&target)
        .map(|m| m.is_file() && m.len() == bytes.len() as u64)
        .unwrap_or(false);

    if !already_valid {
        std::fs::write(&target, bytes)?;
    }

    Ok(target)
}

/// Creates a Command that won't flash a console window on Windows.
pub fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}