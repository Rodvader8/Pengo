use super::rex::{self, SLICE_BLOCK, Wsola};
use super::{PortKind, PortSpec, Smoothed, Svf, cv_to_note, sample_slot_button};
use crate::graph::{DeviceDsp, METERS, Meters, ProcessCtx, peak};
use crate::sample::{SampleCache, SampleData};
use crate::widgets;
use egui::{RichText, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// Dr. Octo Rex: 8 independent REX loops in one device, one ACTIVE loop
// selected at a time for new triggers (Reason's "loop select" concept) -
// slice detection, WSOLA time-stretch and the ROOT-1 whole-loop trigger all
// work exactly like the single-loop Dr. Rex (`rex.rs`, reused here rather
// than duplicated), just per-loop. Each loop keeps its own whole-loop
// playback/WSOLA state, so switching ACTIVE mid-stretch or mid-ring-out
// doesn't cut off whatever the previous loop was doing - only NEW triggers
// (slices or the whole-loop key) follow the switch. Slice voices remember
// which loop they came from at trigger time, so they too keep playing
// correctly through an ACTIVE change.
//
// Params:
//   0..15  per loop (loop*2): +0 sensitivity 0..1, +1 level trim 0..1
//   16     active loop (0..7)       17  root key (24..96)
//   18     pitch semitones -24..24  19  cutoff Hz
//   20     resonance 0..1           21  master level 0..1
//   22     loop length beats 1..64  23  tempo sync (0/1)
//   24..   one manual-slicing block per loop (see rex.rs): flag + positions.
//          Appended later, so older projects are padded with "off".
//
// Sample slots: 0..7 = one loop each, no round-robin alternates (a loop
// slot is a whole performance, not an alternate take of one hit).

pub const LOOPS: usize = 8;
pub const SLOTS: usize = LOOPS;
const VOICES: usize = 8;

// Rear panel: SEQ CV + SEQ GATE (see synth.rs's header comment). Triggers
// the currently-ACTIVE loop, same as a keyboard/sequencer note would.
pub const INPUTS: [PortSpec; 2] = [
    PortSpec { name: "SEQ CV", kind: PortKind::Cv },
    PortSpec { name: "SEQ GATE", kind: PortKind::Cv },
];
const CTRL_BASE: usize = LOOPS * 2;
const P_ACTIVE: usize = CTRL_BASE;
const P_ROOT: usize = CTRL_BASE + 1;
const P_PITCH: usize = CTRL_BASE + 2;
const P_CUTOFF: usize = CTRL_BASE + 3;
const P_RES: usize = CTRL_BASE + 4;
const P_LEVEL: usize = CTRL_BASE + 5;
const P_LEN: usize = CTRL_BASE + 6;
const P_SYNC: usize = CTRL_BASE + 7;
const TOTAL_PARAMS: usize = CTRL_BASE + 8;

/// First param of a loop's manual-slicing block.
const fn slice_base(i: usize) -> usize {
    TOTAL_PARAMS + i * SLICE_BLOCK
}

pub fn default_params() -> Vec<f32> {
    let mut p = Vec::with_capacity(slice_base(LOOPS));
    for _ in 0..LOOPS {
        p.extend([0.5, 1.0]); // sensitivity, level trim
    }
    p.extend([0.0, 48.0, 0.0, 16000.0, 0.1, 0.8, 16.0, 1.0]);
    for _ in 0..LOOPS {
        p.push(0.0);
        p.extend(std::iter::repeat_n(-1.0, rex::MAX_SLICES));
    }
    p
}

pub fn front_ui(
    params: &mut [f32],
    samples: &mut [Option<PathBuf>],
    cache: &mut SampleCache,
    live: &Meters,
    ui: &mut Ui,
    changes: &mut Vec<(usize, f32)>,
) -> bool {
    let mut samples_changed = false;
    let active = (params[P_ACTIVE].round() as usize).min(LOOPS - 1);

    // The active loop's slice positions (0..1) for the big screen.
    let mut marks = Vec::new();
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.vertical(|ui| {
                // Waveform + slice markers for the ACTIVE loop only - same
                // auto and manual slicing as Dr. Rex.
                let (rect, waveform_resp) =
                    ui.allocate_exact_size(egui::vec2(140.0, 44.0), egui::Sense::click());
                let painter = ui.painter();
                painter.rect_filled(rect, 2.0, crate::theme::LCD_BG);
                let mut slice_count = 0;
                if let Some(data) = samples[active].as_ref().and_then(|p| cache.get_or_load(p)) {
                    let ch = &data.channels[0];
                    let mid = rect.center().y;
                    let cols = rect.width() as usize;
                    for x in 0..cols {
                        let a = x * ch.len() / cols;
                        let b = ((x + 1) * ch.len() / cols).max(a + 1).min(ch.len());
                        let peak = ch[a..b].iter().fold(0.0f32, |m, s| m.max(s.abs()));
                        let h = peak.min(1.0) * (rect.height() / 2.0 - 2.0);
                        let px = rect.left() + x as f32;
                        painter.line_segment(
                            [egui::pos2(px, mid - h), egui::pos2(px, mid + h)],
                            egui::Stroke::new(1.0, crate::theme::LCD_TEXT),
                        );
                    }
                    let (base, sens) = (slice_base(active), params[active * 2]);
                    let block = &mut params[base..base + SLICE_BLOCK];
                    samples_changed |= rex::slice_editor(
                        ui, rect, &waveform_resp, &data, sens, block, base, &mut marks, changes,
                    );
                    slice_count = marks.len();
                } else {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "no loop",
                        egui::FontId::proportional(9.0),
                        crate::theme::TEXT_DIM,
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "LOOP {} - {slice_count} slices - keys ROOT..ROOT+{}",
                        active + 1,
                        slice_count.saturating_sub(1)
                    ))
                    .size(8.0)
                    .color(crate::theme::TEXT_DIM),
                );
                let data = samples[active].as_ref().and_then(|p| cache.get_or_load(p));
                let (base, sens) = (slice_base(active), params[active * 2]);
                let block = &mut params[base..base + SLICE_BLOCK];
                samples_changed |= rex::slice_buttons(ui, data.as_deref(), sens, block, base, changes);
            });
            ui.add_space(10.0);

            if widgets::knob(ui, &mut params[P_ROOT], 24.0..=96.0, 48.0, false, "ROOT").changed() {
                changes.push((P_ROOT, params[P_ROOT]));
            }
            if widgets::knob(ui, &mut params[P_PITCH], -24.0..=24.0, 0.0, false, "PITCH").changed() {
                changes.push((P_PITCH, params[P_PITCH]));
            }
            widgets::divider_v(ui, 62.0);
            widgets::section_label(ui, "FILT", 62.0);
            if widgets::knob(ui, &mut params[P_CUTOFF], 40.0..=16000.0, 16000.0, true, "CUTOFF").changed() {
                changes.push((P_CUTOFF, params[P_CUTOFF]));
            }
            if widgets::knob(ui, &mut params[P_RES], 0.0..=1.0, 0.1, false, "RES").changed() {
                changes.push((P_RES, params[P_RES]));
            }
            widgets::divider_v(ui, 62.0);
            widgets::section_label(ui, "LOOP", 62.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("LEN (beats)").size(8.0).color(crate::theme::TEXT_DIM));
                let mut beats = params[P_LEN].round() as u32;
                let len_changed = widgets::light_field(ui, |ui| {
                    ui.add(egui::DragValue::new(&mut beats).range(1..=64).speed(0.2))
                        .on_hover_text("Target length in beats for the active loop's whole-loop trigger (ROOT-1) when SYNC is on")
                        .changed()
                });
                if len_changed {
                    params[P_LEN] = beats as f32;
                    changes.push((P_LEN, params[P_LEN]));
                }
                let mut sync = params[P_SYNC] >= 0.5;
                if widgets::toggle_button(ui, &mut sync, "SYNC")
                    .on_hover_text("On: time-stretch the active loop's whole-loop trigger to LEN beats, pitch preserved. Off: natural length")
                    .changed()
                {
                    params[P_SYNC] = if sync { 1.0 } else { 0.0 };
                    changes.push((P_SYNC, params[P_SYNC]));
                }
            });
            widgets::divider_v(ui, 62.0);
            if widgets::knob(ui, &mut params[P_LEVEL], 0.0..=1.0, 0.8, false, "LEVEL").changed() {
                changes.push((P_LEVEL, params[P_LEVEL]));
            }
            ui.add_space(8.0);
            screen(samples[active].as_deref(), &marks, live[0], live[1 + active], cache, ui);
        });

        widgets::divider_h(ui, ui.available_width());
        ui.label(
            RichText::new("SEL picks which loop new triggers play - switching it never cuts off a loop still ringing out")
                .size(8.0)
                .color(crate::theme::TEXT_DIM),
        );
        // Scrolls internally rather than overflowing the faceplate if the
        // 8 rows ever don't fit `height_units` exactly (matches Multi
        // Sampler's zone table) - belt-and-suspenders alongside the global
        // clip-rect guard in `rack_ui.rs::device_panel`.
        egui::ScrollArea::vertical()
            .id_salt("octo_loops")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, slot) in samples.iter_mut().enumerate().take(LOOPS) {
                    ui.horizontal(|ui| {
                        let is_active = i == active;
                        let sel_fill = if is_active {
                            crate::theme::ACCENT
                        } else {
                            egui::Color32::from_rgb(176, 179, 184)
                        };
                        let sel_text = if is_active {
                            egui::Color32::BLACK
                        } else {
                            egui::Color32::from_rgb(10, 10, 12)
                        };
                        let clicked = ui
                            .add(
                                egui::Button::new(RichText::new(format!("{}", i + 1)).size(10.0).color(sel_text))
                                    .fill(sel_fill)
                                    .min_size(egui::vec2(22.0, 20.0)),
                            )
                            .on_hover_text("Make this the active loop for new triggers")
                            .clicked();
                        if clicked && !is_active {
                            params[P_ACTIVE] = i as f32;
                            changes.push((P_ACTIVE, params[P_ACTIVE]));
                        }
                        samples_changed |= sample_slot_button(ui, slot, cache, 96.0);
                        let sens_idx = i * 2;
                        if widgets::knob_small(ui, &mut params[sens_idx], 0.0..=1.0, 0.5, "SENS").changed() {
                            changes.push((sens_idx, params[sens_idx]));
                            samples_changed = true; // forces a recompile, same reason as Dr. Rex's SENS
                        }
                        let level_idx = i * 2 + 1;
                        if widgets::knob_small(ui, &mut params[level_idx], 0.0..=1.0, 1.0, "LVL").changed() {
                            changes.push((level_idx, params[level_idx]));
                        }
                        ui.add_space(8.0);
                        lane(slot.as_deref(), live[1 + i], cache, ui);
                    });
                }
            });
    });
    samples_changed
}

