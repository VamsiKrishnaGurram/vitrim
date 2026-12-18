use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::engine::binary::{hidden_command, MediaBinaries};
use crate::engine::guard::preflight_check;
use crate::engine::probe::{probe_video, VideoInfo};
use crate::engine::subtitle::{
    build_subtitle_chunk_path, normalize_subtitle_to_utf8, slice_subtitle_file, SubtitleTrack,
};
use crate::error::{Result, VitrimError};

/// Live progress snapshot sent to the UI during splitting.
#[derive(Debug, Clone)]
pub struct SplitProgress {
    pub current_part: usize,
    pub overall_fraction: f32, // 0.0 to 1.0
    pub processed_secs: f64,
    pub total_secs: f64,
}

/// How external subtitles should be handled during splitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleMode {
    EmbedInVideo,
    SidecarFiles,
}

/// Subtitle configuration passed to `split_video`.
#[derive(Debug, Clone)]
pub struct SplitOptions {
    pub subtitle_tracks: Vec<SubtitleTrack>,
    pub default_track_index: Option<usize>, // Index into `subtitle_tracks`
    pub subtitle_mode: SubtitleMode,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            subtitle_tracks: Vec::new(),
            default_track_index: None,
            subtitle_mode: SubtitleMode::EmbedInVideo,
        }
    }
}

/// Final summary returned when splitting succeeds.
#[derive(Debug, Clone)]
pub struct SplitResult {
    pub output_files: Vec<PathBuf>,
    pub subtitle_files: Vec<PathBuf>,
}

