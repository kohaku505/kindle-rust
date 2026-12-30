#![cfg(target_os = "linux")]

mod battery;
mod brightness;
mod covers;
mod identify;
mod wifi;
#[path = "../../kindle-reader/src/clock.rs"]
mod clock;

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};
use covers::{DecodedCover, RamCoverCache};

const APP_DIR: &str = "/mnt/us/kindle-rust";
const NIGHT_FILE: &str = "/mnt/us/kindle-rust/config/ui-night.txt";
const VIEW_FILE: &str = "/mnt/us/kindle-rust/config/ui-view.txt";
const ROTATION_LOCK_FILE: &str = "/mnt/us/kindle-rust/config/rotation-lock.txt";
const RECENT_READ_FILE: &str = "/mnt/us/kindle-rust/data/recent-read.tsv";
const WIFI_PROBE_ONCE: &str = "/mnt/us/kindle-rust/config/wifi-probe-once";
const REQUEST_FILE: &str = "/mnt/us/kindle-rust/data/launch-request.txt";
const PID_FILE: &str = "/mnt/us/kindle-rust/kindle-send.pid";
const STATUS_FILE: &str = "/mnt/us/kindle-rust/status.txt";
const SEND_START: &str = "/mnt/us/kindle-rust/scripts/kindle-send-start.sh";
const SEND_STOP: &str = "/mnt/us/kindle-rust/scripts/kindle-send-stop.sh";
const AUTO_EXIT: Duration = Duration::from_secs(180);
/// Non-reading idle delay before the custom shelf sleep artwork replaces the UI.
/// Oasis powerd alone reaches screenSaver at ~600 s idle and suspend at ~690 s.
/// Drawing our artwork at 180 s (well before stock dims/suspends) keeps the
/// launcher's sleep_mode synchronized with the panel state: first power-key
/// wake then restores the shelf instead of misreading the wake as a sleep key.
const SHELF_SLEEP_IDLE: Duration = Duration::from_secs(180);
/// Let the artwork frame flush before asking stock powerd to sleep.
const STOCK_SLEEP_ARM_DELAY: Duration = Duration::from_millis(1200);
/// Stock powerd must report active continuously this long before artwork clears.
const STOCK_AWAKE_GRACE: Duration = Duration::from_millis(700);
const GRID_PAGE_SIZE: usize = 6;
const LIST_PAGE_SIZE: usize = 9;

