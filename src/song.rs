use crate::devices;
use crate::graph::{DeviceId, HARDWARE_ID, Rack};

// Song model (UI side) and its compiled form for the audio thread. Tracks
// mirror the rack: every playable device gets one. The compiled song is a
// flat, beat-sorted note event list the engine walks with a cursor.

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub key: u8,
    /// Beats from clip start.
    pub start: f64,
    pub length: f64,
    pub velocity: f32,
}

/// `ControlPoint::cc` for pitch bend; real MIDI controllers stop at 127.
pub const BEND_CC: u8 = 128;

/// A recorded pitch bend or controller move.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize, Debug)]
pub struct ControlPoint {
    /// Beats from clip start.
    pub start: f64,
    pub cc: u8,
    /// -1..1 for pitch bend, 0..1 for a controller.
    pub value: f32,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Clip {
    /// Absolute song position in beats.
    pub start: f64,
    pub length: f64,
    pub notes: Vec<Note>,
    /// Audio Track clips: the recorded file, played from the clip's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<ControlPoint>,
}

/// A recorded clip, loaded and ready for the audio thread.
pub struct AudioRegion {
    pub device: DeviceId,
    pub start: f64,
    pub length: f64,
    pub data: std::sync::Arc<crate::sample::SampleData>,
}

/// The stretch of song one audio block covers.
pub struct AudioSpan {
    pub start_beats: f64,
    pub beats_per_sample: f64,
    pub tempo_bpm: f64,
    pub frames: usize,
    /// Loop (start, end), if playback is heading for its end.
    pub wrap: Option<(f64, f64)>,
}

impl AudioSpan {
    /// Song position of frame `i`.
    pub fn beat(&self, i: usize) -> f64 {
        let beat = self.start_beats + i as f64 * self.beats_per_sample;
        match self.wrap {
            Some((start, end)) if beat >= end => beat - (end - start),
            _ => beat,
        }
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Track {
    pub device: DeviceId,
    pub clips: Vec<Clip>,
    /// Snap/grid division for editing this track, in quarter-note beats
    /// (0.25 = 1/16). UI-only; doesn't affect playback.
    #[serde(default = "default_snap")]
    pub snap: f64,
    /// Deliver this track's notes as a SEQ CV/GATE injection into the
    /// target device's rear input (see devices::cv_to_note) instead of
    /// calling note_on/note_off on it directly. Off by default - direct
    /// dispatch is fully polyphonic; CV/Gate is a single pitch+gate pair
    /// and therefore monophonic (last note wins), same as real analog
    /// CV/Gate patching. Turn this on to test/use a Player (once one
    /// exists): re-point this track to the Player's device id instead of
    /// the instrument's, cable the Player's output to the instrument's SEQ
    /// CV/GATE input, and this track's notes flow in at the Player's own
    /// input. If the target device's SEQ CV/GATE input is already cabled
    /// to something (e.g. Matrix, for testing), that cable wins and this
    /// track's notes are simply not delivered to it - matching real
    /// hardware, where patching something into an input jack stops
    /// whatever implicitly drove it before.
    #[serde(default)]
    pub via_cv: bool,
    /// Hardware MIDI channel (0..15) that plays this track whatever is
    /// selected. `None`: the track is only played by selecting its device.
    #[serde(default)]
    pub midi_channel: Option<u8>,
}

impl Track {
    /// (beat, cc, value) for this track's recorded moves, in song time. A
    /// clip hands each control it moved back to rest at its end.
    pub fn control_events(&self) -> Vec<(f64, u8, f32)> {
        let mut events = Vec::new();
        // In time order, so a clip's closing reset sorts ahead of the next
        // clip's opening move on the same beat.
        let mut clips: Vec<_> = self.clips.iter().collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        for clip in clips {
            let mut points: Vec<_> = clip.controls.iter().filter(|p| p.start < clip.length).collect();
            points.sort_by(|a, b| a.start.total_cmp(&b.start));
            let mut last = std::collections::BTreeMap::new();
            for p in points {
                events.push((clip.start + p.start, p.cc, p.value));
                last.insert(p.cc, p.value);
            }
            for (cc, value) in last {
                if value != 0.0 {
                    events.push((clip.start + clip.length, cc, 0.0));
                }
            }
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        events
    }
}

pub fn default_snap() -> f64 {
    0.25 // 1/16
}

/// One automated control: a device knob, or a Main Mixer control when
/// `device` is HARDWARE_ID (see `mixer_param`).
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Lane {
    pub device: DeviceId,
    pub param: usize,
    /// The knob's own label and range, for drawing and editing the lane.
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub log: bool,
    /// (beat, value), sorted by beat.
    pub points: Vec<(f64, f32)>,
}

impl Lane {
    /// Straight lines between points, flat before the first and after the last.
    pub fn value_at(&self, beat: f64) -> Option<f32> {
        interpolate(&self.points, beat)
    }

    /// Add a point, replacing one already on that beat. Returns its index.
    pub fn set_point(&mut self, beat: f64, value: f32) -> usize {
        let i = self.points.partition_point(|p| p.0 < beat);
        if self.points.get(i).is_some_and(|p| p.0 == beat) {
            self.points[i].1 = value;
        } else {
            self.points.insert(i, (beat, value));
        }
        i
    }

    /// Recording over a passage: drop what was in `(from, to]`, then add `to`.
    pub fn overwrite(&mut self, from: f64, to: f64, value: f32) {
        self.points.retain(|p| p.0 <= from || p.0 > to);
        self.set_point(to, value);
    }
}

fn interpolate(points: &[(f64, f32)], beat: f64) -> Option<f32> {
    let i = points.partition_point(|p| p.0 <= beat);
    match (i.checked_sub(1).map(|j| points[j]), points.get(i)) {
        (Some(a), Some(&b)) => {
            let t = ((beat - a.0) / (b.0 - a.0)) as f32;
            Some(a.1 + (b.1 - a.1) * t)
        }
        (Some(a), None) => Some(a.1),
        (None, Some(b)) => Some(b.1),
        (None, None) => None,
    }
}

/// Lane parameter numbers for the Main Mixer: channel * 8 + the engine's
/// SetMixer param, with channel MIXER_CHANNELS for the master section.
pub fn mixer_param(channel: usize, param: usize) -> usize {
    channel * 8 + param
}

/// A knob or fader the user just moved (or asked to automate).
pub struct Touched {
    pub device: DeviceId,
    pub param: usize,
    pub old: f32,
    pub value: f32,
    pub control: crate::widgets::Touch,
}

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Song {
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub lanes: Vec<Lane>,
}

impl Song {
    /// Mirror the rack: add tracks for new playable devices, drop tracks
    /// whose device is gone. Returns true if anything changed.
    pub fn sync_tracks(&mut self, rack: &Rack) -> bool {
        let mut changed = false;
        let playable: Vec<DeviceId> = rack
            .devices
            .iter()
            .filter(|d| devices::playable(d.kind))
            .map(|d| d.id)
            .collect();
        let before = (self.tracks.len(), self.lanes.len());
        self.tracks.retain(|t| playable.contains(&t.device));
        self.lanes
            .retain(|l| l.device == HARDWARE_ID || rack.device(l.device).is_some());
        changed |= (self.tracks.len(), self.lanes.len()) != before;
        for id in playable {
            if !self.tracks.iter().any(|t| t.device == id) {
                self.tracks.push(Track {
                    device: id,
                    clips: Vec::new(),
                    snap: default_snap(),
                    via_cv: false,
                    midi_channel: None,
                });
                changed = true;
            }
        }
        changed
    }

    pub fn lane(&self, device: DeviceId, param: usize) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.device == device && l.param == param)
    }

    /// The lane for this control, created (with no points) if need be.
    pub fn lane_mut(&mut self, touched: &Touched) -> &mut Lane {
        let (device, param) = (touched.device, touched.param);
        let i = match self.lanes.iter().position(|l| l.device == device && l.param == param) {
            Some(i) => i,
            None => {
                self.lanes.push(Lane {
                    device,
                    param,
                    label: touched.control.label.clone(),
                    min: touched.control.min,
                    max: touched.control.max,
                    log: touched.control.log,
                    points: Vec::new(),
                });
                self.lanes.len() - 1
            }
        };
        &mut self.lanes[i]
    }

    pub fn track_mut(&mut self, device: DeviceId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.device == device)
    }

