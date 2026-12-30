//! Book loaders: TXT/Markdown, EPUB (rbook) and MOBI6 (mobi + tolerant HTML).

use crate::chapters;
use crate::html::{looks_like_heading_title, parse_html};
use crate::layout::heuristic_toc;
use crate::model::{
    percent_decode, Align, Block, BlockKind, BlockStyle, Book, ImageAsset, RawTocEntry, TextRun,
    TocItem,
};
use crate::style::StyleEngine;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

fn normalize_text(raw: &[u8]) -> String {
    let mut text = String::from_utf8_lossy(raw).into_owned();
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn plain_run(text: String, bold: bool, size_em: f32) -> TextRun {
    TextRun { text, size_em, bold, italic: false, underline: false, gray: 0 }
}

fn plain_pageless_block(text: String, heading: Option<u8>) -> Block {
    let has_cjk = text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    match heading {
        Some(level) => {
            let scale = match level {
                1 => 1.6,
                2 => 1.4,
                3 => 1.25,
                4 => 1.15,
                5 => 1.08,
                _ => 1.0,
            };
            let style = BlockStyle {
                margin_top_em: 0.6,
                margin_bottom_em: 0.3,
                ..BlockStyle::default()
            };
            Block {
                kind: BlockKind::Heading(level),
                runs: vec![plain_run(text, true, scale)],
                style,
                anchors: Vec::new(),
            }
        }
        None => {
            let style = BlockStyle {
                indent_first_em: if has_cjk && !looks_like_heading_title(&text) { Some(2.0) } else { None },
                margin_bottom_em: 0.16,
                ..BlockStyle::default()
            };
            Block {
                kind: BlockKind::Paragraph,
                runs: vec![plain_run(text, false, 1.0)],
                style,
                anchors: Vec::new(),
            }
        }
    }
}

fn load_plain(path: &str, progress: &mut dyn FnMut(u8, &'static str)) -> Result<Book, String> {
    progress(12, "正在读取文本…");
    let raw = fs::read(path).map_err(|e| format!("read failed: {e}"))?;
    let text = normalize_text(&raw);
    let mut blocks = Vec::new();
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    for raw_line in text.lines() {
        let line = raw_line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if ext == "md" {
            let trimmed = line.trim_start();
            let hashes = trimmed.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&hashes)
                && trimmed.chars().nth(hashes).map(|c| c == ' ').unwrap_or(false)
            {
                let title = trimmed[hashes..].trim_start().to_string();
                blocks.push(plain_pageless_block(title, Some(hashes as u8)));
                continue;
            }
        }
        let cleaned = line.trim().to_string();
        if !cleaned.is_empty() {
            blocks.push(plain_pageless_block(cleaned, None));
        }
    }
    if blocks.is_empty() {
        return Err("text file contains no readable text".to_string());
    }
    progress(62, "正在整理章节…");
    let _chapter_breaks = chapters::mark_heuristic_headings(&mut blocks);
    let toc = heuristic_toc(&blocks);
    let title = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Book { title, blocks, images: HashMap::new(), toc, cover: None })
}

fn collect_inline_css(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    // Most Calibre pages have no inline <style>. Scan only '<' positions rather
    // than running a case-fold comparison at every input byte on the ARM core.
    let find_tag = |needle: &[u8], from: usize| -> Option<usize> {
        if from >= bytes.len() || needle.is_empty() || bytes.len() - from < needle.len() {
            return None;
        }
        let mut i = from;
        while i + needle.len() <= bytes.len() {
            let rel = bytes[i..bytes.len() - needle.len() + 1].iter().position(|b| *b == b'<')?;
            i += rel;
            if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
                return Some(i);
            }
            i += 1;
        }
        None
    };
    let mut pos = 0usize;
    while let Some(start) = find_tag(b"<style", pos) {
        let Some(open_end) = bytes[start..].iter().position(|b| *b == b'>').map(|p| start + p) else { break };
        let content_start = open_end + 1;
        let Some(content_end) = find_tag(b"</style", content_start) else { break };
        out.push(html[content_start..content_end].to_string());
        pos = content_end + 8;
    }
    out
}

