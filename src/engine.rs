use crate::devices::{self, DeviceKind, Smoothed};
use crate::record::{Delay, InputFeed};
use crate::graph::{CompiledGraph, DeviceId, HARDWARE_ID, MAX_BLOCK, METERS, Meters, MIXER_CHANNELS, ProcessCtx};
use crate::song::{AudioSpan, CompiledSong};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

// Audio engine (phase 2). The audio thread owns the transport clock; the UI
// talks to it through a lock-free command queue and reads position/playing
// state back through atomics. RT rules: no allocation, no locks, no I/O in
// `render` (see .claude/skills/dsp-patterns).

pub enum Command {
    Play,
    Stop,
    SetPosition(f64),
    SetTempo(f64),
    SetLoop { enabled: bool, start: f64, end: f64 },
    SetClick(bool),
    /// Start (or with None, stop) feeding the live input to the tracks.
    Monitor(Option<Box<InputFeed>>),
    SetTimeSig {
        num: u32,
        denom: u32,
    },
    SetParam {
        device: DeviceId,
        param: usize,
        value: f32,
    },
    NoteOn {
        device: DeviceId,
        note: u8,
        velocity: f32,
    },
    NoteOff {
        device: DeviceId,
        note: u8,
    },
    /// A live note on a track whose CV toggle is on: goes to the device's
    /// SEQ CV/GATE (monophonic), the same way its clips play.
    SeqNoteOn {
        device: DeviceId,
        note: u8,
        velocity: f32,
    },
    SeqNoteOff {
        device: DeviceId,
        note: u8,
    },
    /// Live pitch bend for a device, in semitones (bipolar, 0 = center).
    PitchBend {
        device: DeviceId,
        semitones: f32,
    },
    /// Live MIDI controller for a device (value normalized 0..1).
    Control {
        device: DeviceId,
        cc: u8,
        value: f32,
    },
    /// Main Mixer strip control. `channel` MIXER_CHANNELS = master.
    /// param: 0 level, 1 pan, 2 mute, 3 solo, 4 send. On the master channel
    /// 0 is the master fader and 1 the return level.
    SetMixer {
        channel: usize,
        param: usize,
        value: f32,
    },
}

/// How many instances of each Line Mixer kind can have a rack-panel meter -
/// a generous cap, not a hard device-count limit (a rack with more than this
/// many of one Line Mixer kind just won't meter the extras).
pub const LINE_MIXER_METER_POOL: usize = 4;

/// Same idea for every device's faceplate screen.
pub const SCREEN_METER_POOL: usize = 64;

pub struct Shared {
    screen_ids: [AtomicU64; SCREEN_METER_POOL],
    screen_meters: [[AtomicU32; METERS]; SCREEN_METER_POOL],
    playing: AtomicBool,
    position_bits: AtomicU64,
    /// Post-strip peak per mixer channel (f32 bits), for the UI meters.
    channel_peaks: [AtomicU32; MIXER_CHANNELS],
    /// Master L/R peaks after the master fader.
    master_peaks: [AtomicU32; 2],
    /// Device id occupying each Line Mixer 6:2 meter slot (0 = empty - real
    /// device ids start at 1, see `HARDWARE_ID`), rebuilt every callback
    /// from the current graph, paired with `mixer6_peaks` by index.
    mixer6_ids: [AtomicU64; LINE_MIXER_METER_POOL],
    mixer6_peaks: [[AtomicU32; 2]; LINE_MIXER_METER_POOL],
    /// Same, for Line Mixer 12:2 instances.
    mixer12_ids: [AtomicU64; LINE_MIXER_METER_POOL],
    mixer12_peaks: [[AtomicU32; 2]; LINE_MIXER_METER_POOL],
}

/// UI-side handle. Owns the command producer; reads state via atomics.
pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    graphs: rtrb::Producer<Box<CompiledGraph>>,
    trash: rtrb::Consumer<Box<CompiledGraph>>,
    songs: rtrb::Producer<Box<CompiledSong>>,
    song_trash: rtrb::Consumer<Box<CompiledSong>>,
    feed_trash: rtrb::Consumer<Box<InputFeed>>,
    shared: Arc<Shared>,
    output_delay: Delay,
    pub sample_rate: f64,
}

impl EngineHandle {
    pub fn send(&mut self, cmd: Command) {
        // If the queue is full the command is dropped; at 256 slots that
        // only happens if the audio thread has stalled.
        let _ = self.commands.push(cmd);
    }

