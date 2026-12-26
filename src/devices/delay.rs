use super::{Smoothed, Svf};
use crate::graph::{DeviceDsp, METERS, Meters, ProcessCtx, peak};
use crate::widgets;
use egui::Ui;

// Digital Delay: stereo delay with interpolated read (smooth time changes).
// Params: 0 time ms, 1 feedback 0..0.9, 2 dry/wet 0..1, 3 ping-pong 0/1,
// 4 tempo sync 0/1, 5 sync division (index into seq_ui::GRID_OPTIONS,
// stored as a float like Drum Sampler's resolution param), 6 tone/feedback
// lowpass Hz 200..16000. Items 3-6 appended after the original 3 (format-
// stability: never insert in the middle) with defaults that reproduce the
// pre-item-41 sound exactly - ping-pong off, sync off (so raw TIME still
// applies), tone 16000 (fully open, no coloration on repeats).

const MAX_SECONDS: f64 = 2.0;

pub fn default_params() -> Vec<f32> {
    vec![300.0, 0.35, 0.3, 0.0, 0.0, 1.0, 16000.0]
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal_centered(|ui| {
        // Flat calls only, matching reverb.rs's proven layout - a nested
        // `ui.vertical`/`ui.add_enabled_ui` here previously caused the
        // whole row to misbehave (overlapping the next device's panel);
        // simpler is also more robust, and TIME being merely inert while
        // SYNC is on (rather than visually disabled) matches how Dr. Rex's
        // LEN knob already behaves when its own SYNC is off.
        if widgets::knob(ui, &mut params[0], 20.0..=1000.0, 300.0, true, "TIME").changed() {
            changes.push((0, params[0]));
        }
        if widgets::knob(ui, &mut params[1], 0.0..=0.9, 0.35, false, "FEEDB").changed() {
            changes.push((1, params[1]));
        }
        if widgets::knob(ui, &mut params[2], 0.0..=1.0, 0.3, false, "WET").changed() {
            changes.push((2, params[2]));
        }
        widgets::divider_v(ui, 62.0);
        widgets::section_label(ui, "SYNC", 62.0);
        let mut sync = params[4] >= 0.5;
        if widgets::toggle_button(ui, &mut sync, "SYNC").changed() {
            params[4] = if sync { 1.0 } else { 0.0 };
            changes.push((4, params[4]));
        }
        let mut div = params[5].round() as usize;
        egui::ComboBox::from_id_salt("delay_sync_div")
            .selected_text(crate::seq_ui::GRID_OPTIONS[div.min(crate::seq_ui::GRID_OPTIONS.len() - 1)].0)
            .width(56.0)
            .show_ui(ui, |ui| {
                for (i, (label, _)) in crate::seq_ui::GRID_OPTIONS.iter().enumerate() {
                    ui.selectable_value(&mut div, i, *label);
                }
            });
        if div != params[5].round() as usize {
            params[5] = div as f32;
            changes.push((5, params[5]));
        }
        let mut ping_pong = params[3] >= 0.5;
        if widgets::toggle_button(ui, &mut ping_pong, "PING-PONG").changed() {
            params[3] = if ping_pong { 1.0 } else { 0.0 };
            changes.push((3, params[3]));
        }
        widgets::divider_v(ui, 62.0);
        if widgets::knob(ui, &mut params[6], 200.0..=16000.0, 16000.0, true, "TONE").changed() {
            changes.push((6, params[6]));
        }
        ui.add_space(8.0);
        screen(params, live, ui);
    });
}

