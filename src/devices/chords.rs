use super::{PortKind, PortSpec};
use crate::graph::{DeviceDsp, METERS, Meters, NoteEvent, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Scales & Chords: a note Player. Each key is snapped to the chosen scale and
// optionally built into a chord from that scale's own notes. NOTES OUT carries
// whole chords (not monophonic CV) to whatever it is cabled into.
//
// Params: 0 key (0 = C .. 11 = B), 1 scale (see SCALES), 2 chord (see CHORDS),
// 3 inversion (0..2).

const KEY: usize = 0;
const SCALE: usize = 1;
const CHORD: usize = 2;
const INVERSION: usize = 3;
const PARAMS: usize = 4;

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const SCALES: [(&str, &[i32]); 9] = [
    ("MAJOR", &[0, 2, 4, 5, 7, 9, 11]),
    ("MINOR", &[0, 2, 3, 5, 7, 8, 10]),
    ("HARM MIN", &[0, 2, 3, 5, 7, 8, 11]),
    ("DORIAN", &[0, 2, 3, 5, 7, 9, 10]),
    ("MIXO", &[0, 2, 4, 5, 7, 9, 10]),
    ("MAJ PENT", &[0, 2, 4, 7, 9]),
    ("MIN PENT", &[0, 3, 5, 7, 10]),
    ("BLUES", &[0, 3, 5, 6, 7, 10]),
    ("CHROMATIC", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];
const CHORDS: [&str; 6] = ["OFF", "TRIAD", "7TH", "SUS2", "SUS4", "POWER"];
const MAX_VOICES: usize = 4;

pub static OUTPUTS: [PortSpec; 1] = [PortSpec { name: "NOTES OUT", kind: PortKind::Cv }];

pub fn default_params() -> Vec<f32> {
    vec![0.0, 0.0, 1.0, 0.0]
}

/// The notes one key plays, lowest first, and how many there are.
fn build(note: u8, key: i32, scale: usize, chord: usize, inversion: usize) -> ([u8; MAX_VOICES], usize) {
    let steps = SCALES[scale].1;
    let len = steps.len() as i32;
    let pitch = |degree: i32| key + 12 * degree.div_euclid(len) + steps[degree.rem_euclid(len) as usize];
    // The closest scale note, the lower one on a tie.
    let around = (i32::from(note) - key).div_euclid(12) * len;
    let degree = (around - 1..=around + len)
        .min_by_key(|&d| ((pitch(d) - i32::from(note)).abs(), d))
        .unwrap_or(around);
    let root = pitch(degree);
    let stacked = |offsets: &[i32], fixed: &[i32], out: &mut [i32; MAX_VOICES]| {
        // A chromatic "scale" has no harmony of its own: use plain intervals.
        let chromatic = len == 12;
        for (i, slot) in out.iter_mut().take(offsets.len()).enumerate() {
            *slot = if chromatic { root + fixed[i] } else { pitch(degree + offsets[i]) };
        }
        offsets.len()
    };
    let mut notes = [root; MAX_VOICES];
    // Scale steps that make a third, fifth and seventh. Five and six note
    // scales have wider steps, so the same offsets give open voicings.
    let count = match chord {
        1 => stacked(&[0, 2, 4], &[0, 4, 7], &mut notes),
        2 => stacked(&[0, 2, 4, 6], &[0, 4, 7, 10], &mut notes),
        3 => stacked(&[0, 1, 4], &[0, 2, 7], &mut notes),
        4 => stacked(&[0, 3, 4], &[0, 5, 7], &mut notes),
        5 => {
            notes = [root, root + 7, root + 12, root];
            3
        }
        _ => 1,
    };
    for _ in 0..inversion.min(count - 1) {
        notes[0] += 12;
        notes[..count].rotate_left(1);
    }
    let mut out = [0u8; MAX_VOICES];
    for (slot, &n) in out.iter_mut().zip(&notes) {
        let mut n = n;
        while n > 127 {
            n -= 12;
        }
        while n < 0 {
            n += 12;
        }
        *slot = n as u8;
    }
    (out, count)
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            selector(ui, params, changes, KEY, "KEY", NAMES.into_iter());
            selector(ui, params, changes, SCALE, "SCALE", SCALES.iter().map(|s| s.0));
            selector(ui, params, changes, CHORD, "CHORD", CHORDS.into_iter());
            selector(ui, params, changes, INVERSION, "INV", ["0", "1", "2"].into_iter());
        });
        ui.add_space(8.0);
        screen(live, ui);
    });
}

fn selector<'a>(
    ui: &mut Ui,
    params: &mut [f32],
    changes: &mut Vec<(usize, f32)>,
    index: usize,
    label: &str,
    options: impl Iterator<Item = &'a str>,
) {
    ui.horizontal(|ui| {
        ui.add_sized([32.0, 14.0], egui::Label::new(egui::RichText::new(label).size(9.0).color(crate::theme::TEXT_DIM)));
        for (i, option) in options.enumerate() {
            let mut on = params[index].round() as usize == i;
            if widgets::toggle_button(ui, &mut on, option).clicked() {
                params[index] = i as f32;
                changes.push((index, i as f32));
            }
        }
    });
}

