use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use eframe::egui;

use crate::engine::binary::MediaBinaries;
use crate::engine::probe::{probe_video, VideoInfo};
use crate::engine::splitter::{
    split_video, SplitOptions, SplitProgress, SplitResult, SubtitleMode,
};
use crate::engine::subtitle::{discover_subtitle_tracks, SubtitleTrack};
use crate::error::Result;

pub enum WorkerEvent {
    ProbeFinished(Result<VideoInfo>),
    SplitProgress(SplitProgress),
    SplitFinished(Result<SplitResult>),
}

pub enum AppState {
    Idle,
    Probing {
        path: PathBuf,
    },
    Ready {
        info: VideoInfo,
    },
    Splitting {
        info: VideoInfo,
        progress: SplitProgress,
    },
    Done {
        info: VideoInfo,
        result: SplitResult,
    },
    Error {
        message: String,
        last_info: Option<VideoInfo>,
    },
}

pub struct VitrimApp {
    pub binaries: Result<MediaBinaries>,
    pub state: AppState,
    pub max_chunk_mb: u64,
    pub subtitle_tracks: Vec<SubtitleTrack>,
    pub default_subtitle_idx: Option<usize>,
    pub subtitle_mode: SubtitleMode,
    rx: Option<mpsc::Receiver<WorkerEvent>>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl VitrimApp {
    pub fn new() -> Self {
        Self {
            binaries: MediaBinaries::locate(),
            state: AppState::Idle,
            max_chunk_mb: 2000,
            subtitle_tracks: Vec::new(),
            default_subtitle_idx: None,
            subtitle_mode: SubtitleMode::EmbedInVideo,
            rx: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.state, AppState::Probing { .. } | AppState::Splitting { .. })
    }

    pub fn add_subtitle_files(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            if !self.subtitle_tracks.iter().any(|t| t.path == p) {
                self.subtitle_tracks.push(SubtitleTrack::from_path(p));
            }
        }
        // Automatically mark the first track as Default if none is set yet
        if self.default_subtitle_idx.is_none() && !self.subtitle_tracks.is_empty() {
            self.default_subtitle_idx = Some(0);
        }
    }

    pub fn remove_subtitle_at(&mut self, idx: usize) {
        if idx < self.subtitle_tracks.len() {
            self.subtitle_tracks.remove(idx);
            self.default_subtitle_idx = match self.default_subtitle_idx {
                Some(def) if def == idx => self.subtitle_tracks.iter().position(|t| t.enabled),
                Some(def) if def > idx => Some(def - 1),
                other => other,
            };
        }
    }

    pub fn clear_subtitles(&mut self) {
        self.subtitle_tracks.clear();
        self.default_subtitle_idx = None;
    }

    pub fn start_probe(&mut self, path: PathBuf, ctx: egui::Context) {
        let Ok(binaries) = &self.binaries else {
            return;
        };
        let binaries = binaries.clone();

        self.clear_subtitles();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.state = AppState::Probing { path: path.clone() };

        std::thread::spawn(move || {
            let result = probe_video(&binaries, &path);
            let _ = tx.send(WorkerEvent::ProbeFinished(result));
            ctx.request_repaint();
        });
    }

    pub fn start_split(&mut self, info: VideoInfo, ctx: egui::Context) {
        let Ok(binaries) = &self.binaries else {
            return;
        };
        let binaries = binaries.clone();

        self.cancel_flag.store(false, Ordering::Relaxed);
        let cancel_flag = Arc::clone(&self.cancel_flag);
        let max_chunk_bytes = self.max_chunk_mb * 1_000_000;

        let options = SplitOptions {
            subtitle_tracks: self.subtitle_tracks.clone(),
            default_track_index: self.default_subtitle_idx,
            subtitle_mode: self.subtitle_mode,
        };

        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);

        let initial_progress = SplitProgress {
            current_part: 1,
            overall_fraction: 0.0,
            processed_secs: 0.0,
            total_secs: info.duration_secs,
        };

        self.state = AppState::Splitting {
            info: info.clone(),
            progress: initial_progress,
        };

        std::thread::spawn(move || {
            let tx_progress = tx.clone();
            let ctx_progress = ctx.clone();

            let result = split_video(
                &binaries,
                &info,
                max_chunk_bytes,
                &options,
                &cancel_flag,
                move |p| {
                    let _ = tx_progress.send(WorkerEvent::SplitProgress(p));
                    ctx_progress.request_repaint();
                },
            );

            let _ = tx.send(WorkerEvent::SplitFinished(result));
            ctx.request_repaint();
        });
    }

    pub fn cancel_split(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn poll_worker(&mut self) {
        let mut clear_rx = false;

        if let Some(rx) = &self.rx {
            while let Ok(event) = rx.try_recv() {
                match event {
                    WorkerEvent::ProbeFinished(Ok(info)) => {
                        let discovered = discover_subtitle_tracks(&info.path);
                        self.default_subtitle_idx = if !discovered.is_empty() {
                            Some(0)
                        } else {
                            None
                        };
                        self.subtitle_tracks = discovered;
                        self.state = AppState::Ready { info };
                        clear_rx = true;
                    }
                    WorkerEvent::ProbeFinished(Err(err)) => {
                        self.state = AppState::Error {
                            message: err.to_string(),
                            last_info: None,
                        };
                        clear_rx = true;
                    }
                    WorkerEvent::SplitProgress(progress) => {
                        if let AppState::Splitting { info, .. } = &self.state {
                            self.state = AppState::Splitting {
                                info: info.clone(),
                                progress,
                            };
                        }
                    }
                    WorkerEvent::SplitFinished(Ok(result)) => {
                        if let AppState::Splitting { info, .. } = &self.state {
                            self.state = AppState::Done {
                                info: info.clone(),
                                result,
                            };
                        }
                        clear_rx = true;
                    }
                    WorkerEvent::SplitFinished(Err(err)) => {
                        let last_info = match &self.state {
                            AppState::Splitting { info, .. } => Some(info.clone()),
                            _ => None,
                        };
                        self.state = AppState::Error {
                            message: err.to_string(),
                            last_info,
                        };
                        clear_rx = true;
                    }
                }
            }
        }

        if clear_rx {
            self.rx = None;
        }
    }
}

pub fn open_folder_for(path: &Path) {
    if let Some(parent) = path.parent() {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe").arg(parent).spawn();

        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(parent).spawn();

        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(parent).spawn();
    }
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_size(bytes: u64) -> String {
    const GB: f64 = 1_000_000_000.0;
    const MB: f64 = 1_000_000.0;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB)
    } else {
        format!("{:.1} MB", bytes as f64 / MB)
    }
}