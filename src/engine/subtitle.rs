use std::path::{Path, PathBuf};

use crate::error::{Result, VitrimError};

/// Represents one external subtitle track attached by auto-discovery or file picker.
#[derive(Debug, Clone)]
pub struct SubtitleTrack {
    pub path: PathBuf,
    pub enabled: bool,
    pub lang_code: String, // ISO 639-2 code for FFmpeg metadata (e.g., "eng", "hin", "und")
    pub title: String,     // Display title inside player (e.g., "English", "Hindi")
}

impl SubtitleTrack {
    pub fn from_path(path: PathBuf) -> Self {
        let (lang_code, title) = infer_language_and_title(&path);
        Self {
            path,
            enabled: true,
            lang_code,
            title,
        }
    }

    pub fn file_name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subtitle")
    }
}

/// Scans the video's folder for matching `.srt`, `.vtt`, `.ass`, or `.ssa` files.
pub fn discover_subtitle_tracks(video_path: &Path) -> Vec<SubtitleTrack> {
    let Some(parent) = video_path.parent() else {
        return Vec::new();
    };
    let Some(video_stem) = video_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };

    let video_stem_lower = video_stem.to_lowercase();
    let prefix_with_dot = format!("{video_stem_lower}.");

    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };

    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            if !path.is_file() {
                return false;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                return false;
            };
            if !matches!(ext.to_lowercase().as_str(), "srt" | "vtt" | "ass" | "ssa") {
                return false;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                return false;
            };
            let stem_lower = stem.to_lowercase();

            (stem_lower == video_stem_lower || stem_lower.starts_with(&prefix_with_dot))
                && !stem_lower.contains("_part")
        })
        .collect();

    found.sort();
    found.into_iter().map(SubtitleTrack::from_path).collect()
}

/// Infers ISO 639-2 language code and human-readable track title from filenames like
/// `Movie.en.srt`, `Movie.hi.vtt`, or `Movie.Hindi.srt`.
fn infer_language_and_title(path: &Path) -> (String, String) {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Subtitle");

    if let Some((_, tag)) = stem.rsplit_once('.') {
        if let Some((code, label)) = map_language_tag(tag) {
            return (code.to_string(), label.to_string());
        }
    }

    ("und".to_string(), stem.to_string())
}

fn map_language_tag(tag: &str) -> Option<(&'static str, &'static str)> {
    match tag.trim().to_lowercase().as_str() {
        "en" | "eng" | "english" => Some(("eng", "English")),
        "hi" | "hin" | "hindi" => Some(("hin", "Hindi")),
        "ta" | "tam" | "tamil" => Some(("tam", "Tamil")),
        "te" | "tel" | "telugu" => Some(("tel", "Telugu")),
        "ml" | "mal" | "malayalam" => Some(("mal", "Malayalam")),
        "kn" | "kan" | "kannada" => Some(("kan", "Kannada")),
        "bn" | "ben" | "bengali" => Some(("ben", "Bengali")),
        "mr" | "mar" | "marathi" => Some(("mar", "Marathi")),
        "es" | "spa" | "spanish" => Some(("spa", "Spanish")),
        "fr" | "fre" | "fra" | "french" => Some(("fre", "French")),
        "de" | "ger" | "deu" | "german" => Some(("ger", "German")),
        "ja" | "jpn" | "japanese" => Some(("jpn", "Japanese")),
        "ko" | "kor" | "korean" => Some(("kor", "Korean")),
        "zh" | "chi" | "zho" | "chinese" => Some(("chi", "Chinese")),
        "ar" | "ara" | "arabic" => Some(("ara", "Arabic")),
        "pt" | "por" | "portuguese" => Some(("por", "Portuguese")),
        "ru" | "rus" | "russian" => Some(("rus", "Russian")),
        "it" | "ita" | "italian" => Some(("ita", "Italian")),
        _ => None,
    }
}

/// Reads any subtitle file (even legacy Windows-1252 or UTF-8 BOM) and writes a clean
/// UTF-8 copy into `temp_dir` so FFmpeg's `mov_text` encoder never fails on encoding errors.
pub fn normalize_subtitle_to_utf8(
    sub_path: &Path,
    temp_dir: &Path,
    index: usize,
) -> Result<PathBuf> {
    let raw_bytes = std::fs::read(sub_path)?;
    let text = match String::from_utf8(raw_bytes) {
        Ok(utf8) => utf8,
        Err(err) => err
            .into_bytes()
            .into_iter()
            .map(|b| b as char)
            .collect::<String>(),
    };

    let cleaned = text.trim_start_matches('\u{feff}');
    let ext = sub_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt");
    let clean_path = temp_dir.join(format!("sub_{index:02}.{ext}"));
    std::fs::write(&clean_path, cleaned)?;
    Ok(clean_path)
}

