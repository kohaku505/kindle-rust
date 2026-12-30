//! Generic, format-driven book recognition for the launcher bookshelf.
//!
//! No book names or per-file rules live here. The shelf asks `identify_file`
//! what a file actually is, reads embedded metadata where the format provides
//! it, and falls back to the filename only when the format has no metadata or
//! the file is damaged. Results are cached by path + size + mtime.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

pub const CACHE_FILE: &str = "/mnt/us/kindle-oasis/launcher/cache/book_index.tsv";

// Minimal ZIP/XML readers for the launcher's standalone recognizer. Kept
// self-contained so the identifier can be compiled/tested without Slint.
struct ZipEntry {
    name: String,
    method: u16,
    comp_size: usize,
    uncomp_size: usize,
    local_offset: usize,
}

fn le16(data: &[u8], off: usize) -> Option<usize> {
    let b: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(b) as usize)
}

fn le32(data: &[u8], off: usize) -> Option<usize> {
    let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b) as usize)
}

fn zip_entries(z: &[u8]) -> Option<Vec<ZipEntry>> {
    let start = z.len().saturating_sub(65557);
    let eocd = start + z.get(start..)?.windows(4).rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])?;
    let total = le16(z, eocd + 10)?;
    let mut pos = le32(z, eocd + 16)?;
    let mut entries = Vec::with_capacity(total);
    for _ in 0..total {
        if z.get(pos..pos + 4)? != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let method = le16(z, pos + 10)? as u16;
        let comp_size = le32(z, pos + 20)?;
        let uncomp_size = le32(z, pos + 24)?;
        let name_len = le16(z, pos + 28)?;
        let extra_len = le16(z, pos + 30)?;
        let comment_len = le16(z, pos + 32)?;
        let local_offset = le32(z, pos + 42)?;
        let name_end = pos + 46 + name_len;
        let name = String::from_utf8_lossy(z.get(pos + 46..name_end)?).into_owned();
        entries.push(ZipEntry { name, method, comp_size, uncomp_size, local_offset });
        pos = name_end + extra_len + comment_len;
    }
    Some(entries)
}

fn zip_read_entry(z: &[u8], e: &ZipEntry) -> Option<Vec<u8>> {
    let lo = e.local_offset;
    if z.get(lo..lo + 4)? != [0x50, 0x4b, 0x03, 0x04] {
        return None;
    }
    let name_len = le16(z, lo + 26)?;
    let extra_len = le16(z, lo + 28)?;
    let start = lo + 30 + name_len + extra_len;
    let data = z.get(start..start.checked_add(e.comp_size)?)?;
    if e.method == 0 {
        return Some(data.to_vec());
    }
    if e.method == 8 {
        let mut out = Vec::with_capacity(e.uncomp_size.min(64 * 1024 * 1024));
        let mut decoder = flate2::read::DeflateDecoder::new(data);
        decoder.read_to_end(&mut out).ok()?;
        return Some(out);
    }
    None
}

fn xml_attr(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{}=", attr.to_ascii_lowercase());
    let idx = lower.find(&needle)?;
    let rest = tag.get(idx + needle.len()..)?.trim_start();
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let body = &rest[quote.len_utf8()..];
        let end = body.find(quote)?;
        Some(body[..end].to_string())
    } else {
        let end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

fn find_tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let needle = format!("<{name}");
    let mut pos = 0usize;
    while let Some(rel) = xml.get(pos..).and_then(|s| s.find(&needle)) {
        let start = pos + rel;
        let after = xml[start + needle.len()..].chars().next();
        if matches!(after, Some(c) if c.is_whitespace() || c == '>' || c == '/') {
            if let Some(rel_end) = xml[start..].find('>') {
                let end = start + rel_end + 1;
                out.push(&xml[start..end]);
                pos = end;
                continue;
            }
        }
        pos = start + needle.len();
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_be_u16(data: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(off..off + 2)?.try_into().ok()?))
}

fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(off..off + 4)?.try_into().ok()?))
}

#[derive(Clone, Debug, Default)]
pub struct BookIdentity {
    pub format: String,
    pub title: String,
    pub author: String,
    pub official_toc: bool,
    pub toc_source: String,
    pub encrypted: bool,
}

#[derive(Clone, Debug)]
struct CacheEntry {
    size: u64,
    mtime_ms: u64,
    identity: BookIdentity,
}

pub struct IdentityCache {
    entries: HashMap<String, CacheEntry>,
}

fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut ws = false;
    for ch in raw.chars() {
        if ch == '\t' || ch == '\n' || ch == '\r' || ch == '\u{feff}' {
            if !ws && !out.is_empty() {
                out.push(' ');
                ws = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !ws && !out.is_empty() {
                out.push(' ');
                ws = true;
            }
        } else {
            out.push(ch);
            ws = false;
        }
    }
    out.trim().to_string()
}

