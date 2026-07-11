use super::Smoothed;
use crate::graph::{DeviceDsp, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Digital Delay: stereo delay with interpolated read (smooth time changes).
// Params: 0 time ms, 1 feedback 0..0.9, 2 dry/wet 0..1

const MAX_SECONDS: f64 = 2.0;

pub fn default_params() -> Vec<f32> {
    vec![300.0, 0.35, 0.3]
}

pub fn front_ui(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        if widgets::knob(ui, &mut params[0], 20.0..=1000.0, 300.0, true, "TIME").changed() {
            changes.push((0, params[0]));
        }
        if widgets::knob(ui, &mut params[1], 0.0..=0.9, 0.35, false, "FEEDB").changed() {
            changes.push((1, params[1]));
        }
        if widgets::knob(ui, &mut params[2], 0.0..=1.0, 0.3, false, "WET").changed() {
            changes.push((2, params[2]));
        }
    });
}

pub struct Dsp {
    buffers: [Vec<f32>; 2],
    write: usize,
    time_ms: Smoothed,
    feedback: Smoothed,
    wet: Smoothed,
}

impl Dsp {
    pub fn new(params: &[f32], sample_rate: f64) -> Self {
        let len = (MAX_SECONDS * sample_rate) as usize + 4;
        Self {
            buffers: [vec![0.0; len], vec![0.0; len]],
            write: 0,
            time_ms: Smoothed::new(params[0]),
            feedback: Smoothed::new(params[1]),
            wet: Smoothed::new(params[2]),
        }
    }
}

impl DeviceDsp for Dsp {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.time_ms.target = value,
            1 => self.feedback.target = value,
            2 => self.wet.target = value,
            _ => {}
        }
    }

    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        let len = self.buffers[0].len();
        for i in 0..frames {
            let delay_samples =
                (self.time_ms.next(ctx.sample_rate) as f64 / 1000.0 * ctx.sample_rate)
                    .clamp(1.0, (len - 2) as f64);
            let feedback = self.feedback.next(ctx.sample_rate);
            let wet = self.wet.next(ctx.sample_rate);

            let read_pos = self.write as f64 + len as f64 - delay_samples;
            let read_i = read_pos.floor() as usize % len;
            let frac = (read_pos - read_pos.floor()) as f32;

            for ch in 0..2 {
                let buf = &mut self.buffers[ch];
                let a = buf[read_i];
                let b = buf[(read_i + 1) % len];
                let delayed = a + (b - a) * frac;
                let dry = inputs[ch][i];
                buf[self.write] = dry + delayed * feedback;
                outputs[ch][i] = dry * (1.0 - wet) + delayed * wet;
            }
            self.write = (self.write + 1) % len;
        }
    }
}
