use crate::export::{self, ExportSpec};
use crate::mixer_ui::MixerState;
use crate::project::{self, Project, ProjectRef};
use crate::rack_ui::RackUi;
use crate::sample::SampleCache;
use crate::seq_ui::SeqUi;
use crate::song::{Clip, Note, Song};
use crate::{engine, graph::DeviceId, graph::Rack, theme, transport::Transport};
use egui::{Context, Key, Ui};
use std::collections::HashMap;
use std::path::PathBuf;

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
    Copy,
    Paste,
    Duplicate,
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
    /// Live recording state: held keys -> start beat, finished notes,
    /// and the device the take belongs to.
    rec_active: HashMap<u8, f64>,
    rec_done: Vec<(u8, f64, f64)>,
    rec_device: Option<DeviceId>,
    prev_playing: bool,
    project_path: Option<PathBuf>,
    sample_cache: SampleCache,
    /// Keeps the cpal stream alive for the app's lifetime.
    _engine: Option<engine::Engine>,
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
            rec_active: HashMap::new(),
            rec_done: Vec::new(),
            rec_device: None,
            prev_playing: false,
            project_path: None,
            sample_cache: SampleCache::default(),
            _engine: engine,
        }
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
                self.song = p.song;
                self.mixer.levels = p.mixer_levels;
                self.mixer.pans = p.mixer_pans;
                self.mixer.mutes = p.mixer_mutes;
                self.mixer.solos = p.mixer_solos;
                self.mixer.master = p.mixer_master;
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
        let Some(path) = rfd::FileDialog::new()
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
        }
    }

    /// Reset session state and push the whole model to the engine.
    fn after_project_change(&mut self) {
        self.rack_ui.selected = None;
        self.seq_ui.open_clip = None;
        self.rec_active.clear();
        self.rec_done.clear();
        self.rec_device = None;
        let Some(sr) = self.transport.engine_mut().map(|e| e.sample_rate) else {
            return;
        };
        let graph = self.rack.compile(sr, &mut self.sample_cache);
        let song = self.song.compile();
        if let Some(engine) = self.transport.engine_mut() {
            engine.push_graph(graph);
            engine.push_song(song);
            self.mixer.push_all(engine);
        }
    }

    fn push_song(&mut self) {
        let compiled = self.song.compile();
        if let Some(engine) = self.transport.engine_mut() {
            engine.push_song(compiled);
        }
    }

    /// Turn the finished take into a clip on the recorded device's track.
    fn flush_recording(&mut self) {
        let position = self.transport.position_beats;
        for (key, start) in self.rec_active.drain() {
            self.rec_done.push((key, start, (position - start).max(0.125)));
        }
        let Some(device) = self.rec_device.take() else {
            self.rec_done.clear();
            return;
        };
        if self.rec_done.is_empty() {
            return;
        }
        let first = self.rec_done.iter().map(|n| n.1).fold(f64::MAX, f64::min);
        let last = self
            .rec_done
            .iter()
            .map(|n| n.1 + n.2)
            .fold(0.0f64, f64::max);
        let bar = self.transport.bar_beats();
        let clip_start = (first / bar).floor() * bar;
        let clip_end = (last / bar).ceil() * bar;
        let notes = self
            .rec_done
            .drain(..)
            .map(|(key, start, length)| Note {
                key,
                start: start - clip_start,
                length,
                velocity: 1.0,
            })
            .collect();
        if let Some(track) = self.song.track_mut(device) {
            track.clips.push(Clip {
                start: clip_start,
                length: clip_end - clip_start,
                notes,
            });
            self.push_song();
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Area {
    Mixer,
    Rack,
    Sequencer,
}

impl eframe::App for PengoApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_keys(&ctx);

        self.transport.sync_from_engine();
        if let Some(engine) = self.transport.engine_mut() {
            engine.collect_trash();
        }
        let dt = ctx.input(|i| i.stable_dt) as f64;
        self.transport.advance_fallback(dt);
        if self.transport.playing || self.show_mixer {
            // Mixer meters animate even when the transport is stopped.
            ctx.request_repaint();
        }

        // Track list mirrors the rack; finish any take when playback stops.
        if self.song.sync_tracks(&self.rack) {
            self.push_song();
        }
        if self.prev_playing && !self.transport.playing {
            self.flush_recording();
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
    }
}

impl PengoApp {
    fn area_ui(&mut self, area: Area, ui: &mut Ui) {
        match area {
            Area::Mixer => {
                let engine = self.transport.engine_mut();
                self.mixer.ui(&self.rack, engine, ui);
            }
            Area::Rack => {
                let out = self.rack_ui.ui(&mut self.rack, &mut self.sample_cache, ui);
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
                        }
                    }
                }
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
        let Some(selected) = self.rack_ui.selected else {
            return;
        };
        let playable = self
            .rack
            .device(selected)
            .is_some_and(|d| crate::devices::playable(d.kind));
        if !playable {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let recording = self.transport.playing && self.transport.record_armed;
        let position = self.transport.position_beats;
        if let Some(engine) = self.transport.engine_mut() {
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
                {
                    engine.send(if pressed {
                        engine::Command::NoteOn {
                            device: selected,
                            note,
                            velocity: 1.0,
                        }
                    } else {
                        engine::Command::NoteOff {
                            device: selected,
                            note,
                        }
                    });
                    if recording {
                        self.rec_device = Some(selected);
                        if pressed {
                            self.rec_active.insert(note, position);
                        } else if let Some(start) = self.rec_active.remove(&note) {
                            self.rec_done
                                .push((note, start, (position - start).max(0.125)));
                        }
                    }
                }
            }
        }
    }

    fn handle_keys(&mut self, ctx: &Context) {
        // Ignore shortcuts while typing in a text field.
        if ctx.egui_wants_keyboard_input() {
            return;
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
