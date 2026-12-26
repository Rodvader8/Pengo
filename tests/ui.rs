//! Drives the whole app in memory - no window, no display. Set
//! `PENGO_SHOTS=<dir>` to also save what each step looks like as PNGs.

use egui_kittest::{Harness, kittest::Queryable};
use pengo::app::PengoApp;

fn app() -> Harness<'static, PengoApp> {
    Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_max_steps(8)
        .wgpu()
        .build_eframe(|cc| {
            pengo::theme::apply(&cc.egui_ctx);
            pengo::theme::install_fonts(&cc.egui_ctx);
            PengoApp::new()
        })
}

fn shot(harness: &mut Harness<'static, PengoApp>, name: &str) {
    let Ok(dir) = std::env::var("PENGO_SHOTS") else { return };
    harness.run_steps(3);
    let image = harness.render().expect("headless render");
    image.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
}

/// Adds a device through the CREATE menu, the way a user does.
fn create(harness: &mut Harness<'static, PengoApp>, name: &str) {
    harness.get_by_label("CREATE").click();
    harness.run_steps(3);
    harness.get_by_label(name).click();
    harness.run_steps(3);
}

#[test]
fn the_app_draws_without_a_window() {
    let mut harness = app();
    harness.run_steps(3);
    shot(&mut harness, "start");
    create(&mut harness, "Poly Synth");
    create(&mut harness, "Arpeggiator");
    shot(&mut harness, "synth_and_arp");
}

#[test]
fn scales_and_chords_panel_fits() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Scales & Chords");
    shot(&mut harness, "scales_chords");
}

#[test]
fn note_echo_panel_fits() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Note Echo");
    shot(&mut harness, "note_echo");
}
