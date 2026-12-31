//! Cover subsystem for the Oasis launcher.
//!
//! Three responsibilities, kept out of the UI monolith:
//! 1. decoders: EPUB/ZIP cover lookup and lightweight PalmDB/MOBI/AZW/AZW3 record reads;
//! 2. bounded disk cache: 420x340 RGBA thumbnails in KRC1 files, keyed by path+size+mtime;
//!    books proven to have no usable cover get a versioned KRN2 marker under the same key;
//! 3. bounded RAM cache: LRU of decoded Slint images with demand-driven wake polling.
//!
//! Only the cover worker thread reads archives or disk. The UI thread merely
//! looks up the RAM cache or queues a path, and converts finished images once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::SystemTime;

pub(crate) struct ZipEntry {
    pub(crate) name: String,
    pub(crate) method: u16,
    pub(crate) comp_size: usize,
    pub(crate) uncomp_size: usize,
    pub(crate) local_offset: usize,
}

fn le16(data: &[u8], off: usize) -> Option<usize> {
    let bytes: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes) as usize)
}

fn le32(data: &[u8], off: usize) -> Option<usize> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes) as usize)
}

pub(crate) fn zip_entries(z: &[u8]) -> Option<Vec<ZipEntry>> {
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
        entries.push(ZipEntry {
            name,
            method,
            comp_size,
            uncomp_size,
            local_offset,
        });
        pos = name_end + extra_len + comment_len;
    }
    Some(entries)
}

