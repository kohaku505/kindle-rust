#![cfg(target_os = "linux")]

mod chapters;
mod clock;
mod brightness;
mod html;
mod huffcdic;
mod input;
mod kf8;
mod layout;
mod model;
mod mobi_indx;
mod style;
// 8 rows per page so the roomier 92px portrait / 72px landscape TOC rows fit
// inside the panel without crowding (was 10 x 60px).
const TOC_PAGE_SIZE: usize = 8;

use layout::{
    layout_book, layout_book_controlled, LayoutOptions, LayoutResult, PositionedRect,
    PositionedText, TextMetrics,
};
use model::Book;
use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const SETTINGS_FILE: &str = "/mnt/us/kindle-oasis/reader/config/reader-settings.txt";
const PROGRESS_DIR: &str = "/mnt/us/kindle-oasis/reader/data/reader-progress";

mod app_ui;
use app_ui::{ReaderWindow, ReaderTextItem, ReaderRectItem, ReaderImageItem};
use slint::ComponentHandle;
/// Open-licensed default reading/fallback face (Noto Sans SC, SIL OFL 1.1).
static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansSC-Bold.ttf");
/// Same open-licensed face registered for explicit UI `font-family` selection.
static UI_FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansSC-Bold.ttf");
/// Precomputed advance widths of Noto Sans SC Bold at 256 px, one little-endian
/// u16 per BMP codepoint. Generated from fontdue 0.9.5 with `tools/gen_advance`.
/// This avoids reparsing the 10.6 MB font on every book open to measure text.
static ADVANCE_TABLE: &[u8; 131072] = include_bytes!("../assets/noto_advance_u16.bin");

struct StaticMetrics;

impl TextMetrics for StaticMetrics {
    fn advance(&self, ch: char, px: f32) -> f32 {
        let cp = ch as u32;
        if cp < 0x10000 {
            let i = cp as usize * 2;
            let raw = u16::from_le_bytes([ADVANCE_TABLE[i], ADVANCE_TABLE[i + 1]]);
            if raw > 0 {
                return raw as f32 * px / 256.0;
            }
        }
        if cp >= 0x2e80 { px } else { px * 0.5 }
    }
}

struct DynamicMetrics<'a>(&'a [u8]);
impl TextMetrics for DynamicMetrics<'_> {
    fn advance(&self, ch: char, px: f32) -> f32 {
        let cp = ch as u32;
        if cp < 0x10000 {
            let i = cp as usize * 2;
            let raw = u16::from_le_bytes([self.0[i], self.0[i + 1]]);
            if raw > 0 {
                return raw as f32 * px / 256.0;
            }
        }
        if cp >= 0x2e80 { px } else { px * 0.5 }
    }
}

const FONT_DIR: &str = "/mnt/us/kindle-oasis/fonts";
const FONT_SETTING_FILE: &str = "/mnt/us/kindle-oasis/reader/config/reader-font.txt";

fn normalize_font_key(key: &str) -> &'static str {
    match key.trim() {
        "fangsong" => "fangsong",
        _ => "hei",
    }
}

fn font_label(key: &str) -> &'static str {
    match normalize_font_key(key) {
        "fangsong" => "仿宋",
        _ => "思源黑体",
    }
}

fn font_family(key: &str) -> &'static str {
    match normalize_font_key(key) {
        "fangsong" => "Zhuque Fangsong (technical preview)",
        _ => "Noto Sans SC",
    }
}

fn load_font_key() -> String {
    fs::read_to_string(FONT_SETTING_FILE)
        .map(|s| normalize_font_key(&s).to_string())
        .unwrap_or_else(|_| "hei".to_string())
}

fn save_font_key(key: &str) {
    if let Some(parent) = Path::new(FONT_SETTING_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(FONT_SETTING_FILE, format!("{}\n", normalize_font_key(key)));
}

/// Load the selected external reading font and its precomputed advance table.
/// Files live on the shared user partition and are loaded lazily; the default
/// Noto Sans SC face stays embedded as a zero-dependency fallback.
fn load_external_font(key: &str) -> Option<(&'static [u8], &'static [u8])> {
    let key = normalize_font_key(key);
    if key == "hei" {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, (&'static [u8], &'static [u8])>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(found) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(key).copied() {
        return Some(found);
    }
    let ttf_path = format!("{FONT_DIR}/reader-{key}.ttf");
    let adv_path = format!("{FONT_DIR}/reader-{key}.adv");
    let ttf = fs::read(&ttf_path).ok()?;
    let adv = fs::read(&adv_path).ok()?;
    if adv.len() < 131072 {
        eprintln!("kindle-reader: font advance table too short path={adv_path} len={}", adv.len());
        return None;
    }
    let ttf: &'static [u8] = Box::leak(ttf.into_boxed_slice());
    let adv: &'static [u8] = Box::leak(adv.into_boxed_slice());
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), (ttf, adv));
    Some((ttf, adv))
}

fn ensure_font_registered(key: &str, backend: &slint_backend_kindle::KindleBackend) -> bool {
    let key = normalize_font_key(key);
    if key == "hei" {
        return true;
    }
    static REGISTERED: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    let reg = REGISTERED.get_or_init(|| Mutex::new(Vec::new()));
    if reg.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|k| k == key) {
        return true;
    }
    let Some((ttf, _)) = load_external_font(key) else {
        eprintln!("kindle-reader: reading font files missing key={key}");
        return false;
    };
    match backend.register_font_from_memory(ttf) {
        Ok(()) => {
            reg.lock().unwrap_or_else(|e| e.into_inner()).push(key.to_string());
            eprintln!("kindle-reader: registered reading font key={key} family={:?}", font_family(key));
            true
        }
        Err(e) => {
            eprintln!("kindle-reader: register reading font failed key={key}: {e}");
            false
        }
    }
}

struct FontdueMetrics<'a> {
    font: &'a fontdue::Font,
}

