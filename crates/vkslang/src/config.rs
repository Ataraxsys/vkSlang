//! Configuration: `vkSlang.conf` (key = value) overridden by `VKSLANG_*` env vars.

use ash::vk;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SourceRect {
    /// The whole swapchain image.
    Full,
    /// Centered region of the given aspect ratio (width / height).
    Aspect(f32),
    /// Explicit rectangle in swapchain pixels.
    Explicit(vk::Rect2D),
}

/// How the swapchain image is turned into the chain's `Original` input.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// Logical (retro) size fed to the filter chain as `Original`.
    pub res: vkslang_ipc::SourceSize,
    /// Each source pixel repeated this many times per axis.
    pub duplicate: [u32; 2],
    pub filter: vk::Filter,
    pub rect: SourceRect,
    /// `rect` as written by the user (`4:3` stays `4:3`).
    pub rect_spec: String,
    /// Region the preset draws into (stretches the picture when it differs).
    pub display: SourceRect,
    pub display_spec: String,
    /// Scales the display area around its centre, per axis.
    pub display_scale: [f32; 2],
    /// Scales the picture inside that area, by reading a smaller region.
    pub source_scale: [f32; 2],
}

impl Default for Source {
    fn default() -> Self {
        Source {
            res: vkslang_ipc::SourceSize::Native,
            duplicate: [1, 1],
            filter: vk::Filter::NEAREST,
            rect: SourceRect::Full,
            rect_spec: "full".into(),
            display: SourceRect::Full,
            display_spec: "full".into(),
            display_scale: [1.0, 1.0],
            source_scale: [1.0, 1.0],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Presets to chain, in order (`preset = a.slangp, b.slangp`).
    pub preset: Vec<PathBuf>,
    pub source: Source,
    /// Executable names the layer is active for; empty = all.
    pub process: Vec<String>,
    /// Preset parameter overrides (`param.NAME = value`).
    pub params: Vec<(String, f32)>,
    /// Control socket for vkslang-ui (`VKSLANG_IPC=0` disables it).
    pub ipc: bool,
    /// HDR output and its settings.
    pub hdr: vkslang_ipc::HdrSettings,
    /// Presentations per application frame (1 = untouched). With a 60 Hz
    /// source on a 240 Hz display, 3 or 4 let interlacing presets alternate
    /// fields faster than the game's frame rate.
    /// 0 is automatic (`subframes = auto`): from `display_hz` and the
    /// game's measured frame rate.
    pub subframes: u32,
    /// Extra subframes are black (cheap BFI) instead of running the chain.
    pub subframe_black: bool,
    /// Refresh rate of the display, for automatic subframes (0 = unknown).
    pub display_hz: f32,
    /// Experimental: present at `display_hz` from a thread of the layer.
    pub pacer: bool,
}

pub fn get() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(Config::load)
}

fn config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VKSLANG_CONFIG") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("vkSlang").join("vkSlang.conf"))
}