/// The active loop with its slices and play position, and the output meter.
fn screen(path: Option<&Path>, marks: &[f32], level: f32, pos: f32, cache: &mut SampleCache, ui: &mut Ui) {
    let Some((painter, area)) = widgets::screen_fit(ui, 160.0, 460.0, 72.0) else {
        return;
    };
    let bar = egui::Rect::from_min_max(egui::pos2(area.right() - 8.0, area.top()), area.right_bottom());
    widgets::screen_bar(&painter, bar, widgets::level_norm(level), false);
    let plot = egui::Rect::from_min_max(area.left_top(), egui::pos2(bar.left() - 6.0, area.bottom()));
    if let Some(path) = path
        && let Some(data) = cache.get_or_load(path)
    {
        widgets::screen_wave(&painter, plot, &data.channels[0]);
        for &frac in marks {
            let x = plot.left() + frac * plot.width();
            painter.vline(x, plot.y_range(), egui::Stroke::new(1.0, crate::theme::ACCENT.gamma_multiply(0.5)));
        }
        if pos > 0.0 {
            widgets::screen_playhead(&painter, plot, pos);
        }
    } else {
        widgets::screen_text(&painter, plot.center(), egui::Align2::CENTER_CENTER, "NO LOOP");
    }
}

/// One loop's strip: its waveform, lit and tracked while it plays.
fn lane(path: Option<&Path>, pos: f32, cache: &mut SampleCache, ui: &mut Ui) {
    let Some((painter, area)) = widgets::screen_fit(ui, 120.0, 620.0, 24.0) else {
        return;
    };
    if let Some(path) = path
        && let Some(data) = cache.get_or_load(path)
    {
        widgets::screen_wave(&painter, area, &data.channels[0]);
        if pos > 0.0 {
            widgets::screen_playhead(&painter, area, pos);
        }
    }
}

