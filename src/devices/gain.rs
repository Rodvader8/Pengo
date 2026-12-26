use super::Smoothed;
use crate::graph::{DeviceDsp, METERS, Meters, ProcessCtx, peak};
use crate::widgets;
use egui::Ui;

// Gain Tool: stereo gain utility.
// Params: 0 gain (linear, 1.0 = unity)

pub fn default_params() -> Vec<f32> {
    vec![1.0]
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        if widgets::knob(ui, &mut params[0], 0.0..=2.0, 1.0, false, "GAIN").changed() {
            changes.push((0, params[0]));
        }
        ui.add_space(8.0);
        screen(params, live, ui);
    });
}

/// Stereo output meters and the applied gain in dB.
fn screen(params: &[f32], live: &Meters, ui: &mut Ui) {
    // 1U panel: fit the screen to the row.
    let height = ui.available_height().min(54.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 160.0, 320.0, height) else {
        return;
    };
    let text_w = 56.0;
    let row_h = (area.height() - 4.0) / 2.0;
    for (i, name) in ["L", "R"].into_iter().enumerate() {
        let top = area.top() + i as f32 * (row_h + 4.0);
        widgets::screen_text(&painter, egui::pos2(area.left(), top + row_h / 2.0), egui::Align2::LEFT_CENTER, name);
        let bar = egui::Rect::from_min_max(
            egui::pos2(area.left() + 12.0, top),
            egui::pos2(area.right() - text_w, top + row_h),
        );
        widgets::screen_hbar(&painter, bar, widgets::level_norm(live[i]));
    }
    let text = if params[0] > 0.001 {
        format!("{:+.1} dB", 20.0 * params[0].log10())
    } else {
        "-inf dB".to_string()
    };
    widgets::screen_text(&painter, egui::pos2(area.right(), area.center().y), egui::Align2::RIGHT_CENTER, &text);
}

pub struct Dsp {
    gain: Smoothed,
    peaks: [f32; 2],
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        Self {
            gain: Smoothed::new(params[0]),
            peaks: [0.0; 2],
        }
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        m[..2].copy_from_slice(&self.peaks);
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if index == 0 {
            self.gain.target = value;
        }
    }

    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        for i in 0..frames {
            let gain = self.gain.next(ctx.sample_rate);
            outputs[0][i] = inputs[0][i] * gain;
            outputs[1][i] = inputs[1][i] * gain;
        }
        self.peaks = [peak(&outputs[0][..frames]), peak(&outputs[1][..frames])];
    }
}