fn parse_file(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

/// `2` (both axes) or `1,2` (horizontal, vertical)
pub fn parse_duplicate(spec: &str) -> Option<[u32; 2]> {
    let ok = |v: u32| (1..=8).contains(&v).then_some(v);
    let (x, y) = match spec.split_once([',', 'x']) {
        Some((x, y)) => (x.trim().parse().ok()?, y.trim().parse().ok()?),
        None => {
            let both: u32 = spec.trim().parse().ok()?;
            (both, both)
        }
    };
    Some([ok(x)?, ok(y)?])
}

/// `1.2` (both axes) or `1.2,1.0` (horizontal, vertical)
pub fn parse_scale(spec: &str) -> Option<[f32; 2]> {
    let ok = |v: f32| (v.is_finite() && (0.1..=4.0).contains(&v)).then_some(v);
    let (x, y) = match spec.split_once([',', 'x']) {
        Some((x, y)) => (x.trim().parse().ok()?, y.trim().parse().ok()?),
        None => {
            let both: f32 = spec.trim().parse().ok()?;
            (both, both)
        }
    };
    Some([ok(x)?, ok(y)?])
}

/// `native`, `/2`, `50%` or `320x240`
pub fn parse_source_size(spec: &str) -> Option<vkslang_ipc::SourceSize> {
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("native") {
        return Some(vkslang_ipc::SourceSize::Native);
    }
    if let Some(percent) = spec.strip_suffix('%') {
        let percent: f32 = percent.trim().parse().ok()?;
        return (percent > 0.0).then_some(vkslang_ipc::SourceSize::Divide { by: 100.0 / percent });
    }
    // "/2" and "1/2" both mean "half the picture". A bare number is refused:
    // it reads as a size as easily as a divisor.
    let divisor = spec.strip_prefix('/').or_else(|| spec.strip_prefix("1/"));
    if let Some(by) = divisor {
        let by: f32 = by.trim().parse().ok()?;
        return (by >= 1.0 && by.is_finite()).then_some(vkslang_ipc::SourceSize::Divide { by });
    }
    parse_extent(spec).map(|e| vkslang_ipc::SourceSize::Fixed { size: [e.width, e.height] })
}

/// `320x240`
pub fn parse_extent(s: &str) -> Option<vk::Extent2D> {
    let (w, h) = s.trim().split_once(['x', 'X'])?;
    let (width, height) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (width > 0 && height > 0).then_some(vk::Extent2D { width, height })
}

/// `full`, `4:3`, `1.333`, or `X,Y,WxH`
pub fn parse_rect(s: &str) -> Option<SourceRect> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("full") {
        return Some(SourceRect::Full);
    }
    let parts: Vec<&str> = s.split(',').collect();
    if let [x, y, wh] = parts[..] {
        let extent = parse_extent(wh)?;
        return Some(SourceRect::Explicit(vk::Rect2D {
            offset: vk::Offset2D { x: x.trim().parse().ok()?, y: y.trim().parse().ok()? },
            extent,
        }));
    }
    let ratio = match s.split_once(':') {
        Some((w, h)) => w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?,
        None => s.parse().ok()?,
    };
    (ratio.is_finite() && ratio > 0.0).then_some(SourceRect::Aspect(ratio))
}

/// Clamps HDR settings to the ranges the shaders accept.
pub fn sanitize_hdr(hdr: vkslang_ipc::HdrSettings) -> vkslang_ipc::HdrSettings {
    let default = vkslang_ipc::HdrSettings::default();
    let finite = |v: f32, lo: f32, hi: f32, fallback: f32| if v.is_finite() { v.clamp(lo, hi) } else { fallback };
    let brightness_nits = finite(hdr.brightness_nits, 0.0, 10000.0, default.brightness_nits);
    vkslang_ipc::HdrSettings {
        mode: hdr.mode,
        brightness_nits,
        // Highlights below paper white would invert the curve.
        peak_nits: finite(hdr.peak_nits, 100.0, 10000.0, default.peak_nits).max(brightness_nits + 1.0),
        contrast: finite(hdr.contrast, 0.5, 3.0, default.contrast),
        expand_gamut: hdr.expand_gamut.min(3),
    }
}

/// `off`, `auto` or `on` (`force`, the older spelling, still works).
pub fn parse_hdr_mode(spec: &str) -> Option<vkslang_ipc::HdrMode> {
    use vkslang_ipc::HdrMode;
    match spec.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "false" => Some(HdrMode::Off),
        "auto" => Some(HdrMode::Auto),
        "on" | "force" | "1" | "true" => Some(HdrMode::On),
        _ => None,
    }
}

