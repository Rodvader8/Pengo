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
- Effects are inserted with the **FX** button on a mixer strip (see [Insert effects](#insert-effects)), or by re-patching on the rack's rear (Tab): instrument → effect → Hardware Interface.
- The **Hardware Interface** at the top of the rack is fixed; its 8 stereo input pairs *are* the mixer channels.

### Notes and who receives them

One device at a time holds **Master Keyboard Input** (orange outline). Click a device's faceplate or its track header to give it input. Your computer keyboard, a connected MIDI keyboard, and recording, all target that device. Song clips always play to their own track's device regardless.

### Hardware MIDI input

**MIDI channels.** Right-click a track header to give the track a channel (1-16). Notes, controllers and pitch bend on that channel then play and record that track whatever is selected, so two keyboards, or two zones of one, can play two instruments at once. A channel that no track claims still goes to the selected device.

On startup Pengo connects to a MIDI keyboard if it finds one, otherwise the first real MIDI input. Plug the keyboard in before opening Pengo, or pick it from the MIDI button. The rack toolbar's **MIDI** button shows the connected port ("MIDI: none" if nothing's connected) - click it to see every currently available port and pick a different one, or Disconnect. A MIDI keyboard sends real velocity (0-127, scaled to 0.0-1.0), unlike the computer keyboard which is always fixed at full velocity - useful for dynamics when recording. Notes work identically to the computer keyboard otherwise: they go to whichever device holds Master Keyboard Input, and are recorded into a take the same way if the transport is playing and armed.

Performance controls from the keyboard also work live:

- **Pitch bend** - ±2 semitones (the universal keyboard default). Poly Synth, Sampler and Multi Sampler retune smoothly; the Plugin Host forwards the bend to the plugin, which applies its own configured range
- **Mod wheel (CC1)** - adds vibrato on the Poly Synth (up to ±50 cents, at the LFO's RATE) on top of whatever the panel's LFO>PIT knob is doing; forwarded raw to VST3 plugins
- **Sustain pedal (CC64)** - held for every instrument uniformly: releases are deferred until the pedal lifts, and re-striking a held key restarts it, like a real piano. Recorded takes capture the pedal-extended note lengths (matching how MIDI *import* bakes CC64)

- **Any other CC** - forwarded to VST3 plugins as-is (so plugin-side MIDI-learn works); native devices ignore them

**Recording bend and wheel moves**: with record armed, pitch bend, the mod wheel and other controllers are saved in the clip alongside the notes, and play back (and export to WAV) with them. A clip returns the bend and controllers it moved to zero when it ends, and Stop does the same. MIDI export writes them too, and you can draw over them in the piano roll (the LANE menu).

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
- **LOOP** (L key) with L/R locator readouts - playback wraps seamlessly. The L/R boxes are read-only displays; set the actual points on the Sequencer's ruler (the orange band above the bars): **drag its left or right edge** to trim that end independently, or **drag its middle** to slide the whole region (length preserved). Snaps to the nearest beat; updates live even while playing
- **CLICK** - metronome; the downbeat is accented, and the click follows the signature's beat unit
- **SNAP** - grid/snap division for the currently selected instrument/track (click a faceplate to select it): 1/4 down to **1/64**, each with a triplet (T) variant, so **1/64T** is available. This is the same value as the piano roll's GRID for that track - change it here or there, they stay in sync. Grayed out when nothing is selected

---

## 4. Working in the Rack

### Creating and managing devices

- **FILE** menu (left of CREATE) - New, Open..., Save, Save As..., Export Mix..., Export Stems..., Export MIDI, Import MIDI; same actions as their keyboard shortcuts, listed in §12
- **CREATE** menu lists all devices - instruments first
- **Click a faceplate** → gives that device keyboard input (orange outline)
- **Right-click a faceplate** → context menu:
  - **Save Patch... / Load Patch...** - the device's complete settings (`.orpt`)
  - **Save Drumset... / Load Drumset...** (drum devices) - sounds only, pattern untouched (`.orkit`)
  - **Rename Device...** - give the device your own name ("Strings Pad", "Bass - verse"...). It shows on the faceplate, the sequencer track header, the mixer strip, stem/MIDI export names and plugin-editor window titles; saved in the project. Leave the field empty to go back to the stock name. Patches are unaffected (a patch is a sound, not a name)
  - **Delete Device**
- **▾/▸ fold arrow** (top-right of every faceplate) → collapses a large panel (Multi Sampler, Drum Sampler, Octo Slicer, Plugin Host, and any other multi-row device) down to a 1U strip with just the name and patch display; click again (▸) to unfold. Rear jacks and cables are unaffected either way - only the front control panel hides. The fold state saves with the project
- Knobs: **drag vertically** to turn, **double-click** to reset. Frequency and time knobs respond exponentially - fine control at the musical end of the range
- Any file failure (patch/drumset/project/export that can't be read or written, or a sample that fails to load) pops a native error dialog - it isn't just a console message you could miss

### The rear of the rack (Tab)

Press **Tab** to flip. Cables: **drag from a jack to a compatible jack** to connect (red = audio, yellow = CV). **Right-click a jack** to disconnect it. An input accepts one cable (a new one replaces it); outputs can fan out. Cycles are refused. Patching is glitch-free during playback.

To insert an effect, the quickest way is the **FX** button on its mixer strip (see [Insert effects](#insert-effects)). To patch one by hand: create it (it may grab a mixer channel - unplug that), then wire *instrument OUT → effect IN* and *effect OUT → Hardware Interface channel*.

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

**80s pop/R&B bank** (20 additional patches, same folder): Poly Synth is subtractive, so these are "inspired by" patches, not exact recreations of the DX7/Fairlight/Oberheim/Synclavier gear on the original records - but they get into the same territory:

| Category | Patches | Reference |
|---|---|---|
| Brass | Prince 1999 OB Brass, Absolute Pop Brass, LeMans Pop Brass, Higher Than High Stab | Oberheim-style stabs (Prince's *1999*) and glossier pop/funk brass (Scritti Politti's *Absolute*, David Gamson's *Tony LeMans* production) |
| Strings | 1999 Omni Layer | ARP Omni-style string layer to sit under the Prince brass |
| Keys | Wood Beez Gloss Keys, Tony Gloss Keys, Gamson Glass Comp | Glossy digital-pop keyboard comps (Scritti Politti's *Wood Beez*, Gamson's *Tony LeMans* keyboard work) |
| Pluck | Absolute Digital Pluck, Gamson Digital Pluck | Sharp, sequenced, hyper-clean 80s pop plucks |
| Lead | Minneapolis Saw Lead | Bright mono Prince/Oberheim-era lead - play legato with overlaps to hear the glide |
| Pad | Cupid Glass Pad, Gamson Silk Pad | Polished glossy 80s pads for layering under brass/keys |
| Bass | Absolute Rubber Bass, Absolute Pop Slap Bass, Absolute Sequencer Bass, Absolute Round Low Bass, Gamson R&B Pop Bass, Paisley Digital Funk Bass | Tight, percussive 80s synth-funk bass - see *Playing the 80s bass patches* below |
| FX | Machine Groove Sweep | Sequenced sweep texture for intros/transitions/fills |

**Playing the 80s bass patches**: these are built for MONO play mode with short, clipped notes - they're meant to behave almost like a drum part with pitch, not a sustained bassline. Quantise tightly, keep notes short (the silence between them is part of the sound), use velocity accents, and avoid long releases. A simple pattern to try: root - octave - rest - fifth - root - rest - octave - approach note. Start with **Absolute Rubber Bass** (more musical/usable), then compare against **Absolute Pop Slap Bass** (more obviously "80s pop-funk").

**Layering tip**: several of these are designed to stack. For a Prince-style chord sound: Prince 1999 OB Brass + 1999 Omni Layer (quieter) on a second track, optionally a short room reverb or stereo delay. For a Scritti/Gamson-style glossy stab: Absolute Pop Brass (or LeMans Pop Brass) + a Gloss Keys patch (quieter) + a Digital Pluck used only on accents. Keep the playing tight and syncopated - the rhythm and layering do as much work as the patch itself.

**Rear panel: SEQ CV + SEQ GATE** - a note input you cable, same idea as Reason's "Sequencer Control" jack. Every instrument in the rack has this pair now (Sampler, Multi Sampler, Drum Sampler, Loop Slicer, Octo Slicer, Plugin Host, Drum Machine included - not just Poly Synth). A rising edge on GATE triggers a note (pitch from CV, gate's own level as velocity); a falling edge releases it, where the instrument supports release at all (one-shot instruments like Drum Sampler/Drum Machine just retrigger, same as a keyboard hit). Cable Step Sequencer's CV OUT/GATE OUT in to drive any instrument from a step pattern instead of - or alongside - the keyboard/piano roll. The Arpeggiator (a Player) drives instruments through this same pair.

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
- The pattern runs whenever the transport plays. Channels also trigger from notes **C2-G2** - so you can sequence drums in the piano roll instead of (or on top of) the step grid, or finger-drum them from a MIDI keyboard

### Loop Slicer (instrument)

Loop slicer: load one loop and it's automatically chopped into slices by onset detection - no manual slicing needed to get started.

- **LOAD...** any WAV/AIFF/MP3/FLAC/OGG. The waveform display shows an orange marker at every detected slice boundary, with a running "N slices" count underneath
- **SENS** - onset-detection sensitivity. Higher finds more, smaller slices; the markers update live as you drag it. Changing SENS recomputes the slices (like loading a new sample, it triggers a graph recompile)
- **ROOT** - the key where slice 1 starts; slices map upward one per key from there (up to 32). **Key selects *which slice* plays, not its pitch** - unlike every other sampler in the rack, notes here are a slice picker, not a keyboard. Slices always play at their recorded pitch
- **PITCH** - transposes the whole loop (±24 semitones), applied to every slice and to the whole-loop trigger below
- **FILT**: **CUTOFF/RES** lowpass, shared by slices and the whole-loop trigger
- **LOOP**: **LEN (beats)** sets the target length for the whole-loop trigger; **SYNC** on time-stretches the loop to fit LEN beats at the song tempo with pitch preserved (a WSOLA time-stretcher, the same technique used in professional loop players - it changes duration without the pitch-shifting side effect a simple speed change would cause); off, the loop plays at its natural recorded length
- **LEVEL**
- **MANUAL** - switch from auto-detection to hand-editable slices. The first time you turn it on (or whenever you press **DETECT**), it seeds the slice list from a fresh auto-detect pass at the current SENS, so you're always editing from a sensible starting point. Once on: **click** empty waveform to add a marker, **drag** a marker to move it, **right-click** a marker to remove it. Turning MANUAL back off returns to live SENS-driven auto-detection without discarding your edits - they're still there next time you switch back on

**The key one semitone below ROOT** (ROOT-1) retriggers the *whole loop* from the start, instead of a single slice - this is the one fixed, always-available trigger regardless of how many slices were detected.

Best for: drum breaks, groove loops, vocal chops - anything you want to either play back intact in sync with the song, or shred into individual hits across the keyboard/piano roll.

### Octo Slicer (instrument)

8 independent Loop Slicer loops in one device. Everything from Loop Slicer above works exactly the same, per loop - onset detection, ROOT/PITCH, FILT, and the ROOT-1 whole-loop SYNC trigger - the only thing this device adds is choosing *which loop* new triggers go to.

- Eight numbered rows, one per loop: a **SEL** button (fills solid when that loop is active), **LOAD...**, its own **SENS** (recomputes that loop's slices, same recompile-on-drag behaviour as Loop Slicer), and a **LVL** trim
- The waveform display and slice markers at the top always show whichever loop is currently **ACTIVE** - click a different row's SEL to switch what you're looking at and playing
- **MANUAL** and **DETECT** under that waveform edit the active loop's slices by hand, exactly as in Loop Slicer (click to add, drag to move, right-click to remove). Each loop keeps its own
- **ROOT, PITCH, FILT, LOOP (LEN/SYNC), LEVEL** are global controls that apply to whichever loop is active, identical to Loop Slicer
- **Switching ACTIVE never cuts anything off.** A slice or a SYNC'd whole-loop that's already sounding keeps playing/stretching to completion on its own loop, even after you switch to a different loop and start triggering that one. This is what makes it practical to leave one loop ringing (e.g. a stretched ambient bed) while you finger-drum slices from another

Best for: song sections that each want their own loop (verse/chorus/breakdown) without swapping devices, or layering a sustained SYNC'd loop under slices played from a second loop.

### Plugin Host (VST3) (instrument)

Runs a third-party VST3 instrument as a rack device.

- The picker lists plugins found in `~/.vst3` (recommended - subfolders allowed), `/usr/lib/vst3` and `/usr/local/lib/vst3` (instruments first; **EJECT** unloads). Restart the app after installing new plugins - scanning happens at startup
- **SFZ instruments**: with the [sfizz](https://sfz.tools/sfizz/) VST3 installed, each `.sfz` file in `~/Music/SFZ-Instruments` (up to three folders deep) gets its own entry in the picker, loaded into sfizz for you. Files and folders starting with `_` are skipped
- **EDITOR** opens the plugin's own graphical interface in a floating window (the button only appears for plugins that have one; it lights while open). Each window is titled with the plugin plus the device's custom name (or its device number), so several instances of the same plugin stay tellable apart - **Rename Device...** is the way to label them properly. Close it with the window's close button or the same EDITOR button. Knob moves made in the plugin's GUI flow back into the device, so what you hear is what saves - but they don't create undo steps. The window sizes itself to the plugin and isn't user-resizable
- The faceplate also shows a **generic knob panel** of the plugin's first 64 parameters (scrollable) - handy for quick tweaks without the full GUI
- Notes, velocity, tempo and play-state are forwarded; plugin choice, knob values **and the plugin's full internal state** (its loaded preset, wavetables - everything, as the plugin's own opaque state blob) save in projects and `.orpt` patches. Loading a patch onto a running plugin switches it instantly - an open editor follows along
- Pengo implements the VST3 Linux `IRunLoop` host service, so both major plugin GUI toolkits work: JUCE-based editors (Surge XT) and VSTGUI-based ones (sfizz) both paint and respond. If a plugin's GUI ever misbehaves, the generic knob panel always works

### Drum Machine (instrument)

4 synthesized channels - kick (pitch-sweep sine), snare (tone+noise), hat (filtered noise), clap (multi-burst noise) - no samples needed. 16-step rows (light grey off, orange on), per-channel LVL. Notes C2/D2/D#2/F#2 trigger pads. Good for quick electronic sketches; the Drum Sampler is the flagship for real kits.

### Tone Generator (utility instrument)

Sine or saw at a set frequency and level. It's a signal tester: patch it through an effect chain to hear exactly what the chain does.

- Rear panel has a **PITCH CV** input: cable a CV source (e.g. the Dual LFO's output) into it to modulate frequency - the CV value shifts pitch by up to ±1 octave (2^cv, bipolar -1..1). Unpatched, it has no effect

### Digital Delay (effect)

**TIME** 20-1000 ms (interpolated - gliding the knob bends pitch tape-style rather than clicking), **FEEDB** up to 0.9, **WET** dry/wet.

- **SYNC** locks the delay time to the song tempo instead of the raw TIME knob (TIME just has no effect while SYNC is on, same as the Loop Slicer's LEN when its own SYNC is off - it doesn't grey out) - pick a note division (1/4 down to 1/64T, same list as the piano roll's GRID) from the selector beside it
- **PING-PONG** makes each repeat alternate left/right instead of each channel echoing independently - the first repeat sounds normal, the second bounces to the other side, and so on
- **TONE** is a lowpass in the feedback path (not the dry/wet blend) - repeats get progressively darker as they decay, the way tape and analog delays naturally do. Fully open (16 kHz) reproduces the old behaviour exactly

### Reverb (effect)

Freeverb-topology stereo reverb: **SIZE** (room→hall), **DAMP** (high-frequency absorption), **WET**. For send-style use, keep WET moderate; for washes, crank it.

- **PREDLY** (predelay, 0-100ms) gives the dry sound a moment of separation before the tail arrives - a small amount (10-30ms) often reads as "bigger room" more convincingly than just raising SIZE
- **WIDTH** controls the tail's stereo spread: 1.0 is the original fixed behaviour (full spread), turning it down towards 0 collapses the tail to mono - useful when the reverb is fighting for space in a busy stereo mix
- **HICUT** is a lowpass on the tail only (the dry signal is unaffected) - darkens a reverb that's reading too bright or sibilant, fully open (16 kHz) reproduces the old behaviour exactly

### 4-Band EQ (effect)

Four identical peaking bands, each under its own **A**/**B**/**C**/**D** label chip with a groove divider between them: **FREQ/GAIN/Q** per band (40 Hz-16 kHz, ±15 dB, Q 0.1-10). Cut mud around 200-400 Hz, add presence at 2-5 kHz; a narrower Q makes a band more surgical, a wider one more broad-brush tonal shaping.

### Compressor (effect)

**THRESH** (-40-0 dB), **RATIO** (1-10), **KNEE** (0-24 dB, soft-knee width around threshold), **ATTACK** (1-100 ms), **RELEASE** (20-1000 ms), **MAKEUP** (0-24 dB), **MIX** (dry/wet, for parallel/"New York" compression). Stereo-linked peak detection. Slow attack + fast release = punch; fast attack = control.

- **SC** toggle + rear **SC L/R** inputs: when on, gain reduction is triggered by whatever's cabled into SC instead of the compressor's own input signal - classic ducking (e.g. duck a bass under a kick drum's sidechain feed). Nothing patched into SC while SC is on means no compression happens at all, same as real outboard gear with an unpatched key input

### Line Mixer 6:2 (utility)

Six stereo inputs → one stereo output, per channel LVL/PAN/MUTE + MASTER, a groove divider between each channel. MUTE lights up solid when engaged (not just a colour change) so it reads at a glance. A stereo LED meter beside the name plate shows the device's own summed stereo output level, live. Use it to submix several devices into one mixer channel (note: they'll share one export stem).

### Line Mixer 12:2 (utility)

Same idea as Line Mixer 6:2, twice the channels - twelve stereo inputs → one stereo output. LEVEL is a sliding fader here instead of a knob (drag vertically, double-click resets to unity), matching Reason's own mixer devices; PAN and MUTE work the same as the 6:2. Also has a stereo LED meter beside the name plate. Reach for this one when six channels isn't enough submixing headroom.

### Gain Tool (utility)

One gain knob (0-2×). Gain staging and quick level rides inside chains.

### Dual LFO (utility)

Dual LFO - two independent modulation sources, no audio in or out at all. Each LFO has: a wave-shape combo (**SINE**/**TRI**/**SQUARE**/**S&H** - S&H is sample-and-hold, a new random value each cycle, good for stepped/random modulation), **RATE** (0.02-20 Hz) or **SYNC** to lock it to the song tempo at a note division, and **DEPTH** (0-1, scales the output to -depth..depth). Each LFO has its own CV output jack on the rear panel.

Cable an LFO output into any CV input elsewhere in the rack (currently: Tone Generator's PITCH CV) for tremolo-, vibrato- or filter-sweep-style modulation. CV outputs only connect to CV inputs - the rack won't let you drag one onto an audio jack.

### CV Merger & Splitter (utility)

Pure CV routing - no controls, no processing, just wiring, exactly like the real hardware module. Rear panel only:

- **MERGE A/B** - two independent sections, each summing 4 CV inputs into 1 output. Useful for combining several modulation sources onto one target.
- **SPLIT A/B** - two independent sections, each duplicating 1 CV input across 4 outputs. Useful for sending one LFO or sequencer to several targets at once.

### Step Sequencer (utility)

A 16-step sequencer that outputs a CV curve and a gate - not notes. Front panel is 16 vertical step bars in a row:

- **Click or drag** a step's bar to set its value (0 at the bottom to 1 at the top) - this also turns the step on
- **Right-click** a step to turn it off
- An off step outputs silence (CV 0, gate 0) on both ports; an on step holds its value for the whole step (mapped to a bipolar -1..1 CV) and pulses its gate high for the first **GATE LEN** fraction of the step's duration
- Fixed 1/16-note step rate, locked to the song tempo - it doesn't advance while the transport is stopped

Cable **CV OUT** into a modulation target (e.g. Tone Generator's PITCH CV, for a stepped bassline-style pitch pattern) and/or **GATE OUT** into something that reacts to a rhythmic on/off pulse.

### Arpeggiator (player)
Hold a chord and it plays the notes one at a time. It makes no sound itself: its CV OUT and GATE OUT drive an instrument's SEQ CV and SEQ GATE inputs.

To use it, click the instrument you want, then CREATE - Arpeggiator. It's cabled into that instrument for you (if those two inputs are free) and takes the keyboard. Press Tab to see or change the cables.

- **MODE** - Up, Down, Up/Down, Played (the order you pressed the keys), Random.
- **RATE** - 1/4, 1/8, 1/8 triplet, 1/16, 1/16 triplet, 1/32, at the song tempo. It follows the bar grid while the song plays and keeps its own time while stopped.
- **OCT** - repeats the chord over 1 to 4 octaves.
- **GATE** - how long each note lasts within its step.
- **HOLD** - keeps playing after you let go. The next chord you press replaces it.

It has its own sequencer track: put held chords in clips there and they're arpeggiated on playback. Output is one note at a time, like any CV/gate connection. Its third output, **NOTES OUT**, carries the same pattern for feeding another Player.

### Scales & Chords (player)
Every key you play is moved to the nearest note of a scale, and can be built into a chord from that scale. Set **KEY**, **SCALE**, **CHORD** (off, triad, 7th, sus2, sus4, power) and **INV** (inversion). The screen shows the notes sounding.

Click an instrument, then CREATE - Scales & Chords, and it's cabled in. Its one output, **NOTES OUT**, goes to the instrument's SEQ CV input and carries whole chords, which an ordinary CV cable can't.

### Note Echo (player)
Plays your note, then repeats it. **TIME** sets the gap at the song tempo, **REPEATS** how many, **LEVEL** how loud each one is compared with the last, **PITCH** how many semitones each one climbs or falls, and **GATE** how long each lasts.

It's cabled the same way as Scales & Chords: NOTES OUT to the instrument's SEQ CV input.

### Chaining Players
Players can feed one another: Scales & Chords into the Arpeggiator, say, so one key becomes a chord that's then played a note at a time. Click the Player that's already cabled to your instrument, then CREATE the one you want in front of it. The new one takes the keyboard and its NOTES OUT goes into the other's **NOTES IN**. You can cable it by hand on the back of the rack too; NOTES IN only accepts a NOTES OUT.

### Combinator (instrument)
Puts several devices together as one instrument or effect. Create it, press
**+ DEVICE** and pick what goes inside. Members get a coloured stripe down
their left edge. Play the Combinator and every instrument in it sounds, so two
synths make a layer. A member that another member's Player is cabled into is
played by that Player instead.

To set up a rotary, right-click a knob on a member and choose **Assign ... to
Rotary 1-4**. One rotary can drive as many knobs as you like. In the
Combinator, the two numbers beside each assignment are the values at the
rotary's left and right ends (swap them to turn the knob backwards), and **x**
removes it. The rotaries can be automated like any other knob.

**Save Patch** (right-click the Combinator) keeps the members, their sounds,
the cables between them and the rotaries. Loading it replaces whatever is in
that Combinator (and any clips on those devices' own tracks) and gives the sound
free mixer channels. Cables to devices
outside the Combinator aren't saved.

Deleting a Combinator leaves its members in the rack. A device can be in one
Combinator at a time, and Combinators don't go inside each other. Buttons and
menus can't be assigned to a rotary, only knobs you can automate.

### Audio Track (instrument)
Records your microphone, guitar or synth, and plays the takes back. Its output
goes to the mixer like any instrument's, so effects, sends and stems all work.

1. Create an **Audio Track** and click it (or its sequencer track).
2. Pick what it records with the orange button: **INPUT 1**, **INPUT 2** or
   **STEREO 1+2**. A single microphone on your interface's first socket is
   INPUT 1. Pengo records from the system's default input device, so choose that
   in your system's sound settings.
3. Turn on **⏺**, press Space, perform, press Space again. The take lands on the
   track as a clip with its waveform.

Clips move, copy, delete and shorten like other clips. Takes are saved as WAV
files in `Music/Pengo Recordings` in your home folder, and are never overwritten
or deleted by Pengo. Projects store their paths, so keep them where they are.

Good to know:
- **MONITOR** plays the live input through this track, with or without
  recording, so you hear it with the track's level and any effects. It's off
  until you switch it on, and off again when a project is opened. Wear
  headphones: a microphone next to speakers will feed back. Expect a small
  delay; your interface's direct monitoring is tighter.
- A take ends when the loop comes round. Switch **LOOP** off, or widen it, for
  a longer one.
- Recorded audio keeps its own speed if you change the tempo.
- Takes are moved earlier by the delay your sound card reports, going out and
  coming back, so what you played lines up with what you heard. Drivers don't
  always report all of it; if takes still sit late, drag the clip.
- Only the selected Audio Track records.

### Hardware Interface (fixed)

Top of the rack. Front: a label, a stereo LED meter showing the final post-master-fader output level (the same figure as the Main Mixer's own master meters, visible here without switching views), and the Pengo logo, which glows orange once the rack has at least one device (off on an empty rack). Rear: the 8 stereo input pairs that feed the Main Mixer, a stereo **RETURN** input and the stereo **SEND** output (see §7). This is where every chain must terminate to be heard.

---

## 6. The Sequencer

### Tracks

One per playable device, automatically. Click a track header to select that device for keyboard input (colour chip matches the device faceplate).

Each track header has a **CV** toggle:

- **Off** (default) - notes reach the instrument directly. Fully polyphonic, exactly how it's always worked.
- **On** - notes are delivered as a single CV (pitch) + Gate (on/off) signal into the instrument's rear SEQ CV/GATE input instead - velocity doubles as the gate's level. This is **monophonic**: a single CV/Gate pair can only hold one note at a time (last note wins if you overlap two), same as real analog CV/Gate hardware - that's why RPG-8 in real Reason is described as producing "CV/gate output," singular. The Arpeggiator doesn't need it: play or sequence on the Arpeggiator's own track, and cable its output to the instrument.
- If the target instrument's SEQ CV/GATE input already has something cabled into it (Step Sequencer, Dual LFO, Arpeggiator), that cable wins outright and this track's notes simply aren't delivered to it - matching real hardware, where patching something into an input jack stops whatever implicitly drove it before.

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
- **Draw**: click = one grid cell; click-drag = longer, on empty space. **Erase**: right-click a note, or select it and press Delete/Backspace
- **Move**: click-drag a note's body (cursor shows an open hand, a closed hand while dragging) to change its start time and/or pitch together. A plain click with no drag just selects the note - it's no longer deleted by clicking. Dragging a note that's part of a multi-note selection moves the whole group together
- **Resize**: hover a note's left or right edge - the cursor turns into a resize arrow - and drag. The **right edge** moves the note's end (start stays put); the **left edge** moves the note's start (end stays put). Dragging the edge of a note that's part of a multi-note selection resizes the whole group together by the same amount, so you can trim a chord's release or push a phrase's attack without redoing each note. Resizing snaps to GRID and can never shrink a note past one grid cell
- **GRID**: 1/4 → 1/64, each with a triplet (T) variant. Strong lines always mark true beats/bars, even on triplet grids. Changing grid never moves existing notes. It's a per-track setting (saved with the project) and mirrors the transport's **SNAP** for the same track - change either, both update
- **Zoom**: Ctrl+scroll (horizontal), Ctrl+Shift+scroll (vertical), or the ZOOM H/V fields
- **Velocity lane** (bottom, scroll-synced): bars show each note's velocity; click/drag to shape. Notes brighten with velocity
- **LANE menu** (toolbar): swaps the velocity lane for pitch bend, the mod wheel or any controller the clip has recorded. Drag to draw on a fine grid (a quarter of GRID), right-drag to erase. Each value holds until the next one, and the clip returns it to zero at its end; bend snaps to the middle when you're close

### Selecting groups of notes

- **Shift+drag** a rubber band - notes it touches are selected (white outlines)
- **Shift+click** toggles individual notes
- **Ctrl+C / Ctrl+V** - copy the selection; paste into the *currently open* clip at the grid-snapped playhead (pitch preserved). Pasted notes arrive selected. To paste into a different part of the song, open that part first (double-click its clip) - the clipboard survives switching which clip is open, so copy in one part and paste in another the same way Reason's piano roll works. If the playhead is past the open clip's current end, the clip grows to fit the pasted phrase instead of rejecting the paste. This is how you build reusable chords and melodic fragments
- **Delete/Backspace** - remove the selection

### Recording a performance

1. Select the target instrument (click its device or track)
2. Arm **⏺**, press **Space** (turn CLICK on for timing)
3. Play the QWERTY keys; press **Stop** when done
4. The take lands as a clip on that track, snapped to bars - open it and tidy notes/velocities in the editor

---

### Automation lanes

A lane moves one knob or fader for you while the song plays.

- **Make one:** right-click any knob or fader and pick **Automate**. The lane appears under the tracks, starting at the control's current value.
- **Record one:** arm Record, press Play and move the control. What you move is written into its lane (the lane is created if need be), replacing what was there for as long as you keep moving.
- **Edit:** click in a lane to add a point, drag a point to move it, right-click it to remove it. Points snap to quarter beats and the value ramps in a straight line between them.
- **Clear or delete:** right-click the lane's name. Removing a device removes its lanes.

Lanes are saved with the project, follow Undo, and are applied to WAV exports. The on-screen knob stays where you left it while a lane is driving it, and the sound returns to the knob's setting when you press Stop. Buttons and menus can't be automated, and a device with several controls of the same name (the two RATE knobs on the Dual LFO, say) shows the same name on each lane.

## 7. The Main Mixer

Eight strips + Master (F5):

- Each strip: source device name, **PAN**, **fader** (unity at 0.8 - the marked line; double-click resets), **M**ute, **S**olo, LED meter (live peaks from the audio engine)
- Each strip's border colour matches its feeding device's faceplate in the Rack, and a groove divider runs between every strip - use it to find a channel by colour rather than reading the small text label. **M**/**S** fill solid when engaged so their state reads at a glance
- **Solo** is cumulative: soloing one silences the rest; solo several to audition a group
- **Master Section**: master fader + stereo L/R meters

Gain staging: aim for channel meters living in the green with amber peaks; if the master hits red, pull the master or the loudest channels down. The engine hard-clips at 0 dBFS.

### Insert effects
Each strip with something plugged into it has an **FX** button. Pick **Add** and the effect (Compressor, 4-Band EQ, Digital Delay, Reverb or Gain Tool) is created and cabled between the source and that channel. Add more and they run in the order you added them; **Remove** takes the last one out and plugs things back as they were. The button shows how many are in.

An insert is a normal rack device, so you set it up on its faceplate, and you can see and change its cables on the back.

### Send and return

Share one effect between several channels, such as a single reverb for the whole mix:

1. Create the effect. If it grabbed a mixer channel, unplug that.
2. On the rear (Tab), drag **SEND L/R** on the Hardware Interface into the effect's inputs, and the effect's outputs into **RETURN L/R**.
3. In the Main Mixer, turn up **SEND** on each channel you want in the effect. **RETURN** in the Master Section sets how much comes back.

Set the effect fully wet, because the dry signal is already in the mix. Sends are post-fader, so a muted or un-soloed channel sends nothing. You can chain several effects between SEND and RETURN. A device fed by SEND can't be patched into a mixer channel, since it'd feed itself, and Pengo refuses the cable.

---

## 8. Projects: saving and loading

- **Ctrl+S** save, **Ctrl+Shift+S** save-as, **Ctrl+O** open, **Ctrl+N** new - or the Rack's **FILE** menu, same actions. The window title shows the project name
- A `.orsn` project stores *everything*: devices + all knob values, cables, clips/notes/velocities, tempo, time signature, snap, loop, click, mixer state, plugin choices
- **Recorded takes, samples and plugins are stored as file paths**, not audio - keep your library folders in place. If a file is missing on load, that slot is silent; a failed *save* or *open* pops an error dialog
- Projects are forward-compatible: older files load into newer app versions (new device parameters get defaults)

### Undo/redo

**Ctrl+Z** undoes the last edit; **Ctrl+Shift+Z** (or **Ctrl+Y**) redoes it. Covers the same scope as a saved project - rack devices/params/samples/cables, sequencer clips/notes, tempo/time signature/loop/click, and the Main Mixer strips. Also on the Rack's **EDIT** menu (greyed out when there's nothing to undo/redo). A drag (a knob turn, a fader move, a note drag) counts as one undo step regardless of how long you hold it, not one step per pixel. Undo/redo stops playback (like opening a project does) - the transport position itself isn't part of what's undone. Opening/creating a new project clears the history (there's nothing meaningful to undo back into a different project).

---

## 9. Exporting your music

### The mix - Ctrl+E

One stereo 16-bit WAV at the engine's sample rate. Includes everything you hear: all devices, effects chains, drum patterns, mixer settings, master fader. Render length = your clips **or** the loop region, whichever ends later - so pattern-only songs export by setting the loop around them. A 2-second tail lets reverbs/delays ring out (patterns stop during the tail). A dialog confirms the file(s) written (or reports the failure).

### Individual stems - Ctrl+Shift+E

Same dialog, but alongside the mix you get **one WAV per connected mixer channel**, named `<yourfile> - CH1 Poly Synth 1.wav` etc. Rendered in a single pass, so it's fast.

Both are also on the Rack's **FILE** menu as Export Mix.../Export Stems....

Stem convention: **post-fader, post-pan, mute respected, pre-master**. If anything is patched into RETURN, it gets its own `<yourfile> - Return.wav`. Summing all stems at unity in another DAW reconstructs your mix exactly (the master fader is the only thing not baked in). Each stem includes its channel's full effect chain.

Want more separation? Give each instrument its own mixer channel (things submixed through a Line Mixer arrive as one stem).

### MIDI - Ctrl+M (song) / Ctrl+Shift+M (selected track)

Exports the piano-roll *note data*, not audio - useful for reusing a part in another DAW or sampler, or archiving a MIDI reference of what you played.

- **Ctrl+M** writes every track that has at least one note as a multi-track Standard MIDI File (`.mid`), one MIDI track per Pengo track, each named after its device
- **Ctrl+Shift+M** exports just the track holding **Master Keyboard Input** (click a device's faceplate to select it) as a 2-track file (tempo + notes)
- Both are also on the Rack's **FILE** menu as Export MIDI - Song.../Export MIDI - Selected Track...
- Note keys export as plain MIDI note numbers exactly as the piano roll shows them - including for slice-selector devices (Loop Slicer, Octo Slicer, Drum Sampler, Drum Machine), where "key" means slice/channel rather than pitch. That's the most faithful translation available, but remember it won't sound like slices/drum hits if you play the file back on a different instrument elsewhere
- Tempo and time signature are written once at the start of the file (a snapshot at export time) - Pengo doesn't have tempo/time-signature automation, so this always matches what you heard

### Importing MIDI - Ctrl+I

Brings a `.mid` file's note data into the project - reuse a part you wrote elsewhere, or bring in a General MIDI file and re-voice it with Pengo's own instruments.

1. **Ctrl+I** (or FILE → Import MIDI...) and pick a `.mid`/`.midi` file
2. A dialog lists every track the file actually has notes in (name + note count). For each one:
   - **Skip** it if you don't want it imported
   - Pick a **device kind** from the dropdown (Poly Synth, Sampler, Multi Sampler, Drum Sampler, Loop Slicer/Octo Slicer, Plugin Host, Drum Machine - any instrument) - defaults to Poly Synth
   - Optionally **Load Patch...** an `.orpt` for that device (kind-locked, same rule as loading a patch anywhere else - it's rejected if it doesn't match the device kind you picked)
3. If the file has a tempo and/or time signature, checkboxes let you apply them to the project too (checked by default when present)
4. **Import** creates one new device + track per non-skipped row, each with a single clip (snapped to whole bars) holding that track's notes - nothing is created until you click this
5. Note keys import exactly as written in the file - for slice-selector devices (Loop Slicer/Octo Slicer, Drum Sampler, Drum Machine) that means "key" lands on whatever slice/channel that key number happens to trigger, same as manually drawing those notes in the piano roll yourself

**Sustain pedal (CC64) is baked into note lengths**: a note released while the pedal is down keeps its written velocity and rings until the pedal lifts - or until the same key is re-struck, exactly like a real piano - so an imported piano performance sounds held, not choppy. The result is plain notes, fully editable like everything else. Other controllers (mod wheel, pitch bend) and program changes are still ignored.

Files with SMPTE timecode instead of a musical tempo grid aren't supported (there's no beat grid to import against); a multi-tempo file imports at its first tempo only, matching Pengo's own lack of tempo automation.

---

## 10. Patches, drumsets and presets

| File | What it holds | How |
|------|--------------|-----|
| `.orpt` patch | One device's complete settings (knobs + sample slots/plugin choice) | Right-click faceplate → Save/Load Patch, or Browse Presets... |
| `.orkit` drumset | Drum device's *sounds only* - samples + channel level/pitch/decay/choke. Pattern untouched | Right-click drum device → Save/Load Drumset |

- Patches are kind-locked: a Poly Synth patch loads only onto a Poly Synth
- The loaded patch/drumset name shows on a small **green LCD under the device's name plate** (metadata name if the patch has one, else the filename). Saving a patch names the display too, and the name persists in projects
- An **asterisk** appears after the name once you tweak any knob or sample slot - the sound has drifted from the saved patch. Re-saving or re-loading clears it. Works on every device
- Both are readable JSON with optional name/category/description metadata

### Browsing presets

Every device kind has its own dedicated folder under `presets/` - right-click a faceplate → **Browse Presets...** opens a window listing every `.orpt` in that device's folder, grouped by category and sorted alphabetically, with a search box that matches name, category and description. Click a preset to load it immediately (no second confirmation step). An empty folder just shows "No presets yet" rather than an error - **the folder exists and is ready to browse from the moment the device exists, whether or not you've put anything in it yet.**

The list is re-read from disk every time you open the browser - nothing is cached, so a `.orpt` file you drop into the folder (by hand, or via Save Patch) shows up the next time you open the browser for that device, with no rebuild or relaunch needed.

The folder-per-device convention (see `devices::preset_slug` in the source if you're curious about the exact names): `presets/poly_synth/`, `presets/sampler/`, `presets/multi_sampler/`, `presets/drum_sampler/`, `presets/rex/`, `presets/octo_rex/`, `presets/plugin_host/`, `presets/drum_machine/`, `presets/tone_gen/`, `presets/delay/`, `presets/reverb/`, `presets/eq/`, `presets/compressor/`, `presets/line_mixer/`, `presets/line_mixer_12/`, `presets/gain_tool/`, `presets/pulsar/`, `presets/spider_cv/`, `presets/matrix/`, `presets/arpeggiator/`, `presets/scales_chords/`, `presets/note_echo/`, `presets/combinator/`, `presets/audio_track/`.

Delay, Reverb, EQ, Compressor, Arpeggiator, Scales & Chords, Note Echo, Drum Machine, Step Sequencer and Dual LFO each come with four starter patches, and the Tone Generator and Gain Tool with three. Both Line Mixers come with three starting balances (**Level Start**, **Headroom**, **Wide Spread**) and the Audio Track with three input setups. The Combinator's three patches bring their own devices, cabling and rotary assignments: **Echo Synth**, **Arp Synth** and **Drum Bus**. Loading one replaces whatever was inside that Combinator. CV Merger & Splitter has no settings, so it has no patches.

Ships with 38 Poly Synth presets in `presets/poly_synth/` (self-contained, no external file references) - the original 18-patch starter bank plus a 20-patch 80s pop/R&B bank (see the Poly Synth section above). The folders for sample- and plugin-based devices start empty.

Patches for sample- or plugin-based devices (Sampler, Multi Sampler, Drum Sampler, Loop Slicer, Octo Slicer, Plugin Host) store *paths* to your own audio files or VST3 installs, so they're only portable if you bring the same library/plugin - their six folders are gitignored for exactly this reason. Every other device's folder holds fully self-contained patches (params only) and is tracked normally.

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
| Ctrl+Z | Undo |
| Ctrl+Shift+Z / Ctrl+Y | Redo |
| Ctrl+E | Export mix WAV |
| Ctrl+Shift+E | Export mix + stems |
| Ctrl+M | Export MIDI - whole song |
| Ctrl+Shift+M | Export MIDI - selected track |
| Ctrl+I | Import MIDI... |

All of the above are also on the Rack's **FILE** menu, except Undo/Redo which are on the **EDIT** menu next to it (greyed out when there's nothing to undo/redo).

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

The computer keyboard starts at C3, so it doesn't reach the drum notes (Drum Sampler **C2-G2**, Drum Machine C2/D2/D#2/F#2). Use the piano roll's clickable keyboard, notes in clips or a MIDI keyboard.

Loop Slicer and Octo Slicer are the instruments where these keys don't mean pitch: they select slices from ROOT upward, and ROOT-1 replays the whole loop (Octo Slicer: of whichever loop is currently ACTIVE).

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

**My VST3 isn't listed** - It must be in `~/.vst3`, `/usr/lib/vst3` or `/usr/local/lib/vst3`. Restart the app after installing (scanning happens at startup).

**Notes hang** - Press Stop (sends all-notes-off). If it persists, report it - that's a bug.

**Audio errors spam the terminal after a restart** (`snd_pcm_avail_delay`) - a restart race; close the app fully, wait two seconds, relaunch.

**A feature I was told exists isn't visible** - you're likely running an old build. Close the app, `cargo build --release`, relaunch.

**Old project sounds slightly different on a new version** - device defaults occasionally improve; saved values always win, but *new* parameters get defaults. Check the device's newer knobs.

**the Loop Slicer's SYNC'd loop sounds warbly or grainy** - WSOLA time-stretching works best on rhythmic/percussive material at moderate stretch ratios; very tonal or sustained loops, or extreme LEN settings far from the loop's natural length, can show audible artifacts. Try SYNC off (natural length) or a LEN closer to the loop's real duration.

**Loop Slicer found the wrong number of slices** - drag SENS; the waveform's orange markers update live so you can see the effect before committing (or switch to MANUAL and place them yourself).

**MIDI keyboard doesn't play anything** - check the rack toolbar's **MIDI** button shows your keyboard's name, not "MIDI: none" (open the menu and pick it if it's listed but not connected - a keyboard plugged in after Pengo started won't auto-connect on its own). Then confirm a device holds Master Keyboard Input (click its faceplate) - a MIDI keyboard plays the same target as the computer keyboard, it needs a device selected the same way.

### Current limitations (honest list)

Audio recording has no punch-in or loop takes, and its latency compensation is only as good as what the sound driver reports, and audio clips can only be trimmed from the end · VST3 plugin GUIs open in floating windows (knob moves there bypass undo, and undo doesn't roll back plugin-internal state - only panel params) · the computer keyboard can't play the drum notes (C2-G2) · MIDI import ignores pitch bend, the mod wheel and other controllers apart from sustain · MIDI keyboard input has only been tested against a virtual port · stems are per mixer channel, not per track.

---

*Pengo is an original work inspired by the workflow of Reason Studios' Reason. Not affiliated. Bring your own samples; respect their licences.*
