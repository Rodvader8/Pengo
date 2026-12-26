//! Drives the whole app in memory - no window, no display. Set
//! `PENGO_SHOTS=<dir>` to also save what each step looks like as PNGs.

use egui_kittest::{Harness, kittest::Queryable};
use pengo::app::PengoApp;

fn app() -> Harness<'static, PengoApp> {
    app_stepping(0.25)
}

/// `step_dt` is the time each frame takes: a double-click needs it short.
fn app_stepping(step_dt: f32) -> Harness<'static, PengoApp> {
    Harness::builder()
        .with_step_dt(step_dt)
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_max_steps(8)
        .wgpu()
        .build_eframe(|cc| {
            pengo::theme::apply(&cc.egui_ctx);
            pengo::theme::install_fonts(&cc.egui_ctx);
            PengoApp::new()
        })
}

fn shot(harness: &mut Harness<'static, PengoApp>, name: &str) {
    let Ok(dir) = std::env::var("PENGO_SHOTS") else { return };
    harness.run_steps(3);
    let image = harness.render().expect("headless render");
    image.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
}

/// Adds a device through the CREATE menu, the way a user does.
fn create(harness: &mut Harness<'static, PengoApp>, name: &str) {
    harness.get_by_label("CREATE").click();
    harness.run_steps(3);
    harness.get_by_label(name).click();
    harness.run_steps(3);
}

#[test]
fn the_app_draws_without_a_window() {
    let mut harness = app();
    harness.run_steps(3);
    shot(&mut harness, "start");
    create(&mut harness, "Poly Synth");
    create(&mut harness, "Arpeggiator");
    shot(&mut harness, "synth_and_arp");
}

#[test]
fn scales_and_chords_panel_fits() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Scales & Chords");
    shot(&mut harness, "scales_chords");
}

#[test]
fn note_echo_panel_fits() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Note Echo");
    shot(&mut harness, "note_echo");
}

/// A track set to a MIDI channel is played and recorded by that channel
/// while another device is selected. Real notes through ALSA's Midi Through
/// port, into samplers with nothing loaded so nothing is heard.
#[test]
fn a_midi_channel_plays_its_own_track() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Multi Sampler");
    create(&mut harness, "Drum Sampler");
    // The first track takes channel 3; the second stays selected.
    // Track headers are painted, not widgets, so right-click the first by position.
    let header = egui::pos2(60.0, 350.0);
    harness.hover_at(header);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        });
    }
    harness.run_steps(3);
    harness.get_by_label("Channel 3").click();
    harness.run_steps(3);
    shot(&mut harness, "midi_channel");
    assert_eq!(harness.state().song().tracks[0].midi_channel, Some(2));

    let output = midir::MidiOutput::new("pengo-ui-test").unwrap();
    let port = output
        .ports()
        .into_iter()
        .find(|p| output.port_name(p).is_ok_and(|n| n.contains("Midi Through")))
        .expect("ALSA Midi Through port");
    let mut out = output.connect(&port, "pengo-ui-test").unwrap();

    harness.get_by_label("\u{23fa}").click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    for message in [[0x92, 60, 64], [0x90, 67, 64], [0xE2, 0, 127], [0xB0, 1, 127], [0x82, 60, 0], [0x80, 67, 0]] {
        out.send(&message).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(60));
        harness.run_steps(2);
    }
    harness.key_press(egui::Key::Space);
    harness.run_steps(3);

    let recorded: Vec<Vec<u8>> = harness
        .state()
        .song()
        .tracks
        .iter()
        .map(|t| t.clips.iter().flat_map(|c| c.notes.iter().map(|n| n.key)).collect())
        .collect();
    assert_eq!(recorded, [vec![60], vec![67]]);
    let velocity = harness.state().song().tracks[0].clips[0].notes[0].velocity;
    assert!((velocity - 64.0 / 127.0).abs() < 1e-6, "recorded velocity {velocity}");
    let moved: Vec<Vec<u8>> = harness
        .state()
        .song()
        .tracks
        .iter()
        .map(|t| t.clips.iter().flat_map(|c| c.controls.iter().map(|p| p.cc)).collect())
        .collect();
    // Channel 3's bend and channel 1's mod wheel, each on its own track.
    assert_eq!(moved, [vec![pengo::song::BEND_CC], vec![1]]);
}

#[test]
fn mixer_has_a_send_per_channel_and_a_return() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Poly Synth");
    create(&mut harness, "Digital Delay");
    harness.key_press(egui::Key::Tab);
    harness.run_steps(3);
    shot(&mut harness, "rear_send_return");
    harness.key_press(egui::Key::Tab);
    harness.run_steps(3);
    harness.key_press(egui::Key::F5);
    harness.run_steps(3);
    shot(&mut harness, "mixer_send_return");
    // Flipping the rack with Tab mustn't stop the other shortcuts working.
    assert!(harness.query_by_label("MASTER").is_some(), "F5 did not open the mixer");
}

fn click_at(harness: &mut Harness<'static, PengoApp>, pos: egui::Pos2, button: egui::PointerButton) {
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        });
    }
    harness.run_steps(3);
}

