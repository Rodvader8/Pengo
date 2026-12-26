use super::{Noise, PortKind, PortSpec, note_to_cv};
use crate::graph::{DeviceDsp, METERS, Meters, NoteEvent, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Arpeggiator: Pengo's first Player. It takes notes straight from the keyboard
// or its own sequencer track (polyphonically, via note_on/note_off), then plays
// them one at a time out of CV OUT / GATE OUT into an instrument's SEQ CV /
// SEQ GATE inputs. NOTES OUT carries the same pattern as whole notes, for
// chaining into another Player. Follows the transport's beat grid while playing and runs on
// its own clock at the song tempo while stopped.
//
// Params: 0 mode (see MODES), 1 rate (see RATES), 2 octaves (1..4),
// 3 gate length (0.05..0.95 of a step - never 1.0, the gate has to drop for
// the next note to retrigger), 4 hold (0/1).

const MODE: usize = 0;
const RATE: usize = 1;
const OCTAVES: usize = 2;
const GATE_LEN: usize = 3;
const HOLD: usize = 4;
const PARAMS: usize = 5;

const MODES: [&str; 5] = ["UP", "DOWN", "UP/DN", "PLAYED", "RANDOM"];
/// Label and step length in beats.
const RATES: [(&str, f64); 6] = [
    ("1/4", 1.0),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];
const MAX_NOTES: usize = 128;

pub static OUTPUTS: [PortSpec; 3] = [
    PortSpec { name: "CV OUT", kind: PortKind::Cv },
    PortSpec { name: "GATE OUT", kind: PortKind::Cv },
    PortSpec { name: "NOTES OUT", kind: PortKind::Cv },
];

pub fn default_params() -> Vec<f32> {
    vec![0.0, 3.0, 1.0, 0.5, 0.0]
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            selector(ui, params, changes, MODE, "MODE", &MODES);
            selector(ui, params, changes, RATE, "RATE", &RATES.map(|r| r.0));
            selector(ui, params, changes, OCTAVES, "OCT", &["1", "2", "3", "4"]);
        });
        ui.add_space(8.0);
        let mut gate = params[GATE_LEN];
        if widgets::knob(ui, &mut gate, 0.05..=0.95, 0.5, false, "GATE").changed() {
            params[GATE_LEN] = gate;
            changes.push((GATE_LEN, gate));
        }
        let mut hold = params[HOLD] >= 0.5;
        if widgets::toggle_button(ui, &mut hold, "HOLD")
            .on_hover_text("Keep arpeggiating after the keys are released")
            .changed()
        {
            params[HOLD] = f32::from(u8::from(hold));
            changes.push((HOLD, params[HOLD]));
        }
        ui.add_space(8.0);
        screen(live, ui);
    });
}

/// One row of choices. OCT is stored as 1..4, the others as the list index.
fn selector(
    ui: &mut Ui,
    params: &mut [f32],
    changes: &mut Vec<(usize, f32)>,
    index: usize,
    label: &str,
    options: &[&str],
) {
    let base = if index == OCTAVES { 1 } else { 0 };
    ui.horizontal(|ui| {
        ui.add_sized([32.0, 14.0], egui::Label::new(egui::RichText::new(label).size(9.0).color(crate::theme::TEXT_DIM)));
        for (i, option) in options.iter().enumerate() {
            let value = (i + base) as f32;
            let mut on = params[index].round() == value;
            if widgets::toggle_button(ui, &mut on, option).clicked() {
                params[index] = value;
                changes.push((index, value));
            }
        }
    });
}

/// The note being sent and where it sits in the pattern.
fn screen(live: &Meters, ui: &mut Ui) {
    let height = ui.available_height().min(96.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 110.0, 300.0, height) else {
        return;
    };
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let length = live[2] as usize;
    let text = match (live[0] as usize).checked_sub(1) {
        Some(note) => format!("{}{}  {}/{}", NAMES[note % 12], note as i32 / 12 - 1, live[1] as usize, length),
        None => "PLAY A CHORD".to_string(),
    };
    widgets::screen_text(&painter, area.left_top(), egui::Align2::LEFT_TOP, &text);
    // One block per step of the pattern, the current one lit.
    let width = area.width() / length.max(1) as f32;
    for step in 0..length {
        let min = egui::pos2(area.left() + step as f32 * width, area.top() + 18.0);
        let block = egui::Rect::from_min_max(min, egui::pos2(min.x + (width - 2.0).max(1.0), area.bottom()));
        let lit = step + 1 == live[1] as usize;
        let color = if lit { crate::theme::LCD_TEXT } else { crate::theme::LCD_TEXT.linear_multiply(0.18) };
        painter.rect_filled(block, 1.0, color);
    }
}

