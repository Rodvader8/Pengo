use crate::graph::{MIXER_CHANNELS, Rack};
use crate::mixer_ui::MixerState;
use crate::sample::SampleCache;
use crate::song::Song;
use std::path::Path;

// Offline WAV export. Renders the song through a freshly compiled graph
// (independent of the live engine) applying the Main Mixer strip settings,
// then writes 16-bit PCM. The strip math mirrors engine.rs's ChannelStrip
// sum - keep the two in sync if the mixer model changes.

const BLOCK: usize = 512;
/// Extra render time after the last event so delay/reverb tails ring out.
const TAIL_SECONDS: f64 = 2.0;

pub struct ExportSpec<'a> {
    pub rack: &'a Rack,
    pub song: &'a Song,
    pub mixer: &'a MixerState,
    pub tempo_bpm: f64,
    pub sample_rate: f64,
    /// Render from beat 0 to here (song content end, in quarter beats).
    pub end_beats: f64,
}

/// A custom device name can contain anything - keep stem filenames safe.
fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c })
        .collect()
}

/// Name for a stem file: "CH3 Poly Synth 2".
fn stem_label(rack: &Rack, channel: usize) -> Option<String> {
    let to = crate::graph::InPort {
        device: crate::graph::HARDWARE_ID,
        port: channel * 2,
    };
    let conn = rack.connections.iter().find(|c| c.to == to)?;
    let device = rack.device(conn.from.device)?;
    Some(format!(
        "CH{} {} {}",
        channel + 1,
        sanitize_filename(device.display_name()),
        device.id
    ))
}

