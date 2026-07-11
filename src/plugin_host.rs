use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use vst3_host::{Plugin, Vst3Host};

// VST3 hosting (UI-side globals). One Vst3Host per app scans the standard
// locations (~/.vst3, /usr/lib/vst3, ...); plugin instances are created here
// on the UI thread and moved into the audio graph as part of a device's DSP
// (vst3-host's Plugin is Send; its own realtime runner works the same way).
//
// Known cost, accepted for v1: a graph recompile creates a fresh instance
// which is then discarded when the old one's state is adopted - so cable
// edits stall the UI for the plugin's load time. Optimise later with an
// instance registry if it becomes annoying.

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

        let mut plugin = load(&choice.path, 48000.0, &[]).expect("plugin loads");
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

/// Load and fully prepare an instance: reconfigure to our sample rate,
/// apply saved normalized params (by panel order), start processing.
/// Caches parameter metadata for the generic panel as a side effect.
pub fn load(path: &Path, sample_rate: f64, saved_params: &[f32]) -> Option<Plugin> {
    let mut state = state().lock().unwrap();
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

    if let Err(err) = plugin.start_processing() {
        eprintln!("VST3 start_processing failed: {err}");
        return None;
    }
    Some(plugin)
}
