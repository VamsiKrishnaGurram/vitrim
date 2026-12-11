use crate::engine::probe::VideoInfo;
use crate::error::{Result, VitrimError};

/// Strict 2 GB (decimal) limit: 2,000,000,000 bytes (~1,907 MiB).
pub const DEFAULT_MAX_CHUNK_BYTES: u64 = 2_000_000_000;

/// Extra disk headroom (100 MB) for container headers and filesystem overhead.
const DISK_BUFFER_BYTES: u64 = 100_000_000;

const BYTES_PER_MB: u64 = 1_000_000;

/// Runs safety checks before splitting starts:
/// 1. Ensures the file is actually larger than the limit.
/// 2. Ensures the output folder has enough free disk space.
pub fn preflight_check(info: &VideoInfo, max_chunk_bytes: u64) -> Result<()> {
    // 1. Skip splitting if the file already fits under the cap
    if info.size_bytes <= max_chunk_bytes {
        return Err(VitrimError::AlreadyUnderLimit {
            size_mb: info.size_bytes as f64 / BYTES_PER_MB as f64,
            limit_mb: max_chunk_bytes / BYTES_PER_MB,
        });
    }

    // 2. Check free space in the same folder as the input video
    let output_dir = info.path.parent().ok_or_else(|| {
        VitrimError::InvalidMedia("Could not resolve parent folder for output.".to_string())
    })?;

    let available_bytes = fs4::available_space(output_dir)?;
    let needed_bytes = info.size_bytes.saturating_add(DISK_BUFFER_BYTES);

    if available_bytes < needed_bytes {
        return Err(VitrimError::InsufficientDiskSpace {
            needed_mb: needed_bytes / BYTES_PER_MB,
            available_mb: available_bytes / BYTES_PER_MB,
        });
    }

    Ok(())
}