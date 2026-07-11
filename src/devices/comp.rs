use crate::graph::{DeviceDsp, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Compressor: feed-forward, peak-detecting, stereo-linked.
// Params: 0 threshold dB, 1 ratio, 2 attack ms, 3 release ms, 4 makeup dB

pub fn default_params() -> Vec<f32> {
    vec![-18.0, 4.0, 10.0, 200.0, 0.0]
}

pub fn front_ui(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        let mut knob = |ui: &mut Ui, idx: usize, range: std::ops::RangeInclusive<f32>, default: f32, log: bool, label: &str| {
            if widgets::knob(ui, &mut params[idx], range, default, log, label).changed() {
                changes.push((idx, params[idx]));
            }
        };
        knob(ui, 0, -40.0..=0.0, -18.0, false, "THRESH");
        knob(ui, 1, 1.0..=10.0, 4.0, false, "RATIO");
        knob(ui, 2, 1.0..=100.0, 10.0, true, "ATTACK");
        knob(ui, 3, 20.0..=1000.0, 200.0, true, "RELEASE");
        knob(ui, 4, 0.0..=24.0, 0.0, false, "MAKEUP");
    });
}

pub struct Dsp {
    params: [f32; 5],
    envelope: f32,
    gain: f32,
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        let mut p = [0.0; 5];
        p.copy_from_slice(&params[..5]);
        Self {
            params: p,
            envelope: 0.0,
            gain: 1.0,
        }
    }
}

impl DeviceDsp for Dsp {
    fn set_param(&mut self, index: usize, value: f32) {
        if index < 5 {
            self.params[index] = value;
        }
    }

    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        let [threshold_db, ratio, attack_ms, release_ms, makeup_db] = self.params;
        let sr = ctx.sample_rate;
        let attack = 1.0 - (-1.0 / (attack_ms as f64 / 1000.0 * sr)).exp() as f32;
        let release = 1.0 - (-1.0 / (release_ms as f64 / 1000.0 * sr)).exp() as f32;
        let makeup = 10f32.powf(makeup_db / 20.0);

        for i in 0..frames {
            let peak = inputs[0][i].abs().max(inputs[1][i].abs());
            // Peak follower: instant-ish rise, slow fall.
            if peak > self.envelope {
                self.envelope += (peak - self.envelope) * 0.5;
            } else {
                self.envelope += (peak - self.envelope) * release;
            }

            let level_db = 20.0 * (self.envelope.max(1e-6)).log10();
            let over = level_db - threshold_db;
            let target_gain = if over > 0.0 {
                10f32.powf(-over * (1.0 - 1.0 / ratio) / 20.0)
            } else {
                1.0
            };
            // Smooth gain: attack when clamping down, release when recovering.
            let coeff = if target_gain < self.gain { attack } else { release };
            self.gain += (target_gain - self.gain) * coeff;

            outputs[0][i] = inputs[0][i] * self.gain * makeup;
            outputs[1][i] = inputs[1][i] * self.gain * makeup;
        }
    }
}
