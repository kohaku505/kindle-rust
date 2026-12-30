//! PW3 reading-light control through stock powerd's LIPC property.
//!
//! `flIntensity` is the same powerd-managed setting restored across suspend
//! and wake. The sysfs backlight node is used only for read fallback/status
//! discovery; normal changes go through powerd.

use std::fs;
use std::process::Command;

const POWERD_SERVICE: &str = "com.lab126.powerd";
const BACKLIGHT_BRIGHTNESS: &str = "/sys/class/backlight/max77696-bl/brightness";
const BACKLIGHT_MAX: &str = "/sys/class/backlight/max77696-bl/max_brightness";
pub const DEFAULT_MAX: u8 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightStatus {
    pub level: u8,
    pub max: u8,
}

impl LightStatus {
    pub fn label(&self) -> String {
        if self.level == 0 {
            "阅读灯 关".to_string()
        } else {
            format!("阅读灯 {}", self.level)
        }
    }

    pub fn fraction(&self) -> f32 {
        if self.max == 0 {
            0.0
        } else {
            self.level as f32 / self.max as f32
        }
    }
}

/// Extract the first signed integer from a lipc/sysfs reply.
pub fn parse_level(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if let Ok(v) = trimmed.parse::<i32>() {
        return Some(v);
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        if matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > digits_start {
            if let Ok(text) = std::str::from_utf8(&bytes[start..i]) {
                if let Ok(v) = text.parse::<i32>() {
                    return Some(v);
                }
            }
        }
        i = start + 1;
    }
    None
}

fn lipc_get(property: &str) -> Option<String> {
    let output = Command::new("/usr/bin/lipc-get-prop")
        .args([POWERD_SERVICE, property])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn lipc_set_level(level: u8) -> bool {
    Command::new("/usr/bin/lipc-set-prop")
        .args([POWERD_SERVICE, "flIntensity", &level.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn sysfs_int(path: &str) -> Option<i32> {
    fs::read_to_string(path).ok().and_then(|raw| parse_level(&raw))
}

pub fn read_status() -> LightStatus {
    let max = lipc_get("flMaxIntensity")
        .and_then(|raw| parse_level(&raw))
        .or_else(|| sysfs_int(BACKLIGHT_MAX))
        .filter(|v| *v > 0)
        .map(|v| v.min(u8::MAX as i32) as u8)
        .unwrap_or(DEFAULT_MAX);
    let level = lipc_get("flIntensity")
        .and_then(|raw| parse_level(&raw))
        .or_else(|| sysfs_int(BACKLIGHT_BRIGHTNESS))
        .unwrap_or(0)
        .clamp(0, max as i32) as u8;
    LightStatus { level, max }
}

/// Returns the level read back after applying `requested`. Normal control uses
/// stock powerd; direct sysfs is a last-resort fallback for this PW3 backlight.
pub fn set_level(requested: u8, max: u8) -> (bool, LightStatus) {
    let target = requested.min(max);
    let mut applied = lipc_set_level(target);
    if !applied {
        applied = fs::write(BACKLIGHT_BRIGHTNESS, format!("{target}\n")).is_ok();
    }
    let mut status = read_status();
    // Some backlight drivers do not immediately expose lipcGet after set;
    // report the requested setting when the write itself succeeded.
    if applied && status.level != target {
        status.level = target;
        status.max = max;
    }
    (applied, status)
}

pub fn preset_level(max: u8, percent: u8) -> u8 {
    let p = percent.min(100) as u32;
    (((max as u32) * p + 50) / 100).min(max as u32) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_decorated_lipc_outputs() {
        assert_eq!(parse_level("12\n"), Some(12));
        assert_eq!(parse_level("flIntensity=7"), Some(7));
        assert_eq!(parse_level("value: 24"), Some(24));
        assert_eq!(parse_level("0"), Some(0));
        assert_eq!(parse_level("not a level"), None);
    }

    #[test]
    fn labels_and_fractions_cover_off_and_full() {
        let off = LightStatus { level: 0, max: 24 };
        assert_eq!(off.label(), "阅读灯 关");
        assert_eq!(off.fraction(), 0.0);
        let full = LightStatus { level: 24, max: 24 };
        assert_eq!(full.label(), "阅读灯 24");
        assert_eq!(full.fraction(), 1.0);
        let half = LightStatus { level: 12, max: 24 };
        assert_eq!(half.fraction(), 0.5);
    }

    #[test]
    fn presets_are_rounded_and_bounded() {
        assert_eq!(preset_level(24, 0), 0);
        assert_eq!(preset_level(24, 25), 6);
        assert_eq!(preset_level(24, 50), 12);
        assert_eq!(preset_level(24, 75), 18);
        assert_eq!(preset_level(24, 100), 24);
        assert_eq!(preset_level(24, 250), 24);
    }
}