mod app_ui;
use app_ui::{AppWindow, BookInfo, WifiNetInfo};
// KPW3 compatibility shim: this panel has no accelerometer and no physical page
// keys. Ocean callbacks stay wired but resolve to fixed portrait/no-op values.
mod oasis_compat {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum PageKey { Next, Previous }
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub enum PageKeyMode { #[default] Standard, Swapped, Off }
    impl PageKeyMode {
        pub fn from_u8(v: u8) -> Self { match v { 1 => Self::Swapped, 2 => Self::Off, _ => Self::Standard } }
        pub fn as_u8(self) -> u8 { match self { Self::Standard => 0, Self::Swapped => 1, Self::Off => 2 } }
    }
    #[derive(Clone, Copy, Debug)]
    pub struct PageKeyConfig { pub modes: [PageKeyMode; 4], pub shelf_enabled: bool }
    impl Default for PageKeyConfig { fn default() -> Self { Self { modes: [PageKeyMode::Standard; 4], shelf_enabled: false } } }
    pub fn device_rotation() -> u32 { 0 }
    pub fn set_auto_rotation_locked(_locked: bool) {}
    pub fn page_key_config_snapshot() -> PageKeyConfig { PageKeyConfig::default() }
    pub fn set_page_key_config(_cfg: PageKeyConfig) -> Result<(), String> { Ok(()) }
    pub fn run_orientation_watcher(_max_secs: u64) {}
    pub trait BackendExt { fn on_page_key<F: FnMut(PageKey) + 'static>(&self, _cb: F) {} }
    impl<T> BackendExt for T {}
}
use oasis_compat::BackendExt as _;
use slint::ComponentHandle;
// Open-licensed UI face shared with the Oasis target (Noto Sans SC Bold,
// SIL OFL 1.1).
static FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansSC-Bold.ttf");

#[derive(Clone)]
struct RawBook {
    title: String,
    short_title: String,
    meta: String,
    path: String,
    cover: String,
    mtime: SystemTime,
    size: u64,
    recognized: bool,
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn cover_mark(title: &str) -> String {
    let mark: String = title
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(2)
        .collect();
    mark.to_uppercase()
}

fn load_night() -> bool {
    fs::read_to_string(NIGHT_FILE)
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

fn save_night(enabled: bool) {
    if let Some(parent) = Path::new(NIGHT_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(NIGHT_FILE, if enabled { "1\n" } else { "0\n" });
}

fn load_rotation_lock() -> bool {
    fs::read_to_string(ROTATION_LOCK_FILE)
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

fn save_rotation_lock(locked: bool) {
    if let Some(parent) = Path::new(ROTATION_LOCK_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(ROTATION_LOCK_FILE, if locked { "1\n" } else { "0\n" });
}

fn recent_read_times() -> Vec<(String, u64)> {
    fs::read_to_string(RECENT_READ_FILE)
        .map(|s| {
            s.lines()
                .filter_map(|line| {
                    let (ts, path) = line.split_once('\t')?;
                    Some((path.to_string(), ts.parse::<u64>().ok()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn record_recent_read(path: &str) {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut entries = recent_read_times();
    entries.retain(|(p, _)| p != path);
    entries.insert(0, (path.to_string(), now));
    entries.truncate(128);
    if let Some(parent) = Path::new(RECENT_READ_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let body: String = entries
        .iter()
        .map(|(p, ts)| format!("{ts}\t{p}\n"))
        .collect();
    let tmp = format!("{RECENT_READ_FILE}.tmp");
    if fs::write(&tmp, body).is_ok() {
        let _ = fs::rename(&tmp, RECENT_READ_FILE);
    }
}

fn load_grid_view() -> bool {
    fs::read_to_string(VIEW_FILE)
        .map(|s| s.trim() != "0")
        .unwrap_or(true)
}

fn save_grid_view(grid: bool) {
    if let Some(parent) = Path::new(VIEW_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(VIEW_FILE, if grid { "1\n" } else { "0\n" });
}

fn scan_local(dir: &Path, depth: u8, out: &mut Vec<RawBook>) {
    if depth > 4 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    const EXTS: &[&str] = &[
        "epub", "pdf", "mobi", "azw3", "azw", "txt", "fb2", "md", "djvu", "cbz", "cbr", "docx",
        "rtf",
    ];
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // Crash/diagnostic dumps use names like Dec_22_15.09.00_2026.txt.
        // They are not books and must never pollute the shelf.
        let lower_name = name.to_ascii_lowercase();
        if lower_name.ends_with(".txt")
            && ["jan_", "feb_", "mar_", "apr_", "may_", "jun_", "jul_", "aug_", "sep_", "oct_", "nov_", "dec_"]
                .iter()
                .any(|prefix| lower_name.starts_with(prefix))
        {
            continue;
        }
        // Oasis: LanguageBreak/demo-mode framework restarts left crash reports
        // such as KPPMainAppV2_..._crash_Dec_22_17.10.33_2026.txt in documents.
        // They are diagnostics, not books; keep the files but hide them from shelves.
        if lower_name.starts_with("kppmainapp")
            || lower_name.contains("_crash_")
            || lower_name.starts_with("crash_")
        {
            continue;
        }
        let ftype = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ftype.is_dir() {
            if name.ends_with(".sdr")
                || name == "dictionaries"
                || name == "System Volume Information"
            {
                continue;
            }
            scan_local(&path, depth + 1, out);
            continue;
        }
        if !ftype.is_file()
            || name == "JAILBROKEN.txt"
            || name.starts_with("kindle-rust-")
            || name == "crash.log"
        {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !EXTS.contains(&ext.as_str()) {
            continue;
        }
        let md = entry.metadata().ok();
        let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = md
            .as_ref()
            .and_then(|m| m.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        out.push(RawBook {
            short_title: truncate_chars(&title, 10),
            cover: cover_mark(&title),
            title: truncate_chars(&title, 24),
            meta: format!("本地 · {:.2} MB", size as f64 / 1_048_576.0),
            path: path.to_string_lossy().into_owned(),
            mtime,
            size,
            recognized: false,
        });
    }
}

fn mtime_ms(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Apply recognized identity to a shelf row. Embedded metadata is
/// authoritative; a format with no embedded title keeps the filename
/// fallback already stored in the row. No book-specific rules.
fn apply_identity(book: &mut RawBook, id: &identify::BookIdentity) {
    let title = id.title.trim();
    if !title.is_empty() {
        book.title = truncate_chars(title, 24);
        book.short_title = truncate_chars(title, 10);
        book.cover = cover_mark(title);
    }
    let mut parts: Vec<String> = Vec::new();
    if !id.author.trim().is_empty() {
        parts.push(truncate_chars(id.author.trim(), 16));
    }
    if !id.format.trim().is_empty() {
        parts.push(id.format.clone());
    }
    if id.official_toc && !id.toc_source.trim().is_empty() {
        parts.push(format!("官方{}", id.toc_source));
    }
    if id.encrypted {
        parts.push("加密".to_string());
    }
    if parts.is_empty() {
        parts.push("本地".to_string());
    }
    book.meta = parts.join(" · ");
    book.recognized = true;
}

fn enqueue_unrecognized(items: &[RawBook], tx: &mpsc::Sender<String>) -> usize {
    let mut n = 0usize;
    for b in items {
        if !b.recognized && tx.send(b.path.clone()).is_ok() {
            n += 1;
        }
    }
    n
}

struct IdentifyJobResult {
    path: String,
    identity: identify::BookIdentity,
}

struct CoverJobResult {
    path: String,
    cover: Option<DecodedCover>,
}

fn build_catalog() -> Vec<RawBook> {
    let mut raw: Vec<RawBook> = Vec::new();
    scan_local(Path::new("/mnt/us/documents"), 0, &mut raw);
    // Recognition cache: same path+size+mtime reuses the previous embedded
    // metadata immediately at boot. Missing/changed files are enriched by the
    // background identifier after the first frame is shown.
    let cache = identify::IdentityCache::load(identify::CACHE_FILE);
    let mut cached = 0usize;
    for b in &mut raw {
        if let Some(id) = cache.lookup(&b.path, b.size, mtime_ms(b.mtime)) {
            apply_identity(b, &id);
            cached += 1;
        }
    }
    // Kindle-style shelf order: recently opened/read books first (most recent
    // first), then everything else by upload/file time newest first.
    let recent = recent_read_times();
    let rank = |path: &str| recent.iter().find(|(p, _)| p == path).map(|(_, ts)| *ts);
    raw.sort_by(|a, b| {
        match (rank(&a.path), rank(&b.path)) {
            (Some(ra), Some(rb)) => rb.cmp(&ra),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| b.mtime.cmp(&a.mtime))
    });
    eprintln!("kindle-launcher: book identify cache_hits={cached} total={} pending={}", raw.len(), raw.len().saturating_sub(cached));
    raw
}

fn page_size_for(grid_view: bool) -> usize {
    if grid_view {
        if matches!(oasis_compat::device_rotation(), 90 | 270) {
            GRID_PAGE_SIZE + 2
        } else {
            GRID_PAGE_SIZE
        }
    } else {
        LIST_PAGE_SIZE
    }
}

fn page_count_for(total: usize, page_size: usize) -> usize {
    if total == 0 {
        1
    } else {
        (total + page_size - 1) / page_size
    }
}

fn apply_page(
    app: &AppWindow,
    catalog: &Rc<RefCell<Vec<RawBook>>>,
    covers: &Rc<RefCell<RamCoverCache>>,
    requested: usize,
) {
    let items = catalog.borrow();
    let total = items.len();
    let grid_view = app.get_grid_view();
    let page_size = page_size_for(grid_view);
    let pages = page_count_for(total, page_size);
    let page = requested.max(1).min(pages);
    let start = (page - 1) * page_size;
    let end = (start + page_size).min(total);
    let mut page_items: Vec<BookInfo> = Vec::with_capacity(end.saturating_sub(start));
    let mut covers_loaded = 0usize;
    let mut covers_pending = 0usize;
    let mut wake_cover_timer = false;
    let mut cover_state = covers.borrow_mut();
    for b in &items[start..end] {
        // Grid and list rows both display cover thumbnails. Covers are decoded
        // by a worker thread and cached in RAM + on the user partition; UI
        // callbacks only look up RAM.
        let cover_image = if let Some(cached) = cover_state.get(&b.path) {
            cached
        } else {
            if cover_state.enqueue(&b.path) {
                wake_cover_timer = true;
            }
            covers_pending += 1;
            None
        };
        let has_cover = cover_image.is_some();
        if has_cover {
            covers_loaded += 1;
        }
        page_items.push(BookInfo {
            title: b.title.clone().into(),
            short_title: b.short_title.clone().into(),
            meta: b.meta.clone().into(),
            path: b.path.clone().into(),
            cover: b.cover.clone().into(),
            cover_image: cover_image.unwrap_or_default(),
            has_cover,
        });
    }
    // The poll timer stops itself when no cover jobs remain (idle power).
    // New visible items reactivate the already-registered timer.
    if wake_cover_timer {
        cover_state.wake();
    }
    app.set_books(slint::ModelRc::new(slint::VecModel::from(page_items)));
    app.set_total_books(total as i32);
    app.set_page(page as i32);
    app.set_page_count(pages as i32);
    eprintln!(
        "kindle-launcher: catalog total={total} view={} size={page_size} page={page}/{pages} covers_loaded={covers_loaded} covers_pending={covers_pending}",
        if grid_view { "grid" } else { "list" },
    );
}

fn send_is_running() -> bool {
    let pid = fs::read_to_string(PID_FILE)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    match pid {
        Some(pid) => Path::new(&format!("/proc/{pid}")).exists(),
        None => false,
    }
}

fn send_status() -> String {
    if !send_is_running() {
        return "WiFi 传书：已停止".to_string();
    }
    let url = fs::read_to_string(STATUS_FILE)
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("url=").map(|s| s.trim().to_string()))
        })
        .unwrap_or_default();
    if url.is_empty() {
        "WiFi 传书：运行中".to_string()
    } else {
        format!("WiFi 传书：运行中 · {url}")
    }
}

fn refresh_send_ui(app: &AppWindow) {
    app.set_send_running(send_is_running());
    app.set_send_status(send_status().into());
}

fn publish_brightness(app: &AppWindow, status: brightness::LightStatus) {
    app.set_brightness_level(status.level as i32);
    app.set_brightness_max(status.max.max(1) as i32);
    app.set_brightness_fraction(status.fraction().clamp(0.0, 1.0));
    app.set_brightness_text(status.label().into());
}

fn publish_wifi(
    app: &AppWindow,
    status: &wifi::WifiStatus,
    networks: &[wifi::WifiNetwork],
    total: usize,
) {
    app.set_wifi_bar_text(status.bar_text().into());
    app.set_wifi_enabled(status.enabled);
    app.set_wifi_connected(status.connected());
    app.set_wifi_busy(status.busy());
    app.set_wifi_state_label(status.state_label().into());
    app.set_wifi_ssid(status.ssid.clone().into());
    app.set_wifi_detail(status.detail().into());
    app.set_wifi_scan_meta(
        format!("扫描于 {} · 共 {} 个网络", clock::current_hhmm(), total).into(),
    );
    // In 1448x1072 landscape the network list has room for five 104px rows
    // above the bottom hint; the sixth row would collide with the hint text.
    let visible_count = if matches!(oasis_compat::device_rotation(), 90 | 270) {
        networks.len().min(5)
    } else {
        networks.len()
    };
    let items: Vec<WifiNetInfo> = networks
        .iter()
        .take(visible_count)
        .map(|n| WifiNetInfo {
            ssid: n.ssid.clone().into(),
            detail: n.detail.clone().into(),
            signal: n.signal,
            connected: n.connected,
            saved: n.saved,
            secured: n.secured,
        })
        .collect();
    app.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(items)));
}

fn refresh_wifi_ui(app: &AppWindow, state: &Rc<RefCell<Vec<wifi::WifiNetwork>>>) {
    let snapshot = wifi::read_snapshot();
    apply_wifi_snapshot(app, state, &snapshot);
}

fn spawn_wifi_snapshot(tx: mpsc::Sender<wifi::WifiSnapshot>) {
    let _ = std::thread::Builder::new()
        .name("wifi-action-refresh".to_string())
        .spawn(move || {
            let snapshot = wifi::read_snapshot();
            let _ = tx.send(snapshot);
        });
}

fn apply_wifi_snapshot(
    app: &AppWindow,
    state: &Rc<RefCell<Vec<wifi::WifiNetwork>>>,
    snapshot: &wifi::WifiSnapshot,
) {
    *state.borrow_mut() = snapshot.networks.clone();
    publish_wifi(app, &snapshot.status, &snapshot.networks, snapshot.total);
    let notice = app.get_wifi_notice().to_string();
    if snapshot.status.connected() && notice.starts_with("正在连接") {
        app.set_wifi_notice("".into());
    }
    if snapshot.status.scan_state.eq_ignore_ascii_case("idle") && notice.starts_with("正在扫描") {
        app.set_wifi_notice("".into());
    }
}

fn publish_page_keys(app: &AppWindow, cfg: oasis_compat::PageKeyConfig) {
    use oasis_compat::PageKeyMode;
    let details = [
        "键 A 下一页 · 键 B 上一页",
        "键 A 上一页 · 键 B 下一页",
        "键 A 上一页 · 键 B 下一页",
        "键 A 下一页 · 键 B 上一页",
    ];
    let swapped_details = [
        "键 A 上一页 · 键 B 下一页",
        "键 A 下一页 · 键 B 上一页",
        "键 A 下一页 · 键 B 上一页",
        "键 A 上一页 · 键 B 下一页",
    ];
    let pick = |i: usize| -> String {
        match cfg.modes[i] {
            PageKeyMode::Swapped => swapped_details[i].to_string(),
            _ => details[i].to_string(),
        }
    };
    app.set_pk_mode_0(cfg.modes[0].as_u8() as i32);
    app.set_pk_mode_1(cfg.modes[1].as_u8() as i32);
    app.set_pk_mode_2(cfg.modes[2].as_u8() as i32);
    app.set_pk_mode_3(cfg.modes[3].as_u8() as i32);
    app.set_pk_detail_0(pick(0).into());
    app.set_pk_detail_1(pick(1).into());
    app.set_pk_detail_2(pick(2).into());
    app.set_pk_detail_3(pick(3).into());
    app.set_shelf_pagekeys(cfg.shelf_enabled);
}

fn password_mask(count: usize) -> String {
    "●".repeat(count.min(63))
}

/// Stock powerd is the authority for hardware sleep/wake on this device.
/// Its `state` values include active / activeCoveron / pageFlipper /
/// screenSaver / readyToSuspend / suspended. The same contract is used by the
/// KPW3 launcher; cover-hall sleep/wake never reaches our passive key fd, so
/// only the daemon state may decide when artwork clears. `None` (failed probe)
/// keeps the current visual state instead of guessing.
fn stock_powerd_state() -> Option<String> {
    let output = Command::new("/usr/bin/lipc-get-prop")
        .args(["com.lab126.powerd", "state"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let state = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!state.is_empty()).then_some(state)
}

fn stock_powerd_is_active(state: &str) -> bool {
    state.eq_ignore_ascii_case("active")
        || state.eq_ignore_ascii_case("activeCoveron")
        || state.eq_ignore_ascii_case("pageFlipper")
}

fn apply_reading_light(app: &AppWindow, requested: u8, max: u8) {
    let max = max.max(1);
    let target = requested.min(max);
    let (ok, status) = brightness::set_level(target, max);
    if ok {
        publish_brightness(app, status);
        eprintln!(
            "kindle-launcher: reading light level={} max={} via powerd",
            status.level, status.max
        );
    } else {
        // Show the level the hardware actually reports if both lipc and sysfs failed.
        let actual = brightness::read_status();
        publish_brightness(app, actual);
        eprintln!(
            "kindle-launcher: reading light change failed requested={} actual={}",
            target, actual.level
        );
    }
}

fn run_script(path: &str) -> bool {
    Command::new("/bin/sh")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn stop_send_if_running() {
    if send_is_running() {
        eprintln!("kindle-launcher: stopping kindle-send before opening a book");
        let _ = run_script(SEND_STOP);
    }
}

fn delete_book_file(raw: &str) -> io::Result<()> {
    let path = Path::new(raw);
    let text = path.to_string_lossy();
    let local = text.starts_with("/mnt/us/documents/");
    if !local || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside managed library roots",
        ));
    }
    if !path.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "book file not found"));
    }
    fs::remove_file(path)?;
    if local {
        let sidecar = path.with_extension("sdr");
        if sidecar.is_dir() {
            let _ = fs::remove_dir_all(&sidecar);
        }
    }
    Ok(())
}

fn mem_free_kb() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                if let Some(rest) = line.strip_prefix("MemFree:") {
                    rest.split_whitespace().next()?.parse().ok()
                } else {
                    None
                }
            })
        })
        .unwrap_or(0)
}

fn main() {
    let startup_args: Vec<String> = std::env::args().collect();
    if startup_args.get(1).map(String::as_str) == Some("--thaw-wifid-watchdog") {
        wifi::run_thaw_watchdog(&startup_args[2..]);
        return;
    }
    if startup_args.iter().any(|arg| arg == "--orientation-watcher") {
        oasis_compat::run_orientation_watcher(15 * 60);
        return;
    }
    let launch_started = Instant::now();
    let exclusive_session = std::env::var("KINDLE_RUST_SESSION")
        .map(|v| v == "1")
        .unwrap_or(false);
    eprintln!(
        "kindle-launcher: starting library panel v0.18-light-panel exclusive_session={exclusive_session}"
    );
    let _ = fs::create_dir_all(APP_DIR);
    let _ = fs::create_dir_all("/mnt/us/kindle-rust/config");
    let _ = fs::create_dir_all("/mnt/us/kindle-rust/data");
    let _ = fs::remove_file(REQUEST_FILE);

    // Stock powerd is the only component allowed to sleep/resume hardware and
    // control frontlight/LED state. The launcher observes KEY_POWER passively
    // (no EVIOCGRAB) and asks powerd to sleep through its own debug event only
    // after the artwork has flushed. No direct /sys/power/state writes here.
    let _backend = slint_backend_kindle::install(FONT).expect("failed to install Kindle backend");
    _backend.set_power_key_passive();
    // Oasis: first frame must clear the paused stock/KUAL panel with a blocking GC16 pass.
    _backend.full_refresh_handle().request();
    let app = AppWindow::new().expect("failed to create window");
    let catalog = Rc::new(RefCell::new(build_catalog()));
    // Generic book identification worker: sniff format, read embedded
    // metadata, determine official-TOC capability and persist a stamp cache.
    // Runs off the UI thread so shelf boot never reads archives synchronously.
    let (identify_tx, identify_rx) = mpsc::channel::<String>();
    let (identify_result_tx, identify_result_rx) = mpsc::channel::<IdentifyJobResult>();
    std::thread::Builder::new()
        .name("book-identifier".to_string())
        .spawn(move || {
            let mut cache = identify::IdentityCache::load(identify::CACHE_FILE);
            while let Ok(first) = identify_rx.recv() {
                let mut paths = vec![first];
                while let Ok(p) = identify_rx.try_recv() {
                    paths.push(p);
                }
                for path in paths {
                    let started = Instant::now();
                    let identity = identify::identify_file(&path);
                    if let Some((size, mtime)) = identify::file_stamp(&path) {
                        cache.put(&path, size, mtime, identity.clone());
                    }
                    eprintln!(
                        "kindle-launcher: identified format={} official_toc={} encrypted={} title={:?} author={:?} ms={} path={}",
                        identity.format,
                        if identity.official_toc { identity.toc_source.as_str() } else { "none" },
                        identity.encrypted,
                        identity.title,
                        identity.author,
                        started.elapsed().as_millis(),
                        path
                    );
                    let _ = identify_result_tx.send(IdentifyJobResult { path, identity });
                }
                cache.save(identify::CACHE_FILE);
            }
        })
        .expect("failed to start book identifier");
    let initial_unrecognized = catalog.borrow().iter().filter(|b| !b.recognized).count();
    let queued = enqueue_unrecognized(&catalog.borrow(), &identify_tx);
    eprintln!("kindle-launcher: book identifier queued={queued} initial_unrecognized={initial_unrecognized}");
    let (cover_tx, cover_rx) = mpsc::channel::<String>();
    let (cover_result_tx, cover_result_rx) = mpsc::channel::<CoverJobResult>();
    std::thread::Builder::new()
        .name("cover-loader".to_string())
        .spawn(move || {
            while let Ok(path) = cover_rx.recv() {
                let started = Instant::now();
                let (cover, source) = crate::covers::load_cover(&path);
                let ok = cover.is_some();
                let ms = started.elapsed().as_millis();
                let _ = cover_result_tx.send(CoverJobResult { path: path.clone(), cover });
                eprintln!("kindle-launcher: cover ready ok={ok} source={source} ms={ms} path={path}");
            }
        })
        .expect("failed to start cover loader");
    let cover_timer = Rc::new(slint::Timer::default());
    let covers = Rc::new(RefCell::new(RamCoverCache::new(cover_tx, cover_timer.clone())));
    let last_activity = Rc::new(Cell::new(Instant::now()));
    let housekeeping_timer = Rc::new(slint::Timer::default());
    app.set_night(load_night());
    let rotation_locked = load_rotation_lock();
    oasis_compat::set_auto_rotation_locked(rotation_locked);
    app.set_rotation_locked(rotation_locked);
    app.set_grid_view(load_grid_view());
    // Battery, frontlight and WiFi each shell out to lipc helpers. Run them in
    // parallel so launcher startup waits for the slowest, not their sum.
    let (initial_battery, initial_light, initial_wifi) = std::thread::scope(|scope| {
        let battery_job = scope.spawn(battery::read_status);
        let light_job = scope.spawn(brightness::read_status);
        let wifi_job = scope.spawn(wifi::read_status);
        (
            battery_job.join().unwrap_or_else(|_| battery::read_status()),
            light_job.join().unwrap_or_else(|_| brightness::read_status()),
            wifi_job.join().unwrap_or_else(|_| wifi::read_status()),
        )
    });
    let mut initial_display = initial_battery.clone();
    if initial_display.percent == Some(0) {
        // powerd reports an uninitialised PRIMARY cap=0 during early boot /
        // cover transition on this dual-battery hardware; keep unknown until
        // confirmed instead of flashing a false empty battery.
        initial_display.percent = None;
    }
    let initial_battery_label = initial_display.label();
    app.set_battery_text(initial_battery_label.clone().into());
    eprintln!(
        "kindle-launcher: battery percent={:?} charge={:?} text={initial_battery_label:?}",
        initial_battery.percent, initial_battery.charge
    );
    let initial_clock = clock::current_hhmm();
    app.set_clock_text(initial_clock.clone().into());
    eprintln!("kindle-launcher: clock text={initial_clock:?} format=24h");
    publish_brightness(&app, initial_light);
    eprintln!(
        "kindle-launcher: reading light level={} max={} (powerd flIntensity)",
        initial_light.level, initial_light.max
    );
    refresh_send_ui(&app);
    let wifi_networks_state: Rc<RefCell<Vec<wifi::WifiNetwork>>> = Rc::new(RefCell::new(Vec::new()));
    let wifi_password_state: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    // All async WiFi snapshots (periodic poller + explicit action refreshes)
    // converge on this channel; only the UI timer drains and applies them.
    let (wifi_result_tx, wifi_result_rx) = mpsc::channel::<wifi::WifiSnapshot>();
    // A local, one-shot field probe: explicit marker on the user partition,
    // removed before running. It temporarily disables wifid with no polling or
    // scan traffic, records the raw readback, then restores the prior state.
    if fs::remove_file(WIFI_PROBE_ONCE).is_ok() {
        eprintln!("kindle-launcher: wifi-probe marker consumed; starting isolated run");
        let _ = std::thread::Builder::new()
            .name("wifi-probe".to_string())
            .spawn(wifi::run_disable_probe);
    }
    publish_wifi(&app, &initial_wifi, &[], 0);
    publish_page_keys(&app, oasis_compat::page_key_config_snapshot());
    apply_page(&app, &catalog, &covers, 1);
    // Landscape shelf reflows to four columns (two rows = eight covers); on
    // orientation change rebuild the current page from RAM/disk covers.
    let rotation_timer = slint::Timer::default();
    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last_rotation = Rc::new(RefCell::new(oasis_compat::device_rotation()));
        rotation_timer.start(
            slint::TimerMode::Repeated,
            // Rotation is an occasional event; 2 Hz avoids an extra 3.3 Hz wakeup stream.
            Duration::from_millis(500),
            move || {
                let rotation = oasis_compat::device_rotation();
                if *last_rotation.borrow() == rotation {
                    return;
                }
                *last_rotation.borrow_mut() = rotation;
                if let Some(app) = weak.upgrade() {
                    let page = app.get_page().max(1) as usize;
                    apply_page(&app, &catalog, &covers, page);
                    eprintln!("kindle-launcher: rotation={rotation} shelf relayout cols={}", app.get_grid_cols());
                }
            },
        );
    }

    {
        let last = last_activity.clone();
        app.on_user_activity(move || {
            last.set(Instant::now());
        });
    }

    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_brightness_step(move |delta| {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let current = app.get_brightness_level();
                let max = app.get_brightness_max().max(1);
                let target = (current + delta).clamp(0, max);
                if target != current {
                    apply_reading_light(&app, target as u8, max as u8);
                }
            }
        });
    }

    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_brightness_preset(move |percent| {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let max = app.get_brightness_max().max(1) as u8;
                let target = brightness::preset_level(max, percent.clamp(0, 100) as u8);
                apply_reading_light(&app, target, max);
            }
        });
    }

    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_toggle_night(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let next = !app.get_night();
                app.set_night(next);
                save_night(next);
                eprintln!("kindle-launcher: night={next} saved");
            }
        });
    }

    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_toggle_rotation_lock(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let next = !app.get_rotation_locked();
                app.set_rotation_locked(next);
                oasis_compat::set_auto_rotation_locked(next);
                save_rotation_lock(next);
                eprintln!(
                    "kindle-launcher: rotation_lock={next} rotation={} saved",
                    oasis_compat::device_rotation()
                );
            }
        });
    }

    // ---- WiFi management (stock wifid via LIPC; no credentials are logged) ----
    let wifi_off_guard: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let off_guard = wifi_off_guard.clone();
        app.on_wifi_toggle_enabled(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let next = !app.get_wifi_enabled();
                // Bump the generation and resume wifid first. This also cancels
                // a freeze worker that has not stopped the daemon yet.
                let generation = wifi::invalidate_and_thaw();
                let ok = wifi::set_enabled(next);
                app.set_wifi_password_open(false);
                if ok {
                    // Reflect the requested state immediately. wifid handles
                    // enable asynchronously, so the first readback may still
                    // describe the old state; without this, a second tap or
                    // the page-open auto scan raced the radio back on.
                    app.set_wifi_enabled(next);
                    if next {
                        off_guard.set(None);
                        app.set_wifi_busy(true);
                        app.set_wifi_bar_text("正在开启 WiFi".into());
                        app.set_wifi_state_label("正在开启…".into());
                        app.set_wifi_notice("正在开启 WiFi…".into());
                    } else {
                        off_guard.set(Some(Instant::now() + Duration::from_secs(6)));
                        app.set_wifi_connected(false);
                        app.set_wifi_busy(false);
                        app.set_wifi_bar_text("WiFi 关".into());
                        app.set_wifi_state_label("已关闭".into());
                        app.set_wifi_ssid("".into());
                        app.set_wifi_detail("正在确认关闭…".into());
                        app.set_wifi_notice("正在关闭 WiFi…".into());
                        state.borrow_mut().clear();
                        app.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(Vec::<WifiNetInfo>::new())));
                        // wifid confirms enable=0 asynchronously. Once confirmed,
                        // pause its process so the stock reconnect/spectator
                        // wake path cannot flip the radio back on behind the UI.
                        let _ = std::thread::Builder::new()
                            .name("wifi-off-confirm".to_string())
                            .spawn(move || wifi::wait_off_then_freeze(generation));
                    }
                } else {
                    app.set_wifi_notice("切换 WiFi 开关失败".into());
                }
                eprintln!("kindle-launcher: wifi enable requested={next} ok={ok}");
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let wifi_tx = wifi_result_tx.clone();
        app.on_wifi_scan(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                if !app.get_wifi_enabled() {
                    app.set_wifi_notice("请先打开 WiFi 开关".into());
                    return;
                }
                let ok = wifi::request_scan();
                app.set_wifi_notice(if ok { "正在扫描…" } else { "发起扫描失败" }.into());
                spawn_wifi_snapshot(wifi_tx.clone());
                eprintln!("kindle-launcher: wifi scan requested ok={ok}");
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let wifi_tx = wifi_result_tx.clone();
        app.on_wifi_disconnect(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let ok = wifi::disconnect();
                app.set_wifi_notice(if ok { "正在断开…" } else { "断开连接失败" }.into());
                spawn_wifi_snapshot(wifi_tx.clone());
                eprintln!("kindle-launcher: wifi disconnect requested ok={ok}");
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let password_state = wifi_password_state.clone();
        let wifi_tx = wifi_result_tx.clone();
        app.on_wifi_network_clicked(move |ssid| {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            let ssid = ssid.to_string();
            if !app.get_wifi_enabled() {
                app.set_wifi_notice("请先打开 WiFi 开关".into());
                return;
            }
            let Some(net) = state.borrow().iter().find(|n| n.ssid == ssid).cloned() else {
                return;
            };
            if net.connected {
                app.set_wifi_notice("此网络已连接".into());
                return;
            }
            if !net.saved && net.secured {
                *password_state.borrow_mut() = String::new();
                app.set_wifi_password_plain("".into());
                app.set_wifi_password_mask("".into());
                app.set_wifi_password_count(0);
                app.set_wifi_password_visible(false);
                app.set_wifi_password_open(true);
                app.set_wifi_selected_ssid(ssid.clone().into());
                app.set_wifi_selected_secured(true);
                app.set_wifi_key_shift(false);
                app.set_wifi_symbol_page(false);
                app.set_wifi_notice("".into());
                eprintln!("kindle-launcher: wifi password sheet opened for saved={} secured={} ssid={:?}", net.saved, net.secured, ssid);
                return;
            }
            let result = if net.saved {
                wifi::connect(&ssid, None)
            } else {
                wifi::connect(&ssid, Some(""))
            };
            match result {
                Ok(()) => {
                    app.set_wifi_notice(format!("正在连接 {ssid}…").into());
                    eprintln!("kindle-launcher: wifi connect requested ssid={:?} saved={} open={}", ssid, net.saved, !net.secured);
                }
                Err(e) => {
                    app.set_wifi_notice(format!("连接失败：{e}").into());
                    eprintln!("kindle-launcher: wifi connect start failed ssid={:?}: {e}", ssid);
                }
            }
            spawn_wifi_snapshot(wifi_tx.clone());
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let wifi_tx = wifi_result_tx.clone();
        app.on_wifi_forget(move |ssid| {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let ssid = ssid.to_string();
                let ok = wifi::forget(&ssid);
                app.set_wifi_notice(if ok { format!("已忘记 {ssid}") } else { "忘记网络失败".to_string() }.into());
                spawn_wifi_snapshot(wifi_tx.clone());
                eprintln!("kindle-launcher: wifi forget ssid={:?} ok={ok}", ssid);
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let password_state = wifi_password_state.clone();
        app.on_wifi_password_key(move |raw| {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            let text = raw.to_string();
            let mut pass = password_state.borrow_mut();
            if pass.chars().count() < 63 {
                pass.push_str(&text);
            }
            app.set_wifi_password_plain(pass.clone().into());
            app.set_wifi_password_mask(password_mask(pass.chars().count()).into());
            app.set_wifi_password_count(pass.chars().count() as i32);
        });
    }
    {
        let weak = app.as_weak();
        let password_state = wifi_password_state.clone();
        app.on_wifi_password_backspace(move || {
            if let Some(app) = weak.upgrade() {
                let mut pass = password_state.borrow_mut();
                pass.pop();
                app.set_wifi_password_plain(pass.clone().into());
                app.set_wifi_password_mask(password_mask(pass.chars().count()).into());
                app.set_wifi_password_count(pass.chars().count() as i32);
            }
        });
    }
    {
        let weak = app.as_weak();
        let password_state = wifi_password_state.clone();
        app.on_wifi_password_toggle_visible(move || {
            if let Some(app) = weak.upgrade() {
                let next = !app.get_wifi_password_visible();
                app.set_wifi_password_visible(next);
            }
        });
        let _ = &password_state;
    }
    {
        let weak = app.as_weak();
        let password_state = wifi_password_state.clone();
        app.on_wifi_password_close(move || {
            if let Some(app) = weak.upgrade() {
                password_state.borrow_mut().clear();
                app.set_wifi_password_open(false);
                app.set_wifi_password_visible(false);
                app.set_wifi_password_plain("".into());
                app.set_wifi_password_mask("".into());
                app.set_wifi_password_count(0);
                app.set_wifi_key_shift(false);
                app.set_wifi_symbol_page(false);
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let state = wifi_networks_state.clone();
        let password_state = wifi_password_state.clone();
        let wifi_tx = wifi_result_tx.clone();
        app.on_wifi_password_connect(move || {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            let ssid = app.get_wifi_selected_ssid().to_string();
            let pass = password_state.borrow().clone();
            if app.get_wifi_selected_secured() && pass.chars().count() < 8 {
                app.set_wifi_notice("WiFi 密码至少需要 8 位".into());
                return;
            }
            let result = wifi::connect(&ssid, Some(&pass));
            drop(pass);
            match result {
                Ok(()) => {
                    password_state.borrow_mut().clear();
                    app.set_wifi_password_open(false);
                    app.set_wifi_password_visible(false);
                    app.set_wifi_password_plain("".into());
                    app.set_wifi_password_mask("".into());
                    app.set_wifi_password_count(0);
                    app.set_wifi_key_shift(false);
                    app.set_wifi_symbol_page(false);
                    app.set_wifi_notice(format!("正在连接 {ssid}…").into());
                    eprintln!("kindle-launcher: wifi connect requested with profile ssid={:?}", ssid);
                }
                Err(e) => {
                    app.set_wifi_notice(format!("连接失败：{e}").into());
                    eprintln!("kindle-launcher: wifi create/connect failed ssid={:?}: {e}", ssid);
                }
            }
            spawn_wifi_snapshot(wifi_tx.clone());
        });
    }

    // ---- Per-orientation physical page-key settings ----
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_set_pagekey_mode(move |rotation, mode| {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            use oasis_compat::PageKeyMode;
            let idx = match rotation.rem_euclid(360) {
                90 => 1,
                180 => 2,
                270 => 3,
                _ => 0,
            };
            let mut cfg = oasis_compat::page_key_config_snapshot();
            cfg.modes[idx] = PageKeyMode::from_u8(mode.clamp(0, 2) as u8);
            match oasis_compat::set_page_key_config(cfg) {
                Ok(()) => {
                    publish_page_keys(&app, cfg);
                    eprintln!("kindle-launcher: pagekey rotation_index={idx} mode={:?} saved", cfg.modes[idx]);
                }
                Err(e) => eprintln!("kindle-launcher: pagekey save failed: {e}"),
            }
        });
    }
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_toggle_shelf_pagekeys(move || {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            let mut cfg = oasis_compat::page_key_config_snapshot();
            cfg.shelf_enabled = !cfg.shelf_enabled;
            match oasis_compat::set_page_key_config(cfg) {
                Ok(()) => {
                    publish_page_keys(&app, cfg);
                    eprintln!("kindle-launcher: pagekey shelf_enabled={} saved", cfg.shelf_enabled);
                }
                Err(e) => eprintln!("kindle-launcher: pagekey shelf save failed: {e}"),
            }
        });
    }

    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        app.on_toggle_view(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let next = !app.get_grid_view();
                app.set_grid_view(next);
                save_grid_view(next);
                apply_page(&app, &catalog, &covers, 1);
                eprintln!("kindle-launcher: grid_view={next} saved");
            }
        });
    }

    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        app.on_toggle_send(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                if send_is_running() {
                    let ok = run_script(SEND_STOP);
                    eprintln!("kindle-launcher: stop kindle-send script_ok={ok}");
                } else {
                    let ok = run_script(SEND_START);
                    eprintln!("kindle-launcher: start kindle-send script_ok={ok}");
                }
                refresh_send_ui(&app);
                eprintln!("kindle-launcher: send_running={}", app.get_send_running());
            }
        });
    }

    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        let id_tx = identify_tx.clone();
        app.on_refresh_library(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                *catalog.borrow_mut() = build_catalog();
                let queued = enqueue_unrecognized(&catalog.borrow(), &id_tx);
                if queued > 0 {
                    eprintln!("kindle-launcher: book identifier queued_new={queued}");
                }
                apply_page(&app, &catalog, &covers, 1);
                refresh_send_ui(&app);
                eprintln!("kindle-launcher: library refreshed");
            }
        });
    }

    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        app.on_prev_page(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let p = (app.get_page() - 1).max(1) as usize;
                apply_page(&app, &catalog, &covers, p);
            }
        });
    }

    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        app.on_next_page(move || {
            last.set(Instant::now());
            if let Some(app) = weak.upgrade() {
                let p = (app.get_page() + 1) as usize;
                apply_page(&app, &catalog, &covers, p);
            }
        });
    }

    // Oasis hardware page keys page the shelf: upper KEY_PAGEUP -> Next,
    // lower KEY_PAGEDOWN -> Previous (hardware-confirmed on the reader).
    // The Oasis backend opens gpiokey passively and never grabs it.
    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        _backend.on_page_key(move |key| {
            last.set(Instant::now());
            let Some(app) = weak.upgrade() else { return };
            if app.get_sleep_mode()
                || app.get_dialog_stage() != 0
                || app.get_active_tab() != 0
                || app.get_subpage() != 0
                || !oasis_compat::page_key_config_snapshot().shelf_enabled
            {
                return;
            }
            let before = app.get_page();
            let requested = match key {
                oasis_compat::PageKey::Next => before + 1,
                oasis_compat::PageKey::Previous => before - 1,
            };
            apply_page(&app, &catalog, &covers, requested as usize);
            let actual = app.get_page();
            eprintln!(
                "kindle-launcher: physical page key {:?} shelf_page {} -> {} (requested {})",
                key, before, actual, requested
            );
        });
    }

    let launch_koreader = Rc::new(Cell::new(false));
    let usb_handoff = Rc::new(Cell::new(false));

    {
        let flag = usb_handoff.clone();
        app.on_usb_handoff(move || {
            flag.set(true);
            eprintln!("kindle-launcher: usb-handoff requested");
            let _ = slint::quit_event_loop();
        });
    }

    {
        let launch = launch_koreader.clone();
        app.on_open_book(move |path| {
            let target = path.to_string();
            stop_send_if_running();
                            let _ = fs::write(REQUEST_FILE, format!("{target}\n"));
            launch.set(true);
            record_recent_read(&target);
            eprintln!("kindle-launcher: open-book requested (recent-read updated): {target}");
            let _ = slint::quit_event_loop();
        });
    }







    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let last = last_activity.clone();
        app.on_delete_book(move |path| {
            last.set(Instant::now());
            let target = path.to_string();
            match delete_book_file(&target) {
                Ok(()) => {
                    eprintln!("kindle-launcher: deleted book: {target}");
                    *catalog.borrow_mut() = build_catalog();
                    if let Some(app) = weak.upgrade() {
                        let page = app.get_page().max(1) as usize;
                        apply_page(&app, &catalog, &covers, page);
                        refresh_send_ui(&app);
                    }
                }
                Err(e) => {
                    eprintln!("kindle-launcher: delete failed: {target}: {e}");
                }
            }
        });
    }

    let reboot_rust = Rc::new(Cell::new(false));
    {
        let reboot = reboot_rust.clone();
        app.on_reboot_rust(move || {
            reboot.set(true);
            eprintln!("kindle-launcher: reboot-to-rust requested");
            let _ = slint::quit_event_loop();
        });
    }

    app.on_exit_app(|| {
        eprintln!("kindle-launcher: exit requested");
        let _ = slint::quit_event_loop();
    });

    let full_refresh = _backend.full_refresh_handle();
    let pending_stock_sleep: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    // When Some(t), artwork is visible and stock powerd must report active
    // continuously for STOCK_AWAKE_GRACE before the shelf is restored.
    let sleep_since: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    {
        let weak = app.as_weak();
        let last = last_activity.clone();
        let refresh = full_refresh.clone();
        let pending_sleep = pending_stock_sleep.clone();
        let sleep_since_cb = sleep_since.clone();
        _backend.on_power_key(move || {
            let Some(app) = weak.upgrade() else { return false };
            // Never derive sleep/wake from a key edge. Stock powerd is the
            // authority, and a wake can arrive without any KEY_POWER callback
            // (Oasis sleep cover hall, kernel/powerd consuming the wake key).
            // A press on the visible shelf is normally the sleep press: paint
            // artwork immediately so it reaches the panel before powerd can
            // freeze us. That is only a visual preview, verified against
            // powerd.state by housekeeping_timer. A press while artwork is
            // showing never repaints or clears anything here.
            let now = Instant::now();
            last.set(now);
            if app.get_sleep_mode() {
                eprintln!(
                    "kindle-launcher: passive power key while artwork is showing; timer will follow stock powerd state"
                );
                return false;
            }
            pending_sleep.set(None);
            sleep_since_cb.set(Some(now));
            app.set_sleep_mode(true);
            app.set_clock_text(clock::current_hhmm().into());
            let status = battery::read_status();
            app.set_battery_text(status.label().into());
            publish_brightness(&app, brightness::read_status());
            refresh.request();
            eprintln!(
                "kindle-launcher: passive power key on shelf; showing artwork preview pending stock powerd state"
            );
            false
        });
    }

    // Poll worker-decoded covers on the UI thread. A page tap only builds
    // placeholders/known images; completed covers are inserted into the RAM
    // cache and trigger a fast re-layout without ever reading a ZIP here.
    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        let wake = cover_timer.clone();
        cover_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                let mut changed = false;
                loop {
                    match cover_result_rx.try_recv() {
                        Ok(result) => {
                            let mut state = covers.borrow_mut();
                            state.complete(&result.path);
                            if let Some(image) = result.cover.as_ref().map(crate::covers::decoded_to_slint) {
                                // Serial logging is intentionally absent per eviction;
                                // the aggregate is reported once at exit.
                                let _ = state.insert_image(result.path, image);
                            } else {
                                state.insert_failure(result.path);
                            }
                            changed = true;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => break,
                    }
                }
            if changed {
                if let Some(app) = weak.upgrade() {
                    let page = app.get_page().max(1) as usize;
                    apply_page(&app, &catalog, &covers, page);
                }
            }
                if covers.borrow().is_idle() {
                    wake.stop();
                    eprintln!("kindle-launcher: cover poll timer stopped; no pending jobs");
                }
            },
        );
    }

    // Apply background recognition results on the UI thread. Title/author/
    // format changes are visible in both grid and list views. This is a cheap
    // try_recv poll on the same wake cadence as the rest of the launcher UI;
    // cached rows produce no work.
    let identify_timer = Rc::new(slint::Timer::default());
    {
        let weak = app.as_weak();
        let catalog = catalog.clone();
        let covers = covers.clone();
        identify_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(120),
            move || {
                let mut changed = false;
                loop {
                    match identify_result_rx.try_recv() {
                        Ok(result) => {
                            let mut items = catalog.borrow_mut();
                            if let Some(book) = items.iter_mut().find(|b| b.path == result.path) {
                                apply_identity(book, &result.identity);
                                changed = true;
                            }
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => break,
                    }
                }
                if changed {
                    if let Some(app) = weak.upgrade() {
                        let page = app.get_page().max(1) as usize;
                        apply_page(&app, &catalog, &covers, page);
                    }
                }
            },
        );
    }


    // Single always-running housekeeping timer (1 Hz). Clock, battery and idle
    // deadlines are handled here, but sleep/wake is never inferred from a key
    // callback. Stock powerd is the single authority: artwork is shown whenever
    // it is not active, and active continuously for STOCK_AWAKE_GRACE restores
    // the shelf and resets the 180 s idle countdown. The kernel freezes this
    // timer during real suspend; its overdue tick runs on every resume, so
    // power-key, idle and sleep-cover (hall) wakes all recover through the same
    // path. The timer does not stop while asleep and never depends on a key
    // callback to be re-armed. Touch in artwork stays consumed.
    {
        let weak = app.as_weak();
        let last_label = Rc::new(RefCell::new(initial_battery_label));
        let mut stable_battery = initial_display.clone();
        let mut pending_cap: Option<(Option<u8>, u8)> = None;
        let last_clock = Rc::new(RefCell::new(initial_clock));
        let last = last_activity.clone();
        let refresh = full_refresh.clone();
        let pending_sleep = pending_stock_sleep.clone();
        let sleep_since = sleep_since.clone();
        let wake = housekeeping_timer.clone();
        let battery_period = Duration::from_secs(5);
        let mut next_battery = Instant::now() + battery_period;
        let wifi_state_for_timer = wifi_networks_state.clone();
        let wifi_off_guard_for_timer = wifi_off_guard.clone();
        let mut next_wifi = Instant::now() + Duration::from_secs(1);
        let mut was_wifi_page = false;
        // WiFi reads spawn several lipc subprocesses. Keep them off the UI
        // thread: the 500ms housekeeping tick only queues one request and
        // drains finished snapshots; lipc latency can no longer freeze input
        // or delay e-ink frame presentation.
        let (wifi_req_tx, wifi_req_rx) = mpsc::channel::<()>();
        let wifi_snap_tx = wifi_result_tx.clone();
        let _wifi_worker = std::thread::Builder::new()
            .name("wifi-poller".to_string())
            .spawn(move || {
                while wifi_req_rx.recv().is_ok() {
                    let snapshot = wifi::read_snapshot();
                    if wifi_snap_tx.send(snapshot).is_err() {
                        break;
                    }
                }
            })
            .ok();
        let mut wifi_pending = false;
        let mut last_wifi_snapshot: Option<wifi::WifiSnapshot> = None;
        housekeeping_timer.start(
            slint::TimerMode::Repeated,
            // 500 ms tick: all real work (clock/battery/idle) is still
            // rate-limited inside the closure; this only halves wake-to-shelf
            // latency after the kernel resumes us.
            Duration::from_millis(500),
            move || {
                let Some(app) = weak.upgrade() else {
                    wake.stop();
                    return;
                };
                let now = Instant::now();

                if app.get_sleep_mode() {
                    // Phase 1: artwork just drawn by our idle deadline. Let the
                    // panel flush, then ask stock powerd to sleep (official event).
                    if let Some(showing_since) = pending_sleep.get() {
                        if now.saturating_duration_since(showing_since) < STOCK_SLEEP_ARM_DELAY {
                            return;
                        }
                        pending_sleep.set(None);
                        sleep_since.set(Some(Instant::now()));
                        let ok = Command::new("/usr/bin/lipc-send-event")
                            .args(["com.lab126.powerd.debug", "dbg_power_button_pressed"])
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false);
                        eprintln!(
                            "kindle-launcher: artwork flushed; asked stock powerd to sleep via debug power-button event ok={ok}"
                        );
                        return;
                    }
                    // Phase 2: artwork is visible (idle or predicted from the
                    // shelf key). It stays until powerd reports active for a
                    // continuous grace period. A failed probe changes nothing.
                    if let Some(state) = stock_powerd_state() {
                        if stock_powerd_is_active(&state) {
                            match sleep_since.get() {
                                Some(since)
                                    if now.saturating_duration_since(since) >= STOCK_AWAKE_GRACE =>
                                {
                                    pending_sleep.set(None);
                                    sleep_since.set(None);
                                    // Any hardware wake source restarts the idle
                                    // countdown here; no key callback is required.
                                    last.set(Instant::now());
                                    app.set_sleep_mode(false);
                                    let next_clock = clock::current_hhmm();
                                    app.set_clock_text(next_clock.clone().into());
                                    *last_clock.borrow_mut() = next_clock;
                                    let status = battery::read_status();
                                    let next_label = status.label();
                                    app.set_battery_text(next_label.clone().into());
                                    *last_label.borrow_mut() = next_label;
                                    next_battery = Instant::now() + battery_period;
                                    publish_brightness(&app, brightness::read_status());
                                    refresh.request();
                                    eprintln!(
                                        "kindle-launcher: stock powerd active after sleep; restoring shelf state={state}"
                                    );
                                }
                                Some(_) => {}
                                None => sleep_since.set(Some(now)),
                            }
                        } else {
                            // Hardware asleep / entering sleep: keep artwork and
                            // restart the active grace window for the next resume.
                            sleep_since.set(Some(now));
                        }
                    }
                    return;
                }

                // Power-saving: while the shelf is already awake, do not fork
                // `lipc-get-prop powerd state` every second. Hardware sleep is
                // either requested by our own idle/predictive path (which sets
                // sleep_mode and starts reconciliation above), or stock powerd
                // freezes the process on cover/stock sleep. After such a quiet
                // sleep the shelf is already the correct awake surface on resume.
                // Local wall clock (HH:MM), only repaint when its text changes.
                let next_clock = clock::current_hhmm();
                if *last_clock.borrow() != next_clock {
                    app.set_clock_text(next_clock.clone().into());
                    *last_clock.borrow_mut() = next_clock;
                }
                let on_wifi_page = app.get_subpage() == 1;
                if on_wifi_page && !was_wifi_page {
                    let disabling = wifi_off_guard_for_timer.get().is_some_and(|until| now < until);
                    if app.get_wifi_enabled() && !disabling {
                        let ok = wifi::request_scan();
                        app.set_wifi_notice(if ok { "正在扫描…" } else { "发起扫描失败" }.into());
                        eprintln!("kindle-launcher: wifi auto scan on page open ok={ok}");
                    }
                    next_wifi = now;
                }
                was_wifi_page = on_wifi_page;
                let disable_window = wifi_off_guard_for_timer.get().is_some_and(|until| now < until);
                if wifi_off_guard_for_timer.get().is_some() && !disable_window {
                    wifi_off_guard_for_timer.set(None);
                }
                let mut latest_snapshot: Option<wifi::WifiSnapshot> = None;
                while let Ok(snapshot) = wifi_result_rx.try_recv() {
                    wifi_pending = false;
                    if disable_window && snapshot.status.enabled {
                        // Result may have been read before wifid processed the
                        // integer disable event. Keep showing the requested
                        // off state until the bounded verification window ends.
                        continue;
                    }
                    latest_snapshot = Some(snapshot);
                }
                if let Some(snapshot) = latest_snapshot {
                    if last_wifi_snapshot.as_ref() != Some(&snapshot) {
                        apply_wifi_snapshot(&app, &wifi_state_for_timer, &snapshot);
                        last_wifi_snapshot = Some(snapshot);
                    }
                }
                // While the user-requested off state is held, wifid is paused:
                // issuing status reads would block on a frozen LIPC server.
                if on_wifi_page
                    && app.get_wifi_enabled()
                    && !disable_window
                    && now >= next_wifi
                    && !wifi_pending
                {
                    if wifi_req_tx.send(()).is_ok() {
                        wifi_pending = true;
                        next_wifi = now + Duration::from_secs(1);
                    }
                }
                if now >= next_battery {
                    let status = battery::read_status();
                    let candidate = status.percent;
                    let stable_cap = stable_battery.percent;
                    let accept = match (stable_cap, candidate) {
                        (_, None) => false,
                        // Oasis powerd reports PRIMARY cap=0 during early boot
                        // and the first ~minute of standalone wake-up before
                        // the fuel gauge settles (real observed sequence
                        // 0,0,0,...,86,86,...). Never present 0 as a live
                        // percentage; show unknown until a positive reading.
                        (_, Some(0)) => false,
                        (Some(old), Some(new)) if old == new => true,
                        (Some(old), Some(new)) if (old as i16 - new as i16).abs() <= 8 => true,
                        _ => match pending_cap {
                            Some((prev, count)) if prev == candidate => {
                                if count >= 2 { true } else { pending_cap = Some((prev, count + 1)); false }
                            }
                            _ => { pending_cap = Some((candidate, 1)); false }
                        },
                    };
                    if accept {
                        stable_battery = status.clone();
                        pending_cap = None;
                    }
                    let next = stable_battery.label();
                    if !accept {
                        eprintln!(
                            "kindle-launcher: battery raw={:?} charge={:?} held stable={:?} pending={:?}",
                            status.percent, status.charge, stable_battery.percent, pending_cap
                        );
                    }
                    if *last_label.borrow() != next {
                        app.set_battery_text(next.clone().into());
                        *last_label.borrow_mut() = next.clone();
                        eprintln!(
                            "kindle-launcher: battery percent={:?} charge={:?} text={next:?}",
                            stable_battery.percent, stable_battery.charge
                        );
                    }
                    next_battery = now + battery_period;
                }
                let idle = last.get().elapsed();
                if idle >= SHELF_SLEEP_IDLE {
                    pending_sleep.set(Some(now));
                    sleep_since.set(None);
                    app.set_sleep_mode(true);
                    let next_clock = clock::current_hhmm();
                    app.set_clock_text(next_clock.clone().into());
                    *last_clock.borrow_mut() = next_clock;
                    let status = stable_battery.clone();
                    app.set_battery_text(status.label().into());
                    *last_label.borrow_mut() = status.label();
                    publish_brightness(&app, brightness::read_status());
                    refresh.request();
                    eprintln!(
                        "kindle-launcher: non-reading idle artwork entered after={}s battery={:?} charge={:?}",
                        idle.as_secs(), status.percent, status.charge
                    );
                }
            },
        );
    }

    // Optional test-only override, used by the bring-up session wrapper so a
    // KINDLE_RUST_SESSION=1 shelf can still return to stock without rebooting.
    let auto_exit_override = std::env::var("OASIS_LAUNCHER_AUTO_EXIT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0);
    let mut auto_timer: Option<slint::Timer> = None;
    if !exclusive_session || auto_exit_override.is_some() {
        let started = Instant::now();
        let auto_exit_limit = Duration::from_secs(
            auto_exit_override.unwrap_or_else(|| AUTO_EXIT.as_secs()),
        );
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                if started.elapsed() >= auto_exit_limit {
                    eprintln!(
                        "kindle-launcher: auto-exit timeout reached limit_s={}",
                        auto_exit_limit.as_secs()
                    );
                    let _ = slint::quit_event_loop();
                }
            },
        );
        auto_timer = Some(timer);
    }

    eprintln!(
        "kindle-launcher: entering event loop startup_ms={} memfree_kb={}",
        launch_started.elapsed().as_millis(),
        mem_free_kb()
    );
    let run_result = app.run();
    // Never hand control back to stock/USB while wifid may still be paused.
    // The detached watchdog repeats SIGCONT if this process dies abruptly.
    wifi::invalidate_and_thaw();
    if let Err(e) = run_result {
        eprintln!("kindle-launcher: event loop error: {e}");
        std::process::exit(1);
    }
    eprintln!(
        "kindle-launcher: event loop ended runtime_ms={} memfree_kb={}",
        launch_started.elapsed().as_millis(),
        mem_free_kb()
    );
    covers.borrow().log_summary();
    drop(auto_timer);
    drop(housekeeping_timer);
    drop(cover_timer);
    if launch_koreader.get() {
        eprintln!("kindle-launcher: handing off to session wrapper for Rust reader");
        std::process::exit(42);
    }
    if reboot_rust.get() {
        eprintln!("kindle-launcher: handing off to session manager for reboot to Rust shelf");
        std::process::exit(44);
    }
    if usb_handoff.get() {
        eprintln!("kindle-launcher: handing off to session manager for USB mass storage");
        std::process::exit(46);
    }
    eprintln!("kindle-launcher: exited cleanly");
}