    /// Swap in a newly compiled graph (on topology change).
    pub fn push_graph(&mut self, graph: Box<CompiledGraph>) {
        let _ = self.graphs.push(graph);
    }

    /// Swap in a newly compiled song (on any clip/note edit).
    pub fn push_song(&mut self, song: Box<CompiledSong>) {
        let _ = self.songs.push(song);
    }

    /// Drop graphs/songs the audio thread has discarded. Call once per UI
    /// frame - deallocation must happen here, never on the audio thread.
    pub fn collect_trash(&mut self) {
        while self.trash.pop().is_ok() {}
        while self.song_trash.pop().is_ok() {}
        while self.feed_trash.pop().is_ok() {}
    }

    /// Seconds between the engine making a sound and it reaching the
    /// speakers, as the driver reports it.
    pub fn output_delay(&self) -> f64 {
        self.output_delay.seconds()
    }

    pub fn position_beats(&self) -> f64 {
        f64::from_bits(self.shared.position_bits.load(Ordering::Relaxed))
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn channel_peak(&self, channel: usize) -> f32 {
        f32::from_bits(self.shared.channel_peaks[channel].load(Ordering::Relaxed))
    }

    pub fn master_peak(&self, side: usize) -> f32 {
        f32::from_bits(self.shared.master_peaks[side].load(Ordering::Relaxed))
    }

    /// Stereo output peak of a specific Line Mixer 6:2 device, for its
    /// faceplate meter - 0.0 if it's not currently tracked (beyond the
    /// `LINE_MIXER_METER_POOL` cap, or not actually a Line Mixer 6:2).
    pub fn screen_meters(&self, id: DeviceId) -> Meters {
        match self.shared.screen_ids.iter().position(|slot| slot.load(Ordering::Relaxed) == id) {
            Some(n) => std::array::from_fn(|i| f32::from_bits(self.shared.screen_meters[n][i].load(Ordering::Relaxed))),
            None => [0.0; METERS],
        }
    }

    pub fn mixer6_peak(&self, id: DeviceId, side: usize) -> f32 {
        find_meter(&self.shared.mixer6_ids, &self.shared.mixer6_peaks, id, side)
    }

    /// Same, for Line Mixer 12:2.
    pub fn mixer12_peak(&self, id: DeviceId, side: usize) -> f32 {
        find_meter(&self.shared.mixer12_ids, &self.shared.mixer12_peaks, id, side)
    }
}

fn find_meter(
    ids: &[AtomicU64; LINE_MIXER_METER_POOL],
    peaks: &[[AtomicU32; 2]; LINE_MIXER_METER_POOL],
    id: DeviceId,
    side: usize,
) -> f32 {
    for slot in 0..LINE_MIXER_METER_POOL {
        if ids[slot].load(Ordering::Relaxed) == id {
            return f32::from_bits(peaks[slot][side].load(Ordering::Relaxed));
        }
    }
    0.0
}

/// Keeps the cpal stream alive. Dropping this stops audio.
pub struct Engine {
    _stream: cpal::Stream,
}

pub fn start() -> Result<(Engine, EngineHandle), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("no default audio output device")?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("no default output config: {e}"))?;
    let sample_rate = supported.sample_rate() as f64;
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.into();

    let (producer, consumer) = rtrb::RingBuffer::new(256);
    let (graph_tx, graph_rx) = rtrb::RingBuffer::new(8);
    let (trash_tx, trash_rx) = rtrb::RingBuffer::new(8);
    let (song_tx, song_rx) = rtrb::RingBuffer::new(8);
    let (song_trash_tx, song_trash_rx) = rtrb::RingBuffer::new(8);
    let (feed_trash_tx, feed_trash_rx) = rtrb::RingBuffer::new(8);
    let shared = Arc::new(Shared {
        playing: AtomicBool::new(false),
        position_bits: AtomicU64::new(0.0f64.to_bits()),
        channel_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
        master_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
        screen_ids: std::array::from_fn(|_| AtomicU64::new(0)),
        screen_meters: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU32::new(0))),
        mixer6_ids: std::array::from_fn(|_| AtomicU64::new(0)),
        mixer6_peaks: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU32::new(0))),
        mixer12_ids: std::array::from_fn(|_| AtomicU64::new(0)),
        mixer12_peaks: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU32::new(0))),
    });

    let mut state = AudioState::new(
        sample_rate,
        consumer,
        graph_rx,
        trash_tx,
        song_rx,
        song_trash_tx,
        Arc::clone(&shared),
    );
    state.feed_trash = Some(feed_trash_tx);
    let output_delay = Delay::default();
    let delay = output_delay.clone();
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                let at = info.timestamp();
                delay.set(at.playback.duration_since(at.callback));
                state.render(data, channels);
            },
            |err| eprintln!("audio stream error: {err}"),
            None,
        )
        .map_err(|e| format!("failed to build output stream: {e}"))?;
    stream.play().map_err(|e| format!("failed to start stream: {e}"))?;

    Ok((
        Engine { _stream: stream },
        EngineHandle {
            commands: producer,
            graphs: graph_tx,
            trash: trash_rx,
            songs: song_tx,
            song_trash: song_trash_rx,
            feed_trash: feed_trash_rx,
            shared,
            output_delay,
            sample_rate,
        },
    ))
}

