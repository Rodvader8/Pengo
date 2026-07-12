use crate::devices::{self, PortKind};
use crate::graph::{DeviceId, HARDWARE_ID, InPort, OutPort, Rack};
use crate::sample::SampleCache;
use crate::theme;
use crate::widgets;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, vec2};

pub const RACK_UNIT: f32 = 70.0;
const RAIL_WIDTH: f32 = 28.0;
const JACK_HIT_RADIUS: f32 = 17.0;

#[derive(Clone, Copy)]
enum DragSource {
    Out(OutPort, PortKind),
    In(InPort, PortKind),
}

#[derive(Clone, Copy)]
struct JackInfo {
    device: DeviceId,
    is_input: bool,
    port: usize,
    kind: PortKind,
    center: Pos2,
}

#[derive(Default)]
pub struct RackUi {
    pub rear: bool,
    /// Device holding Master Keyboard Input (click a faceplate to select).
    pub selected: Option<DeviceId>,
    drag_from: Option<DragSource>,
    jacks: Vec<JackInfo>,
    /// Pengo logo texture, lazily uploaded once on the first frame.
    logo: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub struct RackOutput {
    pub topology_changed: bool,
    pub param_changes: Vec<(DeviceId, usize, f32)>,
    /// Set by the FILE toolbar menu; the app runs it after the frame's
    /// rack pass (the dialogs block).
    pub file_action: Option<crate::app::FileAction>,
}

impl RackUi {
    pub fn ui(&mut self, rack: &mut Rack, cache: &mut SampleCache, ui: &mut Ui) -> RackOutput {
        let mut out = RackOutput::default();

        // -- Toolbar --
        // The logo itself now lives on the Hardware Interface panel below
        // (bigger, with an orange glow once the rack isn't empty) rather
        // than here - lazy-load it here regardless, since this runs before
        // that panel every frame and the texture only needs uploading once.
        self.logo.get_or_insert_with(|| {
            let img = crate::load_logo();
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                img.as_raw(),
            );
            ui.ctx()
                .load_texture("pengo-logo", color_image, egui::TextureOptions::LINEAR)
        });
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("PENGO").size(13.0).strong().color(theme::TEXT));
            ui.add_space(10.0);
            ui.menu_button(RichText::new("FILE").color(theme::ACCENT), |ui| {
                use crate::app::FileAction;
                for (label, action) in [
                    ("New (Ctrl+N)", FileAction::New),
                    ("Open... (Ctrl+O)", FileAction::Open),
                    ("Save (Ctrl+S)", FileAction::Save),
                    ("Save As... (Ctrl+Shift+S)", FileAction::SaveAs),
                    ("Export Mix... (Ctrl+E)", FileAction::Export),
                    ("Export Stems... (Ctrl+Shift+E)", FileAction::ExportStems),
                    ("Export MIDI - Song... (Ctrl+M)", FileAction::ExportMidiSong),
                    ("Export MIDI - Selected Track... (Ctrl+Shift+M)", FileAction::ExportMidiTrack),
                    ("Import MIDI... (Ctrl+I)", FileAction::ImportMidi),
                ] {
                    if ui.button(label).clicked() {
                        out.file_action = Some(action);
                        ui.close();
                    }
                }
            });
            ui.menu_button(RichText::new("CREATE").color(theme::ACCENT), |ui| {
                for &kind in devices::ALL_KINDS {
                    if ui.button(devices::name(kind)).clicked() {
                        let id = rack.add_device(kind);
                        if devices::playable(kind) {
                            self.selected = Some(id);
                        }
                        out.topology_changed = true;
                        ui.close();
                    }
                }
            });
            ui.label(
                RichText::new("click a device to give it keyboard input")
                    .size(9.0)
                    .color(theme::TEXT_DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                let side = if self.rear { "REAR" } else { "FRONT" };
                if ui
                    .button(RichText::new(side).color(theme::ACCENT))
                    .on_hover_text("Flip the rack (Tab)")
                    .clicked()
                {
                    self.rear = !self.rear;
                }
            });
        });
        ui.separator();

        self.jacks.clear();
        let mut deferred_delete: Option<DeviceId> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_width = ui.available_width();
                let left = ui.min_rect().left();

                // Hardware Interface (always first, not deletable).
                self.device_panel(ui, rack, None, cache, left, full_width, &mut out);

                let ids: Vec<DeviceId> = rack.devices.iter().map(|d| d.id).collect();
                for id in ids {
                    if let Some(delete) =
                        self.device_panel(ui, rack, Some(id), cache, left, full_width, &mut out)
                    {
                        deferred_delete = Some(delete);
                    }
                }

                if rack.devices.is_empty() {
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Rack is empty - use CREATE above to add a device")
                                .color(theme::TEXT_DIM),
                        );
                    });
                }

                if self.rear {
                    self.draw_cables(ui, rack);
                    self.handle_cable_drop(ui, rack, &mut out);
                }
            });

        if let Some(id) = deferred_delete {
            rack.remove_device(id);
            out.topology_changed = true;
        }
        if let Some(selected) = self.selected
            && rack.device(selected).is_none()
        {
            self.selected = None;
        }
        out
    }

    /// Paints one device (or the Hardware Interface when `id` is None).
    /// Returns Some(id) if the user asked to delete it.
    #[allow(clippy::too_many_arguments)]
    fn device_panel(
        &mut self,
        ui: &mut Ui,
        rack: &mut Rack,
        id: Option<DeviceId>,
        cache: &mut SampleCache,
        left: f32,
        full_width: f32,
        out: &mut RackOutput,
    ) -> Option<DeviceId> {
        let (kind, name, collapsed, units) = match id {
            None => (None, "HARDWARE INTERFACE", false, 1),
            Some(id) => {
                let device = rack.device(id).expect("device exists");
                let units = if device.collapsed { 1 } else { devices::height_units(device.kind) };
                (Some(device.kind), devices::name(device.kind), device.collapsed, units)
            }
        };
        let height = units as f32 * RACK_UNIT;
        let (_, space) = ui.allocate_space(vec2(full_width, height + 3.0));
        let device_rect = Rect::from_min_size(
            Pos2::new(left + RAIL_WIDTH, space.min.y),
            vec2(full_width - 2.0 * RAIL_WIDTH, height),
        );

        self.paint_rails(ui, space.min.y, height + 3.0, left, full_width);

        // Background interaction (selection + context menu) before content.
        let mut deleted = None;
        if let Some(id) = id {
            let response = ui.interact(
                device_rect,
                egui::Id::new(("device_bg", id)),
                Sense::click(),
            );
            // Exclude the fold arrow's rect: it registers its own
            // Sense::click() inside faceplate() below, and two overlapping
            // raw interacts can both report clicked() for the same press -
            // without this, folding a device would also grab Master
            // Keyboard Input as a side effect.
            let click_pos = ui.input(|i| i.pointer.interact_pos());
            if response.clicked() && !click_pos.is_some_and(|p| widgets::fold_rect(device_rect).contains(p)) {
                self.selected = Some(id);
            }
            response.context_menu(|ui| {
                let device_kind = rack.device(id).map(|d| d.kind);
                if device_kind.is_some_and(|k| devices::kit_params(k).is_some()) {
                    if ui.button("Save Drumset...").clicked() {
                        if let Some(device) = rack.device(id)
                            && let Some(mut path) = rfd::FileDialog::new()
                                .add_filter("Pengo drumset", &[crate::project::KIT_EXTENSION])
                                .set_file_name(format!("kit.{}", crate::project::KIT_EXTENSION))
                                .save_file()
                        {
                            if path.extension().is_none() {
                                path.set_extension(crate::project::KIT_EXTENSION);
                            }
                            match crate::project::save_kit(device, &path) {
                                Ok(()) => set_patch_name(rack, id, stem_of(&path)),
                                Err(err) => widgets::error_box("Drumset save failed", &err),
                            }
                        }
                        ui.close();
                    }
                    if ui.button("Load Drumset...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Pengo drumset", &[crate::project::KIT_EXTENSION])
                            .pick_file()
                        {
                            match crate::project::load_kit(&path) {
                                Ok(kit) => {
                                    if let Some(device) =
                                        rack.devices.iter_mut().find(|d| d.id == id)
                                    {
                                        match crate::project::apply_kit(device, kit) {
                                            Ok(()) => {
                                                device.patch_name = Some(stem_of(&path));
                                                out.topology_changed = true;
                                            }
                                            Err(err) => {
                                                widgets::error_box("Drumset not applied", &err)
                                            }
                                        }
                                    }
                                }
                                Err(err) => widgets::error_box("Drumset load failed", &err),
                            }
                        }
                        ui.close();
                    }
                    ui.separator();
                }
                if ui.button("Save Patch...").clicked() {
                    if let Some(device) = rack.device(id) {
                        let default_name = format!(
                            "{}.{}",
                            devices::name(device.kind).to_lowercase().replace(' ', "-"),
                            crate::project::PATCH_EXTENSION
                        );
                        if let Some(mut path) = rfd::FileDialog::new()
                            .add_filter("Pengo patch", &[crate::project::PATCH_EXTENSION])
                            .set_file_name(default_name)
                            .save_file()
                        {
                            if path.extension().is_none() {
                                path.set_extension(crate::project::PATCH_EXTENSION);
                            }
                            match crate::project::save_patch(device, &path) {
                                Ok(()) => set_patch_name(rack, id, stem_of(&path)),
                                Err(err) => widgets::error_box("Patch save failed", &err),
                            }
                        }
                    }
                    ui.close();
                }
                if ui.button("Load Patch...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Pengo patch", &[crate::project::PATCH_EXTENSION])
                        .pick_file()
                    {
                        match crate::project::load_patch(&path) {
                            Ok(patch) => {
                                // Prefer the patch's metadata name (preset
                                // banks fill it); fall back to the filename.
                                let display = if patch.name.is_empty() {
                                    stem_of(&path)
                                } else {
                                    patch.name.clone()
                                };
                                if let Some(device) =
                                    rack.devices.iter_mut().find(|d| d.id == id)
                                {
                                    match crate::project::apply_patch(device, patch) {
                                        Ok(()) => {
                                            device.patch_name = Some(display);
                                            out.topology_changed = true;
                                        }
                                        Err(err) => widgets::error_box("Patch not applied", &err),
                                    }
                                }
                            }
                            Err(err) => widgets::error_box("Patch load failed", &err),
                        }
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Delete Device").clicked() {
                    deleted = Some(id);
                    ui.close();
                }
            });
        }

        let base = kind.map(devices::panel_color).unwrap_or(Color32::from_rgb(40, 44, 52));
        let base = if self.rear {
            base.linear_multiply(0.55)
        } else {
            base
        };
        let (patch_name, patch_dirty) = id
            .and_then(|id| rack.device(id))
            .map(|d| (d.patch_name.clone(), d.patch_dirty))
            .unwrap_or((None, false));
        let (content, fold_clicked) = widgets::faceplate(
            ui,
            device_rect,
            base,
            name,
            patch_name.as_deref(),
            patch_dirty,
            id.map(|_| collapsed),
        );
        if fold_clicked
            && let Some(id) = id
            && let Some(device) = rack.devices.iter_mut().find(|d| d.id == id)
        {
            device.collapsed = !device.collapsed;
        }

        // Master Keyboard Input indicator.
        if id.is_some() && id == self.selected {
            ui.painter().rect_stroke(
                device_rect.shrink(1.0),
                2.0,
                egui::Stroke::new(1.5, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
        }

        let mut child = ui.new_child(UiBuilder::new().max_rect(content));
        // Hard guarantee against a device's content spilling past its own
        // faceplate into whatever's below it (happened with Dr. Octo Rex:
        // `height_units` under-estimated the 8-row list's real height, and
        // plain (non-scrolling) egui layout doesn't clip - it just keeps
        // painting past `max_rect`). This clips painting to the exact
        // content rect regardless of how a device's `front_ui`/`rear`
        // content is laid out, current or future.
        child.shrink_clip_rect(content);
        // Folding hides the front control panel only, not the rear jacks -
        // `draw_cables` positions cables from jacks painted THIS frame
        // (`self.jacks`, rebuilt in `rear_content`), so skipping rear
        // content for a folded device would make any cable to/from it
        // vanish from the rear view even though the connection (and audio)
        // is untouched. Every device's rear panel is a handful of jacks in
        // one row anyway, so it fits a folded 1U strip fine.
        if self.rear {
            self.rear_content(&mut child, rack, id, out);
        } else if !collapsed {
            let logo = self.logo.as_ref().map(|t| t.id());
            front_content(&mut child, rack, id, cache, logo, out);
        }
        deleted
    }

    fn rear_content(
        &mut self,
        ui: &mut Ui,
        rack: &mut Rack,
        id: Option<DeviceId>,
        out: &mut RackOutput,
    ) {
        let (device_id, in_specs, out_specs): (
            DeviceId,
            &[devices::PortSpec],
            &[devices::PortSpec],
        ) = match id {
            None => (HARDWARE_ID, &crate::graph::HW_INPUT_SPECS[..], &[][..]),
            Some(id) => {
                let kind = rack.device(id).expect("device exists").kind;
                (id, devices::inputs(kind), devices::outputs(kind))
            }
        };

        ui.horizontal_centered(|ui| {
            for (group, specs, is_input) in
                [("IN", in_specs, true), ("OUT", out_specs, false)]
            {
                if specs.is_empty() {
                    continue;
                }
                ui.label(RichText::new(group).size(9.0).color(theme::TEXT_DIM));
                for (port, spec) in specs.iter().enumerate() {
                    let response = widgets::jack(ui, spec.name, spec.kind == PortKind::Cv);
                    let center = widgets::jack_center(response.rect);
                    self.jacks.push(JackInfo {
                        device: device_id,
                        is_input,
                        port,
                        kind: spec.kind,
                        center,
                    });
                    if response.drag_started() {
                        self.drag_from = Some(if is_input {
                            DragSource::In(
                                InPort {
                                    device: device_id,
                                    port,
                                },
                                spec.kind,
                            )
                        } else {
                            DragSource::Out(
                                OutPort {
                                    device: device_id,
                                    port,
                                },
                                spec.kind,
                            )
                        });
                    }
                    if response.secondary_clicked() {
                        rack.disconnect_jack(device_id, is_input, port);
                        out.topology_changed = true;
                    }
                }
                ui.add_space(24.0);
            }
        });
    }

    fn draw_cables(&self, ui: &Ui, rack: &Rack) {
        let painter = ui.painter();
        let find = |device: DeviceId, is_input: bool, port: usize| -> Option<&JackInfo> {
            self.jacks
                .iter()
                .find(|j| j.device == device && j.is_input == is_input && j.port == port)
        };
        for c in &rack.connections {
            let (Some(a), Some(b)) = (
                find(c.from.device, false, c.from.port),
                find(c.to.device, true, c.to.port),
            ) else {
                continue;
            };
            draw_cable(painter, a.center, b.center, cable_color(a.kind), 1.0);
        }
        if let Some(source) = self.drag_from
            && let Some(pointer) = ui.ctx().input(|i| i.pointer.interact_pos())
        {
            let (from, kind) = match source {
                DragSource::Out(p, k) => (find(p.device, false, p.port).map(|j| j.center), k),
                DragSource::In(p, k) => (find(p.device, true, p.port).map(|j| j.center), k),
            };
            if let Some(from) = from {
                draw_cable(painter, from, pointer, cable_color(kind), 0.7);
            }
        }
    }

    fn handle_cable_drop(&mut self, ui: &Ui, rack: &mut Rack, out: &mut RackOutput) {
        let Some(source) = self.drag_from else {
            return;
        };
        let released = ui.ctx().input(|i| i.pointer.any_released());
        if !released {
            return;
        }
        if let Some(pointer) = ui.ctx().input(|i| i.pointer.interact_pos()) {
            let target = self
                .jacks
                .iter()
                .find(|j| (j.center - pointer).length() <= JACK_HIT_RADIUS);
            if let Some(target) = target {
                let connected = match source {
                    DragSource::Out(from, _) if target.is_input => rack.connect(
                        from,
                        InPort {
                            device: target.device,
                            port: target.port,
                        },
                    ),
                    DragSource::In(to, _) if !target.is_input => rack.connect(
                        OutPort {
                            device: target.device,
                            port: target.port,
                        },
                        to,
                    ),
                    _ => false,
                };
                out.topology_changed |= connected;
            }
        }
        self.drag_from = None;
    }

    fn paint_rails(&self, ui: &Ui, top: f32, height: f32, left: f32, full_width: f32) {
        let painter = ui.painter();
        for side in [left + RAIL_WIDTH / 2.0, left + full_width - RAIL_WIDTH / 2.0] {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(side - 9.0, top), vec2(18.0, height)),
                0.0,
                theme::PANEL_EDGE,
            );
            let mut y = top + 10.0;
            while y < top + height {
                painter.circle_filled(Pos2::new(side, y), 3.0, theme::PANEL_BG);
                y += 24.0;
            }
        }
    }
}

