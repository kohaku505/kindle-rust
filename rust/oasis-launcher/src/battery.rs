//! Oasis 1 dual-battery status from stock powerd LIPC.
//!
//! Hardware probe (2026-12-23) showed:
//! - `battStateInfo` JSON is the authoritative source for both batteries:
//!   `{"battInfo":[{"type":"PRIMARY","cap":95,"charging":false},
//!    {"type":"SECONDARY","docked":true,"cap":96,"charging":false}],
//!    "state":"DOCKED","aggr_batt":89,"boost":0,"usb":false}`
//! - `battLevel` returns the PRIMARY battery only.
//! - The raw `max77696-battery/capacity` node reported 42 while powerd reported
//!   primary 95, so that sysfs field is deliberately not used for UI percent.
//!
//! If LIPC is temporarily unavailable the UI shows unknown/-- rather than a
//! fabricated value. No battery value is cached or guessed here.

use std::process::Command;

const POWERD_SERVICE: &str = "com.lab126.powerd";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeState {
    Charging,
    Full,
    NotCharging,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecondaryBattery {
    pub percent: Option<u8>,
    pub docked: bool,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatteryStatus {
    /// PRIMARY battery capacity from powerd (not an average of both cells).
    pub percent: Option<u8>,
    pub charge: ChargeState,
    pub primary_charging: bool,
    pub secondary: Option<SecondaryBattery>,
    /// powerd's own aggregate field, retained for logs. Its exact algorithm is
    /// not assumed by the UI.
    pub aggregate: Option<u8>,
    pub state: String,
    pub usb: bool,
}

fn charge_label(charge: ChargeState) -> &'static str {
    match charge {
        ChargeState::Charging => "充电中",
        ChargeState::Full => "已充满",
        ChargeState::NotCharging => "未充电",
        ChargeState::Unknown => "状态未知",
    }
}

fn cap_text(cap: Option<u8>) -> String {
    cap.map(|v| format!("{v}%"))
        .unwrap_or_else(|| "--".to_string())
}

impl BatteryStatus {
    /// Compact shelf-header label. The main battery and charging-cover battery
    /// are always named separately; `battLevel` is never presented as a total.
    pub fn label(&self) -> String {
        let primary = cap_text(self.percent);
        if let Some(sec) = self.secondary {
            if sec.docked {
                let secondary = cap_text(sec.percent);
                let power = if self.primary_charging && sec.charging {
                    "都在充电"
                } else if self.primary_charging {
                    "主充电"
                } else if sec.charging {
                    "套充电"
                } else {
                    "未充电"
                };
                format!("主{primary} 副{secondary} {power}")
            } else {
                format!("主{primary} · 保护套未接")
            }
        } else {
            format!("主{primary} · {}", charge_label(self.charge))
        }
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

fn value_cap(v: &serde_json::Value) -> Option<u8> {
    v.as_u64().map(|n| n.min(100) as u8)
}

/// Pure parser for `battStateInfo`; unit-tested without hardware.
fn parse_batt_state_info(raw: &str) -> Option<BatteryStatus> {
    let root: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let infos = root.get("battInfo")?.as_array()?;
    let mut primary_cap: Option<Option<u8>> = None;
    let mut primary_charging = false;
    let mut secondary = None;

    for item in infos {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let cap = item.get("cap").and_then(value_cap);
        let charging = item.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
        match kind {
            "PRIMARY" => {
                primary_cap = Some(cap);
                primary_charging = charging;
            }
            "SECONDARY" => {
                secondary = Some(SecondaryBattery {
                    percent: cap,
                    docked: item.get("docked").and_then(|v| v.as_bool()).unwrap_or(false),
                    charging,
                });
            }
            _ => {}
        }
    }

    let percent = primary_cap?;
    let aggregate = root.get("aggr_batt").and_then(value_cap);
    let state = root
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN")
        .to_string();
    let usb = root.get("usb").and_then(|v| v.as_bool()).unwrap_or(false);
    Some(BatteryStatus {
        percent,
        charge: if primary_charging {
            ChargeState::Charging
        } else {
            ChargeState::NotCharging
        },
        primary_charging,
        secondary,
        aggregate,
        state,
        usb,
    })
}

pub fn read_status() -> BatteryStatus {
    let raw_state = lipc_get("battStateInfo");
    if let Some(raw) = raw_state.as_deref() {
        eprintln!("kindle-launcher: battery raw battStateInfo={raw}");
    }
    if let Some(status) = raw_state.as_deref().and_then(parse_batt_state_info) {
        return status;
    }

    // Fallback: powerd still exposes the primary capacity independently.
    let percent = lipc_get("battLevel").and_then(|raw| parse_percent(&raw));
    let primary_charging = lipc_get("isCharging")
        .map(|raw| parse_charge(&raw) == ChargeState::Charging)
        .unwrap_or(false);
    let charge = if percent.is_some() {
        if primary_charging {
            ChargeState::Charging
        } else {
            ChargeState::NotCharging
        }
    } else {
        ChargeState::Unknown
    };
    BatteryStatus {
        percent,
        charge,
        primary_charging,
        secondary: None,
        aggregate: None,
        state: "UNKNOWN".to_string(),
        usb: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OASIS_DOCKED: &str = r#"{"battInfo":[{"type":"PRIMARY","cap":95,"charging":false},{"type":"SECONDARY","docked":true,"cap":96,"charging":false}],"state":"DOCKED","aggr_batt":89,"boost":0,"usb":false}"#;

    #[test]
    fn parses_observed_oasis_dual_battery_without_merging_levels() {
        let s = parse_batt_state_info(OASIS_DOCKED).unwrap();
        assert_eq!(s.percent, Some(95));
        assert_eq!(s.primary_charging, false);
        let sec = s.secondary.unwrap();
        assert_eq!(sec.percent, Some(96));
        assert!(sec.docked);
        assert!(!sec.charging);
        assert_eq!(s.aggregate, Some(89));
        assert_eq!(s.state, "DOCKED");
        assert!(!s.usb);
        assert_eq!(s.label(), "主95% 副96% 未充电");
    }

    #[test]
    fn labels_primary_and_secondary_charging_separately() {
        let raw = r#"{"battInfo":[{"type":"PRIMARY","cap":81,"charging":true},{"type":"SECONDARY","docked":true,"cap":72,"charging":false}],"state":"DOCKED","aggr_batt":76,"boost":0,"usb":true}"#;
        let s = parse_batt_state_info(raw).unwrap();
        assert_eq!(s.label(), "主81% 副72% 主充电");
        assert_eq!(s.charge, ChargeState::Charging);
    }

    #[test]
    fn undocked_cover_is_not_mixed_with_primary() {
        let raw = r#"{"battInfo":[{"type":"PRIMARY","cap":64,"charging":false},{"type":"SECONDARY","docked":false,"cap":12,"charging":false}],"state":"UNDOCKED","aggr_batt":64,"usb":false}"#;
        let s = parse_batt_state_info(raw).unwrap();
        assert_eq!(s.label(), "主64% · 保护套未接");
    }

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
    fn invalid_json_falls_back_without_fabricating_percent() {
        assert!(parse_batt_state_info("not json").is_none());
        let unknown = BatteryStatus {
            percent: None,
            charge: ChargeState::Unknown,
            primary_charging: false,
            secondary: None,
            aggregate: None,
            state: "UNKNOWN".to_string(),
            usb: false,
        };
        assert_eq!(unknown.label(), "主--% · 状态未知");
    }
}
