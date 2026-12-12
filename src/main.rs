#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod audio;
#[cfg(any(windows, test))]
mod dsp;
#[cfg(any(windows, test))]
mod library;
#[cfg(any(windows, test))]
mod mp3;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("VoiceEQ")
            .set_description(format!(
                "Не удалось открыть окно VoiceEQ. Проверьте драйвер видеокарты.\n{error}"
            ))
            .show();
    }
}

#[cfg(windows)]
fn run() -> eframe::Result {
    use eframe::egui;
    let viewport = egui::ViewportBuilder::default()
        .with_title("VoiceEQ  •  Войс Эквалайзер")
        .with_inner_size([1000.0, 650.0])
        .with_min_inner_size([840.0, 610.0])
        .with_icon(ui::icon());
    eframe::run_native(
        "VoiceEQ",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(ui::VoiceApp::new(cc)))),
    )
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VoiceEQ требует Windows 11 и VB-CABLE.");
}
