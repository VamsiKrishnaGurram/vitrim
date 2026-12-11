use std::sync::atomic::Ordering;

use eframe::egui;

use crate::ui::state::{format_duration, format_size, open_folder_for, AppState, VitrimApp};

impl eframe::App for VitrimApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 1. Drain any background worker messages first
        self.poll_worker();

        // 2. Handle drag-and-drop files (only when not busy)
        let is_hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        if !self.is_busy() && self.binaries.is_ok() {
            let dropped = ui
                .ctx()
                .input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));

            if let Some(path) = dropped {
                self.start_probe(path, ui.ctx().clone());
            }
        }

        // 3. Top Header Panel
        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("VI-Trim");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("Fast lossless video splitter");
                });
            });
            ui.add_space(4.0);
        });

        // 4. Bottom Footer Panel (always declared BEFORE CentralPanel)
        egui::Panel::bottom("footer")
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    match &self.binaries {
                        Ok(_) => {
                            ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "● FFmpeg Ready");
                        }
                        Err(_) => {
                            ui.colored_label(egui::Color32::from_rgb(230, 80, 80), "● FFmpeg Missing");
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("v{}", env!("CARGO_PKG_VERSION")));
                    });
                });
                ui.add_space(4.0);
            });

        // 5. Main Content Area
        egui::CentralPanel::default().show(ui, |ui| {
            if let Err(err) = &self.binaries {
                ui.add_space(20.0);
                ui.colored_label(egui::Color32::from_rgb(230, 80, 80), err.to_string());
                ui.add_space(8.0);
                ui.label("Place ffmpeg.exe and ffprobe.exe inside the bin/ folder and restart.");
                return;
            }

            let ctx = ui.ctx().clone();

            // Render screen based on current state
            match &self.state {
                AppState::Idle => {
                    self.render_idle(ui, is_hovering, ctx);
                }
                AppState::Probing { path } => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("video");
                    ui.vertical_centered(|ui| {
                        ui.add_space(80.0);
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(format!("Inspecting {name}..."));
                    });
                }
                AppState::Ready { info } => {
                    let info = info.clone();
                    self.render_ready(ui, &info, ctx);
                }
                AppState::Splitting { info, progress } => {
                    let info = info.clone();
                    let progress = progress.clone();
                    self.render_splitting(ui, &info, &progress);
                }
                AppState::Done { info, result } => {
                    let info = info.clone();
                    let result = result.clone();
                    self.render_done(ui, &info, &result);
                }
                AppState::Error { message, last_info } => {
                    let message = message.clone();
                    let last_info = last_info.clone();
                    self.render_error(ui, &message, last_info);
                }
            }
        });
    }

    /// Cleanly kill any running FFmpeg process if the user closes the window mid-split.
    fn on_exit(&mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }
}

