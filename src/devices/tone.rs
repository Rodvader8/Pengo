use super::{PortKind, PortSpec, Smoothed, polyblep};
use crate::graph::{DeviceDsp, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Tone Generator: framework test source.
// Params: 0 wave (0 sine / 1 saw), 1 freq Hz, 2 level

pub const INPUTS: &[PortSpec] = &[PortSpec {
    name: "PITCH CV",
    kind: PortKind::Cv,
}];

pub fn default_params() -> Vec<f32> {
    vec![0.0, 220.0, 0.25]
}

pub fn front_ui(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        let mut saw = params[0] >= 0.5;
        let label = if saw { "SAW" } else { "SINE" };
        if widgets::toggle_button(ui, &mut saw, label).changed() {
            params[0] = if saw { 1.0 } else { 0.0 };
            changes.push((0, params[0]));
        }
        ui.add_space(10.0);
        if widgets::knob(ui, &mut params[1], 55.0..=1760.0, 220.0, true, "FREQ").changed() {
            changes.push((1, params[1]));
        }
        if widgets::knob(ui, &mut params[2], 0.0..=1.0, 0.25, false, "LEVEL").changed() {
            changes.push((2, params[2]));
        }
    });
}

pub struct Dsp {
    phase: f64,
    saw: bool,
    freq: Smoothed,
    level: Smoothed,
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        Self {
            phase: 0.0,
            saw: params[0] >= 0.5,
            freq: Smoothed::new(params[1]),
            level: Smoothed::new(params[2]),
        }
    }
}

impl DeviceDsp for Dsp {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.saw = value >= 0.5,
            1 => self.freq.target = value,
            2 => self.level.target = value,
            _ => {}
        }
    }

    fn process(
        &mut self,
        _inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        let (left, right) = outputs.split_at_mut(1);
        for out in left[0][..frames].iter_mut() {
            let freq = self.freq.next(ctx.sample_rate) as f64;
            let level = self.level.next(ctx.sample_rate);
            let dt = freq / ctx.sample_rate;
            let v = if self.saw {
                2.0 * self.phase - 1.0 - polyblep(self.phase, dt)
            } else {
                (self.phase * std::f64::consts::TAU).sin()
            };
            *out = v as f32 * level;
            self.phase += dt;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
        right[0][..frames].copy_from_slice(&left[0][..frames]);
    }
}
