mod app;
mod devices;
mod editor;
mod engine;
mod export;
mod graph;
mod midi_export;
mod midi_import;
mod midi_input;
mod mixer_ui;
mod plugin_host;
mod project;
mod rack_ui;
mod sample;
mod seq_ui;
mod song;
mod theme;
mod transport;
mod undo;
mod widgets;

/// The Pengo logo, optimised to 500x500 webp - the app's one embedded
/// raster asset (everything else in the UI is painted procedurally; see
/// the Artwork policy in CLAUDE.md).
const LOGO_BYTES: &[u8] = include_bytes!("../assets/pengo-logo.webp");

/// Decodes the embedded logo to RGBA8. Cheap enough to call more than
/// once (a few hundred KB, decoded on the UI thread at startup/first
/// frame - never on the audio thread).
pub fn load_logo() -> image::RgbaImage {
    image::load_from_memory(LOGO_BYTES)
        .expect("embedded logo should decode")
        .to_rgba8()
}

/// Orbitron SemiBold (weight 600, instanced from the variable font; SIL
/// OFL 1.1 - see assets/OFL-Orbitron.txt) - used only for the maker's-mark
/// credit on device faceplates (widgets::faceplate). Registered as its own
/// named family so the rest of the UI keeps egui's default fonts.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "orbitron".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/Orbitron-SemiBold.ttf"
        ))),
    );
    fonts.families.insert(
        egui::FontFamily::Name("orbitron".into()),
        vec!["orbitron".to_owned()],
    );
    ctx.set_fonts(fonts);
}

/// Window/taskbar icon: the Pengo logo downsampled to icon size.
fn window_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    let resized = image::imageops::resize(&load_logo(), SIZE, SIZE, image::imageops::Lanczos3);
    egui::IconData {
        rgba: resized.into_raw(),
        width: SIZE,
        height: SIZE,
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pengo")
            .with_app_id("pengo")
            .with_icon(window_icon())
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Pengo",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            install_fonts(&cc.egui_ctx);
            Ok(Box::new(app::PengoApp::new()))
        }),
    )
}
