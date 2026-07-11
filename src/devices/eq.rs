use crate::graph::{DeviceDsp, ProcessCtx};
use crate::widgets;
use egui::Ui;

// 2-Band EQ: two RBJ peaking filters (fixed Q 0.9).
// Params: 0 freq A Hz, 1 gain A dB, 2 freq B Hz, 3 gain B dB

const Q: f64 = 0.9;

pub fn default_params() -> Vec<f32> {
    vec![250.0, 0.0, 3000.0, 0.0]
}

pub fn front_ui(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        widgets::section_label(ui, "A", 62.0);
        if widgets::knob(ui, &mut params[0], 40.0..=16000.0, 250.0, true, "FREQ A").changed() {
            changes.push((0, params[0]));
        }
        if widgets::knob(ui, &mut params[1], -15.0..=15.0, 0.0, false, "GAIN A").changed() {
            changes.push((1, params[1]));
        }
        widgets::divider_v(ui, 62.0);
        widgets::section_label(ui, "B", 62.0);
        if widgets::knob(ui, &mut params[2], 40.0..=16000.0, 3000.0, true, "FREQ B").changed() {
            changes.push((2, params[2]));
        }
        if widgets::knob(ui, &mut params[3], -15.0..=15.0, 0.0, false, "GAIN B").changed() {
            changes.push((3, params[3]));
        }
    });
}

/// RBJ peaking biquad (per channel state, shared coefficients).
#[derive(Clone, Copy, Default)]
struct BiquadState {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

#[derive(Clone, Copy)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coeffs {
    fn peaking(freq: f64, gain_db: f64, sample_rate: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = std::f64::consts::TAU * freq.clamp(20.0, sample_rate * 0.45) / sample_rate;
        let alpha = w0.sin() / (2.0 * Q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: ((1.0 + alpha * a) / a0) as f32,
            b1: ((-2.0 * w0.cos()) / a0) as f32,
            b2: ((1.0 - alpha * a) / a0) as f32,
            a1: ((-2.0 * w0.cos()) / a0) as f32,
            a2: ((1.0 - alpha / a) / a0) as f32,
        }
    }
}

#[inline]
fn biquad(state: &mut BiquadState, c: &Coeffs, x: f32) -> f32 {
    let y = c.b0 * x + c.b1 * state.x1 + c.b2 * state.x2 - c.a1 * state.y1 - c.a2 * state.y2;
    state.x2 = state.x1;
    state.x1 = x;
    state.y2 = state.y1;
    state.y1 = y;
    y
}

pub struct Dsp {
    params: [f32; 4],
    dirty: bool,
    coeffs: [Coeffs; 2],
    states: [[BiquadState; 2]; 2], // [band][channel]
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        let mut p = [0.0; 4];
        p.copy_from_slice(&params[..4]);
        Self {
            params: p,
            dirty: true,
            coeffs: [Coeffs::peaking(250.0, 0.0, 48000.0); 2],
            states: Default::default(),
        }
    }
}

impl DeviceDsp for Dsp {
    fn set_param(&mut self, index: usize, value: f32) {
        if index < 4 {
            self.params[index] = value;
            self.dirty = true;
        }
    }

    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        if self.dirty {
            self.coeffs = [
                Coeffs::peaking(self.params[0] as f64, self.params[1] as f64, ctx.sample_rate),
                Coeffs::peaking(self.params[2] as f64, self.params[3] as f64, ctx.sample_rate),
            ];
            self.dirty = false;
        }
        for ch in 0..2 {
            for i in 0..frames {
                let mut x = inputs[ch][i];
                for band in 0..2 {
                    x = biquad(&mut self.states[band][ch], &self.coeffs[band], x);
                }
                outputs[ch][i] = x;
            }
        }
    }
}