#[test]
fn a_knob_can_be_automated() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Digital Delay");
    let wet = egui::pos2(327.0, 169.0);
    click_at(&mut harness, wet, egui::PointerButton::Secondary);
    harness.get_by_label("Automate WET").click();
    harness.run_steps(3);
    let lane = |h: &Harness<'static, PengoApp>| h.state().song().lanes[0].clone();
    assert_eq!((lane(&harness).label.as_str(), lane(&harness).param), ("WET", 2));
    assert_eq!(lane(&harness).points.len(), 1);

    // Click in the lane to add a point at bar 3, near the top.
    click_at(&mut harness, egui::pos2(167.0 + 8.0 * 28.0, 338.0), egui::PointerButton::Primary);
    let points = lane(&harness).points;
    assert_eq!(points.len(), 2, "{points:?}");
    assert!(points[1].0 == 8.0 && points[1].1 > 0.8, "{points:?}");

    // Record a knob move over it.
    harness.get_by_label("\u{23fa}").click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    harness.drag_at(wet);
    for step in 1..=4 {
        std::thread::sleep(std::time::Duration::from_millis(80));
        harness.hover_at(wet - egui::vec2(0.0, 12.0 * step as f32));
        harness.run_steps(2);
    }
    harness.drop_at(wet - egui::vec2(0.0, 48.0));
    harness.run_steps(2);
    harness.key_press(egui::Key::Space);
    harness.run_steps(3);
    let points = lane(&harness).points;
    assert!(points.len() > 3, "nothing recorded: {points:?}");
    assert!(points.windows(2).all(|p| p[0].0 < p[1].0), "out of order: {points:?}");
    shot(&mut harness, "automation_lane");
}

#[test]
fn a_combinator_takes_devices_and_their_knobs() {
    let mut harness = app();
    harness.set_size(egui::vec2(1600.0, 1400.0));
    harness.run_steps(3);
    create(&mut harness, "Digital Delay");
    create(&mut harness, "Combinator");
    harness.get_by_label("+ DEVICE").click();
    harness.run_steps(3);
    harness.get_all_by_label("Digital Delay").last().unwrap().click();
    harness.run_steps(3);
    shot(&mut harness, "combinator_member");

    let wet = egui::pos2(327.0, 169.0);
    click_at(&mut harness, wet, egui::PointerButton::Secondary);
    harness.get_by_label("Assign WET to Rotary 1").click();
    harness.run_steps(3);
    shot(&mut harness, "combinator_assigned");

    let combi = |h: &Harness<'static, PengoApp>| {
        let rack = h.state().rack();
        rack.devices.iter().find_map(|d| d.combi.clone()).unwrap()
    };
    let routes = combi(&harness).routes;
    assert_eq!((routes.len(), routes[0].param, routes[0].rotary), (1, 2, 0));

    // Turning the rotary turns the Delay's WET with it.
    let wet_of = |h: &Harness<'static, PengoApp>| h.state().rack().devices[0].params[2];
    let rotary = egui::pos2(218.0, 281.0);
    harness.drag_at(rotary);
    harness.run_steps(2);
    harness.hover_at(rotary - egui::vec2(0.0, 400.0));
    harness.run_steps(2);
    harness.drop_at(rotary - egui::vec2(0.0, 400.0));
    harness.run_steps(3);
    shot(&mut harness, "combinator_turned");
    assert_eq!(wet_of(&harness), 1.0);

    harness.hover_at(egui::pos2(900.0, 180.0));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        modifiers: Default::default(),
    });
    harness.run_steps(12);
    shot(&mut harness, "combinator_panel");
}

#[test]
fn audio_is_recorded_onto_an_audio_track() {
    let mut harness = app();
    harness.run_steps(3);
    create(&mut harness, "Audio Track");
    shot(&mut harness, "audio_track");
    // Fed by hand: no microphone is opened.
    let (capture, mut input) = pengo::record::Capture::manual(8000, 2);
    let dir = std::env::temp_dir().join(format!("pengo_ui_take_{}", std::process::id()));
    harness.state_mut().set_record_source(capture, dir.clone());
    harness.get_by_label("⏺").click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Space);
    harness.run_steps(3);
    // Let the transport get past what is about to arrive.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for i in 0..8000 {
        let v = (i as f32 * 0.02).sin() * (i as f32 / 8000.0);
        input.push(v).unwrap();
        input.push(0.0).unwrap();
    }
    harness.run_steps(3);
    shot(&mut harness, "audio_recording");
    harness.key_press(egui::Key::Space);
    harness.run_steps(3);
    shot(&mut harness, "audio_recorded");

    let track = &harness.state().song().tracks[0];
    assert_eq!(track.clips.len(), 1);
    let clip = &track.clips[0];
    let file = clip.audio.clone().expect("an audio clip");
    // One second at the default 120 BPM.
    assert!((clip.length - 2.0).abs() < 0.01, "{}", clip.length);
    assert!(clip.start >= 0.0 && clip.notes.is_empty());
    assert_eq!(hound::WavReader::open(&file).unwrap().duration(), 8000);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn monitor_opens_the_input_and_closes_it_again() {
    let mut harness = app_stepping(0.02);
    create(&mut harness, "Audio Track");
    // Fed by hand and silent: no microphone is opened.
    let (capture, _input) = pengo::record::Capture::manual(8000, 2);
    harness.state_mut().set_monitor_source(capture);
    harness.run_steps(30);
    assert!(!harness.state().is_monitoring(), "off until asked for");
    harness.get_by_label("MONITOR").click();
    harness.run_steps(30);
    assert!(harness.state().is_monitoring());
    shot(&mut harness, "audio_monitoring");
    harness.get_by_label("MONITOR").click();
    harness.run_steps(30);
    assert!(!harness.state().is_monitoring());
}

