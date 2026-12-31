use crate::graph::DeviceId;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use vst3_host::{Plugin, ProcessMode, Vst3Host};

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
    /// What a device stores: the `.vst3` path, plus `#class=<id>` for every
    /// plugin after the first in a multi-plugin file. The first stays a plain
    /// path, so projects saved before this still load the same plugin. An SFZ
    /// sound is sfizz's path plus `#sfz=<file>`.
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

const CLASS_SEP: &str = "#class=";

/// Split a stored plugin path into the `.vst3` file and the class id, if any.
fn split_class(path: &Path) -> (PathBuf, Option<String>) {
    match path.to_str().and_then(|s| s.rsplit_once(CLASS_SEP)) {
        Some((file, uid)) => (PathBuf::from(file), Some(uid.to_string())),
        None => (path.to_path_buf(), None),
    }
}

const SFZ_SEP: &str = "#sfz=";

/// Split a stored plugin path into the plugin and the SFZ file, if any.
fn split_sfz(path: &Path) -> (PathBuf, Option<String>) {
    match path.to_str().and_then(|s| s.split_once(SFZ_SEP)) {
        Some((plugin, sfz)) => (PathBuf::from(plugin), Some(sfz.to_string())),
        None => (path.to_path_buf(), None),
    }
}

/// Every instrument under `dir`. Files starting with `_` are includes, and the
/// `-no-xfade` ones are near-duplicates of their neighbour.
fn sfz_files(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() && depth > 0 {
            sfz_files(&path, depth - 1, found);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && !stem.starts_with('_')
            && !stem.ends_with("-no-xfade")
        {
            found.push(path);
        }
    }
}

/// Menu name for an SFZ file.
fn sfz_name(file: &str) -> String {
    let stem = Path::new(file)
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match stem.strip_prefix("jRhodes3d-") {
        Some("st") => "Rhodes (stereo)".into(),
        Some("mono") => "Rhodes (mono)".into(),
        Some("sv") => "Rhodes (vibrato)".into(),
        Some("keyswitch") => "Rhodes (keyswitch)".into(),
        _ => stem,
    }
}

/// sfizz's saved state with its instrument file swapped. The state starts with
/// a u64 version, then the path as a u32 length and a nul-terminated string.
fn with_sfz(state: &[u8], sfz: &str) -> Option<Vec<u8>> {
    let len = u32::from_le_bytes(state.get(8..12)?.try_into().ok()?) as usize;
    let rest = state.get(12usize.checked_add(len)?..)?;
    let mut out = state[..8].to_vec();
    out.extend_from_slice(&(sfz.len() as u32 + 1).to_le_bytes());
    out.extend_from_slice(sfz.as_bytes());
    out.push(0);
    out.extend_from_slice(rest);
    Some(out)
}

static STATE: OnceLock<Mutex<HostState>> = OnceLock::new();

fn state() -> &'static Mutex<HostState> {
    STATE.get_or_init(|| {
        let mut host = Vst3Host::builder()
            .scan_default_paths()
            .build()
            .expect("create VST3 host");
        let mut seen = HashSet::new();
        let mut discovered: Vec<PluginChoice> = match host.discover_plugins() {
            Ok(infos) => infos
                .into_iter()
                .map(|info| {
                    let mut path = info.path;
                    if !seen.insert(path.clone()) {
                        let mut tagged = path.into_os_string();
                        tagged.push(CLASS_SEP);
                        tagged.push(&info.uid);
                        path = tagged.into();
                    }
                    PluginChoice {
                        name: info.name,
                        vendor: info.vendor,
                        path,
                        is_instrument: info.category.contains("Instrument"),
                    }
                })
                .collect(),
            Err(err) => {
                eprintln!("VST3 scan failed: {err}");
                Vec::new()
            }
        };
        // SFZ instruments get their own entries, so nobody has to dig for them
        // inside sfizz's file picker.
        if let Some(sfizz) = discovered.iter().find(|p| p.name == "sfizz").cloned()
            && let Some(home) = std::env::var_os("HOME")
        {
            let mut files = Vec::new();
            sfz_files(&Path::new(&home).join("Music/SFZ-Instruments"), 3, &mut files);
            for file in files {
                let Some(file) = file.to_str() else { continue };
                let mut path = sfizz.path.clone().into_os_string();
                path.push(SFZ_SEP);
                path.push(file);
                discovered.push(PluginChoice {
                    name: sfz_name(file),
                    path: path.into(),
                    ..sfizz.clone()
                });
            }
        }
        for p in &mut discovered {
            if split_sfz(&p.path).1.is_some() {
                p.vendor = "sfizz".into();
            }
        }
        Mutex::new(HostState {
            host,
            discovered,
            params: HashMap::new(),
            has_editor: HashMap::new(),
            instances: HashMap::new(),
        })
    })
}

