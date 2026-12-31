use crate::graph::HARDWARE_ID;
use crate::song::Touched;
use crate::devices::{self, DeviceKind};
use crate::export::{self, ExportSpec};
use crate::midi_input::MidiAction;
use crate::mixer_ui::MixerState;
use crate::project::{self, Project, ProjectRef};
use crate::rack_ui::RackUi;
use crate::record;
use crate::sample::SampleCache;
use crate::seq_ui::SeqUi;
use crate::song::{BEND_CC, Clip, ControlPoint, Note, Song};
use crate::{engine, graph::DeviceId, graph::Rack, theme, transport::Transport};
use egui::{Context, Key, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;

/// File-level actions reachable from both keyboard shortcuts and the rack
/// toolbar's FILE menu.
#[derive(Clone, Copy)]
pub enum FileAction {
    Save,
    SaveAs,
    Open,
    New,
    Export,
    ExportStems,
    ExportMidiSong,
    ExportMidiTrack,
    ImportMidi,
    Copy,
    Paste,
    Duplicate,
    Undo,
    Redo,
}

/// Per-track choice in the MIDI import dialog: which device kind to create
/// for this track's notes, and (optionally) a patch to load onto it.
struct MidiImportAssignment {
    kind: DeviceKind,
    skip: bool,
    patch: Option<PathBuf>,
}

/// State for the "assign a device + optional patch per track before
/// importing" dialog (see `PengoApp::import_midi`/`show_midi_import_dialog`).
struct MidiImportDialog {
    imported: crate::midi_import::ImportedMidi,
    assignments: Vec<MidiImportAssignment>,
    apply_tempo: bool,
    apply_time_sig: bool,
}

pub struct PengoApp {
    show_mixer: bool,
    show_rack: bool,
    show_sequencer: bool,
    transport: Transport,
    rack: Rack,
    rack_ui: RackUi,
    song: Song,
    seq_ui: SeqUi,
    mixer: MixerState,
    /// Controls that currently have an automation lane, and the last beat
    /// written to each lane being recorded.
    automated: Vec<(DeviceId, usize)>,
    rec_lanes: HashMap<(DeviceId, usize), f64>,
    /// Live recording state: held keys -> start beat, finished notes,
    /// and the device the take belongs to.
    /// Keys held while recording: start beat and velocity.
    rec_active: HashMap<(DeviceId, u8), (f64, f32)>,
    /// Finished notes of the take: device, key, start, length, velocity.
    rec_done: Vec<(DeviceId, u8, f64, f64, f32)>,
    /// Bend and controller moves while recording: device, song beat, cc, value.
    rec_controls: Vec<(DeviceId, f64, u8, f32)>,
    prev_playing: bool,
    project_path: Option<PathBuf>,
    sample_cache: SampleCache,
    /// Open while the user is assigning devices/patches to a MIDI file's
    /// tracks before import (`FileAction::ImportMidi`); `None` otherwise.
    midi_import: Option<MidiImportDialog>,
    /// Keeps the cpal stream alive for the app's lifetime.
    _engine: Option<engine::Engine>,
    undo: crate::undo::UndoHistory,
    /// Keeps the `midir` connection alive (dropping it disconnects) - `None`
    /// when no hardware MIDI input is connected.
    midi_conn: Option<midir::MidiInputConnection<()>>,
    midi_rx: Option<mpsc::Receiver<(u8, crate::midi_input::MidiEvent)>>,
    /// Sustain pedal (CC64) state from hardware MIDI input. Handled here,
    /// not in the DSPs: while down, note-offs are parked in
    /// `pedal_held` (with their channel and device) and delivered when the pedal lifts - uniform
    /// across every instrument, plugins included.
    midi_pedal: [bool; 16],
    pedal_held: Vec<(u8, DeviceId, u8)>,
    /// Which devices each held hardware key is playing, by (channel, note).
    midi_down: HashMap<(u8, u8), Vec<DeviceId>>,
    /// Display name of the connected port, for the toolbar's MIDI menu.
    midi_port_name: Option<String>,
    /// The audio recording in progress, and the song position last seen.
    take: Option<(record::Take, f64)>,
    /// Set when a take ends early (loop wrap, no input): no new one until
    /// playback stops.
    take_blocked: bool,
    record_dir: PathBuf,
    /// Stands in for the sound card in tests.
    test_input: Option<record::Capture>,
    /// The input stream held open while a track is monitoring (the stream is
    /// absent for a test source).
    monitoring: Option<Option<cpal::Stream>>,
    test_monitor: Option<record::Capture>,
    monitor_failed: bool,
}

impl PengoApp {
    pub fn new() -> Self {
        let (engine, handle) = match engine::start() {
            Ok((engine, handle)) => (Some(engine), Some(handle)),
            Err(err) => {
                eprintln!("audio engine unavailable: {err}");
                (None, None)
            }
        };
        // Auto-connect to a hardware MIDI input, if any -
        // mirrors cpal's own "just use the default output device" startup
        // behaviour. A different port (or none) can be picked later from
        // the rack toolbar's MIDI menu.
        let (midi_conn, midi_rx, midi_port_name) = match crate::midi_input::default_port(&crate::midi_input::list_ports()) {
            Some(port) => match crate::midi_input::connect(&port.id) {
                Ok((conn, rx, name)) => (Some(conn), Some(rx), Some(name)),
                Err(err) => {
                    eprintln!("MIDI input unavailable: {err}");
                    (None, None, None)
                }
            },
            None => (None, None, None),
        };
        Self {
            show_mixer: false,
            show_rack: true,
            show_sequencer: true,
            transport: Transport::new(handle),
            rack: Rack::new(),
            rack_ui: RackUi::default(),
            song: Song::default(),
            seq_ui: SeqUi::default(),
            mixer: MixerState::default(),
            automated: Vec::new(),
            rec_lanes: HashMap::new(),
            rec_active: HashMap::new(),
            take: None,
            take_blocked: false,
            record_dir: record::default_dir(),
            test_input: None,
            monitoring: None,
            test_monitor: None,
            monitor_failed: false,
            rec_done: Vec::new(),
            rec_controls: Vec::new(),
            prev_playing: false,
            project_path: None,
            sample_cache: SampleCache::default(),
            midi_import: None,
            _engine: engine,
            undo: crate::undo::UndoHistory::default(),
            midi_conn,
            midi_rx,
            midi_pedal: [false; 16],
            midi_down: HashMap::new(),
            pedal_held: Vec::new(),
            midi_port_name,
        }
    }

    /// Applies a MIDI menu choice (connect to a different port, or
    /// disconnect). Dropping `midi_conn` closes the previous connection.
    fn run_midi_action(&mut self, action: MidiAction) {
        match action {
            MidiAction::Connect(port_id) => match crate::midi_input::connect(&port_id) {
                Ok((conn, rx, name)) => {
                    self.midi_conn = Some(conn);
                    self.midi_rx = Some(rx);
                    self.midi_port_name = Some(name);
                }
                Err(err) => crate::widgets::error_box("MIDI connect failed", &err),
            },
            MidiAction::Disconnect => {
                self.midi_conn = None;
                self.midi_rx = None;
                self.midi_port_name = None;
            }
        }
    }

    /// Hardware pitch bend spans this many semitones each way - the
    /// near-universal keyboard default. Also used by the Plugin Host DSP
    /// to convert back to the 14-bit wire format plugins expect.
    pub const BEND_RANGE_SEMITONES: f32 = 2.0;

    /// Drains every event that arrived on the hardware MIDI input's
    /// background thread since the last frame: notes dispatch through the
    /// same path QWERTY uses (`dispatch_note`, real velocity included),
    /// bend/CC follow the same channel routing, and the sustain pedal defers
    /// note-offs here (see the `midi_pedal`/`pedal_held` field docs).
    fn drain_midi_input(&mut self) {
        let Some(rx) = &self.midi_rx else {
            return;
        };
        let events: Vec<_> = rx.try_iter().collect();
        for (channel, event) in events {
            let ch = usize::from(channel);
            match event {
                crate::midi_input::MidiEvent::NoteOn { note, velocity } => {
                    // Re-striking a key that's ringing under the pedal:
                    // the ring belongs to this press now, so un-park it
                    // (its eventual release parks again if still down).
                    self.pedal_held.retain(|&(c, _, held)| !(c == channel && held == note));
                    let targets = self.midi_targets(channel);
                    for &device in &targets {
                        self.dispatch_note(device, note, velocity, true);
                    }
                    self.midi_down.insert((channel, note), targets);
                }
                crate::midi_input::MidiEvent::NoteOff { note } => {
                    // Release what the press played, even if the selection or
                    // routing has changed since.
                    for device in self.midi_down.remove(&(channel, note)).unwrap_or_default() {
                        if !self.midi_pedal[ch] {
                            self.dispatch_note(device, note, 0.0, false);
                        } else if !self.pedal_held.contains(&(channel, device, note)) {
                            self.pedal_held.push((channel, device, note));
                        }
                    }
                }
                crate::midi_input::MidiEvent::Control { cc: 64, value } => {
                    self.midi_pedal[ch] = value >= 0.5;
                    if !self.midi_pedal[ch] {
                        // Pedal lifted: release everything it was holding.
                        for (c, device, note) in std::mem::take(&mut self.pedal_held) {
                            if c == channel {
                                self.dispatch_note(device, note, 0.0, false);
                            } else {
                                self.pedal_held.push((c, device, note));
                            }
                        }
                    }
                }
                crate::midi_input::MidiEvent::Control { cc, value } => {
                    for device in self.midi_targets(channel) {
                        if let Some(engine) = self.transport.engine_mut() {
                            engine.send(engine::Command::Control { device, cc, value });
                        }
                        self.record_control(device, cc, value);
                    }
                }
                crate::midi_input::MidiEvent::PitchBend { value } => {
                    for device in self.midi_targets(channel) {
                        if let Some(engine) = self.transport.engine_mut() {
                            engine.send(engine::Command::PitchBend {
                                device,
                                semitones: value * Self::BEND_RANGE_SEMITONES,
                            });
                        }
                        self.record_control(device, BEND_CC, value);
                    }
                }
            }
        }
    }

    /// The pedal (CC64) isn't kept here: it already lengthens recorded notes.
    fn record_control(&mut self, device: DeviceId, cc: u8, value: f32) {
        // The same devices whose notes get recorded (see `dispatch_note`).
        let playable = self
            .rack
            .device(device)
            .is_some_and(|d| crate::devices::playable(d.kind) && d.kind != DeviceKind::AudioTrack);
        if playable && self.transport.playing && self.transport.record_armed {
            self.rec_controls.push((device, self.transport.position_beats, cc, value));
        }
    }

    /// Which devices a MIDI channel plays: every track set to it, or the
    /// selected device when no track claims the channel.
    fn midi_targets(&self, channel: u8) -> Vec<DeviceId> {
        let claimed: Vec<_> = self
            .song
            .tracks
            .iter()
            .filter(|t| t.midi_channel == Some(channel))
            .map(|t| t.device)
            .collect();
        if claimed.is_empty() { self.rack_ui.selected.into_iter().collect() } else { claimed }
    }

    fn set_title(&self, ctx: &Context) {
        let name = self
            .project_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled".into());
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("Pengo - {name}")));
    }

    fn save_project(&mut self, ctx: &Context, force_dialog: bool) {
        let path = if force_dialog || self.project_path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Pengo project", &[project::EXTENSION])
                .set_file_name("untitled.orsn")
                .save_file()
        } else {
            self.project_path.clone()
        };
        let Some(mut path) = path else { return };
        if path.extension().is_none() {
            path.set_extension(project::EXTENSION);
        }
        self.capture_plugin_states();
        let data = ProjectRef {
            version: project::VERSION,
            rack: &self.rack,
            song: &self.song,
            tempo_bpm: self.transport.tempo_bpm,
            time_sig_num: self.transport.time_sig.0,
            time_sig_denom: self.transport.time_sig.1,
            loop_enabled: self.transport.loop_enabled,
            loop_start_beats: self.transport.loop_start_beats,
            loop_end_beats: self.transport.loop_end_beats,
            click_enabled: self.transport.click_enabled,
            mixer_levels: self.mixer.levels,
            mixer_pans: self.mixer.pans,
            mixer_mutes: self.mixer.mutes,
            mixer_solos: self.mixer.solos,
            mixer_master: self.mixer.master,
            mixer_sends: self.mixer.sends,
            mixer_return: self.mixer.return_level,
        };
        match data.save(&path) {
            Ok(()) => {
                self.project_path = Some(path);
                self.set_title(ctx);
            }
            Err(err) => crate::widgets::error_box("Project save failed", &err),
        }
    }

    fn open_project(&mut self, ctx: &Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Pengo project", &[project::EXTENSION])
            .pick_file()
        else {
            return;
        };
        match Project::load(&path) {
            Ok(p) => {
                self.rack = p.rack;
                self.rack.normalize();
                // Never open the mic just because a project was saved that way.
                self.rack.stop_monitoring();
                self.song = p.song;
                self.mixer.levels = p.mixer_levels;
                self.mixer.pans = p.mixer_pans;
                self.mixer.mutes = p.mixer_mutes;
                self.mixer.solos = p.mixer_solos;
                self.mixer.master = p.mixer_master;
                self.mixer.sends = p.mixer_sends;
                self.mixer.return_level = p.mixer_return;
                self.transport.apply_loaded(
                    p.tempo_bpm,
                    p.loop_enabled,
                    p.loop_start_beats,
                    p.loop_end_beats,
                    p.click_enabled,
                    (p.time_sig_num.clamp(1, 16), p.time_sig_denom.clamp(2, 16)),
                );
                self.after_project_change();
                self.project_path = Some(path);
                self.set_title(ctx);
            }
            Err(err) => crate::widgets::error_box("Project open failed", &err),
        }
    }

    /// Bounce the song to WAV (Ctrl+E), optionally with per-channel stems
    /// (Ctrl+Shift+E). Renders offline; the live engine is untouched.
    fn export_wav(&mut self, stems: bool) {
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .set_file_name(if stems {
                "pengo-stems.wav"
            } else {
                "pengo-mix.wav"
            })
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("wav");
        }
        // Song end: last clip edge, or the loop region for pattern-only
        // songs (drum machines play from the transport, not clips).
        let clips_end = self
            .song
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.start + c.length))
            .fold(0.0f64, f64::max);
        let end_beats = clips_end
            .max(self.transport.loop_end_beats)
            .max(self.transport.bar_beats());
        let sample_rate = self
            .transport
            .engine_mut()
            .map(|e| e.sample_rate)
            .unwrap_or(44100.0);
        let spec = ExportSpec {
            rack: &self.rack,
            song: &self.song,
            mixer: &self.mixer,
            tempo_bpm: self.transport.tempo_bpm,
            sample_rate,
            end_beats,
        };
        match export::render_wav(&spec, &mut self.sample_cache, &path, stems) {
            Ok(files) => {
                let list: Vec<String> =
                    files.iter().map(|f| f.display().to_string()).collect();
                crate::widgets::info_box("Export complete", &list.join("\n"));
            }
            Err(err) => crate::widgets::error_box("Export failed", &err),
        }
    }

    /// Exports the piano-roll note data (not audio) as a Standard MIDI
    /// File - every track with notes, one MIDI track each.
    fn export_midi_song(&mut self) {
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("MIDI", &["mid", "midi"])
            .set_file_name("pengo-song.mid")
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("mid");
        }
        match crate::midi_export::export_song(
            &self.rack,
            &self.song,
            self.transport.tempo_bpm,
            self.transport.time_sig,
            &path,
        ) {
            Ok(()) => crate::widgets::info_box("Export complete", &path.display().to_string()),
            Err(err) => crate::widgets::error_box("MIDI export failed", &err),
        }
    }

    /// Exports the track holding Master Keyboard Input (click a faceplate
    /// to select) as a MIDI file. That selection already identifies one
    /// track 1:1 since every playable device gets exactly one.
    fn export_midi_track(&mut self) {
        let Some(device) = self.rack_ui.selected else {
            crate::widgets::error_box(
                "MIDI export failed",
                "Click a device's faceplate first to select the track to export.",
            );
            return;
        };
        let Some(track) = self.song.tracks.iter().find(|t| t.device == device) else {
            return;
        };
        let name = self
            .rack
            .device(device)
            .map(|d| d.display_name())
            .unwrap_or("track");
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("MIDI", &["mid", "midi"])
            .set_file_name(format!("pengo - {name}.mid"))
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("mid");
        }
        match crate::midi_export::export_track(
            &self.rack,
            track,
            self.transport.tempo_bpm,
            self.transport.time_sig,
            &path,
        ) {
            Ok(()) => crate::widgets::info_box("Export complete", &path.display().to_string()),
            Err(err) => crate::widgets::error_box("MIDI export failed", &err),
        }
    }

    /// Picks a .mid file and opens the per-track assignment dialog on
    /// success - nothing is added to the rack/song until the user confirms
    /// there (see `show_midi_import_dialog`).
    fn import_midi(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("MIDI", &["mid", "midi"])
            .pick_file()
        else {
            return;
        };
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(err) => {
                crate::widgets::error_box("MIDI import failed", &err.to_string());
                return;
            }
        };
        match crate::midi_import::parse(&bytes) {
            Ok(imported) => {
                let assignments = imported
                    .tracks
                    .iter()
                    .map(|_| MidiImportAssignment {
                        kind: DeviceKind::Synth,
                        skip: false,
                        patch: None,
                    })
                    .collect();
                self.midi_import = Some(MidiImportDialog {
                    apply_tempo: imported.tempo_bpm.is_some(),
                    apply_time_sig: imported.time_sig.is_some(),
                    imported,
                    assignments,
                });
            }
            Err(err) => crate::widgets::error_box("MIDI import failed", &err),
        }
    }

    /// Renders the MIDI import dialog if one is open, and performs the
    /// actual rack/song mutation when the user confirms: one new device
    /// (+ optional patch) per non-skipped track, each becoming a track
    /// with one clip holding that track's notes.
    fn show_midi_import_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = &mut self.midi_import else {
            return;
        };
        let mut close = false;
        let mut confirmed = false;
        egui::Window::new("Import MIDI - assign devices")
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} track(s) with notes. Pick a device for each (or Skip), optionally load a patch, then Import.",
                    dialog.imported.tracks.len()
                ));
                if let Some(bpm) = dialog.imported.tempo_bpm {
                    ui.checkbox(&mut dialog.apply_tempo, format!("Apply file tempo ({bpm:.1} BPM)"));
                }
                if let Some((num, den)) = dialog.imported.time_sig {
                    ui.checkbox(&mut dialog.apply_time_sig, format!("Apply file time signature ({num}/{den})"));
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (i, (track, assignment)) in dialog.imported.tracks.iter().zip(dialog.assignments.iter_mut()).enumerate() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut assignment.skip, "Skip");
                            ui.add_sized(
                                [140.0, 18.0],
                                egui::Label::new(format!("{} ({} notes)", track.name, track.notes.len())),
                            );
                            ui.add_enabled_ui(!assignment.skip, |ui| {
                                egui::ComboBox::from_id_salt(("midi_import_kind", i))
                                    .selected_text(devices::name(assignment.kind))
                                    .show_ui(ui, |ui| {
                                        for &kind in devices::ALL_KINDS.iter().filter(|&&k| devices::playable(k) && !devices::is_player(k) && k != DeviceKind::AudioTrack) {
                                            ui.selectable_value(&mut assignment.kind, kind, devices::name(kind));
                                        }
                                    });
                                let patch_label = assignment
                                    .patch
                                    .as_ref()
                                    .and_then(|p| p.file_stem())
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "Load Patch...".into());
                                if ui.button(patch_label).clicked()
                                    && let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Pengo patch", &[project::PATCH_EXTENSION])
                                        .pick_file()
                                {
                                    match project::load_patch(&path) {
                                        Ok(patch) if patch.kind == assignment.kind => {
                                            assignment.patch = Some(path);
                                        }
                                        Ok(patch) => crate::widgets::error_box(
                                            "Patch not applied",
                                            &format!(
                                                "This patch is for {:?}, but the track is assigned to {:?}.",
                                                patch.kind, assignment.kind
                                            ),
                                        ),
                                        Err(err) => crate::widgets::error_box("Patch load failed", &err),
                                    }
                                }
                            });
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Import").clicked() {
                        confirmed = true;
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if confirmed {
            self.apply_midi_import();
        }
        if close {
            self.midi_import = None;
        }
    }

    fn apply_midi_import(&mut self) {
        let Some(dialog) = self.midi_import.take() else {
            return;
        };
        if dialog.apply_tempo && let Some(bpm) = dialog.imported.tempo_bpm {
            self.transport.tempo_bpm = bpm;
        }
        if dialog.apply_time_sig && let Some(sig) = dialog.imported.time_sig {
            self.transport.time_sig = sig;
        }
        for (track, assignment) in dialog.imported.tracks.into_iter().zip(dialog.assignments) {
            if assignment.skip {
                continue;
            }
            let device = self.rack.add_device(assignment.kind);
            if let Some(patch_path) = &assignment.patch {
                match project::load_patch(patch_path) {
                    Ok(patch) => {
                        if let Err(err) = project::apply_patch_in(&mut self.rack, device, patch) {
                            crate::widgets::error_box("Patch not applied", &err);
                        }
                    }
                    Err(err) => crate::widgets::error_box("Patch load failed", &err),
                }
            }
            // `sync_tracks` (called every frame) would create this track
            // anyway, but doing it now lets the clip be attached
            // immediately instead of waiting a frame for an empty one.
            self.song.sync_tracks(&self.rack);
            if let Some(t) = self.song.track_mut(device) {
                t.clips.push(Clip {
                    start: 0.0,
                    length: track.length_beats,
                    notes: track.notes,
                    audio: None,
                    controls: Vec::new(),
                });
            }
        }
        self.recompile_and_push();
    }

    fn new_project(&mut self, ctx: &Context) {
        self.rack = Rack::new();
        self.song = Song::default();
        self.mixer = MixerState::default();
        self.transport.apply_loaded(120.0, true, 0.0, 32.0, true, (4, 4));
        self.after_project_change();
        self.project_path = None;
        self.set_title(ctx);
    }

    fn run_file_action(&mut self, action: FileAction, ctx: &Context) {
        match action {
            FileAction::Save => self.save_project(ctx, false),
            FileAction::SaveAs => self.save_project(ctx, true),
            FileAction::Open => self.open_project(ctx),
            FileAction::New => self.new_project(ctx),
            FileAction::Export => self.export_wav(false),
            FileAction::ExportStems => self.export_wav(true),
            FileAction::ExportMidiSong => self.export_midi_song(),
            FileAction::ExportMidiTrack => self.export_midi_track(),
            FileAction::ImportMidi => self.import_midi(),
            FileAction::Copy => self.seq_ui.copy_selected(&self.song),
            FileAction::Paste => {
                // Note paste (into the open clip) wins when notes were
                // copied last; otherwise paste the clip at the
                // playhead's bar onto the selected track.
                let changed = if self
                    .seq_ui
                    .paste_notes(&mut self.song, self.transport.position_beats)
                {
                    true
                } else {
                    let at = (self.transport.position_beats
                        / self.transport.bar_beats())
                    .floor()
                        * self.transport.bar_beats();
                    self.seq_ui.paste(&mut self.song, self.rack_ui.selected, at)
                };
                if changed {
                    self.push_song();
                }
            }
            FileAction::Duplicate => {
                if self.seq_ui.duplicate_selected(&mut self.song) {
                    self.push_song();
                }
            }
            FileAction::Undo => {
                let current = crate::undo::Snapshot::capture(
                    &self.rack,
                    &self.song,
                    &self.transport,
                    &self.mixer,
                );
                if let Some(restored) = self.undo.undo(current) {
                    self.apply_snapshot(restored);
                }
            }
            FileAction::Redo => {
                let current = crate::undo::Snapshot::capture(
                    &self.rack,
                    &self.song,
                    &self.transport,
                    &self.mixer,
                );
                if let Some(restored) = self.undo.redo(current) {
                    self.apply_snapshot(restored);
                }
            }
        }
    }

    /// Restores an undo/redo snapshot into the live model and pushes it to
    /// the engine - deliberately `recompile_and_push`, not
    /// `after_project_change`: undoing a knob tweak shouldn't also clear
    /// device selection or an open piano-roll clip the way loading a whole
    /// new project does.
    fn apply_snapshot(&mut self, snapshot: crate::undo::Snapshot) {
        snapshot.apply(&mut self.rack, &mut self.song, &mut self.transport, &mut self.mixer);
        self.recompile_and_push();
        // Reused plugin instances keep their state across recompiles, so
        // restored param values must be written into them explicitly (undo
        // covers the panel params only - not plugin-internal state).
        for device in &self.rack.devices {
            if device.kind == DeviceKind::PluginHost {
                crate::plugin_host::push_params(device.id, &device.params);
            }
        }
    }

    /// Fold each live plugin's full state (and current param values) into
    /// its rack device so the project file saves what the plugin actually
    /// sounds like - the blob covers everything its GUI changed, including
    /// things no exposed parameter reports.
    fn capture_plugin_states(&mut self) {
        for device in &mut self.rack.devices {
            if device.kind != DeviceKind::PluginHost {
                continue;
            }
            if let Some(blob) = crate::plugin_host::state_b64(device.id) {
                device.plugin_state = Some(blob);
                crate::plugin_host::refresh_params(device.id, &mut device.params);
            }
        }
    }

    /// Reset session state and push the whole model to the engine.
    fn after_project_change(&mut self) {
        self.take = None;
        self.seq_ui.waves.clear();
        // A new/opened project must not inherit the previous project's live
        // plugin instances (same device ids are common) - drop them so the
        // compile loads fresh ones with this project's saved state.
        crate::editor::close_all();
        crate::plugin_host::clear_all();
        self.rack_ui.selected = None;
        self.seq_ui.open_clip = None;
        self.rec_active.clear();
        self.rec_done.clear();
        self.rec_controls.clear();
        self.undo.clear();
        self.recompile_and_push();
    }

    /// Recompiles the graph (topology/device content changed) and pushes
    /// both it and the song to the engine - the shared tail of any
    /// operation that adds/changes devices or tracks, without resetting
    /// session state (selection, open clip, in-progress recording) the
    /// way `after_project_change` does for a full new/opened project.
    fn recompile_and_push(&mut self) {
        let Some(sr) = self.transport.engine_mut().map(|e| e.sample_rate) else {
            return;
        };
        let graph = self.rack.compile(sr, &mut self.sample_cache);
        let song = self.compile_song();
        self.automated = self.lane_keys();
        if let Some(engine) = self.transport.engine_mut() {
            engine.push_graph(graph);
            engine.push_song(song);
            self.mixer.push_all(engine);
        }
        self.sync_plugin_instances();
    }

    /// Close editors and release plugin instances for devices that no longer
    /// exist or whose plugin slot changed. Must follow any graph compile -
    /// compiling is what loads/swaps instances in the first place.
    fn sync_plugin_instances(&self) {
        let alive: Vec<(DeviceId, Option<PathBuf>)> = self
            .rack
            .devices
            .iter()
            .filter(|d| d.kind == DeviceKind::PluginHost)
            .map(|d| (d.id, d.samples.first().cloned().flatten()))
            .collect();
        // Editors first: an open editor must detach before its instance drops.
        crate::editor::close_stale(&alive);
        crate::plugin_host::prune(&alive);
    }

    fn push_song(&mut self) {
        // A control whose lane just went away goes back to where its knob is.
        let lanes = self.lane_keys();
        let dropped: Vec<_> =
            self.automated.iter().filter(|key| !lanes.contains(key)).copied().collect();
        self.restore_controls(&dropped);
        self.automated = lanes;
        let compiled = self.compile_song();
        if let Some(engine) = self.transport.engine_mut() {
            engine.push_song(compiled);
        }
    }

    /// The song ready for the engine, with its recorded clips loaded (and
    /// handed to the sequencer to draw).
    fn compile_song(&mut self) -> Box<crate::song::CompiledSong> {
        let compiled = self.song.compile_with_audio(&mut self.sample_cache);
        for file in self.song.tracks.iter().flat_map(|t| &t.clips).filter_map(|c| c.audio.as_ref()) {
            if let Some(data) = self.sample_cache.get_or_load(file) {
                self.seq_ui.waves.insert(file.clone(), data);
            }
        }
        compiled
    }

    /// Start, feed and finish the audio take. Records while REC is on, the
    /// transport runs and an Audio Track is selected.
    fn record_audio(&mut self) {
        let playing = self.transport.playing;
        let armed = playing && self.transport.record_armed;
        let position = self.transport.position_beats;
        let tempo = self.transport.tempo_bpm;
        let output_delay = self.transport.engine_mut().map_or(0.0, |e| e.output_delay());
        if let Some((take, last)) = &mut self.take {
            take.drain(position, tempo, output_delay);
            // A position that went backwards is the loop wrapping, or a seek.
            let wrapped = position < *last;
            *last = position.max(*last);
            if wrapped {
                let end = self.transport.loop_enabled.then_some(self.transport.loop_end_beats);
                let end = end.unwrap_or(*last);
                self.take_blocked = true;
                self.finish_take(Some(end));
            } else if !armed {
                self.finish_take(None);
            }
        } else if armed && !self.take_blocked {
            let selected = self.rack_ui.selected.and_then(|id| self.rack.device(id));
            if let Some(device) = selected.filter(|d| d.kind == DeviceKind::AudioTrack) {
                let input = device.params.get(1).copied().unwrap_or(0.0) as usize;
                let id = device.id;
                match self.test_input.take().map(Ok).unwrap_or_else(record::open_input) {
                    Ok(capture) => {
                        self.take = Some((record::Take::new(id, capture, input), position));
                    }
                    Err(err) => {
                        self.take_blocked = true;
                        crate::widgets::error_box("Can't record audio", &err);
                    }
                }
            }
        }
        if !playing {
            self.take_blocked = false;
        }
        self.seq_ui.recording = self.take.as_ref().map(|(take, _)| {
            let beats = take.seconds() * tempo / 60.0;
            (take.device, (position - beats).max(0.0))
        });
    }

    /// Open the input while any Audio Track has MONITOR on, close it after.
    fn update_monitoring(&mut self) {
        let wanted = self.rack.devices.iter().any(|d| {
            d.kind == DeviceKind::AudioTrack && d.params.get(2).is_some_and(|&m| m >= 0.5)
        });
        if !wanted {
            self.monitor_failed = false;
        }
        if wanted == self.monitoring.is_some() || (wanted && self.monitor_failed) {
            return;
        }
        let Some(engine) = self.transport.engine_mut() else { return };
        if !wanted {
            engine.send(engine::Command::Monitor(None));
            self.monitoring = None;
            return;
        }
        match self.test_monitor.take().map(Ok).unwrap_or_else(record::open_input) {
            Ok(capture) => {
                let (stream, feed) = capture.into_feed();
                engine.send(engine::Command::Monitor(Some(Box::new(feed))));
                self.monitoring = Some(stream);
            }
            Err(err) => {
                self.monitor_failed = true;
                crate::widgets::error_box("Can't monitor the input", &err);
            }
        }
    }

    pub fn is_monitoring(&self) -> bool {
        self.monitoring.is_some()
    }

    /// Monitor `capture` instead of the sound card (tests).
    pub fn set_monitor_source(&mut self, capture: record::Capture) {
        self.test_monitor = Some(capture);
    }

    fn finish_take(&mut self, end: Option<f64>) {
        let Some((take, _)) = self.take.take() else { return };
        let device = take.device;
        match take.finish(&self.record_dir, self.transport.tempo_bpm, end) {
            Ok(Some(done)) => {
                let before = self.snapshot();
                if let Some(track) = self.song.track_mut(device) {
                    track.clips.push(Clip {
                        start: done.start,
                        length: done.length,
                        notes: Vec::new(),
                        audio: Some(done.file),
                        controls: Vec::new(),
                    });
                    self.undo.add_step(before, self.snapshot());
                    self.push_song();
                }
            }
            Ok(None) => crate::widgets::error_box(
                "Nothing recorded",
                "No sound arrived from the input. Check the system's default input device.",
            ),
            Err(err) => crate::widgets::error_box("Recording failed", &err),
        }
    }

    /// Record from `capture` into `dir` instead of the sound card (tests).
    pub fn set_record_source(&mut self, capture: record::Capture, dir: PathBuf) {
        self.test_input = Some(capture);
        self.record_dir = dir;
    }

    fn lane_keys(&self) -> Vec<(DeviceId, usize)> {
        self.song.lanes.iter().map(|l| (l.device, l.param)).collect()
    }

    /// Send the engine the on-screen value of each control, undoing whatever
    /// automation last set it to.
    fn restore_controls(&mut self, keys: &[(DeviceId, usize)]) {
        // A Combinator rotary also moves what it drives, so those controls go
        // back afterwards.
        let driven: Vec<(DeviceId, usize)> = keys
            .iter()
            .flat_map(|&(device, rotary)| {
                let routes = self.rack.device(device).and_then(|d| d.combi.as_ref());
                routes.into_iter().flat_map(move |c| {
                    c.routes.iter().filter(move |r| r.rotary == rotary).map(|r| (r.device, r.param))
                })
            })
            .collect();
        for &(device, param) in keys.iter().chain(&driven) {
            let command = if device == HARDWARE_ID {
                self.mixer.value_mut(param).map(|v| engine::Command::SetMixer {
                    channel: param / 8,
                    param: param % 8,
                    value: *v,
                })
            } else {
                self.rack
                    .device(device)
                    .and_then(|d| d.params.get(param))
                    .map(|&value| engine::Command::SetParam { device, param, value })
            };
            if let (Some(command), Some(engine)) = (command, self.transport.engine_mut()) {
                engine.send(command);
            }
        }
    }

    /// Knobs and faders moved this frame: create a lane when asked, and write
    /// the movement into one while recording.
    fn handle_touched(&mut self, touched: Vec<Touched>) {
        let recording = self.transport.playing && self.transport.record_armed;
        let beat = self.transport.position_beats;
        let mut changed = false;
        for t in touched {
            if t.control.add_lane {
                let lane = self.song.lane_mut(&t);
                if lane.points.is_empty() {
                    lane.set_point(0.0, t.value);
                }
                self.show_sequencer = true;
                changed = true;
            } else if recording {
                let key = (t.device, t.param);
                let lane = self.song.lane_mut(&t);
                let last = match self.rec_lanes.get(&key) {
                    // Still the same drag, and the loop hasn't wrapped.
                    Some(&last) if last <= beat => {
                        lane.overwrite(last, beat, t.value);
                        beat
                    }
                    // A new movement: anchor the old value, so the lane
                    // jumps here instead of ramping from the last point.
                    _ => {
                        let old = lane.value_at(beat).unwrap_or(t.old);
                        lane.set_point(beat, old);
                        lane.overwrite(beat, beat + 0.001, t.value);
                        beat + 0.001
                    }
                };
                self.rec_lanes.insert(key, last);
                changed = true;
            }
        }
        if changed {
            self.push_song();
        }
    }

    fn snapshot(&self) -> crate::undo::Snapshot {
        crate::undo::Snapshot::capture(&self.rack, &self.song, &self.transport, &self.mixer)
    }

    /// Turn the finished take into a clip on each recorded device's track.
    fn flush_recording(&mut self) {
        let before = self.snapshot();
        let position = self.transport.position_beats;
        for ((device, key), (start, velocity)) in self.rec_active.drain() {
            self.rec_done.push((device, key, start, (position - start).max(0.125), velocity));
        }
        let bar = self.transport.bar_beats();
        let mut take = std::mem::take(&mut self.rec_done);
        take.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.total_cmp(&b.2)));
        let controls = std::mem::take(&mut self.rec_controls);
        let mut devices: Vec<_> = take.iter().map(|n| n.0).chain(controls.iter().map(|c| c.0)).collect();
        devices.sort_unstable();
        devices.dedup();
        let mut changed = false;
        for device in devices {
            let notes: Vec<_> = take.iter().filter(|n| n.0 == device).collect();
            let moves: Vec<_> = controls.iter().filter(|c| c.0 == device).collect();
            let beats = notes.iter().map(|n| n.2).chain(moves.iter().map(|c| c.1));
            let first = beats.clone().fold(f64::MAX, f64::min);
            let last = notes.iter().map(|n| n.2 + n.3).fold(0.0f64, f64::max);
            // A move on a bar line needs the bar it opens.
            let last_move = moves.iter().map(|c| c.1 + 1e-6).fold(0.0f64, f64::max);
            let clip_start = (first / bar).floor() * bar;
            let clip_end = (last.max(last_move) / bar).ceil() * bar;
            if let Some(track) = self.song.track_mut(device) {
                track.clips.push(Clip {
                    start: clip_start,
                    length: clip_end - clip_start,
                    notes: notes
                        .iter()
                        .map(|&&(_, key, start, length, velocity)| Note {
                            key,
                            start: start - clip_start,
                            length,
                            velocity,
                        })
                        .collect(),
                    audio: None,
                    controls: moves
                        .iter()
                        .map(|&&(_, beat, cc, value)| ControlPoint { start: beat - clip_start, cc, value })
                        .collect(),
                });
                changed = true;
            }
        }
        if changed {
            self.undo.add_step(before, self.snapshot());
            self.push_song();
        }
    }

    /// The rack, for the windowless UI tests.
    pub fn rack(&self) -> &Rack {
        &self.rack
    }

    /// The song as it stands, for tests.
    pub fn song(&self) -> &Song {
        &self.song
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Area {
    Mixer,
    Rack,
    Sequencer,
}

impl Drop for PengoApp {
    fn drop(&mut self) {
        // Plugin views must detach before their instances are torn down.
        crate::editor::close_all();
    }
}

impl eframe::App for PengoApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Capture undo state before anything this frame can mutate it -
        // must run before `handle_keys` (Space/L mutate transport state)
        // and before any area draws. See `maybe_resolve` at the bottom.
        {
            let (rack, song, transport, mixer, undo) =
                (&self.rack, &self.song, &self.transport, &self.mixer, &mut self.undo);
            undo.maybe_capture(&ctx, || crate::undo::Snapshot::capture(rack, song, transport, mixer));
        }
        self.handle_keys(&ctx);
        // Hardware MIDI input isn't gated behind `egui_wants_keyboard_input`
        // like QWERTY/shortcuts are - it has nothing to do with UI keyboard
        // focus, a physical keyboard should always reach the target device.
        self.drain_midi_input();

        // Floating plugin-editor windows: handle close/resize events and
        // fold knob gestures made in a plugin's own GUI back into the
        // device's params, so projects and patches save what you hear.
        // These don't go to the engine (the plugin already has the values)
        // and don't create undo steps.
        for (device, param, value) in crate::editor::pump() {
            if let Some(device) = self.rack.devices.iter_mut().find(|d| d.id == device)
                && let Some(slot) = device.params.get_mut(param)
            {
                *slot = value;
                device.patch_dirty = true;
            }
        }
        if crate::editor::any_open() {
            // The editor windows live outside egui: keep frames coming so
            // their events are pumped even when Pengo's own UI is idle.
            // ~60Hz: VSTGUI editors animate via our IRunLoop timers, which
            // only fire as often as this pump runs.
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        self.show_midi_import_dialog(&ctx);

        self.transport.sync_from_engine();
        if let Some(engine) = self.transport.engine_mut() {
            engine.collect_trash();
        }
        let dt = ctx.input(|i| i.stable_dt) as f64;
        self.transport.advance_fallback(dt);
        if self.transport.playing || self.show_mixer || self.midi_conn.is_some() {
            // Mixer meters animate even when the transport is stopped;
            // a connected MIDI input needs continuous polling too, or a
            // played note could sit unnoticed until the next repaint.
            //
            // Plain request_repaint(), NOT a fixed-interval
            // request_repaint_after(): a hardcoded interval (16ms was tried
            // here) fights the display's own vsync pacing - on a 144Hz
            // panel, 16ms isn't a clean multiple of the ~6.94ms frame
            // period, so frames land at irregular offsets from vsync and
            // the playhead/knobs visibly judder instead of gliding. Plain
            // request_repaint() lets the backend present at the display's
            // real refresh rate, whatever it is. It also never showed a
            // measurable CPU cost over the interval version in ground-truth
            // testing (ps's %CPU column misleadingly suggested one, but
            // that's a lifetime-average artifact, not a live rate - see the
            // /proc-delta measurements from this investigation).
            ctx.request_repaint();
        }

        // Track list mirrors the rack; finish any take when playback stops.
        if self.song.sync_tracks(&self.rack) {
            self.push_song();
        }
        self.record_audio();
        self.update_monitoring();
        if self.prev_playing && !self.transport.playing {
            self.flush_recording();
            let automated = self.automated.clone();
            self.restore_controls(&automated);
        }
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.rec_lanes.clear();
        }
        self.prev_playing = self.transport.playing;

        egui::Panel::bottom("transport")
            .exact_size(56.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::APP_BG)
                    .stroke(egui::Stroke::new(1.0, theme::PANEL_EDGE)),
            )
            .show(ui, |ui| {
                self.transport
                    .ui(ui, &mut self.song, self.rack_ui.selected)
            });

        // Visible areas stack vertically in Reason's order: Mixer, Rack,
        // Sequencer. The last visible one fills the remaining space as the
        // central panel; the ones above it are resizable.
        let visible: Vec<Area> = [
            (Area::Mixer, self.show_mixer),
            (Area::Rack, self.show_rack),
            (Area::Sequencer, self.show_sequencer),
        ]
        .into_iter()
        .filter_map(|(a, on)| on.then_some(a))
        .collect();

        for (i, area) in visible.iter().enumerate() {
            let is_last = i == visible.len() - 1;
            if is_last {
                egui::CentralPanel::default().show(ui, |ui| self.area_ui(*area, ui));
            } else {
                egui::Panel::top(match area {
                    Area::Mixer => "area_mixer",
                    Area::Rack => "area_rack",
                    Area::Sequencer => "area_sequencer",
                })
                .resizable(true)
                .default_size(300.0)
                .min_size(120.0)
                .show(ui, |ui| self.area_ui(*area, ui));
            }
        }

        if visible.is_empty() {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label("All areas hidden - F5 Mixer, F6 Rack, F7 Sequencer");
                });
            });
        }

        // Resolve any pending undo capture now that every area has had a
        // chance to mutate state this frame (see the top of this method).
        {
            let (rack, song, transport, mixer, undo) =
                (&self.rack, &self.song, &self.transport, &self.mixer, &mut self.undo);
            undo.maybe_resolve(&ctx, || crate::undo::Snapshot::capture(rack, song, transport, mixer));
        }
    }
}

