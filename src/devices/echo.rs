use super::{PortKind, PortSpec};
use crate::graph::{DeviceDsp, METERS, Meters, NoteEvent, ProcessCtx};
use crate::widgets;
use egui::Ui;

// Note Echo: a note Player that passes each note through, then repeats it at a
// musical interval, quieter each time and optionally stepping in pitch. Echo
// timing runs from the key press, so it works with the transport stopped too.
//
// Params: 0 time (see TIMES), 1 repeats (1..8), 2 velocity kept per repeat
// (0.2..1), 3 semitones added per repeat (-12..12), 4 gate (fraction of the
// time each repeat lasts, 0.25..0.95).

const TIME: usize = 0;
const REPEATS: usize = 1;
const DECAY: usize = 2;
const PITCH: usize = 3;
const GATE_LEN: usize = 4;
const PARAMS: usize = 5;

/// Label and interval in beats.
const TIMES: [(&str, f64); 7] = [
    ("1/4", 1.0),
    ("1/8D", 0.75),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];
const MAX_ECHOES: usize = 512;

pub static OUTPUTS: [PortSpec; 1] = [PortSpec { name: "NOTES OUT", kind: PortKind::Cv }];

pub fn default_params() -> Vec<f32> {
    vec![2.0, 3.0, 0.7, 0.0, 0.5]
}

pub fn front_ui(params: &mut [f32], live: &Meters, ui: &mut Ui, changes: &mut Vec<(usize, f32)>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.add_sized([32.0, 14.0], egui::Label::new(egui::RichText::new("TIME").size(9.0).color(crate::theme::TEXT_DIM)));
                for (i, (label, _)) in TIMES.iter().enumerate() {
                    let mut on = params[TIME].round() as usize == i;
                    if widgets::toggle_button(ui, &mut on, label).clicked() {
                        params[TIME] = i as f32;
                        changes.push((TIME, i as f32));
                    }
                }
            });
            ui.horizontal(|ui| {
                for (index, range, default, label) in [
                    (REPEATS, 1.0..=8.0, 3.0, "REPEATS"),
                    (DECAY, 0.2..=1.0, 0.7, "LEVEL"),
                    (PITCH, -12.0..=12.0, 0.0, "PITCH"),
                    (GATE_LEN, 0.25..=0.95, 0.5, "GATE"),
                ] {
                    let mut value = params[index];
                    if widgets::knob(ui, &mut value, range, default, false, label).changed() {
                        // Counts and semitones are whole numbers.
                        if index == REPEATS || index == PITCH {
                            value = value.round();
                        }
                        params[index] = value;
                        changes.push((index, value));
                    }
                }
            });
        });
        ui.add_space(8.0);
        screen(params, live, ui);
    });
}

/// One bar per repeat, as tall as it is loud; the ones sounding are lit.
fn screen(params: &[f32], live: &Meters, ui: &mut Ui) {
    let height = ui.available_height().min(96.0);
    let Some((painter, area)) = widgets::screen_fit(ui, 110.0, 260.0, height) else {
        return;
    };
    let repeats = params[REPEATS].round().clamp(1.0, 8.0) as usize;
    let width = area.width() / (repeats + 1) as f32;
    for (bar, &sounding) in live.iter().enumerate().take(repeats + 1) {
        let level = params[DECAY].clamp(0.2, 1.0).powi(bar as i32);
        let left = area.left() + bar as f32 * width;
        let rect = egui::Rect::from_min_max(
            egui::pos2(left, area.bottom() - area.height() * level),
            egui::pos2(left + (width - 3.0).max(1.0), area.bottom()),
        );
        let color = if sounding > 0.0 { crate::theme::LCD_TEXT } else { crate::theme::LCD_TEXT.linear_multiply(0.22) };
        painter.rect_filled(rect, 1.0, color);
    }
}

#[derive(Clone, Copy)]
struct Echo {
    /// Times in beats on this device's own clock.
    on_at: f64,
    off_at: f64,
    note: u8,
    velocity: f32,
    repeat: usize,
    sounding: bool,
}

pub struct Dsp {
    params: [f32; PARAMS],
    clock: f64,
    down: [bool; 128],
    /// How many keys and repeats are sounding each note.
    users: [u16; 128],
    echoes: Vec<Echo>,
    pending: Vec<NoteEvent>,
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
            clock: 0.0,
            down: [false; 128],
            users: [0; 128],
            echoes: Vec::with_capacity(MAX_ECHOES),
            pending: Vec::with_capacity(1024),
        }
    }
}

fn emit(pending: &mut Vec<NoteEvent>, note: u8, velocity: f32, on: bool) {
    if pending.len() < pending.capacity() {
        pending.push(NoteEvent { note, velocity, on });
    }
}

/// Starts a note, restarting it if something is already sounding it.
fn start(users: &mut [u16; 128], pending: &mut Vec<NoteEvent>, note: u8, velocity: f32) {
    if users[usize::from(note)] > 0 {
        emit(pending, note, 0.0, false);
    }
    users[usize::from(note)] += 1;
    emit(pending, note, velocity, true);
}