/// Metronome click voice: sine burst with exponential decay.
struct ClickVoice {
    phase: f64,
    freq: f64,
    amp: f64,
    decay: f64,
}

impl ClickVoice {
    fn silent() -> Self {
        Self {
            phase: 0.0,
            freq: 880.0,
            amp: 0.0,
            decay: 0.999,
        }
    }

    fn trigger(&mut self, downbeat: bool, sample_rate: f64) {
        self.phase = 0.0;
        self.freq = if downbeat { 1760.0 } else { 880.0 };
        self.amp = if downbeat { 0.5 } else { 0.35 };
        // ~25 ms decay time constant.
        self.decay = (-1.0 / (0.025 * sample_rate)).exp();
    }

    fn next(&mut self, sample_rate: f64) -> f32 {
        if self.amp < 1e-4 {
            return 0.0;
        }
        let v = (self.phase * std::f64::consts::TAU).sin() * self.amp;
        self.phase += self.freq / sample_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.amp *= self.decay;
        v as f32
    }
}

/// Audio-thread state. Everything preallocated; `render` is RT-safe.
struct AudioState {
    sample_rate: f64,
    commands: rtrb::Consumer<Command>,
    graphs: rtrb::Consumer<Box<CompiledGraph>>,
    trash: rtrb::Producer<Box<CompiledGraph>>,
    graph: Option<Box<CompiledGraph>>,
    songs: rtrb::Consumer<Box<CompiledSong>>,
    song_trash: rtrb::Producer<Box<CompiledSong>>,
    song: Option<Box<CompiledSong>>,
    /// Index of the next song event to dispatch.
    cursor: usize,
    control_cursor: usize,
    need_reseek: bool,
    shared: Arc<Shared>,
    playing: bool,
    tempo_bpm: f64,
    position_beats: f64,
    /// Next integer beat at which the click fires.
    next_beat: f64,
    loop_enabled: bool,
    loop_start: f64,
    loop_end: f64,
    click_enabled: bool,
    /// Time signature: beats per bar and the beat unit in quarter notes
    /// (4/denominator) - the click ticks per beat unit, accenting beat 1.
    beats_per_bar: u32,
    beat_unit: f64,
    click: ClickVoice,
    strips: [ChannelStrip; MIXER_CHANNELS],
    master_level: Smoothed,
    return_level: Smoothed,
    feed: Option<Box<InputFeed>>,
    feed_trash: Option<rtrb::Producer<Box<InputFeed>>>,
    /// Live input 1 and 2 for the block being processed.
    live: [Vec<f32>; 2],
}

/// One Main Mixer strip (audio-thread side).
struct ChannelStrip {
    level: Smoothed,
    pan: Smoothed,
    /// Smoothed 0/1 gate combining mute and solo logic (declick).
    gate: Smoothed,
    muted: bool,
    soloed: bool,
    send: f32,
}

impl ChannelStrip {
    fn new() -> Self {
        Self {
            level: Smoothed::new(0.8),
            pan: Smoothed::new(0.0),
            gate: Smoothed::new(1.0),
            muted: false,
            soloed: false,
            send: 0.0,
        }
    }
}