/// HDR settings: each key spelled out wins over the profile's value.
fn parse_hdr(kv: &HashMap<String, String>, profile: Option<vkslang_ipc::HdrSettings>) -> vkslang_ipc::HdrSettings {
    let base = profile.unwrap_or_default();
    let number = |key: &str, fallback: f32| kv.get(key).and_then(|v| v.parse().ok()).unwrap_or(fallback);
    sanitize_hdr(vkslang_ipc::HdrSettings {
        mode: match kv.get("hdr_output") {
            Some(spec) => parse_hdr_mode(spec).unwrap_or_else(|| {
                crate::log_warn!("invalid hdr_output '{spec}', expected off, auto or on");
                base.mode
            }),
            None => base.mode,
        },
        brightness_nits: number("brightness_nits", base.brightness_nits),
        peak_nits: number("hdr_peak_nits", base.peak_nits),
        contrast: number("hdr_contrast", base.contrast),
        expand_gamut: kv.get("expand_gamut").and_then(|v| v.parse().ok()).unwrap_or(base.expand_gamut),
    })
}

/// Profile to start with: `profile.<executable>` first, then `profile`.
///
/// It gives the defaults; anything spelled out in the file or in the
/// environment still wins, so a profile can be tried without editing it.
fn profile_for(kv: &HashMap<String, String>) -> Option<vkslang_ipc::profile::Profile> {
    let exe = exe_name().to_lowercase();
    let name = kv
        .iter()
        .find(|(k, _)| k.strip_prefix("profile.").is_some_and(|p| p.to_lowercase() == exe))
        .map(|(_, v)| v.clone())
        .or_else(|| kv.get("profile").cloned())?;
    let path = vkslang_ipc::profile::dir().join(vkslang_ipc::profile::file_name(&name));
    match vkslang_ipc::profile::load(&resolve_path(&path)) {
        Ok(profile) => {
            crate::log_info!("profile '{}' for {exe}", profile.name);
            Some(profile)
        }
        Err(e) => {
            crate::log_warn!("cannot read the profile '{name}': {e}");
            None
        }
    }
}

