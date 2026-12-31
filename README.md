# Pengo

<p align="center"><img src="assets/pengo-logo.webp" alt="Pengo logo: a penguin in a circle" width="200"></p>

A rack-based mini-DAW for Linux, inspired by the workflow of Reason Studios' Reason. Built in Rust with [egui](https://github.com/emilk/egui) for the interface and [cpal](https://github.com/RustAudio/cpal) for audio.

Pengo recreates the ideas that make Reason distinctive - a virtual rack of hardware-style devices you patch together with cables, a track-based sequencer with a piano roll, and a console-style mixer - as an original, self-contained application. It is not affiliated with or endorsed by Reason Studios; all code, artwork and sounds are original.

**📖 New here? The complete user guide is in [MANUAL.md](MANUAL.md)** - every device control, workflows from empty rack to exported stems, recipes, and troubleshooting.

---

## What's new - 31 December 2026

- **SFZ sounds in the Plugin Host menu** - with sfizz installed, every `.sfz` instrument under `~/Music/SFZ-Instruments` is listed by name, ready to pick
- **WAV export** - hosted plugins now render in offline mode, so sampled instruments no longer cut out in the exported file
- **MIDI keyboard at startup** - Pengo connects to your keyboard instead of Linux's "Midi Through" port
- **Plugin loading** - plugins can now find their own files, which fixes a Surge XT crash on load
- **Security** - updated `zbus` and `zvariant` to clear three advisories

---

## Contents

