use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::engine::binary::{hidden_command, MediaBinaries};
use crate::engine::guard::preflight_check;
use crate::engine::probe::{probe_video, VideoInfo};
use crate::error::{Result, VitrimError};

/// Live progress snapshot sent to the UI during splitting.
#[derive(Debug, Clone)]
pub struct SplitProgress {
    pub current_part: usize,
    pub overall_fraction: f32, // 0.0 to 1.0
    pub processed_secs: f64,
    pub total_secs: f64,
}

/// Final summary returned when splitting succeeds.
#[derive(Debug, Clone)]
pub struct SplitResult {
    pub output_files: Vec<PathBuf>,
}

/// Splits `info.path` into chunks strictly under `max_chunk_bytes` in the same folder.
pub fn split_video<F>(
    binaries: &MediaBinaries,
    info: &VideoInfo,
    max_chunk_bytes: u64,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<SplitResult>
where
    F: Fn(SplitProgress),
{
    // 1. Run safety checks (already under limit + free disk space)
    preflight_check(info, max_chunk_bytes)?;

    // 2. Leave a safety buffer (2.5%, capped at 50 MB) for container headers & keyframes
    let safety_margin = (max_chunk_bytes / 40).min(50_000_000);
    let target_chunk_bytes = max_chunk_bytes.saturating_sub(safety_margin);

    let mut created_files = Vec::new();
    let mut current_pos_secs: f64 = 0.0;
    let mut part_number: usize = 1;

    // 0.5s tail tolerance prevents generating a tiny 0-byte leftover chunk at the end
    while current_pos_secs < info.duration_secs - 0.5 {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(VitrimError::Cancelled);
        }

        let out_path = build_chunk_path(&info.path, part_number)?;

        let mut child = hidden_command(&binaries.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-ss", &format!("{current_pos_secs:.3}")])
            .arg("-i")
            .arg(&info.path)
            .args([
                "-c",
                "copy",
                "-map",
                "0",
                "-dn",
                "-avoid_negative_ts",
                "make_zero",
            ])
            .args(["-fs", &target_chunk_bytes.to_string()])
            .args(["-progress", "pipe:1", "-y"])
            .arg(&out_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| VitrimError::SplitFailed(format!("Failed to start ffmpeg: {e}")))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| VitrimError::SplitFailed("Failed to capture ffmpeg stdout.".into()))?;

        let reader = BufReader::new(stdout);

        for line in reader.lines() {
            // Check cancellation on every progress tick
            if cancel_flag.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&out_path);
                return Err(VitrimError::Cancelled);
            }

            if let Ok(line) = line {
                if let Some(us_str) = line.strip_prefix("out_time_us=") {
                    if let Ok(us) = us_str.trim().parse::<f64>() {
                        let chunk_elapsed = (us / 1_000_000.0).max(0.0);
                        let processed_secs =
                            (current_pos_secs + chunk_elapsed).min(info.duration_secs);
                        let overall_fraction =
                            (processed_secs / info.duration_secs).clamp(0.0, 1.0) as f32;

                        on_progress(SplitProgress {
                            current_part: part_number,
                            overall_fraction,
                            processed_secs,
                            total_secs: info.duration_secs,
                        });
                    }
                }
            }
        }

        let mut stderr_text = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut stderr_text);
        }

        let status = child.wait()?;
        if !status.success() {
            let _ = std::fs::remove_file(&out_path);
            let msg = if stderr_text.trim().is_empty() {
                format!("ffmpeg exited with status {status}")
            } else {
                stderr_text.trim().to_string()
            };
            return Err(VitrimError::SplitFailed(msg));
        }

        // Probe the finished chunk to advance our start timestamp accurately
        let chunk_info = probe_video(binaries, &out_path)?;
        if chunk_info.duration_secs < 0.1 {
            let _ = std::fs::remove_file(&out_path);
            return Err(VitrimError::SplitFailed(
                "Chunk produced zero usable duration; stopping to avoid an infinite loop.".into(),
            ));
        }

        created_files.push(out_path);
        current_pos_secs += chunk_info.duration_secs;
        part_number += 1;
    }

    // Send final 100% update
    on_progress(SplitProgress {
        current_part: created_files.len(),
        overall_fraction: 1.0,
        processed_secs: info.duration_secs,
        total_secs: info.duration_secs,
    });

    Ok(SplitResult {
        output_files: created_files,
    })
}

/// Builds a collision-safe output path in the same folder:
/// `video.mp4` -> `video_part01.mp4` (or `video_part01_1.mp4` if that already exists).
fn build_chunk_path(input: &Path, part_number: usize) -> Result<PathBuf> {
    let parent = input.parent().ok_or_else(|| {
        VitrimError::InvalidMedia("Could not resolve parent folder for output.".into())
    })?;

    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("mp4");

    let base_candidate = parent.join(format!("{stem}_part{part_number:02}.{ext}"));
    if !base_candidate.exists() {
        return Ok(base_candidate);
    }

    // Avoid overwriting existing files from a previous run
    let mut suffix = 1usize;
    loop {
        let candidate = parent.join(format!("{stem}_part{part_number:02}_{suffix}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
        suffix += 1;
    }
}