fn stem_of(path: &std::path::Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn set_patch_name(rack: &mut Rack, id: DeviceId, name: String) {
    if let Some(device) = rack.devices.iter_mut().find(|d| d.id == id) {
        device.patch_name = Some(name);
        device.patch_dirty = false;
    }
}

fn front_content(
    ui: &mut Ui,
    rack: &mut Rack,
    id: Option<DeviceId>,
    cache: &mut SampleCache,
    logo: Option<egui::TextureId>,
    out: &mut RackOutput,
) {
    match id {
        None => {
            ui.horizontal_centered(|ui| {
                ui.label(
                    RichText::new("8 STEREO INPUTS -> MAIN MIXER (F5) -> SPEAKERS")
                        .size(10.0)
                        .color(theme::TEXT_DIM),
                );
                // Logo lives here rather than the toolbar (moved 2026-07-12) -
                // bigger, and it glows orange once the rack isn't empty, a
                // literal "the interface is powered up" cue.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    if let Some(logo) = logo {
                        let size = 36.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
                        if !rack.devices.is_empty() {
                            // Smaller base radius than the image itself -
                            // glow()'s outer ring is 2.2x this, and the 1U
                            // Hardware Interface row only has ~58px of
                            // content height to fit it in without the
                            // faceplate's clip-rect guard (see item 36)
                            // cropping it.
                            widgets::glow(ui.painter(), rect.center(), size * 0.3, theme::ACCENT);
                        }
                        ui.painter().image(
                            logo,
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                });
            });
        }
        Some(id) => {
            let device = rack
                .devices
                .iter_mut()
                .find(|d| d.id == id)
                .expect("device exists");
            devices::sync_dynamic_params(device);
            let kind = device.kind;
            let (changes, samples_changed) =
                devices::front_ui(kind, &mut device.params, &mut device.samples, cache, ui);
            for (param, value) in changes {
                out.param_changes.push((id, param, value));
            }
            if samples_changed {
                // Fresh content: bump revision so the recompiled DSP (with
                // the new sample/plugin) replaces the old state instead of
                // being discarded by adopt_state.
                device.revision += 1;
                out.topology_changed = true;
            }
            // Any edit means the settings have drifted from the patch.
            if samples_changed
                || out
                    .param_changes
                    .iter()
                    .any(|(dev, _, _)| *dev == id)
            {
                device.patch_dirty = true;
            }
        }
    }
}

fn cable_color(kind: PortKind) -> Color32 {
    match kind {
        PortKind::Audio => Color32::from_rgb(196, 64, 60),
        PortKind::Cv => Color32::from_rgb(214, 190, 70),
    }
}

fn draw_cable(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32, alpha: f32) {
    let sag = 24.0 + (a - b).length() * 0.15;
    let c1 = a + vec2(0.0, sag);
    let c2 = b + vec2(0.0, sag);
    let color = color.linear_multiply(alpha);
    // Shadow, then cable, then plug rings.
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [a + vec2(0.0, 2.0), c1 + vec2(0.0, 2.0), c2 + vec2(0.0, 2.0), b + vec2(0.0, 2.0)],
        false,
        Color32::TRANSPARENT,
        Stroke::new(4.0, Color32::from_black_alpha(90)),
    ));
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [a, c1, c2, b],
        false,
        Color32::TRANSPARENT,
        Stroke::new(3.0, color),
    ));
    for p in [a, b] {
        painter.circle_filled(p, 5.0, color.linear_multiply(1.2));
    }
}