/// The notes sounding from the last key pressed.
fn screen(live: &Meters, ui: &mut Ui) {
    let height = ui.available_height().min(96.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 110.0, 220.0, height) else {
        return;
    };
    let names: Vec<String> = live[..MAX_VOICES]
        .iter()
        .filter_map(|&n| (n as usize).checked_sub(1))
        .map(|n| format!("{}{}", NAMES[n % 12], n as i32 / 12 - 1))
        .collect();
    let text = if names.is_empty() { "PLAY A KEY".to_string() } else { names.join("  ") };
    widgets::screen_text(&painter, area.left_top(), egui::Align2::LEFT_TOP, &text);
}

pub struct Dsp {
    params: [f32; PARAMS],
    /// What each key that is down started, so its release matches even if
    /// the scale or chord was changed in between.
    held: [([u8; MAX_VOICES], usize); 128],
    /// How many keys are sounding each output note.
    users: [u16; 128],
    pending: Vec<NoteEvent>,
    last: u8,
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
            held: [([0; MAX_VOICES], 0); 128],
            users: [0; 128],
            pending: Vec::with_capacity(1024),
            last: 0,
        }
    }

    fn emit(&mut self, note: u8, velocity: f32, on: bool) {
        if self.pending.len() < self.pending.capacity() {
            self.pending.push(NoteEvent { note, velocity, on });
        }
    }
}

impl DeviceDsp for Dsp {
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        let (notes, count) = self.held[usize::from(self.last)];
        for (slot, &note) in m.iter_mut().zip(&notes[..count]) {
            *slot = f32::from(note) + 1.0;
        }
        m
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if index < PARAMS {
            self.params[index] = value;
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        if note > 127 {
            return;
        }
        self.note_off(note);
        let choice = |i: usize, len: usize| (self.params[i].round().max(0.0) as usize).min(len - 1);
        let (notes, count) = build(
            note,
            choice(KEY, 12) as i32,
            choice(SCALE, SCALES.len()),
            choice(CHORD, CHORDS.len()),
            choice(INVERSION, 3),
        );
        self.held[usize::from(note)] = (notes, count);
        self.last = note;
        for &n in &notes[..count] {
            self.users[usize::from(n)] += 1;
            if self.users[usize::from(n)] == 1 {
                self.emit(n, velocity, true);
            }
        }
    }

    fn note_off(&mut self, note: u8) {
        if note > 127 {
            return;
        }
        let (notes, count) = std::mem::take(&mut self.held[usize::from(note)]);
        for &n in &notes[..count] {
            self.users[usize::from(n)] = self.users[usize::from(n)].saturating_sub(1);
            if self.users[usize::from(n)] == 0 {
                self.emit(n, 0.0, false);
            }
        }
    }

    fn all_notes_off(&mut self) {
        self.held = [([0; MAX_VOICES], 0); 128];
        self.users = [0; 128];
        self.pending.clear();
    }

    fn take_notes(&mut self, out: &mut Vec<NoteEvent>) {
        let room = out.capacity() - out.len();
        out.extend(self.pending.drain(..).take(room));
    }

    fn process(&mut self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: usize, _ctx: &ProcessCtx) {
        outputs[0][..frames].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(note: u8, key: i32, scale: usize, chord: usize, inversion: usize) -> Vec<u8> {
        let (n, count) = build(note, key, scale, chord, inversion);
        n[..count].to_vec()
    }

    #[test]
    fn keys_snap_to_the_scale_and_build_chords_from_it() {
        // C major: C gives C major, D gives D minor.
        assert_eq!(notes(60, 0, 0, 1, 0), [60, 64, 67]);
        assert_eq!(notes(62, 0, 0, 1, 0), [62, 65, 69]);
        // C# isn't in the scale and drops to C.
        assert_eq!(notes(61, 0, 0, 0, 0), [60]);
        assert_eq!(notes(67, 0, 0, 2, 0), [67, 71, 74, 77]);
        assert_eq!(notes(60, 0, 0, 1, 1), [64, 67, 72]);
        // Below the key note, in another key: B in D major is its sixth.
        assert_eq!(notes(59, 2, 0, 1, 0), [59, 62, 66]);
        assert_eq!(notes(60, 0, 8, 2, 0), [60, 64, 67, 70]);
        assert_eq!(notes(127, 0, 0, 1, 2).len(), 3);
    }

    #[test]
    fn releases_match_presses_even_when_chords_overlap_or_change() {
        let mut dsp = Dsp::new(&[]);
        let mut out = Vec::with_capacity(64);
        dsp.note_on(60, 1.0); // C E G
        dsp.note_on(64, 1.0); // E G B
        dsp.set_param(CHORD, 0.0);
        dsp.note_off(60);
        dsp.take_notes(&mut out);
        let offs: Vec<u8> = out.iter().filter(|e| !e.on).map(|e| e.note).collect();
        assert_eq!(offs, [60], "E and G are still held by the second key");
        dsp.note_off(64);
        out.clear();
        dsp.take_notes(&mut out);
        assert_eq!(out.iter().map(|e| e.note).collect::<Vec<_>>(), [64, 67, 71]);
    }
}