/// Lets go of one use of a note; it stops when the last one does.
fn stop(users: &mut [u16; 128], pending: &mut Vec<NoteEvent>, note: u8) {
    let count = &mut users[usize::from(note)];
    *count = count.saturating_sub(1);
    if *count == 0 {
        emit(pending, note, 0.0, false);
    }
}

impl DeviceDsp for Dsp {
    /// Slot 0 is the note itself, slot n its nth repeat.
    fn meters(&self) -> Meters {
        let mut m = [0.0; METERS];
        if self.down.iter().any(|&d| d) {
            m[0] = 1.0;
        }
        for echo in self.echoes.iter().filter(|e| e.sounding) {
            m[echo.repeat] = 1.0;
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
        self.down[usize::from(note)] = true;
        start(&mut self.users, &mut self.pending, note, velocity);
        let interval = TIMES[(self.params[TIME].round().max(0.0) as usize).min(TIMES.len() - 1)].1;
        let gate = interval * f64::from(self.params[GATE_LEN].clamp(0.25, 0.95));
        let decay = self.params[DECAY].clamp(0.2, 1.0);
        let pitch = self.params[PITCH].round() as i32;
        for repeat in 1..=self.params[REPEATS].round().clamp(1.0, 8.0) as usize {
            let echoed = i32::from(note) + pitch * repeat as i32;
            if !(0..=127).contains(&echoed) || self.echoes.len() >= MAX_ECHOES {
                break;
            }
            let on_at = self.clock + interval * repeat as f64;
            self.echoes.push(Echo {
                on_at,
                off_at: on_at + gate,
                note: echoed as u8,
                velocity: velocity * decay.powi(repeat as i32),
                repeat,
                sounding: false,
            });
        }
    }

    fn note_off(&mut self, note: u8) {
        if note <= 127 && std::mem::take(&mut self.down[usize::from(note)]) {
            stop(&mut self.users, &mut self.pending, note);
        }
    }

    fn all_notes_off(&mut self) {
        self.down = [false; 128];
        self.users = [0; 128];
        self.echoes.clear();
        self.pending.clear();
    }

    fn take_notes(&mut self, out: &mut Vec<NoteEvent>) {
        let room = out.capacity() - out.len();
        out.extend(self.pending.drain(..).take(room));
    }

    fn process(&mut self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: usize, ctx: &ProcessCtx) {
        outputs[0][..frames].fill(0.0);
        self.clock += frames as f64 * ctx.tempo_bpm / 60.0 / ctx.sample_rate;
        let (users, pending, now) = (&mut self.users, &mut self.pending, self.clock);
        // A repeat starts in one block and can't stop before the next, so
        // even a very short one is heard.
        self.echoes.retain_mut(|echo| {
            if !echo.sounding {
                if echo.on_at < now {
                    echo.sounding = true;
                    start(users, pending, echo.note, echo.velocity);
                }
                true
            } else if echo.off_at < now {
                stop(users, pending, echo.note);
                false
            } else {
                true
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // At 120 BPM and 48 kHz a 1/8 is 12000 samples.
    fn run(dsp: &mut Dsp, blocks: usize) -> Vec<(usize, u8, f32, bool)> {
        let ctx = ProcessCtx { sample_rate: 48000.0, tempo_bpm: 120.0, playing: false, start_beats: 0.0 };
        let mut outputs = vec![vec![0.0f32; 1000]];
        let mut events = Vec::new();
        let mut taken = Vec::with_capacity(64);
        for block in 0..blocks {
            dsp.process(&[], &mut outputs, 1000, &ctx);
            taken.clear();
            dsp.take_notes(&mut taken);
            events.extend(taken.iter().map(|e| (block, e.note, e.velocity, e.on)));
        }
        events
    }

    #[test]
    fn repeats_on_time_quieter_and_stepping_up() {
        let mut dsp = Dsp::new(&[2.0, 2.0, 0.5, 12.0, 0.5]);
        dsp.note_on(60, 1.0);
        dsp.note_off(60);
        let ons: Vec<_> = run(&mut dsp, 40).into_iter().filter(|e| e.3).collect();
        assert_eq!(ons, [(0, 60, 1.0, true), (12, 72, 0.5, true), (24, 84, 0.25, true)]);
    }

    #[test]
    fn a_held_note_survives_its_own_repeats_and_ends_silent() {
        let mut dsp = Dsp::new(&[2.0, 2.0, 0.5, 0.0, 0.5]);
        dsp.note_on(60, 1.0);
        let events = run(&mut dsp, 40);
        assert!(events.last().unwrap().3, "the key is still down, so it's still sounding");
        dsp.note_off(60);
        let after = run(&mut dsp, 1);
        assert_eq!(after.iter().map(|e| e.3).collect::<Vec<_>>(), [false]);
        assert!(dsp.echoes.is_empty());
    }
}