impl PengoApp {
    fn area_ui(&mut self, area: Area, ui: &mut Ui) {
        match area {
            Area::Mixer => {
                let engine = self.transport.engine_mut();
                let touched = self.mixer.ui(&self.rack, engine, ui);
                self.handle_touched(touched);
                if let Some((channel, kind)) = self.mixer.insert_request.take() {
                    match kind {
                        Some(kind) => drop(self.rack.add_insert(channel, kind)),
                        None => drop(self.rack.remove_insert(channel)),
                    }
                    if let Some(sr) = self.transport.engine_mut().map(|e| e.sample_rate) {
                        let graph = self.rack.compile(sr, &mut self.sample_cache);
                        if let Some(engine) = self.transport.engine_mut() {
                            engine.push_graph(graph);
                            self.sync_plugin_instances();
                        }
                    }
                }
            }
            Area::Rack => {
                let engine = self.transport.engine_mut();
                let out = self.rack_ui.ui(
                    &mut self.rack,
                    &mut self.sample_cache,
                    engine,
                    &self.undo,
                    self.midi_port_name.as_deref(),
                    ui,
                );
                if let Some(action) = out.midi_action {
                    self.run_midi_action(action);
                }
                if let Some(action) = out.file_action {
                    let ctx = ui.ctx().clone();
                    self.run_file_action(action, &ctx);
                    return;
                }
                let sr = self.transport.engine_mut().map(|e| e.sample_rate);
                if let Some(sr) = sr {
                    let graph = out
                        .topology_changed
                        .then(|| self.rack.compile(sr, &mut self.sample_cache));
                    if let Some(engine) = self.transport.engine_mut() {
                        for (device, param, value) in out.param_changes {
                            engine.send(engine::Command::SetParam {
                                device,
                                param,
                                value,
                            });
                        }
                        if let Some(graph) = graph {
                            engine.push_graph(graph);
                            self.sync_plugin_instances();
                        }
                    }
                }
                self.handle_touched(out.touched);
            }
            Area::Sequencer => {
                let changed = self.seq_ui.ui(
                    &mut self.song,
                    &self.rack,
                    &mut self.transport,
                    &mut self.rack_ui.selected,
                    ui,
                );
                if changed {
                    self.push_song();
                }
            }
        }
    }

