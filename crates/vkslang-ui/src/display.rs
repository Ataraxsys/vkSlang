//! Refresh rate of the display, for automatic subframes.
//!
//! The layer cannot see it (Vulkan does not tell), so the panel asks the
//! desktop: kscreen-doctor on KDE, xrandr elsewhere. The fastest active
//! output wins: that is where a game is worth running at the display rate.

use std::process::Command;

pub fn detect_hz() -> Option<f32> {
    kscreen().or_else(xrandr).filter(|hz| *hz > 1.0)
}

fn kscreen() -> Option<f32> {
    let out = Command::new("kscreen-doctor").arg("-j").output().ok()?;
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    json["outputs"]
        .as_array()?
        .iter()
        .filter(|o| o["enabled"].as_bool() == Some(true))
        .filter_map(|o| {
            let current = &o["currentModeId"];
            o["modes"].as_array()?.iter().find(|m| &m["id"] == current)?["refreshRate"].as_f64()
        })
        .map(|hz| hz as f32)
        .reduce(f32::max)
}

/// The rate marked `*` (current) in `xrandr`'s mode lines.
fn xrandr() -> Option<f32> {
    let out = Command::new("xrandr").output().ok()?;
    parse_xrandr(&String::from_utf8_lossy(&out.stdout))
}

fn parse_xrandr(text: &str) -> Option<f32> {
    text.lines()
        .filter(|l| l.starts_with(' '))
        .flat_map(|l| l.split_whitespace().skip(1))
        .filter(|w| w.contains('*'))
        .filter_map(|w| w.trim_end_matches(['*', '+']).parse::<f32>().ok())
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    #[test]
    fn xrandr_current_mode() {
        let text = "DP-1 connected primary 3840x2160+0+0\n   3840x2160    240.02*+ 144.00   60.00  \n   1920x1080    60.00  \n";
        assert_eq!(super::parse_xrandr(text), Some(240.02));
    }
}