/// RAII guard that removes temporary UTF-8 subtitle staging files when splitting exits.
struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Splits `info.path` into chunks strictly under `max_chunk_bytes` in the same folder.
pub fn split_video<F>(
    binaries: &MediaBinaries,
    info: &VideoInfo,
    max_chunk_bytes: u64,
    options: &SplitOptions,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<SplitResult>
where
    F: Fn(SplitProgress),
{
    preflight_check(info, max_chunk_bytes)?;

    let safety_margin = (max_chunk_bytes / 40).min(50_000_000);
    let target_chunk_bytes = max_chunk_bytes.saturating_sub(safety_margin);

    // Collect enabled tracks along with whether each is marked as Default
    let active_tracks: Vec<(&SubtitleTrack, bool)> = options
        .subtitle_tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.enabled)
        .map(|(orig_idx, t)| (t, options.default_track_index == Some(orig_idx)))
        .collect();

    // Normalize external subtitle files to clean UTF-8 when embedding into video
    let mut _temp_guard: Option<TempDirGuard> = None;
    let mut prepared_embed_tracks: Vec<(PathBuf, &SubtitleTrack, bool)> = Vec::new();

    if options.subtitle_mode == SubtitleMode::EmbedInVideo && !active_tracks.is_empty() {
        let temp_dir = std::env::temp_dir().join(format!("vitrim_subs_{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir)?;
        _temp_guard = Some(TempDirGuard(temp_dir.clone()));

        for (i, (track, is_default)) in active_tracks.iter().enumerate() {
            let utf8_path = normalize_subtitle_to_utf8(&track.path, &temp_dir, i)?;
            prepared_embed_tracks.push((utf8_path, track, *is_default));
        }
    }

    let mut created_files = Vec::new();
    let mut created_subtitles = Vec::new();
    let mut current_pos_secs: f64 = 0.0;
    let mut part_number: usize = 1;

    while current_pos_secs < info.duration_secs - 0.5 {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(VitrimError::Cancelled);
        }

        let out_path = build_chunk_path(&info.path, part_number)?;
        let seek_arg = format!("{current_pos_secs:.3}");

        let mut cmd = hidden_command(&binaries.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-ss", &seek_arg])
            .arg("-i")
            .arg(&info.path);

        if options.subtitle_mode == SubtitleMode::EmbedInVideo && !prepared_embed_tracks.is_empty()
        {
            // Add each normalized subtitle file as a seeked input
            for (sub_path, _, _) in &prepared_embed_tracks {
                cmd.args(["-ss", &seek_arg]).arg("-i").arg(sub_path);
            }

            // Preserve original video/audio/subtitle streams (skip bitmap subs on MP4/MOV)
            let is_mp4_family = is_mp4_like(&out_path);
            let has_bitmap_subs = info.embedded_subtitles.iter().any(|s| {
                matches!(
                    s.codec.as_str(),
                    "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle"
                )
            });

            let existing_sub_count = if is_mp4_family && has_bitmap_subs {
                cmd.args(["-map", "0:v", "-map", "0:a?"]);
                0
            } else {
                cmd.args(["-map", "0"]);
                info.embedded_subtitles.len()
            };

            // Map every newly attached subtitle input
            for idx in 0..prepared_embed_tracks.len() {
                cmd.args(["-map", &format!("{}:0", idx + 1)]);
            }

            let sub_codec = subtitle_codec_for_video(&out_path);
            cmd.args([
                "-c:v",
                "copy",
                "-c:a",
                "copy",
                "-c:s",
                sub_codec,
                "-dn",
                "-avoid_negative_ts",
                "make_zero",
            ]);

            // If user picked an external track as Default, clear old default flags first
            let any_external_default = prepared_embed_tracks.iter().any(|(_, _, d)| *d);
            if any_external_default {
                cmd.args(["-disposition:s", "0"]);
            }

            // Apply language code, title, and default flag to each external subtitle stream
            for (idx, (_, track, is_default)) in prepared_embed_tracks.iter().enumerate() {
                let out_sub_idx = existing_sub_count + idx;
                cmd.args([
                    &format!("-metadata:s:s:{out_sub_idx}"),
                    &format!("language={}", track.lang_code),
                    &format!("-metadata:s:s:{out_sub_idx}"),
                    &format!("title={}", track.title),
                ]);
                if *is_default {
                    cmd.args([&format!("-disposition:s:{out_sub_idx}"), "default"]);
                }
            }
        } else {
            cmd.args([
                "-c",
                "copy",
                "-map",
                "0",
                "-dn",
                "-avoid_negative_ts",
                "make_zero",
            ]);
        }

        let mut child = cmd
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

        let chunk_info = probe_video(binaries, &out_path)?;
        if chunk_info.duration_secs < 0.1 {
            let _ = std::fs::remove_file(&out_path);
            return Err(VitrimError::SplitFailed(
                "Chunk produced zero usable duration; stopping to avoid an infinite loop.".into(),
            ));
        }

        let chunk_start = current_pos_secs;
        let chunk_end = current_pos_secs + chunk_info.duration_secs;

        // Write synced sidecar files when SidecarFiles alternative is selected
        if options.subtitle_mode == SubtitleMode::SidecarFiles && !active_tracks.is_empty() {
            for (track, _) in &active_tracks {
                let sub_out = build_subtitle_chunk_path(&info.path, &track.path, part_number)?;
                slice_subtitle_file(&track.path, &sub_out, chunk_start, chunk_end)?;
                created_subtitles.push(sub_out);
            }
        }

        created_files.push(out_path);
        current_pos_secs = chunk_end;
        part_number += 1;
    }

    on_progress(SplitProgress {
        current_part: created_files.len(),
        overall_fraction: 1.0,
        processed_secs: info.duration_secs,
        total_secs: info.duration_secs,
    });

    Ok(SplitResult {
        output_files: created_files,
        subtitle_files: created_subtitles,
    })
}

fn is_mp4_like(video_path: &Path) -> bool {
    video_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_lowercase().as_str(), "mp4" | "m4v" | "mov"))
        .unwrap_or(false)
}

fn subtitle_codec_for_video(video_path: &Path) -> &'static str {
    let ext = video_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4")
        .to_lowercase();

    match ext.as_str() {
        "mp4" | "m4v" | "mov" => "mov_text",
        "webm" => "webvtt",
        _ => "srt",
    }
}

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

    let mut suffix = 1usize;
    loop {
        let candidate = parent.join(format!("{stem}_part{part_number:02}_{suffix}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
        suffix += 1;
    }
}