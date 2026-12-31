use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

const SERVICE: &str = "com.lab126.wifid";
const CMD_SERVICE: &str = "com.lab126.cmd";
static WIFI_STATUS_DIAG_LOGGED: AtomicBool = AtomicBool::new(false);
static WIFI_SCAN_DIAG_LOGGED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WifiStatus {
    pub enabled: bool,
    pub state: String,
    pub scan_state: String,
    pub ssid: String,
    pub ip: String,
    pub signal_level: i32,
    pub signal_text: String,
}

impl WifiStatus {
    pub fn connected(&self) -> bool {
        let s = self.state.to_ascii_uppercase();
        self.enabled && (s == "CONNECTED" || s == "CONNECTED_LOCAL" || s.contains("CONNECTED"))
    }

    pub fn busy(&self) -> bool {
        let s = self.state.to_ascii_uppercase();
        !self.connected()
            && (s.contains("CONNECT") || s.contains("ASSOC") || s.contains("SCAN") || s.contains("DHCP"))
    }

    pub fn state_label(&self) -> String {
        if !self.enabled {
            "已关闭".to_string()
        } else if self.connected() {
            "已连接".to_string()
        } else if self.busy() {
            "连接中…".to_string()
        } else {
            "未连接".to_string()
        }
    }

    pub fn bar_text(&self) -> String {
        if !self.enabled {
            "WiFi 关".to_string()
        } else if self.connected() {
            "WiFi 已连接".to_string()
        } else if self.busy() {
            "WiFi 连接中".to_string()
        } else {
            "WiFi 未连接".to_string()
        }
    }

    pub fn detail(&self) -> String {
        if !self.enabled {
            "打开 WiFi 后可扫描和管理附近网络".to_string()
        } else if self.connected() {
            let mut parts = Vec::new();
            if !self.signal_text.is_empty() {
                parts.push(format!("信号{}", self.signal_text));
            }
            if !self.ip.is_empty() {
                parts.push(format!("IP {}", self.ip));
            }
            if parts.is_empty() {
                "已连接".to_string()
            } else {
                parts.join(" · ")
            }
        } else if self.busy() {
            "正在连接或扫描，请稍候…".to_string()
        } else {
            "未连接 · 点下方网络可连接".to_string()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub detail: String,
    pub signal: i32,
    pub connected: bool,
    pub saved: bool,
    pub secured: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiSnapshot {
    pub status: WifiStatus,
    pub networks: Vec<WifiNetwork>,
    pub total: usize,
}

fn run_lipc_get_from(service: &str, prop: &str) -> Option<String> {
    let out = Command::new("/usr/bin/lipc-get-prop")
        .args([service, prop])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn run_lipc_get(prop: &str) -> Option<String> {
    run_lipc_get_from(SERVICE, prop)
}

fn run_lipc_set(prop: &str, value: &str) -> bool {
    Command::new("/usr/bin/lipc-set-prop")
        .args([SERVICE, prop, value])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `lipc-hash-prop` reads a Lua-style hash request on stdin and writes a hash.
/// It is used for read-only `profileData`/`scanList` lookups and `createProfile`.
fn run_lipc_hash(prop: &str, input: &str) -> Option<String> {
    let mut child = Command::new("/usr/bin/lipc-hash-prop")
        .args([SERVICE, prop])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    out.status.success().then_some(text)
}

fn unescape_hash_value(s: &str) -> String {
    let mut out = String::new();
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            out.push(ch);
        }
    }
    if escaped {
        out.push('\\');
    }
    out
}

/// Tolerant parser for wifid's Lua-ish hash replies: `{key="value", n=2, ...}`.
fn parse_hash_fields(text: &str) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let key_start = i;
            while i < bytes.len() {
                let d = bytes[i] as char;
                if d.is_ascii_alphanumeric() || d == '_' || d == '-' {
                    i += 1;
                } else {
                    break;
                }
            }
            let key = &text[key_start..i];
            let mut j = i;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    j += 1;
                    let value_start = j;
                    let mut escaped = false;
                    while j < bytes.len() {
                        let d = bytes[j] as char;
                        if escaped {
                            escaped = false;
                        } else if d == '\\' {
                            escaped = true;
                        } else if d == '"' {
                            break;
                        }
                        j += 1;
                    }
                    let value = unescape_hash_value(&text[value_start..j.min(bytes.len())]);
                    fields.push((key.to_string(), value));
                    i = (j + 1).min(bytes.len());
                    continue;
                } else {
                    let value_start = j;
                    while j < bytes.len() {
                        let d = bytes[j] as char;
                        if d == ',' || d == '}' || d.is_whitespace() {
                            break;
                        }
                        j += 1;
                    }
                    fields.push((key.to_string(), text[value_start..j].to_string()));
                    i = j;
                    continue;
                }
            }
        } else {
            i += 1;
        }
    }
    fields
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn truthy(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("yes" | "true" | "1" | "on")
    )
}

