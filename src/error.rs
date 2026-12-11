use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VitrimError {
    #[error("Required binary '{0}' not found. Please reinstall Vitrim.")]
    BinaryNotFound(String),

    #[error("File does not exist: {0}")]
    FileNotFound(PathBuf),

    #[error("Not a valid video file or unsupported format: {0}")]
    InvalidMedia(String),

    #[error("Video is already under the {limit_mb} MB limit ({size_mb:.1} MB). No split needed.")]
    AlreadyUnderLimit { size_mb: f64, limit_mb: u64 },

    #[error("Not enough free disk space in output folder. Need ~{needed_mb} MB, available: {available_mb} MB.")]
    InsufficientDiskSpace { needed_mb: u64, available_mb: u64 },

    #[error("FFprobe failed: {0}")]
    ProbeFailed(String),

    #[error("FFmpeg split failed: {0}")]
    SplitFailed(String),

    #[error("Operation cancelled by user.")]
    Cancelled,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, VitrimError>;