pub struct Dsp {
    params: [f32; PARAMS],
    /// Keys physically down, in the order they were played.
    down: Vec<(u8, f32)>,
    /// What HOLD keeps playing: the last chord pressed.
    held: Vec<(u8, f32)>,
    noise: Noise,
    /// Beat clock used while the transport is stopped.
    free_beats: f64,
    last_step: Option<i64>,
    was_playing: bool,
    /// Position in the pattern of the next step.
    position: usize,
    /// (note, velocity) being sent.
    current: Option<(u8, f32)>,
    /// Note currently on at NOTES OUT, and what is waiting to be collected.
    sounding: Option<u8>,
    pending: Vec<NoteEvent>,
    shown: (usize, usize),
}

impl Dsp {
    pub fn new(params: &[f32]) -> Self {
        let defaults = default_params();
        let mut p = [0.0; PARAMS];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = params.get(i).copied().unwrap_or(defaults[i]);
        }
        Self {
            params: p,
            down: Vec::with_capacity(MAX_NOTES),
            held: Vec::with_capacity(MAX_NOTES),
            noise: Noise::new(),
            free_beats: 0.0,
            last_step: None,
            was_playing: false,
            position: 0,
            current: None,
            sounding: None,
            pending: Vec::with_capacity(1024),
            shown: (0, 0),
        }
    }

    fn pool(&self) -> &[(u8, f32)] {
        if self.params[HOLD] >= 0.5 { &self.held } else { &self.down }
    }

    /// Pick the next note of the pattern, or None with nothing to play.
    fn advance(&mut self) {
        let mut notes = [(0u8, 0.0f32); MAX_NOTES];
        let n = self.pool().len();
        if n == 0 {
            self.current = None;
            self.position = 0;
            return;
        }
        notes[..n].copy_from_slice(self.pool());
        let mode = self.params[MODE].round() as usize;
        if mode != 3 {
            notes[..n].sort_unstable_by_key(|k| k.0);
        }
        let length = n * (self.params[OCTAVES].round() as usize).clamp(1, 4);
        let cycle = if mode == 2 && length > 1 { 2 * length - 2 } else { length };
        let step = self.position % cycle;
        self.position = step + 1;
        let index = match mode {
            1 => length - 1 - step,
            2 if step >= length => cycle - step,
            4 => (((self.noise.next() * 0.5 + 0.5) * length as f32) as usize).min(length - 1),
            _ => step,
        };
        let (key, velocity) = notes[index % n];
        // Octaves that run off the top of the keyboard stay an octave down.
        let mut note = key as usize + 12 * (index / n);
        while note > 127 {
            note -= 12;
        }
        self.current = Some((note as u8, velocity));
        self.shown = (index + 1, length);
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        if let Some((note, _)) = self.current {
            m[0] = note as f32 + 1.0;
            m[1] = self.shown.0 as f32;
            m[2] = self.shown.1 as f32;
        }
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if index < PARAMS {
            self.params[index] = value;
            // HOLD switched on picks up whatever is already down.
            if index == HOLD && value >= 0.5 {
                self.held.clear();
                self.held.extend_from_slice(&self.down);
            }
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        if self.down.is_empty() {
            // A fresh chord replaces the held one and starts from the top.
            self.held.clear();
            self.position = 0;
            if !self.was_playing {
                self.free_beats = 0.0;
                self.last_step = None;
            }
        }
        for list in [&mut self.down, &mut self.held] {
            if list.len() < MAX_NOTES && !list.iter().any(|k| k.0 == note) {
                list.push((note, velocity));
            }
        }
    }

    fn note_off(&mut self, note: u8) {
        self.down.retain(|k| k.0 != note);
    }

    fn all_notes_off(&mut self) {
        self.down.clear();
        self.held.clear();
        self.current = None;
    }

    fn take_notes(&mut self, out: &mut Vec<NoteEvent>) {
        out.append(&mut self.pending);
    }

    fn process(&mut self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: usize, ctx: &ProcessCtx) {
        let (cv_out, gate_out) = outputs.split_at_mut(1);
        if ctx.playing != self.was_playing {
            self.was_playing = ctx.playing;
            self.free_beats = 0.0;
            self.last_step = None;
            self.position = 0;
        }
        let beats_per_sample = ctx.tempo_bpm / 60.0 / ctx.sample_rate;
        let step_beats = RATES[(self.params[RATE].round() as usize).min(RATES.len() - 1)].1;
        let gate_len = f64::from(self.params[GATE_LEN].clamp(0.05, 0.95));
        let origin = if ctx.playing { ctx.start_beats } else { self.free_beats };
        for i in 0..frames {
            // The tiny nudge stops rounding from landing a hair before a step.
            let position = (origin + i as f64 * beats_per_sample) / step_beats + 1e-9;
            let step = position.floor() as i64;
            let phase = position - step as f64;
            let new_step = self.last_step != Some(step);
            // A chord that lands just after a step boundary still gets that step.
            let late = self.current.is_none() && phase < gate_len * 0.5;
            if new_step || late {
                self.last_step = Some(step);
                self.advance();
            }
            if self.pool().is_empty() {
                self.current = None;
            }
            let (cv, gate) = match self.current {
                Some((note, velocity)) => (note_to_cv(note), if phase < gate_len { velocity } else { 0.0 }),
                None => (0.0, 0.0),
            };
            cv_out[0][i] = cv;
            gate_out[0][i] = gate;
            let note = self.current.filter(|_| gate > 0.0);
            if note.map(|n| n.0) != self.sounding && self.pending.len() + 2 <= self.pending.capacity() {
                if let Some(old) = self.sounding {
                    self.pending.push(NoteEvent { note: old, velocity: 0.0, on: false });
                }
                if let Some((note, velocity)) = note {
                    self.pending.push(NoteEvent { note, velocity, on: true });
                }
                self.sounding = note.map(|n| n.0);
            }
        }
        if !ctx.playing {
            self.free_beats += frames as f64 * beats_per_sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::cv_to_note;

    // At 120 BPM and 48 kHz a 1/16 step is 6000 samples.
    const STEP: usize = 6000;

    fn run(dsp: &mut Dsp, frames: usize, playing: bool, start_beats: f64) -> Vec<Vec<f32>> {
        let ctx = ProcessCtx { sample_rate: 48000.0, tempo_bpm: 120.0, playing, start_beats };
        let mut outputs = vec![vec![0.0f32; frames], vec![0.0f32; frames]];
        dsp.process(&[], &mut outputs, frames, &ctx);
        outputs
    }

    /// The note sent in each of the next `steps` steps, transport stopped.
    fn notes(dsp: &mut Dsp, steps: usize) -> Vec<u8> {
        (0..steps).map(|_| cv_to_note(run(dsp, STEP, false, 0.0)[0][10])).collect()
    }

    fn chord(mode: f32, octaves: f32) -> Dsp {
        let mut dsp = Dsp::new(&[mode, 3.0, octaves, 0.5, 0.0]);
        for note in [64, 60, 67] {
            dsp.note_on(note, 0.8);
        }
        dsp
    }

    #[test]
    fn each_mode_walks_the_chord_in_its_order() {
        assert_eq!(notes(&mut chord(0.0, 1.0), 4), [60, 64, 67, 60]);
        assert_eq!(notes(&mut chord(1.0, 1.0), 4), [67, 64, 60, 67]);
        assert_eq!(notes(&mut chord(2.0, 1.0), 6), [60, 64, 67, 64, 60, 64]);
        assert_eq!(notes(&mut chord(3.0, 1.0), 4), [64, 60, 67, 64]);
        assert!(notes(&mut chord(4.0, 1.0), 20).iter().all(|n| [60, 64, 67].contains(n)));
    }

    #[test]
    fn octaves_extend_the_run_upwards() {
        assert_eq!(notes(&mut chord(0.0, 2.0), 7), [60, 64, 67, 72, 76, 79, 60]);
    }

    #[test]
    fn gate_carries_velocity_then_drops_so_the_next_note_retriggers() {
        let out = run(&mut chord(0.0, 1.0), STEP, false, 0.0);
        assert_eq!(out[1][0], 0.8);
        assert_eq!(out[1][STEP - 1], 0.0);
    }

    #[test]
    fn releasing_the_keys_stops_it_unless_hold_is_on() {
        let mut dsp = chord(0.0, 1.0);
        for note in [60, 64, 67] {
            dsp.note_off(note);
        }
        assert!(run(&mut dsp, STEP, false, 0.0)[1].iter().all(|&g| g == 0.0));

        let mut dsp = chord(0.0, 1.0);
        dsp.set_param(HOLD, 1.0);
        for note in [60, 64, 67] {
            dsp.note_off(note);
        }
        assert_eq!(notes(&mut dsp, 3), [60, 64, 67]);
        // The next key pressed replaces the held chord.
        dsp.note_on(48, 1.0);
        assert_eq!(notes(&mut dsp, 2), [48, 48]);
        dsp.set_param(HOLD, 0.0);
        dsp.note_off(48);
        assert!(run(&mut dsp, STEP, false, 0.0)[1].iter().all(|&g| g == 0.0));
    }

    #[test]
    fn follows_the_transport_grid_while_playing() {
        let mut dsp = chord(0.0, 1.0);
        // Start halfway through a step: the gate is already past its length.
        let out = run(&mut dsp, STEP, true, 0.125);
        assert_eq!(out[1][0], 0.0);
        assert!(out[1][STEP / 2] > 0.0, "next step starts on the beat grid");
    }
}