    /// Flatten to a beat-sorted event list.
    pub fn compile(&self) -> Box<CompiledSong> {
        let mut events = Vec::new();
        for track in &self.tracks {
            for clip in &track.clips {
                for note in &clip.notes {
                    // Notes past the clip's (possibly shortened) end are
                    // kept in the data but don't play.
                    if note.start >= clip.length {
                        continue;
                    }
                    let on_beat = clip.start + note.start;
                    // Clamp note tails to the clip end.
                    let off_beat = (on_beat + note.length).min(clip.start + clip.length);
                    events.push(NoteEvent {
                        beat: on_beat,
                        device: track.device,
                        key: note.key,
                        velocity: note.velocity,
                        on: true,
                        via_cv: track.via_cv,
                    });
                    events.push(NoteEvent {
                        beat: off_beat,
                        device: track.device,
                        key: note.key,
                        velocity: 0.0,
                        on: false,
                        via_cv: track.via_cv,
                    });
                }
            }
        }
        events.sort_by(|a, b| a.beat.partial_cmp(&b.beat).unwrap());
        let (controls, control_resets) = self.compile_controls();
        let lanes = self
            .lanes
            .iter()
            .filter(|l| !l.points.is_empty())
            .map(|l| CompiledLane {
                device: l.device,
                param: l.param,
                points: l.points.clone(),
                last: f32::NAN,
            })
            .collect();
        Box::new(CompiledSong { events, controls, control_resets, lanes, audio: Vec::new() })
    }

