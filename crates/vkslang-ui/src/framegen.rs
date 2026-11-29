//! Frame generation toggle: orders the Vulkan layers through the loader
//! settings file so Lossless Scaling (lsfg-vk) generates frames from the
//! game's own pictures and vkSlang then processes every one of them.
//!
//! The loader stacks implicit layers in discovery order, which puts vkSlang
//! first; frame generation would then interpolate the CRT picture (blurred
//! scanlines and mask). A settings file forcing the order ignores the
//! manifests' enable_environment, so vkSlang checks ENABLE_VKSLANG itself.

use std::path::PathBuf;

const LSFG: (&str, &str) =
    ("VK_LAYER_LSFGVK_frame_generation", "/usr/share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json");
const VKSLANG: &str = "VK_LAYER_VKSLANG_post_processing";

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn settings_path() -> PathBuf {
    config_home().join("vulkan/loader_settings.d/vk_loader_settings.json")
}

/// The vkSlang manifest the loader would pick: the user's one first.
fn vkslang_manifest() -> Option<PathBuf> {
    [data_home().join("vulkan/implicit_layer.d/vkslang.json"), "/usr/share/vulkan/implicit_layer.d/vkslang.json".into()]
        .into_iter()
        .find(|p| p.exists())
}

/// Current state, read from the settings file: the loader applies it to
/// every launch, with or without the panel.
pub fn is_on() -> bool {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            v["settings"]["layers"]
                .as_array()?
                .iter()
                .find(|l| l["name"] == LSFG.0)
                .map(|l| l["control"] == "on")
        })
        .unwrap_or(false)
}

pub fn lsfg_installed() -> bool {
    std::path::Path::new(LSFG.1).exists()
}

/// Settings file content for the toggle state.
fn settings(on: bool, vkslang: &str) -> serde_json::Value {
    let layers = if on {
        serde_json::json!([
            {"name": LSFG.0, "path": LSFG.1, "control": "on"},
            {"name": VKSLANG, "path": vkslang, "control": "on"},
            {"control": "unordered_layer_location"},
        ])
    } else {
        serde_json::json!([
            {"name": LSFG.0, "path": LSFG.1, "control": "off"},
            {"control": "unordered_layer_location"},
        ])
    };
    serde_json::json!({"file_format_version": "1.0.0", "settings": {"layers": layers}})
}

/// Writes the settings file. Refuses to replace one that is not ours.
pub fn apply(on: bool) -> Result<(), String> {
    let path = settings_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        if !text.contains(VKSLANG) && !text.contains(LSFG.0) {
            return Err(format!("{} belongs to another tool, not replaced", path.display()));
        }
    }
    let manifest = vkslang_manifest().ok_or("vkSlang manifest not found")?;
    let text = serde_json::to_string_pretty(&settings(on, &manifest.to_string_lossy())).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_puts_frame_generation_above_vkslang() {
        let v = settings(true, "/x/vkslang.json");
        let layers = v["settings"]["layers"].as_array().unwrap();
        assert_eq!(layers[0]["name"], LSFG.0);
        assert_eq!(layers[1]["name"], VKSLANG);
        assert_eq!(layers[1]["path"], "/x/vkslang.json");
    }

    #[test]
    fn off_disables_frame_generation_only() {
        let v = settings(false, "/x/vkslang.json");
        let layers = v["settings"]["layers"].as_array().unwrap();
        assert_eq!(layers[0]["control"], "off");
        assert!(!v.to_string().contains(VKSLANG));
    }
}