fn parse_essid(raw: &str) -> String {
    let fields = parse_hash_fields(raw);
    if let Some(value) = field(&fields, "essid") {
        return value.to_string();
    }
    raw.trim().trim_matches('"').to_string()
}

fn parse_signal(raw: Option<&str>) -> (i32, String) {
    let Some(raw) = raw else {
        return (0, String::new());
    };
    let mut parts = raw.split('/');
    let cur: f32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0.0);
    let max: f32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0.0);
    let ratio = if max > 0.0 { (cur / max).clamp(0.0, 1.0) } else { (cur / 5.0).clamp(0.0, 1.0) };
    let level = if cur <= 0.0 { 0 } else { ((ratio * 4.0).ceil() as i32).clamp(1, 4) };
    let text = if level >= 4 {
        "强".to_string()
    } else if level >= 2 {
        "中".to_string()
    } else if level == 1 {
        "弱".to_string()
    } else {
        String::new()
    };
    (level, text)
}

/// `711` is wifid's human-readable diagnostic string. It is a read-only fallback for
/// the connected SSID and IPv4 address when the dedicated properties are unavailable
/// or returned as a hasharray. It never contains a password.
fn parse_711(raw: &str) -> (String, String) {
    let mut ssid = String::new();
    let mut ip = String::new();
    if let Some(pos) = raw.find("AP:") {
        let rest = raw[pos + 3..].trim_start();
        let end = rest.find('(').unwrap_or(rest.len());
        ssid = rest[..end].trim().to_string();
    }
    if let Some(pos) = raw.find("IP") {
        let rest = &raw[pos + 2..];
        let rest = rest.trim_start_matches(|c: char| c == ' ' || c == ':' || c == '\t');
        let candidate: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if candidate.matches('.').count() == 3 {
            ip = candidate;
        }
    }
    (ssid, ip)
}

fn extract_hash_blocks(text: &str) -> Vec<Vec<(String, String)>> {
    let bytes = text.as_bytes();
    let mut stack: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'{' {
            stack.push(i);
        } else if *b == b'}' {
            if let Some(start) = stack.pop() {
                let inner = &text[start + 1..i];
                if inner.contains("essid") && !inner.contains('{') {
                    let fields = parse_hash_fields(inner);
                    if field(&fields, "essid").is_some() {
                        out.push(fields);
                    }
                }
            }
        }
    }
    out
}

/// `lipc-hash-prop ... scanList` with an empty request prints a plain-text list:
///   Hash Index: 0
///       bssid = "..."
///       essid = "..."
///       signal = (5)
///   Hash Index: 1
///       ...
fn parse_scan_list_reply(text: &str) -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("Hash Index:") {
            if !current.trim().is_empty() {
                let fields = parse_hash_fields(&current);
                if field(&fields, "essid").is_some() {
                    out.push(fields);
                }
            }
            current.clear();
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    if !current.trim().is_empty() {
        let fields = parse_hash_fields(&current);
        if field(&fields, "essid").is_some() {
            out.push(fields);
        }
    }
    out
}

fn parse_number(raw: &str) -> f32 {
    raw.trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim()
        .parse::<f32>()
        .unwrap_or(0.0)
}