impl TextMetrics for FontdueMetrics<'_> {
    fn advance(&self, ch: char, px: f32) -> f32 {
        self.font.metrics(ch, px).advance_width
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut it = text.chars();
    let head: String = it.by_ref().take(max).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

struct ReaderState {
    book: Arc<Book>,
    layout: LayoutResult,
    index: usize,
    font_px: i32,
    line_pct: i32,
    margin_px: i32,
    paragraph_gap_px: i32,
    letter_spacing_px: i32,
    font_bold_level: i32,
    night: bool,
    justify: bool,
    indent: bool,
    sleeping: bool,
    sleep_cover: Option<slint::Image>,
    last_activity: Instant,
    progress_file: PathBuf,
    #[allow(dead_code)]
    metrics_font: Option<fontdue::Font>,
    toc_page: usize,
    image_cache: HashMap<String, slint::Image>,
    font_key: String,
    /// True while the first readable pages are available but the background
    /// worker is still finishing the authoritative pagination pass.
    paginating: bool,
    /// Absolute final-layout page index represented by preview page zero.
    preview_base: usize,
    /// Rotation whose page geometry produced `layout` (for progress cache).
    layout_rotation: u32,
}

impl ReaderState {
    fn options(&self) -> LayoutOptions {
        let mut opts = LayoutOptions::for_settings(self.font_px, self.line_pct, self.margin_px, self.night);
        if matches!(slint_backend_kindle::device_rotation(), 90 | 270) {
            std::mem::swap(&mut opts.page_width, &mut opts.page_height);
            // Keep the same footer margin as portrait: BODY_BOTTOM was an
            // absolute y coordinate (1390) for a 1448px-tall page. After the
            // page becomes 1072px tall that old bound lets lines run under
            // the footer and off the bottom bezel. Re-anchor it to new height.
            let bottom_margin = layout::PAGE_HEIGHT - layout::BODY_BOTTOM;
            opts.body_bottom = opts.page_height - bottom_margin;
        }
        opts.paragraph_gap_px = self.paragraph_gap_px as f32;
        opts.letter_spacing_px = self.letter_spacing_px as f32;
        opts.prefer_left = !self.justify;
        opts.suppress_indent = !self.indent;
        opts
    }

    fn repaginate(&mut self) {
        let layout_rotation = slint_backend_kindle::device_rotation();
        let frac = if self.layout.pages.len() > 1 {
            self.index as f32 / (self.layout.pages.len() - 1) as f32
        } else {
            0.0
        };
        let opts = self.options();
        let new_layout = if let Some((_, table)) = load_external_font(&self.font_key) {
            layout_book(&self.book, &DynamicMetrics(table), &opts)
        } else {
            layout_book(&self.book, &StaticMetrics, &opts)
        };
        let last = new_layout.pages.len().saturating_sub(1);
        self.index = ((frac * last as f32).round() as usize).min(last);
        self.layout = new_layout;
        self.layout_rotation = layout_rotation;
        let toc_pages = self.layout.toc.len().div_ceil(TOC_PAGE_SIZE).max(1);
        self.toc_page = self.toc_page.min(toc_pages - 1);
    }
}

fn load_settings() -> (i32, i32, i32, i32, bool, bool, bool, i32, i32) {
    let mut font = 48i32;
    let mut line = 125i32;
    let mut margin = 48i32;
    let mut paragraph = 0i32;
    let mut night = false;
    let mut justify = true;
    let mut indent = true;
    let mut spacing = 1i32;
    let mut bold = 0i32;
    if let Ok(s) = fs::read_to_string(SETTINGS_FILE) {
        for raw in s.lines() {
            if let Some((k, v)) = raw.split_once('=') {
                match k.trim() {
                    "font" => font = v.trim().parse().unwrap_or(font),
                    "line" => line = v.trim().parse().unwrap_or(line),
                    "margin" => margin = v.trim().parse().unwrap_or(margin),
                    "para" => paragraph = v.trim().parse().unwrap_or(paragraph),
                    "night" => night = matches!(v.trim(), "1" | "true" | "True"),
                    "justify" => justify = matches!(v.trim(), "1" | "true" | "True"),
                    "indent" => indent = matches!(v.trim(), "1" | "true" | "True"),
                    "spacing" => spacing = v.trim().parse().unwrap_or(spacing),
                    "bold" => bold = v.trim().parse().unwrap_or(bold),
                    _ => {}
                }
            }
        }
    }
    (
        font.clamp(22, 72),
        line.clamp(100, 240),
        margin.clamp(16, 120),
        paragraph.clamp(0, 40),
        night,
        justify,
        indent,
        spacing.clamp(0, 8),
        bold.clamp(0, 2),
    )
}

fn save_settings(st: &ReaderState) {
    if let Some(parent) = Path::new(SETTINGS_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(
        SETTINGS_FILE,
        format!(
            "font={}\nline={}\nmargin={}\npara={}\nnight={}\njustify={}\nindent={}\nspacing={}\nbold={}\n",
            st.font_px,
            st.line_pct,
            st.margin_px,
            st.paragraph_gap_px,
            if st.night { 1 } else { 0 },
            if st.justify { 1 } else { 0 },
            if st.indent { 1 } else { 0 },
            st.letter_spacing_px,
            st.font_bold_level
        ),
    );
}

const ALLOW_LANDSCAPE_FILE: &str = "/mnt/us/kindle-oasis/launcher/config/allow-landscape.txt";
fn load_allow_landscape() -> bool {
    fs::read_to_string(ALLOW_LANDSCAPE_FILE).map(|s| s.trim() == "1").unwrap_or(false)
}
fn save_allow_landscape(enabled: bool) {
    if let Some(parent) = Path::new(ALLOW_LANDSCAPE_FILE).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(ALLOW_LANDSCAPE_FILE, if enabled { "1\n" } else { "0\n" });
}

fn progress_path_for(path: &str) -> PathBuf {
    let mut h = 1469598103934665603u64;
    for b in path.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    PathBuf::from(format!("{PROGRESS_DIR}/{h:016x}.txt"))
}

fn load_progress(file: &Path) -> f32 {
    fs::read_to_string(file)
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0)
}

/// Optional pagination cache stored beside the legacy one-line progress file.
/// Keeping it in a sidecar means an older reader binary can still parse the
/// bookmark after a rollback. It is only trusted when the full layout
/// signature matches; otherwise the reader waits for the authoritative pass.
fn load_progress_cache(file: &Path, expected_signature: &str) -> Option<usize> {
    let meta = fs::read_to_string(file.with_extension("meta")).ok()?;
    let mut lines = meta.lines();
    let pages = lines.next()?.trim().parse::<usize>().ok().filter(|n| *n > 0)?;
    let signature = lines.next()?.trim();
    (signature == expected_signature).then_some(pages)
}

fn progress_signature(
    font_key: &str,
    font_px: i32,
    line_pct: i32,
    margin_px: i32,
    paragraph_gap_px: i32,
    letter_spacing_px: i32,
    justify: bool,
    indent: bool,
    rotation: u32,
) -> String {
    format!(
        "v1:{font_key}:{font_px}:{line_pct}:{margin_px}:{paragraph_gap_px}:{letter_spacing_px}:{}:{}:{rotation}",
        justify as i32, indent as i32
    )
}

fn save_progress(st: &ReaderState) {
    // The preview page count is only a prefix. Persisting a fraction against
    // it would corrupt the saved position before final pagination arrives.
    if st.paginating {
        return;
    }
    let frac = if st.layout.pages.len() > 1 {
        st.index as f32 / (st.layout.pages.len() - 1) as f32
    } else {
        0.0
    };
    if let Some(parent) = st.progress_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&st.progress_file, format!("{frac:.6}\n"));
    let signature = progress_signature(
        &st.font_key,
        st.font_px,
        st.line_pct,
        st.margin_px,
        st.paragraph_gap_px,
        st.letter_spacing_px,
        st.justify,
        st.indent,
        st.layout_rotation,
    );
    let _ = fs::write(
        st.progress_file.with_extension("meta"),
        format!("{}\n{signature}\n", st.layout.pages.len()),
    );
}

fn decode_image_for_display(asset: &model::ImageAsset, target_w: f32, target_h: f32) -> Option<slint::Image> {
    let decoded = image::load_from_memory(&asset.bytes).ok()?;
    let tw = (target_w.ceil() as u32).clamp(1, 1200);
    let th = (target_h.ceil() as u32).clamp(1, 1600);
    let scaled = if decoded.width() > tw || decoded.height() > th {
        decoded.thumbnail(tw, th)
    } else {
        decoded
    };
    let rgba = scaled.to_rgba8();
    let (w, h) = rgba.dimensions();
    let raw = rgba.into_raw();
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    for (i, px) in buffer.make_mut_slice().iter_mut().enumerate() {
        let b = i * 4;
        *px = slint::Rgba8Pixel { r: raw[b], g: raw[b + 1], b: raw[b + 2], a: raw[b + 3] };
    }
    Some(slint::Image::from_rgba8(buffer))
}

fn show_page(app: &ReaderWindow, st: &mut ReaderState) {
    st.last_activity = Instant::now();
    app.set_clock_text(clock::current_hhmm().into());
    app.set_paginating(st.paginating);
    let count = st.layout.pages.len();
    let idx = st.index.min(count.saturating_sub(1));
    app.set_page((idx + 1) as i32);
    app.set_page_count(count as i32);
    app.set_progress_percent(if st.paginating {
        0
    } else if count > 1 {
        ((idx * 100) / (count - 1)) as i32
    } else {
        100
    });
    app.set_body_size(st.font_px as f32);
    app.set_line_factor(st.line_pct as f32 / 100.0);
    app.set_side_padding(st.margin_px as f32);
    app.set_paragraph_gap(st.paragraph_gap_px as f32);
    app.set_night(st.night);
    app.set_justify_text(st.justify);
    app.set_indent_text(st.indent);
    app.set_reader_font_key(st.font_key.clone().into());
    app.set_reader_font_family(font_family(&st.font_key).into());
    app.set_reader_font_label(font_label(&st.font_key).into());
    app.set_extra_spacing((st.letter_spacing_px as f32) * 1.0);
    app.set_font_bold_level(st.font_bold_level);

    let page = &st.layout.pages[idx];
    let lines: Vec<ReaderTextItem> = page
        .texts
        .iter()
        .map(|t: &PositionedText| {
            let g = t.gray;
            ReaderTextItem {
                x: t.x,
                y: t.y,
                w: t.width,
                label: t.text.clone().into(),
                size: t.font_px,
                ink: slint::Color::from_rgb_u8(g, g, g),
                bold: t.bold,
                italic: t.italic,
                spacing: t.letter_spacing,
            }
        })
        .collect();
    app.set_page_lines(slint::ModelRc::new(slint::VecModel::from(lines)));
    let rects: Vec<ReaderRectItem> = page
        .rects
        .iter()
        .map(|r: &PositionedRect| {
            let g = r.gray;
            ReaderRectItem { x: r.x, y: r.y, w: r.width, h: r.height, ink: slint::Color::from_rgb_u8(g, g, g) }
        })
        .collect();
    app.set_page_rects(slint::ModelRc::new(slint::VecModel::from(rects)));

    let mut images: Vec<ReaderImageItem> = Vec::new();
    for img in &page.images {
        let rendered = if let Some(cached) = st.image_cache.get(&img.key) {
            Some(cached.clone())
        } else {
            let decoded = st
                .book
                .images
                .get(&img.key)
                .and_then(|asset| decode_image_for_display(asset, img.width, img.height));
            if let Some(ref d) = decoded {
                if st.image_cache.len() >= 6 {
                    st.image_cache.clear();
                }
                st.image_cache.insert(img.key.clone(), d.clone());
            }
            decoded
        };
        if let Some(source) = rendered {
            images.push(ReaderImageItem {
                x: img.x,
                y: img.y,
                w: img.width,
                h: img.height,
                source,
            });
        }
    }
    app.set_page_images(slint::ModelRc::new(slint::VecModel::from(images)));
}

