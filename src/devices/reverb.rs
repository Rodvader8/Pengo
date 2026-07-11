use super::Smoothed;
use crate::graph::{DeviceDsp, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Reverb: Freeverb topology - 8 parallel damped combs into 4 series
// allpasses per channel, right channel detuned by the stereo spread.
// Params: 0 size 0..1, 1 damp 0..1, 2 dry/wet 0..1

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

pub fn default_params() -> Vec<f32> {
    vec![0.5, 0.4, 0.3]
}

pub fn front_ui(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        if widgets::knob(ui, &mut params[0], 0.0..=1.0, 0.5, false, "SIZE").changed() {
            changes.push((0, params[0]));
        }
        if widgets::knob(ui, &mut params[1], 0.0..=1.0, 0.4, false, "DAMP").changed() {
            changes.push((1, params[1]));
        }
        if widgets::knob(ui, &mut params[2], 0.0..=1.0, 0.3, false, "WET").changed() {
            changes.push((2, params[2]));
        }
    });
}

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    filter_state: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len],
            idx: 0,
            filter_state: 0.0,
        }
    }

    #[inline]
    fn next(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.idx];
        self.filter_state = y * (1.0 - damp) + self.filter_state * damp;
        self.buf[self.idx] = x + self.filter_state * feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len],
            idx: 0,
        }
    }

    #[inline]
    fn next(&mut self, x: f32) -> f32 {
        let bufout = self.buf[self.idx];
        self.buf[self.idx] = x + bufout * 0.5;
        self.idx = (self.idx + 1) % self.buf.len();
        bufout - x
    }
}

pub struct Dsp {
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    size: Smoothed,
    damp: Smoothed,
    wet: Smoothed,
}

impl Dsp {
    pub fn new(params: &[f32], sample_rate: f64) -> Self {
        let scale = sample_rate / 44100.0;
        let sized = |n: usize, extra: usize| ((n + extra) as f64 * scale) as usize;
        Self {
            combs: [
                COMB_TUNING.iter().map(|&n| Comb::new(sized(n, 0))).collect(),
                COMB_TUNING
                    .iter()
                    .map(|&n| Comb::new(sized(n, SPREAD)))
                    .collect(),
            ],
            allpasses: [
                ALLPASS_TUNING
                    .iter()
                    .map(|&n| Allpass::new(sized(n, 0)))
                    .collect(),
                ALLPASS_TUNING
                    .iter()
                    .map(|&n| Allpass::new(sized(n, SPREAD)))
                    .collect(),
            ],
            size: Smoothed::new(params[0]),
            damp: Smoothed::new(params[1]),
            wet: Smoothed::new(params[2]),
        }
    }
}

impl DeviceDsp for Dsp {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.size.target = value,
            1 => self.damp.target = value,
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
        for i in 0..frames {
            let feedback = 0.7 + 0.28 * self.size.next(ctx.sample_rate);
            let damp = self.damp.next(ctx.sample_rate) * 0.6;
            let wet = self.wet.next(ctx.sample_rate);
            let input = (inputs[0][i] + inputs[1][i]) * 0.015;

            for ch in 0..2 {
                let mut acc = 0.0;
                for comb in self.combs[ch].iter_mut() {
                    acc += comb.next(input, feedback, damp);
                }
                for ap in self.allpasses[ch].iter_mut() {
                    acc = ap.next(acc);
                }
                outputs[ch][i] = inputs[ch][i] * (1.0 - wet) + acc * wet * 3.0;
            }
        }
    }
}
