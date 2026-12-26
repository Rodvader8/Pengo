use crate::devices::combinator::{Combi, Route};
use crate::devices::{self, DeviceKind, PortKind};

// Rack model (UI side) and the compiled audio graph that gets swapped onto
// the audio thread. Compilation happens on the UI thread on every topology
// edit; the audio thread only ever moves Boxes around (no allocation).

pub type DeviceId = u64;

/// The Hardware Interface: the fixed device at the top of the rack. Its
/// inputs are the Main Mixer channels (8 stereo pairs) summed to the
/// speakers through the mixer strips, plus a stereo return. Its outputs are
/// the mixer's send bus: patch them through an effect and back to RETURN.
pub const HARDWARE_ID: DeviceId = 0;
pub const MIXER_CHANNELS: usize = 8;
/// First of the two return inputs, after the channel pairs.
pub const RETURN_PORT: usize = MIXER_CHANNELS * 2;
pub const HW_INPUTS: usize = RETURN_PORT + 2;
pub const MAX_BLOCK: usize = 4096;

pub static HW_INPUT_SPECS: [devices::PortSpec; HW_INPUTS] = {
    use devices::{PortKind, PortSpec};
    macro_rules! p {
        ($n:literal) => {
            PortSpec {
                name: $n,
                kind: PortKind::Audio,
            }
        };
    }
    [
        p!("1 L"), p!("1 R"), p!("2 L"), p!("2 R"), p!("3 L"), p!("3 R"), p!("4 L"), p!("4 R"),
        p!("5 L"), p!("5 R"), p!("6 L"), p!("6 R"), p!("7 L"), p!("7 R"), p!("8 L"), p!("8 R"), p!("RETURN L"), p!("RETURN R"),
    ]
};

pub static HW_OUTPUT_SPECS: [devices::PortSpec; 2] = {
    use devices::{PortKind, PortSpec};
    [
        PortSpec { name: "SEND L", kind: PortKind::Audio },
        PortSpec { name: "SEND R", kind: PortKind::Audio },
    ]
};

/// A mixer strip's left and right gain for a fader level and pan position.
pub fn strip_gains(level: f32, pan: f32) -> (f32, f32) {
    let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    let gain = level * std::f32::consts::SQRT_2;
    (gain * angle.cos(), gain * angle.sin())
}

/// The device-to-device ordering the cables imply. A cable from the send bus
/// means its target runs after everything feeding a mixer channel.
fn signal_edges(connections: &[Connection]) -> Vec<(DeviceId, DeviceId)> {
    let mut edges = Vec::new();
    for c in connections.iter().filter(|c| c.to.device != HARDWARE_ID) {
        if c.from.device == HARDWARE_ID {
            let feeders = connections
                .iter()
                .filter(|f| f.to.device == HARDWARE_ID && f.to.port < RETURN_PORT);
            edges.extend(feeders.map(|f| (f.from.device, c.to.device)));
        } else {
            edges.push((c.from.device, c.to.device));
        }
    }
    edges
}