/// Extract `<link rel="stylesheet" href="...">` targets from one XHTML
/// document. Hrefs stay relative here; the caller resolves them against the
/// document's manifest path.
fn collect_linked_css(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find('<') {
        let start = pos + rel;
        let name_end = start + 5;
        if name_end <= bytes.len()
            && bytes[start + 1..name_end].eq_ignore_ascii_case(b"link")
            && (name_end == bytes.len() || bytes[name_end].is_ascii_whitespace() || bytes[name_end] == b'>' || bytes[name_end] == b'/')
        {
            let mut j = name_end;
            let mut quote: Option<u8> = None;
            while j < bytes.len() {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }
            if j < bytes.len() {
                let tag = &html[name_end..j];
                let lower = tag.to_ascii_lowercase();
                if lower.contains("stylesheet") || lower.contains(".css") {
                    let mut from = 0usize;
                    while let Some(found) = lower[from..].find("href") {
                        let at = from + found;
                        let boundary_ok = at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric();
                        let mut p = at + 4;
                        let mut ok = boundary_ok;
                        while p < lower.len() && lower.as_bytes()[p].is_ascii_whitespace() {
                            p += 1;
                        }
                        if p >= lower.len() || lower.as_bytes()[p] != b'=' {
                            ok = false;
                        } else {
                            p += 1;
                            while p < lower.len() && lower.as_bytes()[p].is_ascii_whitespace() {
                                p += 1;
                            }
                        }
                        if ok && p < lower.len() && (lower.as_bytes()[p] == b'"' || lower.as_bytes()[p] == b'\'') {
                            let q = lower.as_bytes()[p];
                            let vs = p + 1;
                            if let Some(end_rel) = lower.as_bytes()[vs..].iter().position(|b| *b == q) {
                                let href = &tag[vs..vs + end_rel];
                                if !href.trim().is_empty() {
                                    out.push(href.to_string());
                                }
                                break;
                            }
                        }
                        from = at + 4;
                    }
                }
                pos = j + 1;
                continue;
            }
        }
        pos = start + 1;
    }
    out
}

/// Detect a printed table-of-contents XHTML document by its many internal
/// links to *other* spine documents. Regular prose cross-references rarely
/// point to three or more distinct chapter files.
#[allow(dead_code)]
fn is_toc_document(html: &str, doc_path: &str) -> bool {
    let current = doc_path.rsplit('/').next().unwrap_or(doc_path).to_ascii_lowercase();
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut targets: HashSet<String> = HashSet::new();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<a") {
        let start = pos + rel;
        let after = start + 2;
        if bytes.get(after).map(|b| !b.is_ascii_whitespace() && *b != b'>').unwrap_or(true) {
            pos = after;
            continue;
        }
        let Some(end_rel) = lower[after..].find('>') else { break };
        let tag = &lower[after..after + end_rel];
        pos = after + end_rel + 1;
        let Some(hp) = tag.find("href") else { continue };
        let rest = tag[hp + 4..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let value = &rest[1..];
        let Some(endq) = value.find(quote) else { continue };
        let href = &value[..endq];
        if href.starts_with('#') || href.starts_with("http:") || href.starts_with("https:") || href.starts_with("mailto:") || href.starts_with("kindle:") {
            continue;
        }
        let path = href.split('#').next().unwrap_or("").split('?').next().unwrap_or("");
        let path = path.trim_start_matches("./");
        if path.is_empty() || !(path.ends_with(".html") || path.ends_with(".htm") || path.ends_with(".xhtml")) {
            continue;
        }
        if path.eq_ignore_ascii_case(&current) {
            continue;
        }
        targets.insert(path.to_string());
    }
    targets.len() >= 3
}

#[allow(dead_code)]
fn polish_toc_document(blocks: &mut [Block]) {
    for block in blocks {
        if !matches!(block.kind, BlockKind::Paragraph | BlockKind::Heading(_)) {
            continue;
        }
        let title = block.plain_text().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let normalized: String = title.chars().filter(|c| !c.is_whitespace()).collect();
        let is_title = matches!(block.kind, BlockKind::Heading(_))
            || matches!(normalized.as_str(), "目录" | "目錄" | "contents" | "tableofcontents");
        // Printed TOC pages exported by Calibre often use body-style
        // justify + 2em indent for entries and center + 4em indent for the
        // title. Normalise the whole page to true optical centring with no
        // first-line indent and even row spacing.
        block.style.align = Align::Center;
        block.style.indent_first_em = Some(0.0);
        for run in &mut block.runs {
            run.underline = false;
        }
        if is_title {
            block.style.margin_top_em = 0.25;
            block.style.margin_bottom_em = 0.9;
        } else {
            block.style.margin_top_em = 0.08;
            block.style.margin_bottom_em = 0.08;
            block.style.line_height = Some(1.55);
        }
    }
}

fn decode_image_asset(bytes: Vec<u8>) -> Option<ImageAsset> {
    // Layout only needs intrinsic dimensions here. Reading the header avoids
    // fully decoding multi-megabyte PNG/JPEG resources on the load path; the
    // actual pixels are decoded lazily when a page containing them is shown.
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(ImageAsset { bytes, width, height })
}

/// Read and header-decode manifest images. This is intentionally independent
/// of spine parsing: on the single-core Oasis the eMMC reads are slow enough
/// that a background reader overlaps them with foreground HTML work instead of
/// adding the whole resource phase before the spine starts.
fn read_epub_image_assets(epub: &rbook::Epub) -> HashMap<String, ImageAsset> {
    let started = Instant::now();
    let mut assets: HashMap<String, ImageAsset> = HashMap::new();
    for entry in epub.manifest().iter() {
        let media = entry.media_type().to_ascii_lowercase();
        if !media.starts_with("image/") {
            continue;
        }
        let key = entry.href().path().decode().into_owned();
        if let Ok(bytes) = entry.read_bytes() {
            if let Some(asset) = decode_image_asset(bytes) {
                assets.insert(key, asset);
            }
        }
    }
    eprintln!(
        "kindle-reader: epub_image_prefetch ms={} assets={}",
        started.elapsed().as_millis(),
        assets.len()
    );
    assets
}