    /// Recorded bend and controller moves, beat-sorted, and every
    /// (device, cc) among them. A clip hands each one back to rest at its end.
    fn compile_controls(&self) -> (Vec<ControlEvent>, Vec<(DeviceId, u8)>) {
        let mut controls = Vec::new();
        let mut resets = Vec::new();
        for track in &self.tracks {
            let device = track.device;
            for (beat, cc, value) in track.control_events() {
                controls.push(ControlEvent { beat, device, cc, value });
                if !resets.contains(&(device, cc)) {
                    resets.push((device, cc));
                }
            }
        }
        controls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        (controls, resets)
    }

    /// `compile`, plus the recorded clips. A file that won't load is silent.
    pub fn compile_with_audio(&self, cache: &mut crate::sample::SampleCache) -> Box<CompiledSong> {
        let mut song = self.compile();
        for track in &self.tracks {
            for clip in &track.clips {
                if let Some(data) = clip.audio.as_ref().and_then(|file| cache.get_or_load(file)) {
                    song.audio.push(AudioRegion {
                        device: track.device,
                        start: clip.start,
                        length: clip.length,
                        data,
                    });
                }
            }
        }
        song
    }
}

pub struct NoteEvent {
    pub beat: f64,
    pub device: DeviceId,
    pub key: u8,
    pub velocity: f32,
    pub on: bool,
    /// See `Track::via_cv`.
    pub via_cv: bool,
}

pub struct ControlEvent {
    pub beat: f64,
    pub device: DeviceId,
    pub cc: u8,
    pub value: f32,
}

pub struct CompiledSong {
    pub events: Vec<NoteEvent>,
    pub controls: Vec<ControlEvent>,
    pub control_resets: Vec<(DeviceId, u8)>,
    pub lanes: Vec<CompiledLane>,
    pub audio: Vec<AudioRegion>,
}

pub struct CompiledLane {
    pub device: DeviceId,
    pub param: usize,
    points: Vec<(f64, f32)>,
    /// Last value handed out, so a flat stretch doesn't keep re-setting it.
    last: f32,
}

impl CompiledLane {
    /// The value to apply at `beat`, if it differs from the last one.
    pub fn advance(&mut self, beat: f64) -> Option<f32> {
        let value = interpolate(&self.points, beat)?;
        (value != self.last).then(|| {
            self.last = value;
            value
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(points: &[(f64, f32)]) -> Lane {
        Lane {
            device: 1,
            param: 0,
            label: "CUT".into(),
            min: 0.0,
            max: 1.0,
            log: false,
            points: points.to_vec(),
        }
    }

    #[test]
    fn recorded_bends_play_in_order_and_let_go_at_the_clip_end() {
        let point = |start, cc, value| ControlPoint { start, cc, value };
        let clip = |start, controls| Clip { start, length: 4.0, notes: Vec::new(), audio: None, controls };
        let mut rack = Rack::new();
        rack.add_device(crate::devices::DeviceKind::Synth);
        let mut song = Song::default();
        song.sync_tracks(&rack);
        song.tracks[0].clips = vec![
            clip(4.0, vec![point(0.0, BEND_CC, 0.5)]),
            clip(0.0, vec![point(2.0, BEND_CC, 1.0), point(1.0, 1, 0.0), point(9.0, 1, 1.0)]),
        ];
        let compiled = song.compile();
        let played: Vec<_> = compiled.controls.iter().map(|c| (c.beat, c.cc, c.value)).collect();
        assert_eq!(
            played,
            [(1.0, 1, 0.0), (2.0, BEND_CC, 1.0), (4.0, BEND_CC, 0.0), (4.0, BEND_CC, 0.5), (8.0, BEND_CC, 0.0)]
        );
        assert_eq!(compiled.control_resets.len(), 2);
    }

    #[test]
    fn a_lane_holds_its_ends_and_ramps_between_points() {
        let lane = lane(&[(4.0, 0.0), (8.0, 1.0)]);
        assert_eq!(lane.value_at(0.0), Some(0.0));
        assert_eq!(lane.value_at(6.0), Some(0.5));
        assert_eq!(lane.value_at(20.0), Some(1.0));
    }

    #[test]
    fn recording_over_a_passage_replaces_only_that_passage() {
        let mut lane = lane(&[(0.0, 0.1), (2.0, 0.2), (3.0, 0.3), (9.0, 0.9)]);
        lane.overwrite(1.0, 4.0, 0.5);
        assert_eq!(lane.points, vec![(0.0, 0.1), (4.0, 0.5), (9.0, 0.9)]);
    }

    #[test]
    fn a_compiled_lane_only_reports_changes() {
        let mut song = Song::default();
        song.lanes.push(lane(&[(0.0, 0.5)]));
        let mut compiled = song.compile();
        assert_eq!(compiled.lanes[0].advance(0.0), Some(0.5));
        assert_eq!(compiled.lanes[0].advance(1.0), None);
    }
}