fn has_loop(connections: &[Connection]) -> bool {
    let mut edges = signal_edges(connections);
    // Peel off edges whose source nothing feeds; whatever survives is a loop.
    loop {
        let before = edges.len();
        let fed: Vec<DeviceId> = edges.iter().map(|e| e.1).collect();
        edges.retain(|e| fed.contains(&e.0));
        if edges.len() == before {
            return before > 0;
        }
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RackDevice {
    pub id: DeviceId,
    pub kind: DeviceKind,
    pub params: Vec<f32>,
    /// Sample file references, one per device sample slot (paths persist in
    /// the project like Reason patches; audio data lives in the SampleCache).
    #[serde(default)]
    pub samples: Vec<Option<std::path::PathBuf>>,
    /// Bumped whenever the device's content identity changes (sample slot
    /// edits, patch loads). A recompile only adopts a node's previous DSP
    /// state when id, kind AND revision match - otherwise the fresh DSP
    /// (with the new sample/patch) wins.
    #[serde(skip)]
    pub revision: u64,
    /// Name of the last patch/drumset loaded or saved, shown on the
    /// faceplate's patch display. Persists in projects.
    #[serde(default)]
    pub patch_name: Option<String>,
    /// True once settings have drifted from the loaded patch (any knob or
    /// sample edit). Shown as an asterisk on the patch display.
    #[serde(default)]
    pub patch_dirty: bool,
    /// Folded to a 1U strip (name + patch display only, front and rear) via
    /// the faceplate's fold arrow - lets a large panel (Multi Sampler, Dr.
    /// Octo Rex, Plugin Host, ...) get out of the way without deleting it.
    /// Persists in projects; old files default to false (fully expanded).
    #[serde(default)]
    pub collapsed: bool,
    /// VST3 plugin internal state for Plugin Host devices: base64 of the
    /// plugin's own opaque blob, captured at project/patch save time.
    /// Authoritative over `params` when restoring - a plugin's full state
    /// (loaded preset, wavetables, ...) is more than its exposed
    /// parameters. `None` for other device kinds and pre-blob files.
    #[serde(default)]
    pub plugin_state: Option<String>,
    /// User-given device name (right-click → Rename Device...), shown on
    /// the faceplate, track header, mixer strip, exports and plugin-editor
    /// window titles instead of the kind's stock name. Project-level
    /// identity, deliberately NOT part of patches. `None` = stock name.
    #[serde(default)]
    pub custom_name: Option<String>,
    /// Combinator only: what it holds and what its rotaries drive.
    #[serde(default)]
    pub combi: Option<Combi>,
}

impl RackDevice {
    /// The name this device shows everywhere user-facing: the user's
    /// custom name if set, else the device kind's stock name.
    pub fn display_name(&self) -> &str {
        self.custom_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| devices::name(self.kind))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct OutPort {
    pub device: DeviceId,
    pub port: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct InPort {
    pub device: DeviceId,
    pub port: usize,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Connection {
    pub from: OutPort,
    pub to: InPort,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rack {
    pub devices: Vec<RackDevice>,
    pub connections: Vec<Connection>,
    next_id: DeviceId,
}

impl Rack {
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            connections: Vec::new(),
            next_id: HARDWARE_ID + 1,
        }
    }

    pub fn device(&self, id: DeviceId) -> Option<&RackDevice> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Repair devices loaded from older project files: pad params that
    /// gained new entries with their defaults, and size sample slot lists.
    pub fn normalize(&mut self) {
        for device in &mut self.devices {
            let defaults = devices::default_params(device.kind);
            if device.params.len() < defaults.len() {
                device
                    .params
                    .extend_from_slice(&defaults[device.params.len()..]);
            }
            device.samples.resize(devices::sample_slots(device.kind), None);
        }
    }

    fn port_kind_out(&self, port: OutPort) -> Option<PortKind> {
        if port.device == HARDWARE_ID {
            return HW_OUTPUT_SPECS.get(port.port).map(|s| s.kind);
        }
        let device = self.device(port.device)?;
        devices::outputs(device.kind).get(port.port).map(|s| s.kind)
    }

    fn port_kind_in(&self, port: InPort) -> Option<PortKind> {
        if port.device == HARDWARE_ID {
            return (port.port < HW_INPUTS).then_some(PortKind::Audio);
        }
        let device = self.device(port.device)?;
        devices::inputs(device.kind).get(port.port).map(|s| s.kind)
    }

    /// Creates the device and auto-routes its audio outputs to the first
    /// free Hardware Interface inputs, like Reason's auto-patching.
    pub fn add_device(&mut self, kind: DeviceKind) -> DeviceId {
        let id = self.next_id;
        self.next_id += 1;
        self.devices.push(RackDevice {
            id,
            kind,
            params: devices::default_params(kind),
            samples: vec![None; devices::sample_slots(kind)],
            revision: 0,
            patch_name: None,
            patch_dirty: false,
            collapsed: false,
            plugin_state: None,
            custom_name: None,
            combi: (kind == DeviceKind::Combinator).then(Combi::default),
        });

        // Auto-route to the first completely free mixer channel pair.
        let outs = devices::outputs(kind);
        let has_stereo_audio = outs.len() >= 2
            && outs[0].kind == PortKind::Audio
            && outs[1].kind == PortKind::Audio;
        if has_stereo_audio {
            for channel in 0..MIXER_CHANNELS {
                let pair = [channel * 2, channel * 2 + 1];
                let free = pair.iter().all(|&p| {
                    !self.connections.iter().any(|c| {
                        c.to == InPort {
                            device: HARDWARE_ID,
                            port: p,
                        }
                    })
                });
                if free {
                    for (out_idx, &p) in pair.iter().enumerate() {
                        self.connections.push(Connection {
                            from: OutPort {
                                device: id,
                                port: out_idx,
                            },
                            to: InPort {
                                device: HARDWARE_ID,
                                port: p,
                            },
                        });
                    }
                    break;
                }
            }
        }
        id
    }

    pub fn remove_device(&mut self, id: DeviceId) {
        self.devices.retain(|d| d.id != id);
        self.connections
            .retain(|c| c.from.device != id && c.to.device != id);
        self.remove_from_combi(id);
    }

    /// The Combinator holding this device, if any.
    pub fn combi_of(&self, member: DeviceId) -> Option<DeviceId> {
        self.devices
            .iter()
            .find(|d| d.combi.as_ref().is_some_and(|c| c.members.contains(&member)))
            .map(|d| d.id)
    }

    /// Put a device in a Combinator. A device is in at most one, and
    /// Combinators don't nest.
    pub fn add_to_combi(&mut self, combi: DeviceId, member: DeviceId) -> bool {
        if self.combi_of(member).is_some() || self.device(member).is_none_or(|d| d.combi.is_some()) {
            return false;
        }
        let Some(c) = self.devices.iter_mut().find(|d| d.id == combi).and_then(|d| d.combi.as_mut())
        else {
            return false;
        };
        c.members.push(member);
        true
    }

    pub fn remove_from_combi(&mut self, member: DeviceId) {
        for c in self.devices.iter_mut().filter_map(|d| d.combi.as_mut()) {
            c.members.retain(|&m| m != member);
            c.routes.retain(|r| r.device != member);
        }
    }

    /// Point a member control at a rotary (0-based). A control follows one
    /// rotary at a time.
    #[allow(clippy::too_many_arguments)]
    pub fn assign_rotary(&mut self, route: Route) -> bool {
        let Some(combi) = self.combi_of(route.device) else { return false };
        let Some(c) = self.devices.iter_mut().find(|d| d.id == combi).and_then(|d| d.combi.as_mut())
        else {
            return false;
        };
        c.routes.retain(|r| (r.device, r.param) != (route.device, route.param));
        c.routes.push(route);
        true
    }

    /// Carry a rotary position through to the member controls it drives.
    pub fn turn_rotary(&mut self, combi: DeviceId, rotary: usize, position: f32) {
        let Some(routes) = self.device(combi).and_then(|d| d.combi.as_ref()).map(|c| c.routes.clone())
        else {
            return;
        };
        for route in routes.iter().filter(|r| r.rotary == rotary) {
            if let Some(value) = self
                .devices
                .iter_mut()
                .find(|d| d.id == route.device)
                .and_then(|d| d.params.get_mut(route.param))
            {
                *value = route.value(position);
            }
        }
    }

    /// Connects if the port kinds match and no cycle results. An input can
    /// only have one source; connecting replaces its existing cable.
    /// Cable a new Player into `target`: an instrument's SEQ CV / SEQ GATE
    /// inputs, or another Player's NOTES IN. Does nothing if the target has
    /// neither or a jack is already taken.
    pub fn cable_player(&mut self, player: DeviceId, target: DeviceId) {
        let (Some(from), Some(to)) = (self.device(player).map(|d| d.kind), self.device(target).map(|d| d.kind))
        else {
            return;
        };
        let input = |name| devices::inputs(to).iter().position(|p| p.name == name);
        let output = |name| devices::outputs(from).iter().position(|p| p.name == name);
        let cables = if devices::is_player(to) {
            vec![(output("NOTES OUT"), input("NOTES IN"))]
        } else if devices::sends_notes(from) {
            vec![(output("NOTES OUT"), input("SEQ CV"))]
        } else {
            vec![(output("CV OUT"), input("SEQ CV")), (output("GATE OUT"), input("SEQ GATE"))]
        };
        // An instrument needs both of its SEQ jacks, even to use one.
        if !devices::is_player(to) && (input("SEQ CV").is_none() || input("SEQ GATE").is_none()) {
            return;
        }
        let taken = |port| self.connections.iter().any(|c| c.to == InPort { device: target, port });
        let both = [input("SEQ CV"), input("SEQ GATE"), input("NOTES IN")];
        if both.into_iter().flatten().any(taken) {
            return;
        }
        for (out, port) in cables {
            if let (Some(out), Some(port)) = (out, port) {
                self.connect(OutPort { device: player, port: out }, InPort { device: target, port });
            }
        }
    }

    /// Switch MONITOR off on every Audio Track.
    pub fn stop_monitoring(&mut self) {
        for device in self.devices.iter_mut().filter(|d| d.kind == DeviceKind::AudioTrack) {
            if let Some(monitor) = device.params.get_mut(2) {
                *monitor = 0.0;
            }
        }
    }

    fn port_name_out(&self, from: OutPort) -> Option<&'static str> {
        Some(devices::outputs(self.device(from.device)?.kind).get(from.port)?.name)
    }

    fn port_name_in(&self, to: InPort) -> Option<&'static str> {
        Some(devices::inputs(self.device(to.device)?.kind).get(to.port)?.name)
    }

    /// What feeds the left and right inputs of a stereo pair on a device.
    fn feeders(&self, device: DeviceId, first_port: usize) -> [Option<OutPort>; 2] {
        [first_port, first_port + 1].map(|port| {
            self.connections.iter().find(|c| c.to == InPort { device, port }).map(|c| c.from)
        })
    }

    /// The insert effects in front of a mixer channel, in signal order, and
    /// whatever plays into the first of them.
    pub fn channel_chain(&self, channel: usize) -> (Vec<DeviceId>, Option<DeviceId>) {
        let mut inserts = Vec::new();
        let mut feeders = self.feeders(HARDWARE_ID, channel * 2);
        loop {
            let [left, right] = feeders.map(|f| f.map(|f| f.device));
            let Some(source) = left.or(right) else {
                return (inserts, None);
            };
            let is_insert = self.device(source).is_some_and(|d| devices::INSERT_KINDS.contains(&d.kind))
                && right.is_none_or(|r| r == source);
            let upstream = self.feeders(source, 0);
            // An effect with nothing in front of it is the source itself.
            if !is_insert || upstream == [None, None] {
                inserts.reverse();
                return (inserts, Some(source));
            }
            inserts.push(source);
            feeders = upstream;
        }
    }

    /// Put a new effect between a mixer channel and what plays into it, after
    /// any inserts already there. None if the channel has nothing plugged in.
    pub fn add_insert(&mut self, channel: usize, kind: DeviceKind) -> Option<DeviceId> {
        let sources = self.feeders(HARDWARE_ID, channel * 2);
        if !devices::INSERT_KINDS.contains(&kind) || sources == [None, None] {
            return None;
        }
        let id = self.add_device(kind);
        // Drop the cabling a newly created effect gets by itself.
        self.connections.retain(|c| c.from.device != id);
        for (side, source) in sources.into_iter().enumerate() {
            if let Some(from) = source {
                self.connect(from, InPort { device: id, port: side });
            }
        }
        for side in 0..2 {
            let to = InPort { device: HARDWARE_ID, port: channel * 2 + side };
            self.connect(OutPort { device: id, port: side }, to);
        }
        Some(id)
    }

    /// Take a channel's last insert out, plugging what fed it back in.
    pub fn remove_insert(&mut self, channel: usize) -> bool {
        let Some(&last) = self.channel_chain(channel).0.last() else {
            return false;
        };
        let sources = self.feeders(last, 0);
        self.remove_device(last);
        for (side, source) in sources.into_iter().enumerate() {
            if let Some(from) = source {
                self.connect(from, InPort { device: HARDWARE_ID, port: channel * 2 + side });
            }
        }
        true
    }

    pub fn connect(&mut self, from: OutPort, to: InPort) -> bool {
        let (Some(out_kind), Some(in_kind)) = (self.port_kind_out(from), self.port_kind_in(to))
        else {
            return false;
        };
        if out_kind != in_kind || from.device == to.device {
            return false;
        }
        // NOTES IN only understands notes, not a CV signal.
        if self.port_name_in(to) == Some("NOTES IN") && self.port_name_out(from) != Some("NOTES OUT") {
            return false;
        }
        let mut next: Vec<Connection> =
            self.connections.iter().copied().filter(|c| c.to != to).collect();
        next.push(Connection { from, to });
        if has_loop(&next) {
            return false;
        }
        self.connections = next;
        true
    }

    /// (Combinator, member) pairs for the members notes are handed to: the
    /// instruments and Players, except those another member already plays
    /// through a cable.
    fn combi_targets(&self) -> Vec<(DeviceId, DeviceId)> {
        let mut pairs = Vec::new();
        for device in &self.devices {
            let Some(combi) = &device.combi else { continue };
            for &member in &combi.members {
                let Some(m) = self.device(member) else { continue };
                let played = self.connections.iter().any(|c| {
                    c.to.device == member
                        && combi.members.contains(&c.from.device)
                        && self.device(c.from.device).is_some_and(|d| devices::is_player(d.kind))
                        && devices::inputs(m.kind)
                            .get(c.to.port)
                            .is_some_and(|p| p.name.starts_with("SEQ") || p.name == "NOTES IN")
                });
                if devices::playable(m.kind) && !played {
                    pairs.push((device.id, member));
                }
            }
        }
        pairs
    }

    /// Removes every cable touching the given jack.
    pub fn disconnect_jack(&mut self, device: DeviceId, is_input: bool, port: usize) {
        self.connections.retain(|c| {
            if is_input {
                !(c.to.device == device && c.to.port == port)
            } else {
                !(c.from.device == device && c.from.port == port)
            }
        });
    }

    /// Compiles the rack into a processable graph (topological order,
    /// preallocated buffers, fresh DSP initialised from current params).
    /// Sample-using devices resolve their slots through the cache (cached
    /// loads are cheap; first loads happen here on the UI thread).
    pub fn compile(
        &self,
        sample_rate: f64,
        cache: &mut crate::sample::SampleCache,
    ) -> Box<CompiledGraph> {
        // Kahn topological sort over real devices.
        let ids: Vec<DeviceId> = self.devices.iter().map(|d| d.id).collect();
        let mut edges = signal_edges(&self.connections);
        // A Combinator plays its members, so it has to run before them.
        let combi_targets = self.combi_targets();
        edges.extend(combi_targets.iter().copied());
        let mut in_degree: Vec<usize> = ids
            .iter()
            .map(|&id| edges.iter().filter(|e| e.1 == id).count())
            .collect();
        let mut queue: Vec<usize> = (0..ids.len()).filter(|&i| in_degree[i] == 0).collect();
        let mut order: Vec<usize> = Vec::with_capacity(ids.len());
        while let Some(i) = queue.pop() {
            order.push(i);
            for e in edges.iter().filter(|e| e.0 == ids[i]) {
                if let Some(j) = ids.iter().position(|&id| id == e.1) {
                    in_degree[j] -= 1;
                    if in_degree[j] == 0 {
                        queue.push(j);
                    }
                }
            }
        }

        // Arena: one buffer per output port, in topo order.
        // The first two buffers are the send bus.
        let mut arena: Vec<Vec<f32>> = vec![vec![0.0; MAX_BLOCK]; 2];
        let mut arena_of: Vec<(OutPort, usize)> = (0..2)
            .map(|port| (OutPort { device: HARDWARE_ID, port }, port))
            .collect();
        let mut nodes: Vec<CompiledNode> = Vec::new();
        for &i in &order {
            let device = &self.devices[i];
            let out_specs = devices::outputs(device.kind);
            let mut out_arena = Vec::with_capacity(out_specs.len());
            for port in 0..out_specs.len() {
                arena.push(vec![0.0; MAX_BLOCK]);
                let idx = arena.len() - 1;
                arena_of.push((
                    OutPort {
                        device: device.id,
                        port,
                    },
                    idx,
                ));
                out_arena.push(idx);
            }
            let in_specs = devices::inputs(device.kind);
            let in_arena = (0..in_specs.len())
                .map(|port| {
                    let to = InPort {
                        device: device.id,
                        port,
                    };
                    self.connections.iter().find(|c| c.to == to).and_then(|c| {
                        arena_of
                            .iter()
                            .find(|(p, _)| *p == c.from)
                            .map(|(_, idx)| *idx)
                    })
                })
                .collect();
            nodes.push(CompiledNode {
                id: device.id,
                kind: device.kind,
                revision: device.revision,
                dsp: devices::make_dsp(
                    device.kind,
                    device.id,
                    &device.params,
                    &device.samples,
                    device.plugin_state.as_deref(),
                    cache,
                    sample_rate,
                ),
                in_arena,
                in_scratch: vec![vec![0.0; MAX_BLOCK]; in_specs.len()],
                out_scratch: vec![vec![0.0; MAX_BLOCK]; out_specs.len()],
                out_arena,
                seq_override: None,
                output_peak: (0.0, 0.0),
                note_targets: Vec::new(),
                routes: Vec::new(),
            });
        }

        for c in 0..nodes.len() {
            let Some(combi) = self.device(nodes[c].id).and_then(|d| d.combi.as_ref()) else { continue };
            let index = |id: DeviceId| nodes.iter().position(|n| n.id == id);
            let targets: Vec<usize> = combi_targets
                .iter()
                .filter(|t| t.0 == nodes[c].id)
                .filter_map(|t| index(t.1))
                .collect();
            let routes: Vec<(usize, usize, Route)> = combi
                .routes
                .iter()
                .filter_map(|r| Some((r.rotary, index(r.device)?, r.clone())))
                .collect();
            nodes[c].note_targets = targets;
            nodes[c].routes = routes;
        }

        let master = std::array::from_fn(|port| {
            let to = InPort {
                device: HARDWARE_ID,
                port,
            };
            self.connections.iter().find(|c| c.to == to).and_then(|c| {
                arena_of
                    .iter()
                    .find(|(p, _)| *p == c.from)
                    .map(|(_, idx)| *idx)
            })
        });

        // Where each Player's NOTES OUT leads: an instrument or another Player.
        for p in 0..nodes.len() {
            if !devices::is_player(nodes[p].kind) {
                continue;
            }
            let player = nodes[p].id;
            let outputs = devices::outputs(nodes[p].kind);
            let targets: Vec<usize> = self
                .connections
                .iter()
                .filter(|c| c.from.device == player && outputs.get(c.from.port).is_some_and(|s| s.name == "NOTES OUT"))
                .filter_map(|c| {
                    let t = nodes.iter().position(|n| n.id == c.to.device)?;
                    let input = devices::inputs(nodes[t].kind).get(c.to.port)?;
                    matches!(input.name, "SEQ CV" | "NOTES IN").then_some(t)
                })
                .collect();
            nodes[p].note_targets = targets;
        }

        // The send bus is mixed just before the first device listening to it.
        let send_before = nodes
            .iter()
            .position(|n| n.in_arena.iter().flatten().any(|&idx| idx < 2));

        Box::new(CompiledGraph {
            send_before,
            send_gains: [[0.0; 2]; MIXER_CHANNELS],
            send_ramp_from: None,
            nodes,
            arena,
            master,
            notes: Vec::with_capacity(MAX_NOTE_EVENTS),
        })
    }
}

// --- Compiled graph (audio thread) ---------------------------------------

/// Per-block context handed to every device (transport-synced devices need
/// tempo and position; `start_beats` is the position of the block's first
/// frame).
pub struct ProcessCtx {
    pub sample_rate: f64,
    pub tempo_bpm: f64,
    pub playing: bool,
    pub start_beats: f64,
}

/// Live readings a device publishes for its faceplate screen, refreshed
/// every block. Meaning is per kind. Levels are max-combined and smoothed;
/// positions and other raw values (`devices::is_raw_meter`) pass as-is.
pub const METERS: usize = 16;
pub type Meters = [f32; METERS];

/// Largest absolute sample in `buf`, for level meters.
pub fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// A note a Player sends on to the instrument its NOTES OUT is cabled into.
#[derive(Clone, Copy)]
pub struct NoteEvent {
    pub note: u8,
    pub velocity: f32,
    pub on: bool,
}

/// Most note events one Player can pass on in a block.
const MAX_NOTE_EVENTS: usize = 1024;

pub trait DeviceDsp: Send {
    /// Note Players only: move the notes produced by the last `process`
    /// into `out`, without growing it.
    fn take_notes(&mut self, _out: &mut Vec<NoteEvent>) {}
    fn meters(&self) -> Meters {
        [0.0; METERS]
    }

    fn set_param(&mut self, index: usize, value: f32);
    /// Audio Track only: mix a recorded clip into the block about to be
    /// processed.
    fn play_audio(&mut self, _region: &crate::song::AudioRegion, _span: &crate::song::AudioSpan) {}
    /// Audio Track only: the live input (1 and 2) for the block about to be
    /// processed, for monitoring.
    fn monitor(&mut self, _input: &[Vec<f32>; 2], _frames: usize) {}
    fn note_on(&mut self, _note: u8, _velocity: f32) {}
    fn note_off(&mut self, _note: u8) {}
    /// Called when the transport stops - release everything held.
    fn all_notes_off(&mut self) {}
    /// Live pitch bend in semitones (bipolar, 0 = center). Instruments
    /// that can retune do; the default ignores it.
    fn pitch_bend(&mut self, _semitones: f32) {}
    /// Live MIDI controller, normalized 0..1 (cc 1 = mod wheel). The
    /// Plugin Host forwards every cc; native devices pick what they use.
    fn control(&mut self, _cc: u8, _value: f32) {}
    /// `inputs[p][0..frames]` are already filled (silent if unpatched);
    /// write `outputs[p][0..frames]`.
    fn process(
        &mut self,
        inputs: &[Vec<f32>],
        outputs: &mut [Vec<f32>],
        frames: usize,
        ctx: &ProcessCtx,
    );
}

pub struct CompiledNode {
    pub id: DeviceId,
    pub kind: DeviceKind,
    pub revision: u64,
    pub dsp: Box<dyn DeviceDsp>,
    in_arena: Vec<Option<usize>>,
    in_scratch: Vec<Vec<f32>>,
    out_scratch: Vec<Vec<f32>>,
    out_arena: Vec<usize>,
    /// A note currently held via `Track::via_cv` delivery (note, velocity),
    /// or `None` if no such note is held. Injected into this node's own
    /// SEQ CV/GATE input (ports 0/1) each block by `CompiledGraph::process`,
    /// but only when nothing is actually cabled into those ports; a real
    /// cable always wins, same as patching something into a hardware input
    /// jack. Set via `CompiledGraph::seq_note_on`/`seq_note_off`, never
    /// touched directly.
    seq_override: Option<(u8, f32)>,
    /// Peak of this node's own output ports 0/1 over the last block
    /// processed - only computed for kinds a rack faceplate wants to show a
    /// meter for (currently the two Line Mixers). Read via
    /// `CompiledGraph::nth_kind_output_peak`.
    output_peak: (f32, f32),
    /// Note Players only: the nodes cabled to NOTES OUT.
    note_targets: Vec<usize>,
    /// Combinator only: (rotary, node, route) for each assigned control.
    routes: Vec<(usize, usize, Route)>,
}

pub struct CompiledGraph {
    pub nodes: Vec<CompiledNode>,
    arena: Vec<Vec<f32>>,
    master: [Option<usize>; HW_INPUTS],
    notes: Vec<NoteEvent>,
    send_before: Option<usize>,
    /// Post-fader send gain per channel, left and right.
    send_gains: [[f32; 2]; MIXER_CHANNELS],
    /// Where the last block's gains ended, to ramp from.
    send_ramp_from: Option<[[f32; 2]; MIXER_CHANNELS]>,
}

impl CompiledGraph {
    /// Migrate DSP state from the previous graph for devices that survived
    /// the edit (box swap only - RT-safe).
    pub fn adopt_state(&mut self, old: &mut CompiledGraph) {
        self.send_ramp_from = old.send_ramp_from;
        for node in &mut self.nodes {
            if let Some(prev) = old.nodes.iter_mut().find(|n| {
                n.id == node.id && n.kind == node.kind && n.revision == node.revision
            }) {
                std::mem::swap(&mut node.dsp, &mut prev.dsp);
            }
        }
        // Unplugging a note Player mustn't leave its notes ringing.
        for player in &old.nodes {
            for &t in &player.note_targets {
                let target = old.nodes[t].id;
                let kept = self.nodes.iter().any(|n| {
                    n.id == player.id && n.note_targets.iter().any(|&t| self.nodes[t].id == target)
                });
                if !kept && let Some(node) = self.nodes.iter_mut().find(|n| n.id == target) {
                    node.dsp.all_notes_off();
                }
            }
        }
    }

    /// Renders `frames` (<= MAX_BLOCK) into the arena. RT-safe.
    pub fn process(&mut self, frames: usize, ctx: &ProcessCtx) {
        for i in 0..self.nodes.len() {
            if self.send_before == Some(i) {
                self.mix_send(frames);
            }
            let node = &mut self.nodes[i];
            for (port, src) in node.in_arena.iter().enumerate() {
                match src {
                    Some(idx) => node.in_scratch[port][..frames]
                        .copy_from_slice(&self.arena[*idx][..frames]),
                    None => node.in_scratch[port][..frames].fill(0.0),
                }
            }
            // `Track::via_cv` delivery: inject a held note as SEQ CV/GATE
            // (ports 0/1), but only if nothing is really cabled into them -
            // an actual cable (e.g. a Player, once one exists, or Matrix
            // for testing) always wins over this injection.
            if node.in_arena.len() >= 2 && node.in_arena[0].is_none() && node.in_arena[1].is_none()
            {
                let (cv, gate) = match node.seq_override {
                    Some((note, velocity)) => (devices::note_to_cv(note), velocity),
                    None => (0.0, 0.0),
                };
                node.in_scratch[0][..frames].fill(cv);
                node.in_scratch[1][..frames].fill(gate);
            }
            node.dsp
                .process(&node.in_scratch, &mut node.out_scratch, frames, ctx);
            if matches!(node.kind, DeviceKind::LineMixer | DeviceKind::LineMixer12)
                && node.out_scratch.len() >= 2
            {
                let peak = |ch: &[f32]| ch[..frames].iter().fold(0.0f32, |m, &s| m.max(s.abs()));
                node.output_peak = (peak(&node.out_scratch[0]), peak(&node.out_scratch[1]));
            }
            for (port, idx) in node.out_arena.iter().enumerate() {
                self.arena[*idx][..frames].copy_from_slice(&node.out_scratch[port][..frames]);
            }
            // Combinators and Players are drained even with nothing to send
            // to, so nothing queues up for a cable plugged in later.
            if node.kind == DeviceKind::Combinator || devices::is_player(node.kind) {
                self.notes.clear();
                node.dsp.take_notes(&mut self.notes);
                // Targets come later in topological order, so they play
                // these notes in this same block.
                for t in 0..self.nodes[i].note_targets.len() {
                    let target = self.nodes[i].note_targets[t];
                    let dsp = &mut self.nodes[target].dsp;
                    for event in &self.notes {
                        if event.on {
                            dsp.note_on(event.note, event.velocity);
                        } else {
                            dsp.note_off(event.note);
                        }
                    }
                }
            }
        }
    }

    /// Hand the live input to every track ahead of `process` (RT-safe).
    pub fn monitor(&mut self, input: &[Vec<f32>; 2], frames: usize) {
        for node in &mut self.nodes {
            node.dsp.monitor(input, frames);
        }
    }

    /// Hand a clip to its track ahead of `process` (RT-safe).
    pub fn play_audio(&mut self, region: &crate::song::AudioRegion, span: &crate::song::AudioSpan) {
        if let Some(i) = self.node_index(region.device) {
            self.nodes[i].dsp.play_audio(region, span);
        }
    }

    fn node_index(&self, device: DeviceId) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == device)
    }

    /// Changes one control. A Combinator rotary passes through to the
    /// controls assigned to it. RT-safe.
    pub fn set_param(&mut self, device: DeviceId, param: usize, value: f32) {
        let Some(i) = self.node_index(device) else { return };
        self.nodes[i].dsp.set_param(param, value);
        for r in 0..self.nodes[i].routes.len() {
            let (rotary, target, ref route) = self.nodes[i].routes[r];
            if rotary == param {
                let (param, value) = (route.param, route.value(value));
                self.nodes[target].dsp.set_param(param, value);
            }
        }
    }

    /// Pitch bend, passed on to a Combinator's members. RT-safe.
    pub fn pitch_bend(&mut self, device: DeviceId, semitones: f32) {
        let Some(i) = self.node_index(device) else { return };
        self.nodes[i].dsp.pitch_bend(semitones);
        if self.nodes[i].kind == DeviceKind::Combinator {
            for t in 0..self.nodes[i].note_targets.len() {
                let target = self.nodes[i].note_targets[t];
                self.nodes[target].dsp.pitch_bend(semitones);
            }
        }
    }

    /// A recorded pitch bend or controller move. RT-safe.
    pub fn play_control(&mut self, device: DeviceId, cc: u8, value: f32) {
        if cc == crate::song::BEND_CC {
            self.pitch_bend(device, value * crate::app::PengoApp::BEND_RANGE_SEMITONES);
        } else {
            self.control(device, cc, value);
        }
    }

    /// MIDI controller, passed on to a Combinator's members. RT-safe.
    pub fn control(&mut self, device: DeviceId, cc: u8, value: f32) {
        let Some(i) = self.node_index(device) else { return };
        self.nodes[i].dsp.control(cc, value);
        if self.nodes[i].kind == DeviceKind::Combinator {
            for t in 0..self.nodes[i].note_targets.len() {
                let target = self.nodes[i].note_targets[t];
                self.nodes[target].dsp.control(cc, value);
            }
        }
    }

    /// Sets the send levels for the next block (RT-safe).
    pub fn set_send_gains(&mut self, gains: [[f32; 2]; MIXER_CHANNELS]) {
        self.send_gains = gains;
    }

    fn mix_send(&mut self, frames: usize) {
        let from = self.send_ramp_from.unwrap_or(self.send_gains);
        for bus in &mut self.arena[..2] {
            bus[..frames].fill(0.0);
        }
        for (channel, (from, to)) in from.iter().zip(self.send_gains).enumerate() {
            for (side, (&start, end)) in from.iter().zip(to).enumerate() {
                let Some(src) = self.master[channel * 2 + side] else { continue };
                if start == 0.0 && end == 0.0 {
                    continue;
                }
                // Sources never live in the two send buffers.
                let (send, rest) = self.arena.split_at_mut(2);
                let step = (end - start) / frames as f32;
                for (i, (out, s)) in send[side][..frames].iter_mut().zip(&rest[src - 2][..frames]).enumerate() {
                    *out += s * (start + step * (i + 1) as f32);
                }
            }
        }
        self.send_ramp_from = Some(self.send_gains);
    }

    /// Holds this device's SEQ CV/GATE input at `note`'s pitch via
    /// `Track::via_cv` delivery (see `process`) - velocity doubles as the
    /// gate's level, same convention every SEQ CV/GATE-reading device
    /// already uses. A single (cv, gate) pair is inherently monophonic:
    /// a newer note simply replaces whatever was held (last-note
    /// priority), same as real analog CV/Gate hardware.
    pub fn seq_note_on(&mut self, device: DeviceId, note: u8, velocity: f32) {
        let Some(i) = self.node_index(device) else { return };
        // A Combinator has no CV inputs of its own: hold its members'.
        if self.nodes[i].kind == DeviceKind::Combinator {
            for t in 0..self.nodes[i].note_targets.len() {
                let target = self.nodes[i].note_targets[t];
                self.nodes[target].seq_override = Some((note, velocity.clamp(0.0, 1.0)));
            }
        } else {
            self.nodes[i].seq_override = Some((note, velocity.clamp(0.0, 1.0)));
        }
    }

    /// Releases this device's SEQ CV/GATE input - but only if `note` is the
    /// one currently held. If a newer, still-overlapping note has since
    /// taken over (see `seq_note_on`), a stale release for the note it
    /// superseded is correctly a no-op rather than wrongly killing the
    /// newer one.
    pub fn seq_note_off(&mut self, device: DeviceId, note: u8) {
        let Some(i) = self.node_index(device) else { return };
        let release = |node: &mut CompiledNode| {
            if node.seq_override.is_some_and(|(held, _)| held == note) {
                node.seq_override = None;
            }
        };
        if self.nodes[i].kind == DeviceKind::Combinator {
            for t in 0..self.nodes[i].note_targets.len() {
                let target = self.nodes[i].note_targets[t];
                release(&mut self.nodes[target]);
            }
        } else {
            release(&mut self.nodes[i]);
        }
    }

    /// Releases every device's `via_cv`-held note - the SEQ CV/GATE
    /// equivalent of calling `all_notes_off` on every node, since that
    /// trait method doesn't touch `seq_override` (separate state).
    pub fn clear_seq_notes(&mut self) {
        for node in &mut self.nodes {
            node.seq_override = None;
        }
    }

    /// Hardware input port buffer after `process` (None = unpatched).
    /// Ports pair up as mixer channels: port = channel*2 + side.
    pub fn master(&self, port: usize) -> Option<&[f32]> {
        self.master[port].map(|idx| self.arena[idx].as_slice())
    }

    /// Stereo output peak of a specific device from the last block
    /// processed - `None` if it's not currently in the graph. Only
    /// meaningful for kinds `process` actually computes it for (currently
    /// the two Line Mixers); used for their rack-panel LED meters.
    pub fn device_output_peak(&self, id: DeviceId) -> Option<(f32, f32)> {
        self.nodes.iter().find(|node| node.id == id).map(|node| node.output_peak)
    }

    /// The device's live screen readings from the last block.
    pub fn device_meters(&self, id: DeviceId) -> Meters {
        self.nodes.iter().find(|node| node.id == id).map_or([0.0; METERS], |node| node.dsp.meters())
    }

    /// Ids of every node of `kind`, in graph (topological) order - used to
    /// assign each Line Mixer instance a stable meter slot for the
    /// duration of one audio callback (see `engine.rs`).
    pub fn ids_of_kind(&self, kind: DeviceKind) -> impl Iterator<Item = DeviceId> + '_ {
        self.nodes.iter().filter(move |node| node.kind == kind).map(|node| node.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::SampleCache;

    fn ctx() -> ProcessCtx {
        ProcessCtx { sample_rate: 44100.0, tempo_bpm: 120.0, playing: true, start_beats: 0.0 }
    }

    #[test]
    fn display_name_prefers_custom_and_survives_serde() {
        let mut rack = Rack::new();
        let id = rack.add_device(DeviceKind::Synth);
        let device = rack.devices.iter_mut().find(|d| d.id == id).unwrap();
        assert_eq!(device.display_name(), "Poly Synth");
        device.custom_name = Some("Lead Wobble".into());
        assert_eq!(device.display_name(), "Lead Wobble");
        // Whitespace-only names fall back to the stock name.
        device.custom_name = Some("   ".into());
        assert_eq!(device.display_name(), "Poly Synth");
        device.custom_name = Some("Lead Wobble".into());

        // The name is project state: it must survive the .orsn serde cycle.
        let json = serde_json::to_string(&rack).unwrap();
        let restored: Rack = serde_json::from_str(&json).unwrap();
        assert_eq!(
            restored.devices.iter().find(|d| d.id == id).unwrap().display_name(),
            "Lead Wobble"
        );
    }

    fn send_rack() -> (Rack, DeviceId, DeviceId) {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let delay = rack.add_device(DeviceKind::Delay);
        rack.connections.retain(|c| c.from.device != delay);
        for side in 0..2 {
            let send = OutPort { device: HARDWARE_ID, port: side };
            assert!(rack.connect(send, InPort { device: delay, port: side }));
            let back = InPort { device: HARDWARE_ID, port: RETURN_PORT + side };
            assert!(rack.connect(OutPort { device: delay, port: side }, back));
        }
        (rack, synth, delay)
    }

    #[test]
    fn send_bus_feeds_an_effect_and_comes_back_on_the_return() {
        let (rack, synth, _) = send_rack();
        for (level, heard) in [(0.0, false), (1.0, true)] {
            let mut graph = rack.compile(44100.0, &mut SampleCache::default());
            let mut gains = [[0.0; 2]; MIXER_CHANNELS];
            gains[0] = [level; 2];
            graph.set_send_gains(gains);
            graph.nodes.iter_mut().find(|n| n.id == synth).unwrap().dsp.note_on(60, 1.0);
            let mut returned = false;
            // Long enough for the delay's first repeat.
            for _ in 0..200 {
                graph.process(512, &ctx());
                returned |= any_nonzero(&graph.master(RETURN_PORT).unwrap()[..512]);
            }
            assert_eq!(returned, heard, "send level {level}");
        }
    }

    #[test]
    fn a_send_effect_cannot_feed_a_mixer_channel() {
        let (mut rack, synth, delay) = send_rack();
        let out = OutPort { device: delay, port: 0 };
        // Into a channel it would feed itself through the send bus.
        assert!(!rack.connect(out, InPort { device: HARDWARE_ID, port: 4 }));
        // Nor can the send go straight to the return, or into a source of it.
        let send = OutPort { device: HARDWARE_ID, port: 0 };
        assert!(!rack.connect(send, InPort { device: HARDWARE_ID, port: RETURN_PORT }));
        assert_eq!(rack.connections.iter().filter(|c| c.from.device == synth).count(), 2);
    }

    fn synth_graph() -> (CompiledGraph, DeviceId) {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let mut cache = SampleCache::default();
        let graph = rack.compile(44100.0, &mut cache);
        (*graph, synth)
    }

    fn any_nonzero(buf: &[f32]) -> bool {
        buf.iter().any(|&s| s.abs() > 1e-6)
    }

    fn peak(buf: &[f32]) -> f32 {
        buf.iter().fold(0.0f32, |m, &s| m.max(s.abs()))
    }

    fn render(graph: &mut CompiledGraph, frames: usize) -> bool {
        graph.process(frames, &ctx());
        let node = graph.nodes.iter().find(|n| n.kind == DeviceKind::Synth).unwrap();
        any_nonzero(&node.out_scratch[0][..frames])
    }

    fn render_peak(graph: &mut CompiledGraph, frames: usize) -> f32 {
        graph.process(frames, &ctx());
        let node = graph.nodes.iter().find(|n| n.kind == DeviceKind::Synth).unwrap();
        peak(&node.out_scratch[0][..frames])
    }

    #[test]
    fn a_new_player_is_cabled_into_the_instrument_without_stealing_a_jack() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let first = rack.add_device(DeviceKind::Arpeggiator);
        let second = rack.add_device(DeviceKind::Arpeggiator);
        let cabled = |rack: &Rack| {
            rack.connections.iter().filter(|c| c.to.device == synth).map(|c| c.from.device).collect::<Vec<_>>()
        };
        rack.cable_player(first, synth);
        rack.cable_player(second, synth);
        assert_eq!(cabled(&rack), [first, first]);
        // Without a track of its own no keys or clips would ever reach it.
        let mut song = crate::song::Song::default();
        song.sync_tracks(&rack);
        assert!(song.tracks.iter().any(|t| t.device == first));
    }

    #[test]
    fn players_chain_into_one_another() {
        for first in [DeviceKind::ScalesChords, DeviceKind::Arpeggiator] {
            let mut rack = Rack::new();
            let synth = rack.add_device(DeviceKind::Synth);
            let echo = rack.add_device(DeviceKind::NoteEcho);
            let head = rack.add_device(first);
            rack.cable_player(echo, synth);
            rack.cable_player(head, echo);
            let mut cache = SampleCache::default();
            let mut graph = rack.compile(44100.0, &mut cache);
            let node = graph.nodes.iter_mut().find(|n| n.id == head).unwrap();
            node.dsp.note_on(60, 1.0);
            assert!(render(&mut graph, 2048), "{first:?} should reach the synth through Note Echo");
        }
    }

    #[test]
    fn notes_in_takes_notes_only() {
        let mut rack = Rack::new();
        let matrix = rack.add_device(DeviceKind::Matrix);
        let echo = rack.add_device(DeviceKind::NoteEcho);
        assert!(!rack.connect(OutPort { device: matrix, port: 0 }, InPort { device: echo, port: 0 }));
    }

    #[test]
    fn inserts_go_in_and_come_out_leaving_the_cabling_as_it_was() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let before = rack.connections.clone();
        let eq = rack.add_insert(0, DeviceKind::Eq2).unwrap();
        let delay = rack.add_insert(0, DeviceKind::Delay).unwrap();
        assert_eq!(rack.channel_chain(0), (vec![eq, delay], Some(synth)));
        // Nothing else moved onto another channel.
        assert_eq!(rack.channel_chain(1), (vec![], None));
        assert!(rack.add_insert(1, DeviceKind::Delay).is_none());
        let mut cache = SampleCache::default();
        let mut graph = rack.compile(44100.0, &mut cache);
        let node = graph.nodes.iter_mut().find(|n| n.id == synth).unwrap();
        node.dsp.note_on(60, 1.0);
        assert!(render(&mut graph, 2048), "the synth should be heard through both");

        assert!(rack.remove_insert(0) && rack.remove_insert(0) && !rack.remove_insert(0));
        assert!(rack.device(eq).is_none() && rack.device(delay).is_none());
        assert_eq!(rack.connections.len(), before.len());
        assert!(before.iter().all(|c| rack.connections.contains(c)));
    }

    #[test]
    fn a_note_player_plays_chords_and_unplugging_it_releases_them() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let chords = rack.add_device(DeviceKind::ScalesChords);
        rack.cable_player(chords, synth);
        let mut cache = SampleCache::default();
        let mut graph = rack.compile(44100.0, &mut cache);
        let press = |graph: &mut CompiledGraph, on: bool| {
            let node = graph.nodes.iter_mut().find(|n| n.id == chords).unwrap();
            if on { node.dsp.note_on(60, 1.0) } else { node.dsp.note_off(60) }
        };
        press(&mut graph, true);
        assert!(render(&mut graph, 2048), "the chord should reach the synth");
        press(&mut graph, false);
        for _ in 0..200 {
            graph.process(2048, &ctx());
        }
        assert!(!render(&mut graph, 2048), "and releasing it should end it");

        press(&mut graph, true);
        graph.process(2048, &ctx());
        rack.connections.clear();
        let mut unplugged = rack.compile(44100.0, &mut cache);
        unplugged.adopt_state(&mut graph);
        for _ in 0..200 {
            unplugged.process(2048, &ctx());
        }
        assert!(!render(&mut unplugged, 2048));
    }

    #[test]
    fn seq_note_on_produces_audio_with_nothing_cabled_into_seq_input() {
        let (mut graph, synth) = synth_graph();
        graph.seq_note_on(synth, 60, 1.0);
        assert!(render(&mut graph, 512), "an injected SEQ CV/GATE note should produce audio");
    }

    #[test]
    fn seq_note_off_silences_the_held_note() {
        let (mut graph, synth) = synth_graph();
        graph.seq_note_on(synth, 60, 1.0);
        for _ in 0..10 {
            render(&mut graph, 512); // let the attack settle to sustain
        }
        let held_peak = render_peak(&mut graph, 512);
        graph.seq_note_off(synth, 60);
        // Many blocks (~5s) so the release envelope's exponential decay is
        // unambiguously past its old sustain level, not just "started".
        let mut released_peak = held_peak;
        for _ in 0..430 {
            released_peak = render_peak(&mut graph, 512);
        }
        assert!(
            released_peak < held_peak * 0.01,
            "releasing the held note should decay it well below its sustain level: held={held_peak}, released={released_peak}"
        );
    }

    #[test]
    fn a_stale_note_off_does_not_kill_a_newer_overlapping_note() {
        let (mut graph, synth) = synth_graph();
        graph.seq_note_on(synth, 60, 1.0); // first note
        graph.seq_note_on(synth, 64, 1.0); // second note takes over (monophonic)
        graph.seq_note_off(synth, 60); // stale release for the first note
        assert!(render(&mut graph, 512), "the second note must still be held after a stale release of the first");
    }

    #[test]
    fn line_mixer_output_peak_reflects_its_own_summed_audio() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let mixer = rack.add_device(DeviceKind::LineMixer);
        // Synth's stereo output -> Line Mixer channel 1 L/R.
        assert!(rack.connect(OutPort { device: synth, port: 0 }, InPort { device: mixer, port: 0 }));
        assert!(rack.connect(OutPort { device: synth, port: 1 }, InPort { device: mixer, port: 1 }));
        let mut cache = SampleCache::default();
        let mut graph = rack.compile(44100.0, &mut cache);

        assert_eq!(graph.ids_of_kind(DeviceKind::LineMixer).collect::<Vec<_>>(), vec![mixer]);
        assert_eq!(graph.device_output_peak(mixer), Some((0.0, 0.0)));
        // Not computed for kinds other than the two Line Mixers - a synth
        // producing plenty of audio still reads (0.0, 0.0) here.
        assert_eq!(graph.device_output_peak(synth), Some((0.0, 0.0)));

        graph.seq_note_on(synth, 60, 1.0);
        graph.process(512, &ctx());
        let (l, r) = graph.device_output_peak(mixer).unwrap();
        assert!(l > 1e-4 && r > 1e-4, "expected audible mixer output, got ({l}, {r})");
        assert_eq!(graph.device_output_peak(synth), Some((0.0, 0.0)));
    }

    #[test]
    fn a_real_cable_on_seq_cv_wins_over_the_injection() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let pulsar = rack.add_device(DeviceKind::Pulsar);
        // Pulsar's LFO1 CV output -> Synth's SEQ CV input.
        assert!(rack.connect(OutPort { device: pulsar, port: 0 }, InPort { device: synth, port: 0 }));
        let mut cache = SampleCache::default();
        let mut graph = rack.compile(44100.0, &mut cache);

        graph.seq_note_on(synth, 90, 1.0); // cv 0.5 if injected - Pulsar's sine starts near 0.0
        graph.process(4, &ctx());
        let node = graph.nodes.iter().find(|n| n.id == synth).unwrap();
        assert!(
            (node.in_scratch[0][0] - 0.5).abs() > 0.1,
            "a real cable into SEQ CV must win over the injected note, got {}",
            node.in_scratch[0][0]
        );
    }

    #[test]
    fn clear_seq_notes_releases_every_held_note() {
        let (mut graph, synth) = synth_graph();
        graph.seq_note_on(synth, 60, 1.0);
        graph.clear_seq_notes();
        for _ in 0..20 {
            graph.process(512, &ctx());
        }
        assert!(!render(&mut graph, 512), "clear_seq_notes should release everything");
    }
}