pub fn read_status() -> WifiStatus {
    // `com.lab126.cmd wirelessEnable` is the stock persistent user radio
    // switch (the same one airplane mode uses). wifid's own `enable` is only a
    // transient command and stock background requests can flip it back on.
    let enabled = run_lipc_get_from(CMD_SERVICE, "wirelessEnable")
        .map(|v| matches!(v.trim(), "1" | "true" | "on"))
        .unwrap_or(false);
    if !enabled {
        // With the radio disabled, wifid's connection properties are gone or
        // idle; do not block the UI on them.
        if !WIFI_STATUS_DIAG_LOGGED.swap(true, Ordering::Relaxed) {
            eprintln!("kindle-launcher: wifi diag cmd wirelessEnable=0 state=disabled");
        }
        return WifiStatus { enabled: false, state: "NA".to_string(), ..Default::default() };
    }
    let state = run_lipc_get("cmState").unwrap_or_default();
    let scan_state = run_lipc_get("scanState").unwrap_or_default();
    let mut status = WifiStatus {
        enabled,
        state,
        scan_state,
        ..Default::default()
    };
    if status.connected() {
        let raw_essid = run_lipc_get("currentEssid").unwrap_or_default();
        let mut ssid = parse_essid(&raw_essid);
        if ssid.is_empty() {
            if let Some(reply) = run_lipc_hash("currentEssid", "{}") {
                let fields = parse_hash_fields(&reply);
                if let Some(v) = field(&fields, "essid") {
                    ssid = v.to_string();
                }
            }
        }
        let raw_711 = run_lipc_get("711").unwrap_or_default();
        let (ssid_711, ip_711) = parse_711(&raw_711);
        if ssid.is_empty() {
            ssid = ssid_711;
        }
        status.ssid = ssid;
        status.ip = run_lipc_get("cmIpAddr").unwrap_or_default();
        if status.ip.is_empty() {
            status.ip = ip_711;
        }
        let (level, text) = parse_signal(run_lipc_get("signalStrength").as_deref());
        status.signal_level = level;
        status.signal_text = text;
        if !WIFI_STATUS_DIAG_LOGGED.swap(true, Ordering::Relaxed) {
            eprintln!(
                "kindle-launcher: wifi diag enable={enabled} state={:?} scan_state={:?} currentEssid_raw={:?} 711={:?} signal={:?}",
                status.state, status.scan_state, raw_essid, raw_711, run_lipc_get("signalStrength")
            );
        }
    }
    status
}

fn saved_ssids() -> Vec<String> {
    let mut saved = Vec::new();
    if let Some(reply) = run_lipc_hash("profileData", "{}") {
        for fields in extract_hash_blocks(&reply) {
            if let Some(essid) = field(&fields, "essid") {
                if !essid.is_empty() {
                    saved.push(essid.to_string());
                }
            }
        }
    }
    if !saved.is_empty() {
        return saved;
    }
    let count = run_lipc_get("profileCount")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(64);
    for index in 0..count {
        if let Some(reply) = run_lipc_hash("profileData", &format!("{{index=({index})}}")) {
            let fields = parse_hash_fields(&reply);
            if let Some(essid) = field(&fields, "essid") {
                if !essid.is_empty() {
                    saved.push(essid.to_string());
                }
            }
        }
    }
    saved
}

pub fn read_snapshot() -> WifiSnapshot {
    let status = read_status();
    if !status.enabled {
        return WifiSnapshot {
            status,
            networks: Vec::new(),
            total: 0,
        };
    }
    let count = run_lipc_get("scanListCount")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(32);
    let saved = saved_ssids();
    let mut blocks: Vec<Vec<(String, String)>> = Vec::new();
    let mut raw_scan_logged = false;
    if let Some(reply) = run_lipc_hash("scanList", "{}") {
        if !WIFI_SCAN_DIAG_LOGGED.swap(true, Ordering::Relaxed) {
            let compact: String = reply.chars().take(700).collect();
            eprintln!("kindle-launcher: wifi diag scanList_raw={:?}", compact);
        }
        raw_scan_logged = true;
        blocks = if reply.contains("Hash Index:") {
            parse_scan_list_reply(&reply)
        } else {
            extract_hash_blocks(&reply)
        };
        if blocks.is_empty() && !reply.contains("Hash Index:") {
            let fields = parse_hash_fields(&reply);
            if field(&fields, "essid").is_some() {
                blocks.push(fields);
            }
        }
    }
    if blocks.is_empty() {
        let attempts = count.max(1).min(16);
        for index in 0..attempts {
            let Some(reply) = run_lipc_hash("scanList", &format!("{{index=({index})}}")) else {
                continue;
            };
            if !raw_scan_logged && !WIFI_SCAN_DIAG_LOGGED.swap(true, Ordering::Relaxed) {
                let compact: String = reply.chars().take(500).collect();
                eprintln!("kindle-launcher: wifi diag scanList_index_{index}_raw={:?}", compact);
            }
            if reply.contains("Hash Index:") {
                blocks.extend(parse_scan_list_reply(&reply));
            } else {
                let fields = parse_hash_fields(&reply);
                if field(&fields, "essid").is_some() {
                    blocks.push(fields);
                }
            }
        }
    }
    if !WIFI_SCAN_DIAG_LOGGED.swap(true, Ordering::Relaxed) {
        eprintln!(
            "kindle-launcher: wifi diag scanListCount_raw={:?} profileCount_raw={:?}",
            run_lipc_get("scanListCount"),
            run_lipc_get("profileCount")
        );
    }
    let mut networks = Vec::new();
    for fields in blocks {
        let Some(ssid) = field(&fields, "essid").map(str::to_string) else {
            continue;
        };
        if ssid.is_empty() || networks.iter().any(|n: &WifiNetwork| n.ssid == ssid) {
            continue;
        }
        let secured = truthy(field(&fields, "secured")) || truthy(field(&fields, "enterprise"));
        let is_saved = truthy(field(&fields, "known")) || saved.iter().any(|s| s == &ssid);
        let sig = field(&fields, "signal").map(parse_number).unwrap_or(0.0);
        let sig_max = field(&fields, "signal_max").map(parse_number).unwrap_or(0.0);
        let level = if sig <= 0.0 {
            1
        } else if sig_max > 0.0 {
            ((sig / sig_max).clamp(0.0, 1.0) * 4.0).ceil().clamp(1.0, 4.0) as i32
        } else if sig > 4.0 {
            ((sig / 25.0).clamp(0.0, 1.0) * 4.0).ceil().clamp(1.0, 4.0) as i32
        } else {
            sig.clamp(1.0, 4.0) as i32
        };
        let connected = status.connected() && status.ssid == ssid;
        let detail = if connected {
            "已连接 · 已保存".to_string()
        } else if is_saved {
            format!("已保存 · {}", if secured { "加密" } else { "开放" })
        } else if secured {
            "加密 · 需要密码".to_string()
        } else {
            "开放网络".to_string()
        };
        networks.push(WifiNetwork {
            ssid,
            detail,
            signal: level,
            connected,
            saved: is_saved,
            secured,
        });
    }
    networks.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.saved.cmp(&a.saved))
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    let total = networks.len();
    networks.truncate(6);
    WifiSnapshot {
        status,
        networks,
        total,
    }
}