impl Config {
    fn load() -> Config {
        let mut kv = config_path()
            .map(|p| resolve_path(&p))
            .and_then(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
            .map(|(p, t)| {
                crate::log_debug!("using config {}", p.display());
                parse_file(&t)
            })
            .unwrap_or_default();

        // Environment wins over the file: VKSLANG_SOURCE_RES -> source_res
        for (k, v) in std::env::vars() {
            if let Some(key) = k.strip_prefix("VKSLANG_") {
                if !matches!(key, "CONFIG" | "LOG") {
                    // VKSLANG_SOURCE_RES -> source_res
                    kv.insert(key.to_ascii_lowercase(), v);
                }
            }
        }

        let profile = profile_for(&kv);
        let from_profile = |key: &str| profile.is_some() && !kv.contains_key(key);

        let source_res = kv
            .get("source_res")
            .map(|spec| {
                parse_source_size(spec).unwrap_or_else(|| {
                    crate::log_warn!("invalid source_res '{spec}', expected WxH, /N or native");
                    vkslang_ipc::SourceSize::Native
                })
            })
            .unwrap_or(vkslang_ipc::SourceSize::Native);

        let filter = match kv.get("source_filter").map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("linear") => vk::Filter::LINEAR,
            Some(_) => vk::Filter::NEAREST,
            None => match profile.as_ref().map(|p| p.source.filter) {
                Some(vkslang_ipc::Filter::Linear) => vk::Filter::LINEAR,
                _ => vk::Filter::NEAREST,
            },
        };

        let (display, display_spec) = match kv.get("display_rect") {
            Some(spec) => match parse_rect(spec) {
                Some(rect) => (rect, spec.clone()),
                None => {
                    crate::log_warn!("invalid display_rect '{spec}', using full");
                    (SourceRect::Full, "full".into())
                }
            },
            None => match &profile {
                Some(p) => (parse_rect(&p.source.display).unwrap_or(SourceRect::Full), p.source.display.clone()),
                None => (SourceRect::Full, "full".into()),
            },
        };

        let (rect, rect_spec) = match kv.get("source_rect") {
            Some(spec) => match parse_rect(spec) {
                Some(rect) => (rect, spec.clone()),
                None => {
                    crate::log_warn!("invalid source_rect '{spec}', using full");
                    (SourceRect::Full, "full".into())
                }
            },
            None => match &profile {
                Some(p) => (parse_rect(&p.source.rect).unwrap_or(SourceRect::Full), p.source.rect.clone()),
                None => (SourceRect::Full, "full".into()),
            },
        };

        let process = kv
            .get("process")
            .map(|s| s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();

        let mut params: Vec<(String, f32)> =
            profile.as_ref().map(|p| p.params.iter().map(|(k, v)| (k.clone(), *v)).collect()).unwrap_or_default();
        // Parameters spelled out in the file or the environment win.
        for (name, value) in
            kv.iter().filter_map(|(k, v)| Some((k.strip_prefix("param.")?.to_string(), v.parse::<f32>().ok()?)))
        {
            match params.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 = value,
                None => params.push((name, value)),
            }
        }

        Config {
            preset: match (&profile, kv.get("preset")) {
                (_, Some(v)) => v.split(',').map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from).collect(),
                (Some(p), None) => p.presets.iter().map(PathBuf::from).collect(),
                (None, None) => Vec::new(),
            },
            source: Source {
                duplicate: kv
                    .get("pixel_duplicate")
                    .and_then(|v| parse_duplicate(v))
                    .or_else(|| profile.as_ref().map(|p| p.source.duplicate))
                    .unwrap_or([1, 1]),
                res: if from_profile("source_res") {
                    profile.as_ref().map_or(source_res, |p| p.source.res)
                } else {
                    source_res
                },
                filter,
                rect,
                rect_spec,
                display,
                display_spec,
                display_scale: kv
                    .get("display_scale")
                    .and_then(|v| parse_scale(v))
                    .or_else(|| profile.as_ref().map(|p| p.source.display_scale))
                    .unwrap_or([1.0, 1.0]),
                source_scale: kv
                    .get("source_scale")
                    .and_then(|v| parse_scale(v))
                    .or_else(|| profile.as_ref().map(|p| p.source.source_scale))
                    .unwrap_or([1.0, 1.0]),
            },
            process,
            params,
            ipc: kv.get("ipc").is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("false")),
            hdr: parse_hdr(&kv, profile.as_ref().map(|p| p.hdr)),
            subframes: kv
                .get("subframes")
                .and_then(|v| if v.eq_ignore_ascii_case("auto") { Some(0) } else { v.parse().ok() })
                .or_else(|| profile.as_ref().map(|p| p.subframes))
                .unwrap_or(1)
                .min(crate::control::MAX_SUBFRAMES),
            display_hz: kv
                .get("display_hz")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0),
            pacer: match kv.get("pacer") {
                Some(v) => matches!(v.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"),
                None => profile.as_ref().is_some_and(|p| p.pacer),
            },
            subframe_black: match kv.get("subframe_mode") {
                Some(v) => v.eq_ignore_ascii_case("black") || v.eq_ignore_ascii_case("bfi"),
                None => profile.as_ref().is_some_and(|p| p.subframe_black),
            },
        }
    }

    /// Whether the layer should do anything in this process.
    pub fn active_for_process(&self) -> bool {
        if !enabled_by_env() {
            return false;
        }
        if self.process.is_empty() {
            return true;
        }
        // Case-insensitive, like profile.<executable>: Windows executables
        // come with whatever case their authors gave them.
        let exe = exe_name();
        self.process.iter().any(|p| p.eq_ignore_ascii_case(&exe))
    }
}

/// `ENABLE_VKSLANG=1`, checked here too: a loader settings file that orders
/// the layers (frame generation toggle of the panel) loads the layer in every
/// process, whatever the manifest's enable_environment says.
pub fn enabled_by_env() -> bool {
    std::env::var("ENABLE_VKSLANG").is_ok_and(|v| v == "1")
}