pub(crate) fn zip_read_entry(z: &[u8], e: &ZipEntry) -> Option<Vec<u8>> {
    let lo = e.local_offset;
    if z.get(lo..lo + 4)? != [0x50, 0x4b, 0x03, 0x04] {
        return None;
    }
    let name_len = le16(z, lo + 26)?;
    let extra_len = le16(z, lo + 28)?;
    let start = lo + 30 + name_len + extra_len;
    let end = start.checked_add(e.comp_size)?;
    let data = z.get(start..end)?;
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

pub(crate) fn xml_attr(tag: &str, attr: &str) -> Option<String> {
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
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

pub(crate) fn find_tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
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

pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn join_epub_path(opf_path: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let decoded = percent_decode(href);
    if decoded.starts_with('/') {
        return decoded.trim_start_matches('/').to_string();
    }
    let base = opf_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for comp in decoded.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

pub struct DecodedCover {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn manifest_href_for_id(items: &[&str], id: &str) -> Option<String> {
    items.iter().find_map(|tag| {
        (xml_attr(tag, "id").as_deref() == Some(id))
            .then(|| xml_attr(tag, "href"))
            .flatten()
    })
}

/// Extract the first image reference from a cover XHTML/SVG document.
fn first_image_href(doc: &str) -> Option<String> {
    for tag in find_tags(doc, "img").into_iter().chain(find_tags(doc, "image")) {
        for attr in ["src", "xlink:href", "href"] {
            if let Some(value) = xml_attr(tag, attr) {
                let value = value.trim();
                if !value.is_empty() && !value.starts_with("data:") {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn decode_epub_cover(path: &str) -> Option<DecodedCover> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 256 * 1024 * 1024 {
        return None;
    }
    let z = fs::read(path).ok()?;
    let entries = zip_entries(&z)?;
    let container_entry = entries.iter().find(|e| e.name == "META-INF/container.xml")?;
    let container_bytes = zip_read_entry(&z, container_entry)?;
    let container = String::from_utf8_lossy(&container_bytes);
    let opf_path = find_tags(&container, "rootfile")
        .into_iter()
        .find_map(|t| xml_attr(t, "full-path"))?;
    let opf_path = percent_decode(&opf_path);
    let opf_entry = entries.iter().find(|e| e.name == opf_path)?;
    let opf_bytes = zip_read_entry(&z, opf_entry)?;
    let opf = String::from_utf8_lossy(&opf_bytes);

    let mut cover_id: Option<String> = None;
    for tag in find_tags(&opf, "meta") {
        if let Some(name) = xml_attr(tag, "name") {
            if name.eq_ignore_ascii_case("cover") {
                cover_id = xml_attr(tag, "content");
                if cover_id.is_some() {
                    break;
                }
            }
        }
    }

    let items = find_tags(&opf, "item");
    let mut href: Option<String> = None;
    for tag in &items {
        if let Some(props) = xml_attr(tag, "properties") {
            if props
                .split_whitespace()
                .any(|p| p.eq_ignore_ascii_case("cover-image"))
            {
                href = xml_attr(tag, "href");
                if href.is_some() {
                    break;
                }
            }
        }
    }
    if href.is_none() {
        if let Some(cid) = cover_id.as_deref() {
            for tag in &items {
                if xml_attr(tag, "id").as_deref() == Some(cid) {
                    href = xml_attr(tag, "href");
                    if href.is_some() {
                        break;
                    }
                }
            }
        }
    }
    // EPUB2 guide cover (may point at an image or an XHTML cover page).
    if href.is_none() {
        for tag in find_tags(&opf, "reference") {
            if xml_attr(tag, "type").map(|t| t.eq_ignore_ascii_case("cover")).unwrap_or(false) {
                href = xml_attr(tag, "href");
                if href.is_some() {
                    break;
                }
            }
        }
    }
    // Some converted EPUBs mark the cover only through an image item's id/href.
    if href.is_none() {
        for tag in &items {
            let Some(media) = xml_attr(tag, "media-type") else { continue };
            if !media.to_ascii_lowercase().starts_with("image/") {
                continue;
            }
            let id = xml_attr(tag, "id").unwrap_or_default().to_ascii_lowercase();
            let h = xml_attr(tag, "href").unwrap_or_default();
            if id.contains("cover") || h.to_ascii_lowercase().contains("cover") {
                href = Some(h);
                break;
            }
        }
    }
    // Duokan/Calibre conversions often ship a dedicated cover XHTML as the
    // first spine item (<title>Cover</title>, <img src="...">) with no OPF
    // cover metadata. Only used when no declared cover exists.
    if href.is_none() {
        for tag in find_tags(&opf, "itemref") {
            if let Some(idref) = xml_attr(tag, "idref") {
                if let Some(h) = manifest_href_for_id(&items, &idref) {
                    href = Some(h);
                    break;
                }
            }
        }
    }
    let href = href?;
    let mut image_path = join_epub_path(&opf_path, &href);
    // If the selected href is an XHTML/SVG page, follow its first image.
    let mut document_image: Option<String> = None;
    if let Some(entry) = entries.iter().find(|e| e.name == image_path) {
        let lower = entry.name.to_ascii_lowercase();
        if lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".svg") {
            if let Some(doc_bytes) = zip_read_entry(&z, entry) {
                let doc = String::from_utf8_lossy(&doc_bytes);
                if let Some(src) = first_image_href(&doc) {
                    document_image = Some(join_epub_path(&entry.name, &src));
                }
            }
        }
    }
    if let Some(p) = document_image {
        image_path = p;
    }
    let image_entry = entries.iter().find(|e| e.name == image_path)?;
    let image_bytes = zip_read_entry(&z, image_entry)?;
    let decoded = image::load_from_memory(&image_bytes).ok()?;
    let (w, h) = image::GenericImageView::dimensions(&decoded);
    if w == 0 || h == 0 {
        return None;
    }
    let thumb = if w > 420 || h > 340 {
        decoded.thumbnail(420, 340)
    } else {
        decoded
    };
    let rgba = thumb.to_rgba8();
    let (tw, th) = rgba.dimensions();
    Some(DecodedCover { width: tw, height: th, rgba: rgba.into_raw() })
}

pub(crate) fn read_be_u16(data: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    Some(u16::from_be_bytes(data.get(off..end)?.try_into().ok()?))
}

pub(crate) fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    Some(u32::from_be_bytes(data.get(off..end)?.try_into().ok()?))
}

fn cover_from_encoded_image(bytes: &[u8]) -> Option<DecodedCover> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let (w, h) = image::GenericImageView::dimensions(&decoded);
    if w == 0 || h == 0 {
        return None;
    }
    let thumb = if w > 420 || h > 340 {
        decoded.thumbnail(420, 340)
    } else {
        decoded
    };
    let rgba = thumb.to_rgba8();
    let (tw, th) = rgba.dimensions();
    Some(DecodedCover { width: tw, height: th, rgba: rgba.into_raw() })
}

/// Read only the PalmDB record table, record 0 (MOBI/PalmDOC/EXTH headers),
/// and the candidate cover records. Legacy AZW/MOBI/AZW3 books in the user's
/// library carry a JPEG cover in an image record referenced by EXTH 201/202;
/// the previous ZIP-only cover path read the entire book, failed, and did this
/// for every visible item on every session. No full-book allocation here.
fn decode_palmdb_cover(path: &str) -> Option<DecodedCover> {
    let mut file = fs::File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 86 || file_len > 256 * 1024 * 1024 {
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
        // Some converter-generated books contain zero-length records (two
        // consecutive offsets point at the same byte). They carry no data but
        // are otherwise legal, so only a backwards offset invalidates the table.
        if off < 78 || off > file_len {
            return None;
        }
        offsets.push(off);
    }
    if offsets.windows(2).any(|w| w[1] < w[0]) {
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
    if record0.get(16..20) != Some(&b"MOBI"[..]) {
        return None;
    }
    // PalmDOC encryption type. Encrypted image records must not be fed to the decoder.
    if read_be_u16(&record0, 12)? != 0 {
        return None;
    }
    let version = read_be_u32(&record0, 0x68)?;
    if version < 6 {
        return None;
    }
    let first_image = read_be_u32(&record0, 0x6C)? as usize;
    let mobi_len = read_be_u32(&record0, 0x14)? as usize;

    // EXTH sits directly after the MOBI header (PalmDOC 16 bytes + MOBI length).
    let mut exth_pos = 0x10usize.checked_add(mobi_len)?;
    if record0.get(exth_pos..exth_pos.checked_add(4)?) != Some(&b"EXTH"[..]) {
        exth_pos = record0.get(0x10..)?.windows(4).position(|w| w == b"EXTH")? + 0x10;
    }
    let exth_count = read_be_u32(&record0, exth_pos.checked_add(8)?)? as usize;
    let mut p = exth_pos.checked_add(12)?;
    let mut cover_offset: Option<u32> = None;
    let mut thumb_offset: Option<u32> = None;
    for _ in 0..exth_count {
        let (Some(typ), Some(len)) = (read_be_u32(&record0, p), read_be_u32(&record0, p + 4)) else {
            break;
        };
        let len = len as usize;
        if len < 8 {
            break;
        }
        let Some(end) = p.checked_add(len) else { break };
        if end > record0.len() {
            break;
        }
        if len >= 12 {
            let value = read_be_u32(&record0, p + 8).unwrap_or(u32::MAX);
            if typ == 201 && cover_offset.is_none() {
                cover_offset = Some(value);
            } else if typ == 202 && thumb_offset.is_none() {
                thumb_offset = Some(value);
            }
        }
        p = end;
    }

    let mut candidates: Vec<usize> = Vec::new();
    for raw in [cover_offset, thumb_offset].into_iter().flatten() {
        if raw != u32::MAX {
            if let Some(idx) = first_image.checked_add(raw as usize) {
                if idx + 1 < offsets.len() && !candidates.contains(&idx) {
                    candidates.push(idx);
                }
            }
        }
    }
    // Some books omit EXTH 201/202; the first image record is usually the cover.
    for delta in 0..8usize {
        let Some(idx) = first_image.checked_add(delta) else { break };
        if idx + 1 >= offsets.len() {
            break;
        }
        if !candidates.contains(&idx) {
            candidates.push(idx);
        }
    }

    for idx in candidates {
        let Some(record_len) = offsets[idx + 1].checked_sub(offsets[idx]).and_then(|n| usize::try_from(n).ok()) else {
            continue;
        };
        if record_len < 16 || record_len > 32 * 1024 * 1024 {
            continue;
        }
        if file.seek(SeekFrom::Start(offsets[idx])).is_err() {
            continue;
        }
        let mut bytes = vec![0u8; record_len];
        if file.read_exact(&mut bytes).is_err() {
            continue;
        }
        let looks_like_image = bytes.starts_with(&[0xFF, 0xD8, 0xFF])
            || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(b"GIF8");
        if !looks_like_image {
            continue;
        }
        if let Some(cover) = cover_from_encoded_image(&bytes) {
            return Some(cover);
        }
    }
    None
}

pub fn decode_cover_rgba(path: &str) -> Option<DecodedCover> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "epub" => decode_epub_cover(path),
        "mobi" | "azw" | "azw3" | "prc" => decode_palmdb_cover(path),
        _ => None,
    }
}

/// Worker-thread policy: RAM lookup is done by the UI; here disk cache comes
/// first, then format decoding. Successful covers are persisted as KRC1 and
/// books with no usable cover get a KRN1 negative marker.
pub fn load_cover(path: &str) -> (Option<DecodedCover>, &'static str) {
    if read_disk_negative(path) {
        return (None, "disk-negative");
    }
    if let Some(cover) = read_disk_cover(path) {
        return (Some(cover), "disk");
    }
    match decode_cover_rgba(path) {
        Some(cover) => {
            write_disk_cover(path, &cover);
            (Some(cover), "decode")
        }
        None => {
            write_disk_negative(path);
            (None, "none")
        }
    }
}

const COVER_CACHE_DIR: &str = "/mnt/us/kindle-oasis/launcher/cache/covers";

fn cover_cache_file(path: &str) -> String {
    // FNV-1a over path + size + mtime so replacing a book invalidates its thumb.
    let mut h = 1469598103934665603u64;
    let mut mix = |bytes: &[u8]| {
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(1099511628211);
        }
    };
    mix(path.as_bytes());
    if let Ok(meta) = fs::metadata(path) {
        mix(&meta.len().to_le_bytes());
        if let Ok(modified) = meta.modified() {
            if let Ok(d) = modified.duration_since(SystemTime::UNIX_EPOCH) {
                mix(&d.as_secs().to_le_bytes());
                mix(&d.subsec_nanos().to_le_bytes());
            }
        }
    }
    format!("{COVER_CACHE_DIR}/{h:016x}.rgba")
}

pub fn read_disk_cover(path: &str) -> Option<DecodedCover> {
    let mut bytes = fs::read(cover_cache_file(path)).ok()?;
    if bytes.len() < 12 || &bytes[..4] != b"KRC1" {
        return None;
    }
    let w = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let expected = 12usize.checked_add((w as usize).checked_mul(h as usize)?.checked_mul(4)?)?;
    if bytes.len() != expected {
        return None;
    }
    // Drop the 12-byte KRC1 header in place: one allocation, no RGBA copy.
    bytes.copy_within(12.., 0);
    bytes.truncate(expected - 12);
    Some(DecodedCover { width: w, height: h, rgba: bytes })
}

pub fn write_disk_cover(path: &str, cover: &DecodedCover) {
    let _ = fs::create_dir_all(COVER_CACHE_DIR);
    let target = cover_cache_file(path);
    let tmp = format!("{target}.tmp.{}", std::process::id());
    let mut bytes = Vec::with_capacity(12 + cover.rgba.len());
    bytes.extend_from_slice(b"KRC1");
    bytes.extend_from_slice(&cover.width.to_le_bytes());
    bytes.extend_from_slice(&cover.height.to_le_bytes());
    bytes.extend_from_slice(&cover.rgba);
    if fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::rename(&tmp, &target);
    }
}

/// Negative-cache marker version. Bump it whenever the cover decoders change,
/// so books previously proven cover-less are retried by the new decoder.
const NEGATIVE_MAGIC: &[u8] = b"KRN2";

fn read_disk_negative(path: &str) -> bool {
    let target = cover_cache_file(path);
    // Avoid reading a whole KRC1 thumbnail just to find out it is not a marker.
    match fs::metadata(&target) {
        Ok(meta) if meta.len() == NEGATIVE_MAGIC.len() as u64 => {}
        _ => return false,
    }
    fs::read(&target).map(|bytes| bytes == NEGATIVE_MAGIC).unwrap_or(false)
}

fn write_disk_negative(path: &str) {
    let _ = fs::create_dir_all(COVER_CACHE_DIR);
    let target = cover_cache_file(path);
    let tmp = format!("{target}.tmp.{}", std::process::id());
    if fs::write(&tmp, NEGATIVE_MAGIC).is_ok() {
        let _ = fs::rename(&tmp, &target);
    }
}

pub fn decoded_to_slint(cover: &DecodedCover) -> slint::Image {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(cover.width, cover.height);
    for (px, rgba) in buffer.make_mut_slice().iter_mut().zip(cover.rgba.chunks_exact(4)) {
        *px = slint::Rgba8Pixel { r: rgba[0], g: rgba[1], b: rgba[2], a: rgba[3] };
    }
    slint::Image::from_rgba8(buffer)
}


/// UI-thread view of cover work. It owns no file I/O or image decoding:
/// the worker thread consumes `tx`, and completed jobs arrive on the channel
/// polled by the launcher's demand-driven timer.
pub struct RamCoverCache {
    entries: HashMap<String, Option<slint::Image>>,
    /// Successful decoded images in least-recently-used order.
    lru: VecDeque<String>,
    pending: HashSet<String>,
    tx: mpsc::Sender<String>,
    wake: Rc<slint::Timer>,
    evicted_images: u64,
}

impl RamCoverCache {
    /// Three full grid pages. At the corpus average (~328 KiB/cover) this bounds
    /// retained RGBA pixels to about 6 MiB; evicted covers remain on disk (KRC1).
    pub const MAX_IMAGES: usize = 18;

    pub fn new(tx: mpsc::Sender<String>, wake: Rc<slint::Timer>) -> Self {
        Self {
            entries: HashMap::new(),
            lru: VecDeque::with_capacity(Self::MAX_IMAGES + 1),
            pending: HashSet::new(),
            tx,
            wake,
            evicted_images: 0,
        }
    }

    /// `Some(None)` means the worker already proved this book has no usable cover.
    pub fn get(&mut self, path: &str) -> Option<Option<slint::Image>> {
        let cached = self.entries.get(path)?.clone();
        if cached.is_some() {
            if let Some(pos) = self.lru.iter().position(|p| p == path) {
                if let Some(hit) = self.lru.remove(pos) {
                    self.lru.push_back(hit);
                }
            }
        }
        Some(cached)
    }

    /// Queue a path only once while it is in flight.
    pub fn enqueue(&mut self, path: &str) -> bool {
        if !self.pending.insert(path.to_owned()) {
            return false;
        }
        if self.tx.send(path.to_owned()).is_err() {
            self.pending.remove(path);
            return false;
        }
        true
    }

    pub fn complete(&mut self, path: &str) {
        self.pending.remove(path);
    }

    pub fn insert_image(&mut self, path: String, image: slint::Image) -> Option<String> {
        self.entries.insert(path.clone(), Some(image));
        if let Some(pos) = self.lru.iter().position(|p| p == &path) {
            self.lru.remove(pos);
        }
        self.lru.push_back(path);
        if self.lru.len() > Self::MAX_IMAGES {
            let old = self.lru.pop_front()?;
            self.entries.remove(&old);
            self.evicted_images += 1;
            return Some(old);
        }
        None
    }

    /// Failures are a few bytes and stay cached for this session to avoid retry loops.
    pub fn insert_failure(&mut self, path: String) {
        self.entries.insert(path, None);
    }

    pub fn is_idle(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn wake(&self) {
        self.wake.restart();
    }

    pub fn log_summary(&self) {
        eprintln!(
            "kindle-launcher: cover RAM cache summary ram_images={} ram_max={} evicted={} negative={}",
            self.lru.len(),
            Self::MAX_IMAGES,
            self.evicted_images,
            self.entries.len().saturating_sub(self.lru.len()),
        );
    }
}
