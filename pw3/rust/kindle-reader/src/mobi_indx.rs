//! MOBI6 NCX index reader (INDX/TAGX/IDXT/CNCX).
//!
//! Port of the reference algorithm in calibre's
//! `calibre.ebooks.mobi.reader.{index,ncx}.py`, reduced to what navigation
//! needs: ordered NCX entries with title, byte position, length and depth.
//! NCX `pos` tags are byte offsets into the PalmDOC-decompressed text stream.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

const NULL_INDEX: u32 = 0xFFFF_FFFF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcxEntry {
    pub title: String,
    /// Byte offset into the decompressed text stream, if present.
    pub pos: Option<usize>,
    pub len: usize,
    /// Nesting depth derived from parent links (0 = top level).
    pub depth: usize,
    pub parent: i32,
    /// KF8 auxiliary destination: index into the DIV/elems table plus offset.
    pub pos_fid: Option<(u64, u64)>,
    pub child1: i32,
    pub childn: i32,
}

fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

/// Variable-width forward integer: 7 bits per byte, high bit terminates.
/// Returns (value, bytes consumed).
fn decint(data: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let start = pos;
    let mut val: u64 = 0;
    while pos < data.len() {
        let b = data[pos];
        pos += 1;
        val = val.wrapping_shl(7) | u64::from(b & 0x7f);
        if b & 0x80 != 0 {
            return Some((val, pos - start));
        }
    }
    if pos > start {
        Some((val, pos - start))
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct IndxHeader {
    code: u32,
    start: u32,
    count: u32,
    ncncx: u32,
    tagx: u32,
    header_end: usize,
}

fn parse_indx_header(data: &[u8]) -> Option<IndxHeader> {
    if data.get(0..4)? != b"INDX" {
        return None;
    }
    // 45 big-endian u32 words follow the signature:
    // len nul1 type gen start count code lng total ordt ligt nligt ncncx
    // + 27 reserved words (indices 13..=39)
    // + ocnt(40) oentries(41) ordt1(42) ordt2(43) tagx(44)
    const WORDS: usize = 45;
    if data.len() < 4 + WORDS * 4 {
        return None;
    }
    let w = |i: usize| -> u32 { be_u32(data, 4 + i * 4).unwrap_or(0) };
    Some(IndxHeader {
        code: w(6),
        start: w(4),
        count: w(5),
        ncncx: w(12),
        tagx: w(44),
        header_end: 4 + WORDS * 4,
    })
}

fn decode_bytes(code: u32, bytes: &[u8]) -> String {
    if code == 1252 || code == 0 {
        // Windows-1252; undefined 0x81/0x8D/0x8F/0x90/0x9D map to controls.
        let mut s = String::with_capacity(bytes.len());
        for &b in bytes {
            let ch = match b {
                0x80 => '\u{20AC}', 0x82 => '\u{201A}', 0x83 => '\u{0192}', 0x84 => '\u{201E}',
                0x85 => '\u{2026}', 0x86 => '\u{2020}', 0x87 => '\u{2021}', 0x88 => '\u{02C6}',
                0x89 => '\u{2030}', 0x8A => '\u{0160}', 0x8B => '\u{2039}', 0x8C => '\u{0152}',
                0x8E => '\u{017D}', 0x91 => '\u{2018}', 0x92 => '\u{2019}', 0x93 => '\u{201C}',
                0x94 => '\u{201D}', 0x95 => '\u{2022}', 0x96 => '\u{2013}', 0x97 => '\u{2014}',
                0x98 => '\u{02DC}', 0x99 => '\u{2122}', 0x9A => '\u{0161}', 0x9B => '\u{203A}',
                0x9C => '\u{0153}', 0x9E => '\u{017E}', 0x9F => '\u{0178}',
                other => char::from(other),
            };
            s.push(ch);
        }
        s
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[derive(Debug, Clone, Copy)]
struct TagX {
    tag: u8,
    num_of_values: u8,
    bitmask: u8,
    eof: u8,
}

fn parse_tagx_section(data: &[u8]) -> Option<(usize, Vec<TagX>)> {
    if data.get(0..4)? != b"TAGX" {
        return None;
    }
    let first_entry_offset = be_u32(data, 4)? as usize;
    let control_byte_count = be_u32(data, 8)? as usize;
    let mut tags = Vec::new();
    let mut i = 12;
    while i + 4 <= first_entry_offset && i + 4 <= data.len() {
        tags.push(TagX {
            tag: data[i],
            num_of_values: data[i + 1],
            bitmask: data[i + 2],
            eof: data[i + 3],
        });
        i += 4;
    }
    Some((control_byte_count, tags))
}

fn count_set_bits(mut n: u8) -> u32 {
    let mut c = 0;
    while n != 0 {
        c += u32::from(n & 1);
        n >>= 1;
    }
    c
}

/// Parse one index record's control bytes and variable-width values into a
/// tag -> values map. Mirrors calibre's get_tag_map.
fn get_tag_map(control_byte_count: usize, tags: &[TagX], data: &[u8]) -> Option<Vec<(u8, Vec<u64>)>> {
    if data.len() < control_byte_count {
        return None;
    }
    let control = &data[..control_byte_count];
    let bytes = &data[control_byte_count..];
    let mut data_pos = 0usize;
    let mut control_idx = 0usize;
    // tag, explicit value count (None => byte-length mode), value bytes, values per entry
    let mut ptags: Vec<(u8, Option<u64>, Option<u64>, u8)> = Vec::new();
    for x in tags {
        if x.eof == 0x01 {
            control_idx += 1;
            continue;
        }
        let cb = *control.get(control_idx)?;
        let value = cb & x.bitmask;
        if value != 0 {
            let mut value_count: Option<u64> = None;
            let mut value_bytes: Option<u64> = None;
            if value == x.bitmask {
                if count_set_bits(x.bitmask) > 1 {
                    let (n, used) = decint(bytes, data_pos)?;
                    data_pos += used;
                    value_bytes = Some(n);
                } else {
                    value_count = Some(1);
                }
            } else {
                let mut mask = x.bitmask;
                let mut v = value;
                while mask & 1 == 0 {
                    mask >>= 1;
                    v >>= 1;
                }
                value_count = Some(u64::from(v));
            }
            ptags.push((x.tag, value_count, value_bytes, x.num_of_values));
        }
    }
    let mut out = Vec::with_capacity(ptags.len());
    for (tag, value_count, value_bytes, nov) in ptags {
        let mut values = Vec::new();
        if let Some(vc) = value_count {
            let total = vc.saturating_mul(u64::from(nov));
            for _ in 0..total {
                let (v, used) = decint(bytes, data_pos)?;
                data_pos += used;
                values.push(v);
            }
        } else if let Some(vb) = value_bytes {
            let target = vb as usize;
            let start = data_pos;
            while data_pos - start < target {
                let (v, used) = decint(bytes, data_pos)?;
                data_pos += used;
                values.push(v);
            }
        }
        out.push((tag, values));
    }
    Some(out)
}

struct Cncx {
    records: BTreeMap<u64, String>,
}

impl Cncx {
    fn new(records: &[&[u8]], code: u32) -> Self {
        let mut map = BTreeMap::new();
        let mut record_offset: u64 = 0;
        for raw in records {
            let mut pos = 0usize;
            while pos < raw.len() {
                let Some((length, consumed)) = decint(raw, pos) else { break };
                if length > 0 {
                    let start = pos + consumed;
                    let end = start.saturating_add(length as usize).min(raw.len());
                    if start <= raw.len() {
                        map.insert(record_offset + pos as u64, decode_bytes(code, &raw[start..end]));
                    }
                }
                let step = consumed.saturating_add(length as usize);
                if step == 0 {
                    break;
                }
                pos += step;
            }
            record_offset += 0x10000;
        }
        Cncx { records: map }
    }

    fn get(&self, offset: u64) -> Option<&str> {
        self.records.get(&offset).map(String::as_str)
    }
}

/// Parse all index records belonging to the top-level INDX and return each
/// entry's ordered tag values.
fn parse_index_records(
    records: &[&[u8]],
    idx: usize,
    top: &IndxHeader,
    control_byte_count: usize,
    tags: &[TagX],
) -> Vec<Vec<(u8, Vec<u64>)>> {
    let mut table = Vec::new();
    for i in idx + 1..idx + 1 + top.count as usize {
        let Some(data) = records.get(i) else { break };
        let Some(h) = parse_indx_header(data) else { continue };
        let idxt_pos = h.start as usize;
        if data.get(idxt_pos..idxt_pos + 4) != Some(b"IDXT") {
            continue;
        }
        let entry_count = h.count as usize;
        let mut positions = Vec::with_capacity(entry_count + 1);
        for j in 0..entry_count {
            let Some(p) = be_u16(data, idxt_pos + 4 + 2 * j) else { break };
            positions.push(p as usize);
        }
        positions.push(idxt_pos);
        for j in 0..positions.len().saturating_sub(1) {
            let start = positions[j];
            let end = positions[j + 1].min(data.len());
            if start >= end || start >= data.len() {
                continue;
            }
            let rec = &data[start..end];
            let Some(&ident_len) = rec.first() else { continue };
            // The ident is not needed for navigation; only its length matters
            // to reach the control bytes that follow it.
            let consumed = 1 + ident_len as usize;
            if consumed > rec.len() {
                continue;
            }
            if let Some(tag_map) = get_tag_map(control_byte_count, tags, &rec[consumed..]) {
                table.push(tag_map);
            }
        }
    }
    table
}

/// Decode an NCX index starting at `idx` in the raw record list. Returns
/// `None` when the record is not a usable NCX index.
pub fn read_ncx(records: &[&[u8]], idx: usize, fallback_code: u32) -> Option<Vec<NcxEntry>> {
    if idx == NULL_INDEX as usize || idx >= records.len() {
        return None;
    }
    let top_data = records[idx];
    let top = parse_indx_header(top_data)?;
    let code = match top.code {
        0 | 1252 | 65000 | 65001 => top.code,
        _ => fallback_code,
    };
    let count = top.count as usize;
    let ncncx = top.ncncx as usize;
    if count > records.len().saturating_sub(idx + 1) {
        return None;
    }
    let cncx_start = idx + count + 1;
    let cncx_end = cncx_start.saturating_add(ncncx).min(records.len());
    let cncx = if ncncx > 0 && cncx_start < records.len() {
        Cncx::new(&records[cncx_start..cncx_end], code)
    } else {
        Cncx { records: BTreeMap::new() }
    };
    let mut tag_section_start = top.tagx as usize;
    if top_data.get(tag_section_start..tag_section_start + 4) != Some(b"TAGX") {
        let hay = top_data.get(top.header_end..)?;
        let found = hay.windows(4).position(|w| w == b"TAGX")?;
        tag_section_start = top.header_end + found;
    }
    let (control_byte_count, tags) = parse_tagx_section(top_data.get(tag_section_start..)?)?;
    let raw_table = parse_index_records(records, idx, &top, control_byte_count, &tags);
    if raw_table.is_empty() {
        return None;
    }
    // tag_fieldname_map in calibre reader/ncx.py:
    // 1 pos, 2 len, 3 title CNCX offset, 4 hlvl, 21 parent, 22 child1, 23 childn
    let mut entries: Vec<NcxEntry> = Vec::with_capacity(raw_table.len());
    let mut hlvl_vec: Vec<i64> = Vec::with_capacity(raw_table.len());
    for tag_map in raw_table {
        let get = |tag: u8| -> Option<u64> {
            tag_map
                .iter()
                .find(|(t, _)| *t == tag)
                .and_then(|(_, vals)| vals.first().copied())
        };
        let pos = get(1).map(|v| v as usize);
        let len = get(2).unwrap_or(0) as usize;
        let title = get(3).and_then(|off| cncx.get(off)).unwrap_or("").to_string();
        let hlvl = get(4).map(|v| v as i64).unwrap_or(-1);
        let parent = get(21).map(|v| v as i32).unwrap_or(-1);
        let child1 = get(22).map(|v| v as i32).unwrap_or(-1);
        let childn = get(23).map(|v| v as i32).unwrap_or(-1);
        let pos_fid = tag_map
            .iter()
            .find(|(t, _)| *t == 6)
            .and_then(|(_, vals)| vals.first().map(|a| (*a, vals.get(1).copied().unwrap_or(0))));
        hlvl_vec.push(hlvl);
        entries.push(NcxEntry { title, pos, len, depth: 0, parent, pos_fid, child1, childn });
    }
    // Derive nesting depth from parent links (num = positional index).
    for i in 0..entries.len() {
        let mut d = 0usize;
        let mut p = entries[i].parent;
        let mut guard = 0;
        while p >= 0 && (p as usize) < entries.len() && guard < 32 {
            let pi = p as usize;
            // Only earlier parents describe valid nesting; forward links are
            // treated as malformed rather than followed cyclically.
            if pi >= i {
                break;
            }
            d += 1;
            p = entries[pi].parent;
            guard += 1;
        }
        if d == 0 && entries[i].parent < 0 && hlvl_vec[i] > 0 {
            d = hlvl_vec[i].min(8) as usize;
        }
        entries[i].depth = d;
    }
    // The index table stores nodes grouped by level/parent rather than in
    // reading order. Flatten the parent/child tree depth-first so the reader's
    // flat TOC follows the book order and indentation depth stays consistent.
    let n = entries.len();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots: Vec<usize> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let p = e.parent;
        if p >= 0 && (p as usize) < i {
            children[p as usize].push(i);
        } else {
            roots.push(i);
        }
    }
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut visited = vec![false; n];
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(i) = stack.pop() {
        if visited[i] {
            continue;
        }
        visited[i] = true;
        order.push(i);
        for &c in children[i].iter().rev() {
            stack.push(c);
        }
    }
    for i in 0..n {
        if !visited[i] {
            order.push(i);
        }
    }
    let mut slots: Vec<Option<NcxEntry>> = entries.into_iter().map(Some).collect();
    let ordered: Vec<NcxEntry> = order.into_iter().filter_map(|i| slots[i].take()).collect();
    Some(ordered)
}

/// Read `(ncxidx, text_encoding, extra_data_flags)` from the real MOBI header in the PalmDB
/// record 0. The `mobi` crate zero-fills the parsed header area inside
/// `Mobi::content`, so these fields must come from the file itself.
pub fn read_mobi_header_fields(path: &str) -> Option<(u32, u32, u16)> {
    let mut f = File::open(path).ok()?;
    let mut num_records = [0u8; 2];
    f.seek(SeekFrom::Start(76)).ok()?;
    f.read_exact(&mut num_records).ok()?;
    if u16::from_be_bytes(num_records) == 0 {
        return None;
    }
    let mut entry = [0u8; 8];
    f.seek(SeekFrom::Start(78)).ok()?;
    f.read_exact(&mut entry).ok()?;
    let r0_offset = u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]) as u64;
    let mut hdr = [0u8; 0x100];
    f.seek(SeekFrom::Start(r0_offset)).ok()?;
    f.read_exact(&mut hdr).ok()?;
    let ncxidx = be_u32(&hdr, 0xF4)?;
    let code = be_u32(&hdr, 0x1C).unwrap_or(65001);
    let extra_flags = u16::from_be_bytes([hdr[0xF2], hdr[0xF3]]);
    Some((ncxidx, code, extra_flags))
}

/// Size of the trailing MOBI record data (multibyte character overlap and
/// indexed trailing entries) that follows the compressed text in each text
/// record. Port of calibre `sizeof_trailing_entries` in
/// `reader/mobi6.py`; these bytes are metadata, not part of the text stream,
/// and keeping them both injects garbage into the HTML and shifts every
/// byte position after the first record.
pub fn trailing_entry_size(data: &[u8], extra_flags: u16) -> usize {
    let size = data.len();
    let mut num = 0usize;
    let mut flags = u32::from(extra_flags >> 1);
    while flags != 0 {
        if flags & 1 != 0 {
            let psize = match size.checked_sub(num) {
                Some(p) if p > 0 => p,
                _ => return 0,
            };
            let mut bitpos = 0u32;
            let mut result = 0usize;
            let mut p = psize;
            loop {
                if p == 0 {
                    return 0;
                }
                let v = data[p - 1];
                result |= usize::from(v & 0x7f) << bitpos;
                bitpos += 7;
                p -= 1;
                if v & 0x80 != 0 || bitpos >= 28 || p == 0 {
                    break;
                }
            }
            if result > size.saturating_sub(num) {
                return 0;
            }
            num += result;
        }
        flags >>= 1;
    }
    if extra_flags & 1 != 0 {
        let Some(off) = size.checked_sub(num + 1) else { return 0 };
        num += usize::from(data[off] & 0x03) + 1;
    }
    if num > size {
        0
    } else {
        num
    }
}

/// Insert `<a id="ncxposNNN"></a>` anchors into the raw decompressed HTML at
/// byte positions taken from NCX `pos` tags. Positions inside a tag are moved
/// past the tag's closing `>`, positions inside an entity past its `;`, and
/// positions inside a multi-byte UTF-8 sequence forward to the next character
/// boundary so the surrounding text is never corrupted.
pub fn inject_pos_anchors(raw: &[u8], positions: &[usize]) -> Vec<u8> {
    let mut sorted: Vec<usize> = positions.iter().copied().filter(|&p| p < raw.len()).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut out = Vec::with_capacity(raw.len() + sorted.len() * 28);
    let mut copied = 0usize;
    for &orig in &sorted {
        let mut end = orig;
        // UTF-8 continuation bytes: advance to the next character boundary.
        while end < raw.len() && (raw[end] & 0xC0) == 0x80 {
            end += 1;
        }
        // Inside a markup tag: advance past its closing '>'.
        let prefix = &raw[..end];
        if let Some(lt) = prefix.iter().rposition(|&b| b == b'<') {
            let last_gt = prefix.iter().rposition(|&b| b == b'>');
            if last_gt.map_or(true, |gt| lt > gt) {
                if let Some(rel) = raw[end..].iter().position(|&b| b == b'>') {
                    end += rel + 1;
                } else {
                    end = raw.len();
                }
            }
        }
        // Inside an HTML entity (&name; or &#123;): advance past its ';'.
        if let Some(amp) = raw[..end].iter().rposition(|&b| b == b'&') {
            let between = &raw[amp + 1..end];
            let inside_entity = between.len() <= 32
                && between.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'#')
                && amp + 1 < raw.len();
            if inside_entity {
                if let Some(rel) = raw[end..].iter().take(34).position(|&b| b == b';') {
                    end += rel + 1;
                }
            }
        }
        if end < copied {
            end = copied;
        }
        if end > copied {
            out.extend_from_slice(&raw[copied..end]);
            copied = end;
        }
        out.extend_from_slice(format!("<a id=\"ncxpos{}\"></a>", orig).as_bytes());
    }
    out.extend_from_slice(&raw[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decint_reads_variable_width() {
        assert_eq!(decint(&[0x81], 0), Some((1, 1)));
        assert_eq!(decint(&[0x7f, 0x81], 0), Some(((0x7f << 7) | 1, 2)));
        assert_eq!(decint(&[], 0), None);
    }

    #[test]
    fn rejects_non_indx() {
        assert!(parse_indx_header(b"NOPE").is_none());
    }

    #[test]
    fn trailing_entry_size_strips_indexed_entries() {
        // extra_flags bit 1 set => one backward-varint trailing entry (0x82 = 2 bytes total).
        assert_eq!(trailing_entry_size(b"hi\x82", 0x3 & !1), 2);
        assert_eq!(trailing_entry_size(b"hi", 0), 0);
    }

    #[test]
    fn anchors_survive_utf8_and_tags() {
        let raw = "第一段正文。<p class=\"x\">第二段 &amp; 尾。</p>".as_bytes();
        // Position inside the <p ...> tag and inside the &amp; entity.
        let tag_pos = raw.iter().position(|&b| b == b'c').unwrap() as usize;
        let ent_pos = raw.iter().position(|&b| b == b'm').unwrap() as usize;
        let out = inject_pos_anchors(raw, &[tag_pos, ent_pos]);
        let s = String::from_utf8(out).expect("valid utf8");
        assert!(s.contains("<p class=\"x\"><a id=\"ncxpos"));
        assert!(s.contains("&amp;<a id=\"ncxpos"));
        assert!(s.contains("第二段 &amp; 尾。"));
    }
}