#[derive(Clone, Copy)]
struct OctoVoice {
    active: bool,
    loop_idx: usize,
    start: usize,
    end: usize,
    pos: f64,
    velocity: f32,
    age: u64,
    svf_l: Svf,
    svf_r: Svf,
}

impl OctoVoice {
    fn new() -> Self {
        Self {
            active: false,
            loop_idx: 0,
            start: 0,
            end: 0,
            pos: 0.0,
            velocity: 1.0,
            age: 0,
            svf_l: Svf::new(),
            svf_r: Svf::new(),
        }
    }
}

struct LoopSlot {
    sample: Option<Arc<SampleData>>,
    /// Computed once at construction (like Dr. Rex) from the sample +
    /// that loop's sensitivity param.
    slices: Vec<usize>,
    level: Smoothed,
    loop_active: bool,
    loop_pos: f64,
    loop_using_wsola: bool,
    wsola: Wsola,
    loop_scratch_l: Vec<f32>,
    loop_scratch_r: Vec<f32>,
}

impl LoopSlot {
    fn new(
        sample: Option<Arc<SampleData>>,
        sensitivity: f32,
        level: f32,
        manual: &[f32],
        sample_rate: f64,
    ) -> Self {
        let slices = sample
            .as_deref()
            .map(|s| rex::effective_slices(s, sensitivity, manual))
            .unwrap_or_else(|| vec![0]);
        Self {
            sample,
            slices,
            level: Smoothed::new(level),
            loop_active: false,
            loop_pos: 0.0,
            loop_using_wsola: false,
            wsola: Wsola::new(sample_rate, crate::graph::MAX_BLOCK),
            loop_scratch_l: vec![0.0; crate::graph::MAX_BLOCK],
            loop_scratch_r: vec![0.0; crate::graph::MAX_BLOCK],
        }
    }
}