/// Builds a collision-safe sidecar output path preserving language tags:
/// `Movie.mp4` + `Movie.en.srt` -> `Movie_part01.en.srt`
pub fn build_subtitle_chunk_path(
    video_path: &Path,
    sub_path: &Path,
    part_number: usize,
) -> Result<PathBuf> {
    let parent = video_path.parent().ok_or_else(|| {
        VitrimError::InvalidMedia("Could not resolve parent folder for subtitle output.".into())
    })?;

    let video_stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let sub_stem = sub_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let sub_ext = sub_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt");

    let lang_suffix = if sub_stem.len() > video_stem.len()
        && sub_stem[..video_stem.len()].eq_ignore_ascii_case(video_stem)
        && sub_stem.as_bytes()[video_stem.len()] == b'.'
    {
        &sub_stem[video_stem.len()..]
    } else {
        ""
    };

    let base = parent.join(format!("{video_stem}_part{part_number:02}{lang_suffix}.{sub_ext}"));
    if !base.exists() {
        return Ok(base);
    }

    let mut suffix = 1usize;
    loop {
        let candidate = parent.join(format!(
            "{video_stem}_part{part_number:02}_{suffix}{lang_suffix}.{sub_ext}"
        ));
        if !candidate.exists() {
            return Ok(candidate);
        }
        suffix += 1;
    }
}

/// Slices an `.srt`, `.vtt`, or `.ass`/`.ssa` file to `[start_secs, end_secs]`,
/// shifting timestamps so the chunk starts cleanly at 00:00:00.
pub fn slice_subtitle_file(
    sub_path: &Path,
    out_path: &Path,
    start_secs: f64,
    end_secs: f64,
) -> Result<()> {
    let raw_bytes = std::fs::read(sub_path)?;
    let raw_text = match String::from_utf8(raw_bytes) {
        Ok(utf8) => utf8,
        Err(err) => err.into_bytes().into_iter().map(|b| b as char).collect(),
    };
    let cleaned = raw_text.trim_start_matches('\u{feff}').replace("\r\n", "\n");

    let ext = sub_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt")
        .to_lowercase();

    let sliced = match ext.as_str() {
        "vtt" => slice_vtt_content(&cleaned, start_secs, end_secs),
        "ass" | "ssa" => slice_ass_content(&cleaned, start_secs, end_secs),
        _ => slice_srt_content(&cleaned, start_secs, end_secs),
    };

    std::fs::write(out_path, sliced)?;
    Ok(())
}

fn slice_srt_content(content: &str, start_secs: f64, end_secs: f64) -> String {
    let chunk_duration = (end_secs - start_secs).max(0.0);
    let mut output = String::new();
    let mut new_index = 1usize;

    for block in content.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.len() < 3 {
            continue;
        }
        let Some((cue_start, cue_end, _)) = parse_cue_timing(lines[1]) else {
            continue;
        };
        if cue_end > start_secs + 0.05 && cue_start < end_secs - 0.05 {
            let shifted_start = (cue_start - start_secs).max(0.0);
            let shifted_end = (cue_end - start_secs).min(chunk_duration);
            let text = lines[2..].join("\n");

            output.push_str(&format!(
                "{new_index}\n{} --> {}\n{text}\n\n",
                format_timestamp(shifted_start, ','),
                format_timestamp(shifted_end, ','),
            ));
            new_index += 1;
        }
    }

    output
}

