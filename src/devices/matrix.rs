use super::{PortKind, PortSpec};
use crate::graph::{DeviceDsp, METERS, Meters, ProcessCtx};
use crate::widgets;
use egui::{Sense, Stroke, Ui, vec2};

// Matrix Pattern Sequencer: a 16-step CV/gate sequencer (curve + gate only,
// deliberately not note output - Pengo has no note-routing-chain mechanism
// yet for a Player-style device to feed an instrument; CV/gate fits the
// existing rack graph directly, same as Pulsar). Cable CV OUT into a
// filter's cutoff, Tone Generator's PITCH CV, or anything else that takes
// modulation; GATE OUT is 1.0 for the gate-length portion of an "on" step,
// 0.0 otherwise, for rhythmic gating (e.g. through a Gain Tool as a crude
// tremolo/chop).
//
// Params: 0..16 step gate (0/1), 16..32 step value (0..1, bar height - the
// CV output maps this to -1..1 via value*2-1 for that step while it's on),
// 32 gate length (0.1..1.0 of the step's duration, default 0.5). Fixed
// 1/16-note step rate, matching Drum Machine's clock exactly.
//
// A step with gate off outputs CV 0.0 / GATE 0.0 - no value/gate params for
// "off" needed, keeping this at 33 params instead of 48.

pub const STEPS: usize = 16;
const GATE_BASE: usize = 0;
const VALUE_BASE: usize = STEPS;
const GATE_LEN: usize = STEPS * 2;

pub static OUTPUTS: [PortSpec; 2] = [
    PortSpec { name: "CV OUT", kind: PortKind::Cv },
    PortSpec { name: "GATE OUT", kind: PortKind::Cv },
];

pub fn default_params() -> Vec<f32> {
    let mut p = vec![0.0; STEPS * 2];
    p.push(0.5); // gate length
    p
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| editor(params, ui, changes));
        ui.add_space(8.0);
        screen(params, live, ui);
    });
}

/// The pattern with the playing step picked out, and the CV being sent.
fn screen(params: &[f32], live: &Meters, ui: &mut Ui) {
    let height = ui.available_height().min(100.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 180.0, 420.0, height) else {
        return;
    };
    let plot = egui::Rect::from_min_max(egui::pos2(area.left(), area.top() + 14.0), area.right_bottom());
    let width = plot.width() / STEPS as f32;
    let now = (live[0] as usize).checked_sub(1);
    for step in 0..STEPS {
        let x = plot.left() + step as f32 * width;
        let column = egui::Rect::from_min_max(egui::pos2(x + 1.0, plot.top()), egui::pos2(x + width - 1.0, plot.bottom()));
        if now == Some(step) {
            painter.rect_filled(column, 0.0, crate::theme::ACCENT.gamma_multiply(0.25));
        }
        let on = params[GATE_BASE + step] >= 0.5;
        let value = if on { params[VALUE_BASE + step].clamp(0.0, 1.0) } else { 0.0 };
        let top = column.bottom() - (value * column.height()).max(2.0);
        let color = if now == Some(step) {
            crate::theme::ACCENT
        } else {
            crate::theme::LCD_TEXT.gamma_multiply(if on { 0.9 } else { 0.2 })
        };
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(column.left(), top), column.max), 0.0, color);
    }
    let text = match now {
        Some(step) => format!("STEP {}  CV {:+.2}", step + 1, live[1]),
        None => "STOPPED".to_string(),
    };
    widgets::screen_text(&painter, area.left_top(), egui::Align2::LEFT_TOP, &text);
}

fn editor(params: &mut [f32], ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal(|ui| {
        for step in 0..STEPS {
            let gate_idx = GATE_BASE + step;
            let value_idx = VALUE_BASE + step;
            let mut on = params[gate_idx] >= 0.5;
            ui.vertical(|ui| {
                let bar_size = vec2(14.0, 48.0);
                let (rect, resp) = ui.allocate_exact_size(bar_size, Sense::click_and_drag());
                ui.painter().rect_filled(rect, 1.0, crate::theme::LCD_BG);
                let value = params[value_idx].clamp(0.0, 1.0);
                let fill_h = rect.height() * value;
                let fill_rect =
                    egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - fill_h), rect.right_bottom());
                let color = if on { crate::theme::ACCENT } else { crate::theme::TEXT_DIM };
                ui.painter().rect_filled(fill_rect, 1.0, color);
                ui.painter().rect_stroke(rect, 1.0, Stroke::new(1.0, crate::theme::PANEL_EDGE), egui::StrokeKind::Outside);

                if (resp.dragged() || resp.clicked())
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let new_value = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                    if (new_value - params[value_idx]).abs() > 1e-4 {
                        params[value_idx] = new_value;
                        changes.push((value_idx, new_value));
                    }
                    if !on {
                        on = true;
                        params[gate_idx] = 1.0;
                        changes.push((gate_idx, 1.0));
                    }
                }
                if resp.secondary_clicked() {
                    params[gate_idx] = 0.0;
                    changes.push((gate_idx, 0.0));
                }
            });
        }
    });
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("GATE LEN")
                .size(9.0)
                .color(crate::theme::TEXT_DIM),
        );
        let mut len = params[GATE_LEN];
        if ui
            .add(egui::Slider::new(&mut len, 0.1..=1.0))
            .on_hover_text("Fraction of each step's duration the gate stays high")
            .changed()
        {
            params[GATE_LEN] = len;
            changes.push((GATE_LEN, len));
        }
        ui.label(
            egui::RichText::new("click/drag a step to set its value (turns it on) - right-click to turn off")
                .size(8.0)
                .color(crate::theme::TEXT_DIM),
        );
    });
}