pub struct Dsp {
    loops: [LoopSlot; LOOPS],
    params: [f32; TOTAL_PARAMS],
    voices: [OctoVoice; VOICES],
    counter: u64,
    master_level: Smoothed,
    seq_gate_on: bool,
    seq_gate_note: u8,
    peak: f32,
}

impl Dsp {
    pub fn new(params: &[f32], samples: [Option<Arc<SampleData>>; LOOPS], sample_rate: f64) -> Self {
        let mut p = [0.0; TOTAL_PARAMS];
        p[..params.len().min(TOTAL_PARAMS)].copy_from_slice(&params[..params.len().min(TOTAL_PARAMS)]);
        let mut samples = samples.into_iter();
        let loops = std::array::from_fn(|i| {
            let manual = params.get(slice_base(i)..slice_base(i) + SLICE_BLOCK).unwrap_or(&[]);
            LoopSlot::new(samples.next().flatten(), p[i * 2], p[i * 2 + 1], manual, sample_rate)
        });
        Self {
            loops,
            params: p,
            voices: [OctoVoice::new(); VOICES],
            counter: 0,
            master_level: Smoothed::new(p[P_LEVEL]),
            seq_gate_on: false,
            seq_gate_note: 0,
            peak: 0.0,
        }
    }

    fn active_loop(&self) -> usize {
        (self.params[P_ACTIVE].round() as usize).min(LOOPS - 1)
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        m[0] = self.peak;
        for (i, (slot, out)) in self.loops.iter().zip(&mut m[1..]).enumerate() {
            let Some(sample) = &slot.sample else {
                continue;
            };
            let pos = if slot.loop_active {
                Some(if slot.loop_using_wsola { slot.wsola.position() } else { slot.loop_pos })
            } else {
                let slices = self.voices.iter().filter(|v| v.active && v.loop_idx == i);
                slices.max_by_key(|v| v.age).map(|v| v.pos)
            };
            if let Some(pos) = pos {
                *out = (pos / sample.frames().max(1) as f64).min(1.0) as f32;
            }
        }
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(slot) = self.params.get_mut(index) else {
            return;
        };
        *slot = value;
        if index < CTRL_BASE {
            if index % 2 == 1 {
                self.loops[index / 2].level.target = value;
            }
            // Sensitivity (index%2==0) intentionally inert here - like Dr.
            // Rex, it only takes effect via a full recompile (front_ui
            // forces samples_changed=true), so `slices` stays a stable,
            // non-realtime-computed structure.
        } else if index == P_LEVEL {
            self.master_level.target = value;
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        let active = self.active_loop();
        let root = self.params[P_ROOT].round() as i32;
        let n = note as i32;
        if n == root - 1 {
            let slot = &mut self.loops[active];
            if slot.sample.is_none() {
                return;
            }
            slot.loop_active = true;
            slot.loop_pos = 0.0;
            slot.loop_using_wsola = self.params[P_SYNC] >= 0.5;
            if slot.loop_using_wsola {
                slot.wsola.reset();
            }
            return;
        }
        let slot = &self.loops[active];
        let Some(sample) = &slot.sample else {
            return;
        };
        let slice_idx = n - root;
        if slice_idx < 0 || slice_idx as usize >= slot.slices.len() {
            return;
        }
        let idx = slice_idx as usize;
        let start = slot.slices[idx];
        let end = slot.slices.get(idx + 1).copied().unwrap_or(sample.frames());

        self.counter += 1;
        let voice = if let Some(v) = self.voices.iter_mut().find(|v| !v.active) {
            v
        } else {
            self.voices.iter_mut().min_by_key(|v| v.age).unwrap()
        };
        voice.active = true;
        voice.loop_idx = active;
        voice.start = start;
        voice.end = end.max(start + 1);
        voice.pos = start as f64;
        voice.velocity = velocity.clamp(0.0, 1.0);
        voice.age = self.counter;
        voice.svf_l = Svf::new();
        voice.svf_r = Svf::new();
    }

    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    ) {
        if inputs.len() >= 2 {
            for (&cv, &gate) in inputs[0][..frames].iter().zip(inputs[1][..frames].iter()) {
                let gate_on = gate >= 0.5;
                if gate_on && !self.seq_gate_on {
                    let note = cv_to_note(cv);
                    self.seq_gate_note = note;
                    self.note_on(note, gate.clamp(0.0, 1.0));
                } else if !gate_on && self.seq_gate_on {
                    self.note_off(self.seq_gate_note);
                }
                self.seq_gate_on = gate_on;
            }
        }

        let sr = ctx.sample_rate;
        let pitch = self.params[P_PITCH];
        let cutoff = self.params[P_CUTOFF];
        let res = self.params[P_RES];
        let len_beats = self.params[P_LEN];
        let (left, right) = outputs.split_at_mut(1);
        left[0][..frames].fill(0.0);
        right[0][..frames].fill(0.0);
        let filter_open = cutoff >= 15900.0 && res <= 0.02;
        let rate_pitch = 2f64.powf(pitch as f64 / 12.0);

        // Slice voices: each remembers which loop it came from, so an
        // ACTIVE change never disturbs a voice already in flight.
        let loops = &mut self.loops;
        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let slot = &mut loops[v.loop_idx];
            let level = slot.level.next(sr);
            let Some(sample) = &slot.sample else {
                v.active = false;
                continue;
            };
            let stereo = sample.channels.len() > 1;
            let rate = rate_pitch * sample.sample_rate / sr;
            let fade = (0.003 * sample.sample_rate).max(1.0);
            let end = v.end as f64;
            for i in 0..frames {
                if v.pos >= end {
                    v.active = false;
                    break;
                }
                let from_start = v.pos - v.start as f64;
                let from_end = end - v.pos;
                let env = (from_start / fade).min(from_end / fade).clamp(0.0, 1.0) as f32
                    * v.velocity
                    * level;
                let mut l = sample.interp(0, v.pos) * env;
                let mut r = if stereo { sample.interp(1, v.pos) * env } else { l };
                if !filter_open {
                    l = v.svf_l.lowpass(l, cutoff as f64, res, sr);
                    r = v.svf_r.lowpass(r, cutoff as f64, res, sr);
                }
                left[0][i] += l;
                right[0][i] += r;
                v.pos += rate;
            }
        }

