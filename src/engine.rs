use crate::devices::Smoothed;
use crate::graph::{CompiledGraph, DeviceId, MAX_BLOCK, MIXER_CHANNELS, ProcessCtx};
use crate::song::CompiledSong;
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
    /// Main Mixer strip control. `channel` MIXER_CHANNELS = master.
    /// param: 0 level, 1 pan, 2 mute, 3 solo.
    SetMixer {
        channel: usize,
        param: usize,
        value: f32,
    },
}

pub struct Shared {
    playing: AtomicBool,
    position_bits: AtomicU64,
    /// Post-strip peak per mixer channel (f32 bits), for the UI meters.
    channel_peaks: [AtomicU32; MIXER_CHANNELS],
    /// Master L/R peaks after the master fader.
    master_peaks: [AtomicU32; 2],
}

/// UI-side handle. Owns the command producer; reads state via atomics.
pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    graphs: rtrb::Producer<Box<CompiledGraph>>,
    trash: rtrb::Consumer<Box<CompiledGraph>>,
    songs: rtrb::Producer<Box<CompiledSong>>,
    song_trash: rtrb::Consumer<Box<CompiledSong>>,
    shared: Arc<Shared>,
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
    let shared = Arc::new(Shared {
        playing: AtomicBool::new(false),
        position_bits: AtomicU64::new(0.0f64.to_bits()),
        channel_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
        master_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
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
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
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
            shared,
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
}

/// One Main Mixer strip (audio-thread side).
struct ChannelStrip {
    level: Smoothed,
    pan: Smoothed,
    /// Smoothed 0/1 gate combining mute and solo logic (declick).
    gate: Smoothed,
    muted: bool,
    soloed: bool,
}

impl ChannelStrip {
    fn new() -> Self {
        Self {
            level: Smoothed::new(0.8),
            pan: Smoothed::new(0.0),
            gate: Smoothed::new(1.0),
            muted: false,
            soloed: false,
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
                }
                Command::SetPosition(beats) => {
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
                    if let Some(graph) = &mut self.graph
                        && let Some(node) = graph.nodes.iter_mut().find(|n| n.id == device)
                    {
                        node.dsp.set_param(param, value);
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
                Command::SetMixer {
                    channel,
                    param,
                    value,
                } => {
                    if channel == MIXER_CHANNELS {
                        self.master_level.target = value;
                    } else if let Some(strip) = self.strips.get_mut(channel) {
                        match param {
                            0 => strip.level.target = value,
                            1 => strip.pan.target = value,
                            2 => strip.muted = value >= 0.5,
                            3 => strip.soloed = value >= 0.5,
                            _ => {}
                        }
                        if param >= 2 {
                            self.update_gates();
                        }
                    }
                }
            }
        }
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
    }

    /// Point the event cursor at the first event at/after the position.
    fn reseek(&mut self) {
        if let Some(song) = &self.song {
            self.cursor = song
                .events
                .partition_point(|e| e.beat < self.position_beats);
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
                self.reseek();
            }
            if let Some((loop_end, loop_start)) = wrap {
                self.dispatch_until(loop_end);
                if let Some(song) = &self.song {
                    self.cursor = song.events.partition_point(|e| e.beat < loop_start);
                }
            }
            self.dispatch_until(self.position_beats);
        }

        // Device graph in blocks, then the Main Mixer sum onto the click.
        let mut channel_peaks = [0.0f32; MIXER_CHANNELS];
        let mut master_peaks = [0.0f32; 2];
        if let Some(graph) = &mut self.graph {
            let total_frames = data.len() / channels;
            let mut offset = 0;
            while offset < total_frames {
                let block = (total_frames - offset).min(MAX_BLOCK);
                let ctx = ProcessCtx {
                    sample_rate: self.sample_rate,
                    tempo_bpm: self.tempo_bpm,
                    playing,
                    start_beats: start_beats + offset as f64 * beats_per_sample,
                };
                graph.process(block, &ctx);

                for i in 0..block {
                    let mut mix = [0.0f32; 2];
                    for (c, strip) in self.strips.iter_mut().enumerate() {
                        let inl = graph.master(c * 2).map(|b| b[i]).unwrap_or(0.0);
                        let inr = graph.master(c * 2 + 1).map(|b| b[i]).unwrap_or(0.0);
                        let gain = strip.level.next(self.sample_rate)
                            * strip.gate.next(self.sample_rate);
                        let pan = strip.pan.next(self.sample_rate);
                        let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                        let l = inl * gain * angle.cos() * std::f32::consts::SQRT_2;
                        let r = inr * gain * angle.sin() * std::f32::consts::SQRT_2;
                        channel_peaks[c] = channel_peaks[c].max(l.abs().max(r.abs()));
                        mix[0] += l;
                        mix[1] += r;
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

        self.shared
            .position_bits
            .store(self.position_beats.to_bits(), Ordering::Relaxed);
        self.shared.playing.store(self.playing, Ordering::Relaxed);
    }
}