fn decode_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(semi) = after.find(';').filter(|&s| s > 0 && s <= 12) {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => {
                    let cp = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                        u32::from_str_radix(hex, 16).ok()
                    } else if let Some(dec) = ent.strip_prefix('#') {
                        dec.parse::<u32>().ok()
                    } else {
                        None
                    };
                    cp.and_then(char::from_u32)
                }
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn strip_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn xml_value(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(inner) = s.strip_prefix("<![CDATA[") {
        s = inner.strip_suffix("]]>").unwrap_or(inner);
    }
    let plain = strip_tags(s);
    clean_text(&decode_entities(&plain))
}

/// Case-insensitive extraction of all `<tag ...>text</tag>` element bodies.
fn element_texts(xml: &str, tag: &str) -> Vec<String> {
    let lower = xml.to_ascii_lowercase();
    let needle = format!("<{}", tag.to_ascii_lowercase());
    let close = format!("</{}", tag.to_ascii_lowercase());
    let bytes = lower.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find(&needle) {
        let start = pos + rel;
        let after = start + needle.len();
        match bytes.get(after).copied() {
            Some(b) if b.is_ascii_whitespace() || b == b'>' || b == b'/' => {}
            _ => {
                pos = after;
                continue;
            }
        }
        let Some(gt_rel) = lower[after..].find('>') else { break };
        let open_end = after + gt_rel;
        if lower.as_bytes().get(open_end.wrapping_sub(1)) == Some(&b'/') {
            pos = open_end + 1;
            continue;
        }
        let content_start = open_end + 1;
        let Some(close_rel) = lower[content_start..].find(&close) else { break };
        let content_end = content_start + close_rel;
        let value = xml_value(&xml[content_start..content_end]);
        if !value.is_empty() {
            out.push(value);
        }
        pos = content_end + close.len();
    }
    out
}

