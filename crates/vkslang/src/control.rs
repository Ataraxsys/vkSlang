//! Process-wide control state shared between the IPC thread (writes the
//! desired settings) and the present hook (applies them, publishes status).
//!
//! Every setting carries a generation counter: each device runtime compares
//! it with the generation it last applied, so changes are applied exactly
//! once per device, on its own presenting thread.
//!
//! Lock order: `DeviceData::runtime` -> `control()`. The IPC thread only ever
//! takes `control()`.

use crate::config::{self, Source};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard};
use vkslang_ipc::{Capture, ColorSpace, HdrSettings, Output, Param, State, PROTOCOL_VERSION};

/// Most presentations per application frame.
pub const MAX_SUBFRAMES: u32 = 8;

pub struct Control {
    // ---- desired (written by IPC) ----
    pub enabled: bool,
    pub presets: Vec<PathBuf>,
    pub preset_gen: u64,
    /// User overrides on top of the preset's own values.
    pub overrides: BTreeMap<String, f32>,
    pub params_gen: u64,
    pub source: Source,
    pub source_gen: u64,
    /// Read every frame, no generation needed.
    pub hdr: HdrSettings,
    /// 0 is automatic, see [`Control::subframes_for`].
    pub subframes: u32,
    pub subframe_black: bool,
    pub display_hz: f32,
    pub pacer: bool,

    // ---- published (written by the runtime) ----
    pub running_presets: Vec<PathBuf>,
    pub loading: bool,
    pub error: Option<String>,
    pub params: Vec<Param>,
    pub preset_color_space: Option<ColorSpace>,
    /// Swapchains per device: some applications (PCSX2) create several
    /// devices, and one going away must not hide the others'.
    pub outputs: std::collections::BTreeMap<u64, Vec<Output>>,
    pub source_fps: f32,
    pub present_fps: f32,
    pub subframes_now: u32,
    /// Pending capture request (maximum width), honoured on the next frame.
    pub capture_request: Option<u32>,
    pub capture: Option<Capture>,
}

static CONTROL: LazyLock<Mutex<Control>> = LazyLock::new(|| {
    let cfg = config::get();
    Mutex::new(Control {
        enabled: true,
        presets: cfg.preset.clone(),
        preset_gen: 0,
        overrides: cfg.params.iter().cloned().collect(),
        params_gen: 0,
        source: cfg.source.clone(),
        source_gen: 0,
        hdr: cfg.hdr,
        subframes: cfg.subframes,
        subframe_black: cfg.subframe_black,
        display_hz: cfg.display_hz,
        pacer: cfg.pacer,
        running_presets: Vec::new(),
        loading: false,
        error: None,
        params: Vec::new(),
        preset_color_space: None,
        outputs: Default::default(),
        source_fps: 0.0,
        present_fps: 0.0,
        subframes_now: 1,
        capture_request: None,
        capture: None,
    })
});

pub fn control() -> MutexGuard<'static, Control> {
    CONTROL.lock().unwrap_or_else(|e| e.into_inner())
}

impl Control {
    pub fn snapshot(&self) -> State {
        State {
            protocol: PROTOCOL_VERSION,
            pid: std::process::id(),
            process: config::exe_name(),
            enabled: self.enabled,
            presets: self.running_presets.iter().map(|p| p.display().to_string()).collect(),
            loading: self.loading,
            error: self.error.clone(),
            source: self.source.to_ipc(),
            outputs: self.outputs.values().flatten().cloned().collect(),
            preset_color_space: self.preset_color_space,
            hdr: self.hdr,
            source_fps: self.source_fps,
            present_fps: self.present_fps,
            subframes: self.subframes,
            subframes_now: self.subframes_now,
            display_hz: self.display_hz,
            pacer: self.pacer,
            subframe_black: self.subframe_black,
            params: self.params.clone(),
            capture: self.capture.clone(),
        }
    }

    /// Value a parameter should have: user override, else preset value.
    pub fn param_value(&self, name: &str, initial: f32) -> f32 {
        self.overrides.get(name).copied().unwrap_or(initial)
    }
}