#[test]
fn a_mixer_channel_takes_and_loses_an_insert() {
    let mut harness = app_stepping(0.02);
    create(&mut harness, "Poly Synth");
    harness.key_press(egui::Key::F5);
    harness.run_steps(30);
    for (strip, item) in [("FX 1", "Add Reverb"), ("FX 1 (1)", "Add Digital Delay")] {
        harness.get_by_label(strip).click();
        harness.run_steps(30);
        harness.get_by_label(item).click();
        harness.run_steps(30);
    }
    shot(&mut harness, "mixer_inserts");
    harness.get_by_label("FX 1 (2)").click();
    harness.run_steps(30);
    harness.get_by_label("Remove Digital Delay").click();
    harness.run_steps(30);
    harness.get_by_label("FX 1 (1)");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run_steps(30);
    harness.get_by_label("FX 1 (2)");
}

#[test]
fn controller_moves_can_be_drawn_and_erased() {
    let mut harness = app_stepping(0.02);
    harness.run_steps(3);
    create(&mut harness, "Poly Synth");
    // Double-click bar 1 of the track: a new clip, opened.
    let bar = egui::pos2(180.0, 350.0);
    harness.hover_at(bar);
    // Long enough that the menu clicks don't count towards this one.
    for _ in 0..30 {
        harness.step();
    }
    for pressed in [true, false, true, false] {
        harness.event(egui::Event::PointerButton {
            pos: bar,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        harness.step();
    }
    harness.run_steps(3);
    assert_eq!(harness.state().song().tracks[0].clips.len(), 1);
    shot(&mut harness, "lane_velocity");

    harness.get_by_value("Velocity").click();
    harness.run_steps(3);
    harness.get_by_label("Pitch bend").click();
    harness.run_steps(3);

    let drag = |h: &mut Harness<'static, PengoApp>, button, from: egui::Pos2, to: egui::Pos2| {
        let press = |h: &mut Harness<'static, PengoApp>, pos, pressed| {
            h.event(egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() });
            h.step();
        };
        h.hover_at(from);
        h.step();
        press(h, from, true);
        for i in 1..=8 {
            h.hover_at(from.lerp(to, i as f32 / 8.0));
            h.step();
        }
        press(h, to, false);
        h.run_steps(3);
    };
    let moves = |h: &Harness<'static, PengoApp>| h.state().song().tracks[0].clips[0].controls.clone();

    // A downward sweep across the first two beats.
    let (from, to) = (egui::pos2(53.0, 890.0), egui::pos2(211.0, 929.0));
    drag(&mut harness, egui::PointerButton::Primary, from, to);
    shot(&mut harness, "lane_bend");
    let drawn = moves(&harness);
    assert_eq!(drawn.len(), 8, "{drawn:?}");
    assert!(drawn.iter().all(|p| p.cc == pengo::song::BEND_CC), "{drawn:?}");
    assert!(drawn[0].value > 0.5 && drawn[7].value < -0.5, "{drawn:?}");

    // Right-drag over the first beat takes those away.
    let (from, to) = (egui::pos2(53.0, 910.0), egui::pos2(130.0, 910.0));
    drag(&mut harness, egui::PointerButton::Secondary, from, to);
    let left = moves(&harness);
    assert_eq!(left.len(), 4, "{left:?}");
}

/// Each recorded take is its own undo step.
#[test]
fn undo_takes_back_one_recorded_take_at_a_time() {
    let mut harness = app_stepping(0.02);
    harness.run_steps(3);
    create(&mut harness, "Poly Synth");
    let clips = |h: &Harness<'static, PengoApp>| h.state().song().tracks[0].clips.len();
    harness.get_by_label("\u{23fa}").click();
    harness.run_steps(3);
    for _ in 0..2 {
        harness.key_press(egui::Key::Space);
        harness.run_steps(3);
        harness.key_down(egui::Key::Z);
        std::thread::sleep(std::time::Duration::from_millis(200));
        harness.run_steps(3);
        harness.key_up(egui::Key::Z);
        harness.run_steps(3);
        harness.key_press(egui::Key::Space);
        harness.run_steps(3);
    }
    assert_eq!(clips(&harness), 2);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run_steps(5);
    assert_eq!(clips(&harness), 1, "one undo, one take");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run_steps(5);
    assert_eq!(clips(&harness), 0);
}
