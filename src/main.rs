#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod error;
mod ui;

use eframe::egui;
use ui::state::VitrimApp;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 420.0])
            .with_min_inner_size([460.0, 360.0])
            .with_icon(app_icon()?),
        ..Default::default()
    };

    eframe::run_native(
        "VI-Trim",
        options,
        Box::new(|_cc| Ok(Box::new(VitrimApp::new()))),
    )?;
    Ok(())
}

fn app_icon() -> Result<egui::IconData, image::ImageError> {
    let icon = image::load_from_memory(include_bytes!("../assets/vitrim.ico"))?.into_rgba8();
    let (width, height) = icon.dimensions();
    Ok(egui::IconData {
        rgba: icon.into_raw(),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_app_icon_decodes() {
        let icon = super::app_icon().expect("embedded app icon should decode");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}