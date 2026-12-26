use crate::graph::DeviceId;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

// Audio recording, UI side. The input stream's callback only copies samples
// into a ring buffer; the UI drains it every frame and writes a WAV file when
// the take ends.

/// Seconds of input the ring holds if the UI stalls.
const RING_SECONDS: usize = 10;

/// The most a driver is believed when it reports how late it is.
const MAX_DELAY_SECONDS: f64 = 0.5;

/// A delay one stream callback reports and another thread reads.
#[derive(Clone, Default)]
pub struct Delay(Arc<AtomicU32>);

impl Delay {
    pub fn set(&self, delay: std::time::Duration) {
        self.0.store(delay.as_micros().min(u128::from(u32::MAX)) as u32, Ordering::Relaxed);
    }

    pub fn seconds(&self) -> f64 {
        (f64::from(self.0.load(Ordering::Relaxed)) * 1e-6).min(MAX_DELAY_SECONDS)
    }
}

/// An open input: interleaved samples arriving in a ring buffer.
pub struct Capture {
    _stream: Option<cpal::Stream>,
    samples: rtrb::Consumer<f32>,
    sample_rate: u32,
    channels: usize,
    /// How long ago the sound card heard what it is handing over.
    delay: Delay,
}

impl Capture {
    /// A capture fed by hand, for tests: no sound card involved.
    pub fn manual(sample_rate: u32, channels: usize) -> (Self, rtrb::Producer<f32>) {
        let (tx, rx) = rtrb::RingBuffer::new(sample_rate as usize * channels * RING_SECONDS);
        (Self { _stream: None, samples: rx, sample_rate, channels, delay: Delay::default() }, tx)
    }
}

/// The live input on its way to the speakers, read by the audio thread.
pub struct InputFeed {
    samples: rtrb::Consumer<f32>,
    rate: f64,
    channels: usize,
    /// The two input frames being interpolated between, and how far along.
    from: [f32; 2],
    to: [f32; 2],
    along: f64,
}

impl InputFeed {
    /// Call once per output callback, before reading. Skips what has piled
    /// up, so the delay stays short. RT-safe.
    pub fn catch_up(&mut self, frames: usize, output_rate: f64) {
        let needed = (frames as f64 * self.rate / output_rate) as usize;
        let waiting = self.samples.slots() / self.channels;
        if waiting > needed + (self.rate * 0.1) as usize {
            for _ in 0..(waiting - needed - (self.rate * 0.03) as usize) * self.channels {
                let _ = self.samples.pop();
            }
        }
    }

    /// Fill `out` (input 1, input 2) at the output's sample rate, silent
    /// where nothing has arrived. A mono input fills both. RT-safe.
    pub fn read(&mut self, out: &mut [Vec<f32>; 2], frames: usize, output_rate: f64) {
        let step = self.rate / output_rate;
        for i in 0..frames {
            while self.along >= 1.0 && self.samples.slots() >= self.channels {
                let mut frame = [0.0; 2];
                for channel in 0..self.channels {
                    let sample = self.samples.pop().unwrap_or(0.0);
                    if let Some(slot) = frame.get_mut(channel) {
                        *slot = sample;
                    }
                }
                if self.channels == 1 {
                    frame[1] = frame[0];
                }
                self.from = self.to;
                self.to = frame;
                self.along -= 1.0;
            }
            let dry = self.along >= 1.0;
            for (side, buffer) in out.iter_mut().enumerate() {
                let mix = self.along as f32;
                buffer[i] = if dry { 0.0 } else { self.from[side] + (self.to[side] - self.from[side]) * mix };
            }
            if !dry {
                self.along += step;
            }
        }
    }
}

impl Capture {
    /// Hand the samples to the audio thread. The stream stays with the
    /// caller: dropping it closes the input.
    pub fn into_feed(self) -> (Option<cpal::Stream>, InputFeed) {
        let feed = InputFeed {
            samples: self.samples,
            rate: f64::from(self.sample_rate),
            channels: self.channels.max(1),
            from: [0.0; 2],
            to: [0.0; 2],
            along: 1.0,
        };
        (self._stream, feed)
    }
}

