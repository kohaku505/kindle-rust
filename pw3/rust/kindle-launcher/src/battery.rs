//! Read the Paperwhite 3 battery/charger sysfs nodes used by this platform.
//!
//! The UI keeps showing a last-known value if a transient read fails; this
//! module only reports what the kernel exposes and never fabricates a level.

use std::fs;

/// PW3 (wario) nodes, followed by compatible Kindle power-supply aliases.
const CAPACITY_PATHS: &[&str] = &[
    "/sys/devices/system/wario_battery/wario_battery0/battery_capacity",
    "/sys/class/power_supply/wario_battery/capacity",
    "/sys/class/power_supply/max77696-battery/capacity",
    "/sys/class/power_supply/max77796-battery/capacity",
    "/sys/class/power_supply/bd71827_bat/capacity",
];

/// PW3's charger driver uses a boolean `charging` node.
const CHARGING_PATHS: &[&str] = &[
    "/sys/devices/system/wario_charger/wario_charger0/charging",
    "/sys/class/power_supply/wario_charger/charging",
    "/sys/class/power_supply/max77696-charger/charging",
    "/sys/class/power_supply/max77796-charger/charging",
    "/sys/class/power_supply/bd71827_bat/charging",
];

/// Optional standard power-supply status nodes. These can distinguish
/// `Full` from `Discharging` when the charger driver exposes them.
const STATUS_PATHS: &[&str] = &[
    "/sys/devices/system/wario_charger/wario_charger0/status",
    "/sys/class/power_supply/wario_charger/status",
    "/sys/class/power_supply/max77696-battery/status",
    "/sys/class/power_supply/max77796-charger/status",
    "/sys/class/power_supply/bd71827_bat/status",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeState {
    Charging,
    Full,
    NotCharging,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryStatus {
    pub percent: Option<u8>,
    pub charge: ChargeState,
}

impl BatteryStatus {
    /// Compact single-line status for the shelf header's top-right corner.
    pub fn label(&self) -> String {
        let level = self
            .percent
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "--".to_string());
        let charge = match self.charge {
            ChargeState::Charging => "充电中",
            ChargeState::Full => "已充满",
            ChargeState::NotCharging => "未充电",
            ChargeState::Unknown => "状态未知",
        };
        format!("电量 {level} · {charge}")
    }
}

fn parse_percent(raw: &str) -> Option<u8> {
    let value: i32 = raw.trim().trim_end_matches('%').parse().ok()?;
    (value >= 0).then_some(value.min(100) as u8)
}

fn parse_charge(raw: &str) -> ChargeState {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "charging" | "charge" => ChargeState::Charging,
        "full" | "charged" => ChargeState::Full,
        "0" | "false" | "no" | "discharging" | "not charging" | "not-charging" => {
            ChargeState::NotCharging
        }
        _ => ChargeState::Unknown,
    }
}

fn read_first_percent() -> Option<u8> {
    CAPACITY_PATHS
        .iter()
        .find_map(|path| fs::read_to_string(path).ok().and_then(|raw| parse_percent(&raw)))
}

fn read_charge_state() -> ChargeState {
    // The PW3 boolean node is authoritative when present.
    for path in CHARGING_PATHS {
        if let Ok(raw) = fs::read_to_string(path) {
            match parse_charge(&raw) {
                ChargeState::Unknown => {}
                state => return state,
            }
        }
    }
    for path in STATUS_PATHS {
        if let Ok(raw) = fs::read_to_string(path) {
            match parse_charge(&raw) {
                ChargeState::Unknown => {}
                state => return state,
            }
        }
    }
    ChargeState::Unknown
}

pub fn read_status() -> BatteryStatus {
    let percent = read_first_percent();
    let mut charge = read_charge_state();
    // Some charger drivers keep reporting `charging=1` at full capacity; only
    // an explicit Full status above yields Full, other drivers may stop at 100.
    if charge == ChargeState::Unknown && percent == Some(100) {
        charge = ChargeState::NotCharging;
    }
    BatteryStatus { percent, charge }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pw3_levels_and_clamps_to_supported_range() {
        assert_eq!(parse_percent("0\n"), Some(0));
        assert_eq!(parse_percent("87\n"), Some(87));
        assert_eq!(parse_percent("100%"), Some(100));
        assert_eq!(parse_percent("147"), Some(100));
        assert_eq!(parse_percent("-1"), None);
        assert_eq!(parse_percent("garbage"), None);
    }

    #[test]
    fn parses_boolean_and_named_charger_states() {
        assert_eq!(parse_charge("1\n"), ChargeState::Charging);
        assert_eq!(parse_charge("Charging"), ChargeState::Charging);
        assert_eq!(parse_charge("Full"), ChargeState::Full);
        assert_eq!(parse_charge("0\n"), ChargeState::NotCharging);
        assert_eq!(parse_charge("Discharging"), ChargeState::NotCharging);
        assert_eq!(parse_charge("?"), ChargeState::Unknown);
    }

    #[test]
    fn labels_show_both_level_and_charging_status() {
        assert_eq!(
            BatteryStatus { percent: Some(82), charge: ChargeState::Charging }.label(),
            "电量 82% · 充电中"
        );
        assert_eq!(
            BatteryStatus { percent: Some(100), charge: ChargeState::Full }.label(),
            "电量 100% · 已充满"
        );
        assert_eq!(
            BatteryStatus { percent: Some(64), charge: ChargeState::NotCharging }.label(),
            "电量 64% · 未充电"
        );
        assert_eq!(
            BatteryStatus { percent: None, charge: ChargeState::Unknown }.label(),
            "电量 -- · 状态未知"
        );
    }
}