fn load_epub(path: &str, progress: &mut dyn FnMut(u8, &'static str)) -> Result<Book, String> {
    let phase_total = Instant::now();
    progress(8, "正在读取 EPUB…");
    let phase_open = Instant::now();
    let epub = rbook::Epub::open(path).map_err(|e| format!("epub open failed: {e}"))?;
    let open_ms = phase_open.elapsed().as_millis();
    progress(15, "正在解析样式与图片…");
    let phase_resources = Instant::now();
    // Use a second archive handle for images so the foreground spine reader
    // is not serialized behind the image loop by rbook's per-archive mutex.
    // The worker opens and drops its own Epub entirely inside its thread.
    let image_path = path.to_string();
    let image_thread = std::thread::Builder::new()
        .name("epub-images".to_string())
        .spawn(move || -> (HashMap<String, ImageAsset>, u128) {
            let started = Instant::now();
            let assets = match rbook::Epub::open(&image_path) {
                Ok(worker_epub) => read_epub_image_assets(&worker_epub),
                Err(e) => {
                    eprintln!("kindle-reader: epub_image_prefetch open_failed={e}");
                    HashMap::new()
                }
            };
            (assets, started.elapsed().as_millis())
        })
        .ok();
    // Stylesheets are scoped per spine document (each XHTML links the CSS it
    // uses). Applying every manifest CSS globally lets cover-only or
    // appendices-only rules leak into unrelated chapters.
    let mut css_assets: HashMap<String, String> = HashMap::new();
    for entry in epub.manifest().iter() {
        let media = entry.media_type().to_ascii_lowercase();
        if media == "text/css" {
            if let Ok(css) = entry.read_str() {
                css_assets.insert(entry.href().path().decode().into_owned(), css);
            }
        }
    }
    let css_ms = phase_resources.elapsed().as_millis();
    let resources_ms;
    // Inline <style> blocks are historically common in EPUB2 books.
    progress(24, "正在解析 EPUB 正文…");
    let mut inline_css_count = 0usize;
    let mut map_time = Duration::ZERO;
    let mut scan_time = Duration::ZERO;
    let spine_total = epub.reader().len().max(1);
    let cover_key = epub
        .manifest()
        .cover_image()
        .map(|e| e.href().path().decode().into_owned());
    let title = epub
        .metadata()
        .title()
        .map(|t| t.value().to_string())
        .unwrap_or_default();
    let mut raw_toc: Vec<RawTocEntry> = Vec::new();
    if let Some(root) = epub.toc().contents() {
        for entry in root.flatten() {
            let label = entry.label().trim();
            if label.is_empty() {
                continue;
            }
            raw_toc.push(RawTocEntry {
                title: label.to_string(),
                depth: entry.depth().saturating_sub(1),
                href: entry.href().map(|h| h.as_str().to_string()).unwrap_or_default(),
            });
        }
    }
    let mut book = Book { title, ..Book::default() };
    let mut doc_starts: HashMap<String, usize> = HashMap::new();
    let mut doc_ranges: HashMap<String, std::ops::Range<usize>> = HashMap::new();
    let mut pending_empty_docs: Vec<String> = Vec::new();
    let mut engine_cache: HashMap<Vec<String>, StyleEngine> = HashMap::new();
    let mut anchors: HashMap<String, usize> = HashMap::new();
    let mut used_images: HashSet<String> = HashSet::new();
    let mut spine_parts = 0usize;
    let phase_spine = Instant::now();
    let mut inline_css_time = Duration::ZERO;
    let mut parse_html_time = Duration::ZERO;
    let mut part_iterator = epub.reader().enumerate();
    loop {
        let phase_next = Instant::now();
        let Some((part_index, part)) = part_iterator.next() else { break };
        map_time += phase_next.elapsed();
        progress((26 + 44 * part_index / spine_total).min(70) as u8, "正在解析 EPUB 正文…");
        let data = part.map_err(|e| format!("epub read failed: {e}"))?;
        let doc_path = data.manifest_entry().href().path().decode().into_owned();
        let before = book.blocks.len();
        // Load only the stylesheets this XHTML links. Cache the parsed engine
        // by the ordered stylesheet list: 1000+ Calibre chapters usually link
        // the same one or two CSS files; rebuilding/parsing CSS for every leaf
        // would slow startup. Inline <style> is cloned in for this document
        // only and never leaks into later chapters.
        let doc_html = data.content();
        let phase_scan = Instant::now();
        let linked_keys: Vec<String> = if doc_html.contains("<link") || doc_html.contains("<LINK") || doc_html.contains("<Link") {
            collect_linked_css(doc_html)
                .into_iter()
                .map(|href| crate::model::resolve_path(&doc_path, href.trim()))
                .collect()
        } else {
            Vec::new()
        };
        scan_time += phase_scan.elapsed();
        let base_engine = engine_cache.entry(linked_keys.clone()).or_insert_with(|| {
            let mut e = StyleEngine::new();
            for key in &linked_keys {
                if let Some(css) = css_assets.get(key) {
                    e.add_css(css);
                }
            }
            e
        });
        let phase_inline = Instant::now();
        let inline_styles = if doc_html.contains("<style") || doc_html.contains("<STYLE") || doc_html.contains("<Style") {
            collect_inline_css(doc_html)
        } else {
            Vec::new()
        };
        inline_css_count += inline_styles.len();
        inline_css_time += phase_inline.elapsed();
        let phase_parse = Instant::now();
        let parsed = if inline_styles.is_empty() {
            parse_html(doc_html, &doc_path, base_engine, before)
        } else {
            let mut doc_engine = base_engine.clone();
            for css in &inline_styles {
                doc_engine.add_css(css);
            }
            parse_html(doc_html, &doc_path, &doc_engine, before)
        };
        parse_html_time += phase_parse.elapsed();
        if parsed.blocks.is_empty() {
            // Image/SVG-only or empty leaves (cover, title page, decorative
            // page) have no blocks of their own. Point TOC entries landing
            // there at the next readable document instead of dropping them.
            pending_empty_docs.push(doc_path.clone());
            continue;
        }
        spine_parts += 1;
        let end = before + parsed.blocks.len();
        doc_starts.entry(doc_path.clone()).or_insert(before);
        for empty in pending_empty_docs.drain(..) {
            doc_starts.entry(empty).or_insert(before);
        }
        doc_ranges.insert(doc_path.clone(), before..end);
        anchors.extend(parsed.anchors);
        for b in &parsed.blocks {
            if let BlockKind::Image { key, .. } = &b.kind {
                used_images.insert(key.clone());
            }
        }
        book.blocks.extend(parsed.blocks);
    }
    if !pending_empty_docs.is_empty() {
        let tail = book.blocks.len().saturating_sub(1);
        for empty in pending_empty_docs.drain(..) {
            doc_starts.entry(empty).or_insert(tail);
        }
    }
    let spine_ms = phase_spine.elapsed().as_millis();
    // Images are not needed to parse XHTML, so their read/decode overlapped the
    // whole spine pass. Join before finish/TOC and layout need image extents.
    let phase_join = Instant::now();
    let (mut assets, prefetch_ms) = image_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_else(|| {
            eprintln!("kindle-reader: epub_image_prefetch unavailable; loading images in foreground");
            (HashMap::new(), 0)
        });
    let images_wait_ms = phase_join.elapsed().as_millis();
    if assets.is_empty() && prefetch_ms == 0 {
        assets = read_epub_image_assets(&epub);
        resources_ms = css_ms + phase_join.elapsed().as_millis();
    } else {
        resources_ms = prefetch_ms;
    }
    let _ = images_wait_ms;
    let _ = css_ms;
    let img_assets = assets.len();
    let phase_finish = Instant::now();
    progress(72, "正在定位目录与章节…");
    if book.blocks.is_empty() {
        return Err("epub contains no readable blocks".to_string());
    }
    // A cover illustration occupies its own page; the next chapter starts on
    // a fresh page instead of squeezing a heading below the cover.
    let first_is_cover = cover_key.as_ref().map(|cover| {
        matches!(book.blocks.first().map(|b| &b.kind), Some(BlockKind::Image { key, .. }) if key == cover)
    }).unwrap_or(false);
    if first_is_cover {
        if let Some(second) = book.blocks.get_mut(1) {
            second.style.page_break_before = true;
        }
    }
    if let Some(ck) = cover_key.clone() {
        book.cover = Some(ck.clone());
        if !used_images.contains(&ck) && assets.contains_key(&ck) {
            let style = BlockStyle {
                align: Align::Center,
                margin_bottom_em: 0.3,
                ..BlockStyle::default()
            };
            book.blocks.insert(
                0,
                Block {
                    kind: BlockKind::Image {
                        key: ck.clone(),
                        alt: "封面".to_string(),
                        width_em: None,
                        width_percent: None,
                        height_em: None,
                        height_percent: None,
                        max_width_em: None,
                        max_width_percent: None,
                        max_height_em: None,
                        max_height_percent: None,
                    },
                    runs: Vec::new(),
                    style,
                    anchors: Vec::new(),
                },
            );
            if let Some(next) = book.blocks.get_mut(1) {
                next.style.page_break_before = true;
            }
            for v in anchors.values_mut() {
                *v += 1;
            }
            for v in doc_starts.values_mut() {
                *v += 1;
            }
            for range in doc_ranges.values_mut() {
                range.start += 1;
                range.end += 1;
            }
            used_images.insert(ck);
        }
    }
    book.images = assets
        .into_iter()
        .filter(|(k, _)| used_images.contains(k))
        .collect();
    // Resolve official NCX/nav destinations against parsed element ids, not
    // against TOC label text. Only fall back when no official target resolves.
    let mut resolved = 0usize;
    let mut unresolved = 0usize;
    let mut official_targets: Vec<usize> = Vec::new();
    for raw in raw_toc {
        let (path_part, fragment) = match raw.href.split_once('#') {
            Some((p, f)) => (p, Some(percent_decode(f))),
            None => (raw.href.as_str(), None),
        };
        let path_clean = path_part.split('?').next().unwrap_or("");
        let doc = percent_decode(path_clean);
        let target = match fragment {
            Some(frag) if !frag.is_empty() => anchors.get(&crate::model::anchor_key(&doc, &frag)).copied(),
            _ => doc_starts.get(&doc).copied().map(|start| {
                // Calibre/EPUB spine files can begin with the tail of a
                // printed table of contents before the real chapter title.
                // For official entries without a fragment, refine the
                // destination to the block matching the official label.
                doc_ranges
                    .get(&doc)
                    .and_then(|range| chapters::find_title_block(&book.blocks, range.clone(), &raw.title))
                    .unwrap_or(start)
            }),
        };
        if target.is_some() {
            resolved += 1;
            if let Some(index) = target {
                official_targets.push(index);
            }
        } else {
            unresolved += 1;
        }
        book.toc.push(TocItem { title: raw.title, depth: raw.depth, block: target, official: true });
    }
    if resolved == 0 {
        book.toc = heuristic_toc(&book.blocks);
    } else {
        // Keep only entries that can actually navigate; an unclickable row is
        // worse than omitting a broken NCX point.
        book.toc.retain(|t| t.block.is_some());
    }
    let chapter_breaks = if resolved == 0 {
        chapters::mark_heuristic_headings(&mut book.blocks)
    } else {
        chapters::mark_targets(&mut book.blocks, &official_targets)
    };
    let finish_ms = phase_finish.elapsed().as_millis();
    eprintln!(
        "kindle-reader: epub_phases open_ms={open_ms} resources_ms={resources_ms}(assets={img_assets} css_ms={css_ms} overlap_wait_ms={images_wait_ms}) spine_ms={spine_ms}(map_ms={:.3} scan_ms={:.3} inline_css_ms={:.3} parse_html_ms={:.3}) finish_ms={finish_ms} total_ms={}",
        map_time.as_secs_f64() * 1000.0,
        scan_time.as_secs_f64() * 1000.0,
        inline_css_time.as_secs_f64() * 1000.0,
        parse_html_time.as_secs_f64() * 1000.0,
        phase_total.elapsed().as_millis()
    );
    eprintln!(
        "kindle-reader: epub spine_parts={} blocks={} images_used={} assets={} css_inline={} toc_resolved={} toc_unresolved={} toc_mode={} chapter_page_breaks={}",
        spine_parts,
        book.blocks.len(),
        used_images.len(),
        book.images.len(),
        inline_css_count,
        resolved,
        unresolved,
        if resolved == 0 { "heuristic" } else { "official" },
        chapter_breaks
    );
    Ok(book)
}

/// Convert MOBI6 NCX entries into the reader's TOC model. NCX `pos` values
/// point at or just before the chapter markup; anchors injected at those byte
/// offsets give the nearest following block, then an exact title lookup in
/// the range up to the next NCX target snaps the entry onto its real heading.
fn build_official_mobi_toc(
    entries: &[crate::mobi_indx::NcxEntry],
    anchors: &HashMap<String, usize>,
    blocks: &[Block],
) -> (Vec<TocItem>, usize, usize, usize) {
    let mut anchor_blocks: Vec<Option<usize>> = Vec::with_capacity(entries.len());
    for e in entries {
        let block = e.pos.and_then(|p| {
            let id = format!("ncxpos{p}");
            anchors.get(&crate::model::anchor_key("mobi", &id)).copied()
        });
        anchor_blocks.push(block);
    }
    let mut out = Vec::new();
    let mut unresolved = 0usize;
    let mut title_matched = 0usize;
    let mut anchor_fallback = 0usize;
    for (i, e) in entries.iter().enumerate() {
        let title = crate::html::decode_entities(e.title.trim())
            .replace(['\u{00a0}', '\u{3000}'], " ");
        let title = title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        let target = anchor_blocks[i].map(|ab| {
            let mut upper = blocks.len();
            for nb in anchor_blocks.iter().skip(i + 1).flatten() {
                if *nb > ab {
                    upper = *nb;
                    break;
                }
            }
            let end = upper.max(ab + 1).min(blocks.len());
            match chapters::find_title_block(blocks, ab..end, &title) {
                Some(found) => {
                    title_matched += 1;
                    found
                }
                None => {
                    anchor_fallback += 1;
                    ab
                }
            }
        });
        if target.is_none() {
            unresolved += 1;
        }
        out.push(TocItem { title, depth: e.depth, block: target, official: true });
    }
    (out, unresolved, title_matched, anchor_fallback)
}

fn load_mobi(path: &str, progress: &mut dyn FnMut(u8, &'static str)) -> Result<Book, String> {
    progress(10, "正在读取 MOBI 正文…");
    let parsed = mobi::Mobi::from_path(path).map_err(|e| format!("mobi open failed: {e:?}"))?;
    if !matches!(parsed.encryption(), mobi::headers::Encryption::No) {
        return Err("encrypted MOBI is not supported".to_string());
    }
    let version = parsed.metadata.mobi.format_version;
    let title = parsed.title();
    // The mobi 0.8.0 helper `content_as_string_lossy()` can stop PalmDOC
    // decompression early (it compares compressed position with the smaller
    // early output length). Use our validated PalmDOC decoder over the readable
    // text records instead, then decode the concatenated byte stream as UTF-8.
    let raw_records = parsed.raw_records();
    let records = raw_records.records();
    let readable = parsed.readable_records_range();
    let start = readable.start.min(records.len());
    let end = readable.end.min(records.len());
    // The real record-0 header fields (the mobi crate zero-fills the parsed
    // header area in its owned buffer). `extra_flags` tells us how many
    // trailing metadata bytes each text record carries; they are not text and
    // must be removed before decompression so filepos/NCX offsets stay valid.
    let (ncx_index, text_code, extra_flags) =
        crate::mobi_indx::read_mobi_header_fields(path).unwrap_or((u32::MAX, 65001, 0));
    let mut raw_bytes: Vec<u8> = Vec::with_capacity(
        (parsed.metadata.palmdoc.text_length as usize).max(records.len().saturating_sub(start)),
    );
    match parsed.compression() {
        mobi::headers::Compression::No => {
            for rec in &records[start..end] {
                let trail = crate::mobi_indx::trailing_entry_size(rec.content, extra_flags);
                raw_bytes.extend_from_slice(&rec.content[..rec.content.len().saturating_sub(trail)]);
            }
        }
        mobi::headers::Compression::PalmDoc => {
            for rec in &records[start..end] {
                let trail = crate::mobi_indx::trailing_entry_size(rec.content, extra_flags);
                let text = &rec.content[..rec.content.len().saturating_sub(trail)];
                raw_bytes.extend_from_slice(&crate::kf8::palmdoc_decompress(text));
            }
        }
        mobi::headers::Compression::Huff => {
            return Err("MOBI HUFF/CDIC compression is not supported yet".to_string());
        }
    }
    // Official navigation: NCX `pos` values are byte offsets into the
    // decompressed text. Inject named anchors at those offsets before the
    // HTML parse so each NCX entry can be resolved to a concrete block.
    let ncx_entries = if ncx_index != u32::MAX {
        let record_slices: Vec<&[u8]> = records.iter().map(|r| r.content).collect();
        crate::mobi_indx::read_ncx(&record_slices, ncx_index as usize, text_code)
    } else {
        None
    };
    let anchor_positions: Vec<usize> = ncx_entries
        .as_ref()
        .map(|es| {
            es.iter()
                .filter_map(|e| e.pos)
                .filter(|&p| p < raw_bytes.len())
                .collect()
        })
        .unwrap_or_default();
    if !anchor_positions.is_empty() {
        raw_bytes = crate::mobi_indx::inject_pos_anchors(&raw_bytes, &anchor_positions);
    }
    // PalmDOC records are normally valid UTF-8. Take ownership of the byte
    // buffer directly instead of copying it through Cow::into_owned, then
    // filter NUL/control/replacement characters in place.
    // The mobi crate can expose a few trailing bytes after the real MOBI6
    // text stream (INDX/EOF residue decoded lossily). Strip NUL/replacement
    // characters before handing the tolerant HTML parser a document.
    let mut raw = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    raw.retain(|c| c != '\0' && c != '\u{fffd}' && (!c.is_control() || matches!(c, '\n' | '\r' | '\t')));
    progress(28, "正在解析 MOBI 排版…");
    let engine = StyleEngine::new();
    let parsed_html = parse_html(&raw, "mobi", &engine, 0);
    let mut blocks = parsed_html.blocks;
    if blocks.is_empty() {
        return Err("mobi contains no readable blocks".to_string());
    }
    let mut used_images: HashSet<String> = HashSet::new();
    for b in &blocks {
        if let BlockKind::Image { key, .. } = &b.kind {
            used_images.insert(key.clone());
        }
    }
    progress(62, "正在读取 MOBI 插图…");
    let records = parsed.raw_records();
    let first_image = parsed.metadata.mobi.first_image_index as usize;
    let mut images = HashMap::new();
    for key in &used_images {
        let Some(n) = key.strip_prefix("mobi-image:").and_then(|s| s.parse::<u32>().ok()) else { continue };
        if n == 0 {
            continue;
        }
        let record_index = first_image + (n as usize - 1);
        if let Some(rec) = records.records().get(record_index) {
            if let Some(asset) = decode_image_asset(rec.content.to_vec()) {
                eprintln!("kindle-reader: mobi image recindex={} record={} {}x{}", n, record_index, asset.width, asset.height);
                images.insert(key.clone(), asset);
            }
        }
    }
    let mut book = Book { title, blocks: std::mem::take(&mut blocks), images, toc: Vec::new(), cover: None };
    let _chapter_breaks = chapters::mark_heuristic_headings(&mut book.blocks);
    let heuristic = heuristic_toc(&book.blocks);
    let (official, official_unresolved, official_matched, official_fallback) = match ncx_entries.as_ref() {
        Some(entries) => build_official_mobi_toc(entries, &parsed_html.anchors, &book.blocks),
        None => (Vec::new(), 0, 0, 0),
    };
    let official_count = official.len();
    let used_official = !official.is_empty();
    let mut official_breaks = 0usize;
    if used_official {
        // Like the EPUB official-nav path: entries backed by a concrete block
        // begin a fresh page so a jump lands on the chapter opening, not on
        // the tail of the previous chapter sharing its page.
        let targets: Vec<usize> = official.iter().filter_map(|t| t.block).collect();
        official_breaks = chapters::mark_targets(&mut book.blocks, &targets);
    }
    book.toc = if used_official { official } else { heuristic.clone() };
    eprintln!(
        "kindle-reader: mobi format_version={} blocks={} image_refs={} images_loaded={} toc_heuristic={} toc_official={} toc_official_unresolved={} toc_official_matched={} toc_official_fallback={} toc_used_official={} toc={} official_breaks={}",
        version,
        book.blocks.len(),
        used_images.len(),
        book.images.len(),
        heuristic.len(),
        official_count,
        official_unresolved,
        official_matched,
        official_fallback,
        used_official,
        book.toc.len(),
        official_breaks
    );
    Ok(book)
}

fn load_kf8(path: &str, progress: &mut dyn FnMut(u8, &'static str)) -> Result<Book, String> {
    progress(10, "正在解包 KF8…");
    let unpacked = crate::kf8::unpack_file(path)?;
    // Each KF8 part links only the flow(s) it uses (`kindle:flow:NNNN`).
    // Applying every flow globally is wrong: cover-only sheets commonly hide
    // h1..h6/p text (`display:none`) and would erase the whole book.
    let mut css_flow_usable: Vec<bool> = Vec::with_capacity(unpacked.extra_flows.len());
    for flow in &unpacked.extra_flows {
        let lower_sample: String = String::from_utf8_lossy(&flow[..flow.len().min(2048)]).to_ascii_lowercase();
        let usable = !lower_sample.contains("<svg") && std::str::from_utf8(flow).is_ok();
        css_flow_usable.push(usable);
    }
    let css_flows = css_flow_usable.iter().filter(|x| **x).count();
    let mut book = Book { title: unpacked.title.clone(), ..Book::default() };
    let mut used_images: HashSet<String> = HashSet::new();
    let mut part_ranges: Vec<(usize, usize)> = Vec::with_capacity(unpacked.parts.len());
    let parts_total = unpacked.parts.len().max(1);
    for (idx, raw_part) in unpacked.parts.iter().enumerate() {
        progress((26 + 44 * idx / parts_total).min(70) as u8, "正在解析 KF8 章节…");
        let decoded = String::from_utf8_lossy(raw_part);
        // Resolve `kindle:flow:NNNN` stylesheet references (1-based flow
        // numbering maps to extra_flows[NNNN-1]).
        let mut part_engine = StyleEngine::new();
        let mut seen_flows: Vec<usize> = Vec::new();
        let mut rest: &str = decoded.as_ref();
        while let Some(at) = rest.find("kindle:flow:") {
            let after = &rest[at + "kindle:flow:".len()..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                if n >= 1 && !seen_flows.contains(&n) {
                    seen_flows.push(n);
                }
            }
            rest = after;
        }
        for n in seen_flows {
            let fi = n - 1;
            if css_flow_usable.get(fi).copied().unwrap_or(false) {
                if let Ok(css) = std::str::from_utf8(&unpacked.extra_flows[fi]) {
                    part_engine.add_css(css);
                }
            }
        }
        // Borrow valid UTF-8 directly; only soft-hyphen removal allocates.
        let text: Cow<'_, str> = if decoded.contains('\u{00ad}') {
            Cow::Owned(decoded.replace('\u{00ad}', ""))
        } else {
            decoded
        };
        let doc_path = format!("/kf8/part{idx:04}.xhtml");
        let before = book.blocks.len();
        let parsed = parse_html(&text, &doc_path, &part_engine, before);
        for b in &parsed.blocks {
            if let BlockKind::Image { key, .. } = &b.kind {
                used_images.insert(key.clone());
            }
        }
        book.blocks.extend(parsed.blocks);
        part_ranges.push((before, book.blocks.len()));
    }
    if book.blocks.is_empty() {
        return Err("KF8 contains no readable blocks".to_string());
    }
    progress(74, "正在加载 KF8 插图…");
    for key in &used_images {
        let Some(n) = key.strip_prefix("kf8-image:").and_then(|s| s.parse::<usize>().ok()) else { continue };
        if n == 0 {
            continue;
        }
        if let Some(record) = unpacked.resources.get(n - 1) {
            if let Some(asset) = decode_image_asset(record.clone()) {
                eprintln!("kindle-reader: kf8 image embed={n} {}x{}", asset.width, asset.height);
                book.images.insert(key.clone(), asset);
            }
        }
    }
    let chapter_breaks = chapters::mark_heuristic_headings(&mut book.blocks);
    let heuristic = heuristic_toc(&book.blocks);
    // Official KF8 NCX: each entry names a destination skeleton/part. Prefer
    // the heading inside that part; omnibus files with stale NCX offsets fall
    // back to a monotonic forward search over later parts, skipping printed
    // TOC listings so the real chapter opening wins.
    let mut official: Vec<TocItem> = Vec::new();
    let mut official_unresolved = 0usize;
    let mut official_matched = 0usize;
    let mut official_fallback = 0usize;
    let block_count = book.blocks.len();
    let listing = chapters::toc_listing_mask(&book.blocks);
    let mut fallback_flags: Vec<bool> = Vec::new();
    let mut cursor = 0usize;
    for e in &unpacked.official_toc {
        let title = crate::html::decode_entities(e.title.trim()).replace(['\u{00a0}', '\u{3000}'], " ");
        let title = title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        let mut target = None;
        let mut is_fallback = false;
        if block_count > 0 {
            if let Some((s, en)) = e.part.and_then(|p| part_ranges.get(p)).copied() {
                if s < en {
                    if let Some(found) = chapters::find_title_block(&book.blocks, s..en, &title) {
                        if found >= cursor {
                            target = Some(found);
                            official_matched += 1;
                        }
                    }
                }
            }
            if target.is_none() && cursor < block_count {
                let mut found = chapters::find_title_block_skipping(&book.blocks, cursor..block_count, &title, &listing);
                if found.is_none() {
                    found = chapters::find_title_block_strict(&book.blocks, cursor..block_count, &title);
                }
                if let Some(f) = found {
                    target = Some(f);
                    official_matched += 1;
                }
            }
            if target.is_none() {
                // Image-only/untitled destination, or a parent entry whose
                // NCX position duplicates its first child. Keep a provisional
                // cursor; the reverse pass below points it at the next
                // concretely mapped entry (its first child/section start).
                target = Some(cursor.min(block_count - 1));
                official_fallback += 1;
                is_fallback = true;
            }
        } else {
            official_unresolved += 1;
        }
        if let Some(t) = target {
            if t > cursor {
                cursor = t;
            }
        }
        official.push(TocItem { title, depth: e.depth, block: target, official: true });
        fallback_flags.push(is_fallback);
    }
    if block_count > 0 {
        let mut next_target: Option<usize> = None;
        for i in (0..official.len()).rev() {
            if fallback_flags.get(i).copied().unwrap_or(false) {
                if let Some(t) = next_target {
                    official[i].block = Some(t);
                }
            } else if official[i].block.is_some() {
                next_target = official[i].block;
            }
        }
    }
    let official_count = official.len();
    let used_official = !official.is_empty();
    let mut official_breaks = 0usize;
    if used_official {
        let targets: Vec<usize> = official.iter().filter_map(|t| t.block).collect();
        official_breaks = chapters::mark_targets(&mut book.blocks, &targets);
    }
    book.toc = if used_official { official } else { heuristic.clone() };
    eprintln!(
        "kindle-reader: kf8 raw_ml={} text_records={} records_repaired={} skeletons={} fragments={} parts={} css_flows={} blocks={} image_refs={} images_loaded={} toc_heuristic={} toc_official={} toc_official_unresolved={} toc_official_matched={} toc_official_fallback={} toc_used_official={} toc={} chapter_page_breaks={} official_breaks={}",
        unpacked.raw_ml.len(),
        unpacked.text_records,
        unpacked.repaired_records,
        unpacked.skeleton_count,
        unpacked.fragment_count,
        unpacked.parts.len(),
        css_flows,
        book.blocks.len(),
        used_images.len(),
        book.images.len(),
        heuristic.len(),
        official_count,
        official_unresolved,
        official_matched,
        official_fallback,
        used_official,
        book.toc.len(),
        chapter_breaks,
        official_breaks
    );
    Ok(book)
}

pub fn load_book(path: &str) -> Result<Book, String> {
    load_book_with_progress(path, &mut |_, _| {})
}

/// Load a book while reporting coarse stage progress (0..=100) for a splash UI.
pub fn load_book_with_progress(
    path: &str,
    progress: &mut dyn FnMut(u8, &'static str),
) -> Result<Book, String> {
    progress(2, "正在打开…");
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "epub" => load_epub(path, progress),
        "azw3" => load_kf8(path, progress),
        "mobi" | "azw" => load_mobi(path, progress),
        _ => load_plain(path, progress),
    }
}