/// Discovered plugins for the device's picker (instruments first, then the
/// SFZ sounds).
pub fn discovered() -> Vec<PluginChoice> {
    let state = state().lock().unwrap();
    let mut list = state.discovered.clone();
    list.sort_by_key(|p| {
        let sfz = split_sfz(&p.path).1.is_some();
        (!p.is_instrument, sfz, p.name.to_lowercase())
    });
    list
}

/// Name for the faceplate: the file's name, or the plugin's own name when the
/// file holds several.
pub fn display_name(path: &Path) -> String {
    if let Some(sfz) = split_sfz(path).1 {
        return sfz_name(&sfz);
    }
    let (file, _) = split_class(path);
    let plugins = discovered();
    let shared = plugins.iter().filter(|p| split_class(&p.path).0 == file).count() > 1;
    plugins
        .into_iter()
        .find(|p| shared && p.path == path)
        .map(|p| p.name)
        .or_else(|| file.file_stem().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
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

/// Drop every registry entry (project switch): the next compile loads fresh
/// instances so the new project's saved state applies instead of whatever
/// the previous project left in the live plugins. Close editors first.
pub fn clear_all() {
    state().lock().unwrap().instances.clear();
}

/// A registry entry: the plugin's path and its loaded instance.
type Instance = (PathBuf, Arc<Mutex<Plugin>>);

/// Private instances for a WAV export, switched to offline mode so a plugin
/// that streams samples from disk waits for them instead of cutting out. The
/// live instances are set aside (the audio thread keeps playing them) and put
/// back on drop.
pub struct OfflineRender(Vec<(DeviceId, Option<Instance>)>);

impl OfflineRender {
    pub fn new(rack: &crate::graph::Rack, sample_rate: f64) -> Self {
        let mut aside = Vec::new();
        for device in &rack.devices {
            if device.kind != crate::devices::DeviceKind::PluginHost {
                continue;
            }
            let Some(path) = device.samples.first().and_then(Option::as_ref) else {
                continue;
            };
            // What the plugin holds right now beats what was last saved.
            let current = state_b64(device.id);
            let saved = current.as_deref().or(device.plugin_state.as_deref());
            let live = state().lock().unwrap().instances.remove(&device.id);
            if let Some(plugin) = load(device.id, path, sample_rate, &device.params, saved)
                && let Ok(mut plugin) = plugin.lock()
            {
                let switched = plugin
                    .stop_processing()
                    .and_then(|()| plugin.set_process_mode(ProcessMode::Offline))
                    .and_then(|()| plugin.start_processing());
                if let Err(err) = switched {
                    eprintln!("VST3 offline mode unavailable: {err}");
                }
            }
            aside.push((device.id, live));
        }
        Self(aside)
    }
}

impl Drop for OfflineRender {
    fn drop(&mut self) {
        let mut state = state().lock().unwrap();
        for (device, live) in self.0.drain(..) {
            match live {
                Some(live) => state.instances.insert(device, live),
                None => state.instances.remove(&device),
            };
        }
    }
}

/// Drop one device's instance so the next compile loads it fresh (used when
/// a patch brings a state blob and there is no live instance to apply it to).
pub fn release(device: DeviceId) {
    state().lock().unwrap().instances.remove(&device);
}

/// The live instance's full state as base64, for saving projects/patches.
pub fn state_b64(device: DeviceId) -> Option<String> {
    use base64::Engine as _;
    let plugin = instance(device)?;
    let plugin = plugin.lock().ok()?;
    match plugin.save_state() {
        Ok(bytes) => Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
        Err(err) => {
            eprintln!("VST3 save_state failed: {err}");
            None
        }
    }
}

/// Refresh a device's panel params from the live plugin (panel order), e.g.
/// after a state blob was applied - the blob is authoritative, the params
/// vec follows it so the generic panel and saved files stay truthful.
pub fn refresh_params(device: DeviceId, params: &mut Vec<f32>) {
    let Some(path) = state()
        .lock()
        .unwrap()
        .instances
        .get(&device)
        .map(|(p, _)| p.clone())
    else {
        return;
    };
    let (Some(info), Some(plugin)) = (param_info(&path), instance(device)) else {
        return;
    };
    let Ok(plugin) = plugin.lock() else { return };
    for (i, p) in info.iter().enumerate() {
        if let (Some(slot), Ok(value)) = (params.get_mut(i), plugin.get_parameter(p.id)) {
            *slot = value as f32;
        }
    }
}

/// Apply a saved state blob to the live instance (processor, controller AND
/// an open editor all follow), then refresh the panel params from it.
/// `expected_path` guards against handing one plugin another plugin's blob
/// (a patch can switch the device to a different .vst3). Returns false when
/// there is no live instance for that path or the plugin refused the blob -
/// the caller should `release` so the next compile loads fresh.
pub fn apply_state_live(
    device: DeviceId,
    expected_path: &Path,
    state_b64: &str,
    params: &mut Vec<f32>,
) -> bool {
    use base64::Engine as _;
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(state_b64) else {
        eprintln!("VST3 state blob is not valid base64");
        return false;
    };
    let matches = state()
        .lock()
        .unwrap()
        .instances
        .get(&device)
        .is_some_and(|(p, _)| p == expected_path);
    if !matches {
        return false;
    }
    let Some(plugin) = instance(device) else {
        return false;
    };
    {
        let Ok(mut plugin) = plugin.lock() else {
            return false;
        };
        if let Err(err) = plugin.load_state(&bytes) {
            eprintln!("VST3 load_state failed: {err}");
            return false;
        }
    }
    refresh_params(device, params);
    true
}

/// Push panel params into the live instance (undo/redo restore: a reused
/// instance keeps its state across recompiles, so restored param values
/// must be written into it explicitly).
pub fn push_params(device: DeviceId, params: &[f32]) {
    let Some(path) = state()
        .lock()
        .unwrap()
        .instances
        .get(&device)
        .map(|(p, _)| p.clone())
    else {
        return;
    };
    let (Some(info), Some(plugin)) = (param_info(&path), instance(device)) else {
        return;
    };
    let Ok(mut plugin) = plugin.lock() else { return };
    for (i, value) in params.iter().enumerate() {
        if let Some(p) = info.get(i) {
            let _ = plugin.set_parameter(p.id, *value as f64);
        }
    }
}

/// The instance for a device: reused if the device already runs this plugin,
/// otherwise loaded and fully prepared (reconfigured to our sample rate,
/// saved normalized params applied by panel order, then the saved state
/// blob - authoritative over params - and processing started).
/// Caches parameter metadata for the generic panel as a side effect.
pub fn load(
    device: DeviceId,
    path: &Path,
    sample_rate: f64,
    saved_params: &[f32],
    saved_state_b64: Option<&str>,
) -> Option<Arc<Mutex<Plugin>>> {
    let mut state = state().lock().unwrap();
    if let Some((existing, plugin)) = state.instances.get(&device)
        && existing == path
    {
        // Same device, same plugin: the live instance IS the current state
        // (saved params may even be staler than what its editor did).
        return Some(plugin.clone());
    }
    let (plugin_path, sfz) = split_sfz(path);
    let (file, class) = split_class(&plugin_path);
    let loaded = match &class {
        Some(uid) => state.host.load_plugin_class(&file, uid),
        None => state.host.load_plugin(&file),
    };
    let mut plugin = match loaded {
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
    if let Some(state_b64) = saved_state_b64 {
        use base64::Engine as _;
        match base64::engine::general_purpose::STANDARD.decode(state_b64) {
            Ok(bytes) => {
                if let Err(err) = plugin.load_state(&bytes) {
                    eprintln!("VST3 load_state failed (params-only restore): {err}");
                }
            }
            Err(err) => eprintln!("VST3 state blob decode failed: {err}"),
        }
    }
    // A saved state already names its instrument; only a fresh pick needs one.
    if let Some(sfz) = &sfz
        && saved_state_b64.is_none()
        && let Err(err) = plugin
            .save_state()
            .and_then(|s| with_sfz(&s, sfz).map_or(Ok(()), |s| plugin.load_state(&s)))
    {
        eprintln!("could not load SFZ {sfz}: {err}");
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
pub(crate) mod tests {
    use super::*;

    /// Serializes the plugin-loading tests: concurrent load/drop of
    /// different real plugins across test threads has produced crashes
    /// inside plugin code (seen once with sfizz + Surge XT in parallel).
    /// Every test that loads a plugin takes this first.
    static PLUGIN_TEST_LOCK: Mutex<()> = Mutex::new(());
    pub(crate) fn plugin_test_guard() -> std::sync::MutexGuard<'static, ()> {
        PLUGIN_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The reference instrument for state tests: Surge XT when installed
    /// (its params round-trip through state blobs; not every plugin
    /// restores every exposed param from state - sfizz's CC params don't),
    /// else whatever instrument is first.
    fn reference_instrument(plugins: &[PluginChoice]) -> Option<&PluginChoice> {
        plugins
            .iter()
            .find(|p| p.is_instrument && p.name.contains("Surge XT"))
            .or_else(|| plugins.iter().find(|p| p.is_instrument))
    }

    /// The whole project-save/open cycle at the model level: capture into a
    /// RackDevice (same calls app::capture_plugin_states makes), serialize
    /// the device to JSON and back (what .orsn does), clear the registry
    /// (what opening a project does), then load through the graph-compile
    /// path with the deserialized blob and confirm the state came back.
    #[test]
    fn project_cycle_restores_plugin_state() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        let Some(choice) = reference_instrument(&plugins) else {
            eprintln!("SKIP: no VST3 instrument installed");
            return;
        };
        const DEV: DeviceId = 7002;
        let plugin = load(DEV, &choice.path, 48000.0, &[], None).expect("plugin loads");
        let info = param_info(&choice.path).expect("param info cached");
        let probe = info.first().expect("plugin has parameters").id;
        plugin.lock().unwrap().set_parameter(probe, 0.321).unwrap();
        drop(plugin);

        // Capture side (app::capture_plugin_states body).
        let mut device = crate::graph::RackDevice {
            id: DEV,
            kind: crate::devices::DeviceKind::PluginHost,
            params: vec![0.0; info.len()],
            samples: vec![Some(choice.path.clone())],
            revision: 0,
            patch_name: None,
            patch_dirty: false,
            collapsed: false,
            plugin_state: None,
            custom_name: None,
            combi: None,
        };
        device.plugin_state = state_b64(DEV);
        refresh_params(DEV, &mut device.params);
        assert!(device.plugin_state.is_some(), "blob captured");
        assert!((device.params[0] - 0.321).abs() < 1e-3, "params refreshed");

        // .orsn round-trip, then a project switch drops live instances.
        let json = serde_json::to_string(&device).expect("serialize");
        let restored: crate::graph::RackDevice = serde_json::from_str(&json).expect("parse");
        clear_all();

        // Open side: the compile path loads fresh with the saved blob.
        let plugin = load(
            restored.id,
            restored.samples[0].as_ref().unwrap(),
            48000.0,
            &restored.params,
            restored.plugin_state.as_deref(),
        )
        .expect("reload with blob");
        let value = plugin.lock().unwrap().get_parameter(probe).expect("read");
        assert!(
            (value - 0.321).abs() < 1e-3,
            "restored param {value}, expected 0.321"
        );
        release(DEV);
    }

    #[test]
    fn sfz_state_swaps_only_the_file() {
        let mut state = 5u64.to_le_bytes().to_vec();
        state.extend_from_slice(&[1, 0, 0, 0, 0, 9, 8, 7]);
        let out = with_sfz(&state, "/a.sfz").unwrap();
        assert_eq!(out[8..12], 7u32.to_le_bytes());
        assert_eq!(&out[12..19], b"/a.sfz\0");
        assert_eq!(out[19..], [9, 8, 7]);
        assert!(with_sfz(&state[..6], "/a.sfz").is_none());
    }

    /// A menu SFZ entry must leave sfizz playing that file, not its test tone.
    #[test]
    fn sfz_entry_loads_its_instrument() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        let Some(choice) = plugins.iter().find(|p| split_sfz(&p.path).1.is_some()) else {
            eprintln!("SKIP: no sfizz or no SFZ instruments installed");
            return;
        };
        let sfz = split_sfz(&choice.path).1.unwrap();
        const DEV: DeviceId = 7003;
        let plugin = load(DEV, &choice.path, 48000.0, &[], None).expect("sfizz loads");
        let mut buffers = vst3_host::AudioBuffers::new(2, 2, 512, 48000.0);
        // sfizz reads the samples in the background.
        for _ in 0..300 {
            plugin.lock().unwrap().process_audio(&mut buffers).expect("process");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let state = plugin.lock().unwrap().save_state().expect("state");
        assert!(
            state.windows(sfz.len()).any(|w| w == sfz.as_bytes()),
            "sfizz didn't keep {sfz}"
        );
        let mut plugin = plugin.lock().unwrap();
        plugin
            .send_midi_note(60, 100, vst3_host::MidiChannel::Ch1)
            .expect("note on");
        let mut peak = 0.0f32;
        for _ in 0..47 {
            plugin.process_audio(&mut buffers).expect("process");
            for s in buffers.outputs.iter().flatten() {
                peak = peak.max(s.abs());
            }
        }
        eprintln!("{}: peak {peak}", choice.name);
        assert!(peak > 1e-4, "{} is silent", choice.name);
        drop(plugin);
        release(DEV);
    }

    /// Every installed instrument must load, cache param metadata, and
    /// report its editor state - catches a broken plugin install (or a
    /// host regression) for the whole ~/.vst3 collection, not just
    /// whichever plugin happens to be "first".
    #[test]
    fn every_discovered_instrument_loads() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        if plugins.is_empty() {
            eprintln!("SKIP: no VST3 plugins installed");
            return;
        }
        for (i, choice) in plugins.iter().filter(|p| p.is_instrument).enumerate() {
            let device = 9000 + i as DeviceId;
            let plugin = load(device, &choice.path, 48000.0, &[], None)
                .unwrap_or_else(|| panic!("{} failed to load", choice.name));
            let info = param_info(&choice.path).expect("param info cached");
            eprintln!(
                "loaded {}: {} params, editor: {}",
                choice.name,
                info.len(),
                has_editor(&choice.path)
            );
            drop(plugin);
            release(device);
        }
    }

    /// Each entry of a multi-plugin file loads that plugin, not the file's
    /// first one. Skips when no such file is installed.
    #[test]
    fn multi_plugin_file_loads_the_chosen_plugin() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        let shared: Vec<&PluginChoice> = plugins
            .iter()
            .filter(|p| split_class(&p.path).1.is_some())
            .collect();
        if shared.is_empty() {
            eprintln!("SKIP: no multi-plugin VST3 file installed");
            return;
        }
        eprintln!("{} plugins listed", plugins.len());
        for (i, choice) in shared.iter().enumerate() {
            let device = 8000 + i as DeviceId;
            let plugin = load(device, &choice.path, 48000.0, &[], None)
                .unwrap_or_else(|| panic!("{} failed to load", choice.name));
            assert_eq!(plugin.lock().unwrap().info().name, choice.name);
            assert_eq!(display_name(&choice.path), choice.name);
            drop(plugin);
            release(device);
        }
        eprintln!("{} non-first plugins loaded as themselves", shared.len());
    }

    /// Full state round-trip: capture a blob with a known parameter value,
    /// wreck the value, drop the instance, reload fresh with the blob and
    /// confirm the plugin comes back with the captured value.
    #[test]
    fn state_blob_survives_a_fresh_load() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        let Some(choice) = reference_instrument(&plugins) else {
            eprintln!("SKIP: no VST3 instrument installed");
            return;
        };
        const DEV: DeviceId = 7001;
        let plugin = load(DEV, &choice.path, 48000.0, &[], None).expect("plugin loads");
        let info = param_info(&choice.path).expect("param info cached");
        let probe = info.first().expect("plugin has parameters").id;

        plugin
            .lock()
            .unwrap()
            .set_parameter(probe, 0.123)
            .expect("set probe param");
        let blob = state_b64(DEV).expect("state captured");

        // Wreck the value, then drop the instance entirely.
        plugin.lock().unwrap().set_parameter(probe, 0.9).unwrap();
        drop(plugin);
        release(DEV);

        let restored = load(DEV, &choice.path, 48000.0, &[], Some(&blob)).expect("reloads");
        let value = restored.lock().unwrap().get_parameter(probe).expect("read back");
        assert!(
            (value - 0.123).abs() < 1e-3,
            "restored param {value}, expected 0.123 from the blob"
        );
        release(DEV);
    }

    /// End-to-end host verification: discovers installed plugins, loads the
    /// first instrument, plays a note and checks that audio comes out.
    /// Skips (passing) when no .vst3 is installed on the machine.
    #[test]
    fn load_and_render_first_instrument() {
        let _guard = plugin_test_guard();
        let plugins = discovered();
        let Some(choice) = plugins.iter().find(|p| p.is_instrument).or(plugins.first())
        else {
            eprintln!("SKIP: no VST3 plugins installed in scan paths");
            return;
        };
        eprintln!("testing against: {} ({})", choice.name, choice.path.display());

        let plugin = load(1, &choice.path, 48000.0, &[], None).expect("plugin loads");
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