/// Resolves a configured path, falling back to the same path under
/// `/run/host` for Steam/Proton: inside pressure-vessel the container has its
/// own `/usr`, and the host filesystem is mounted at `/run/host`.
pub fn resolve_path(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }
    if let Ok(rest) = path.strip_prefix("/") {
        let host = Path::new("/run/host").join(rest);
        if host.exists() {
            crate::log_info!("{} not found, using {}", path.display(), host.display());
            return host;
        }
    }
    path.to_path_buf()
}

pub fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

impl Source {
    pub fn from_ipc(s: &vkslang_ipc::SourceSettings) -> Result<Source, String> {
        let rect = parse_rect(&s.rect).ok_or_else(|| format!("invalid source rect '{}'", s.rect))?;
        if !s.duplicate.iter().all(|d| (1..=8).contains(d)) {
            return Err("pixel duplication must be between 1 and 8".into());
        }
        let res = match s.res {
            vkslang_ipc::SourceSize::Fixed { size: [0, _] } | vkslang_ipc::SourceSize::Fixed { size: [_, 0] } => {
                return Err("source resolution must be non-zero".into())
            }
            vkslang_ipc::SourceSize::Divide { by } if !(by >= 1.0 && by.is_finite()) => {
                return Err("the divisor must be at least 1".into())
            }
            other => other,
        };
        let filter = match s.filter {
            vkslang_ipc::Filter::Nearest => vk::Filter::NEAREST,
            vkslang_ipc::Filter::Linear => vk::Filter::LINEAR,
        };
        let display = parse_rect(&s.display).ok_or_else(|| format!("invalid display area '{}'", s.display))?;
        for scale in [s.display_scale, s.source_scale] {
            if !scale.iter().all(|v| v.is_finite() && (0.1..=4.0).contains(v)) {
                return Err("scales must be between 0.1 and 4".into());
            }
        }
        Ok(Source {
            res,
            duplicate: s.duplicate,
            filter,
            rect,
            rect_spec: s.rect.trim().to_string(),
            display,
            display_spec: s.display.trim().to_string(),
            display_scale: s.display_scale,
            source_scale: s.source_scale,
        })
    }

    pub fn to_ipc(&self) -> vkslang_ipc::SourceSettings {
        vkslang_ipc::SourceSettings {
            res: self.res,
            duplicate: self.duplicate,
            filter: if self.filter == vk::Filter::LINEAR {
                vkslang_ipc::Filter::Linear
            } else {
                vkslang_ipc::Filter::Nearest
            },
            rect: self.rect_spec.clone(),
            display: self.display_spec.clone(),
            display_scale: self.display_scale,
            source_scale: self.source_scale,
        }
    }

    /// Size of the source image for a given picture area, duplication
    /// included.
    pub fn size_for(&self, picture: vk::Extent2D) -> vk::Extent2D {
        let base = self.base_size_for(picture);
        vk::Extent2D {
            width: base.width.saturating_mul(self.duplicate[0].clamp(1, 8)).max(1),
            height: base.height.saturating_mul(self.duplicate[1].clamp(1, 8)).max(1),
        }
    }

    /// Size before duplication: what is actually read from the picture.
    pub fn base_size_for(&self, picture: vk::Extent2D) -> vk::Extent2D {
        match self.res {
            vkslang_ipc::SourceSize::Native => picture,
            vkslang_ipc::SourceSize::Divide { by } => vk::Extent2D {
                width: ((picture.width as f32 / by).round() as u32).max(1),
                height: ((picture.height as f32 / by).round() as u32).max(1),
            },
            vkslang_ipc::SourceSize::Fixed { size: [width, height] } => vk::Extent2D { width, height },
        }
    }