/// The repeats laid out over a two second window, with the output meter.
/// Ping-pong draws them alternately above and below the centre line.
fn screen(params: &[f32], live: &Meters, ui: &mut Ui) {
    let Some((painter, area)) = widgets::screen_fit(ui, 140.0, 420.0, 108.0) else {
        return;
    };
    let bar = egui::Rect::from_min_max(egui::pos2(area.right() - 8.0, area.top()), area.right_bottom());
    widgets::screen_bar(&painter, bar, widgets::level_norm(live[0]), false);
    let plot = egui::Rect::from_min_max(
        egui::pos2(area.left(), area.top() + 14.0),
        egui::pos2(bar.left() - 6.0, area.bottom()),
    );
    // The engine reports the real time, which differs from TIME when synced.
    let time_ms = if live[1] > 0.0 { live[1] } else { params[0] };
    let ping_pong = params[3] >= 0.5;
    let base = if ping_pong { plot.center().y } else { plot.bottom() };
    let reach = if ping_pong { plot.height() / 2.0 } else { plot.height() };
    painter.hline(plot.x_range(), base, egui::Stroke::new(1.0, crate::theme::LCD_TEXT.gamma_multiply(0.25)));
    let mut amp = params[2];
    let mut repeats = 0;
    for n in 1..100 {
        let t = n as f32 * time_ms / 2000.0;
        if t > 1.0 || amp < 0.01 {
            break;
        }
        let up = !ping_pong || n % 2 == 1;
        let h = amp.sqrt() * reach * if up { -1.0 } else { 1.0 };
        let x = plot.left() + t * (plot.width() - 2.0);
        widgets::screen_trace(&painter, vec![egui::pos2(x, base), egui::pos2(x, base + h)], crate::theme::LCD_TEXT);
        amp *= params[1];
        repeats += 1;
    }
    painter.vline(plot.left() + 1.0, plot.y_range(), egui::Stroke::new(2.0, crate::theme::ACCENT));
    let text = format!("{time_ms:.0} ms  x{repeats}");
    widgets::screen_text(&painter, area.left_top(), egui::Align2::LEFT_TOP, &text);
}

pub struct Dsp {
    buffers: [Vec<f32>; 2],
    write: usize,
    time_ms: Smoothed,
    feedback: Smoothed,
    wet: Smoothed,
    ping_pong: bool,
    sync: bool,
    sync_div: f64,
    tone: Smoothed,
    tone_filters: [Svf; 2],
    peak: f32,
    current_ms: f32,
}