        // Whole-loop voices: every loop with an in-flight trigger renders,
        // independent of which loop is currently ACTIVE for new triggers.
        for slot in self.loops.iter_mut() {
            if !slot.loop_active {
                continue;
            }
            let Some(sample) = slot.sample.as_deref() else {
                slot.loop_active = false;
                continue;
            };
            let stereo = sample.channels.len() > 1;
            if slot.loop_using_wsola {
                let target_seconds = (len_beats as f64 * 60.0 / ctx.tempo_bpm.max(1.0)).max(0.05);
                let natural_seconds = sample.frames() as f64 / sample.sample_rate;
                let speed = (natural_seconds / target_seconds).max(0.01);
                slot.wsola.fill(sample, speed, frames, 64);
                let got = slot.wsola.drain(&mut slot.loop_scratch_l, &mut slot.loop_scratch_r, 0, frames);
                for i in 0..got {
                    let level = slot.level.next(sr);
                    left[0][i] += slot.loop_scratch_l[i] * level;
                    right[0][i] += slot.loop_scratch_r[i] * level;
                }
                if got < frames && slot.wsola.done() {
                    slot.loop_active = false;
                }
            } else {
                let end = sample.frames() as f64;
                for i in 0..frames {
                    let level = slot.level.next(sr);
                    if slot.loop_pos >= end {
                        slot.loop_active = false;
                        break;
                    }
                    let l = sample.interp(0, slot.loop_pos) * level;
                    let r = if stereo { sample.interp(1, slot.loop_pos) * level } else { l };
                    left[0][i] += l;
                    right[0][i] += r;
                    slot.loop_pos += 1.0;
                }
            }
        }