    /// Picture area read and area drawn into, for a given swapchain size.
    ///
    /// A scale below 1 simply shrinks the drawn area. Above 1 the drawn area
    /// grows until it reaches the edges of the screen, and only then is the
    /// picture cropped, on the axis that could not grow: zooming a 4:3 area
    /// on a 16:9 screen widens it first and crops top and bottom, never the
    /// sides.
    ///
    /// The drawn area always stays inside the image: librashader uses the
    /// viewport as its scissor, and a scissor reaching outside draws nothing.
    pub fn framing(&self, extent: vk::Extent2D) -> (vk::Rect2D, vk::Rect2D) {
        let picture = Self::clamp_to(Self::region(self.rect, extent), extent);
        let base = Self::clamp_to(Self::region(self.display, extent), extent);

        // The drawn area: the preset and the picture grow together, never
        // past the screen (librashader uses the viewport as its scissor, and
        // a scissor reaching outside draws nothing).
        let [draw_scale_x, draw_scale_y] = self.display_scale;
        let (w, h) = (base.extent.width as f32, base.extent.height as f32);
        let (screen_w, screen_h) = (extent.width as f32, extent.height as f32);
        let draw_w = (w * draw_scale_x).clamp(1.0, screen_w);
        let draw_h = (h * draw_scale_y).clamp(1.0, screen_h);
        let centre = (base.offset.x as f32 + w / 2.0, base.offset.y as f32 + h / 2.0);
        let display = vk::Rect2D {
            offset: vk::Offset2D {
                x: (centre.0 - draw_w / 2.0).clamp(0.0, screen_w - draw_w).round() as i32,
                y: (centre.1 - draw_h / 2.0).clamp(0.0, screen_h - draw_h).round() as i32,
            },
            extent: vk::Extent2D { width: draw_w.round() as u32, height: draw_h.round() as u32 },
        };

        // The picture inside that area: reading a smaller region makes it
        // bigger on screen without the preset knowing. It still receives the
        // same number of pixels and draws into the same area, so scanlines
        // and mask keep their size.
        let [zoom_x, zoom_y] = self.source_scale;
        let (pw, ph) = (picture.extent.width as f32, picture.extent.height as f32);
        let read_w = (pw / zoom_x.max(0.01)).clamp(1.0, screen_w);
        let read_h = (ph / zoom_y.max(0.01)).clamp(1.0, screen_h);
        let picture_centre = (picture.offset.x as f32 + pw / 2.0, picture.offset.y as f32 + ph / 2.0);
        let picture = vk::Rect2D {
            offset: vk::Offset2D {
                x: (picture_centre.0 - read_w / 2.0).clamp(0.0, screen_w - read_w).round() as i32,
                y: (picture_centre.1 - read_h / 2.0).clamp(0.0, screen_h - read_h).round() as i32,
            },
            extent: vk::Extent2D { width: read_w.round() as u32, height: read_h.round() as u32 },
        };
        (picture, display)
    }

    /// Area of the swapchain the preset draws into.
    pub fn display_rect(&self, extent: vk::Extent2D) -> vk::Rect2D {
        self.framing(extent).1
    }

    /// Area of a `extent`-sized swapchain image that holds the picture.
    pub fn picture_rect(&self, extent: vk::Extent2D) -> vk::Rect2D {
        self.framing(extent).0
    }

    /// Keeps a rectangle inside the image: librashader's scissor rejects
    /// anything reaching outside, and nothing would be drawn at all.
    fn clamp_to(rect: vk::Rect2D, extent: vk::Extent2D) -> vk::Rect2D {
        let x = (rect.offset.x.max(0) as u32).min(extent.width.saturating_sub(1));
        let y = (rect.offset.y.max(0) as u32).min(extent.height.saturating_sub(1));
        vk::Rect2D {
            offset: vk::Offset2D { x: x as i32, y: y as i32 },
            extent: vk::Extent2D {
                width: rect.extent.width.min(extent.width - x).max(1),
                height: rect.extent.height.min(extent.height - y).max(1),
            },
        }
    }