/// Idle time before replacing the reading page with the current book's cover.
/// Kept well below the stock powerd sleep timeout so the frozen framebuffer
/// already contains the cover when the kernel/panel actually suspend.
const SLEEP_COVER_IDLE: Duration = Duration::from_secs(180);

fn enter_cover_sleep(app: &ReaderWindow, st: &mut ReaderState) {
    if st.sleeping || st.layout.pages.is_empty() {
        return;
    }
    if st.sleep_cover.is_none() {
        if let Some(key) = st.book.cover.as_ref() {
            if let Some(asset) = st.book.images.get(key) {
                st.sleep_cover = decode_image_for_display(asset, 1000.0, 1320.0);
            }
        }
    }
    let has_cover = st.sleep_cover.is_some();
    if let Some(cover) = st.sleep_cover.as_ref() {
        app.set_sleep_cover(cover.clone());
    }
    let title = if st.book.title.trim().is_empty() { "Rust Reader" } else { st.book.title.trim() };
    app.set_sleep_title(truncate_chars(title, 18).into());
    app.set_sleep_has_cover(has_cover);
    app.set_menu_open(false);
    app.set_toc_open(false);
    app.set_chrome_visible(false);
    app.set_sleep_mode(true);
    st.sleeping = true;
    eprintln!(
        "kindle-reader: idle cover screen idle_s={} has_cover={} page={}/{}",
        st.last_activity.elapsed().as_secs(),
        has_cover,
        st.index + 1,
        st.layout.pages.len()
    );
}

fn refresh_toc(app: &ReaderWindow, st: &mut ReaderState) {
    let pages = st.layout.toc.len().div_ceil(TOC_PAGE_SIZE).max(1);
    st.toc_page = st.toc_page.min(pages - 1);
    let start = st.toc_page * TOC_PAGE_SIZE;
    let end = (start + TOC_PAGE_SIZE).min(st.layout.toc.len());
    let current_toc = st.layout.toc
        .iter()
        .enumerate()
        .rev()
        .find(|(_, t)| t.page.map(|p| p <= st.index).unwrap_or(false))
        .map(|(i, _)| i);
    let items: Vec<slint::SharedString> = st.layout.toc[start..end]
        .iter()
        .enumerate()
        .map(|(offset, t)| {
            let indent = "　".repeat(t.depth.min(3));
            let marker = if current_toc == Some(start + offset) { "▶ " } else { "　" };
            format!("{marker}{indent}{}", truncate_chars(&t.title, 28)).into()
        })
        .collect();
    app.set_toc_titles(slint::ModelRc::new(slint::VecModel::from(items)));
    app.set_toc_page_label(
        if st.layout.toc.is_empty() {
            "未识别到目录".to_string()
        } else {
            format!("第 {} / {} 页", st.toc_page + 1, pages)
        }
        .into(),
    );
}

fn change_reader_brightness(delta: i32) {
    let current = brightness::read_status();
    let target = (current.level as i32 + delta).clamp(0, current.max as i32) as u8;
    if target == current.level {
        eprintln!(
            "kindle-reader: reading light at bound level={} max={}",
            current.level, current.max
        );
        return;
    }
    let (ok, status) = brightness::set_level(target, current.max);
    eprintln!(
        "kindle-reader: reading light delta={delta} ok={ok} level={} max={}",
        status.level, status.max
    );
}