        for i in 0..frames {
            let level = self.master_level.next(sr) * 0.7;
            left[0][i] *= level;
            right[0][i] *= level;
        }
        self.peak = peak(&left[0][..frames]).max(peak(&right[0][..frames]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(v: f32, frames: usize) -> Option<Arc<SampleData>> {
        Some(Arc::new(SampleData {
            sample_rate: 44100.0,
            channels: vec![vec![v; frames]],
        }))
    }

    fn dsp_with(loop0: Option<Arc<SampleData>>, loop1: Option<Arc<SampleData>>) -> Dsp {
        let mut samples: [Option<Arc<SampleData>>; LOOPS] = std::array::from_fn(|_| None);
        samples[0] = loop0;
        samples[1] = loop1;
        Dsp::new(&default_params(), samples, 44100.0)
    }

    #[test]
    fn manual_slices_belong_to_their_own_loop() {
        let samples = std::array::from_fn(|i| if i < 2 { tone(0.5, 1000) } else { None });
        let mut params = default_params();
        let base = slice_base(1);
        params[base] = 1.0;
        params[base + 1] = 0.5;
        params[base + 2] = 0.25;
        let dsp = Dsp::new(&params, samples, 44100.0);
        assert_eq!(dsp.loops[1].slices, vec![250, 500]);
        assert_eq!(dsp.loops[0].slices, dsp_with(tone(0.5, 1000), None).loops[0].slices);
    }

    #[test]
    fn a_project_saved_before_manual_slicing_still_loads() {
        let samples = std::array::from_fn(|i| if i == 0 { tone(0.5, 1000) } else { None });
        let dsp = Dsp::new(&default_params()[..TOTAL_PARAMS], samples, 44100.0);
        assert_eq!(dsp.loops[0].slices, dsp_with(tone(0.5, 1000), None).loops[0].slices);
    }

    #[test]
    fn note_on_root_plays_a_slice_of_the_active_loop_only() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        // Loop 0 is active by default; root = 48.
        dsp.note_on(48, 1.0);
        assert!(dsp.voices.iter().any(|v| v.active && v.loop_idx == 0));

        // Switch active to loop 1 and trigger again.
        dsp.set_param(P_ACTIVE, 1.0);
        dsp.note_on(48, 1.0);
        assert!(dsp.voices.iter().any(|v| v.active && v.loop_idx == 1));
    }

    #[test]
    fn switching_active_loop_does_not_kill_an_in_flight_voice() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        dsp.note_on(48, 1.0); // slice voice on loop 0
        dsp.set_param(P_ACTIVE, 1.0);
        // The loop-0 voice must still be active and still tagged loop 0.
        assert!(dsp.voices.iter().any(|v| v.active && v.loop_idx == 0));
    }

