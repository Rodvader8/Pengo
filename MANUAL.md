# Pengo - User Manual

This is the complete guide to making music with Pengo. The [README](README.md) gives the short overview and build instructions; this manual explains every control and workflow.

---

## Contents

1. [Quick start: a sound in 60 seconds](#1-quick-start-a-sound-in-60-seconds)
2. [Core concepts](#2-core-concepts)
3. [The Transport](#3-the-transport)
4. [Working in the Rack](#4-working-in-the-rack)
5. [Device reference](#5-device-reference)
6. [The Sequencer](#6-the-sequencer)
7. [The Main Mixer](#7-the-main-mixer)
8. [Projects: saving and loading](#8-projects-saving-and-loading)
9. [Exporting your music](#9-exporting-your-music)
10. [Patches, drumsets and presets](#10-patches-drumsets-and-presets)
11. [Time signatures and odd meters](#11-time-signatures-and-odd-meters)
12. [Keyboard shortcut reference](#12-keyboard-shortcut-reference)
13. [Recipes and tips](#13-recipes-and-tips)
14. [Troubleshooting](#14-troubleshooting)

---

## 1. Quick start: a sound in 60 seconds

1. Launch Pengo (dash icon, or `./target/release/pengo`)
2. In the Rack (middle area), click **CREATE → Poly Synth**
3. Play your computer keyboard: **Z X C V B N M** is one octave, **Q W E R T Y U** the next
4. Press **F7** if the Sequencer isn't visible; **double-click** the empty track next to "Poly Synth" - a one-bar clip opens in the piano roll
5. Click cells to place notes, press **Space** - it plays and loops
6. **Ctrl+S** to save your project; **Ctrl+E** to export a WAV

That's the whole loop. Everything else is depth.

---

## 2. Core concepts

### The three areas

| Key | Area | Purpose |
|-----|------|---------|
| F5 | **Main Mixer** | Balance, pan, mute/solo, metering, master level |
| F6 | **Rack** | Create devices, design sounds, patch cables |
| F7 | **Sequencer** | Arrange clips, edit notes, record |

They stack vertically with draggable dividers. The **Transport** bar is always at the bottom.

### Signal flow

```
Instrument device ──▶ (optional effect devices) ──▶ Hardware Interface channel pair
                                                      │
                                       Mixer strip (level/pan/mute/solo)
                                                      │
                                              Master fader ──▶ speakers
```

- Creating an instrument **auto-routes** it to the first free mixer channel (of 8) and **auto-creates a sequencer track** for it.
- Effects are inserted by re-patching on the rack's rear (Tab): instrument → effect → Hardware Interface.
- The **Hardware Interface** at the top of the rack is fixed; its 8 stereo input pairs *are* the mixer channels.

### Notes and who receives them

One device at a time holds **Master Keyboard Input** (orange outline). Click a device's faceplate or its track header to give it input. Your computer keyboard, and recording, target that device. Song clips always play to their own track's device regardless.

---

## 3. The Transport

Left to right:

- **⏮ / ◀ / ▶▶** - jump to start, rewind 4 beats, forward 4 beats
- **⏹ Stop** - stops; press again to return to the song start
- **▶ Play** (Space) - the position display and playhead are driven sample-accurately by the audio engine
- **⏺ Record** - arms recording (see [Recording](#recording-a-performance))
- **POS** - bar.beat.sixteenth. "Beat" counts the time signature's own unit (in 6/8 it runs 1-6)
- **TEMPO** - drag, 20-999 BPM; live during playback
- **SIG** - time signature: drag the top number (1-16), click the bottom to cycle 2/4/8/16
- **LOOP** (L key) with L/R locator readouts - playback wraps seamlessly
- **CLICK** - metronome; the downbeat is accented, and the click follows the signature's beat unit
- **SNAP** - grid/snap division for the currently selected instrument/track (click a faceplate to select it): 1/4 down to **1/64**, each with a triplet (T) variant, so **1/64T** is available. This is the same value as the piano roll's GRID for that track - change it here or there, they stay in sync. Grayed out when nothing is selected

---

## 4. Working in the Rack

### Creating and managing devices

- **FILE** menu (left of CREATE) - New, Open..., Save, Save As..., Export Mix..., Export Stems...; same actions as their keyboard shortcuts, listed in §12
- **CREATE** menu lists all devices - instruments first
- **Click a faceplate** → gives that device keyboard input (orange outline)
- **Right-click a faceplate** → context menu:
  - **Save Patch... / Load Patch...** - the device's complete settings (`.orpt`)
  - **Save Drumset... / Load Drumset...** (drum devices) - sounds only, pattern untouched (`.orkit`)
  - **Delete Device**
- Knobs: **drag vertically** to turn, **double-click** to reset. Frequency and time knobs respond exponentially - fine control at the musical end of the range
- Any file failure (patch/drumset/project/export that can't be read or written, or a sample that fails to load) pops a native error dialog - it isn't just a console message you could miss

### The rear of the rack (Tab)

Press **Tab** to flip. Cables: **drag from a jack to a compatible jack** to connect (red = audio, yellow = CV). **Right-click a jack** to disconnect it. An input accepts one cable (a new one replaces it); outputs can fan out. Cycles are refused. Patching is glitch-free during playback.

To insert an effect: create it (it may grab a mixer channel - unplug that), then wire *instrument OUT → effect IN* and *effect OUT → Hardware Interface channel*.

---

## 5. Device reference

### Poly Synth (instrument)

Two-oscillator subtractive synthesizer, 8 voices. Each section below (OSC1, OSC2, LFO, FILT, AMP, OUT) has its own label chip and a groove divider from its neighbour on the faceplate, so the six groups of knobs stay visually distinct instead of running together.

**OSC1 / OSC2**: waveform button (SAW / SQR / SIN, anti-aliased), **OCT** (±2 octaves), **FINE/DET** (±50 cents). **MIX** blends osc1→osc2 (0 = osc1 only). Detune osc2 a few cents against osc1 for instant thickness.

**LFO**: **RATE** (0.05-20 Hz), **>PIT** (vibrato depth, up to ±1 semitone), **>CUT** (filter wobble).

**FILT** (TPT lowpass): **CUT**, **RES**, **ENV** (filter-envelope depth, up to +5 octaves), **VEL** (velocity opens the filter - expressiveness), **KEY** (key tracking: higher notes open the filter), and a full **A-D-S-R** for the filter envelope.

**AMP**: its own **A-D-S-R**, plus velocity→amp response.

**OUT**:
- **Play mode button** cycles **POLY** (chords) → **MONO** (one voice, retriggers envelopes - punchy bass) → **LEGA** (one voice, overlapping notes don't retrigger - classic legato leads; pair with GLIDE)
- **RST/FREE** - reset oscillator phase on each attack (consistent transients) or free-running (analog drift)
- **GLIDE** - portamento time between notes
- **CHOR** - built-in stereo chorus (this is where pads get wide)
- **LEVEL**

A starter preset bank ships in `presets/poly_synth/` - basses, pads, brass, strings, pluck, lead, keys. Right-click → Load Patch.

### Sampler (instrument)

One audio file played across the keyboard, NN-19 style.

- **LOAD...** any WAV/AIFF/MP3/FLAC/OGG (right-click clears); the waveform displays on the faceplate
- **ROUND ROBIN** - two extra slots beside the main one. Load alternate takes of the same sound and consecutive notes strict-cycle through the loaded slots (1 → 2 → 3 → 1, NN-XT style; empty slots are skipped). Kills the machine-gun effect on repeated notes
- **ROOT** - the key at which the sample plays unpitched (note-name readout beside it); other keys repitch by resampling
- **FILT** (lowpass **CUTOFF/RES**) and **AMP** (**ATK/DEC/SUS/REL**) each sit under their own label chip with a groove divider between them, then **LEVEL**. 8 voices, velocity-sensitive

Best for: one-shots, single-sample instruments, quick chops.

### Multi Sampler (instrument)

The zone engine for real multisampled instruments - your piano/bass libraries.

Top row: global **CUT/RES**, amp **ATK/DEC/SUS/REL**, **LVL**. A groove divider separates this global row from the zone table below.

Below, **16 zones**, each with:

| Control | Meaning |
|---------|---------|
| SAMPLE | The zone's audio file |
| KEY LO-HI | Which MIDI keys trigger it (0-127; middle C = 60) |
| ROOT | The key where the sample is unpitched |
| VEL LO-HI | Which velocities trigger it (1-127) |
| GAIN | Zone volume (knob) |
| RR 2 / RR 3 | Round-robin alternates: consecutive hits on the zone strict-cycle through its loaded samples (empty slots skipped) |

The KEY/VEL number fields and LOAD buttons have a light metal background rather than egui's default (which nearly matched this panel's colour), so a 16-zone table stays readable at a glance.

**A note plays every matching zone.** Three patterns fall out of this:

1. **Multisampling** - piano recorded at C1/C2/C3...: one zone per sample, key ranges split between them, each ROOT at its recorded pitch. Every key plays the nearest real recording.
2. **Velocity layers** - soft and hard recordings: two zones, same key range, VEL 1-80 and 81-127. The piano roll's velocity lane now switches real samples.
3. **Layering** - overlap ranges deliberately: sub + attack transient sounding together.

Use the piano roll's **clickable keyboard** to audition where your split points land. Save the finished map as a patch - that's your instrument, reusable in every project.

### Drum Sampler (instrument)

8 one-shot sample channels + a 32-step pattern sequencer.

- Header: **RES** (step = 1/16 or 1/32) and **STEPS** (pattern length 1-32; steps beyond it are dimmed and silent - the key to odd meters, see [§11](#11-time-signatures-and-odd-meters)), separated from the channel table below by a groove divider
- Per channel: **LOAD** (main sample, name shows on the button) + two small round-robin alternate slots beside it (load alternate takes of the same hit; each trigger strict-cycles through whichever of the 3 are loaded, NN-XT style - kills the machine-gun effect on repeated snare/hat hits), 32 step buttons (light grey when off, 4-step groups shaded, orange when on), **LVL**, **PIT** (±12 semitones), **DEC** (envelope 0.02-2 s), **CHK** (choke group - all choked channels cut each other; mark open+closed hats)
- The pattern runs whenever the transport plays. Channels also trigger from notes **C2-G2** - so you can sequence drums in the piano roll instead of (or on top of) the step grid, and finger-drum from the QWERTY keys

### Dr. Rex (instrument)

Loop slicer, Dr. Rex/Dr. Octo Rex-style: load one loop and it's automatically chopped into slices by onset detection - no manual slicing needed to get started.

- **LOAD...** any WAV/AIFF/MP3/FLAC/OGG. The waveform display shows an orange marker at every detected slice boundary, with a running "N slices" count underneath
- **SENS** - onset-detection sensitivity. Higher finds more, smaller slices; the markers update live as you drag it. Changing SENS recomputes the slices (like loading a new sample, it triggers a graph recompile)
- **ROOT** - the key where slice 1 starts; slices map upward one per key from there (up to 32). **Key selects *which slice* plays, not its pitch** - unlike every other sampler in the rack, notes here are a slice picker, not a keyboard. Slices always play at their recorded pitch
- **PITCH** - transposes the whole loop (±24 semitones), applied to every slice and to the whole-loop trigger below
- **FILT**: **CUTOFF/RES** lowpass, shared by slices and the whole-loop trigger
- **LOOP**: **LEN (beats)** sets the target length for the whole-loop trigger; **SYNC** on time-stretches the loop to fit LEN beats at the song tempo with pitch preserved (a WSOLA time-stretcher, the same technique used in professional loop players - it changes duration without the pitch-shifting side effect a simple speed change would cause); off, the loop plays at its natural recorded length
- **LEVEL**

**The key one semitone below ROOT** (ROOT-1) retriggers the *whole loop* from the start, instead of a single slice - this is the one fixed, always-available trigger regardless of how many slices were detected.

Best for: drum breaks, groove loops, vocal chops - anything you want to either play back intact in sync with the song, or shred into individual hits across the keyboard/piano roll.

### Plugin Host (VST3) (instrument)

Runs a third-party VST3 instrument as a rack device.

- The picker lists plugins found in `~/.vst3` (recommended - subfolders allowed), `/usr/lib/vst3` and `/usr/local/lib/vst3` (instruments first; **EJECT** unloads). Restart the app after installing new plugins - scanning happens at startup
- The faceplate shows a **generic knob panel** of the plugin's first 64 parameters (scrollable). The plugin's own graphical editor is *not* embedded (roadmap)
- Notes, velocity, tempo and play-state are forwarded; plugin choice + knob values save in projects and patches
- Quirk: rack cable edits briefly reload the plugin (settings survive; there's a short pause)

### Drum Machine (instrument)

4 synthesized channels - kick (pitch-sweep sine), snare (tone+noise), hat (filtered noise), clap (multi-burst noise) - no samples needed. 16-step rows (light grey off, orange on), per-channel LVL. Notes C2/D2/D#2/F#2 trigger pads. Good for quick electronic sketches; the Drum Sampler is the flagship for real kits.

### Tone Generator (utility instrument)

Sine or saw at a set frequency and level. It's a signal tester: patch it through an effect chain to hear exactly what the chain does.

### Digital Delay (effect)

**TIME** 20-1000 ms (interpolated - gliding the knob bends pitch tape-style rather than clicking), **FEEDB** up to 0.9, **WET** dry/wet.

### Reverb (effect)

Freeverb-topology stereo reverb: **SIZE** (room→hall), **DAMP** (high-frequency absorption), **WET**. For send-style use, keep WET moderate; for washes, crank it.

### 2-Band EQ (effect)

Two peaking bands, each under its own **A**/**B** label chip with a groove divider between them: **FREQ A/GAIN A**, **FREQ B/GAIN B** (40 Hz-16 kHz, ±15 dB, musical Q). Cut mud around 200-400 Hz, add presence at 2-5 kHz.

### Compressor (effect)

**THRESH** (-40-0 dB), **RATIO** (1-10), **ATTACK** (1-100 ms), **RELEASE** (20-1000 ms), **MAKEUP** (0-24 dB). Stereo-linked peak detection. Slow attack + fast release = punch; fast attack = control.

### Line Mixer 6:2 (utility)

Six stereo inputs → one stereo output, per channel LVL/PAN/MUTE + MASTER, a groove divider between each channel. MUTE lights up solid when engaged (not just a colour change) so it reads at a glance. Use it to submix several devices into one mixer channel (note: they'll share one export stem).

### Gain Tool (utility)

One gain knob (0-2×). Gain staging and quick level rides inside chains.

### Hardware Interface (fixed)

Top of the rack. Front: a label. Rear: the 8 stereo input pairs that feed the Main Mixer. This is where every chain must terminate to be heard.

---

## 6. The Sequencer

### Tracks

One per playable device, automatically. Click a track header to select that device for keyboard input (colour chip matches the device faceplate).

### Clips (the arrange area)

| Action | How |
|--------|-----|
| Create a clip | Double-click empty space on a track (one bar, opens the editor) |
| Open in editor | Double-click a clip |
| Select | Click (white outline) |
| Move | Drag (snaps to beats) |
| Resize (any length) | Drag the right edge (cursor becomes ↔) - or +BAR/−BAR in the editor |
| Copy / paste | Ctrl+C, then Ctrl+V - pastes at the playhead's bar **onto the selected track** (cross-instrument paste works) |
| Duplicate after itself | Ctrl+D (repeat to build a run) |
| Delete | Right-click, or select + Delete |
| Seek | Click/drag in the ruler |

Shrinking a clip hides (not destroys) notes past the new end - re-grow it and they return.

### The piano roll

- **Left edge: playable keyboard.** Click a key to hear it on this clip's device; drag for glissando. This is how you find what's mapped where
- **Draw**: click = one grid cell; click-drag = longer. **Erase**: right-click (or plain click on a note)
- **GRID**: 1/4 → 1/64, each with a triplet (T) variant. Strong lines always mark true beats/bars, even on triplet grids. Changing grid never moves existing notes. It's a per-track setting (saved with the project) and mirrors the transport's **SNAP** for the same track - change either, both update
- **Zoom**: Ctrl+scroll (horizontal), Ctrl+Shift+scroll (vertical), or the ZOOM H/V fields
- **Velocity lane** (bottom, scroll-synced): bars show each note's velocity; click/drag to shape. Notes brighten with velocity

### Selecting groups of notes

- **Shift+drag** a rubber band - notes it touches are selected (white outlines)
- **Shift+click** toggles individual notes
- **Ctrl+C / Ctrl+V** - copy the selection; paste into the open clip at the grid-snapped playhead (pitch preserved). Pasted notes arrive selected. This is how you build reusable chords and melodic fragments
- **Delete/Backspace** - remove the selection

### Recording a performance

1. Select the target instrument (click its device or track)
2. Arm **⏺**, press **Space** (turn CLICK on for timing)
3. Play the QWERTY keys; press **Stop** when done
4. The take lands as a clip on that track, snapped to bars - open it and tidy notes/velocities in the editor

---

## 7. The Main Mixer

Eight strips + Master (F5):

- Each strip: source device name, **PAN**, **fader** (unity at 0.8 - the marked line; double-click resets), **M**ute, **S**olo, LED meter (live peaks from the audio engine)
- Each strip's border colour matches its feeding device's faceplate in the Rack, and a groove divider runs between every strip - use it to find a channel by colour rather than reading the small text label. **M**/**S** fill solid when engaged so their state reads at a glance
- **Solo** is cumulative: soloing one silences the rest; solo several to audition a group
- **Master Section**: master fader + stereo L/R meters

Gain staging: aim for channel meters living in the green with amber peaks; if the master hits red, pull the master or the loudest channels down. The engine hard-clips at 0 dBFS.

---

## 8. Projects: saving and loading

- **Ctrl+S** save, **Ctrl+Shift+S** save-as, **Ctrl+O** open, **Ctrl+N** new - or the Rack's **FILE** menu, same actions. The window title shows the project name
- A `.orsn` project stores *everything*: devices + all knob values, cables, clips/notes/velocities, tempo, time signature, snap, loop, click, mixer state, plugin choices
- **Samples and plugins are stored as file paths**, not audio - keep your library folders in place. If a file is missing on load, that slot is silent; a failed *save* or *open* pops an error dialog
- Projects are forward-compatible: older files load into newer app versions (new device parameters get defaults)

There is **no undo** - save early, save often, and use save-as before big experiments.

---

## 9. Exporting your music

### The mix - Ctrl+E

One stereo 16-bit WAV at the engine's sample rate. Includes everything you hear: all devices, effects chains, drum patterns, mixer settings, master fader. Render length = your clips **or** the loop region, whichever ends later - so pattern-only songs export by setting the loop around them. A 2-second tail lets reverbs/delays ring out (patterns stop during the tail). A dialog confirms the file(s) written (or reports the failure).

### Individual stems - Ctrl+Shift+E

Same dialog, but alongside the mix you get **one WAV per connected mixer channel**, named `<yourfile> - CH1 Poly Synth 1.wav` etc. Rendered in a single pass, so it's fast.

Both are also on the Rack's **FILE** menu as Export Mix.../Export Stems....

Stem convention: **post-fader, post-pan, mute respected, pre-master**. Summing all stems at unity in another DAW reconstructs your mix exactly (the master fader is the only thing not baked in). Each stem includes its channel's full effect chain.

Want more separation? Give each instrument its own mixer channel (things submixed through a Line Mixer arrive as one stem).

---

## 10. Patches, drumsets and presets

| File | What it holds | How |
|------|--------------|-----|
| `.orpt` patch | One device's complete settings (knobs + sample slots/plugin choice) | Right-click faceplate → Save/Load Patch |
| `.orkit` drumset | Drum device's *sounds only* - samples + channel level/pitch/decay/choke. Pattern untouched | Right-click drum device → Save/Load Drumset |

- Patches are kind-locked: a Poly Synth patch loads only onto a Poly Synth
- The loaded patch/drumset name shows on a small **green LCD under the device's name plate** (metadata name if the patch has one, else the filename). Saving a patch names the display too, and the name persists in projects
- An **asterisk** appears after the name once you tweak any knob or sample slot - the sound has drifted from the saved patch. Re-saving or re-loading clears it. Works on every device
- Both are readable JSON with optional name/category/description metadata
- Suggested library layout: `presets/poly_synth/`, `presets/kits/`, `presets/pianos/`... name files `Category - Name.orpt`
- Ships with 8 Poly Synth presets in `presets/poly_synth/` (self-contained, no external file references)
- Patches for sample-based devices (Sampler/Multi Sampler/Drum Sampler) store *paths* to your own audio files, so they're only portable if you bring the same library - `presets/pianos/` is gitignored for exactly this reason (e.g. 3 Fender Rhodes Multi Sampler patches built from a local library live there but aren't shipped). Map your own samples the same way and populate your own `presets/<category>/` folders freely - they just won't travel with the repo

Workflow: build a kit in the Drum Sampler once → Save Drumset. Next song: program the beat first, then audition kits under it with Load Drumset.

---

## 11. Time signatures and odd meters

Set **SIG** in the transport. The metronome accents real downbeats, bars resize everywhere, clips snap to true bars, and the position display counts the signature's own beat unit.

Drum devices are step-based, so match the **STEPS** length to your bar:

| Signature | At RES 1/16 | At RES 1/32 |
|-----------|-------------|-------------|
| 4/4 | 16 (or 32 for 2 bars) | 32 |
| 3/4 | 12 (or 24) | 24 |
| 5/4 | 20 | - (exceeds 32) |
| 6/8 | 12 | 24 |
| 7/8 | 14 (or 28) | 28 |

---

## 12. Keyboard shortcut reference

### Global

| Shortcut | Action |
|----------|--------|
| F5 / F6 / F7 | Toggle Mixer / Rack / Sequencer |
| Tab | Flip rack front/rear |
| Space | Play / stop |
| L | Loop on/off |
| Ctrl+N / O / S | New / open / save project |
| Ctrl+Shift+S | Save as |
| Ctrl+E | Export mix WAV |
| Ctrl+Shift+E | Export mix + stems |

All of the above are also on the Rack's **FILE** menu.

### Editing

| Shortcut | Action |
|----------|--------|
| Ctrl+C / Ctrl+V | Copy/paste note selection, else selected clip |
| Ctrl+D | Duplicate selected clip after itself |
| Delete / Backspace | Delete note selection, else selected clip |
| Shift+drag | Rubber-band select notes |
| Shift+click | Toggle one note in/out of selection |
| Ctrl+scroll | Piano roll horizontal zoom |
| Ctrl+Shift+scroll | Piano roll vertical zoom |

### Playing (two octaves)

```
black:   S D   G H J     2 3   5 6 7
white:  Z X C V B N M   Q W E R T Y U I
        C3               C4             C5
```

Drum Sampler channels: **C2-G2** (Z-row an octave down isn't mapped - use the piano roll's clickable keyboard for those, or notes in clips).

Dr. Rex is the one instrument where these keys don't mean pitch: they select slices from ROOT upward, and ROOT-1 replays the whole loop.

---

## 13. Recipes and tips

- **Instant thicker synth**: osc2 MIX ~0.4, DET 5-12 cents, CHOR to taste
- **Moog bass**: LEGA mode, GLIDE ~0.05, both oscs OCT −1, low CUT, ENV ~0.7, filter DEC ~0.35, velocity→filter up
- **Kit auditioning**: program the beat → Load Drumset repeatedly until one fits
- **Layered piano**: Multi Sampler with your multisamples on CH-whatever + a Poly Synth pad on another channel; paste the same clip onto both tracks (Ctrl+C, select the other track, Ctrl+V)
- **Chord library**: keep a "chords" clip on a spare track; rubber-band a voicing, Ctrl+C, open your working clip, park the playhead, Ctrl+V
- **Humanise drums**: sequence drums as piano-roll notes (C2-G2) instead of the step grid, then nudge velocities in the lane
- **Check a chain**: Tone Generator → your effects → Hardware Interface; you'll hear exactly what the chain contributes
- **Print-ready levels**: keep the master meter out of the red before exporting; the export path clips exactly like playback

---

## 14. Troubleshooting

**No sound at all** - Is a device patched to the Hardware Interface (Tab to check)? Is its mixer channel unmuted/fader up? Does the transport badge say "NO AUDIO" (audio device failed - restart the app)? Check `pactl list sink-inputs` shows the app's stream, and the system volume for it.

**A sample slot is silent** - The file may have moved; the terminal prints `failed to load sample <path>`. Re-LOAD the slot.

**My VST3 isn't listed** - It must be in `~/.vst3` or `/usr/lib/vst3`. Restart the app after installing (scanning happens at startup).

**Notes hang** - Press Stop (sends all-notes-off). If it persists, report it - that's a bug.

**Audio errors spam the terminal after a restart** (`snd_pcm_avail_delay`) - a restart race; close the app fully, wait two seconds, relaunch.

**A feature I was told exists isn't visible** - you're likely running an old build. Close the app, `cargo build --release`, relaunch.

**Old project sounds slightly different on a new version** - device defaults occasionally improve; saved values always win, but *new* parameters get defaults. Check the device's newer knobs.

**Dr. Rex's SYNC'd loop sounds warbly or grainy** - WSOLA time-stretching works best on rhythmic/percussive material at moderate stretch ratios; very tonal or sustained loops, or extreme LEN settings far from the loop's natural length, can show audible artifacts. Try SYNC off (natural length) or a LEN closer to the loop's real duration.

**Dr. Rex found the wrong number of slices** - drag SENS; the waveform's orange markers update live so you can see the effect before committing.

### Current limitations (honest list)

No undo · no MIDI hardware input yet · no audio recording (instruments only) · VST3 GUIs not embedded (generic knobs) · no per-note audition of drum Z-row octave · stems are per mixer channel, not per track · plugin briefly reloads on cable edits · Dr. Rex has no manual slice editing (add/delete/move markers) yet, only sensitivity-driven auto-detection.

---

*Pengo is an original work inspired by the workflow of Reason Studios' Reason. Not affiliated. Bring your own samples; respect their licences.*