pub struct Dsp {
    params: [f32; STEPS * 2 + 1],
    last_step: i64,
    playing: bool,
    cv: f32,
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        let mut p = [0.0; STEPS * 2 + 1];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = params.get(i).copied().unwrap_or(if i == GATE_LEN { 0.5 } else { 0.0 });
        }
        Self { params: p, last_step: -1, playing: false, cv: 0.0 }
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        if self.playing && self.last_step >= 0 {
            m[0] = (self.last_step.rem_euclid(STEPS as i64) + 1) as f32;
            m[1] = self.cv;
        }
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if index < self.params.len() {
            self.params[index] = value;
        }
    }

    fn process(
        &mut self,
        _inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        let (cv_out, gate_out) = outputs.split_at_mut(1);
        self.playing = ctx.playing;
        if !ctx.playing {
            self.cv = 0.0;
            cv_out[0][..frames].fill(0.0);
            gate_out[0][..frames].fill(0.0);
            return;
        }
        let beats_per_sample = ctx.tempo_bpm / 60.0 / ctx.sample_rate;
        let gate_len = self.params[GATE_LEN];
        for i in 0..frames {
            let beat = ctx.start_beats + i as f64 * beats_per_sample;
            let sixteenth = beat * 4.0;
            let step = sixteenth.floor() as i64;
            let phase = sixteenth - step as f64;
            let step_in_pattern = (step.rem_euclid(STEPS as i64)) as usize;
            let on = self.params[GATE_BASE + step_in_pattern] >= 0.5;
            if on {
                let value = self.params[VALUE_BASE + step_in_pattern];
                cv_out[0][i] = value * 2.0 - 1.0;
                gate_out[0][i] = if phase < gate_len as f64 { 1.0 } else { 0.0 };
            } else {
                cv_out[0][i] = 0.0;
                gate_out[0][i] = 0.0;
            }
            self.last_step = step;
            self.cv = cv_out[0][i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(start_beats: f64, playing: bool) -> ProcessCtx {
        ProcessCtx { sample_rate: 44100.0, tempo_bpm: 120.0, playing, start_beats }
    }

    #[test]
    fn an_off_step_outputs_silence_on_both_ports() {
        let params = default_params();
        let mut dsp = Dsp::new(&params);
        let frames = 512;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&[], &mut outputs, frames, &ctx(0.0, true));
        assert!(outputs[0].iter().all(|&s| s == 0.0));
        assert!(outputs[1].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn an_on_step_outputs_its_bipolar_value_and_a_gate_pulse() {
        let mut params = default_params();
        params[GATE_BASE] = 1.0; // step 0 on
        params[VALUE_BASE] = 1.0; // value 1.0 -> CV +1.0
        params[GATE_LEN] = 0.5;
        let mut dsp = Dsp::new(&params);
        // One 16th note at 120 BPM = 0.125s = 5512.5 samples.
        let frames = 5000;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&[], &mut outputs, frames, &ctx(0.0, true));
        assert!((outputs[0][0] - 1.0).abs() < 1e-6, "CV should read +1.0 for value=1.0");
        assert_eq!(outputs[1][0], 1.0, "gate should be high at the very start of an on step");
        assert_eq!(outputs[1][frames - 1], 0.0, "gate should have dropped by the end of a 50%-length step");
    }

    #[test]
    fn stopped_transport_outputs_silence_regardless_of_pattern() {
        let mut params = default_params();
        params[GATE_BASE] = 1.0;
        params[VALUE_BASE] = 1.0;
        let mut dsp = Dsp::new(&params);
        let frames = 512;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&[], &mut outputs, frames, &ctx(0.0, false));
        assert!(outputs[0].iter().all(|&s| s == 0.0));
        assert!(outputs[1].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn pattern_wraps_after_16_steps() {
        let mut params = default_params();
        params[GATE_BASE] = 1.0; // step 0 on
        params[VALUE_BASE] = 0.75;
        let mut dsp = Dsp::new(&params);
        // Start at beat 4.0 = sixteenth index 16 = step_in_pattern 0 again.
        let frames = 10;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&[], &mut outputs, frames, &ctx(4.0, true));
        assert!((outputs[0][0] - 0.5).abs() < 1e-6, "beat 4.0 should land back on step 0 (value 0.75 -> CV 0.5)");
    }
}
