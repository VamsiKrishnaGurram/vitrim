use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::engine::binary::{hidden_command, MediaBinaries};
use crate::error::{Result, VitrimError};

/// Metadata for a subtitle stream already embedded inside the source video.
#[derive(Debug, Clone)]
pub struct EmbeddedSubtitle {
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
}

/// Clean, validated metadata about a video file.
#[derive(Debug, Clone)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub duration_secs: f64,
    pub video_codec: String,
    pub format_name: String,
    pub embedded_subtitles: Vec<EmbeddedSubtitle>,
}

// --- Internal structs matching ffprobe's JSON output ---

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    disposition: Option<FfprobeDisposition>,
    tags: Option<FfprobeTags>,
}

#[derive(Debug, Deserialize)]
struct FfprobeDisposition {
    attached_pic: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct FfprobeTags {
    language: Option<String>,
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    format_name: Option<String>,
    duration: Option<String>,
}

/// Runs `ffprobe` on `input` and returns validated `VideoInfo`.
pub fn probe_video(binaries: &MediaBinaries, input: &Path) -> Result<VideoInfo> {
    if !input.is_file() {
        return Err(VitrimError::FileNotFound(input.to_path_buf()));
    }

    let size_bytes = std::fs::metadata(input)?.len();

    let output = hidden_command(&binaries.ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(input)
        .output()
        .map_err(|e| VitrimError::ProbeFailed(format!("Failed to start ffprobe: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(VitrimError::InvalidMedia(if stderr.trim().is_empty() {
            "Unrecognized or corrupted media file".to_string()
        } else {
            stderr.trim().to_string()
        }));
    }

    let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout)
        .map_err(|e| VitrimError::ProbeFailed(format!("Invalid ffprobe JSON: {e}")))?;

    // Find a real video stream (skip embedded album art in .mp3/.flac files)
    let video_stream = parsed.streams.iter().find(|s| {
        let is_video = s.codec_type.as_deref() == Some("video");
        let is_cover_art = s
            .disposition
            .as_ref()
            .and_then(|d| d.attached_pic)
            == Some(1);
        is_video && !is_cover_art
    });

    let Some(video_stream) = video_stream else {
        return Err(VitrimError::InvalidMedia(
            "File does not contain a video stream.".to_string(),
        ));
    };

    // Collect existing embedded subtitle streams
    let embedded_subtitles: Vec<EmbeddedSubtitle> = parsed
        .streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("subtitle"))
        .map(|s| EmbeddedSubtitle {
            codec: s.codec_name.clone().unwrap_or_else(|| "unknown".to_string()),
            language: s.tags.as_ref().and_then(|t| t.language.clone()),
            title: s.tags.as_ref().and_then(|t| t.title.clone()),
        })
        .collect();

    let format = parsed.format.ok_or_else(|| {
        VitrimError::InvalidMedia("Missing container format metadata.".to_string())
    })?;

    let duration_secs = format
        .duration
        .as_deref()
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|&d| d > 0.0)
        .ok_or_else(|| {
            VitrimError::InvalidMedia("Could not determine video duration.".to_string())
        })?;

    Ok(VideoInfo {
        path: input.to_path_buf(),
        size_bytes,
        duration_secs,
        video_codec: video_stream
            .codec_name
            .clone()
            .unwrap_or_else(|| "unknown".to_string()),
        format_name: format
            .format_name
            .unwrap_or_else(|| "unknown".to_string()),
        embedded_subtitles,
    })
}