//! Passive Oasis hardware page-key input (gpiokey: KEY_PAGEUP / KEY_PAGEDOWN).
//!
//! This is a separate evdev node from touch and the power key. It is opened
//! without EVIOCGRAB so stock services still see the same key events.

use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Mutex, OnceLock};

#[repr(C)]
struct InputEvent {
    timestamp_seconds: u32,
    timestamp_microseconds: u32,
    kind: u16,
    code: u16,
    value: i32,
}

const EV_KEY: u16 = 1;
const KEY_PAGEUP: u16 = 104;
const KEY_PAGEDOWN: u16 = 109;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKey {
    Previous,
    Next,
}

/// Shared settings file read by both the launcher and reader processes.
pub const PAGEKEYS_CONFIG_FILE: &str =
    "/mnt/us/kindle-oasis/launcher/config/page-keys.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKeyMode {
    /// Default hand-feel for that screen orientation (matches hardware-verified legacy mapping).
    Standard,
    /// Swap the two physical keys relative to Standard for that orientation.
    Swapped,
    /// Physical page keys do nothing in that orientation.
    Off,
}

impl PageKeyMode {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Swapped,
            2 => Self::Off,
            _ => Self::Standard,
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Standard => 0,
            Self::Swapped => 1,
            Self::Off => 2,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "standard" | "default" | "0" => Some(Self::Standard),
            "swap" | "swapped" | "invert" | "1" => Some(Self::Swapped),
            "off" | "ignore" | "disabled" | "2" => Some(Self::Off),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Swapped => "swapped",
            Self::Off => "off",
        }
    }
}

/// Four independent orientation modes. Index 0/1/2/3 corresponds to displayed rotation 0/90/180/270.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageKeyConfig {
    pub modes: [PageKeyMode; 4],
    /// Whether the launcher shelf also pages with the physical keys.
    pub shelf_enabled: bool,
}

impl Default for PageKeyConfig {
    fn default() -> Self {
        Self {
            modes: [PageKeyMode::Standard; 4],
            shelf_enabled: true,
        }
    }
}

impl PageKeyConfig {
    fn rotation_index(rotation: u32) -> usize {
        match rotation % 360 {
            90 => 1,
            180 => 2,
            270 => 3,
            _ => 0,
        }
    }

    pub fn mode_for_rotation(&self, rotation: u32) -> PageKeyMode {
        self.modes[Self::rotation_index(rotation)]
    }

    pub fn set_mode_for_rotation(&mut self, rotation: u32, mode: PageKeyMode) {
        self.modes[Self::rotation_index(rotation)] = mode;
    }
}

static PAGEKEY_CONFIG: OnceLock<Mutex<PageKeyConfig>> = OnceLock::new();

fn config_cell() -> &'static Mutex<PageKeyConfig> {
    PAGEKEY_CONFIG.get_or_init(|| Mutex::new(load_page_key_config_from_disk()))
}

pub fn parse_page_key_config(text: &str) -> PageKeyConfig {
    let mut cfg = PageKeyConfig::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "rot0" => {
                if let Some(mode) = PageKeyMode::parse(value) {
                    cfg.modes[0] = mode;
                }
            }
            "rot90" => {
                if let Some(mode) = PageKeyMode::parse(value) {
                    cfg.modes[1] = mode;
                }
            }
            "rot180" => {
                if let Some(mode) = PageKeyMode::parse(value) {
                    cfg.modes[2] = mode;
                }
            }
            "rot270" => {
                if let Some(mode) = PageKeyMode::parse(value) {
                    cfg.modes[3] = mode;
                }
            }
            "shelf" => {
                cfg.shelf_enabled = matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "on" | "yes"
                );
            }
            _ => {}
        }
    }
    cfg
}

pub fn format_page_key_config(cfg: &PageKeyConfig) -> String {
    format!(
        "# Rust shelf physical page keys (standard / swapped / off)\nrot0={}\nrot90={}\nrot180={}\nrot270={}\nshelf={}\n",
        cfg.modes[0].as_str(),
        cfg.modes[1].as_str(),
        cfg.modes[2].as_str(),
        cfg.modes[3].as_str(),
        if cfg.shelf_enabled { 1 } else { 0 },
    )
}

pub fn load_page_key_config_from_disk() -> PageKeyConfig {
    std::fs::read_to_string(PAGEKEYS_CONFIG_FILE)
        .map(|text| parse_page_key_config(&text))
        .unwrap_or_default()
}

/// Reload from disk into the process-wide cache; called once during backend install.
pub(crate) fn reload_page_key_config() {
    let loaded = load_page_key_config_from_disk();
    *config_cell().lock().unwrap_or_else(|e| e.into_inner()) = loaded;
}

pub fn page_key_config_snapshot() -> PageKeyConfig {
    *config_cell().lock().unwrap_or_else(|e| e.into_inner())
}

/// Persist and apply immediately inside the current process.
pub fn set_page_key_config(cfg: PageKeyConfig) -> std::io::Result<()> {
    if let Some(parent) = std::path::Path::new(PAGEKEYS_CONFIG_FILE).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(PAGEKEYS_CONFIG_FILE, format_page_key_config(&cfg))?;
    *config_cell().lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(())
}

fn flip(key: PageKey) -> PageKey {
    match key {
        PageKey::Next => PageKey::Previous,
        PageKey::Previous => PageKey::Next,
    }
}

