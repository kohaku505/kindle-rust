//! Minimal, dependency-free KF8/AZW3 container reader.
//!
//! Reassembles the XHTML parts from a standalone MOBI8 file (or the KF8 half
//! of a combo file when its header is the first section):
//!   PalmDB records -> PalmDOC decompression -> rawML -> FDST flows ->
//!   SKEL index + FRAG index -> original XHTML parts.
//!
//! This module only unpacks container structure. HTML/CSS/resource interpretation
//! happens in `input.rs` / `html.rs` / `style.rs`.

use std::collections::BTreeMap;
use std::fs;

#[derive(Clone, Debug)]
pub struct Kf8TocEntry {
    pub title: String,
    pub depth: usize,
    /// Index into `parts` that contains the NCX destination, when resolvable.
    pub part: Option<usize>,
    pub pos: Option<usize>,
    pub pos_fid: Option<(u64, u64)>,
}

#[derive(Clone, Debug)]
pub struct Kf8Book {
    pub raw_ml: Vec<u8>,
    pub parts: Vec<Vec<u8>>,
    /// Non-body flows (CSS, inline style/SVG snippets), 0-based flow index.
    pub extra_flows: Vec<Vec<u8>>,
    pub title: String,
    pub text_records: usize,
    pub skeleton_count: usize,
    pub fragment_count: usize,
    pub first_resource: usize,
    pub resources: Vec<Vec<u8>>,
    /// Official NCX navigation in reading order. Empty when the file has none.
    pub official_toc: Vec<Kf8TocEntry>,
    /// End offset in `raw_ml` of each decompressed text record (debug/audit).
    pub record_ends: Vec<usize>,
    /// Text records whose decoder output length disagreed with the fixed
    /// record size and had to be truncated/padded to keep rawML offsets valid.
    pub repaired_records: usize,
}

fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be_u64(data: &[u8], off: usize) -> Option<u64> {
    let b = data.get(off..off + 8)?;
    Some(u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

fn pdb_records(file: &[u8]) -> Result<Vec<&[u8]>, String> {
    let count = be_u16(file, 76).ok_or("KF8: truncated PalmDB header")? as usize;
    if count == 0 || count > 65535 {
        return Err("KF8: invalid PalmDB record count".to_string());
    }
    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..count {
        let off = be_u32(file, 78 + i * 8).ok_or("KF8: truncated record table")? as usize;
        if off > file.len() {
            return Err("KF8: record offset outside file".to_string());
        }
        offsets.push(off);
    }
    offsets.push(file.len());
    if offsets.windows(2).any(|w| w[1] < w[0]) {
        return Err("KF8: non-monotonic record offsets".to_string());
    }
    Ok((0..count).map(|i| &file[offsets[i]..offsets[i + 1]]).collect())
}

/// PalmDOC LZ77 decompressor (MOBI compression type 2).
pub fn palmdoc_decompress(input: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(input.len().saturating_mul(2));
    let mut p = 0usize;
    while p < input.len() {
        let c = input[p];
        p += 1;
        if (1..=8).contains(&c) {
            let n = c as usize;
            let end = (p + n).min(input.len());
            out.extend_from_slice(&input[p..end]);
            p = end;
        } else if c < 128 {
            out.push(c);
        } else if c >= 192 {
            out.push(b' ');
            out.push(c ^ 128);
        } else if p < input.len() {
            let c2 = input[p];
            p += 1;
            let code = ((c as u16) << 8) | c2 as u16;
            let distance = ((code >> 3) & 0x07ff) as usize;
            let length = ((code & 7) + 3) as usize;
            if distance == 0 || distance > out.len() {
                continue;
            }
            // Byte-by-byte copy handles overlapping runs correctly.
            for _ in 0..length {
                let v = out[out.len() - distance];
                out.push(v);
            }
        }
    }
    out
}

fn trailing_entry_size(data: &[u8]) -> usize {
    let mut num = 0usize;
    if data.len() < 4 {
        return 0;
    }
    for &v in &data[data.len() - 4..] {
        if v & 0x80 != 0 {
            num = 0;
        }
        num = (num << 7) | (v & 0x7f) as usize;
    }
    num
}

fn trim_trailing(mut data: &[u8], trailers: usize, multibyte: bool) -> &[u8] {
    for _ in 0..trailers {
        let num = trailing_entry_size(data);
        if num == 0 || num > data.len() {
            break;
        }
        data = &data[..data.len() - num];
    }
    if multibyte && !data.is_empty() {
        let num = (data[data.len() - 1] & 3) as usize + 1;
        if num <= data.len() {
            data = &data[..data.len() - num];
        }
    }
    data
}

// ---------------------------------------------------------------------------
// INDX / TAGX index parser (port of KindleUnpack's mobi_index.py logic)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct IndxHeader {
    len: usize,
    start: usize,
    count: usize,
    nctoc: usize,
}

#[derive(Clone, Debug)]
struct TagDef {
    tag: u8,
    values_per_entry: u8,
    mask: u8,
    end_flag: u8,
}

#[derive(Clone, Debug)]
struct IndexEntry {
    text: Vec<u8>,
    tags: BTreeMap<u8, Vec<u64>>,
}

fn parse_indx_header(data: &[u8]) -> Result<IndxHeader, String> {
    if data.len() < 0x38 || &data[..4] != b"INDX" {
        return Err("KF8: INDX section missing magic".to_string());
    }
    Ok(IndxHeader {
        len: be_u32(data, 4).ok_or("INDX len")? as usize,
        start: be_u32(data, 4 + 4 * 4).ok_or("INDX start")? as usize,
        count: be_u32(data, 4 + 4 * 5).ok_or("INDX count")? as usize,
        nctoc: be_u32(data, 4 + 4 * 12).ok_or("INDX nctoc")? as usize,
    })
}

fn vwi(data: &[u8], mut pos: usize) -> Result<(usize, u64), String> {
    let start = pos;
    let mut value: u64 = 0;
    loop {
        let b = *data.get(pos).ok_or("KF8: truncated variable-width integer")?;
        pos += 1;
        value = (value << 7) | (b & 0x7f) as u64;
        if b & 0x80 != 0 {
            return Ok((pos - start, value));
        }
        if pos - start >= 10 {
            return Err("KF8: variable-width integer too long".to_string());
        }
    }
}

fn tag_map(control_count: usize, tags: &[TagDef], data: &[u8], start: usize, _end: usize) -> Result<BTreeMap<u8, Vec<u64>>, String> {
    let mut selected: Vec<(u8, Option<u64>, Option<u64>, u8)> = Vec::new();
    let mut control_idx = 0usize;
    let mut data_pos = start.checked_add(control_count).ok_or("tag map overflow")?;
    for t in tags {
        if t.end_flag == 1 {
            control_idx += 1;
            continue;
        }
        let cbyte = *data.get(start + control_idx).ok_or("KF8: tag control byte out of range")?;
        let mut mask = t.mask;
        let mut value = cbyte & mask;
        if value != 0 {
            if value == mask {
                if mask.count_ones() > 1 {
                    let (used, bytes) = vwi(data, data_pos)?;
                    data_pos += used;
                    selected.push((t.tag, None, Some(bytes), t.values_per_entry));
                } else {
                    selected.push((t.tag, Some(1), None, t.values_per_entry));
                }
            } else {
                while mask & 1 == 0 {
                    mask >>= 1;
                    value >>= 1;
                }
                selected.push((t.tag, Some(value as u64), None, t.values_per_entry));
            }
        }
    }
    let mut out: BTreeMap<u8, Vec<u64>> = BTreeMap::new();
    for (tag, count, bytes, per) in selected {
        let mut vals = Vec::new();
        if let Some(count) = count {
            for _ in 0..count {
                for _ in 0..per {
                    let (used, val) = vwi(data, data_pos)?;
                    data_pos += used;
                    vals.push(val);
                }
            }
        } else if let Some(total) = bytes {
            let mut consumed_total: u64 = 0;
            while consumed_total < total {
                let (used, val) = vwi(data, data_pos)?;
                data_pos += used;
                consumed_total += used as u64;
                vals.push(val);
            }
        }
        out.entry(tag).or_default().extend(vals);
    }
    Ok(out)
}

fn read_index(records: &[&[u8]], idx: usize) -> Result<(Vec<IndexEntry>, BTreeMap<u64, String>), String> {
    let main = records.get(idx).ok_or("KF8: index section out of range")?;
    let hdr = parse_indx_header(main)?;
    let tag_start = hdr.len;
    if main.get(tag_start..tag_start + 4) != Some(b"TAGX") {
        return Err("KF8: TAGX missing in INDX section".to_string());
    }
    let first_entry = be_u32(main, tag_start + 4).ok_or("TAGX first entry")? as usize;
    let control_count = be_u32(main, tag_start + 8).ok_or("TAGX control count")? as usize;
    let mut tags = Vec::new();
    let mut off = 12usize;
    while off + 4 <= first_entry {
        let p = tag_start + off;
        tags.push(TagDef {
            tag: main[p],
            values_per_entry: main[p + 1],
            mask: main[p + 2],
            end_flag: main[p + 3],
        });
        off += 4;
    }
    let mut out = Vec::new();
    for j in 0..hdr.count {
        let section = records.get(idx + 1 + j).ok_or("KF8: INDX entry section out of range")?;
        let eh = parse_indx_header(section)?;
        let idxt_pos = eh.start;
        let entry_count = eh.count;
        let mut positions = Vec::with_capacity(entry_count + 1);
        for e in 0..entry_count {
            let pos = be_u16(section, idxt_pos + 4 + 2 * e).ok_or("KF8: truncated IDXT positions")? as usize;
            positions.push(pos);
        }
        positions.push(idxt_pos);
        for e in 0..entry_count {
            let start = positions[e];
            let end = positions[e + 1];
            let tlen = *section.get(start).ok_or("KF8: index entry outside section")? as usize;
            let text = section.get(start + 1..start + 1 + tlen).ok_or("KF8: truncated index entry text")?.to_vec();
            let tags_map = tag_map(control_count, &tags, section, start + 1 + tlen, end)?;
            out.push(IndexEntry { text, tags: tags_map });
        }
    }
    // Compiled CNCX strings (selector strings such as P-//*[@aid='....']).
    let mut cncx: BTreeMap<u64, String> = BTreeMap::new();
    if hdr.nctoc > 0 {
        let cstart = idx + hdr.count + 1;
        let cend = cstart.saturating_add(hdr.nctoc).min(records.len());
        let mut record_offset = 0u64;
        for raw in &records[cstart.min(cend)..cend] {
            let mut pos = 0usize;
            while pos < raw.len() {
                let Ok((used, length)) = vwi(raw, pos) else { break };
                let len = length as usize;
                let s = pos + used;
                if length > 0 && s <= raw.len() {
                    let e = s.saturating_add(len).min(raw.len());
                    cncx.insert(record_offset + pos as u64, String::from_utf8_lossy(&raw[s..e]).into_owned());
                }
                let step = used.saturating_add(len);
                if step == 0 {
                    break;
                }
                pos += step;
            }
            record_offset += 0x10000;
        }
    }
    Ok((out, cncx))
}

fn tag0(tags: &BTreeMap<u8, Vec<u64>>, tag: u8) -> Result<u64, String> {
    tags.get(&tag).and_then(|v| v.first()).copied().ok_or_else(|| format!("KF8: index entry missing tag {tag}"))
}

/// Extract the aid value from a DIV selector such as `P-//*[@aid='7K4G0']`.
fn selector_aid(sel: &str) -> Option<String> {
    let at = sel.find("aid=")?;
    let rest = sel[at + 4..].trim_start();
    let quote = *rest.as_bytes().first()?;
    if quote != b'\'' && quote != b'"' {
        return None;
    }
    let body = &rest[1..];
    let end = body.find(quote as char)?;
    Some(body[..end].to_string())
}

/// Locate the byte range [start, end] of the tag carrying `aid="value"` /
/// `aid='value'` (ASCII case-insensitive), mirroring calibre's
/// `locate_beg_end_of_tag`.
fn locate_tag_by_aid(data: &[u8], aid: &str) -> Option<(usize, usize)> {
    let hay = String::from_utf8_lossy(data).to_ascii_lowercase();
    let aid_l = aid.to_ascii_lowercase();
    for needle in [format!("aid=\"{aid_l}\""), format!("aid='{aid_l}'")] {
        let mut from = 0usize;
        while let Some(rel) = hay[from..].find(&needle) {
            let at = from + rel;
            let before_ok = at == 0 || matches!(data[at - 1], b' ' | b'\t' | b'\r' | b'\n' | b'<');
            if before_ok {
                if let Some(lt) = data[..at].iter().rposition(|&b| b == b'<') {
                    if let Some(rel_gt) = data[at..].iter().position(|&b| b == b'>') {
                        return Some((lt, at + rel_gt));
                    }
                }
            }
            from = at + 1;
        }
    }
    None
}

/// Unpacks a standalone KF8/AZW3 MOBI8 file, or the KF8 half of a combo
/// MOBI7+KF8 file (MOBI7 records ... `BOUNDARY` ... KF8 header at i+1).
pub fn unpack_bytes(file: &[u8]) -> Result<Kf8Book, String> {
    let records = pdb_records(file)?;
    if records.len() < 3 {
        return Err("KF8: too few PalmDB records".to_string());
    }
    let first_version = be_u32(records[0], 0x68).unwrap_or(0);
    let start = if first_version >= 8 {
        0usize
    } else {
        // Combo files carry an exact 8-byte `BOUNDARY` record between the
        // legacy MOBI7 half and the KF8 half.
        let boundary = records
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, r)| r.len() == 8 && &r[..] == b"BOUNDARY")
            .map(|(i, _)| i);
        match boundary {
            Some(i) if i + 1 < records.len() => i + 1,
            _ => return Err(format!("KF8: MOBI version {first_version} has no KF8 header or BOUNDARY record")),
        }
    };
    let header = records[start];
    if header.len() < 0x110 || header.get(16..20) != Some(b"MOBI") {
        return Err("KF8: KF8 section is not a MOBI header".to_string());
    }
    let compression = be_u16(header, 0).unwrap_or(0);
    let text_records = be_u16(header, 8).ok_or("KF8: missing text record count")? as usize;
    let mobi_len = be_u32(header, 0x14).unwrap_or(0) as usize;
    let version = be_u32(header, 0x68).unwrap_or(0);
    if version < 8 {
        return Err(format!("KF8: selected header version {version} is not KF8"));
    }
    let title_off = be_u32(header, 0x54).unwrap_or(0) as usize;
    let title_len = be_u32(header, 0x58).unwrap_or(0) as usize;
    let title = header.get(title_off..title_off.saturating_add(title_len)).map(|b| String::from_utf8_lossy(b).trim_matches('\0').to_string()).unwrap_or_default();
    let flags = be_u16(header, 0xF2).unwrap_or(0);
    if text_records == 0 || start + text_records >= records.len() {
        return Err("KF8: invalid text record count".to_string());
    }
    let huffdic = if compression == 0x4448 {
        Some(
            crate::huffcdic::Huffdic::load(&records, start)
                .map_err(|e| format!("KF8: HUFF/CDIC table error: {e}"))?
                .ok_or_else(|| "KF8: HUFF/CDIC compression but no HUFF record index".to_string())?,
        )
    } else {
        None
    };
    let mut decoded_records: Vec<Vec<u8>> = Vec::with_capacity(text_records);
    for i in 1..=text_records {
        // Strip trailing record metadata with the full calibre-compatible
        // backward-varint algorithm. The old last-4-byte shortcut left bytes
        // behind; the rawML then grew longer than the offsets in SKEL/DIV
        // expect and later chapter boundaries drifted into garbage.
        let raw_rec = records[start + i];
        let trail = crate::mobi_indx::trailing_entry_size(raw_rec, flags);
        let data = &raw_rec[..raw_rec.len().saturating_sub(trail)];
        let decoded: Vec<u8> = match compression {
            1 => data.to_vec(),
            2 => palmdoc_decompress(data),
            0x4448 => {
                let model = huffdic.as_ref().unwrap();
                model
                    .decompress(data)
                    .map_err(|e| format!("KF8: HUFF/CDIC decode error: {e}"))?
            }
            other => return Err(format!("KF8: unsupported compression 0x{other:04x}")),
        };
        decoded_records.push(decoded);
    }
    // Every text record except the last decompresses to the same fixed size.
    // The first record may legitimately be shorter (cover page), so derive
    // the nominal size as the most common decoded length rather than trusting
    // record 1. A few damaged PalmDOC streams decode to a wrong length; left
    // alone, that skews every SKEL/DIV rawML offset that follows. Keep the
    // readable prefix and restore the modal record size so later chapters
    // remain aligned and readable.
    let mut size_hist: BTreeMap<usize, usize> = BTreeMap::new();
    for r in decoded_records.iter().take(text_records.saturating_sub(1)) {
        *size_hist.entry(r.len()).or_insert(0) += 1;
    }
    let nominal_record_size = size_hist.into_iter().max_by_key(|(_, count)| *count).map(|(len, _)| len).unwrap_or(4096);
    let mut raw_ml: Vec<u8> = Vec::with_capacity(nominal_record_size.saturating_mul(text_records));
    let mut record_ends: Vec<usize> = Vec::with_capacity(text_records);
    let mut repaired_records = 0usize;
    for (idx, mut decoded) in decoded_records.into_iter().enumerate() {
        if compression == 2 && idx + 1 < text_records && decoded.len() != nominal_record_size {
            decoded.resize(nominal_record_size, 0);
            repaired_records += 1;
        }
        raw_ml.extend_from_slice(&decoded);
        record_ends.push(raw_ml.len());
    }
    let rel = |raw: u32| -> usize {
        if raw == 0xffff_ffff { usize::MAX } else { raw as usize + start }
    };
    let fdst_idx = rel(be_u32(header, 0xC0).unwrap_or(0xffff_ffff));
    let fdst_count = be_u32(header, 0xC4).unwrap_or(0) as usize;
    let skel_idx = rel(be_u32(header, 0xFC).unwrap_or(0xffff_ffff));
    let frag_idx = rel(be_u32(header, 0xF8).unwrap_or(0xffff_ffff));
    if fdst_count <= 1 || fdst_idx == usize::MAX {
        return Err("KF8: FDST flow table missing".to_string());
    }
    let fdst = records.get(fdst_idx).ok_or("KF8: FDST record out of range")?;
    if fdst.get(..4) != Some(b"FDST") {
        return Err("KF8: bad FDST magic".to_string());
    }
    let nflows = be_u32(fdst, 8).ok_or("FDST count")? as usize;
    let mut starts = Vec::with_capacity(nflows + 1);
    for j in 0..nflows {
        starts.push(be_u32(fdst, 12 + j * 8).ok_or("FDST entry")? as usize);
    }
    starts.push(raw_ml.len());
    if starts.windows(2).any(|w| w[1] < w[0] || w[1] > raw_ml.len()) {
        return Err("KF8: FDST offsets outside rawML".to_string());
    }
    let flows: Vec<&[u8]> = (0..nflows).map(|j| &raw_ml[starts[j]..starts[j + 1]]).collect();
    let body_flow = *flows.first().ok_or("KF8: no body flow")?;

    // Skeleton entries: name, fragment count, position, length.
    let (skel_entries, _) = read_index(&records, skel_idx)?;
    struct Skel { frag_count: usize, pos: usize, len: usize }
    let mut skels = Vec::with_capacity(skel_entries.len());
    for e in &skel_entries {
        skels.push(Skel {
            frag_count: tag0(&e.tags, 1)? as usize,
            pos: tag0(&e.tags, 6)? as usize,
            len: tag0(&e.tags, 6)? as usize,
        });
    }
    // Tag 6 has two values: [position, length]. tag0 returns only first, fix below.
    for (s, e) in skels.iter_mut().zip(skel_entries.iter()) {
        let vals = e.tags.get(&6).ok_or("KF8: skeleton missing tag 6")?;
        if vals.len() < 2 {
            return Err("KF8: skeleton tag 6 has fewer than two values".to_string());
        }
        s.pos = vals[0] as usize;
        s.len = vals[1] as usize;
        s.frag_count = tag0(&e.tags, 1)? as usize;
    }
    struct Frag { insert_pos: usize, start: usize, len: usize, part: Option<usize>, aid: Option<String> }
    let (frag_entries, div_cncx) = read_index(&records, frag_idx)?;
    let mut frags = Vec::with_capacity(frag_entries.len());
    for e in &frag_entries {
        let insert_pos = std::str::from_utf8(&e.text)
            .map_err(|_| "KF8: fragment insert position is not ASCII".to_string())?
            .trim()
            .parse::<usize>()
            .map_err(|_| "KF8: invalid fragment insert position".to_string())?;
        let vals = e.tags.get(&6).ok_or("KF8: fragment missing tag 6")?;
        if vals.len() < 2 {
            return Err("KF8: fragment tag 6 has fewer than two values".to_string());
        }
        let part = e.tags.get(&3).and_then(|v| v.first()).map(|v| *v as usize);
        // tag 2 is a CNCX offset holding the original CSS selector, e.g.
        // `P-//*[@aid='7K4G0']`. The trailing aid identifies the insertion
        // tag when a malformed DIV insert position must be repaired.
        let aid = e
            .tags
            .get(&2)
            .and_then(|v| v.first())
            .and_then(|off| div_cncx.get(off))
            .and_then(|sel| selector_aid(sel));
        frags.push(Frag { insert_pos, start: vals[0] as usize, len: vals[1] as usize, part, aid });
    }
    let mut parts: Vec<Vec<u8>> = Vec::with_capacity(skels.len());
    let mut raw_ranges: Vec<(usize, usize)> = Vec::with_capacity(skels.len());
    let mut frag_ptr = 0usize;
    for skel in &skels {
        let mut base = skel.pos.checked_add(skel.len).ok_or("KF8: skeleton overflow")?;
        if base > body_flow.len() {
            return Err("KF8: skeleton outside body flow".to_string());
        }
        let mut skeleton = body_flow[skel.pos..base].to_vec();
        for _ in 0..skel.frag_count {
            let frag = frags.get(frag_ptr).ok_or("KF8: fragment table exhausted")?;
            let end = base.checked_add(frag.len).ok_or("KF8: fragment overflow")?;
            let slice = body_flow.get(base..end).ok_or("KF8: fragment slice outside body flow")?;
            let mut insert = frag.insert_pos.checked_sub(skel.pos).ok_or("KF8: fragment insertion before skeleton")?;
            // Converted KF8 files sometimes carry DIV insert positions that
            // fall inside a tag (or outside the skeleton). Calibre detects an
            // incomplete tag on either side of the insertion point and
            // recomputes it from the position of the tag named by the DIV
            // selector's aid.
            if insert > skeleton.len() {
                let repaired = frag.aid.as_deref().and_then(|aid| locate_tag_by_aid(&skeleton, aid))
                    .map(|(_, ep)| ep + 1 + frag.start);
                match repaired {
                    Some(pos) if pos <= skeleton.len() => insert = pos,
                    _ => return Err("KF8: fragment insertion outside skeleton".to_string()),
                }
            }
            let tail_inside = {
                let tail = &skeleton[insert..];
                let gt = tail.iter().position(|&b| b == b'>');
                let lt = tail.iter().position(|&b| b == b'<');
                match (gt, lt) {
                    (None, Some(_)) => true,
                    (Some(g), Some(l)) => g < l,
                    _ => false,
                }
            };
            let head_inside = {
                let gt = skeleton[..insert].iter().rposition(|&b| b == b'>');
                let lt = skeleton[..insert].iter().rposition(|&b| b == b'<');
                match (gt, lt) {
                    (None, Some(_)) => true,
                    (Some(g), Some(l)) => g < l,
                    _ => false,
                }
            };
            if tail_inside || head_inside {
                if let Some(aid) = frag.aid.as_deref() {
                    if let Some((_, ep)) = locate_tag_by_aid(&skeleton, aid) {
                        let pos = ep + 1 + frag.start;
                        if pos <= skeleton.len() {
                            insert = pos;
                        }
                    }
                }
            }
            skeleton.splice(insert..insert, slice.iter().copied());
            base = end;
            frag_ptr += 1;
        }
        parts.push(skeleton);
        raw_ranges.push((skel.pos, base));
    }
    let first_resource = rel(be_u32(header, 0x6C).unwrap_or(0xffff_ffff));
    let mut resources = Vec::new();
    if first_resource != usize::MAX && first_resource < records.len() {
        // Resource numbering (`kindle:embed:NNNN`) is 1-based relative to
        // first_resource, so preserve record positions verbatim. Callers
        // decode only recognised image payloads.
        resources = records[first_resource..].iter().map(|r| r.to_vec()).collect();
    }
    // Official KF8 NCX. Each entry normally carries a pos_fid pair
    // (DIV/elems index, offset); the element's tag 3 names the destination
    // skeleton (assembled part). Fall back to the rawML `pos` range when the
    // auxiliary pair is absent.
    let mut official_toc = Vec::new();
    let ncx_raw = be_u32(header, 0xF4).unwrap_or(0xffff_ffff);
    if ncx_raw != 0xffff_ffff {
        let codec = be_u32(header, 0x1C).unwrap_or(65001);
        let sections = &records[start..];
        if let Some(entries) = crate::mobi_indx::read_ncx(sections, ncx_raw as usize, codec) {
            for e in entries {
                let title = e.title.trim().to_string();
                if title.is_empty() {
                    continue;
                }
                // The absolute rawML `pos` gives the destination region
                // directly via the skeleton raw ranges. This is authoritative
                // for the part index; `pos_fid`'s DIV element index only
                // identifies the insertion fragment inside that part (and in
                // fragmented books is not a skeleton ordinal).
                let mut part = e
                    .pos
                    .and_then(|pos| raw_ranges.iter().position(|(s, end)| pos >= *s && pos < *end));
                if part.is_none() {
                    part = e
                        .pos_fid
                        .and_then(|(elem, _)| frags.get(elem as usize))
                        .and_then(|f| f.part)
                        .filter(|p| *p < parts.len());
                }
                official_toc.push(Kf8TocEntry { title, depth: e.depth, part, pos: e.pos, pos_fid: e.pos_fid });
            }
        }
    }
    Ok(Kf8Book {
        extra_flows: flows.iter().skip(1).map(|f| f.to_vec()).collect(),
        raw_ml,
        parts,
        title,
        text_records,
        skeleton_count: skels.len(),
        fragment_count: frags.len(),
        first_resource,
        resources,
        official_toc,
        record_ends,
        repaired_records,
    })
}