#[allow(dead_code)]
fn legacy_sync_main() {
    let started = Instant::now();
    let args: Vec<String> = env::args().collect();
    let path = args.get(1).map(String::as_str).unwrap_or("");
    if path.is_empty() {
        eprintln!("usage: kindle-reader <txt|md|epub|mobi|azw-file>");
        std::process::exit(2);
    }
    eprintln!("kindle-reader: loading {path}");
    let book = match input::load_book(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("kindle-reader: load failed: {e}");
            std::process::exit(1);
        }
    };
    let (font_px, line_pct, margin_px, _paragraph_gap_px, night, _justify, _indent, _spacing, _bold) = load_settings();
    let metrics_font = fontdue::Font::from_bytes(FONT, fontdue::FontSettings::default()).expect("font metrics");
    let opts = LayoutOptions::for_settings(font_px, line_pct, margin_px, night);
    let layout = {
        let metrics = FontdueMetrics { font: &metrics_font };
        layout_book(&book, &metrics, &opts)
    };
    let progress_file = progress_path_for(path);
    let frac = load_progress(&progress_file);
    let last = layout.pages.len().saturating_sub(1);
    let index = ((frac * last as f32).round() as usize).min(last);
    let char_count = book.text_chars();
    let image_count = book.image_count();
    eprintln!(
        "kindle-reader: v9 blocks={} chars={} pages={} images={} placed_images={} placeholders={} toc={} parse_layout_ms={} settings=font{}/line{}/margin{}/night{} resume={:.3}",
        book.blocks.len(),
        char_count,
        layout.pages.len(),
        image_count,
        layout.placed_images,
        layout.image_placeholders,
        layout.toc.len(),
        started.elapsed().as_millis(),
        font_px,
        line_pct,
        margin_px,
        night,
        frac
    );
    let title = if book.title.trim().is_empty() {
        Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Rust Reader".to_string())
    } else {
        book.title.clone()
    };

    // Oasis: first visible frame must clear the paused stock/KUAL panel with GC16.
    let backend = slint_backend_kindle::install(FONT).expect("failed to install Kindle backend");
    backend.full_refresh_handle().request();
    backend.set_power_key_passive();
    // Real suspend-to-RAM after the visual cover has been on the panel for a
    // short guard interval. Periodic RTC wake is only a safety heartbeat; the
    // hardware power key or touch wakes the device immediately.
    let _backend = backend.set_wake_schedule(slint_backend_kindle::WakeSchedule {
        wake_interval: Duration::from_secs(24 * 3600),
        stay_awake: SLEEP_COVER_IDLE + Duration::from_secs(10),
    });
    let app = ReaderWindow::new().expect("failed to create reader window");
    app.set_book_title(truncate_chars(&title, 18).into());

    let state = Rc::new(RefCell::new(ReaderState {
        book: Arc::new(book),
        layout,
        index,
        font_px,
        line_pct,
        margin_px,
        paragraph_gap_px: 0,
        letter_spacing_px: 1,
        font_bold_level: 0,
        night,
        justify: true,
        indent: true,
        progress_file,
        metrics_font: Some(metrics_font),
        toc_page: 0,
        sleeping: false,
        sleep_cover: None,
        last_activity: Instant::now(),
        image_cache: HashMap::new(),
        font_key: "hei".to_string(),
        paginating: false,
        preview_base: 0,
        layout_rotation: 0,
    }));
    show_page(&app, &mut state.borrow_mut());

    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_next_page(move || {
            let mut st = state.borrow_mut();
            if st.index + 1 < st.layout.pages.len() {
                st.index += 1;
                save_progress(&st);
                if let Some(app) = weak.upgrade() {
                    show_page(&app, &mut st);
                }
                eprintln!("kindle-reader: page {}/{}", st.index + 1, st.layout.pages.len());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_prev_page(move || {
            let mut st = state.borrow_mut();
            if st.index > 0 {
                st.index -= 1;
                save_progress(&st);
                if let Some(app) = weak.upgrade() {
                    show_page(&app, &mut st);
                }
                eprintln!("kindle-reader: page {}/{}", st.index + 1, st.layout.pages.len());
            }
        });
    }
    {
        let weak = app.as_weak();
        app.on_toggle_chrome(move || {
            if let Some(app) = weak.upgrade() {
                if app.get_menu_open() {
                    app.set_menu_open(false);
                }
                app.set_chrome_visible(!app.get_chrome_visible());
                eprintln!("kindle-reader: chrome_visible={}", app.get_chrome_visible());
            }
        });
    }
    {
        let weak = app.as_weak();
        app.on_toggle_menu(move || {
            if let Some(app) = weak.upgrade() {
                if app.get_toc_open() {
                    app.set_toc_open(false);
                }
                app.set_menu_open(!app.get_menu_open());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_open_toc(move || {
            if let Some(app) = weak.upgrade() {
                let mut st = state.borrow_mut();
                refresh_toc(&app, &mut st);
                app.set_menu_open(false);
                app.set_toc_open(true);
            }
        });
    }
    {
        let weak = app.as_weak();
        app.on_close_toc(move || {
            if let Some(app) = weak.upgrade() {
                app.set_toc_open(false);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_toc_prev(move || {
            if let Some(app) = weak.upgrade() {
                let mut st = state.borrow_mut();
                st.toc_page = st.toc_page.saturating_sub(1);
                refresh_toc(&app, &mut st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_toc_next(move || {
            if let Some(app) = weak.upgrade() {
                let mut st = state.borrow_mut();
                let pages = st.layout.toc.len().div_ceil(TOC_PAGE_SIZE).max(1);
                st.toc_page = (st.toc_page + 1).min(pages - 1);
                refresh_toc(&app, &mut st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state = state.clone();
        app.on_jump_toc(move |idx| {
            if let Some(app) = weak.upgrade() {
                let mut st = state.borrow_mut();
                let global = st.toc_page * TOC_PAGE_SIZE + idx.max(0) as usize;
                if let Some(item) = st.layout.toc.get(global).cloned() {
                    if let Some(page_idx) = item.page {
                        st.index = page_idx.min(st.layout.pages.len().saturating_sub(1));
                        save_progress(&st);
                        show_page(&app, &mut st);
                    }
                }
                app.set_toc_open(false);
            }
        });
    }

    macro_rules! style_callback {
        ($setter:ident, $body:expr) => {{
            let weak = app.as_weak();
            let state = state.clone();
            let edit: fn(&mut ReaderState) = $body;
            app.$setter(move || {
                let mut st = state.borrow_mut();
                edit(&mut st);
                st.repaginate();
                save_settings(&st);
                save_progress(&st);
                if let Some(app) = weak.upgrade() {
                    show_page(&app, &mut st);
                }
            });
        }};
    }
    style_callback!(on_font_down, |st| st.font_px = (st.font_px - 2).clamp(26, 58));
    style_callback!(on_font_up, |st| st.font_px = (st.font_px + 2).clamp(26, 58));
    style_callback!(on_line_down, |st| st.line_pct = (st.line_pct - 10).clamp(100, 220));
    style_callback!(on_line_up, |st| st.line_pct = (st.line_pct + 10).clamp(100, 220));
    style_callback!(on_margin_down, |st| st.margin_px = (st.margin_px - 8).clamp(24, 96));
    style_callback!(on_margin_up, |st| st.margin_px = (st.margin_px + 8).clamp(24, 96));
    style_callback!(on_toggle_night, |st| st.night = !st.night);

    {
        let state = state.clone();
        app.on_exit_app(move || {
            save_progress(&state.borrow());
            eprintln!("kindle-reader: exit requested");
            let _ = slint::quit_event_loop();
        });
    }

    eprintln!("kindle-reader: entering event loop startup_ms={}", started.elapsed().as_millis());
    if let Err(e) = app.run() {
        eprintln!("kindle-reader: event loop error: {e}");
        std::process::exit(1);
    }
    save_progress(&state.borrow());
    eprintln!("kindle-reader: exited cleanly runtime_ms={}", started.elapsed().as_millis());
}

struct LoadedBook {
    book: Arc<Book>,
    layout: LayoutResult,
    resume: f32,
    font_px: i32,
    line_pct: i32,
    margin_px: i32,
    paragraph_gap_px: i32,
    letter_spacing_px: i32,
    font_bold_level: i32,
    night: bool,
    justify: bool,
    indent: bool,
    progress_file: PathBuf,
    title: String,
    /// First page included in a progressive preview (absolute page index).
    preview_base: usize,
}

enum WorkerMessage {
    Progress(u8, String),
    /// First stable page(s) are ready after parsing; authoritative pagination
    /// is still running in the worker and will arrive later as `Done`.
    Preview(LoadedBook),
    Done(Result<LoadedBook, String>),
}

fn install_handlers(
    app: &ReaderWindow,
    state: Rc<RefCell<ReaderState>>,
    backend: Rc<slint_backend_kindle::KindleBackend>,
    cancel_worker: Arc<AtomicBool>,
) {
    let weak = app.as_weak();
    let st = state.clone();
    app.on_next_page(move || {
        let mut st = st.borrow_mut();
        st.last_activity = Instant::now();
        if st.index + 1 < st.layout.pages.len() {
            st.index += 1;
            save_progress(&st);
            if let Some(app) = weak.upgrade() {
                show_page(&app, &mut st);
            }
            eprintln!("kindle-reader: page {}/{}", st.index + 1, st.layout.pages.len());
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_prev_page(move || {
        let mut st = st.borrow_mut();
        st.last_activity = Instant::now();
        if st.index > 0 {
            st.index -= 1;
            save_progress(&st);
            if let Some(app) = weak.upgrade() {
                show_page(&app, &mut st);
            }
            eprintln!("kindle-reader: page {}/{}", st.index + 1, st.layout.pages.len());
        }
    });
    let weak = app.as_weak();
    let activity = state.clone();
    app.on_toggle_chrome(move || {
        {
            let mut st = activity.borrow_mut();
            st.last_activity = Instant::now();
            if st.paginating {
                return;
            }
        }
        if let Some(app) = weak.upgrade() {
            if app.get_menu_open() {
                app.set_menu_open(false);
            }
            app.set_chrome_visible(!app.get_chrome_visible());
            eprintln!("kindle-reader: chrome_visible={}", app.get_chrome_visible());
        }
    });
    let weak = app.as_weak();
    let activity = state.clone();
    app.on_toggle_menu(move || {
        {
            let mut st = activity.borrow_mut();
            st.last_activity = Instant::now();
            if st.paginating {
                return;
            }
        }
        if let Some(app) = weak.upgrade() {
            if app.get_toc_open() {
                app.set_toc_open(false);
            }
            app.set_menu_open(!app.get_menu_open());
        }
    });
    let weak = app.as_weak();
    app.on_toggle_landscape_rotation(move || {
        if let Some(app) = weak.upgrade() {
            let next = !app.get_allow_landscape();
            app.set_allow_landscape(next);
            slint_backend_kindle::set_allow_landscape(next);
            save_allow_landscape(next);
            eprintln!(
                "kindle-reader: allow_landscape={next} rotation={} saved",
                slint_backend_kindle::device_rotation()
            );
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_open_toc(move || {
        if let Some(app) = weak.upgrade() {
            let mut st = st.borrow_mut();
            st.last_activity = Instant::now();
            if st.paginating {
                return;
            }
            if let Some((idx, _)) = st.layout.toc
                .iter()
                .enumerate()
                .rev()
                .find(|(_, t)| t.page.map(|p| p <= st.index).unwrap_or(false))
            {
                st.toc_page = idx / TOC_PAGE_SIZE;
            }
            refresh_toc(&app, &mut st);
            app.set_menu_open(false);
            app.set_toc_open(true);
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_close_toc(move || {
        st.borrow_mut().last_activity = Instant::now();
        if let Some(app) = weak.upgrade() {
            app.set_toc_open(false);
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_toc_prev(move || {
        if let Some(app) = weak.upgrade() {
            let mut st = st.borrow_mut();
            st.last_activity = Instant::now();
            st.toc_page = st.toc_page.saturating_sub(1);
            refresh_toc(&app, &mut st);
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_toc_next(move || {
        if let Some(app) = weak.upgrade() {
            let mut st = st.borrow_mut();
            st.last_activity = Instant::now();
            let pages = st.layout.toc.len().div_ceil(TOC_PAGE_SIZE).max(1);
            st.toc_page = (st.toc_page + 1).min(pages - 1);
            refresh_toc(&app, &mut st);
        }
    });
    let weak = app.as_weak();
    let st = state.clone();
    app.on_jump_toc(move |idx| {
        if let Some(app) = weak.upgrade() {
            let mut st = st.borrow_mut();
            st.last_activity = Instant::now();
            let global = st.toc_page * TOC_PAGE_SIZE + idx.max(0) as usize;
            if let Some(item) = st.layout.toc.get(global).cloned() {
                if let Some(page_idx) = item.page {
                    st.index = page_idx.min(st.layout.pages.len().saturating_sub(1));
                    save_progress(&st);
                    show_page(&app, &mut st);
                    eprintln!(
                        "kindle-reader: toc jump index={global} title={:?} page={}",
                        item.title,
                        st.index + 1
                    );
                }
            }
            app.set_toc_open(false);
        }
    });
    macro_rules! style_callback {
        ($setter:ident, $body:expr) => {{
            let weak = app.as_weak();
            let state = state.clone();
            let edit: fn(&mut ReaderState) = $body;
            app.$setter(move || {
                let mut st = state.borrow_mut();
                st.last_activity = Instant::now();
                if st.paginating {
                    return;
                }
                edit(&mut st);
                st.repaginate();
                save_settings(&st);
                save_progress(&st);
                if let Some(app) = weak.upgrade() {
                    show_page(&app, &mut st);
                }
            });
        }};
    }
    style_callback!(on_font_down, |st| st.font_px = (st.font_px - 2).clamp(22, 72));
    style_callback!(on_font_up, |st| st.font_px = (st.font_px + 2).clamp(22, 72));
    style_callback!(on_line_down, |st| st.line_pct = (st.line_pct - 10).clamp(100, 240));
    style_callback!(on_line_up, |st| st.line_pct = (st.line_pct + 10).clamp(100, 240));
    style_callback!(on_margin_down, |st| st.margin_px = (st.margin_px - 8).clamp(16, 120));
    style_callback!(on_margin_up, |st| st.margin_px = (st.margin_px + 8).clamp(16, 120));
    style_callback!(on_paragraph_down, |st| st.paragraph_gap_px = (st.paragraph_gap_px - 4).clamp(0, 40));
    style_callback!(on_paragraph_up, |st| st.paragraph_gap_px = (st.paragraph_gap_px + 4).clamp(0, 40));
    style_callback!(on_spacing_down, |st| st.letter_spacing_px = (st.letter_spacing_px - 1).clamp(0, 8));
    style_callback!(on_spacing_up, |st| st.letter_spacing_px = (st.letter_spacing_px + 1).clamp(0, 8));
    style_callback!(on_bold_down, |st| st.font_bold_level = (st.font_bold_level - 1).clamp(0, 2));
    style_callback!(on_bold_up, |st| st.font_bold_level = (st.font_bold_level + 1).clamp(0, 2));
    style_callback!(on_toggle_night, |st| st.night = !st.night);
    style_callback!(on_toggle_justify, |st| st.justify = !st.justify);
    style_callback!(on_toggle_indent, |st| st.indent = !st.indent);
    {
        let activity = state.clone();
        app.on_brightness_up(move || {
            activity.borrow_mut().last_activity = Instant::now();
            change_reader_brightness(1);
        });
    }
    {
        let activity = state.clone();
        app.on_brightness_down(move || {
            activity.borrow_mut().last_activity = Instant::now();
            change_reader_brightness(-1);
        });
    }
    {
        let weak = app.as_weak();
        let gesture_state = state.clone();
        app.on_gesture(move |dx: f32, dy: f32, zone: i32| {
            let Some(app) = weak.upgrade() else { return };
            let mut st = gesture_state.borrow_mut();
            if st.sleeping || app.get_loading() {
                return;
            }
            st.last_activity = Instant::now();
            let ax = dx.abs();
            let ay = dy.abs();
            const SWIPE_MIN_PX: f32 = 84.0;
            // direction: 1 = next page, -1 = previous page, 2 = centre tap chrome.
            let action: i8 = if ay >= SWIPE_MIN_PX && ay > ax * 1.15 {
                // Swipe up advances to the next page (scroll-down convention),
                // swipe down returns to the previous page.
                if dy < 0.0 { 1 } else { -1 }
            } else if ax >= SWIPE_MIN_PX && ax > ay * 1.15 {
                // Swipe left advances, swipe right goes back.
                if dx < 0.0 { 1 } else { -1 }
            } else {
                match zone {
                    0 => -1,
                    2 => 1,
                    _ => 2,
                }
            };
            match action {
                1 => {
                    if st.index + 1 < st.layout.pages.len() {
                        st.index += 1;
                        save_progress(&st);
                        show_page(&app, &mut st);
                        eprintln!("kindle-reader: page {}/{} (gesture swipe/tap)", st.index + 1, st.layout.pages.len());
                    }
                }
                -1 => {
                    if st.index > 0 {
                        st.index -= 1;
                        save_progress(&st);
                        show_page(&app, &mut st);
                        eprintln!("kindle-reader: page {}/{} (gesture swipe/tap)", st.index + 1, st.layout.pages.len());
                    }
                }
                _ => {
                    if st.paginating {
                        return;
                    }
                    if app.get_menu_open() {
                        app.set_menu_open(false);
                    }
                    app.set_chrome_visible(!app.get_chrome_visible());
                    eprintln!("kindle-reader: chrome_visible={}", app.get_chrome_visible());
                }
            }
        });
    }
    {
        let weak = app.as_weak();
        let wake_state = state.clone();
        app.on_wake_from_sleep(move || {
            let mut st = wake_state.borrow_mut();
            st.last_activity = Instant::now();
            if !st.sleeping {
                return;
            }
            st.sleeping = false;
            if let Some(app) = weak.upgrade() {
                app.set_sleep_mode(false);
                show_page(&app, &mut st);
                eprintln!("kindle-reader: woke from cover screen page={}/{}", st.index + 1, st.layout.pages.len());
            }
        });
    }
    {
        let weak = app.as_weak();
        app.on_open_font_menu(move || {
            if let Some(app) = weak.upgrade() {
                app.set_font_menu_open(true);
            }
        });
    }
    {
        let weak = app.as_weak();
        app.on_close_font_menu(move || {
            if let Some(app) = weak.upgrade() {
                app.set_font_menu_open(false);
            }
        });
    }
    {
        let weak = app.as_weak();
        let font_state = state.clone();
        app.on_select_font(move |requested| {
            let mut key = normalize_font_key(requested.as_str()).to_string();
            if !ensure_font_registered(&key, &backend) {
                eprintln!("kindle-reader: select_font fallback to hei; requested={key}");
                key = "hei".to_string();
            }
            let mut st = font_state.borrow_mut();
            st.last_activity = Instant::now();
            if st.paginating {
                eprintln!("kindle-reader: font selection ignored while paginating key={key}");
                return;
            }
            st.font_key = key.clone();
            save_font_key(&key);
            st.repaginate();
            save_settings(&st);
            save_progress(&st);
            if let Some(app) = weak.upgrade() {
                app.set_font_menu_open(false);
                show_page(&app, &mut st);
                eprintln!(
                    "kindle-reader: reading font selected key={key} family={:?} page={}/{}",
                    font_family(&key), st.index + 1, st.layout.pages.len()
                );
            }
        });
    }
    let exit_state = state;
    app.on_exit_app(move || {
        // Stop any background pagination tail before main joins the worker.
        cancel_worker.store(true, Ordering::Relaxed);
        save_progress(&exit_state.borrow());
        eprintln!("kindle-reader: exit requested");
        let _ = slint::quit_event_loop();
    });
}

fn main() {
    let started = Instant::now();
    let args: Vec<String> = env::args().collect();
    let path = args.get(1).map(String::as_str).unwrap_or("");
    if path.is_empty() {
        eprintln!("usage: kindle-reader <txt|md|epub|mobi|azw|azw3-file>");
        std::process::exit(2);
    }
    eprintln!("kindle-reader: loading {path}");
    let (font_px, line_pct, margin_px, paragraph_gap_px, night, justify, indent, letter_spacing_px, font_bold_level) = load_settings();
    let progress_file = progress_path_for(path);

    // Bring up the UI first: the worker thread owns the slow file parsing and
    // layout, while the main thread renders a splash + real progress bar.
    let backend = Rc::new(slint_backend_kindle::install(FONT).expect("failed to install Kindle backend"));
    // Oasis profile: clear the previous stock/KUAL screen on frame 0, and only
    // observe KEY_POWER passively (stock powerd remains the sleep/resume owner).
    backend.full_refresh_handle().request();
    backend.set_power_key_passive();
    let app = ReaderWindow::new().expect("failed to create reader window");
    backend
        .register_font_from_memory(UI_FONT)
        .expect("failed to register reader UI font");
    let mut initial_font_key = load_font_key();
    if !ensure_font_registered(&initial_font_key, &backend) {
        initial_font_key = "hei".to_string();
    }
    app.set_reader_font_key(initial_font_key.clone().into());
    app.set_reader_font_family(font_family(&initial_font_key).into());
    app.set_reader_font_label(font_label(&initial_font_key).into());
    let allow_landscape = load_allow_landscape();
    slint_backend_kindle::set_allow_landscape(allow_landscape);
    app.set_allow_landscape(allow_landscape);
    let display_name = Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    app.set_book_title(truncate_chars(&display_name, 18).into());
    let initial_clock = clock::current_hhmm();
    app.set_clock_text(initial_clock.clone().into());
    app.set_night(night);
    app.set_paragraph_gap(paragraph_gap_px as f32);
    app.set_justify_text(justify);
    app.set_indent_text(indent);
    app.set_extra_spacing(letter_spacing_px as f32);
    app.set_font_bold_level(font_bold_level);
    app.set_loading(true);
    app.set_load_percent(0);
    app.set_load_fraction(0.0);
    app.set_load_message("正在打开…".into());
    app.set_load_file(truncate_chars(&display_name, 30).into());

    let (tx, rx) = std::sync::mpsc::channel::<WorkerMessage>();
    let path_for_worker = path.to_string();
    let preview_tx = tx.clone();
    // Only set when the reader is leaving: the worker checks this at block
    // boundaries so a short preview session never joins a multi-second tail.
    let cancel_worker = Arc::new(AtomicBool::new(false));
    let cancel_for_worker = cancel_worker.clone();
    let worker = std::thread::Builder::new()
        .name("book-loader".to_string())
        .spawn(move || {
            let progress_tx = tx.clone();
            let mut last_reported_progress = 0u8;
            let mut report = move |p: u8, label: &'static str| {
                let p = p.min(99);
                if p <= last_reported_progress {
                    return;
                }
                last_reported_progress = p;
                let _ = progress_tx.send(WorkerMessage::Progress(p, label.to_string()));
            };
            // Ok(None) is the cooperative-cancel path; it sends no Done.
            let result: Result<Option<LoadedBook>, String> = (|| {
                let phase_started = Instant::now();
                let book = Arc::new(input::load_book_with_progress(&path_for_worker, &mut report)?);
                let parse_ms = phase_started.elapsed().as_millis();
                let resume = load_progress(&progress_file);
                eprintln!("kindle-reader: resume_source local={resume:.3}");
                let title = if book.title.trim().is_empty() {
                    Path::new(&path_for_worker)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Rust Reader".to_string())
                } else {
                    book.title.clone()
                };
                let layout_started = Instant::now();
                report(78, "正在排版分页…");
                let mut opts = LayoutOptions::for_settings(font_px, line_pct, margin_px, night);
                opts.paragraph_gap_px = paragraph_gap_px as f32;
                opts.letter_spacing_px = letter_spacing_px as f32;
                opts.prefer_left = !justify;
                opts.suppress_indent = !indent;
                let mut last_percent = 78u8;
                let worker_font_key = load_font_key();
                let worker_font_table = load_external_font(&worker_font_key).map(|(_, table)| table);
                let expected_signature = progress_signature(
                    &worker_font_key,
                    font_px,
                    line_pct,
                    margin_px,
                    paragraph_gap_px,
                    letter_spacing_px,
                    justify,
                    indent,
                    0,
                );
                let cached_total = load_progress_cache(&progress_file, &expected_signature);
                let mut progress_cb = |done: usize, total: usize| {
                    let p = 78u32 + (done as u32 * 19 / total.max(1) as u32);
                    let p = p.min(97) as u8;
                    if p > last_percent {
                        last_percent = p;
                        report(p, "正在排版分页…");
                    }
                };
                // A fresh book previews page 0. A resumed book can preview its
                // exact old page only when the sidecar cache matches every
                // pagination-affecting setting; old/foreign caches fall back
                // to the full pass rather than guessing a passage.
                let resume_base = if resume <= 0.001 {
                    Some(0usize)
                } else {
                    cached_total.map(|total| {
                        ((resume * (total - 1) as f32).round() as usize).min(total - 1)
                    })
                };
                let progressive = resume_base.is_some() && book.blocks.len() >= 2000;
                let preview_base = resume_base.unwrap_or(0);
                eprintln!(
                    "kindle-reader: progress_cache cached_total={cached_total:?} resume_base={preview_base} progressive={progressive}"
                );
                let mut ignore_pages = |_: &[layout::Page]| {};
                let mut preview_sent = false;
                let preview_book = book.clone();
                let mut preview_pages = |ready: &[layout::Page]| {
                    if preview_sent || ready.len() <= preview_base || cancel_for_worker.load(Ordering::Relaxed) {
                        return;
                    }
                    preview_sent = true;
                    let preview_end = (preview_base + 8).min(ready.len());
                    let pages: Vec<layout::Page> = ready[preview_base..preview_end].to_vec();
                    let ready_count = pages.len();
                    let preview = LoadedBook {
                        book: preview_book.clone(),
                        layout: LayoutResult {
                            pages,
                            block_pages: Vec::new(),
                            toc: Vec::new(),
                            placed_images: 0,
                            image_placeholders: 0,
                        },
                        resume,
                        font_px,
                        line_pct,
                        margin_px,
                        paragraph_gap_px,
                        letter_spacing_px,
                        font_bold_level,
                        night,
                        justify,
                        indent,
                        progress_file: progress_file.clone(),
                        title: title.clone(),
                        preview_base,
                    };
                    let _ = preview_tx.send(WorkerMessage::Preview(preview));
                    eprintln!(
                        "kindle-reader: progressive_preview pages={ready_count} layout_elapsed_ms={}",
                        layout_started.elapsed().as_millis()
                    );
                };
                let should_cancel = || cancel_for_worker.load(Ordering::Relaxed);
                let layout = if let Some(table) = worker_font_table {
                    let metrics = DynamicMetrics(table);
                    if progressive {
                        layout_book_controlled(
                            &book, &metrics, &opts, &mut progress_cb, &mut preview_pages, &should_cancel,
                        )
                    } else {
                        layout_book_controlled(
                            &book, &metrics, &opts, &mut progress_cb, &mut ignore_pages, &should_cancel,
                        )
                    }
                } else if progressive {
                    layout_book_controlled(
                        &book, &StaticMetrics, &opts, &mut progress_cb, &mut preview_pages, &should_cancel,
                    )
                } else {
                    layout_book_controlled(
                        &book, &StaticMetrics, &opts, &mut progress_cb, &mut ignore_pages, &should_cancel,
                    )
                };
                let Some(layout) = layout else {
                    eprintln!(
                        "kindle-reader: pagination cancelled layout_ms={} exiting_session=true",
                        layout_started.elapsed().as_millis()
                    );
                    return Ok(None);
                };
                eprintln!(
                    "kindle-reader: phases book_parse_ms={parse_ms} layout_ms={} progressive={}",
                    layout_started.elapsed().as_millis(),
                    progressive
                );
                report(98, "正在准备页面…");
                Ok(Some(LoadedBook {
                    book,
                    layout,
                    resume,
                    font_px,
                    line_pct,
                    margin_px,
                    paragraph_gap_px,
                    letter_spacing_px,
                    font_bold_level,
                    night,
                    justify,
                    indent,
                    progress_file,
                    title,
                    preview_base: 0,
                }))
            })();
            match result {
                Ok(Some(loaded)) => {
                    let _ = tx.send(WorkerMessage::Done(Ok(loaded)));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = tx.send(WorkerMessage::Done(Err(e)));
                }
            }
        })
        .expect("failed to start book loader");

    let weak = app.as_weak();
    let state_slot: Rc<RefCell<Option<Rc<RefCell<ReaderState>>>>> = Rc::new(RefCell::new(None));
    let slot_for_timer = state_slot.clone();
    let done_flag = Rc::new(std::cell::Cell::new(false));
    let done_for_timer = done_flag.clone();
    let backend_for_handlers = backend.clone();
    let cancel_for_main = cancel_worker.clone();
    let timer = Rc::new(slint::Timer::default());
    let timer_for_stop = timer.clone();
    timer.start(
        slint::TimerMode::Repeated,
        // 80 ms keeps the progress splash responsive without waking the CPU
        // 25 times/s while parsing a multi-megabyte book on the single A9.
        Duration::from_millis(80),
        move || {
            if done_for_timer.get() {
                timer_for_stop.stop();
                return;
            }
            let Some(app) = weak.upgrade() else { return };
            let mut preview: Option<LoadedBook> = None;
            let mut finished: Option<Result<LoadedBook, String>> = None;
            let mut latest_progress: Option<(u8, String)> = None;
            loop {
                match rx.try_recv() {
                    Ok(WorkerMessage::Progress(p, message)) => {
                        // Coalesce bursts into one property update per tick.
                        latest_progress = Some((p, message));
                    }
                    Ok(WorkerMessage::Preview(loaded)) => {
                        preview = Some(loaded);
                    }
                    Ok(WorkerMessage::Done(result)) => {
                        finished = Some(result);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = Some(Err("加载线程意外停止".to_string()));
                        break;
                    }
                }
            }
            // Once a preview is on screen the splash is hidden; never dirty it
            // with late pagination percentages during the reading handoff.
            if let Some((p, message)) = latest_progress {
                if slot_for_timer.borrow().is_none() {
                    app.set_load_percent(p as i32);
                    app.set_load_fraction((p as f32 / 100.0).clamp(0.0, 1.0));
                    app.set_load_message(message.into());
                }
            }
            if let Some(result) = finished {
                cancel_worker.store(true, Ordering::Relaxed);
                done_for_timer.set(true);
                // This timer is only for the loading splash/pagination handoff.
                timer_for_stop.stop();
                match result {
                    Ok(loaded) => {
                        let last = loaded.layout.pages.len().saturating_sub(1);
                        let index = ((loaded.resume * last as f32).round() as usize).min(last);
                        let char_count = loaded.book.text_chars();
                        let image_count = loaded.book.image_count();
                        eprintln!(
                            "kindle-reader: v28 blocks={} chars={} pages={} images={} placed_images={} placeholders={} toc={} load_layout_ms={} settings=font{}/line{}/margin{}/para{}/night{}/justify{}/indent{} resume={:.3}",
                            loaded.book.blocks.len(), char_count, loaded.layout.pages.len(), image_count,
                            loaded.layout.placed_images, loaded.layout.image_placeholders, loaded.layout.toc.len(),
                            started.elapsed().as_millis(), loaded.font_px, loaded.line_pct, loaded.margin_px,
                            loaded.paragraph_gap_px, loaded.night, loaded.justify as i32, loaded.indent as i32, loaded.resume
                        );
                        // A preview may already have installed the handlers.
                        // Promote that same state to the authoritative layout
                        // instead of creating a second reader state.
                        if let Some(existing) = slot_for_timer.borrow().as_ref().cloned() {
                            let mut st = existing.borrow_mut();
                            let was_paginating = st.paginating;
                            let preview_offset = st.index;
                            let preview_base = st.preview_base;
                            st.book = loaded.book;
                            st.layout = loaded.layout;
                            st.paginating = false;
                            st.preview_base = 0;
                            st.index = st.index.min(st.layout.pages.len().saturating_sub(1));
                            if was_paginating {
                                // Page 0 was the correct saved anchor; if the
                                // reader already turned pages inside the
                                // preview window, carry that relative offset.
                                st.index = if preview_offset == 0 {
                                    index
                                } else {
                                    (preview_base + preview_offset)
                                        .min(st.layout.pages.len().saturating_sub(1))
                                };
                            }
                            app.set_load_percent(100);
                            app.set_load_fraction(1.0);
                            app.set_loading(false);
                            show_page(&app, &mut st);
                            save_progress(&st);
                            eprintln!(
                                "kindle-reader: progressive_complete pages={} page={}/{} startup_ms={}",
                                st.layout.pages.len(),
                                st.index + 1,
                                st.layout.pages.len(),
                                started.elapsed().as_millis()
                            );
                            return;
                        }
                        app.set_book_title(truncate_chars(&loaded.title, 18).into());
                        app.set_body_size(loaded.font_px as f32);
                        app.set_line_factor(loaded.line_pct as f32 / 100.0);
                        app.set_side_padding(loaded.margin_px as f32);
                        app.set_night(loaded.night);
                        app.set_load_percent(100);
                        app.set_load_fraction(1.0);
                        app.set_load_message("正在准备页面…".into());
                        app.set_loading(false);
                        let reader_state = Rc::new(RefCell::new(ReaderState {
                            book: loaded.book,
                            layout: loaded.layout,
                            index,
                            font_px: loaded.font_px,
                            line_pct: loaded.line_pct,
                            margin_px: loaded.margin_px,
                            paragraph_gap_px: loaded.paragraph_gap_px,
                            letter_spacing_px: loaded.letter_spacing_px,
                            font_bold_level: loaded.font_bold_level,
                            night: loaded.night,
                            justify: loaded.justify,
                            indent: loaded.indent,
                            progress_file: loaded.progress_file,
                            metrics_font: None,
                            toc_page: 0,
                            sleeping: false,
                            sleep_cover: None,
                            last_activity: Instant::now(),
                            image_cache: HashMap::new(),
                            font_key: load_font_key(),
                            paginating: false,
                            preview_base: 0,
                            layout_rotation: 0,
                        }));
                        show_page(&app, &mut reader_state.borrow_mut());
                        install_handlers(
                            &app,
                            reader_state.clone(),
                            backend_for_handlers.clone(),
                            cancel_worker.clone(),
                        );
                        *slot_for_timer.borrow_mut() = Some(reader_state);
                        eprintln!("kindle-reader: entering event loop startup_ms={}", started.elapsed().as_millis());
                    }
                    Err(e) => {
                        eprintln!("kindle-reader: load failed: {e}");
                        app.set_load_percent(0);
                        app.set_load_fraction(0.0);
                        app.set_loading(true);
                        app.set_load_message(format!("打开失败：{}", truncate_chars(&e, 26)).into());
                        // The error splash is terminal here. Keep it visible
                        // briefly, then terminate from an OS thread so the
                        // exclusive session always recovers to stock.
                        std::thread::spawn(|| {
                            std::thread::sleep(Duration::from_secs(3));
                            eprintln!("kindle-reader: forced exit after load failure rc=2");
                            std::process::exit(2);
                        });
                    }
                }
                return;
            }
            if let Some(loaded) = preview {
                if slot_for_timer.borrow().is_some() {
                    return;
                }
                app.set_book_title(truncate_chars(&loaded.title, 18).into());
                app.set_body_size(loaded.font_px as f32);
                app.set_line_factor(loaded.line_pct as f32 / 100.0);
                app.set_side_padding(loaded.margin_px as f32);
                app.set_night(loaded.night);
                app.set_load_percent(100);
                app.set_load_fraction(1.0);
                app.set_loading(false);
                let reader_state = Rc::new(RefCell::new(ReaderState {
                    book: loaded.book,
                    layout: loaded.layout,
                    // Preview page zero is already the saved anchor selected
                    // by the worker from validated progress metadata.
                    index: 0,
                    font_px: loaded.font_px,
                    line_pct: loaded.line_pct,
                    margin_px: loaded.margin_px,
                    paragraph_gap_px: loaded.paragraph_gap_px,
                    letter_spacing_px: loaded.letter_spacing_px,
                    font_bold_level: loaded.font_bold_level,
                    night: loaded.night,
                    justify: loaded.justify,
                    indent: loaded.indent,
                    progress_file: loaded.progress_file,
                    metrics_font: None,
                    toc_page: 0,
                    sleeping: false,
                    sleep_cover: None,
                    last_activity: Instant::now(),
                    image_cache: HashMap::new(),
                    font_key: load_font_key(),
                    paginating: true,
                    preview_base: loaded.preview_base,
                    layout_rotation: 0,
                }));
                show_page(&app, &mut reader_state.borrow_mut());
                install_handlers(
                    &app,
                    reader_state.clone(),
                    backend_for_handlers.clone(),
                    cancel_worker.clone(),
                );
                *slot_for_timer.borrow_mut() = Some(reader_state);
                let pages_ready = slot_for_timer
                    .borrow()
                    .as_ref()
                    .map(|state| state.borrow().layout.pages.len())
                    .unwrap_or(0);
                eprintln!(
                    "kindle-reader: progressive_enter pages_ready={} startup_ms={}",
                    pages_ready,
                    started.elapsed().as_millis()
                );
            }
        },
    );

    // Visual idle screensaver: after the inactivity threshold, replace the
    // last reading page with the current book's cover. The stock powerd keeps
    // its normal suspend timer; when it freezes the framebuffer the cover is
    // already on the e-ink panel. Any touch wakes back to the same page.
    let sleep_timer = slint::Timer::default();
    {
        let weak = app.as_weak();
        let slot = state_slot.clone();
        sleep_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                let Some(app) = weak.upgrade() else { return };
                if app.get_loading() || app.get_sleep_mode() {
                    return;
                }
                let Some(reader_state) = slot.borrow().as_ref().cloned() else { return };
                let mut st = reader_state.borrow_mut();
                if st.last_activity.elapsed() >= SLEEP_COVER_IDLE {
                    enter_cover_sleep(&app, &mut st);
                }
            },
        );
    }

    // Refresh once a second and dirty only the tiny footer text when the
    // displayed HH:MM actually changes. show_page() also refreshes immediately
    // on page turns and sleep/wake transitions.
    let clock_timer = slint::Timer::default();
    {
        let weak = app.as_weak();
        let last_clock = Rc::new(RefCell::new(initial_clock));
        clock_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                let Some(app) = weak.upgrade() else { return };
                let next = clock::current_hhmm();
                if *last_clock.borrow() != next {
                    app.set_clock_text(next.clone().into());
                    *last_clock.borrow_mut() = next;
                }
            },
        );
    }

    // Orientation changes require real relayout: swap page width/height and
    // repaginate the loaded book, keeping the same relative reading position.
    let rotation_timer = slint::Timer::default();
    {
        let weak = app.as_weak();
        let slot = state_slot.clone();
        let last_rotation = Rc::new(RefCell::new(slint_backend_kindle::device_rotation()));
        rotation_timer.start(
            slint::TimerMode::Repeated,
            // Rotation is an occasional event; 2 Hz avoids an extra 3.3 Hz wakeup stream.
            Duration::from_millis(500),
            move || {
                let rotation = slint_backend_kindle::device_rotation();
                if *last_rotation.borrow() == rotation {
                    return;
                }
                let Some(app) = weak.upgrade() else { return };
                let borrowed = slot.borrow();
                let Some(state) = borrowed.as_ref() else { return };
                let mut st = state.borrow_mut();
                // Keep rotation pending until the background pass is final;
                // then this timer observes the mismatch and repaginates the
                // complete book for the new orientation.
                if st.paginating {
                    return;
                }
                *last_rotation.borrow_mut() = rotation;
                st.repaginate();
                if !st.sleeping && !app.get_loading() {
                    show_page(&app, &mut st);
                }
                eprintln!(
                    "kindle-reader: rotation={rotation} relayout landscape={} pages={} page={}/{}",
                    matches!(rotation, 90 | 270),
                    st.layout.pages.len(),
                    st.index + 1,
                    st.layout.pages.len()
                );
            },
        );
    }

    // Hardware power key: awake -> show cover then request real suspend;
    // already showing sleep cover -> wake back to the reading page.
    {
        let weak = app.as_weak();
        let slot = state_slot.clone();
        backend.on_power_key(move || {
            let Some(app) = weak.upgrade() else { return false };
            let Some(reader_state) = slot.borrow().as_ref().cloned() else { return false };
            let mut st = reader_state.borrow_mut();
            if st.sleeping {
                st.sleeping = false;
                st.last_activity = Instant::now();
                app.set_sleep_mode(false);
                show_page(&app, &mut st);
                eprintln!("kindle-reader: power key woke cover screen");
                false
            } else {
                let idle_before = st.last_activity.elapsed().as_secs();
                enter_cover_sleep(&app, &mut st);
                eprintln!("kindle-reader: power key requested sleep (awake_for_s={idle_before})");
                true
            }
        });
    }

    // Oasis hardware page keys (hardware-confirmed): upper KEY_PAGEUP -> next,
    // lower KEY_PAGEDOWN -> previous.
    // The backend opens the evdev node passively; stock services still receive keys.
    {
        let weak = app.as_weak();
        let slot = state_slot.clone();
        backend.on_page_key(move |key| {
            let Some(app) = weak.upgrade() else { return };
            let Some(reader_state) = slot.borrow().as_ref().cloned() else { return };
            let mut st = reader_state.borrow_mut();
            if st.sleeping || app.get_loading() {
                return;
            }
            st.last_activity = Instant::now();
            match key {
                slint_backend_kindle::PageKey::Next => {
                    if st.index + 1 < st.layout.pages.len() {
                        st.index += 1;
                        save_progress(&st);
                        show_page(&app, &mut st);
                        eprintln!(
                            "kindle-reader: page {}/{} (oasis physical key {:?})",
                            st.index + 1,
                            st.layout.pages.len(),
                            key
                        );
                    }
                }
                slint_backend_kindle::PageKey::Previous => {
                    if st.index > 0 {
                        st.index -= 1;
                        save_progress(&st);
                        show_page(&app, &mut st);
                        eprintln!(
                            "kindle-reader: page {}/{} (oasis physical key {:?})",
                            st.index + 1,
                            st.layout.pages.len(),
                            key
                        );
                    }
                }
            }
        });
    }

    // Oasis test-only watchdog. Use an OS thread + process exit rather than a
    // UI timer: if an untested document malforms UI state, the timer callback
    // itself may never run, while this thread still terminates the process so
    // the exclusive-session wrapper can restore stock services.
    if let Ok(raw) = std::env::var("OASIS_READER_AUTO_EXIT_SECS") {
        if let Ok(secs) = raw.parse::<u64>() {
            if secs > 0 {
                eprintln!("kindle-reader: OASIS smoke watchdog armed secs={secs}");
                let _ = std::thread::Builder::new()
                    .name("oasis-reader-watchdog".to_string())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_secs(secs));
                        eprintln!(
                            "kindle-reader: OASIS smoke watchdog auto-exit after {secs}s rc=124"
                        );
                        std::process::exit(124);
                    });
            }
        }
    }

    if let Err(e) = app.run() {
        eprintln!("kindle-reader: event loop error: {e}");
        std::process::exit(1);
    }
    if let Some(reader_state) = state_slot.borrow().as_ref() {
        save_progress(&reader_state.borrow());
    }
    cancel_for_main.store(true, Ordering::Relaxed);
    let _ = worker.join();
    drop(sleep_timer);
    drop(rotation_timer);
    drop(clock_timer);
    drop(timer);
    eprintln!("kindle-reader: exited cleanly runtime_ms={}", started.elapsed().as_millis());
}