1. [Features at a glance](#features-at-a-glance)
2. [Building and running](#building-and-running)
3. [The three work areas](#the-three-work-areas)
4. [The Transport Panel](#the-transport-panel)
5. [The Rack and its devices](#the-rack-and-its-devices)
6. [The Sequencer and piano roll](#the-sequencer-and-piano-roll)
7. [The Main Mixer](#the-main-mixer)
8. [Playing with the computer keyboard](#playing-with-the-computer-keyboard)
9. [Projects, export and files](#projects-export-and-files)
10. [Keyboard shortcuts](#keyboard-shortcuts)
11. [Architecture notes (for developers)](#architecture-notes-for-developers)
12. [Current limitations and roadmap](#current-limitations-and-roadmap)

---

## Features at a glance

- **Virtual rack** with 24 device types: instruments, effects, players and utilities stacked like hardware, each with an original skeuomorphic faceplate
- **Front and rear rack views** - press Tab to flip the rack and patch audio cables between devices by dragging between jacks
- **Real-time audio engine** - lock-free, allocation-free audio thread; the transport clock is sample-accurate and owned by the engine
- **Sequencer** with tracks, drag-and-resize clips, a piano roll (grids from 1/4 down to 1/64 triplets, horizontal and vertical zoom, velocity lane, clickable audition keyboard) and live recording, including pitch bend and controllers
- **Players** - an arpeggiator, scales and chords, and a note echo that drive any instrument and can be chained
- **Combinator** - group devices into one layered instrument or effect with four assignable rotaries
- **Audio tracks** - record a microphone or line input alongside the instruments
- **Automation** - draw or record lanes for any knob or fader
- **Sample playback** - load your own WAV / AIFF / MP3 / FLAC / OGG one-shots and instruments, including NN-XT-style key/velocity zone mapping in the Multi Sampler
- **Patches and drumsets** - save any device's settings as a `.orpt` patch; drum devices also save sounds-only `.orkit` drumsets that swap kits without touching the pattern
- **Preset browser** - every device kind has its own `presets/<device>/` folder with a searchable, category-grouped in-app browser, ready to use even before you've populated it
- **VST3 hosting** - run third-party VST3 instruments as rack devices, playable from the piano roll; open each plugin's own GUI in a floating window (knob moves there sync back for saving) or use the auto-generated parameter panel; the plugin's full internal state (loaded preset and all) persists in projects and patches
- **Console mixer** - 8 channel strips with faders, pan, a post-fader send, one-click insert effects, mute/solo and live LED metering, plus a master section with the effect return
- **Any time signature** - 3/4, 5/4, 6/8, 7/8... the metronome, bar grid and clip snapping all follow
- **Undo/redo** (Ctrl+Z / Ctrl+Shift+Z) for every rack, sequencer and mixer edit
- **Hardware MIDI input** - auto-connects to your MIDI keyboard: real velocity, pitch bend (±2 semitones), mod-wheel vibrato, and sustain pedal all work live and record into clips; other CCs forward to VST3 plugins. Switch ports from the rack toolbar; each track can listen to its own MIDI channel
- **Project save/load** (`.orsn` JSON files) and **WAV export**

---

## Building and running

### Requirements

- Linux (developed on ZorinOS 18 / Ubuntu-family; PipeWire or PulseAudio via ALSA)
- [Rust](https://rustup.rs/) (stable toolchain)
- A C linker, `pkg-config`, and the ALSA and XCB development files:

```bash
sudo apt install build-essential pkg-config libasound2-dev libxcb1-dev
```

### Build

```bash
cargo build --release
./target/release/pengo
```

The first build downloads and compiles all dependencies (a few minutes). Always use `--release` for actual music-making - debug builds may glitch under audio load.

### Desktop launcher

A desktop entry and icon are provided. To install them for your user:

```bash
mkdir -p ~/.local/share/applications
cat > ~/.local/share/applications/pengo.desktop <<EOF
[Desktop Entry]
Type=Application
Name=Pengo
Exec="$PWD/target/release/pengo"
Path=$PWD
Icon=$PWD/assets/pengo-logo.webp
Categories=AudioVideo;Audio;
Terminal=false
EOF
```

Run that from the Pengo folder.

Search "Pengo" in your app menu and pin it to the dash.

---

## The three work areas

Following Reason's classic layout, the window is divided into three vertically stacked areas, each toggled with a function key:

| Key | Area | What it does |
|-----|------|--------------|
| **F5** | Main Mixer | Console strips + master section |
| **F6** | Rack | Devices, patching, sound design |
| **F7** | Sequencer | Arrangement, piano roll, recording |

Visible areas stack in that order with draggable dividers between them. By default the Rack and Sequencer are shown.

---

## The Transport Panel

Always visible along the bottom:

- **Transport buttons**: to-start, rewind, fast-forward, stop, play, record-arm. Pressing stop twice returns to the song start (a Reason habit)
- **POS**: song position as bar.beat.sixteenth, driven by the audio engine's sample-accurate clock
- **TEMPO**: 20-999 BPM, draggable, changeable during playback
- **SIG**: time signature - drag the numerator (1-16), click the denominator to cycle 2/4/8/16. The metronome accents true downbeats; the sequencer's bars follow
- **LOOP** with L/R locator readouts - playback wraps seamlessly at the loop end; drag the loop region's edges or body on the sequencer ruler to resize or move it
- **CLICK**: metronome on/off (accented downbeat, synthesized click)
- **SNAP**: grid/snap division (1/4 down to 1/64, plus triplets - 1/64T included) for whichever instrument/track is currently selected in the Rack. Mirrors that track's piano-roll GRID setting

---

## The Rack and its devices

Create devices from the **CREATE** menu in the Rack toolbar; the **FILE** menu beside it (New/Open/Save/Save As/Export Mix/Export Stems/Export MIDI/Import MIDI) mirrors the keyboard shortcuts. Instruments are automatically connected to the first free Main Mixer channel and receive a sequencer track. Right-click a device's faceplate to delete it. Click a faceplate to give the device **Master Keyboard Input** (orange outline) - notes from your computer keyboard go to it. Any patch/drumset/project/export failure, or a sample that won't load, pops a native error dialog rather than only printing to the terminal.

Every device has a small **▾/▸ fold arrow** near its top-right corner - click it to collapse a large panel (Multi Sampler, Drum Sampler, Octo Slicer, Plugin Host, ...) down to a 1U strip showing just its name and patch display, or click again (▸) to unfold it. Folding only hides the front control panel - rear jacks and cables stay exactly as they were, so folding a device never breaks its routing. The fold state persists in projects.

### The rear of the rack

Press **Tab** (or the FRONT/REAR button) to flip the rack. Every device shows its jacks; the fixed **Hardware Interface** at the top exposes 8 stereo input pairs (the Main Mixer channels), plus a SEND output and RETURN input for sharing an effect between channels. **Drag from jack to jack** to connect a cable (red = audio, yellow = CV); **right-click a jack** to unplug it. Incompatible or cycle-creating connections are refused. Re-patching is seamless during playback.

### Instruments

| Device | Description |
|--------|-------------|
| **Poly Synth** | Two-oscillator subtractive synth (PolyBLEP saw/square/sine): per-oscillator octave and fine tune/detune, oscillator mix, free-running or reset oscillator phase, TPT lowpass with full ADSR filter envelope, velocity-to-filter and key tracking, amp ADSR with velocity-to-amp, POLY / MONO (retrigger) / LEGA (legato) play modes with glide, LFO to pitch and cutoff, built-in stereo chorus. Frequency/time knobs have an exponential feel. 38 presets ship in `presets/poly_synth/` - the original starter bank plus a 20-patch 80s pop/R&B bank (Prince/Scritti Politti/David Gamson-inspired brass, keys, bass, plucks - see MANUAL.md for the full list and playing tips). Right-click → Browse Presets... |
| **Sampler** | NN-19-style pitched sample playback: load one audio file, set the root key, play it across the keyboard. Waveform display, ADSR, lowpass filter, 8 voices, 3 round-robin sample slots (consecutive notes cycle through loaded alternates) |
| **Multi Sampler** | NN-XT-style zone engine: up to 16 zones, each with its own sample, key range, root key, velocity range, gain and 2 round-robin alternates (consecutive hits cycle the zone's loaded samples). A note plays every matching zone, so multisampled instruments (a piano sampled every few keys) and velocity layers (soft/hard samples on the same keys) both work, and combine. Global ADSR, filter and level. Patches store paths to your own audio files rather than embedding them, so map your own library and save a patch the same way (right-click → Save Patch) |
| **Drum Sampler** | 8 one-shot sample channels from your own library, each with 2 round-robin alternates (consecutive hits cycle through loaded takes, NN-XT style). Per channel: level, pitch (±12 st), decay, choke group (open/closed hats cut each other). 32-step pattern sequencer with 1/16 or 1/32 resolution and adjustable pattern length (1-32 steps) for odd meters |
| **Loop Slicer** | Loop slicer: load one loop, it's auto-chopped into slices by onset detection (SENS controls how many). Slices map upward from ROOT, one per key - a key selects *which slice* plays, not its pitch (PITCH transposes the whole loop). The key one semitone below ROOT retriggers the whole loop; with SYNC on it's time-stretched to LEN beats at the song tempo with pitch preserved (WSOLA), off it plays back at its natural length. Filter + level, waveform display with slice markers. **MANUAL** mode lets you edit slices by hand - click the waveform to add a marker, drag to move it, right-click to remove it; **DETECT** re-seeds from auto-detection at the current SENS |
| **Octo Slicer** | 8 independent loops in one device - load a different loop per slot, then pick which one is **ACTIVE** for new triggers (a per-loop numbered button). Slicing, ROOT/PITCH, filter, and the ROOT-1 whole-loop SYNC trigger all work exactly like Loop Slicer, per loop. Switching ACTIVE only affects *new* triggers - a slice or whole-loop that's already playing keeps going even if you switch to another loop or its own loop rings out independently, so you can leave a loop stretching while you play slices from a different one. Each loop also has its own SENS, a LVL trim and its own **MANUAL** slice edits |
| **Plugin Host (VST3)** | Loads a VST3 instrument from `~/.vst3`, `/usr/lib/vst3` or `/usr/local/lib/vst3`. Generic knob panel generated from the plugin's parameters; notes, velocity, tempo and transport state are forwarded. Plugin choice and knob settings persist in projects |
| **Drum Machine** | 4 synthesized channels (kick/snare/hat/clap - no samples needed) with a 16-step sequencer |
| **Tone Generator** | Simple sine/saw test source, useful for checking signal chains |
| **Combinator** | Groups several rack devices into one instrument or effect: layers, four assignable rotaries, and patches that save the whole group |
| **Audio Track** | Records your default input (mic, guitar, synth) as clips with waveforms, and plays the takes back through the mixer |

Every instrument above also has a rear **SEQ CV + SEQ GATE** input pair - Reason's own "Sequencer Control" jack. Cable a CV/gate source (e.g. Step Sequencer) in and it triggers notes exactly like the keyboard/piano roll would, alongside normal play. The Players below plug in here.

### Players

A Player takes your notes and drives an instrument with them. Click an instrument, create a Player and it's cabled in for you.

| Device | Description |
|--------|-------------|
| **Arpeggiator** | Plays a held chord one note at a time: five modes, six tempo-synced rates, 1-4 octaves, gate length, hold |
| **Scales & Chords** | Snaps every key to a scale, and can build it into a chord from that scale |
| **Note Echo** | Repeats each note in time with the song, fading and optionally climbing or falling in pitch |

Players can be chained: Scales & Chords into the Arpeggiator, say, so one key becomes an arpeggiated chord.

### Effects

| Device | Description |
|--------|-------------|
| **Digital Delay** | Stereo delay, 20-1000 ms, interpolated read so the time knob glides without clicks. TIME/FEEDBACK/WET plus SYNC (locks the delay time to the song tempo at a chosen note division instead of raw ms), PING-PONG (feedback alternates left/right instead of each side repeating independently) and TONE (lowpass in the feedback path, darkening repeats over time) |
| **Reverb** | Freeverb topology (8 combs + 4 allpasses per channel), SIZE/DAMP/WET plus PREDLY (0-100ms predelay before the tail starts, for separation from the dry signal), WIDTH (stereo spread of the tail, 0 = mono collapse) and HICUT (lowpass shaping the tail's brightness) |
| **4-Band EQ** | Four RBJ peaking bands, 40 Hz-16 kHz, ±15 dB, each with its own Q (0.1-10) |
| **Compressor** | Feed-forward, stereo-linked; threshold/ratio/attack/release/makeup, plus KNEE (soft-knee width), SIDECHAIN (duck from the rear SC L/R inputs instead of the main signal) and MIX (dry/wet, for parallel compression) |

### Utilities

| Device | Description |
|--------|-------------|
| **Line Mixer 6:2** | Six stereo channels with level/pan/mute and a master - for submixing inside the rack. Stereo LED meter on its own output |
| **Line Mixer 12:2** | Line Mixer 6:2's bigger sibling - twelve channels, level as a sliding fader (Reason's own mixer convention) instead of a knob, same pan/mute/master. Stereo LED meter on its own output |
| **Gain Tool** | Simple stereo gain |
| **Dual LFO** | Two independent modulation sources (sine/triangle/square/random sample-&-hold, free-running Hz or tempo-synced), each on its own CV output. No audio ports; cable a CV output into a compatible CV input (e.g. Tone Generator's PITCH CV) |
| **CV Merger & Splitter** | Pure CV routing, no processing: 2 MERGE sections (sum 4 CV inputs into 1) and 2 SPLIT sections (duplicate 1 CV input to 4 outputs). No params, no audio ports |
| **Step Sequencer** | 16-step CV/gate sequencer - click/drag a step to set its value (turns it on), right-click to turn it off. CV OUT holds each on step's value (bipolar); GATE OUT pulses high for a settable fraction of the step. Outputs curve + gate only (not notes), fixed 1/16-note step rate |

All knobs: **drag vertically** to turn, **double-click** to reset to default.

### Patches and drumsets

Right-click any device's faceplate for **Save Patch...** / **Load Patch...** - a patch (`.orpt`, human-readable JSON) captures the device's full settings, including its sample slots or VST3 plugin choice. Loading requires the same device type, so a Poly Synth patch won't land on a Delay. The loaded patch's name shows on an LCD under the device name (and persists in projects). Build yourself a library of go-to sounds and recall them in any project.

**Browse Presets...** (same right-click menu) opens a window onto that device's own dedicated folder under `presets/` (one per device kind, e.g. `presets/poly_synth/`) - every `.orpt` there, grouped by category, searchable by name/category/description, click to load instantly. The folder exists (and is browsable) for every device kind even before you've put anything in it - drop a file in later and it shows up next time you open the browser, no rebuild needed. Poly Synth ships with 38 presets and most other devices with a few starting points, including three complete Combinator setups. Devices that use samples or plugins start empty, as does CV Merger & Splitter.

Drum devices additionally offer **Save Drumset... / Load Drumset...** (`.orkit`): a drumset is the *sounds only* - samples plus channel level/pitch/decay/choke - without the step pattern, so you can swap kits under a beat you've already programmed. (A full patch, by contrast, includes the pattern.)

### Loading samples

Sampler, Multi Sampler, Drum Sampler and Loop Slicer slots show a **LOAD...** button (light brushed-metal fill, right-click clears). Supported formats: WAV, AIFF, MP3, FLAC, OGG. Projects store file *paths* (like Reason patches) - the audio is reloaded from disk when a project opens, so keep your library folders in place.

---

## The Sequencer and piano roll

### Tracks and clips

Every playable device automatically gets a track (delete the device, the track goes too). Click a track header to give its device keyboard input.

Each track header also has a **CV** toggle. Off (default): notes reach the instrument directly, fully polyphonic - nothing about existing projects changes. On: notes are delivered as a single CV (pitch) + Gate (on/off) signal into the instrument's rear SEQ CV/GATE input instead - the same connection Step Sequencer or the Arpeggiator uses. This is inherently **monophonic** (one CV/Gate pair can only hold one note at a time, same as real analog gear) - turn it on to send a track into whatever is cabled to those inputs. If the target instrument's SEQ CV/GATE input is already cabled to something else, that cable wins and the track's notes are simply not delivered to it.

In the **arrange area**:

- **Double-click empty space** on a track: create a one-bar clip and open it for editing
- **Click a clip** to select it (white outline), then **Ctrl+C** to copy, **Ctrl+V** to paste at the playhead's bar - onto the *selected track*, so a bassline can be pasted onto a different instrument - or **Ctrl+D** to duplicate it right after itself (fast loop building)
- **Drag a clip** to move it (snaps to beats)
- **Drag a clip's right edge** to make it any length you need (the cursor changes to a resize arrow)
- **Double-click a clip** to open it in the editor; **right-click** deletes it
- Click or drag in the **ruler** to move the playhead; the loop region shows as an orange band

### The piano roll editor

Opens below the arrange area:

- A **playable piano keyboard** runs down the left edge - click a key to hear that note on the clip's device (drum channels, sampler zones, synth notes, plugin notes); drag up/down for a glissando. Perfect for finding which key holds which sample
- **Draw notes** by clicking (one grid cell) or click-dragging (longer notes) on empty space; **right-click erases**, or select a note and press Delete/Backspace. Notes brighten with velocity
- **Move notes**: click-drag a note's body to change its start time and pitch together; a plain click just selects it (clicking no longer deletes). Dragging a note in a multi-note selection moves the whole group together
- **Resize notes**: drag a note's left or right edge (cursor turns into a resize arrow) to trim its start or end independently, grid-snapped, down to one grid cell minimum. Dragging the edge of any note in a multi-note selection resizes the whole group together
- **Select groups of notes**: Shift+drag a rubber band around them (Shift+click toggles single notes). Selected notes get white outlines. **Ctrl+C** copies the selection, **Ctrl+V** pastes it into the *currently open* clip at the playhead (grid-snapped; pitch preserved), growing the clip if the paste extends past its current end. To move a phrase to another part of the song, open that clip first (double-click it) and paste - the clipboard survives switching clips. **Delete/Backspace** removes the selection (or the selected clip when no notes are selected)
- **GRID** selector: 1/4, 1/8, 1/16, 1/32, 1/64 - each with a triplet variant (1/8T ... 1/64T). Strong grid lines always mark the true beats and bars of your time signature, even on triplet grids. Changing grid never moves existing notes. It's a per-track setting, saved with the project, and mirrors the **SNAP** selector in the Transport for whichever instrument/track is currently selected
- **Zoom**: Ctrl+scroll = horizontal, Ctrl+Shift+scroll = vertical; or use the ZOOM H/V fields in the header
- **+BAR / −BAR** buttons change the clip length in whole bars
- **Velocity lane** at the bottom (scrolls in sync): each note shows a bar; click or drag to shape velocities. Poly Synth, Sampler and VST3 plugins respond

### Recording

1. Select an instrument (click its device or track)
2. Arm **⏺**, press **Space**
3. Play the computer keyboard - when you stop, the take becomes a clip on that track, snapped to bar boundaries, ready to tidy in the piano roll

To record a microphone or instrument, create an **Audio Track**, pick its input and record the same way. See the [manual](MANUAL.md#audio-track-instrument).

**Automation:** right-click any knob or fader and pick Automate to get a lane under the tracks, or arm Record and move the control while the song plays. Click a lane to add points, drag to move them, right-click to remove. See the [manual](MANUAL.md#automation-lanes).

---

## The Main Mixer

Eight console strips (one per Hardware Interface stereo pair) plus the Master Section. Each strip's **SEND** knob feeds the Hardware Interface's SEND outputs after the fader, and **RETURN** on the Master Section brings the effect patched there back into the mix:

- Each strip shows the device feeding it, with **pan**, a **fader** (unity marked at 0.8, double-click resets), **M**ute, **S**olo, and a live **LED meter** fed by peaks measured on the audio thread
- Each strip's border is tinted to match its feeding device's own faceplate colour from the Rack, and a groove divider separates every strip - the fastest way to spot "which fader is my synth" across a full mixer without reading labels
- **M**/**S** light up as filled buttons (not just coloured text) when active, so mute/solo state is unmistakable at a glance
- **Solo** works console-style: soloing any channel silences the others (click-free, smoothed)
- The **Master Section** has the master fader and stereo L/R meters

The **FX** button on a strip adds an insert effect and cables it in for you.

Strip processing (smoothed gains, equal-power pan) runs inside the audio engine.

---

## Playing with the computer keyboard

Two octaves, laid out like a piano:

```
 black keys:   S D   G H J     2 3   5 6 7
 white keys:  Z X C V B N M   Q W E R T Y U I
 notes:       C3............  C4..............C5
```

The computer keyboard starts at C3, so it doesn't reach the drum notes (Drum Sampler channels on C2-G2, Drum Machine pads on C2/D2/D#2/F#2): play those from the piano roll's keyboard or a MIDI keyboard. Notes route to whichever device holds Master Keyboard Input. Loop Slicer is the exception to "key = pitch": ROOT..ROOT+N-1 each select a *slice*, and ROOT-1 retriggers the whole loop.

### Hardware MIDI input

A physical MIDI keyboard works the same way - notes go to whichever device holds Master Keyboard Input (or to the tracks set to that MIDI channel: right-click a track header), with real velocity (the computer keyboard is always fixed at full velocity; a MIDI keyboard isn't). Pengo auto-connects to the first available MIDI input port on startup; the rack toolbar's **MIDI** button shows the connected port's name (or "MIDI: none") and opens a menu to pick a different port or disconnect. Recording works identically regardless of which input drove the notes.

---

## Projects, export and files

- **Projects** save as `.orsn` files - human-readable JSON containing every device and knob setting, all cables, clips, notes and velocities, tempo, time signature, per-track snap, loop, and the full mixer state. Sample and plugin references are stored as paths
- All of the above are also on the Rack's **FILE** menu, next to CREATE
- **WAV export** (Ctrl+E) bounces the whole song offline - all devices, effects, drum patterns and mixer settings - to a 16-bit stereo WAV, with a 2-second tail for reverbs to ring out. The render length covers your clips or the loop region, whichever is longer
- **Stem export** (Ctrl+Shift+E) writes the mix *plus* one WAV per connected mixer channel in a single render pass, named after the feeding device (`song - CH1 Poly Synth 1.wav`, ...). Anything patched into RETURN gets its own `- Return.wav` stem. Stems are post-fader/pan/mute but pre-master - the standard convention for mixing elsewhere
- **MIDI export** writes the piano-roll note data (not audio) as a Standard MIDI File, so a part can be reused in another DAW or sampler. **Export MIDI - Song** (Ctrl+M) writes every track with notes as one multi-track `.mid` file, each track named after its device. **Export MIDI - Selected Track** (Ctrl+Shift+M) exports just the track holding Master Keyboard Input (click a faceplate to select it) as a 2-track file (tempo + notes). Note keys export as plain MIDI note numbers even for slice-selector devices (Loop Slicer/Octo Slicer, Drum Sampler/Machine) - the most faithful translation of what the piano roll already treats them as
- **MIDI import** (Ctrl+I) opens a `.mid` file and shows every track it found (name + note count) so you can pick a **device kind** for each one (or Skip it) and optionally **Load Patch...** a matching `.orpt` before anything is created - nothing happens until you click Import. Each imported track becomes a new device + track with one clip holding that track's notes, snapped to whole bars. Sustain-pedal (CC64) data is baked into note lengths, so pedalled piano performances import sounding held rather than choppy. The file's tempo/time signature (if present) can optionally be applied to the project too, each behind its own checkbox
- Older project files remain loadable as the app grows (new device parameters are padded with defaults on load)

---

## Keyboard shortcuts

| Shortcut | Action |
|----------|--------|
| F5 / F6 / F7 | Toggle Mixer / Rack / Sequencer |
| Tab | Flip rack front/rear |
| Space | Play / stop |
| L | Loop on/off |
| Ctrl+N | New project |
| Ctrl+O | Open project |
| Ctrl+S | Save (Ctrl+Shift+S: save as) |
| Ctrl+Z | Undo |
| Ctrl+Shift+Z / Ctrl+Y | Redo |
| Shift+drag / Shift+click | Select notes in the piano roll (rubber band / toggle) |
| Ctrl+C / Ctrl+V | Copy / paste the note selection, or the selected clip |
| Ctrl+D | Duplicate selected clip after itself |
| Delete / Backspace | Delete note selection (or selected clip) |
| Ctrl+E | Export WAV mix |
| Ctrl+Shift+E | Export mix + per-channel stems |
| Ctrl+M | Export MIDI - whole song |
| Ctrl+Shift+M | Export MIDI - selected track |
| Ctrl+I | Import MIDI... |
| Ctrl+scroll | Piano roll horizontal zoom |
| Ctrl+Shift+scroll | Piano roll vertical zoom |
| Z-M, Q-I rows | Play notes |

---

## Architecture notes (for developers)

The codebase is organised as one module per concern:

```
src/
  main.rs        entry point, window/icon setup
  lib.rs         the engine as a library, for other programs
  app.rs         top-level state, layout, key handling, file actions
  engine.rs      the audio thread: cpal callback, transport clock,
                 metronome, mixer strips, command/graph/song rings
  graph.rs       rack model + compiled audio graph
  song.rs        tracks/clips/notes + compiled event list
  record.rs      audio recording to WAV takes
  editor.rs      VST3 plugin editor windows
  midi_import.rs / midi_export.rs   Standard MIDI Files
  project.rs     .orsn save/load (serde)
  export.rs      offline WAV renderer
  sample.rs      audio file decoding (symphonia) + sample cache
  plugin_host.rs VST3 discovery and instance loading (vst3-host crate)
  midi_input.rs  hardware MIDI input (midir crate) - note parsing + connection
  undo.rs        snapshot-based undo/redo history
  devices/       one module per rack device (DSP + faceplate UI)
  rack_ui.rs / seq_ui.rs / mixer_ui.rs   the three areas
  transport.rs   transport panel
  widgets.rs     hardware-style controls (knobs, faders, jacks, meters)
  theme.rs       colour palette
```

Key design decisions:

- **The audio thread never allocates, locks or touches the filesystem.** The UI communicates through lock-free ring buffers (commands, compiled graphs, compiled songs); state flows back through atomics (position, playing, meter peaks)
- **Topology edits compile a new graph on the UI thread** (topological sort, preallocated buffers) and swap it in atomically. Device DSP state survives the swap by matching device ids and box-swapping; discarded graphs are returned to the UI thread for deallocation
- **Parameters are a flat `Vec<f32>` per device**, mirrored UI-side (source of truth) and pushed as commands. Sample/plugin references live in per-device "slots" persisted as paths
- **Song playback** compiles clips into a beat-sorted event list; the engine walks it with a cursor, reseeking on seek/loop/edit

Tests (`cargo test`) cover project round-trips, audio decoding, offline export rendering, undo/redo history, hardware MIDI input (against a real virtual ALSA port, not just message parsing), and (when a VST3 is installed) end-to-end plugin hosting. `tests/ui.rs` drives the interface headlessly.

---

## Current limitations and roadmap

Honest list of what's not there yet:

- **VST3 plugin editors open in floating windows**, not inside the rack; the faceplate's own knobs cover only the first 64 parameters
- **Audio recording is simple** - default system input only, monitoring is a plain MONITOR button (use headphones), latency compensation relies on what the sound driver reports, one take per loop pass
- **MIDI import ignores** pitch bend, the mod wheel and other controllers, apart from the sustain pedal
- **MIDI keyboard input** has been tested against a virtual port only, not a physical controller
- **Step Sequencer** outputs CV and gate, not notes
- Rack cable edits briefly reload any VST3 plugin in the rack (settings survive)

## A note on legality and content

Pengo imitates a *workflow*, not a product: all code and artwork are original, no Reason assets, samples, patches or graphics are included, and you supply your own sample content. Do not use it to redistribute sounds you don't have rights to.