pub fn unpack_file(path: &str) -> Result<Kf8Book, String> {
    let bytes = fs::read(path).map_err(|e| format!("KF8 read failed: {e}"))?;
    unpack_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palmdoc_literals_backrefs_and_spaces() {
        // "abcabcabcabc" compressed: literal abc + backref distance 3 length 9.
        // distance 3,length 9 => code=(3<<3)|(9-3)=30 => two-byte 0x00 0x1e is not valid because first c must 0x80..0xbf.
        // Use real-world style: literals a,b,c then backref m=3,n=9 => code=(3<<3)|6=30 => bytes 0x80? top bits are first byte 0x80 | ((code>>8)&0x3f)=0x80, second=0x1e.
        let compressed = [b'a', b'b', b'c', 0x80, 0x1e];
        assert_eq!(palmdoc_decompress(&compressed), b"abcabcabcabc");
        let mut space_case = vec![b'x', 0x80 | b'a']; // 0xe1 => space + 'a'
        space_case.extend_from_slice(&[0x00]);
        assert_eq!(&palmdoc_decompress(&space_case)[..2], b"x ");
    }

    #[test]
    fn trailing_entry_trim() {
        // multibyte flag: last byte &3 =1 => remove 2 bytes.
        assert_eq!(trim_trailing(b"helloXY", 0, true), b"hello");
        // One trailing entry: its final varint byte has the terminator bit.
        assert_eq!(trim_trailing(b"helloX\x82", 1, false), b"hello");
    }

    #[test]
    fn rejects_non_kf8_header() {
        // Tiny file with 1 record offset; parser must error, never panic.
        let mut data = vec![0u8; 200];
        data[76..78].copy_from_slice(&1u16.to_be_bytes());
        data[78..82].copy_from_slice(&200u32.to_be_bytes());
        assert!(unpack_bytes(&data).is_err());
    }
}
