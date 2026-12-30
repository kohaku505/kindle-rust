//! Chapter-opening detection and page-break marking.
//!
//! Two independent signals are used:
//! 1. Official NCX/EPUB3 nav target: for a spine document entry without a
//!    fragment, locate the block inside that document whose text matches the
//!    official chapter label. This prevents a chapter heading from sharing a
//!    page with preceding front matter/TOC tail.
//! 2. Typography/title heuristics for TXT/MOBI/KF8 and untargeted headings:
//!    headings, or short non-sentence paragraphs rendered as display titles
//!    (larger type, or bold + centred).

use crate::model::{Align, Block, BlockKind};
use std::collections::HashSet;
use std::ops::Range;

/// Remove layout whitespace for tolerant title comparison. ASCII is folded to
/// lowercase; punctuation and CJK characters remain significant.
pub fn normalize_title(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{3000}' && *c != '\u{00a0}' && *c != '\u{200b}' && *c != '\u{feff}')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Aggressive comparison key for matching an official nav label against the
/// heading text actually present in the book: keep letters/digits (including
/// CJK) only. Converted MOBI books frequently differ from NCX labels only by
/// punctuation, e.g. NCX `沙丘6：圣殿沙丘` while the heading reads
/// `沙丘6 圣殿沙丘`.
pub fn normalize_title_loose(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        // Keep sentence-ending punctuation: a narrative fragment such as
        // `阿尔萨斯……` must not compare equal to the heading `阿尔萨斯`.
        .filter(|c| c.is_alphanumeric() || matches!(c, '。' | '！' | '？' | '…' | '!' | '?'))
        .collect()
}

/// Find the real chapter-opening block inside one spine document.
pub fn find_title_block(blocks: &[Block], range: Range<usize>, title: &str) -> Option<usize> {
    find_title_core(blocks, range, title, None)
}

/// Same title lookup, optionally ignoring blocks flagged in `skip` (for
/// example a printed Table-of-Contents listing that repeats every label
/// before the actual chapter headings). Only strict title equality is used,
/// plus the common KF8 repetition (`第1章第1章`) where a heading label is
/// rendered twice in one block; narrative sentences that merely mention a
/// short name are not accepted.
pub fn find_title_block_skipping(
    blocks: &[Block],
    range: Range<usize>,
    title: &str,
    skip: &[bool],
) -> Option<usize> {
    find_title_strict(blocks, range, title, Some(skip))
}

/// Strict title equality without a skip list.
pub fn find_title_block_strict(blocks: &[Block], range: Range<usize>, title: &str) -> Option<usize> {
    find_title_strict(blocks, range, title, None)
}

fn find_title_strict(blocks: &[Block], range: Range<usize>, title: &str, skip: Option<&[bool]>) -> Option<usize> {
    let want = normalize_title(title);
    let want_key = normalize_title_loose(title);
    if want.is_empty() || want_key.is_empty() {
        return None;
    }
    let end = range.end.min(blocks.len());
    let start = range.start.min(end);
    for (idx, block) in blocks.iter().enumerate().take(end).skip(start) {
        if skip.map_or(false, |s| s.get(idx).copied().unwrap_or(false)) {
            continue;
        }
        if matches!(block.kind, BlockKind::Image { .. } | BlockKind::Rule) {
            continue;
        }
        let plain = block.plain_text();
        let got = normalize_title(&plain);
        if got.is_empty() {
            continue;
        }
        let got_key = normalize_title_loose(&plain);
        if got == want || got_key == want_key {
            return Some(idx);
        }
        // KF8 chapter openers often render the label twice (`第1章第1章`,
        // `序章：梦序章：梦`) with the first copy underlined.
        if got_key.len() == want_key.len() * 2 && got_key == want_key.repeat(2) {
            return Some(idx);
        }
        // Some converted books label NCX entries by the HTML <title>
        // (`第十四章 樱之坠`) while the visible heading uses another unit
        // (`第十四幕 樱之坠`). Compare the chapter caption after the
        // numeric-unit prefix when both carry one.
        if let (Some(gr), Some(wr)) = (chapter_caption_key(&got_key), chapter_caption_key(&want_key)) {
            if gr == wr {
                return Some(idx);
            }
        }
    }
    None
}

/// For `第<numeral><unit><caption>` return `<caption>`; unit variants
/// 章/幕/回/节/卷/部/篇/集 are treated as interchangeable.
fn chapter_caption_key(key: &str) -> Option<&str> {
    let rest = key.strip_prefix('第')?;
    for (rel, ch) in rest.char_indices() {
        if matches!(ch, '章' | '幕' | '回' | '节' | '卷' | '部' | '篇' | '集') {
            let after = &rest[rel + ch.len_utf8()..];
            return if after.is_empty() { None } else { Some(after) };
        }
        if matches!(ch, '。' | '！' | '？' | '…' | '!' | '?') || rel > 24 {
            break;
        }
    }
    None
}

fn find_title_core(blocks: &[Block], range: Range<usize>, title: &str, skip: Option<&[bool]>) -> Option<usize> {
    let want = normalize_title(title);
    let want_key = normalize_title_loose(title);
    if want.is_empty() || want_key.is_empty() {
        return None;
    }
    let end = range.end.min(blocks.len());
    let start = range.start.min(end);
    let mut relaxed: Option<usize> = None;
    for (idx, block) in blocks.iter().enumerate().take(end).skip(start) {
        if skip.map_or(false, |s| s.get(idx).copied().unwrap_or(false)) {
            continue;
        }
        if matches!(block.kind, BlockKind::Image { .. } | BlockKind::Rule) {
            continue;
        }
        let plain = block.plain_text();
        let got = normalize_title(&plain);
        if got.is_empty() {
            continue;
        }
        if got == want || normalize_title_loose(&plain) == want_key {
            return Some(idx);
        }
        if relaxed.is_none()
            && got.chars().count() <= want.chars().count() + 10
            && (got.contains(&want) || want.contains(&got))
        {
            relaxed = Some(idx);
        }
    }
    relaxed
}

/// Short display-title patterns common in Chinese/English typeset books.
pub fn looks_like_chapter_title(text: &str) -> bool {
    let t = text.trim();
    let count = t.chars().count();
    if count == 0 || count > 48 {
        return false;
    }
    // Do not classify ordinary narrative sentences as titles.
    let tail = t.trim_end_matches(['”', '’', '」', '』', '"', '\'', '）', ')']);
    if tail.ends_with(['。', '！', '？', '；', '，', '.', '!', '?', ';', ',', '…']) {
        return false;
    }
    if t.starts_with('第')
        && count <= 34
        && t.chars().take(16).any(|c| matches!(c, '章' | '节' | '回' | '卷' | '篇' | '部' | '集'))
    {
        return true;
    }
    if count <= 24
        && ["序章", "序言", "序", "楔子", "引子", "前言", "后记", "尾声", "终章", "番外", "附录", "目录"]
            .iter()
            .any(|p| t == *p || t.starts_with(&format!("{p} ")) || t.starts_with(&format!("{p}：")))
    {
        return true;
    }
    // Calibre/Chinese web novels commonly use "之一：标题", "十二、标题".
    if count <= 32
        && t.starts_with('之')
        && t.chars().skip(1).take(4).any(|c| c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&c))
        && (t.contains('：') || t.contains(':') || t.contains('、') || t.contains(' '))
    {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    count <= 70
        && (lower.starts_with("chapter ")
            || lower.starts_with("part ")
            || lower.starts_with("book ")
            || lower.starts_with("prologue")
            || lower.starts_with("epilogue")
            || lower.starts_with("contents"))
}

fn display_title_style(block: &Block) -> bool {
    if !matches!(block.kind, BlockKind::Paragraph) {
        return false;
    }
    if block.runs.is_empty() {
        return false;
    }
    let count = block.plain_text().trim().chars().count();
    if count == 0 || count > 40 {
        return false;
    }
    let max_size = block.runs.iter().map(|r| r.size_em).fold(0.0f32, f32::max);
    let bold = block.runs.iter().any(|r| r.bold);
    let centered = matches!(block.style.align, Align::Center | Align::Right);
    // Body text is normally 1.0em. A clearly enlarged short title, or a
    // bold centred line moderately larger than body, is a chapter heading.
    max_size >= 1.24
        || (bold && centered && max_size >= 1.12)
        || (bold && max_size >= 1.10 && count <= 24)
}

pub fn looks_like_chapter_opening(block: &Block) -> bool {
    match block.kind {
        BlockKind::Heading(level) => level <= 6,
        BlockKind::Paragraph => {
            let text = block.plain_text();
            if text.trim().is_empty() {
                return false;
            }
            // Small-print TOC lists ("第六章", "第七章", ...) are labels, not
            // chapter openings. Tiny styled lines never trigger a page break.
            let max_size = block.runs.iter().map(|r| r.size_em).fold(0.0f32, f32::max);
            if max_size < 0.95 {
                return false;
            }
            let title_pattern = looks_like_chapter_title(&text);
            let styled = display_title_style(block) && !{
                let tail = text.trim_end_matches(['”', '’', '」', '』']);
                tail.ends_with(['。', '！', '？', '；', '，', '.', '!', '?', ';', ','])
            };
            title_pattern || styled
        }
        _ => false,
    }
}

const TOC_LISTING_MIN_RUN: usize = 4;

/// A block that could be mistaken for a chapter opening/TOC entry.
fn toc_listing_candidate(block: &Block) -> bool {
    if matches!(block.kind, BlockKind::Image { .. } | BlockKind::Rule) {
        return false;
    }
    let text = block.plain_text();
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 70 {
        return false;
    }
    // Only semantic headings or explicit title patterns participate. Styled
    // short dialogue lines (bold/centred emphasis) are NOT listing markers;
    // including them could mask a real chapter heading followed by emphasis.
    matches!(block.kind, BlockKind::Heading(_))
        || looks_like_chapter_title(trimmed)
}

fn toc_listing_gap(block: &Block) -> bool {
    if matches!(block.kind, BlockKind::Image { .. }) {
        return false;
    }
    block.plain_text().trim().is_empty()
}

fn is_toc_marker(normalized: &str) -> bool {
    matches!(
        normalized,
        "目录" | "总目录" | "目錄" | "總目錄" | "contents" | "tableofcontents" | "目录contents"
    ) || (normalized.starts_with("目录") && normalized.chars().count() <= 24)
}

fn preceded_by_toc_marker(blocks: &[Block], start: usize) -> bool {
    let mut i = start;
    while i > 0 {
        i -= 1;
        let block = &blocks[i];
        if toc_listing_gap(block) {
            continue;
        }
        let normalized = normalize_title(&block.plain_text());
        return is_toc_marker(&normalized);
    }
    false
}

/// Identify inline table-of-contents listings in the reading flow.
///
/// Many MOBI/AZW/KF8 books (and some TXT conversions) embed a TOC as plain
/// paragraphs: "序章", "第一章", "第二章", … Without this pass every short
/// label looks like a chapter opening, gets `page-break-before`, and produces
/// dozens of nearly blank pages; the heuristic TOC then keeps those first
/// occurrences and jumps to the blank labels instead of the real chapters.
///
/// A cluster needs at least four consecutive title-like blocks (empty spacer
/// paragraphs/rules allowed between them), or at least two directly after a
/// "目录 / 总目录 / Contents" marker. Real chapter openings are isolated from
/// each other by body text, so they stay outside the mask.
pub fn toc_listing_mask(blocks: &[Block]) -> Vec<bool> {
    let mut mask = vec![false; blocks.len()];
    let mut i = 0usize;
    while i < blocks.len() {
        if !toc_listing_candidate(&blocks[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let mut title_indices: Vec<usize> = Vec::new();
        let mut j = i;
        while j < blocks.len() {
            if toc_listing_candidate(&blocks[j]) {
                title_indices.push(j);
                j += 1;
            } else if toc_listing_gap(&blocks[j]) {
                j += 1;
            } else {
                break;
            }
        }
        // A listing is followed by the first real chapter heading. When that
        // heading has the same label as the first listing entry, the run
        // contains a repeated title: the repeat (and everything after it)
        // is real content, not part of the listing.
        let mut listing_len = title_indices.len();
        let mut seen_titles: HashSet<String> = HashSet::with_capacity(title_indices.len());
        let first_title = normalize_title(&blocks[title_indices[0]].plain_text());
        for (a, &idx) in title_indices.iter().enumerate() {
            let title = normalize_title(&blocks[idx].plain_text());
            if !seen_titles.insert(title.clone()) {
                // A repeated FIRST label is the usual listing -> real-book
                // boundary ("序章...第五章" then real 序章 + body). Repeated
                // later labels can just be duplicated inline-TOC entries in
                // multi-volume books; cutting there left the rest of the
                // printed TOC unmasked and polluted the heuristic TOC.
                if a > 0 && title == first_title {
                    listing_len = a;
                    break;
                }
            }
        }
        let marked_run = listing_len >= TOC_LISTING_MIN_RUN
            || (listing_len >= 2 && preceded_by_toc_marker(blocks, start));
        if marked_run {
            for &idx in &title_indices[..listing_len] {
                mask[idx] = true;
            }
        }
        // If a repeated actual heading cut the run short, rescan from it.
        i = if listing_len < title_indices.len() {
            title_indices[listing_len]
        } else {
            j.max(i + 1)
        };
    }
    mask
}

/// Force target blocks (official TOC destinations) to start a fresh page.
/// Returns how many blocks were newly marked.
pub fn mark_targets(blocks: &mut [Block], targets: &[usize]) -> usize {
    let mut count = 0usize;
    for &idx in targets {
        let Some(block) = blocks.get_mut(idx) else { continue };
        if idx == 0 || matches!(block.kind, BlockKind::Image { .. } | BlockKind::Rule) {
            continue;
        }
        if !block.style.page_break_before {
            block.style.page_break_before = true;
            count += 1;
        }
    }
    count
}

/// Typography/title based fallback for formats without official navigation.
pub fn mark_heuristic_headings(blocks: &mut [Block]) -> usize {
    let mut count = 0usize;
    let listing = toc_listing_mask(blocks);
    let mut previous_was_title = false;
    for (idx, block) in blocks.iter_mut().enumerate() {
        if idx == 0 {
            previous_was_title = looks_like_chapter_opening(block);
            continue;
        }
        if listing[idx] {
            previous_was_title = false;
            continue;
        }
        let opening = looks_like_chapter_opening(block);
        // A chapter title followed immediately by a subtitle/display heading
        // belongs on the same opening page. Forcing page-break-before on both
        // produced pages containing only the chapter name. Only the first
        // heading in a consecutive title cluster starts the new page.
        if opening && !previous_was_title && !block.style.page_break_before {
            block.style.page_break_before = true;
            count += 1;
        }
        previous_was_title = opening;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockStyle, TextRun};

    fn para(text: &str, size: f32, bold: bool, align: Align) -> Block {
        Block {
            kind: BlockKind::Paragraph,
            runs: vec![TextRun { text: text.into(), size_em: size, bold, italic: false, underline: false, gray: 0 }],
            style: BlockStyle { align, ..BlockStyle::default() },
            anchors: vec![],
        }
    }

    fn heading(level: u8, text: &str) -> Block {
        let mut b = para(text, 1.4, true, Align::Center);
        b.kind = BlockKind::Heading(level);
        b
    }

    #[test]
    fn finds_official_label_after_front_matter_tail() {
        let blocks = vec![
            para("第六章", 0.85, false, Align::Center),
            para("第七章", 0.85, false, Align::Center),
            para("之十二：余青鸢", 1.42, true, Align::Center),
            para("余青鸢，峨眉人。少年丧父，家境贫寒。", 1.0, false, Align::Left),
        ];
        assert_eq!(find_title_block(&blocks, 0..4, " 之十二：余青鸢 "), Some(2));
        assert_eq!(find_title_block(&blocks, 0..4, "不存在的章节"), None);
        // Search is restricted to the spine document's own block range.
        assert_eq!(find_title_block(&blocks, 3..4, "之十二：余青鸢"), None);
    }

    #[test]
    fn styled_enlarged_centred_title_is_recognised_but_toc_fragments_are_not() {
        let title = para("之一：余青鸢", 1.42, true, Align::Center);
        assert!(looks_like_chapter_opening(&title));
        let toc_tail = para("第六章", 0.9, false, Align::Center);
        assert!(!looks_like_chapter_opening(&toc_tail));
        let narrative = para("余青鸢，峨眉人。少年丧父，家境贫寒。", 1.0, false, Align::Left);
        assert!(!looks_like_chapter_opening(&narrative));
        let chapter_word = para("第三章 风起", 1.0, false, Align::Left);
        assert!(looks_like_chapter_opening(&chapter_word));
    }

    #[test]
    fn marks_chapter_heading_not_preceding_toc_tail() {
        let mut blocks = vec![
            para("第六章", 0.9, false, Align::Center),
            para("第七章", 0.9, false, Align::Center),
            para("之一：余青鸢", 1.42, true, Align::Center),
            para("正文第一段。", 1.0, false, Align::Left),
            heading(2, "第二章 潮汐"),
            para("另一段正文。", 1.0, false, Align::Left),
        ];
        // Official target refinement points to block 2, not the document start.
        assert_eq!(mark_targets(&mut blocks, &[2, 4]), 2);
        assert!(!blocks[0].style.page_break_before);
        assert!(!blocks[1].style.page_break_before);
        assert!(blocks[2].style.page_break_before);
        assert!(!blocks[3].style.page_break_before);
        assert!(blocks[4].style.page_break_before);
        assert!(!blocks[5].style.page_break_before);
    }

    #[test]
    fn inline_toc_cluster_is_masked_but_real_openings_are_page_broken() {
        // Shape observed in sideloaded MOBI6 books: "目 录" followed by a
        // run of chapter labels, then the real headings interleaved with body.
        let mut blocks = vec![para("目 录", 1.0, false, Align::Left)];
        for t in ["序章", "第一章", "第二章", "第三章", "第四章", "第五章"] {
            blocks.push(para(t, 1.0, false, Align::Left));
        }
        for t in ["序章", "第一章"] {
            blocks.push(para(t, 1.0, false, Align::Left));
            blocks.push(para("他察觉到意识恢复。这是正文。", 1.0, false, Align::Left));
        }
        let mask = toc_listing_mask(&blocks);
        assert!(mask[1..=6].iter().all(|x| *x), "inline TOC labels are masked");
        assert!(mask[7..].iter().all(|x| !*x), "real headings and body stay visible");
        assert_eq!(mark_heuristic_headings(&mut blocks), 2);
        assert!(!blocks[1].style.page_break_before);
        assert!(blocks[7].style.page_break_before);
        assert!(blocks[9].style.page_break_before);
    }

    #[test]
    fn four_label_cluster_without_marker_is_masked() {
        let mut blocks = Vec::new();
        for t in ["第一章", "第二章", "第三章", "第四章"] {
            blocks.push(para(t, 1.0, false, Align::Left));
        }
        blocks.push(para("正文开始。", 1.0, false, Align::Left));
        assert_eq!(toc_listing_mask(&blocks).iter().filter(|x| **x).count(), 4);
        assert_eq!(mark_heuristic_headings(&mut blocks), 0);
    }

    #[test]
    fn heuristic_does_not_break_at_ordinary_sentences() {
        let mut blocks = vec![
            para("书名", 1.5, true, Align::Center),
            para("这是正文。它不应该被识别成章节标题。", 1.0, false, Align::Left),
            para("这一段也是普通正文，虽然较短。", 1.0, false, Align::Left),
        ];
        let n = mark_heuristic_headings(&mut blocks);
        assert_eq!(n, 0, "index 0 is skipped and plain sentences stay plain");
        assert!(blocks.iter().all(|b| !b.style.page_break_before));
    }
}