/// Start listening on the system's default input.
pub fn open_input() -> Result<Capture, String> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("no audio input device found")?;
    let supported = device
        .default_input_config()
        .map_err(|e| format!("no default input config: {e}"))?;
    let config: cpal::StreamConfig = supported.into();
    let (mut capture, mut tx) = Capture::manual(config.sample_rate, config.channels as usize);
    let delay = capture.delay.clone();
    let stream = device
        .build_input_stream(
            config,
            move |data: &[f32], info: &cpal::InputCallbackInfo| {
                let at = info.timestamp();
                delay.set(at.callback.duration_since(at.capture));
                for &sample in data {
                    // Full ring: drop rather than block the audio thread.
                    if tx.push(sample).is_err() {
                        break;
                    }
                }
            },
            |err| eprintln!("audio input error: {err}"),
            None,
        )
        .map_err(|e| format!("could not open the input: {e}"))?;
    stream.play().map_err(|e| format!("could not start recording: {e}"))?;
    capture._stream = Some(stream);
    Ok(capture)
}

/// One recording in progress.
pub struct Take {
    pub device: DeviceId,
    capture: Capture,
    /// Which input(s) to keep, see `devices::audio_track::INPUT_NAMES`.
    input: usize,
    /// Song position of the first sample kept, once any has arrived.
    start: Option<f64>,
    kept: Vec<f32>,
    /// Input frames still to drop because they fall before the song starts.
    skip: usize,
    /// Loudest input sample in the last drain, for the level readout.
    pub peak: f32,
}

/// A finished take: the file and where it goes on the timeline.
pub struct Recorded {
    pub file: PathBuf,
    pub start: f64,
    pub length: f64,
}

impl Take {
    pub fn new(device: DeviceId, capture: Capture, input: usize) -> Self {
        Self { device, capture, input, start: None, kept: Vec::new(), skip: 0, peak: 0.0 }
    }

    fn channels_out(&self) -> usize {
        if self.input == 2 && self.capture.channels > 1 { 2 } else { 1 }
    }

    pub fn seconds(&self) -> f64 {
        (self.kept.len() / self.channels_out()) as f64 / self.capture.sample_rate as f64
    }

    /// Collect what has arrived. `position` is the song position now and
    /// `output_delay` how many seconds after that the player hears it.
    pub fn drain(&mut self, position: f64, tempo_bpm: f64, output_delay: f64) {
        let channels = self.capture.channels;
        let frames = self.capture.samples.slots() / channels;
        if frames == 0 {
            return;
        }
        let out = self.channels_out();
        let first = if out == 2 { 0 } else { self.input.min(channels - 1) };
        // These samples end at `position`, so the take started that far back,
        // and further by the sound card's round trip: the player performs to
        // what has reached the speakers, and it takes a while to get back in.
        if self.start.is_none() {
            let beats_per_frame = tempo_bpm / 60.0 / self.capture.sample_rate as f64;
            let late = (output_delay + self.capture.delay.seconds()) * tempo_bpm / 60.0;
            let start = position - frames as f64 * beats_per_frame - late;
            if start < 0.0 {
                self.skip = (-start / beats_per_frame - 1e-6).ceil() as usize;
            }
            self.start = Some(start.max(0.0));
        }
        self.peak = 0.0;
        let skip = self.skip.min(frames);
        self.skip -= skip;
        for frame in 0..frames {
            for channel in 0..channels {
                let Ok(sample) = self.capture.samples.pop() else { return };
                if frame >= skip && channel >= first && channel < first + out {
                    self.kept.push(sample);
                    self.peak = self.peak.max(sample.abs());
                }
            }
        }
    }