#[cfg(test)]
mod combinator_tests {
    use super::*;
    use crate::sample::SampleCache;

    fn heard(graph: &mut CompiledGraph) -> bool {
        let ctx = ProcessCtx {
            sample_rate: 44100.0,
            tempo_bpm: 120.0,
            playing: false,
            start_beats: 0.0,
        };
        let mut any = false;
        for _ in 0..8 {
            graph.process(256, &ctx);
            any |= graph.master(0).unwrap()[..256].iter().any(|s| s.abs() > 1e-4);
        }
        any
    }

    fn combi_with_synth() -> (Rack, DeviceId, DeviceId) {
        let mut rack = Rack::new();
        // The synth sits before the Combinator in the rack, so only the
        // virtual edge puts the Combinator first.
        let synth = rack.add_device(DeviceKind::Synth);
        let combi = rack.add_device(DeviceKind::Combinator);
        assert!(rack.add_to_combi(combi, synth));
        (rack, combi, synth)
    }

    fn node(graph: &mut CompiledGraph, id: DeviceId) -> &mut CompiledNode {
        graph.nodes.iter_mut().find(|n| n.id == id).unwrap()
    }

    #[test]
    fn every_shipped_combinator_patch_builds_and_sounds() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("presets/combinator");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let patch = crate::project::load_patch(&path).unwrap();
            let (members, cables, routes) = patch
                .combi
                .as_ref()
                .map(|c| (c.members.len(), c.cables.len() + c.mixed.len(), c.routes.len()))
                .unwrap();
            let mut rack = Rack::new();
            let combi = rack.add_device(DeviceKind::Combinator);
            crate::project::apply_patch_in(&mut rack, combi, patch).unwrap();
            let built = rack.device(combi).unwrap().combi.clone().unwrap();
            assert_eq!((built.members.len(), rack.connections.len(), built.routes.len()), (members, cables, routes), "{path:?}");
            let mut graph = rack.compile(44100.0, &mut SampleCache::default());
            // A kick drum's key as well as an ordinary note.
            node(&mut graph, combi).dsp.note_on(36, 1.0);
            assert!(heard(&mut graph), "{path:?} made no sound");
        }
    }

    #[test]
    fn keys_and_clips_reach_the_members() {
        let (rack, combi, _) = combi_with_synth();
        let mut graph = rack.compile(44100.0, &mut SampleCache::default());
        assert!(!heard(&mut graph));
        node(&mut graph, combi).dsp.note_on(60, 1.0);
        assert!(heard(&mut graph), "a played note should sound");

        let mut graph = rack.compile(44100.0, &mut SampleCache::default());
        graph.seq_note_on(combi, 60, 1.0);
        assert!(heard(&mut graph), "a clip on a CV track should sound");
    }

    #[test]
    fn a_member_played_by_a_member_player_gets_notes_from_it_only() {
        let (mut rack, combi, synth) = combi_with_synth();
        let arp = rack.add_device(DeviceKind::Arpeggiator);
        rack.add_to_combi(combi, arp);
        rack.cable_player(arp, synth);
        assert_eq!(rack.combi_targets(), [(combi, arp)]);
        let mut graph = rack.compile(44100.0, &mut SampleCache::default());
        node(&mut graph, combi).dsp.note_on(60, 1.0);
        assert!(heard(&mut graph), "the Arpeggiator should play the synth");
    }

    #[test]
    fn a_rotary_changes_the_sound_in_the_engine() {
        let (mut rack, combi, synth) = combi_with_synth();
        // Rotary 1 on the synth's LEVEL, silent at the left.
        rack.assign_rotary(crate::devices::combinator::Route {
            rotary: 0,
            device: synth,
            param: 10,
            label: "LEVEL".into(),
            min: 0.0,
            max: 1.0,
            log: false,
        });
        for (position, audible) in [(0.0, false), (1.0, true)] {
            let mut graph = rack.compile(44100.0, &mut SampleCache::default());
            graph.set_param(combi, 0, position);
            // Let the smoothed level arrive before playing.
            for _ in 0..30 {
                heard(&mut graph);
            }
            node(&mut graph, combi).dsp.note_on(60, 1.0);
            assert_eq!(heard(&mut graph), audible, "rotary at {position}");
        }
    }

    #[test]
    fn removing_a_member_releases_its_held_note() {
        let (mut rack, combi, synth) = combi_with_synth();
        let mut cache = SampleCache::default();
        let mut graph = rack.compile(44100.0, &mut cache);
        node(&mut graph, combi).dsp.note_on(60, 1.0);
        assert!(heard(&mut graph));
        rack.remove_from_combi(synth);
        let mut next = rack.compile(44100.0, &mut cache);
        next.adopt_state(&mut graph);
        for _ in 0..200 {
            heard(&mut next);
        }
        assert!(!heard(&mut next), "the note must not hang");
    }
}