impl VitrimApp {
    fn render_idle(&mut self, ui: &mut egui::Ui, is_hovering: bool, ctx: egui::Context) {
        ui.add_space(16.0);

        let stroke_color = if is_hovering {
            egui::Color32::from_rgb(80, 170, 255)
        } else {
            egui::Color32::from_gray(110)
        };

        egui::Frame::group(ui.style())
            .stroke(egui::Stroke::new(2.0, stroke_color))
            .inner_margin(28.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    let title = if is_hovering {
                        "Release to load video"
                    } else {
                        "Drag & Drop any video file here"
                    };
                    ui.heading(title);
                    ui.add_space(8.0);
                    ui.weak("Supports MP4, MKV, MOV, AVI, WebM and more");
                    ui.add_space(20.0);

                    if ui.button("  Select Video File  ").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(
                                "Video files",
                                &["mp4", "mkv", "mov", "avi", "webm", "wmv", "flv", "m4v", "ts"],
                            )
                            .add_filter("All files", &["*"])
                            .pick_file()
                        {
                            self.start_probe(path, ctx);
                        }
                    }
                    ui.add_space(24.0);
                });
            });
    }

    fn render_ready(
        &mut self,
        ui: &mut egui::Ui,
        info: &crate::engine::probe::VideoInfo,
        ctx: egui::Context,
    ) {
        ui.add_space(8.0);
        let filename = info
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown file");

        egui::Frame::group(ui.style())
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.strong(filename);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(format!("Size: {}", format_size(info.size_bytes)));
                    ui.separator();
                    ui.label(format!("Duration: {}", format_duration(info.duration_secs)));
                    ui.separator();
                    ui.label(format!("Codec: {}", info.video_codec));
                });
            });

        ui.add_space(16.0);
        ui.label("Max chunk size:");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.max_chunk_mb, 2000, "2 GB (Default)");
            ui.selectable_value(&mut self.max_chunk_mb, 1000, "1 GB");
            ui.selectable_value(&mut self.max_chunk_mb, 500, "500 MB");
            ui.selectable_value(&mut self.max_chunk_mb, 50, "50 MB (Test)");
        });

        let est_parts =
            ((info.size_bytes as f64) / ((self.max_chunk_mb as f64) * 1_000_000.0)).ceil() as u64;
        ui.add_space(6.0);
        ui.weak(format!(
            "Estimated output: ~{} part(s) saved in the same folder.",
            est_parts.max(1)
        ));

        ui.add_space(20.0);
        ui.horizontal(|ui| {
            if ui.button("  Trim Video  ").clicked() {
                self.start_split(info.clone(), ctx);
            }
            if ui.button("Choose Another File").clicked() {
                self.state = AppState::Idle;
            }
        });
    }

    fn render_splitting(
        &mut self,
        ui: &mut egui::Ui,
        info: &crate::engine::probe::VideoInfo,
        progress: &crate::engine::splitter::SplitProgress,
    ) {
        ui.add_space(24.0);
        let filename = info
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video");

        ui.strong(format!("Trimming {filename}..."));
        ui.add_space(10.0);
        ui.label(format!(
            "Writing Part {}  •  {} / {}",
            progress.current_part,
            format_duration(progress.processed_secs),
            format_duration(progress.total_secs)
        ));
        ui.add_space(12.0);

        ui.add(
            egui::ProgressBar::new(progress.overall_fraction)
                .show_percentage()
                .animate(true),
        );

        ui.add_space(20.0);
        if ui.button("Cancel").clicked() {
            self.cancel_split();
        }
    }

    fn render_done(
        &mut self,
        ui: &mut egui::Ui,
        info: &crate::engine::probe::VideoInfo,
        result: &crate::engine::splitter::SplitResult,
    ) {
        ui.add_space(10.0);
        ui.colored_label(
            egui::Color32::from_rgb(80, 200, 120),
            format!("Done! Created {} chunk(s).", result.output_files.len()),
        );
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .max_height(170.0)
            .show(ui, |ui| {
                for file in &result.output_files {
                    let name = file
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("chunk");
                    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(format_size(size));
                        });
                    });
                }
            });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button("  Open Output Folder  ").clicked() {
                open_folder_for(&info.path);
            }
            if ui.button("Trim Another Video").clicked() {
                self.state = AppState::Idle;
            }
        });
    }

    fn render_error(
        &mut self,
        ui: &mut egui::Ui,
        message: &str,
        last_info: Option<crate::engine::probe::VideoInfo>,
    ) {
        ui.add_space(20.0);
        ui.colored_label(egui::Color32::from_rgb(230, 80, 80), "Could not complete trim");
        ui.add_space(8.0);

        egui::Frame::group(ui.style())
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(message);
            });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if let Some(info) = last_info {
                if ui.button("Back to File").clicked() {
                    self.state = AppState::Ready { info };
                }
            }
            if ui.button("Select Another Video").clicked() {
                self.state = AppState::Idle;
            }
        });
    }
}