    /// Write the file. `end` cuts the take off at that song position.
    /// `None` if nothing was heard.
    pub fn finish(self, dir: &Path, tempo_bpm: f64, end: Option<f64>) -> Result<Option<Recorded>, String> {
        let Some(start) = self.start else { return Ok(None) };
        let mut length = self.seconds() * tempo_bpm / 60.0;
        if let Some(end) = end {
            length = length.min(end - start);
        }
        if length <= 0.0 {
            return Ok(None);
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
        let file = free_name(dir);
        let spec = hound::WavSpec {
            channels: self.channels_out() as u16,
            sample_rate: self.capture.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let fail = |e: hound::Error| format!("can't write {}: {e}", file.display());
        let mut writer = hound::WavWriter::create(&file, spec).map_err(fail)?;
        for &sample in &self.kept {
            writer.write_sample(sample).map_err(fail)?;
        }
        writer.finalize().map_err(fail)?;
        Ok(Some(Recorded { file, start, length }))
    }
}

/// `take-<seconds since 1970>.wav`, numbered if that one is taken: an earlier
/// take is never overwritten.
fn free_name(dir: &Path) -> PathBuf {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut path = dir.join(format!("take-{now}.wav"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("take-{now}-{n}.wav"));
        n += 1;
    }
    path
}

/// Where takes are kept.
pub fn default_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Music").join("Pengo Recordings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_resamples_the_input_and_stays_close_behind_it() {
        let (capture, mut input) = Capture::manual(1000, 1);
        let (_, mut feed) = capture.into_feed();
        let mut out = [vec![0.0; 400], vec![0.0; 400]];
        for _ in 0..100 {
            input.push(0.5).unwrap();
        }
        // Output at twice the input rate: 100 frames in last about 200.
        feed.read(&mut out, 400, 2000.0);
        assert_eq!((out[0][100], out[1][100]), (0.5, 0.5));
        assert_eq!(out[0][300], 0.0, "nothing left to play");
        // Seconds of backlog are dropped rather than played late.
        for i in 0..5000 {
            input.push(i as f32).unwrap();
        }
        feed.catch_up(100, 1000.0);
        feed.read(&mut out, 100, 1000.0);
        assert!(out[0][5] > 4800.0, "{}", out[0][5]);
    }

    #[test]
    fn a_take_keeps_the_chosen_input_and_lines_up_with_the_song() {
        let (capture, mut input) = Capture::manual(1000, 2);
        let mut take = Take::new(1, capture, 1);
        for _ in 0..2000 {
            input.push(0.1).unwrap();
            input.push(0.7).unwrap();
        }
        // 120 BPM: 2 s of audio is 4 beats, ending at beat 12.
        take.drain(12.0, 120.0, 0.0);
        assert_eq!(take.seconds(), 2.0);
        let dir = std::env::temp_dir().join(format!("pengo_take_{}", std::process::id()));
        let done = take.finish(&dir, 120.0, Some(11.0)).unwrap().unwrap();
        assert_eq!((done.start, done.length), (8.0, 3.0), "cut off at the end given");
        let mut reader = hound::WavReader::open(&done.file).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.samples::<f32>().next().unwrap().unwrap(), 0.7);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_take_is_moved_back_by_the_sound_cards_delay() {
        let (capture, mut input) = Capture::manual(1000, 1);
        capture.delay.set(std::time::Duration::from_millis(100));
        let mut take = Take::new(1, capture, 0);
        for _ in 0..1000 {
            input.push(0.5).unwrap();
        }
        // 120 BPM: 1 s of audio is 2 beats, and 0.1 + 0.15 s late is half a beat.
        take.drain(4.0, 120.0, 0.15);
        assert_eq!(take.start, Some(1.5));

        // From the top of the song, what was played before it is dropped,
        // even when it arrives over several frames.
        let (capture, mut input) = Capture::manual(1000, 1);
        let mut take = Take::new(1, capture, 0);
        for drain in 0..5 {
            for _ in 0..100 {
                input.push(0.5).unwrap();
            }
            take.drain(0.2 * f64::from(drain + 1), 120.0, 0.25);
        }
        assert_eq!((take.start, take.seconds()), (Some(0.0), 0.25));
    }
}

#[cfg(test)]
mod hardware {
    /// Needs a real input: `cargo test hardware -- --ignored`. Counts what
    /// arrives and throws it away; nothing is kept.
    #[test]
    #[ignore]
    fn the_default_input_delivers_samples() {
        let capture = super::open_input().expect("open the default input");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let frames = capture.samples.slots() / capture.channels;
        println!("{frames} frames, {} channels at {} Hz", capture.channels, capture.sample_rate);
        assert!(frames > 0);
    }
}