impl Dsp {
    pub fn new(params: &[f32], sample_rate: f64) -> Self {
        let len = (MAX_SECONDS * sample_rate) as usize + 4;
        let div_idx = params.get(5).map(|v| v.round() as usize).unwrap_or(1);
        Self {
            buffers: [vec![0.0; len], vec![0.0; len]],
            write: 0,
            time_ms: Smoothed::new(params[0]),
            feedback: Smoothed::new(params[1]),
            wet: Smoothed::new(params[2]),
            ping_pong: params.get(3).is_some_and(|&v| v >= 0.5),
            sync: params.get(4).is_some_and(|&v| v >= 0.5),
            sync_div: crate::seq_ui::GRID_OPTIONS
                .get(div_idx)
                .map(|&(_, div)| div)
                .unwrap_or(0.5),
            tone: Smoothed::new(params.get(6).copied().unwrap_or(16000.0)),
            tone_filters: [Svf::new(), Svf::new()],
            peak: 0.0,
            current_ms: 0.0,
        }
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        m[0] = self.peak;
        m[1] = self.current_ms;
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.time_ms.target = value,
            1 => self.feedback.target = value,
            2 => self.wet.target = value,
            3 => self.ping_pong = value >= 0.5,
            4 => self.sync = value >= 0.5,
            5 => {
                self.sync_div = crate::seq_ui::GRID_OPTIONS
                    .get(value.round() as usize)
                    .map(|&(_, div)| div)
                    .unwrap_or(0.5);
            }
            6 => self.tone.target = value,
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
            let time_ms = if self.sync {
                self.sync_div * 60_000.0 / ctx.tempo_bpm.max(1.0)
            } else {
                self.time_ms.next(ctx.sample_rate) as f64
            };
            let delay_samples = (time_ms / 1000.0 * ctx.sample_rate).clamp(1.0, (len - 2) as f64);
            let feedback = self.feedback.next(ctx.sample_rate);
            let wet = self.wet.next(ctx.sample_rate);
            let tone = self.tone.next(ctx.sample_rate);
            let tone_open = tone >= 15900.0;

            let read_pos = self.write as f64 + len as f64 - delay_samples;
            let read_i = read_pos.floor() as usize % len;
            let frac = (read_pos - read_pos.floor()) as f32;

            let mut delayed = [0.0f32; 2];
            for (ch, d) in delayed.iter_mut().enumerate() {
                let buf = &self.buffers[ch];
                let a = buf[read_i];
                let b = buf[(read_i + 1) % len];
                *d = a + (b - a) * frac;
            }
            for ch in 0..2 {
                let dry = inputs[ch][i];
                // Ping-pong crosses the FEEDBACK path only (what gets
                // written back for the next repeat) - the wet output below
                // still reads each channel's own tap, so the very first
                // repeat sounds normal and only later repeats bounce.
                let fed_from = if self.ping_pong { delayed[1 - ch] } else { delayed[ch] };
                let fed_back = if tone_open {
                    fed_from
                } else {
                    self.tone_filters[ch].lowpass(fed_from, tone as f64, 0.1, ctx.sample_rate)
                };
                self.buffers[ch][self.write] = dry + fed_back * feedback;
                outputs[ch][i] = dry * (1.0 - wet) + delayed[ch] * wet;
            }
            self.write = (self.write + 1) % len;
            self.current_ms = time_ms as f32;
        }
        self.peak = peak(&outputs[0][..frames]).max(peak(&outputs[1][..frames]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::ProcessCtx;

    fn ctx(tempo_bpm: f64) -> ProcessCtx {
        ProcessCtx { sample_rate: 44100.0, tempo_bpm, playing: true, start_beats: 0.0 }
    }

    fn impulse_left_only(dsp: &mut Dsp, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut inputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        inputs[0][0] = 1.0;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&inputs, &mut outputs, frames, &ctx(120.0));
        (outputs[0].clone(), outputs[1].clone())
    }

    #[test]
    fn ping_pong_off_a_channel_with_no_input_stays_silent() {
        let mut params = default_params();
        params[0] = 50.0; // short delay so repeats show up in the test window
        params[1] = 0.6; // feedback, for multiple repeats
        params[2] = 1.0; // fully wet
        let mut dsp = Dsp::new(&params, 44100.0);
        let (l, r) = impulse_left_only(&mut dsp, 7000);
        assert!(r.iter().all(|&s| s.abs() < 1e-6), "right channel had no input and ping-pong is off - must stay silent");
        assert!(l.iter().any(|&s| s.abs() > 1e-6), "left channel should show delayed repeats");
    }

    #[test]
    fn ping_pong_on_crosses_the_second_repeat_into_the_other_channel() {
        let mut params = default_params();
        params[0] = 50.0;
        params[1] = 0.6;
        params[2] = 1.0;
        params[3] = 1.0; // ping-pong on
        let mut dsp = Dsp::new(&params, 44100.0);
        let (l, r) = impulse_left_only(&mut dsp, 7000);
        assert!(l.iter().any(|&s| s.abs() > 1e-6), "first repeat should still land on the fed channel");
        assert!(r.iter().any(|&s| s.abs() > 1e-6), "ping-pong should cross the fed-back repeat into the other channel");
    }

    #[test]
    fn sync_computes_delay_time_from_tempo_and_division() {
        let mut params = default_params();
        params[1] = 0.0; // no feedback - one clean echo, easy to locate
        params[2] = 1.0; // fully wet
        params[4] = 1.0; // sync on
        params[5] = 0.0; // GRID_OPTIONS[0] = "1/4" = 1.0 beat
        let mut dsp = Dsp::new(&params, 44100.0);
        let frames = 23_000;
        let mut inputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        inputs[0][0] = 1.0;
        inputs[1][0] = 1.0;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&inputs, &mut outputs, frames, &ctx(120.0));
        // A quarter note at 120 BPM is 500ms = 22050 samples.
        let expected = 22_050;
        assert!(
            outputs[0][..expected - 200].iter().all(|&s| s.abs() < 1e-6),
            "synced echo arrived earlier than the tempo/division implies"
        );
        assert!(
            outputs[0][expected - 50..expected + 200].iter().any(|&s| s.abs() > 1e-6),
            "synced echo didn't arrive near the expected time"
        );
    }
}