impl AudioState {
    fn new(
        sample_rate: f64,
        commands: rtrb::Consumer<Command>,
        graphs: rtrb::Consumer<Box<CompiledGraph>>,
        trash: rtrb::Producer<Box<CompiledGraph>>,
        songs: rtrb::Consumer<Box<CompiledSong>>,
        song_trash: rtrb::Producer<Box<CompiledSong>>,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            sample_rate,
            commands,
            graphs,
            trash,
            graph: None,
            songs,
            song_trash,
            song: None,
            cursor: 0,
            control_cursor: 0,
            need_reseek: false,
            shared,
            playing: false,
            tempo_bpm: 120.0,
            position_beats: 0.0,
            next_beat: 0.0,
            loop_enabled: true,
            loop_start: 0.0,
            loop_end: 32.0,
            click_enabled: true,
            beats_per_bar: 4,
            beat_unit: 1.0,
            click: ClickVoice::silent(),
            strips: std::array::from_fn(|_| ChannelStrip::new()),
            master_level: Smoothed::new(0.8),
            return_level: Smoothed::new(0.8),
            feed: None,
            feed_trash: None,
            live: std::array::from_fn(|_| vec![0.0; MAX_BLOCK]),
        }
    }

    /// Recompute every strip's gate after a mute/solo change.
    fn update_gates(&mut self) {
        let any_solo = self.strips.iter().any(|s| s.soloed);
        for strip in self.strips.iter_mut() {
            let audible = !strip.muted && (!any_solo || strip.soloed);
            strip.gate.target = if audible { 1.0 } else { 0.0 };
        }
    }

    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.commands.pop() {
            match cmd {
                Command::Play => {
                    self.playing = true;
                    self.arm_next_beat();
                    self.need_reseek = true;
                }
                Command::Stop => {
                    self.playing = false;
                    if let Some(graph) = &mut self.graph {
                        for node in graph.nodes.iter_mut() {
                            node.dsp.all_notes_off();
                        }
                        graph.clear_seq_notes();
                    }
                    self.reset_controls();
                }
                Command::SetPosition(beats) => {
                    self.reset_controls();
                    self.position_beats = beats.max(0.0);
                    self.arm_next_beat();
                    self.need_reseek = true;
                }
                Command::SetTempo(bpm) => self.tempo_bpm = bpm.clamp(20.0, 999.0),
                Command::SetLoop {
                    enabled,
                    start,
                    end,
                } => {
                    self.loop_enabled = enabled;
                    self.loop_start = start;
                    self.loop_end = end.max(start + 0.001);
                }
                Command::SetClick(on) => self.click_enabled = on,
                Command::SetTimeSig { num, denom } => {
                    self.beats_per_bar = num.max(1);
                    self.beat_unit = 4.0 / denom.max(1) as f64;
                    self.arm_next_beat();
                }
                Command::SetParam {
                    device,
                    param,
                    value,
                } => {
                    if let Some(graph) = &mut self.graph {
                        graph.set_param(device, param, value);
                    }
                }
                Command::NoteOn {
                    device,
                    note,
                    velocity,
                } => {
                    if let Some(graph) = &mut self.graph
                        && let Some(node) = graph.nodes.iter_mut().find(|n| n.id == device)
                    {
                        node.dsp.note_on(note, velocity);
                    }
                }
                Command::NoteOff { device, note } => {
                    if let Some(graph) = &mut self.graph
                        && let Some(node) = graph.nodes.iter_mut().find(|n| n.id == device)
                    {
                        node.dsp.note_off(note);
                    }
                }
                Command::SeqNoteOn { device, note, velocity } => {
                    if let Some(graph) = &mut self.graph {
                        graph.seq_note_on(device, note, velocity);
                    }
                }
                Command::SeqNoteOff { device, note } => {
                    if let Some(graph) = &mut self.graph {
                        graph.seq_note_off(device, note);
                    }
                }
                Command::PitchBend { device, semitones } => {
                    if let Some(graph) = &mut self.graph {
                        graph.pitch_bend(device, semitones);
                    }
                }
                Command::Control { device, cc, value } => {
                    if let Some(graph) = &mut self.graph {
                        graph.control(device, cc, value);
                    }
                }
                Command::Monitor(feed) => {
                    let old = std::mem::replace(&mut self.feed, feed);
                    if let (Some(old), Some(trash)) = (old, &mut self.feed_trash) {
                        let _ = trash.push(old);
                    }
                }
                Command::SetMixer {
                    channel,
                    param,
                    value,
                } => {
                    self.set_mixer(channel, param, value);
                }
            }
        }
    }

    fn set_mixer(&mut self, channel: usize, param: usize, value: f32) {
        if channel == MIXER_CHANNELS {
            match param {
                0 => self.master_level.target = value,
                1 => self.return_level.target = value,
                _ => {}
            }
        } else if let Some(strip) = self.strips.get_mut(channel) {
            match param {
                0 => strip.level.target = value,
                1 => strip.pan.target = value,
                2 => strip.muted = value >= 0.5,
                3 => strip.soloed = value >= 0.5,
                4 => strip.send = value,
                _ => {}
            }
            if param == 2 || param == 3 {
                self.update_gates();
            }
        }
    }

    /// Move every automated control to its value at `beat`.
    fn apply_automation(&mut self, beat: f64) {
        let Some(mut song) = self.song.take() else { return };
        for lane in song.lanes.iter_mut() {
            let Some(value) = lane.advance(beat) else { continue };
            if lane.device == HARDWARE_ID {
                self.set_mixer(lane.param / 8, lane.param % 8, value);
            } else if let Some(graph) = &mut self.graph {
                graph.set_param(lane.device, lane.param, value);
            }
        }
        self.song = Some(song);
    }

    /// Adopt a newly compiled graph, migrating DSP state (box swaps only)
    /// and returning the old graph to the UI thread for deallocation.
    fn swap_graphs(&mut self) {
        while let Ok(mut new_graph) = self.graphs.pop() {
            if let Some(mut old) = self.graph.take() {
                new_graph.adopt_state(&mut old);
                let _ = self.trash.push(old);
            }
            self.graph = Some(new_graph);
        }
        while let Ok(new_song) = self.songs.pop() {
            if let Some(old) = self.song.take() {
                let _ = self.song_trash.push(old);
            }
            self.song = Some(new_song);
            self.need_reseek = true;
        }
    }

    /// Dispatch song events with beat < `until` to their devices.
    fn dispatch_until(&mut self, until: f64) {
        let Some(song) = &self.song else { return };
        let Some(graph) = &mut self.graph else { return };
        while let Some(event) = song.events.get(self.cursor) {
            if event.beat >= until {
                break;
            }
            if event.via_cv {
                // Track::via_cv: deliver as a SEQ CV/GATE injection instead
                // of calling note_on/note_off directly - monophonic (one
                // held note per device), see graph::CompiledGraph's
                // seq_note_on/seq_note_off.
                if event.on {
                    graph.seq_note_on(event.device, event.key, event.velocity);
                } else {
                    graph.seq_note_off(event.device, event.key);
                }
            } else if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == event.device) {
                if event.on {
                    node.dsp.note_on(event.key, event.velocity);
                } else {
                    node.dsp.note_off(event.key);
                }
            }
            self.cursor += 1;
        }
        while let Some(event) = song.controls.get(self.control_cursor) {
            if event.beat >= until {
                break;
            }
            graph.play_control(event.device, event.cc, event.value);
            self.control_cursor += 1;
        }
    }

    /// Let go of every bend and wheel the song has been moving.
    fn reset_controls(&mut self) {
        let (Some(song), Some(graph)) = (&self.song, &mut self.graph) else { return };
        for &(device, cc) in &song.control_resets {
            graph.play_control(device, cc, 0.0);
        }
    }

    /// Point the event cursor at the first event at/after the position.
    fn reseek(&mut self, from: f64) {
        if let Some(song) = &self.song {
            self.cursor = song
                .events
                .partition_point(|e| e.beat < from);
            self.control_cursor = song.controls.partition_point(|e| e.beat < from);
        }
        self.need_reseek = false;
    }

    /// The beat the click fires on next: the current position if we are
    /// exactly on a beat boundary, otherwise the next one. Beat boundaries
    /// are multiples of the time signature's beat unit.
    fn arm_next_beat(&mut self) {
        let unit = self.beat_unit;
        self.next_beat = (self.position_beats / unit).ceil() * unit;
        if self.next_beat - self.position_beats < 1e-9 {
            self.next_beat = self.position_beats;
        }
    }

    fn render(&mut self, data: &mut [f32], channels: usize) {
        self.swap_graphs();
        self.drain_commands();

        // Position at the start of this callback (the graph pass needs it;
        // the click loop below advances it).
        let start_beats = self.position_beats;
        let playing = self.playing;

        // Transport clock + metronome click, per frame.
        let beats_per_sample = self.tempo_bpm / 60.0 / self.sample_rate;
        let mut wrap: Option<(f64, f64)> = None;
        for frame in data.chunks_mut(channels) {
            if self.playing {
                if self.position_beats + 1e-9 >= self.next_beat {
                    let beat_index = (self.next_beat / self.beat_unit).round() as i64;
                    let downbeat = beat_index % self.beats_per_bar as i64 == 0;
                    if self.click_enabled {
                        self.click.trigger(downbeat, self.sample_rate);
                    }
                    self.next_beat += self.beat_unit;
                }
                self.position_beats += beats_per_sample;
                if self.loop_enabled && self.position_beats >= self.loop_end {
                    self.position_beats =
                        self.loop_start + (self.position_beats - self.loop_end);
                    self.arm_next_beat();
                    wrap = Some((self.loop_end, self.loop_start));
                }
            }

            let sample = self.click.next(self.sample_rate);
            for out in frame.iter_mut() {
                *out = sample;
            }
        }

        // Song note events for the span this callback covered (dispatched
        // at callback granularity; the notes sound in this same buffer).
        if playing {
            if self.need_reseek {
                // From the start of this buffer, not its end: a song
                // swapped in mid-play must not skip this buffer's note-offs.
                self.reseek(start_beats);
            }
            if let Some((loop_end, loop_start)) = wrap {
                self.dispatch_until(loop_end);
                self.reset_controls();
                if let Some(song) = &self.song {
                    self.cursor = song.events.partition_point(|e| e.beat < loop_start);
                    self.control_cursor = song.controls.partition_point(|e| e.beat < loop_start);
                }
            }
            self.dispatch_until(self.position_beats);
            self.apply_automation(start_beats);
        }

        // Device graph in blocks, then the Main Mixer sum onto the click.
        let mut channel_peaks = [0.0f32; MIXER_CHANNELS];
        let mut master_peaks = [0.0f32; 2];
        let mut mixer6_ids = [0 as DeviceId; LINE_MIXER_METER_POOL];
        let mut mixer6_peaks = [[0.0f32; 2]; LINE_MIXER_METER_POOL];
        let mut mixer12_ids = [0 as DeviceId; LINE_MIXER_METER_POOL];
        let mut mixer12_peaks = [[0.0f32; 2]; LINE_MIXER_METER_POOL];
        let mut screen_ids = [0 as DeviceId; SCREEN_METER_POOL];
        let mut screen_meters = [[0.0f32; METERS]; SCREEN_METER_POOL];
        let mut screen_kinds = [None::<DeviceKind>; SCREEN_METER_POOL];
        if let Some(graph) = &mut self.graph {
            for ((slot, kind), node) in
                screen_ids.iter_mut().zip(screen_kinds.iter_mut()).zip(graph.nodes.iter())
            {
                *slot = node.id;
                *kind = Some(node.kind);
            }
            // Topology (hence which Line Mixer ids exist and their meter
            // slot) is fixed for the whole callback - `self.graph` only
            // changes between callbacks (see the swap-in loop above).
            for (slot, id) in graph.ids_of_kind(DeviceKind::LineMixer).take(LINE_MIXER_METER_POOL).enumerate() {
                mixer6_ids[slot] = id;
            }
            for (slot, id) in graph.ids_of_kind(DeviceKind::LineMixer12).take(LINE_MIXER_METER_POOL).enumerate() {
                mixer12_ids[slot] = id;
            }

            let total_frames = data.len() / channels;
            if let Some(feed) = &mut self.feed {
                feed.catch_up(total_frames, self.sample_rate);
            }
            let mut offset = 0;
            while offset < total_frames {
                let block = (total_frames - offset).min(MAX_BLOCK);
                let ctx = ProcessCtx {
                    sample_rate: self.sample_rate,
                    tempo_bpm: self.tempo_bpm,
                    playing,
                    start_beats: start_beats + offset as f64 * beats_per_sample,
                };
                graph.set_send_gains(std::array::from_fn(|c| {
                    let strip = &self.strips[c];
                    let (l, r) = crate::graph::strip_gains(strip.level.target, strip.pan.target);
                    let send = strip.send * strip.gate.target;
                    [l * send, r * send]
                }));
                if playing && let Some(song) = &self.song {
                    let block_start = ctx.start_beats;
                    let span = AudioSpan {
                        start_beats: block_start,
                        beats_per_sample,
                        tempo_bpm: self.tempo_bpm,
                        frames: block,
                        wrap: (self.loop_enabled && start_beats < self.loop_end)
                            .then_some((self.loop_start, self.loop_end)),
                    };
                    for region in &song.audio {
                        graph.play_audio(region, &span);
                    }
                }
                if let Some(feed) = &mut self.feed {
                    feed.read(&mut self.live, block, self.sample_rate);
                    graph.monitor(&self.live, block);
                }
                graph.process(block, &ctx);
                for (slot, &id) in screen_ids.iter().enumerate() {
                    if id != 0 {
                        let fresh = graph.device_meters(id);
                        for (i, (held, value)) in screen_meters[slot].iter_mut().zip(fresh).enumerate() {
                            let raw = screen_kinds[slot].is_some_and(|k| devices::is_raw_meter(k, i));
                            *held = if raw { value } else { held.max(value) };
                        }
                    }
                }

                for (slot, &id) in mixer6_ids.iter().enumerate() {
                    if id != 0 && let Some((l, r)) = graph.device_output_peak(id) {
                        mixer6_peaks[slot][0] = mixer6_peaks[slot][0].max(l);
                        mixer6_peaks[slot][1] = mixer6_peaks[slot][1].max(r);
                    }
                }
                for (slot, &id) in mixer12_ids.iter().enumerate() {
                    if id != 0 && let Some((l, r)) = graph.device_output_peak(id) {
                        mixer12_peaks[slot][0] = mixer12_peaks[slot][0].max(l);
                        mixer12_peaks[slot][1] = mixer12_peaks[slot][1].max(r);
                    }
                }

                for i in 0..block {
                    let mut mix = [0.0f32; 2];
                    for (c, strip) in self.strips.iter_mut().enumerate() {
                        let inl = graph.master(c * 2).map(|b| b[i]).unwrap_or(0.0);
                        let inr = graph.master(c * 2 + 1).map(|b| b[i]).unwrap_or(0.0);
                        let gain = strip.level.next(self.sample_rate)
                            * strip.gate.next(self.sample_rate);
                        let pan = strip.pan.next(self.sample_rate);
                        let (gl, gr) = crate::graph::strip_gains(gain, pan);
                        let l = inl * gl;
                        let r = inr * gr;
                        channel_peaks[c] = channel_peaks[c].max(l.abs().max(r.abs()));
                        mix[0] += l;
                        mix[1] += r;
                    }
                    let returned = self.return_level.next(self.sample_rate);
                    for (side, out) in mix.iter_mut().enumerate() {
                        if let Some(buf) = graph.master(crate::graph::RETURN_PORT + side) {
                            *out += buf[i] * returned;
                        }
                    }
                    let master = self.master_level.next(self.sample_rate);
                    let frame = (offset + i) * channels;
                    for side in 0..2 {
                        let s = mix[side] * master;
                        master_peaks[side] = master_peaks[side].max(s.abs());
                        if side < channels {
                            data[frame + side] += s;
                        }
                    }
                }
                offset += block;
            }
        }
        for s in data.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
        for (c, peak) in channel_peaks.iter().enumerate() {
            self.shared.channel_peaks[c].store(peak.to_bits(), Ordering::Relaxed);
        }
        for (side, peak) in master_peaks.iter().enumerate() {
            self.shared.master_peaks[side].store(peak.to_bits(), Ordering::Relaxed);
        }
        for (n, meters) in screen_meters.iter().enumerate() {
            self.shared.screen_ids[n].store(screen_ids[n], Ordering::Relaxed);
            for (held, value) in self.shared.screen_meters[n].iter().zip(meters) {
                held.store(value.to_bits(), Ordering::Relaxed);
            }
        }
        for (n, peaks) in mixer6_peaks.iter().enumerate() {
            self.shared.mixer6_ids[n].store(mixer6_ids[n], Ordering::Relaxed);
            for (side, peak) in peaks.iter().enumerate() {
                self.shared.mixer6_peaks[n][side].store(peak.to_bits(), Ordering::Relaxed);
            }
        }
        for (n, peaks) in mixer12_peaks.iter().enumerate() {
            self.shared.mixer12_ids[n].store(mixer12_ids[n], Ordering::Relaxed);
            for (side, peak) in peaks.iter().enumerate() {
                self.shared.mixer12_peaks[n][side].store(peak.to_bits(), Ordering::Relaxed);
            }
        }

        self.shared
            .position_bits
            .store(self.position_beats.to_bits(), Ordering::Relaxed);
        self.shared.playing.store(self.playing, Ordering::Relaxed);
    }
}