/// `raw` is the un-oriented physical reading: KEY_PAGEUP(104) -> Next (key A),
/// KEY_PAGEDOWN(109) -> Previous (key B). `rotation` is the currently applied/displayed
/// orientation. Standard preserves the legacy, hardware-checked hand-feel: 0/270 keep raw,
/// 90/180 swap. Swapped flips that result; Off drops the event.
pub fn map_page_key(raw: PageKey, rotation: u32, cfg: &PageKeyConfig) -> Option<PageKey> {
    let idx = PageKeyConfig::rotation_index(rotation);
    let standard = if idx == 1 || idx == 2 { flip(raw) } else { raw };
    match cfg.modes[idx] {
        PageKeyMode::Standard => Some(standard),
        PageKeyMode::Swapped => Some(flip(standard)),
        PageKeyMode::Off => None,
    }
}

pub(crate) struct PageKeys {
    file: std::fs::File,
    pub(crate) path: String,
}

impl PageKeys {
    /// Find an evdev node advertising both KEY_PAGEUP and KEY_PAGEDOWN.
    pub(crate) fn open() -> Option<Self> {
        for n in 0..16 {
            let path = format!("/dev/input/event{n}");
            let file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
                .ok()?;
            let mut key_bits = [0u8; 16];
            // EVIOCGBIT(EV_KEY, len), same layout used by powerkey.rs.
            let request: libc::c_ulong = (2 << 30)
                | ((key_bits.len() as libc::c_ulong) << 16)
                | ((b'E' as libc::c_ulong) << 8)
                | (0x20 + EV_KEY as libc::c_ulong);
            let ret = unsafe { libc::ioctl(file.as_raw_fd(), request as _, key_bits.as_mut_ptr()) };
            if ret < 0 {
                continue;
            }
            let has_pageup = key_bits[KEY_PAGEUP as usize / 8] & (1 << (KEY_PAGEUP % 8)) != 0;
            let has_pagedown =
                key_bits[KEY_PAGEDOWN as usize / 8] & (1 << (KEY_PAGEDOWN % 8)) != 0;
            if has_pageup && has_pagedown {
                eprintln!(
                    "[oasis-pagekeys] passive listener (no grab): {path} KEY_PAGEUP+KEY_PAGEDOWN"
                );
                return Some(Self { file, path });
            }
        }
        eprintln!("[oasis-pagekeys] gpiokey device advertising KEY_PAGEUP+KEY_PAGEDOWN not found");
        None
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.file.as_raw_fd()
    }

    pub(crate) fn poll_pressed(&self) -> Vec<PageKey> {
        let mut pressed = Vec::new();
        loop {
            let mut event = InputEvent {
                timestamp_seconds: 0,
                timestamp_microseconds: 0,
                kind: 0,
                code: 0,
                value: 0,
            };
            let n = unsafe {
                libc::read(
                    self.fd(),
                    &mut event as *mut InputEvent as *mut libc::c_void,
                    std::mem::size_of::<InputEvent>(),
                )
            };
            if n <= 0 {
                break;
            }
            if event.kind == EV_KEY {
                eprintln!(
                    "[oasis-pagekeys] raw code={} value={}",
                    event.code, event.value
                );
                if event.value == 1 {
                    match event.code {
                        // Oasis 1 physical layout is inverted relative to the
                        // legacy Linux key names: the UPPER right-edge button
                        // reports KEY_PAGEUP but advances (next page); the LOWER
                        // button reports KEY_PAGEDOWN and goes back. Confirmed
                        // on hardware from raw code 104/109 + observed page turns.
                        KEY_PAGEUP => pressed.push(PageKey::Next),
                        KEY_PAGEDOWN => pressed.push(PageKey::Previous),
                        _ => {}
                    }
                }
            }
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_preserves_hardware_verified_orientation_mapping() {
        let cfg = PageKeyConfig::default();
        for (rot, a_standard, b_standard) in [
            (0u32, PageKey::Next, PageKey::Previous),
            (90, PageKey::Previous, PageKey::Next),
            (180, PageKey::Previous, PageKey::Next),
            (270, PageKey::Next, PageKey::Previous),
        ] {
            assert_eq!(map_page_key(PageKey::Next, rot, &cfg), Some(a_standard));
            assert_eq!(map_page_key(PageKey::Previous, rot, &cfg), Some(b_standard));
        }
    }

    #[test]
    fn swapped_and_off_are_independent_per_orientation() {
        let mut cfg = PageKeyConfig::default();
        cfg.set_mode_for_rotation(90, PageKeyMode::Swapped);
        cfg.set_mode_for_rotation(180, PageKeyMode::Off);
        // 90 was already swapped by default, so Swapped flips it back to raw.
        assert_eq!(map_page_key(PageKey::Next, 90, &cfg), Some(PageKey::Next));
        assert_eq!(map_page_key(PageKey::Previous, 90, &cfg), Some(PageKey::Previous));
        assert_eq!(map_page_key(PageKey::Next, 180, &cfg), None);
        assert_eq!(map_page_key(PageKey::Previous, 180, &cfg), None);
        // Other orientations stay Standard.
        assert_eq!(map_page_key(PageKey::Next, 0, &cfg), Some(PageKey::Next));
        assert_eq!(map_page_key(PageKey::Previous, 270, &cfg), Some(PageKey::Previous));
    }

    #[test]
    fn config_round_trip() {
        let mut cfg = PageKeyConfig::default();
        cfg.modes = [
            PageKeyMode::Swapped,
            PageKeyMode::Off,
            PageKeyMode::Standard,
            PageKeyMode::Swapped,
        ];
        cfg.shelf_enabled = false;
        let text = format_page_key_config(&cfg);
        assert_eq!(parse_page_key_config(&text), cfg);
        assert!(!parse_page_key_config(&text).shelf_enabled);
    }
}