/// Render the mix to `path`. With `stems`, also writes one WAV per
/// connected mixer channel next to it (post-fader/pan/mute, pre-master -
/// standard stems), named "<base> - CH<n> <device>.wav". Returns the list
/// of files written. Everything renders in a single pass.
pub fn render_wav(
    spec: &ExportSpec,
    cache: &mut SampleCache,
    path: &Path,
    stems: bool,
) -> Result<Vec<std::path::PathBuf>, String> {
    let _offline = crate::plugin_host::OfflineRender::new(spec.rack, spec.sample_rate);
    let mut graph = spec.rack.compile(spec.sample_rate, cache);
    let mut compiled = spec.song.compile_with_audio(cache);

    // Mixer settings, local so automation can move them.
    let any_solo = spec.mixer.solos.iter().any(|s| *s);
    let mut levels = spec.mixer.levels;
    let mut pans = spec.mixer.pans;
    let mut sends = spec.mixer.sends;
    let mut master = spec.mixer.master;
    let mut return_level = spec.mixer.return_level;

    let beats_per_sample = spec.tempo_bpm / 60.0 / spec.sample_rate;
    let song_frames = (spec.end_beats / beats_per_sample).ceil() as usize;
    let tail_frames = (TAIL_SECONDS * spec.sample_rate) as usize;
    let total_frames = song_frames + tail_frames;

    let writer_spec = hound::WavSpec {
        channels: 2,
        sample_rate: spec.sample_rate as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, writer_spec).map_err(|e| e.to_string())?;
    let mut written = vec![path.to_path_buf()];

    // One optional stem writer per connected mixer channel.
    let mut stem_writers: Vec<Option<hound::WavWriter<_>>> = Vec::new();
    if stems {
        let base = path.with_extension("");
        let base_str = base.to_string_lossy().into_owned();
        for c in 0..MIXER_CHANNELS {
            let writer = match stem_label(spec.rack, c) {
                Some(label) => {
                    let stem_path =
                        std::path::PathBuf::from(format!("{base_str} - {label}.wav"));
                    let w = hound::WavWriter::create(&stem_path, writer_spec)
                        .map_err(|e| e.to_string())?;
                    written.push(stem_path);
                    Some(w)
                }
                None => None,
            };
            stem_writers.push(writer);
        }
    }
    let mut return_stem = None;
    if stems && spec.rack.connections.iter().any(|c| {
        c.to.device == crate::graph::HARDWARE_ID && c.to.port >= crate::graph::RETURN_PORT
    }) {
        let base = path.with_extension("");
        let stem_path = std::path::PathBuf::from(format!("{} - Return.wav", base.to_string_lossy()));
        return_stem = Some(hound::WavWriter::create(&stem_path, writer_spec).map_err(|e| e.to_string())?);
        written.push(stem_path);
    }

    let mut cursor = 0usize;
    let mut control_cursor = 0usize;
    let mut frame = 0usize;
    while frame < total_frames {
        let block = BLOCK.min(total_frames - frame);
        let start_beats = frame as f64 * beats_per_sample;
        let end_of_block = (frame + block) as f64 * beats_per_sample;
        // The tail keeps processing (tails ring out) but the transport is
        // "stopped" so pattern devices fall silent.
        let in_song = frame < song_frames;

        if in_song {
            while let Some(event) = compiled.events.get(cursor) {
                if event.beat >= end_of_block {
                    break;
                }
                if event.via_cv {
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
                cursor += 1;
            }
            while let Some(event) = compiled.controls.get(control_cursor) {
                if event.beat >= end_of_block {
                    break;
                }
                graph.play_control(event.device, event.cc, event.value);
                control_cursor += 1;
            }
        } else if frame == song_frames {
            for node in graph.nodes.iter_mut() {
                node.dsp.all_notes_off();
            }
            graph.clear_seq_notes();
        }

        if in_song {
            for lane in compiled.lanes.iter_mut() {
                let Some(value) = lane.advance(start_beats) else { continue };
                if lane.device != crate::graph::HARDWARE_ID {
                    if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == lane.device) {
                        node.dsp.set_param(lane.param, value);
                    }
                    continue;
                }
                let (c, control) = (lane.param / 8, lane.param % 8);
                match (c < MIXER_CHANNELS, control) {
                    (true, 0) => levels[c] = value,
                    (true, 1) => pans[c] = value,
                    (true, 4) => sends[c] = value,
                    (false, 0) => master = value,
                    (false, 1) => return_level = value,
                    _ => {}
                }
            }
        }

        // Master fader applied at the mix sum, not here, so stems are
        // pre-master (standard stem convention).
        let strip_gains: [(f32, f32); MIXER_CHANNELS] = std::array::from_fn(|c| {
            let audible = !spec.mixer.mutes[c] && (!any_solo || spec.mixer.solos[c]);
            if !audible {
                return (0.0, 0.0);
            }
            crate::graph::strip_gains(levels[c], pans[c])
        });
        graph.set_send_gains(std::array::from_fn(|c| {
            let (l, r) = strip_gains[c];
            [l * sends[c], r * sends[c]]
        }));

        let ctx = crate::graph::ProcessCtx {
            sample_rate: spec.sample_rate,
            tempo_bpm: spec.tempo_bpm,
            playing: in_song,
            start_beats,
        };
        if in_song {
            let span = crate::song::AudioSpan {
                start_beats,
                beats_per_sample,
                tempo_bpm: spec.tempo_bpm,
                frames: block,
                wrap: None,
            };
            for region in &compiled.audio {
                graph.play_audio(region, &span);
            }
        }
        graph.process(block, &ctx);

        for i in 0..block {
            let mut mix = [0.0f32; 2];
            for (c, (gl, gr)) in strip_gains.iter().enumerate() {
                let l = graph.master(c * 2).map(|b| b[i]).unwrap_or(0.0) * gl;
                let r = graph.master(c * 2 + 1).map(|b| b[i]).unwrap_or(0.0) * gr;
                mix[0] += l;
                mix[1] += r;
                if let Some(Some(stem)) = stem_writers.get_mut(c) {
                    for s in [l, r] {
                        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        stem.write_sample(v).map_err(|e| e.to_string())?;
                    }
                }
            }
            for (side, out) in mix.iter_mut().enumerate() {
                let returned = graph
                    .master(crate::graph::RETURN_PORT + side)
                    .map_or(0.0, |b| b[i])
                    * return_level;
                *out += returned;
                if let Some(stem) = &mut return_stem {
                    let v = (returned.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    stem.write_sample(v).map_err(|e| e.to_string())?;
                }
            }
            for s in mix {
                let v = (s * master).clamp(-1.0, 1.0);
                writer
                    .write_sample((v * i16::MAX as f32) as i16)
                    .map_err(|e| e.to_string())?;
            }
        }
        frame += block;
    }

    writer.finalize().map_err(|e| e.to_string())?;
    for stem in stem_writers.into_iter().flatten().chain(return_stem) {
        stem.finalize().map_err(|e| e.to_string())?;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKind;
    use crate::song::{Clip, Note, Track};
    use std::sync::Arc;

    /// Sampled instruments stream from disk; a bounce runs faster than that
    /// unless the plugin is told it's offline. Needs sfizz and an SFZ sound.
    #[test]
    fn export_keeps_a_held_sampled_note() {
        let _guard = crate::plugin_host::tests::plugin_test_guard();
        let plugins = crate::plugin_host::discovered();
        let Some(choice) = plugins
            .iter()
            .find(|p| p.path.to_string_lossy().contains("#sfz="))
        else {
            eprintln!("SKIP: no sfizz or no SFZ instruments installed");
            return;
        };
        let mut rack = Rack::new();
        let host = rack.add_device(DeviceKind::PluginHost);
        rack.devices.iter_mut().find(|d| d.id == host).expect("added").samples[0] = Some(choice.path.clone());
        let mut song = Song::default();
        song.tracks.push(Track {
            device: host,
            clips: vec![Clip {
                start: 0.0,
                length: 8.0,
                notes: vec![Note { key: 60, start: 0.0, length: 8.0, velocity: 0.8 }],
                audio: None,
                controls: Vec::new(),
            }],
            snap: crate::song::default_snap(),
            via_cv: false,
            midi_channel: None,
        });

        // The instance playing live, which the bounce must leave alone.
        let live = crate::plugin_host::load(host, &choice.path, 44100.0, &[], None)
            .expect("plugin loads");
        let path = std::env::temp_dir().join("pengo_export_sfz_test.wav");
        let spec = ExportSpec {
            rack: &rack,
            song: &song,
            mixer: &MixerState::default(),
            tempo_bpm: 120.0,
            sample_rate: 44100.0,
            end_beats: 8.0,
        };
        render_wav(&spec, &mut SampleCache::default(), &path, false).expect("render");
        let samples: Vec<u16> = hound::WavReader::open(&path)
            .expect("open wav")
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .collect();
        std::fs::remove_file(&path).ok();
        // Peak of each half second of the four the note is held.
        let peaks: Vec<u16> = samples[..44100 * 8]
            .chunks(44100)
            .map(|c| c.iter().copied().max().unwrap_or(0))
            .collect();
        eprintln!("{}: {peaks:?}", choice.name);
        assert!(peaks.iter().all(|&p| p > 100), "note cut off: {peaks:?}");

        let after = crate::plugin_host::instance(host).expect("still there");
        assert!(Arc::ptr_eq(&live, &after), "export replaced the live instance");
        crate::plugin_host::release(host);
    }

    #[test]
    fn export_renders_audible_wav() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let mut song = Song::default();
        song.tracks.push(Track {
            device: synth,
            clips: vec![Clip {
                start: 0.0,
                length: 4.0,
                notes: vec![Note {
                    key: 60,
                    start: 0.0,
                    length: 2.0,
                    velocity: 1.0,
                }],
                audio: None,
                controls: Vec::new(),
            }],
            snap: crate::song::default_snap(),
            via_cv: false,
            midi_channel: None,
        });

        let path = std::env::temp_dir().join("pengo_export_test.wav");
        let spec = ExportSpec {
            rack: &rack,
            song: &song,
            mixer: &MixerState::default(),
            tempo_bpm: 120.0,
            sample_rate: 44100.0,
            end_beats: 4.0,
        };
        let files =
            render_wav(&spec, &mut SampleCache::default(), &path, true).expect("render");
        // Mix + one stem (the synth on channel 1).
        assert_eq!(files.len(), 2, "expected mix + 1 stem, got {files:?}");

        for file in &files {
            let mut reader = hound::WavReader::open(file).expect("open wav");
            let spec_read = reader.spec();
            assert_eq!(spec_read.channels, 2);
            assert_eq!(spec_read.sample_rate, 44100);
            let peak = reader
                .samples::<i16>()
                .map(|s| s.unwrap().unsigned_abs())
                .max()
                .unwrap_or(0);
            // 2 s note at full velocity: clearly audible in mix and stem.
            assert!(
                peak > 2000,
                "{} nearly silent (peak {peak})",
                file.display()
            );
        }
        for file in files {
            std::fs::remove_file(file).ok();
        }
    }

    #[test]
    fn export_follows_a_mixer_lane() {
        let mut rack = Rack::new();
        let synth = rack.add_device(DeviceKind::Synth);
        let mut song = Song::default();
        song.tracks.push(Track {
            device: synth,
            clips: vec![Clip {
                start: 0.0,
                length: 4.0,
                notes: vec![Note { key: 60, start: 0.0, length: 4.0, velocity: 1.0 }],
                audio: None,
                controls: Vec::new(),
            }],
            snap: crate::song::default_snap(),
            via_cv: false,
            midi_channel: None,
        });
        // Channel 1's fader: down for two beats, then up.
        song.lanes.push(crate::song::Lane {
            device: crate::graph::HARDWARE_ID,
            param: crate::song::mixer_param(0, 0),
            label: "CH 1 LEVEL".into(),
            min: 0.0,
            max: 1.25,
            log: false,
            points: vec![(2.0, 0.0), (2.01, 0.8)],
        });

        let path = std::env::temp_dir().join("pengo_export_lane_test.wav");
        let spec = ExportSpec {
            rack: &rack,
            song: &song,
            mixer: &MixerState::default(),
            tempo_bpm: 120.0,
            sample_rate: 44100.0,
            end_beats: 4.0,
        };
        let files =
            render_wav(&spec, &mut SampleCache::default(), &path, false).expect("render");
        let samples: Vec<u16> = hound::WavReader::open(&files[0])
            .expect("open wav")
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .collect();
        std::fs::remove_file(&files[0]).ok();
        // Stereo at 44.1 kHz and 120 bpm: 44100 samples per beat.
        let peak = |from: usize, to: usize| *samples[from * 44100..to * 44100].iter().max().unwrap();
        assert_eq!(peak(0, 1), 0, "fader is down for the first beats");
        assert!(peak(3, 4) > 2000, "fader came back up: {}", peak(3, 4));
    }

    #[test]
    fn export_includes_recorded_audio() {
        let take = std::env::temp_dir().join("pengo_export_take.wav");
        let wav = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&take, wav).unwrap();
        for _ in 0..8000 {
            writer.write_sample(0.5f32).unwrap();
        }
        writer.finalize().unwrap();

        let mut rack = Rack::new();
        let track = rack.add_device(DeviceKind::AudioTrack);
        let mut song = Song::default();
        song.sync_tracks(&rack);
        assert_eq!(song.tracks[0].device, track);
        song.tracks[0].clips.push(Clip {
            start: 2.0,
            length: 2.0,
            notes: Vec::new(),
            audio: Some(take.clone()),
            controls: Vec::new(),
        });

        let path = std::env::temp_dir().join("pengo_export_audio_test.wav");
        let spec = ExportSpec {
            rack: &rack,
            song: &song,
            mixer: &MixerState::default(),
            tempo_bpm: 120.0,
            sample_rate: 44100.0,
            end_beats: 4.0,
        };
        let files =
            render_wav(&spec, &mut SampleCache::default(), &path, false).expect("render");
        let samples: Vec<u16> = hound::WavReader::open(&files[0])
            .expect("open wav")
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .collect();
        std::fs::remove_file(&files[0]).ok();
        std::fs::remove_file(&take).ok();
        let peak = |from: usize, to: usize| *samples[from * 44100..to * 44100].iter().max().unwrap();
        assert_eq!(peak(0, 2), 0, "nothing before the clip");
        assert!(peak(2, 3) > 2000, "the take is in the mix: {}", peak(2, 3));
    }

    #[test]
    fn export_plays_recorded_pitch_bend() {
        let render = |controls: Vec<crate::song::ControlPoint>, name: &str| {
            let mut rack = Rack::new();
            let synth = rack.add_device(DeviceKind::Synth);
            let mut song = Song::default();
            song.sync_tracks(&rack);
            assert_eq!(song.tracks[0].device, synth);
            song.tracks[0].clips.push(Clip {
                start: 0.0,
                length: 4.0,
                notes: vec![Note { key: 60, start: 0.0, length: 3.0, velocity: 1.0 }],
                audio: None,
                controls,
            });
            let path = std::env::temp_dir().join(name);
            let spec = ExportSpec {
                rack: &rack,
                song: &song,
                mixer: &MixerState::default(),
                tempo_bpm: 120.0,
                sample_rate: 44100.0,
                end_beats: 4.0,
            };
            let files = render_wav(&spec, &mut SampleCache::default(), &path, false).expect("render");
            let samples: Vec<i16> = hound::WavReader::open(&files[0])
                .expect("open wav")
                .samples::<i16>()
                .map(Result::unwrap)
                .collect();
            std::fs::remove_file(&files[0]).ok();
            samples
        };
        let plain = render(Vec::new(), "pengo_export_unbent.wav");
        let bend = crate::song::ControlPoint { start: 1.0, cc: crate::song::BEND_CC, value: 1.0 };
        let bent = render(vec![bend], "pengo_export_bent.wav");
        // 120 bpm: beat 1 is half a second, two samples a frame.
        let before = 44100 / 2 * 2 - 2048;
        assert_eq!(plain[..before], bent[..before], "identical until the bend");
        assert_ne!(plain[before + 4096..88200], bent[before + 4096..88200], "bent after it");
    }
}
