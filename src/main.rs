use pengo::{app, load_logo, theme};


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