    /// QWERTY piano: two octaves, Z row from C3 and Q row from C4.
    fn note_for_key(key: Key) -> Option<u8> {
        use Key::*;
        Some(match key {
            Z => 48,
            S => 49,
            X => 50,
            D => 51,
            C => 52,
            V => 53,
            G => 54,
            B => 55,
            H => 56,
            N => 57,
            J => 58,
            M => 59,
            Q => 60,
            Num2 => 61,
            W => 62,
            Num3 => 63,
            E => 64,
            R => 65,
            Num5 => 66,
            T => 67,
            Num6 => 68,
            Y => 69,
            Num7 => 70,
            U => 71,
            I => 72,
            _ => return None,
        })
    }

    fn handle_notes(&mut self, ctx: &Context) {
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            if let egui::Event::Key {
                key,
                pressed,
                repeat: false,
                modifiers,
                ..
            } = event
                && !(modifiers.ctrl || modifiers.command)
                && let Some(note) = Self::note_for_key(key)
                && let Some(selected) = self.rack_ui.selected
            {
                self.dispatch_note(selected, note, 1.0, pressed);
            }
        }
    }

    /// Sends one note on/off to a device (a no-op if it isn't playable), and
    /// records it into the open take if the transport is playing and
    /// armed. Shared by the QWERTY passthrough (`handle_notes`, always
    /// velocity 1.0) and hardware MIDI input (`drain_midi_input`, real
    /// velocity).
    fn dispatch_note(&mut self, device: DeviceId, note: u8, velocity: f32, pressed: bool) {
        let playable = self
            .rack
            .device(device)
            .is_some_and(|d| crate::devices::playable(d.kind) && d.kind != DeviceKind::AudioTrack);
        if !playable {
            return;
        }
        let recording = self.transport.playing && self.transport.record_armed;
        let position = self.transport.position_beats;
        let via_cv = self.song.tracks.iter().any(|t| t.device == device && t.via_cv);
        let Some(engine) = self.transport.engine_mut() else {
            return;
        };
        if pressed {
            engine.send(if via_cv {
                engine::Command::SeqNoteOn { device, note, velocity }
            } else {
                engine::Command::NoteOn { device, note, velocity }
            });
        } else {
            // Both, so flipping CV while a key is down can't leave it stuck.
            engine.send(engine::Command::NoteOff { device, note });
            engine.send(engine::Command::SeqNoteOff { device, note });
        }
        if recording {
            if pressed {
                self.rec_active.insert((device, note), (position, velocity));
            } else if let Some((start, velocity)) = self.rec_active.remove(&(device, note)) {
                self.rec_done.push((device, note, start, (position - start).max(0.125), velocity));
            }
        }
    }

    fn handle_keys(&mut self, ctx: &Context) {
        // Ignore shortcuts while typing in a text field.
        if ctx.text_edit_focused() {
            return;
        }
        // Tab flips the rack, but egui also uses it to focus a button, which
        // would then take Space and friends. Nothing else wants that focus.
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        self.handle_notes(ctx);

        // File shortcuts collected inside the input lock, executed outside
        // (the dialogs block).
        let mut file_action = None;
        ctx.input(|i| {
            if i.modifiers.ctrl || i.modifiers.command {
                if i.key_pressed(Key::C) {
                    file_action = Some(FileAction::Copy);
                }
                if i.key_pressed(Key::V) {
                    file_action = Some(FileAction::Paste);
                }
                if i.key_pressed(Key::D) {
                    file_action = Some(FileAction::Duplicate);
                }
                if i.key_pressed(Key::S) {
                    file_action = Some(if i.modifiers.shift {
                        FileAction::SaveAs
                    } else {
                        FileAction::Save
                    });
                }
                if i.key_pressed(Key::O) {
                    file_action = Some(FileAction::Open);
                }
                if i.key_pressed(Key::N) {
                    file_action = Some(FileAction::New);
                }
                if i.key_pressed(Key::E) {
                    file_action = Some(if i.modifiers.shift {
                        FileAction::ExportStems
                    } else {
                        FileAction::Export
                    });
                }
                if i.key_pressed(Key::M) {
                    file_action = Some(if i.modifiers.shift {
                        FileAction::ExportMidiTrack
                    } else {
                        FileAction::ExportMidiSong
                    });
                }
                if i.key_pressed(Key::I) {
                    file_action = Some(FileAction::ImportMidi);
                }
                if i.key_pressed(Key::Z) {
                    file_action = Some(if i.modifiers.shift {
                        FileAction::Redo
                    } else {
                        FileAction::Undo
                    });
                }
                if i.key_pressed(Key::Y) {
                    file_action = Some(FileAction::Redo);
                }
            }
        });
        if let Some(action) = file_action {
            self.run_file_action(action, ctx);
            return;
        }

        let mut delete_pressed = false;
        ctx.input(|i| {
            if i.modifiers.ctrl || i.modifiers.command {
                return;
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                delete_pressed = true;
            }
            if i.key_pressed(Key::F5) {
                self.show_mixer = !self.show_mixer;
            }
            if i.key_pressed(Key::F6) {
                self.show_rack = !self.show_rack;
            }
            if i.key_pressed(Key::F7) {
                self.show_sequencer = !self.show_sequencer;
            }
            if i.key_pressed(Key::Space) {
                self.transport.play_stop();
            }
            if i.key_pressed(Key::L) {
                self.transport.toggle_loop();
            }
            if i.key_pressed(Key::Tab) && self.show_rack {
                self.rack_ui.rear = !self.rack_ui.rear;
            }
        });

        if delete_pressed && self.seq_ui.delete_selection(&mut self.song) {
            self.push_song();
        }
    }
}
