//! Combinator: groups other rack devices into one instrument or effect. It
//! makes no sound and has no jacks. Notes played into it are handed to every
//! member instrument, and its four rotaries each drive any number of member
//! controls.
//!
//! Params: 0..4 = rotary positions (0..1). Membership and rotary routing live
//! in `RackDevice::combi`.

use crate::graph::{DeviceDsp, DeviceId, NoteEvent, ProcessCtx};
use crate::theme;
use crate::widgets;
use egui::{RichText, Ui};

pub const ROTARIES: usize = 4;
const QUEUE: usize = 128;

#[derive(Clone, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Combi {
    pub members: Vec<DeviceId>,
    pub routes: Vec<Route>,
}

/// One member control driven by a rotary.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Route {
    pub rotary: usize,
    pub device: DeviceId,
    pub param: usize,
    pub label: String,
    /// Value at the rotary's left and right ends; swap them to invert.
    pub min: f32,
    pub max: f32,
    pub log: bool,
}

impl Route {
    pub fn value(&self, position: f32) -> f32 {
        let position = position.clamp(0.0, 1.0);
        if self.log && self.min > 0.0 && self.max > 0.0 {
            self.min * (self.max / self.min).powf(position)
        } else {
            self.min + (self.max - self.min) * position
        }
    }
}

pub fn default_params() -> Vec<f32> {
    vec![0.0; ROTARIES]
}

pub struct Dsp {
    queue: Vec<NoteEvent>,
}

impl Dsp {
    pub fn new() -> Self {
        Self { queue: Vec::with_capacity(QUEUE) }
    }

    fn push(&mut self, note: u8, velocity: f32, on: bool) {
        if self.queue.len() < QUEUE {
            self.queue.push(NoteEvent { note, velocity, on });
        }
    }
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceDsp for Dsp {
    fn process(&mut self, _: &[Vec<f32>], _: &mut [Vec<f32>], _: usize, _: &ProcessCtx) {}
    fn set_param(&mut self, _: usize, _: f32) {}
    fn note_on(&mut self, note: u8, velocity: f32) {
        self.push(note, velocity, true);
    }
    fn note_off(&mut self, note: u8) {
        self.push(note, 0.0, false);
    }
    fn all_notes_off(&mut self) {
        self.queue.clear();
    }
    fn take_notes(&mut self, out: &mut Vec<NoteEvent>) {
        out.append(&mut self.queue);
    }
}

/// What the panel asked for; the rack applies it.
#[derive(Default)]
pub struct Panel {
    /// Rotaries turned: (index, position).
    pub turned: Vec<(usize, f32)>,
    pub add: Option<DeviceId>,
    pub remove: Option<DeviceId>,
    pub fold: Option<bool>,
    /// The member list or routing changed.
    pub edited: bool,
}

pub fn front_ui(
    params: &mut [f32],
    combi: &mut Combi,
    members: &[(DeviceId, String)],
    candidates: &[(DeviceId, String)],
    ui: &mut Ui,
) -> Panel {
    let mut panel = Panel::default();
    ui.horizontal(|ui| {
        for (i, value) in params.iter_mut().take(ROTARIES).enumerate() {
            if widgets::knob(ui, value, 0.0..=1.0, 0.0, false, &format!("ROTARY {}", i + 1)).changed() {
                panel.turned.push((i, *value));
            }
        }
        ui.add_space(12.0);
        ui.menu_button("+ DEVICE", |ui| {
            if candidates.is_empty() {
                ui.label(RichText::new("Nothing left to add - CREATE a device first").color(theme::TEXT_DIM));
            }
            for (id, name) in candidates {
                if ui.button(name).clicked() {
                    panel.add = Some(*id);
                    ui.close();
                }
            }
        });
        if !members.is_empty() {
            if ui.button("FOLD ALL").clicked() {
                panel.fold = Some(true);
            }
            if ui.button("OPEN ALL").clicked() {
                panel.fold = Some(false);
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if members.is_empty() {
            ui.label(RichText::new("Empty - add devices, then right-click their knobs to assign a rotary").size(10.0).color(theme::TEXT_DIM));
        }
        for (id, name) in members {
            if ui.button(format!("{name}  x")).on_hover_text("Take out of the Combinator").clicked() {
                panel.remove = Some(*id);
            }
        }
    });
    let mut unassign = None;
    egui::ScrollArea::vertical().id_salt("combi_routes").auto_shrink([false, false]).show(ui, |ui| {
        for (i, route) in combi.routes.iter_mut().enumerate() {
            let device = members.iter().find(|(id, _)| *id == route.device).map_or("?", |(_, n)| n);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("ROTARY {}  >  {device} {}", route.rotary + 1, route.label)).size(10.0));
                let speed = ((route.max - route.min).abs() / 200.0).max(0.001);
                for value in [&mut route.min, &mut route.max] {
                    let r = ui.add(egui::DragValue::new(value).speed(speed).max_decimals(2));
                    // Not every frame of a drag: each edit rebuilds the graph.
                    panel.edited |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
                if ui.small_button("x").on_hover_text("Unassign").clicked() {
                    unassign = Some(i);
                }
            });
        }
    });
    if let Some(i) = unassign {
        combi.routes.remove(i);
        panel.edited = true;
    }
    panel
}
