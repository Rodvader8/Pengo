use super::Smoothed;
use crate::graph::{DeviceDsp, METERS, Meters, ProcessCtx, peak};
use crate::song::{AudioRegion, AudioSpan};
use crate::widgets;
use egui::Ui;

// Audio Track: plays the recorded clips on its sequencer track. Recording
// itself happens on the UI side (see record.rs).
// Params: 0 level (linear), 1 input (0 input 1, 1 input 2, 2 stereo 1+2),
// 2 monitor (0/1)

pub const INPUT_NAMES: [&str; 3] = ["INPUT 1", "INPUT 2", "STEREO 1+2"];

pub fn default_params() -> Vec<f32> {
    vec![1.0, 0.0, 0.0]
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        if widgets::knob(ui, &mut params[0], 0.0..=2.0, 1.0, false, "LEVEL").changed() {
            changes.push((0, params[0]));
        }
        ui.add_space(8.0);
        let input = (params[1] as usize).min(INPUT_NAMES.len() - 1);
        let mut on = true;
        if widgets::toggle_button(ui, &mut on, INPUT_NAMES[input])
            .on_hover_text("Which input this track records (click to change)")
            .changed()
        {
            params[1] = ((input + 1) % INPUT_NAMES.len()) as f32;
            changes.push((1, params[1]));
        }
        let mut monitor = params[2] >= 0.5;
        if widgets::toggle_button(ui, &mut monitor, "MONITOR")
            .on_hover_text("Hear the input through this track. Use headphones: with speakers, a mic will feed back")
            .changed()
        {
            params[2] = f32::from(u8::from(monitor));
            changes.push((2, params[2]));
        }
        ui.add_space(8.0);
        screen(live, ui);
    });
}

/// Playback level meters.
fn screen(live: &Meters, ui: &mut Ui) {
    let height = ui.available_height().min(54.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 140.0, 320.0, height) else {
        return;
    };
    let row_h = (area.height() - 4.0) / 2.0;
    for (i, name) in ["L", "R"].into_iter().enumerate() {
        let top = area.top() + i as f32 * (row_h + 4.0);
        widgets::screen_text(&painter, egui::pos2(area.left(), top + row_h / 2.0), egui::Align2::LEFT_CENTER, name);
        let bar = egui::Rect::from_min_max(
            egui::pos2(area.left() + 12.0, top),
            egui::pos2(area.right(), top + row_h),
        );
        widgets::screen_hbar(&painter, bar, widgets::level_norm(live[i]));
    }
}

/// Fade at each end of a clip, so a cut doesn't click.
const FADE_SECONDS: f64 = 0.003;

pub struct Dsp {
    level: Smoothed,
    /// What the clips under this block add up to.
    block: [Vec<f32>; 2],
    peaks: [f32; 2],
    input: usize,
    monitoring: bool,
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        Self {
            level: Smoothed::new(params[0]),
            block: std::array::from_fn(|_| vec![0.0; crate::graph::MAX_BLOCK]),
            peaks: [0.0; 2],
            input: params.get(1).copied().unwrap_or(0.0) as usize,
            monitoring: params.get(2).is_some_and(|&m| m >= 0.5),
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
        match index {
            0 => self.level.target = value,
            1 => self.input = value as usize,
            2 => self.monitoring = value >= 0.5,
            _ => {}
        }
    }

    fn play_audio(&mut self, region: &AudioRegion, span: &AudioSpan) {
        let seconds_per_beat = 60.0 / span.tempo_bpm;
        for i in 0..span.frames {
            let into = span.beat(i) - region.start;
            if into < 0.0 || into >= region.length {
                continue;
            }
            // Recorded audio keeps its own speed, whatever the tempo.
            let seconds = into * seconds_per_beat;
            let pos = seconds * region.data.sample_rate;
            if pos >= region.data.frames() as f64 {
                continue;
            }
            let to_end = (region.length - into) * seconds_per_beat;
            let fade = (seconds.min(to_end) / FADE_SECONDS).min(1.0) as f32;
            for (side, out) in self.block.iter_mut().enumerate() {
                out[i] += region.data.interp(side, pos) * fade;
            }
        }
    }

    fn monitor(&mut self, input: &[Vec<f32>; 2], frames: usize) {
        if !self.monitoring {
            return;
        }
        // Stereo keeps the sides; a single input plays in both.
        let sources = match self.input {
            0 => [0, 0],
            1 => [1, 1],
            _ => [0, 1],
        };
        for (out, source) in self.block.iter_mut().zip(sources) {
            for (sample, &live) in out[..frames].iter_mut().zip(&input[source][..frames]) {
                *sample += live;
            }
        }
    }

    fn process(
        &mut self,
        _inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        for i in 0..frames {
            let level = self.level.next(ctx.sample_rate);
            for (out, block) in outputs.iter_mut().zip(&mut self.block) {
                out[i] = block[i] * level;
                block[i] = 0.0;
            }
        }
        self.peaks = [peak(&outputs[0][..frames]), peak(&outputs[1][..frames])];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::SampleData;
    use std::sync::Arc;

    #[test]
    fn the_input_is_heard_only_with_monitor_on() {
        let input = [vec![0.25; 64], vec![0.75; 64]];
        let ctx = ProcessCtx { sample_rate: 1000.0, tempo_bpm: 60.0, playing: false, start_beats: 0.0 };
        let mut dsp = Dsp::new(&[1.0, 1.0, 0.0]);
        let mut out = vec![vec![0.0; 64]; 2];
        dsp.monitor(&input, 64);
        dsp.process(&[], &mut out, 64, &ctx);
        assert_eq!(out[0][10], 0.0);
        dsp.set_param(2, 1.0);
        dsp.monitor(&input, 64);
        dsp.process(&[], &mut out, 64, &ctx);
        assert_eq!((out[0][10], out[1][10]), (0.75, 0.75), "input 2 on both sides");
    }

    #[test]
    fn a_clip_plays_from_its_start_and_stops_at_its_end() {
        let data = Arc::new(SampleData { sample_rate: 1000.0, channels: vec![vec![0.5; 4000]] });
        let region = AudioRegion { device: 1, start: 1.0, length: 2.0, data };
        let mut dsp = Dsp::new(&default_params());
        let mut out = vec![vec![0.0; 4000]; 2];
        // 60 BPM at 1 kHz: a beat is 1000 frames.
        let span = AudioSpan { start_beats: 0.0, beats_per_sample: 0.001, tempo_bpm: 60.0, frames: 4000, wrap: None };
        dsp.play_audio(&region, &span);
        let ctx = ProcessCtx { sample_rate: 1000.0, tempo_bpm: 60.0, playing: true, start_beats: 0.0 };
        dsp.process(&[], &mut out, 4000, &ctx);
        assert_eq!(out[0][500], 0.0);
        assert_eq!(out[0][2000], 0.5);
        assert_eq!(out[1][2000], 0.5, "a mono take plays both sides");
        assert_eq!(out[0][3500], 0.0);
    }
}