fn slice_vtt_content(content: &str, start_secs: f64, end_secs: f64) -> String {
    let chunk_duration = (end_secs - start_secs).max(0.0);
    let mut output = String::from("WEBVTT\n\n");

    for block in content.split("\n\n") {
        let trimmed = block.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("WEBVTT")
            || trimmed.starts_with("NOTE")
            || trimmed.starts_with("STYLE")
            || trimmed.starts_with("REGION")
        {
            continue;
        }

        let lines: Vec<&str> = trimmed.lines().collect();
        let timing_idx = if lines.first().map(|l| l.contains("-->")).unwrap_or(false) {
            0
        } else if lines.get(1).map(|l| l.contains("-->")).unwrap_or(false) {
            1
        } else {
            continue;
        };

        if lines.len() <= timing_idx + 1 {
            continue;
        }

        let Some((cue_start, cue_end, settings)) = parse_cue_timing(lines[timing_idx]) else {
            continue;
        };

        if cue_end > start_secs + 0.05 && cue_start < end_secs - 0.05 {
            let shifted_start = (cue_start - start_secs).max(0.0);
            let shifted_end = (cue_end - start_secs).min(chunk_duration);
            let text = lines[timing_idx + 1..].join("\n");

            if timing_idx == 1 {
                output.push_str(lines[0]);
                output.push('\n');
            }

            if settings.is_empty() {
                output.push_str(&format!(
                    "{} --> {}\n{text}\n\n",
                    format_timestamp(shifted_start, '.'),
                    format_timestamp(shifted_end, '.'),
                ));
            } else {
                output.push_str(&format!(
                    "{} --> {} {settings}\n{text}\n\n",
                    format_timestamp(shifted_start, '.'),
                    format_timestamp(shifted_end, '.'),
                ));
            }
        }
    }

    output
}

fn slice_ass_content(content: &str, start_secs: f64, end_secs: f64) -> String {
    let chunk_duration = (end_secs - start_secs).max(0.0);
    let mut output = String::new();

    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            // ASS format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
            let fields: Vec<&str> = rest.splitn(10, ',').collect();
            if fields.len() == 10 {
                if let (Some(s), Some(e)) = (
                    parse_ass_timestamp(fields[1].trim()),
                    parse_ass_timestamp(fields[2].trim()),
                ) {
                    if e > start_secs + 0.05 && s < end_secs - 0.05 {
                        let shifted_s = format_ass_timestamp((s - start_secs).max(0.0));
                        let shifted_e = format_ass_timestamp((e - start_secs).min(chunk_duration));
                        output.push_str(&format!(
                            "Dialogue:{},{shifted_s},{shifted_e},{},{},{},{},{},{},{}\n",
                            fields[0], fields[3], fields[4], fields[5], fields[6], fields[7], fields[8], fields[9]
                        ));
                    }
                }
            }
        } else {
            output.push_str(line);
            output.push('\n');
        }
    }

    output
}

fn parse_cue_timing(line: &str) -> Option<(f64, f64, &str)> {
    let (start_part, rest) = line.split_once("-->")?;
    let rest_trimmed = rest.trim();
    let (end_part, settings) = match rest_trimmed.split_once(char::is_whitespace) {
        Some((end_ts, cue_settings)) => (end_ts, cue_settings.trim()),
        None => (rest_trimmed, ""),
    };
    Some((
        parse_timestamp(start_part.trim())?,
        parse_timestamp(end_part.trim())?,
        settings,
    ))
}

fn parse_timestamp(ts: &str) -> Option<f64> {
    let parts: Vec<&str> = ts.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let (s, ms) = split_sec_ms(parts[2])?;
            Some(h * 3600.0 + m * 60.0 + s + ms / 1000.0)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let (s, ms) = split_sec_ms(parts[1])?;
            Some(m * 60.0 + s + ms / 1000.0)
        }
        _ => None,
    }
}

fn parse_ass_timestamp(ts: &str) -> Option<f64> {
    // H:MM:SS.cc (centiseconds)
    let mut parts = ts.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let (s_str, cs_str) = parts.next()?.split_once('.')?;
    let s: f64 = s_str.parse().ok()?;
    let cs: f64 = cs_str.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s + cs / 100.0)
}

fn split_sec_ms(sec_ms: &str) -> Option<(f64, f64)> {
    let (s_str, ms_str) = sec_ms.split_once(',').or_else(|| sec_ms.split_once('.'))?;
    let s: f64 = s_str.parse().ok()?;
    let ms: f64 = ms_str.parse().ok()?;
    Some((s, ms))
}

fn format_timestamp(secs: f64, ms_sep: char) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let h = total_ms / 3_600_000;
    let m = (total_ms % 3_600_000) / 60_000;
    let s = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{h:02}:{m:02}:{s:02}{ms_sep}{ms:03}")
}

fn format_ass_timestamp(secs: f64) -> String {
    let total_cs = (secs.max(0.0) * 100.0).round() as u64;
    let h = total_cs / 360_000;
    let m = (total_cs % 360_000) / 6_000;
    let s = (total_cs % 6_000) / 100;
    let cs = total_cs % 100;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}