fn decode_mobi_bytes(codec: u32, bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    if codec == 65001 {
        String::from_utf8_lossy(bytes).into_owned()
    } else if codec == 1252 || codec == 0 {
        bytes.iter().map(|&b| char::from(b)).collect()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn identify_mobi(path: &str) -> Option<BookIdentity> {
    let mut file = fs::File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 86 || file_len > 512 * 1024 * 1024 {
        return None;
    }
    let mut head = [0u8; 78];
    file.read_exact(&mut head).ok()?;
    if &head[60..68] != b"BOOKMOBI" {
        return None;
    }
    let record_count = read_be_u16(&head, 76)? as usize;
    if record_count < 2 || record_count > 131_072 {
        return None;
    }
    let mut table = vec![0u8; record_count.checked_mul(8)?];
    file.read_exact(&mut table).ok()?;
    let mut offsets: Vec<u64> = Vec::with_capacity(record_count + 1);
    for i in 0..record_count {
        let off = read_be_u32(&table, i * 8)? as u64;
        if off < 78 || off >= file_len {
            return None;
        }
        offsets.push(off);
    }
    // Zero-length/deleted records may share an offset with the next record;
    // only a decreasing table is invalid.
    if offsets.windows(2).any(|w| w[1] < w[0]) || offsets[1] <= offsets[0] {
        return None;
    }
    offsets.push(file_len);
    let record0_len = usize::try_from(offsets[1] - offsets[0]).ok()?;
    if record0_len < 0x84 || record0_len > 4 * 1024 * 1024 {
        return None;
    }
    file.seek(SeekFrom::Start(offsets[0])).ok()?;
    let mut record0 = vec![0u8; record0_len];
    file.read_exact(&mut record0).ok()?;

    let mut id = BookIdentity { format: "MOBI".to_string(), ..BookIdentity::default() };
    if record0.get(16..20) != Some(&b"MOBI"[..]) {
        // Ancient PalmDOC/TEXtREAd: plain text, no MOBI/EXTH metadata.
        id.format = "PDB".to_string();
        return Some(id);
    }
    let version = read_be_u32(&record0, 0x68).unwrap_or(0);
    id.format = if version >= 8 { "KF8".to_string() } else { "MOBI".to_string() };
    id.encrypted = read_be_u16(&record0, 12).unwrap_or(0) != 0;
    let codec = read_be_u32(&record0, 0x1C).unwrap_or(65001);

    // MOBI header title (fallback; EXTH 503 is the updated title).
    let mut header_title = String::new();
    if let (Some(off), Some(len)) = (read_be_u32(&record0, 0x54), read_be_u32(&record0, 0x58)) {
        let (off, len) = (off as usize, len as usize);
        if let Some(raw) = record0.get(off..off.saturating_add(len).min(record0.len())) {
            header_title = clean_text(&decode_mobi_bytes(codec, raw));
        }
    }

    let mut exth_title = String::new();
    let mut authors: Vec<String> = Vec::new();
    let mut publisher = String::new();
    let mobi_len = read_be_u32(&record0, 0x14).unwrap_or(0) as usize;
    let mut exth_pos = 0x10usize.saturating_add(mobi_len);
    if record0.get(exth_pos..exth_pos.saturating_add(4)) != Some(&b"EXTH"[..]) {
        exth_pos = record0.get(0x10..).and_then(|r| r.windows(4).position(|w| w == b"EXTH")).map(|p| p + 0x10).unwrap_or(0);
    }
    if exth_pos > 0 && record0.get(exth_pos..exth_pos + 4) == Some(&b"EXTH"[..]) {
        let count = read_be_u32(&record0, exth_pos + 8).unwrap_or(0) as usize;
        let mut p = exth_pos + 12;
        for _ in 0..count.min(4096) {
            let (Some(typ), Some(len)) = (read_be_u32(&record0, p), read_be_u32(&record0, p + 4)) else { break };
            let len = len as usize;
            if len < 8 {
                break;
            }
            let Some(end) = p.checked_add(len) else { break };
            if end > record0.len() {
                break;
            }
            let value = &record0[p + 8..end];
            match typ {
                100 => {
                    let s = clean_text(&decode_mobi_bytes(codec, value));
                    if !s.is_empty() && !authors.contains(&s) {
                        authors.push(s);
                    }
                }
                101 if publisher.is_empty() => publisher = clean_text(&decode_mobi_bytes(codec, value)),
                503 if exth_title.is_empty() => exth_title = clean_text(&decode_mobi_bytes(codec, value)),
                _ => {}
            }
            p = end;
        }
    }
    id.title = if !exth_title.is_empty() { exth_title } else { header_title };
    id.author = authors.into_iter().take(3).collect::<Vec<_>>().join("、");
    if publisher.is_empty() { /* publisher kept only for possible future display */ } else { let _ = publisher; }
    let ncx = read_be_u32(&record0, 0xF4).unwrap_or(u32::MAX);
    if ncx != u32::MAX && ncx != 0 && (ncx as usize) < record_count {
        id.official_toc = true;
        id.toc_source = "NCX".to_string();
    }
    Some(id)
}

fn identify_epub(path: &str) -> Option<BookIdentity> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 512 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let entries = zip_entries(&bytes)?;
    let container = entries.iter().find(|e| e.name == "META-INF/container.xml")?;
    let container_bytes = zip_read_entry(&bytes, container)?;
    let container = String::from_utf8_lossy(&container_bytes).into_owned();
    let opf_path = find_tags(&container, "rootfile").into_iter().find_map(|t| xml_attr(t, "full-path"))?;
    let opf_path = percent_decode(&opf_path);
    let opf_entry = entries.iter().find(|e| e.name == opf_path)?;
    let opf_bytes = zip_read_entry(&bytes, opf_entry)?;
    let opf = String::from_utf8_lossy(&opf_bytes).into_owned();
    let mut id = BookIdentity { format: "EPUB".to_string(), ..BookIdentity::default() };
    id.title = element_texts(&opf, "dc:title").into_iter().next().unwrap_or_default();
    if id.title.is_empty() {
        id.title = element_texts(&opf, "title").into_iter().next().unwrap_or_default();
    }
    let mut authors: Vec<String> = Vec::new();
    for a in element_texts(&opf, "dc:creator") {
        if !a.is_empty() && !authors.contains(&a) {
            authors.push(a);
            if authors.len() >= 3 {
                break;
            }
        }
    }
    id.author = authors.join("、");
    let items = find_tags(&opf, "item");
    let has_nav = items.iter().any(|t| xml_attr(t, "properties").map(|p| p.split_whitespace().any(|x| x.eq_ignore_ascii_case("nav"))).unwrap_or(false));
    let has_ncx = items.iter().any(|t| xml_attr(t, "media-type").map(|m| m.eq_ignore_ascii_case("application/x-dtbncx+xml")).unwrap_or(false));
    if has_nav {
        id.official_toc = true;
        id.toc_source = "NAV".to_string();
    } else if has_ncx {
        id.official_toc = true;
        id.toc_source = "NCX".to_string();
    }
    id.encrypted = entries.iter().any(|e| e.name.eq_ignore_ascii_case("META-INF/rights.xml"));
    Some(id)
}

fn identify_fb2(path: &str) -> Option<BookIdentity> {
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(8 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let lower = text.to_ascii_lowercase();
    if !lower.contains("fictionbook") {
        return None;
    }
    let mut id = BookIdentity { format: "FB2".to_string(), ..BookIdentity::default() };
    id.title = element_texts(&text, "book-title").into_iter().next().unwrap_or_default();
    let first = element_texts(&text, "first-name").into_iter().next().unwrap_or_default();
    let last = element_texts(&text, "last-name").into_iter().next().unwrap_or_default();
    id.author = clean_text(&format!("{last} {first}"));
    Some(id)
}

/// Identify one file. Format is sniffed from content first, with extension as
/// fallback for plain-text/container formats that have no strong signature.
pub fn identify_file(path: &str) -> BookIdentity {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut magic = [0u8; 80];
    let read_n = fs::File::open(path).and_then(|mut f| f.read(&mut magic)).unwrap_or(0);
    let head = &magic[..read_n];

    if head.starts_with(b"%PDF-") {
        return BookIdentity { format: "PDF".to_string(), ..BookIdentity::default() };
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        if matches!(ext.as_str(), "epub" | "zip") || (read_n >= 80 && head.windows(7).any(|w| w == b"container")) {
            if let Some(id) = identify_epub(path) {
                return id;
            }
        }
        let fmt = match ext.as_str() {
            "docx" => "DOCX",
            "cbz" => "CBZ",
            "epub" => "EPUB",
            _ => "ZIP",
        };
        return BookIdentity { format: fmt.to_string(), ..BookIdentity::default() };
    }
    if read_n >= 68 && &head[60..68] == b"BOOKMOBI" || matches!(ext.as_str(), "mobi" | "azw" | "azw3" | "prc") {
        if let Some(id) = identify_mobi(path) {
            return id;
        }
    }
    if ext == "fb2" || (read_n >= 80 && head.starts_with(b"<?xml")) {
        if let Some(id) = identify_fb2(path) {
            return id;
        }
    }
    let fmt = match ext.as_str() {
        "txt" => "TXT",
        "md" => "MD",
        "fb2" => "FB2",
        "mobi" | "azw" | "azw3" | "prc" => "MOBI",
        "djvu" => "DJVU",
        "cbr" => "CBR",
        "rtf" => "RTF",
        "" => "FILE",
        other => other,
    };
    BookIdentity { format: fmt.to_ascii_uppercase(), ..BookIdentity::default() }
}

impl IdentityCache {
    pub fn load(path: &str) -> Self {
        let mut entries = HashMap::new();
        let Ok(text) = fs::read_to_string(path) else { return Self { entries } };
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 10 {
                continue;
            }
            let (Ok(size), Ok(mtime_ms)) = (f[1].parse::<u64>(), f[2].parse::<u64>()) else { continue };
            entries.insert(
                f[0].to_string(),
                CacheEntry {
                    size,
                    mtime_ms,
                    identity: BookIdentity {
                        format: f[3].to_string(),
                        title: f[4].to_string(),
                        author: f[5].to_string(),
                        official_toc: f[6] == "1",
                        toc_source: f[7].to_string(),
                        encrypted: f[8] == "1",
                    },
                },
            );
        }
        Self { entries }
    }

    pub fn lookup(&self, path: &str, size: u64, mtime_ms: u64) -> Option<BookIdentity> {
        let e = self.entries.get(path)?;
        if e.size == size && e.mtime_ms == mtime_ms {
            Some(e.identity.clone())
        } else {
            None
        }
    }

    pub fn put(&mut self, path: &str, size: u64, mtime_ms: u64, identity: BookIdentity) {
        self.entries.insert(path.to_string(), CacheEntry { size, mtime_ms, identity });
    }

    pub fn save(&self, path: &str) {
        if let Some(parent) = Path::new(path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut body = String::from("v1\n");
        for (p, e) in &self.entries {
            let id = &e.identity;
            body.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t0\n",
                p.replace(['\t', '\n', '\r'], " "),
                e.size,
                e.mtime_ms,
                id.format.replace(['\t', '\n', '\r'], " "),
                id.title.replace(['\t', '\n', '\r'], " "),
                id.author.replace(['\t', '\n', '\r'], " "),
                if id.official_toc { "1" } else { "0" },
                id.toc_source.replace(['\t', '\n', '\r'], " "),
                if id.encrypted { "1" } else { "0" },
            ));
        }
        let tmp = format!("{path}.tmp");
        if fs::write(&tmp, body).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

/// `(size, mtime_ms)` used as the cache key.
pub fn file_stamp(path: &str) -> Option<(u64, u64)> {
    let md = fs::metadata(path).ok()?;
    let ms = md.modified().ok()?.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    Some((md.len(), ms))
}
