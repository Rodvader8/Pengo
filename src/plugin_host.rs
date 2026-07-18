use crate::graph::DeviceId;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use vst3_host::{Plugin, Vst3Host};

// VST3 hosting (UI-side globals). One Vst3Host per app scans the standard
// locations (~/.vst3, /usr/lib/vst3, ...); plugin instances are created here
// on the UI thread and shared with the audio graph: the device's DSP holds an
// `Arc<Mutex<Plugin>>` clone (vst3-host's Plugin is Send; the crate's own
// window/embed API expects exactly this shape).
//
// The per-device instance registry serves two purposes:
// - a graph recompile for an unchanged device returns the SAME instance, so
//   cable edits no longer pay the plugin's load time (the old "fresh
//   instance discarded by adopt_state" cost), and
// - the UI can reach the live instance to open its editor (see editor.rs).
//
// `prune` must be called after any change that can remove or swap plugin
// devices, or dead instances linger. app.rs owns that call.

pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub default: f32,
}

#[derive(Clone)]
pub struct PluginChoice {
    pub name: String,
    pub vendor: String,
    pub path: PathBuf,
    pub is_instrument: bool,
}

struct HostState {
    host: Vst3Host,
    discovered: Vec<PluginChoice>,
    /// Parameter metadata per plugin path, filled on first load.
    params: HashMap<PathBuf, Arc<Vec<ParamInfo>>>,
    /// Whether the plugin at a path has its own GUI, cached at load so the
    /// faceplate can ask every frame without locking the live instance.
    has_editor: HashMap<PathBuf, bool>,
    /// Live instance per Plugin Host device, reused across recompiles.
    instances: HashMap<DeviceId, (PathBuf, Arc<Mutex<Plugin>>)>,
}

static STATE: OnceLock<Mutex<HostState>> = OnceLock::new();

fn state() -> &'static Mutex<HostState> {
    STATE.get_or_init(|| {
        let mut host = Vst3Host::builder()
            .scan_default_paths()
            .build()
            .expect("create VST3 host");
        let discovered = match host.discover_plugins() {
            Ok(infos) => infos
                .into_iter()
                .map(|info| PluginChoice {
                    name: info.name,
                    vendor: info.vendor,
                    path: info.path,
                    is_instrument: info.category.contains("Instrument"),
                })
                .collect(),
            Err(err) => {
                eprintln!("VST3 scan failed: {err}");
                Vec::new()
            }
        };
        Mutex::new(HostState {
            host,
            discovered,
            params: HashMap::new(),
            has_editor: HashMap::new(),
            instances: HashMap::new(),
        })
    })
}

/// Discovered plugins for the device's picker (instruments first).
pub fn discovered() -> Vec<PluginChoice> {
    let state = state().lock().unwrap();
    let mut list = state.discovered.clone();
    list.sort_by_key(|p| (!p.is_instrument, p.name.to_lowercase()));
    list
}

/// Parameter metadata for a plugin, if it has been loaded at least once.
pub fn param_info(path: &Path) -> Option<Arc<Vec<ParamInfo>>> {
    state().lock().unwrap().params.get(path).cloned()
}

/// Whether the plugin at this path has its own GUI (false until first load).
pub fn has_editor(path: &Path) -> bool {
    state()
        .lock()
        .unwrap()
        .has_editor
        .get(path)
        .copied()
        .unwrap_or(false)
}

/// The live instance behind a Plugin Host device, for the editor UI.
pub fn instance(device: DeviceId) -> Option<Arc<Mutex<Plugin>>> {
    state()
        .lock()
        .unwrap()
        .instances
        .get(&device)
        .map(|(_, plugin)| plugin.clone())
}

/// Drop registry entries for devices that no longer exist or whose plugin
/// slot changed. Call `editor::close_stale` first so open editors detach
/// before their instance is released.
pub fn prune(alive: &[(DeviceId, Option<PathBuf>)]) {
    state().lock().unwrap().instances.retain(|device, (path, _)| {
        alive
            .iter()
            .any(|(id, p)| id == device && p.as_ref() == Some(path))
    });
}

/// The instance for a device: reused if the device already runs this plugin,
/// otherwise loaded and fully prepared (reconfigured to our sample rate,
/// saved normalized params applied by panel order, processing started).
/// Caches parameter metadata for the generic panel as a side effect.
pub fn load(
    device: DeviceId,
    path: &Path,
    sample_rate: f64,
    saved_params: &[f32],
) -> Option<Arc<Mutex<Plugin>>> {
    let mut state = state().lock().unwrap();
    if let Some((existing, plugin)) = state.instances.get(&device)
        && existing == path
    {
        // Same device, same plugin: the live instance IS the current state
        // (saved params may even be staler than what its editor did).
        return Some(plugin.clone());
    }
    let mut plugin = match state.host.load_plugin(path) {
        Ok(plugin) => plugin,
        Err(err) => {
            eprintln!("failed to load VST3 {}: {err}", path.display());
            return None;
        }
    };
    if let Err(err) = plugin.reconfigure(sample_rate, crate::graph::MAX_BLOCK) {
        eprintln!("VST3 reconfigure failed: {err}");
        return None;
    }

    let infos: Vec<ParamInfo> = match plugin.get_parameters() {
        Ok(params) => params
            .into_iter()
            .map(|p| ParamInfo {
                id: p.id,
                name: p.name,
                default: p.default as f32,
            })
            .collect(),
        Err(err) => {
            eprintln!("VST3 get_parameters failed: {err}");
            Vec::new()
        }
    };

    for (i, value) in saved_params.iter().enumerate() {
        if let Some(info) = infos.get(i) {
            let _ = plugin.set_parameter(info.id, *value as f64);
        }
    }
    state.params.insert(path.to_path_buf(), Arc::new(infos));
    state
        .has_editor
        .insert(path.to_path_buf(), plugin.has_editor());

    if let Err(err) = plugin.start_processing() {
        eprintln!("VST3 start_processing failed: {err}");
        return None;
    }
    let plugin = Arc::new(Mutex::new(plugin));
    state
        .instances
        .insert(device, (path.to_path_buf(), plugin.clone()));
    Some(plugin)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// End-to-end host verification: discovers installed plugins, loads the
    /// first instrument, plays a note and checks that audio comes out.
    /// Skips (passing) when no .vst3 is installed on the machine.
    #[test]
    fn load_and_render_first_instrument() {
        let plugins = discovered();
        let Some(choice) = plugins.iter().find(|p| p.is_instrument).or(plugins.first())
        else {
            eprintln!("SKIP: no VST3 plugins installed in scan paths");
            return;
        };
        eprintln!("testing against: {} ({})", choice.name, choice.path.display());

        let plugin = load(1, &choice.path, 48000.0, &[]).expect("plugin loads");
        let mut plugin = plugin.lock().unwrap();
        let info = param_info(&choice.path).expect("param info cached");
        eprintln!("parameters: {}", info.len());

        plugin
            .send_midi_note(60, 100, vst3_host::MidiChannel::Ch1)
            .expect("note on");

        let mut buffers = vst3_host::AudioBuffers::new(2, 2, 512, 48000.0);
        let mut peak = 0.0f32;
        // A second of audio: plenty for any attack envelope.
        for _ in 0..94 {
            plugin.process_audio(&mut buffers).expect("process");
            for ch in &buffers.outputs {
                for s in ch {
                    peak = peak.max(s.abs());
                }
            }
        }
        eprintln!("peak output over 1s: {peak}");
        assert!(
            peak > 1e-4,
            "instrument produced silence for a held note (peak {peak})"
        );
    }
}