    fn region(spec: SourceRect, extent: vk::Extent2D) -> vk::Rect2D {
        let full = vk::Rect2D { offset: vk::Offset2D::default(), extent };
        match spec {
            SourceRect::Full => full,
            SourceRect::Aspect(ratio) => {
                let (w, h) = (extent.width as f32, extent.height as f32);
                let (rw, rh) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
                let (rw, rh) = (rw.round().max(1.0) as u32, rh.round().max(1.0) as u32);
                vk::Rect2D {
                    offset: vk::Offset2D { x: ((extent.width - rw) / 2) as i32, y: ((extent.height - rh) / 2) as i32 },
                    extent: vk::Extent2D { width: rw, height: rh },
                }
            }
            // Clamped so the blit stays valid after a resize.
            SourceRect::Explicit(r) => Self::clamp_to(r, extent),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extent() {
        assert_eq!(parse_extent("320x240"), Some(vk::Extent2D { width: 320, height: 240 }));
        assert_eq!(parse_extent(" 640 X 480 "), Some(vk::Extent2D { width: 640, height: 480 }));
        assert_eq!(parse_extent("0x240"), None);
        assert_eq!(parse_extent("native"), None);
        use vkslang_ipc::SourceSize;
        assert_eq!(parse_source_size("native"), Some(SourceSize::Native));
        assert_eq!(parse_source_size("/2"), Some(SourceSize::Divide { by: 2.0 }));
        assert_eq!(parse_source_size("1/3"), Some(SourceSize::Divide { by: 3.0 }));
        assert_eq!(parse_source_size("50%"), Some(SourceSize::Divide { by: 2.0 }));
        assert_eq!(parse_source_size("320x240"), Some(SourceSize::Fixed { size: [320, 240] }));
        assert_eq!(parse_source_size("/0.5"), None);

        let src = Source { res: SourceSize::Divide { by: 3.0 }, ..Default::default() };
        assert_eq!(src.size_for(vk::Extent2D { width: 3840, height: 2160 }), vk::Extent2D { width: 1280, height: 720 });
    }

    #[test]
    fn rect() {
        assert_eq!(parse_rect("full"), Some(SourceRect::Full));
        assert_eq!(parse_rect("4:3"), Some(SourceRect::Aspect(4.0 / 3.0)));
        let screen = vk::Extent2D { width: 3840, height: 2160 };

        // Below 1: the drawn area shrinks, the picture stays whole.
        let small = Source { display: SourceRect::Aspect(4.0 / 3.0), display_scale: [0.5, 0.5], ..Default::default() };
        let (picture, display) = small.framing(screen);
        assert_eq!(display.extent, vk::Extent2D { width: 1440, height: 1080 });
        assert_eq!((display.offset.x, display.offset.y), (480 + 720, 540));
        assert_eq!(picture.extent, screen);

        // Above 1: the drawn area grows, never past the screen, and the
        // picture is left alone. Enlarging the picture is the source scale's
        // job, and the two must not be confused.
        let bigger = Source { display: SourceRect::Aspect(4.0 / 3.0), display_scale: [1.2, 2.0], ..Default::default() };
        let (picture, display) = bigger.framing(screen);
        assert_eq!(display.extent, vk::Extent2D { width: 3456, height: 2160 });
        assert_eq!(picture.extent, screen, "the drawn area moved, the picture did not");

        // Source scale reads a smaller region, so the picture fills more of
        // the same area: twice as tall means half the lines read. The preset
        // still draws into the same area with the same number of pixels.
        let taller = Source { source_scale: [1.0, 2.0], ..Default::default() };
        let (picture, display) = taller.framing(screen);
        assert_eq!(display.extent, screen);
        assert_eq!(picture.extent, vk::Extent2D { width: 3840, height: 1080 });
        assert_eq!(picture.offset, vk::Offset2D { x: 0, y: 540 }, "centred");

        let src = Source { rect: SourceRect::Aspect(4.0 / 3.0), ..Default::default() };
        let r = src.picture_rect(vk::Extent2D { width: 3840, height: 2160 });
        assert_eq!((r.offset.x, r.offset.y, r.extent.width, r.extent.height), (480, 0, 2880, 2160));
    }

    #[test]
    fn duplication_multiplies_the_source() {
        assert_eq!(parse_duplicate("2"), Some([2, 2]));
        assert_eq!(parse_duplicate("1,2"), Some([1, 2]));
        assert_eq!(parse_duplicate("0,2"), None);

        // A DOS 320x200 mode with doubled lines: the preset sees 400.
        let dos = Source {
            res: vkslang_ipc::SourceSize::Fixed { size: [320, 200] },
            duplicate: [1, 2],
            ..Default::default()
        };
        assert_eq!(dos.size_for(vk::Extent2D { width: 1920, height: 1080 }), vk::Extent2D { width: 320, height: 400 });
    }

    #[test]
    fn scales() {
        assert_eq!(parse_scale("1.5"), Some([1.5, 1.5]));
        assert_eq!(parse_scale("1.2,0.8"), Some([1.2, 0.8]));
        assert_eq!(parse_scale("2x1"), Some([2.0, 1.0]));
        assert_eq!(parse_scale("0"), None);
        assert_eq!(parse_scale("5,1"), None);

        // Widening a drawn area that already fills the screen changes
        // nothing, and never touches the picture.
        let wide = Source { display_scale: [1.5, 1.0], ..Default::default() };
        let screen = vk::Extent2D { width: 1000, height: 1000 };
        let (picture, display) = wide.framing(screen);
        assert_eq!(display.extent, screen, "already full width, cannot grow");
        assert_eq!(picture.extent, screen);

        // Source scale on one axis only: the picture is read narrower and so
        // appears wider, the drawn area is untouched.
        let stretched = Source { source_scale: [2.0, 1.0], ..Default::default() };
        let (picture, display) = stretched.framing(screen);
        assert_eq!(display.extent, screen);
        assert_eq!(picture.extent, vk::Extent2D { width: 500, height: 1000 });
    }

    #[test]
    fn hdr() {
        use vkslang_ipc::HdrMode;
        let kv = parse_file("brightness_nits = 400\nexpand_gamut = 9\nhdr_output = force\n");
        let hdr = parse_hdr(&kv, None);
        assert_eq!((hdr.brightness_nits, hdr.expand_gamut, hdr.mode), (400.0, 3, HdrMode::On));
        let hdr = parse_hdr(&HashMap::new(), None);
        assert_eq!((hdr.brightness_nits, hdr.expand_gamut, hdr.mode), (200.0, 0, HdrMode::Auto));
        // A key in the file wins over the profile, the rest comes from it.
        let profile = vkslang_ipc::HdrSettings { mode: HdrMode::On, peak_nits: 600.0, ..Default::default() };
        let hdr = parse_hdr(&parse_file("hdr_peak_nits = 1500\n"), Some(profile));
        assert_eq!((hdr.mode, hdr.peak_nits), (HdrMode::On, 1500.0));
        // Peak never below paper white.
        let hdr = sanitize_hdr(vkslang_ipc::HdrSettings { brightness_nits: 300.0, peak_nits: 150.0, ..profile });
        assert!(hdr.peak_nits > hdr.brightness_nits);
    }

    /// The sample installed for new users must not set anything: whatever it
    /// sets applies to every process, gamescope included.
    #[test]
    fn sample_config_is_neutral() {
        let kv = parse_file(include_str!("../../../config/vkSlang.conf"));
        assert!(kv.is_empty(), "the sample sets {:?}", kv.keys().collect::<Vec<_>>());
    }

    #[test]
    fn file() {
        let kv = parse_file("preset = /a/b.slangp # comment\n# x = y\nparam.GAMMA=2.4\n");
        assert_eq!(kv["preset"], "/a/b.slangp");
        assert_eq!(kv["param.GAMMA"], "2.4");
        assert!(!kv.contains_key("x"));
    }
}