pub fn set_enabled(on: bool) -> bool {
    // Amazon's airplane mode / wireless master switch. cmd persists this to
    // /var/local/system/wireless_enable and tells every network interface and
    // the stock background connection managers to stand down, so turning it
    // off does not get undone by wifid spectator wakeups.
    let ok = Command::new("/usr/bin/lipc-set-prop")
        .args(["-i", "--", CMD_SERVICE, "wirelessEnable", if on { "1" } else { "0" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        eprintln!(
            "kindle-launcher: wifi cmd wirelessEnable set={} readback={:?}",
            if on { "1" } else { "0" },
            run_lipc_get_from(CMD_SERVICE, "wirelessEnable")
        );
    }
    ok
}

pub fn request_scan() -> bool {
    // Matches KOReader's WpaClient: wifid triggers a scan on write of the empty string.
    run_lipc_set("scan", "")
}

pub fn disconnect() -> bool {
    run_lipc_set("cmDisconnect", "1")
}

pub fn forget(ssid: &str) -> bool {
    run_lipc_set("deleteProfile", ssid)
}

fn lua_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// `password == None`: connect using an existing saved profile via cmConnect.
/// `password == Some("")`: create/update an open profile then connect.
/// `password == Some(p)` with p non-empty: create/update a WPA2-PSK profile then connect.
/// The passphrase is passed over stdin to lipc-hash-prop and never logged here.
pub fn connect(ssid: &str, password: Option<&str>) -> Result<(), String> {
    if let Some(pass) = password {
        let profile = if pass.is_empty() {
            format!(
                "{{essid={}, smethod=\"open\", secured=\"no\"}}",
                lua_quote(ssid)
            )
        } else {
            format!(
                "{{essid={}, smethod=\"wpa2\", secured=\"yes\", psk={}}}",
                lua_quote(ssid),
                lua_quote(pass)
            )
        };
        let replied = run_lipc_hash("createProfile", &profile).ok_or_else(|| "createProfile 调用失败".to_string())?;
        let lower = replied.to_ascii_lowercase();
        if lower.contains("error") || lower.contains("fail") {
            return Err("系统拒绝了 WiFi 配置（请检查密码或加密方式）".to_string());
        }
    }
    if run_lipc_set("cmConnect", ssid) {
        Ok(())
    } else {
        Err("cmConnect 调用失败".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wifid_hash_reply() {
        let fields = parse_hash_fields(
            r#"{bssid="aa:bb", essid="Ocean \"Lab\"", secured="yes", known="no", signal="4", signal_max="5"}"#,
        );
        assert_eq!(field(&fields, "essid"), Some("Ocean \"Lab\""));
        assert!(truthy(field(&fields, "secured")));
        assert!(!truthy(field(&fields, "known")));
    }

    #[test]
    fn parses_signal_fraction() {
        assert_eq!(parse_signal(Some("5/5")), (4, "强".to_string()));
        assert_eq!(parse_signal(Some("1/5")), (1, "弱".to_string()));
        assert_eq!(parse_signal(Some("0/5")).0, 0);
    }
}
