use std::sync::mpsc;

// Hardware MIDI input (a physical keyboard, not the QWERTY passthrough).
// `midir`'s connection runs its own OS-level callback thread; we only ever
// forward parsed note events across an `mpsc` channel into the UI thread's
// per-frame poll (`PengoApp::drain_midi_input`) - no engine/audio-thread
// plumbing needed, notes go through the exact same `Command::NoteOn/NoteOff`
// path QWERTY already uses.

/// A parsed Note On/Off from a hardware input. Anything else (CC, pitch
/// bend, sysex, clock, ...) is dropped at parse time - nothing in Pengo
/// consumes those yet.
#[derive(Clone, Copy, Debug)]
pub enum MidiEvent {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
}

/// Parses one raw MIDI message. MIDI channel (the status byte's low
/// nibble) is ignored - Pengo has a single "Master Keyboard Input" target,
/// not a per-channel routing model, so which channel a note arrived on
/// doesn't matter. A Note On with velocity 0 is a Note Off, the same
/// convention `midi_import.rs` already uses for Standard MIDI Files.
pub fn parse_note(bytes: &[u8]) -> Option<MidiEvent> {
    let &[status, note, velocity] = bytes else {
        return None;
    };
    match status & 0xF0 {
        0x90 if velocity > 0 => {
            Some(MidiEvent::NoteOn { note, velocity: velocity as f32 / 127.0 })
        }
        0x90 | 0x80 => Some(MidiEvent::NoteOff { note }),
        _ => None,
    }
}

/// One available hardware MIDI input port, for a picker UI.
pub struct PortInfo {
    pub id: String,
    pub name: String,
}

/// Chosen from the rack toolbar's MIDI menu; `PengoApp` owns the actual
/// `midir` connection and applies this (see `PengoApp::run_midi_action`).
pub enum MidiAction {
    Connect(String),
    Disconnect,
}

/// Lists currently available hardware MIDI input ports. Cheap enough to
/// call every time the picker menu opens (matches Pengo's own device/patch
/// picker menus, which likewise re-list on every open rather than caching).
pub fn list_ports() -> Vec<PortInfo> {
    let Ok(input) = midir::MidiInput::new("Pengo") else {
        return Vec::new();
    };
    input
        .ports()
        .iter()
        .filter_map(|p| Some(PortInfo { id: p.id(), name: input.port_name(p).ok()? }))
        .collect()
}

/// Connects to the input port with the given id, forwarding every parsed
/// note event through the returned channel. The connection stays open only
/// as long as the returned `MidiInputConnection` is kept alive (see
/// `midir`'s own docs) - the caller must hold onto it for the app's
/// lifetime (`PengoApp::midi_conn`), the same way `_engine` keeps the cpal
/// stream alive.
pub fn connect(
    port_id: &str,
) -> Result<(midir::MidiInputConnection<()>, mpsc::Receiver<MidiEvent>, String), String> {
    let input = midir::MidiInput::new("Pengo").map_err(|e| e.to_string())?;
    let port = input
        .find_port_by_id(port_id)
        .ok_or_else(|| "MIDI port is no longer available".to_string())?;
    let name = input.port_name(&port).unwrap_or_else(|_| "MIDI input".to_string());
    let (tx, rx) = mpsc::channel();
    let conn = input
        .connect(
            &port,
            "pengo-input",
            move |_timestamp_us, message, _| {
                if let Some(event) = parse_note(message) {
                    let _ = tx.send(event);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())?;
    Ok((conn, rx, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_on_with_positive_velocity_scales_to_0_1() {
        match parse_note(&[0x90, 60, 127]) {
            Some(MidiEvent::NoteOn { note: 60, velocity }) => assert!((velocity - 1.0).abs() < 1e-6),
            other => panic!("expected NoteOn, got {other:?}"),
        }
        match parse_note(&[0x93, 40, 64]) {
            // Channel 4 - ignored, still a note.
            Some(MidiEvent::NoteOn { note: 40, velocity }) => {
                assert!((velocity - 64.0 / 127.0).abs() < 1e-6)
            }
            other => panic!("expected NoteOn, got {other:?}"),
        }
    }

    #[test]
    fn note_on_with_zero_velocity_is_a_note_off() {
        match parse_note(&[0x90, 60, 0]) {
            Some(MidiEvent::NoteOff { note: 60 }) => {}
            other => panic!("expected NoteOff, got {other:?}"),
        }
    }

    #[test]
    fn explicit_note_off_status_is_a_note_off() {
        match parse_note(&[0x80, 60, 64]) {
            Some(MidiEvent::NoteOff { note: 60 }) => {}
            other => panic!("expected NoteOff, got {other:?}"),
        }
    }

    #[test]
    fn non_note_messages_are_ignored() {
        assert!(parse_note(&[0xB0, 7, 100]).is_none()); // CC
        assert!(parse_note(&[0xE0, 0, 64]).is_none()); // pitch bend
        assert!(parse_note(&[0xF8]).is_none()); // clock, wrong length
    }

    /// End-to-end against the real ALSA sequencer, not just `parse_note`:
    /// opens a virtual MIDI output port (`midir::os::unix::VirtualOutput`,
    /// available on this dev machine without any physical hardware),
    /// connects `connect()` to it exactly as the rack toolbar's MIDI menu
    /// would, sends a real NoteOn then NoteOff, and confirms both arrive
    /// through the `mpsc` channel. This is the part unit-testing
    /// `parse_note` alone can't cover: that `list_ports`/`connect` and the
    /// `midir` backend actually work in this environment.
    #[test]
    fn connects_to_a_real_virtual_port_and_receives_note_events() {
        use midir::MidiOutput;
        use midir::os::unix::VirtualOutput;

        let output = MidiOutput::new("pengo-test-src").expect("midi output init");
        let mut out_conn = output
            .create_virtual("pengo-test-virtual-port")
            .expect("create virtual ALSA port - requires a working ALSA sequencer");

        // The virtual port only shows up in `list_ports` once ALSA has
        // registered it - poll briefly rather than assuming it's instant.
        let port_id = (0..50)
            .find_map(|_| {
                let found = list_ports().into_iter().find(|p| p.name.contains("pengo-test-virtual-port"));
                if found.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                found
            })
            .map(|p| p.id)
            .expect("virtual port never appeared in list_ports");

        let (_conn, rx, name) = connect(&port_id).expect("connect to virtual port");
        assert!(name.contains("pengo-test-virtual-port"));

        out_conn.send(&[0x90, 60, 100]).unwrap();
        out_conn.send(&[0x80, 60, 0]).unwrap();

        let mut events = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while events.len() < 2 && std::time::Instant::now() < deadline {
            if let Ok(event) = rx.recv_timeout(std::time::Duration::from_millis(50)) {
                events.push(event);
            }
        }
        assert_eq!(events.len(), 2, "expected NoteOn+NoteOff, got {events:?}");
        assert!(matches!(events[0], MidiEvent::NoteOn { note: 60, velocity } if (velocity - 100.0/127.0).abs() < 1e-6));
        assert!(matches!(events[1], MidiEvent::NoteOff { note: 60 }));
    }
}