    #[test]
    fn whole_loop_trigger_is_per_loop_independent() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        dsp.note_on(47, 1.0); // ROOT-1 on active loop 0
        assert!(dsp.loops[0].loop_active);
        assert!(!dsp.loops[1].loop_active);

        dsp.set_param(P_ACTIVE, 1.0);
        dsp.note_on(47, 1.0); // ROOT-1 on now-active loop 1
        assert!(dsp.loops[0].loop_active, "loop 0's whole-loop voice keeps ringing");
        assert!(dsp.loops[1].loop_active);
    }

    #[test]
    fn note_on_with_no_sample_in_active_loop_does_nothing() {
        let mut dsp = dsp_with(None, tone(0.5, 4096));
        dsp.note_on(48, 1.0);
        assert!(dsp.voices.iter().all(|v| !v.active));
    }

    fn ctx(sr: f64, tempo: f64) -> ProcessCtx {
        ProcessCtx {
            sample_rate: sr,
            tempo_bpm: tempo,
            playing: true,
            start_beats: 0.0,
        }
    }

    fn any_nonzero(buf: &[f32]) -> bool {
        buf.iter().any(|&s| s.abs() > 1e-6)
    }

    fn render(dsp: &mut Dsp) -> Vec<f32> {
        let mut outputs = vec![vec![0.0f32; 512], vec![0.0f32; 512]];
        dsp.process(&[], &mut outputs, 512, &ctx(44100.0, 120.0));
        outputs[0].clone()
    }

    #[test]
    fn note_on_produces_audible_output_on_the_active_loop() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        dsp.note_on(48, 1.0); // slice 0 of active loop 0
        assert!(any_nonzero(&render(&mut dsp)), "slice trigger produced no audio");
    }

    #[test]
    fn switching_active_loop_mid_flight_still_produces_audio_for_the_original_voice() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        dsp.note_on(48, 1.0); // slice voice on loop 0
        dsp.set_param(P_ACTIVE, 1.0); // switch active before the voice finishes
        assert!(
            any_nonzero(&render(&mut dsp)),
            "switching ACTIVE must not silence a voice already in flight"
        );
    }

    #[test]
    fn whole_loop_sync_trigger_produces_audio() {
        let mut dsp = dsp_with(tone(0.5, 4096), None);
        dsp.set_param(P_SYNC, 1.0);
        dsp.note_on(47, 1.0); // ROOT-1 on active loop 0
        assert!(any_nonzero(&render(&mut dsp)), "whole-loop SYNC trigger produced no audio");
    }

    #[test]
    fn a_seq_gate_rising_edge_plays_a_slice_of_the_active_loop() {
        let mut dsp = dsp_with(tone(0.5, 4096), tone(0.5, 4096));
        let frames = 512;
        // cv_to_note(-0.2) == 48 == ROOT == slice 0 of the active loop.
        let mut inputs = vec![vec![-0.2f32; frames], vec![0.0f32; frames]];
        inputs[1][10] = 1.0;
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&inputs, &mut outputs, frames, &ctx(44100.0, 120.0));
        assert_eq!(cv_to_note(-0.2), 48);
        assert!(dsp.voices.iter().any(|v| v.active && v.loop_idx == 0), "SEQ GATE rising edge should have triggered a slice on loop 0");
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    struct Panel {
        params: Vec<f32>,
        samples: [Option<PathBuf>; LOOPS],
        cache: SampleCache,
        recompiles: usize,
    }

    fn click(h: &mut Harness<'_, Panel>, pos: egui::Pos2, button: egui::PointerButton) {
        h.hover_at(pos);
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() });
        }
        h.run_steps(2);
    }

    /// Set `PENGO_SHOTS=<dir>` to also save the panel as a PNG.
    #[test]
    fn slices_are_added_and_removed_on_the_waveform() {
        let wav = std::env::temp_dir().join(format!("pengo-octo-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
        for i in 0..44100i32 {
            writer.write_sample(if i % 11025 < 2000 { 20000i16 } else { 0 }).unwrap();
        }
        writer.finalize().unwrap();

        let mut samples: [Option<PathBuf>; LOOPS] = Default::default();
        samples[0] = Some(wav.clone());
        let panel = Panel { params: default_params(), samples, cache: Default::default(), recompiles: 0 };
        let mut h = Harness::builder().with_size(egui::vec2(1000.0, 340.0)).wgpu().build_ui_state(
            |ui, p: &mut Panel| {
                crate::theme::apply(ui.ctx());
                let mut changes = Vec::new();
                let live: Meters = Default::default();
                if front_ui(&mut p.params, &mut p.samples, &mut p.cache, &live, ui, &mut changes) {
                    p.recompiles += 1;
                }
            },
            panel,
        );
        h.run_steps(3);

        let manual = |h: &Harness<'_, Panel>| {
            let base = slice_base(0);
            h.state().params[base + 1..base + SLICE_BLOCK].iter().filter(|&&f| f >= 0.0).count()
        };
        // MANUAL starts from the detected slices.
        h.get_by_label("MANUAL").click();
        h.run_steps(3);
        let detected = manual(&h);
        assert!(detected > 1, "seeded {detected} slices");

        // The waveform is the 140x44 box just above the slice count label.
        let label = h.get_by_label_contains("slices - keys").rect();
        let pos = egui::pos2(label.left() + 100.0, label.top() - 25.0);
        click(&mut h, pos, egui::PointerButton::Primary);
        assert_eq!(manual(&h), detected + 1, "a click adds a slice");
        if let Ok(dir) = std::env::var("PENGO_SHOTS") {
            h.render().unwrap().save(std::path::Path::new(&dir).join("octo_slicing.png")).unwrap();
        }
        click(&mut h, pos, egui::PointerButton::Secondary);
        assert_eq!(manual(&h), detected, "a right-click removes it");
        assert!(h.state().recompiles >= 3, "edits reach the engine");
        let _ = std::fs::remove_file(wav);
    }
}
