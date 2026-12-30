//! Block layout and pagination for the pure-Rust Kindle reader.
//!
//! Layout is purely geometric (no Slint dependency): every text segment is
//! assigned an exact page, x/y coordinate, font size and effective ink level.
//! The UI only draws the positioned items, so a line can never be re-wrapped
//! by the toolkit or clipped by an underestimated Text control height.

use crate::model::{Align, Block, BlockKind, BlockStyle, Book, TextRun, TocItem};
use std::collections::HashMap;

/// Width/height in device pixels for Kindle PW3 (1072x1448).
pub const PAGE_WIDTH: f32 = 1072.0;
pub const PAGE_HEIGHT: f32 = 1448.0;
/// Reading surface. The bottom stops above the unobtrusive page footer.
pub const BODY_TOP: f32 = 44.0;
pub const BODY_BOTTOM: f32 = 1390.0;

pub trait TextMetrics {
    /// Advance width in pixels for a single glyph.
    fn advance(&self, ch: char, px: f32) -> f32;
}

struct SpacedMetrics<'a> {
    inner: &'a dyn TextMetrics,
    extra: f32,
}

impl TextMetrics for SpacedMetrics<'_> {
    fn advance(&self, ch: char, px: f32) -> f32 {
        self.inner.advance(ch, px) + self.extra
    }
}

#[derive(Clone, Debug)]
pub struct LayoutOptions {
    pub font_px: f32,
    pub line_factor: f32,
    pub margin_px: f32,
    pub paragraph_gap_px: f32,
    pub night: bool,
    /// User override: render CSS `justify` runs ragged-left.
    pub prefer_left: bool,
    /// User override: ignore publisher/auto first-line indentation.
    pub suppress_indent: bool,
    /// User-selected extra advance per rendered character, in pixels.
    pub letter_spacing_px: f32,
    pub page_width: f32,
    pub page_height: f32,
    pub body_top: f32,
    pub body_bottom: f32,
}

impl LayoutOptions {
    pub fn for_settings(font_px: i32, line_pct: i32, margin_px: i32, night: bool) -> Self {
        Self {
            font_px: font_px as f32,
            line_factor: (line_pct as f32 / 100.0) * 1.12,
            margin_px: margin_px as f32,
            paragraph_gap_px: 0.0,
            night,
            prefer_left: false,
            suppress_indent: false,
            letter_spacing_px: 0.0,
            page_width: PAGE_WIDTH,
            page_height: PAGE_HEIGHT,
            body_top: BODY_TOP,
            body_bottom: BODY_BOTTOM,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PositionedText {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub text: String,
    pub font_px: f32,
    pub bold: bool,
    pub italic: bool,
    pub letter_spacing: f32,
    /// Effective ink level after night inversion (0 black .. 255 white).
    pub gray: u8,
}

#[derive(Clone, Debug)]
pub struct PositionedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub gray: u8,
}

#[derive(Clone, Debug)]
pub struct PositionedImage {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub key: String,
    pub alt: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub texts: Vec<PositionedText>,
    pub rects: Vec<PositionedRect>,
    pub images: Vec<PositionedImage>,
}

#[derive(Clone, Debug)]
pub struct ResolvedTocItem {
    pub title: String,
    pub depth: usize,
    pub page: Option<usize>,
    pub official: bool,
}

#[derive(Clone, Debug)]
pub struct LayoutResult {
    pub pages: Vec<Page>,
    pub block_pages: Vec<usize>,
    pub toc: Vec<ResolvedTocItem>,
    pub placed_images: usize,
    pub image_placeholders: usize,
}

#[derive(Clone, Copy, Debug)]
struct RunStyle {
    size_em: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    gray: u8,
}

impl RunStyle {
    fn from_run(r: &TextRun) -> Self {
        Self {
            size_em: r.size_em,
            bold: r.bold,
            italic: r.italic,
            underline: r.underline,
            gray: r.gray,
        }
    }

    fn same(&self, other: &Self) -> bool {
        (self.size_em - other.size_em).abs() < 0.001
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.gray == other.gray
    }
}

#[derive(Clone, Debug)]
enum AtomKind {
    Char(char),
    Word(String),
    Space,
    Break,
}

impl AtomKind {
    fn char_count(&self) -> usize {
        match self {
            AtomKind::Char(_) | AtomKind::Space => 1,
            AtomKind::Word(text) => text.chars().count(),
            AtomKind::Break => 0,
        }
    }

    fn first_char(&self) -> Option<char> {
        match self {
            AtomKind::Char(ch) => Some(*ch),
            AtomKind::Word(text) => text.chars().next(),
            AtomKind::Space => Some(' '),
            AtomKind::Break => None,
        }
    }

    fn push_to(&self, out: &mut String) {
        match self {
            AtomKind::Char(ch) => out.push(*ch),
            AtomKind::Word(text) => out.push_str(text),
            AtomKind::Space => out.push(' '),
            AtomKind::Break => {}
        }
    }
}

#[derive(Clone, Debug)]
struct Atom {
    kind: AtomKind,
    style: RunStyle,
    width: f32,
}

#[derive(Clone, Debug)]
struct Segment {
    text: String,
    style: RunStyle,
    width: f32,
    chars: usize,
}

fn cannot_start_line(ch: char) -> bool {
    matches!(
        ch,
        '，' | '。' | '、' | '；' | '：' | '？' | '！' | '）' | '】' | '》' | '」' | '』'
            | '”' | '’' | '…' | '—' | '·' | '～' | '％' | '‰' | '℃'
            | ',' | '.' | ';' | ':' | '?' | '!' | ')' | ']' | '}' | '%' | '°'
    )
}

fn cannot_end_line(ch: char) -> bool {
    matches!(
        ch,
        '（' | '【' | '《' | '「' | '『' | '“' | '‘' | '(' | '[' | '{' | '¥' | '￥' | '£'
    )
}

struct Layouter<'a> {
    metrics: &'a dyn TextMetrics,
    opts: &'a LayoutOptions,
    pages: Vec<Page>,
    cursor_y: f32,
    page_has_content: bool,
    bg_rect: Option<usize>,
    placed_images: usize,
    image_placeholders: usize,
    /// Reused across blocks so a 70k-paragraph book does not allocate and
    /// grow a fresh per-character Atom vector for every paragraph.
    atoms: Vec<Atom>,
    /// Reused line-segment vector; emit_line moves each String out and leaves
    /// the allocation in place for the next line.
    segments: Vec<Segment>,
}

impl<'a> Layouter<'a> {
    fn new(metrics: &'a dyn TextMetrics, opts: &'a LayoutOptions) -> Self {
        Self {
            metrics,
            opts,
            pages: vec![Page::default()],
            cursor_y: opts.body_top,
            page_has_content: false,
            bg_rect: None,
            placed_images: 0,
            image_placeholders: 0,
            atoms: Vec::new(),
            segments: Vec::new(),
        }
    }

    fn ink(&self, css_gray: u8) -> u8 {
        if self.opts.night { 255 - css_gray } else { css_gray }
    }

    fn new_page(&mut self) {
        self.pages.push(Page::default());
        self.cursor_y = self.opts.body_top;
        self.page_has_content = false;
        self.bg_rect = None;
    }

    fn save_bg_rect(&mut self, bg_gray: Option<u8>, left: f32, width: f32, height: f32) {
        if let Some(g) = bg_gray {
            let ink = self.ink(g);
            let page = self.pages.last_mut().unwrap();
            if let Some(idx) = self.bg_rect {
                if let Some(rect) = page.rects.get_mut(idx) {
                    rect.height += height;
                    return;
                }
            }
            let idx = page.rects.len();
            page.rects.push(PositionedRect {
                x: left,
                y: self.cursor_y,
                width,
                height,
                gray: ink,
            });
            self.bg_rect = Some(idx);
        }
    }

    fn atomize(&self, runs: &[TextRun], atoms: &mut Vec<Atom>) {
        atoms.clear();
        for run in runs {
            let style = RunStyle::from_run(run);
            let px = self.opts.font_px * style.size_em;
            // Stream chars directly from the run. The previous collect::<Vec<char>>()
            // allocated up to four bytes per glyph for every paragraph only to
            // read it sequentially once; on the single A9 that dominated GC-free
            // allocator traffic during repagination.
            let mut chars = run.text.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '\n' {
                    atoms.push(Atom {
                        style,
                        width: 0.0,
                        kind: AtomKind::Break,
                    });
                } else if ch == ' ' || ch == '\t' {
                    atoms.push(Atom {
                        style,
                        width: self.metrics.advance(' ', px).max(px * 0.22),
                        kind: AtomKind::Space,
                    });
                } else if ch.is_ascii_alphanumeric()
                    || (ch.is_ascii_punctuation() && !cannot_start_line(ch) && ch != '"' && ch != '\'')
                {
                    // Keep Latin words/numbers together; punctuation inside a
                    // word (apostrophe, hyphen, slash) is included.
                    let mut word = String::new();
                    let mut width = 0.0f32;
                    let wordish = |c: char| {
                        c.is_ascii_alphanumeric()
                            || matches!(c, '\'' | '’' | '_' | '-' | '/' | '@' | '#' | '&' | '+')
                    };
                    if wordish(ch) {
                        let mut c = ch;
                        loop {
                            word.push(c);
                            width += self.metrics.advance(c, px).max(if c == ' ' { px * 0.22 } else { 0.0 });
                            match chars.peek().copied() {
                                Some(next) if wordish(next) => c = next,
                                _ => break,
                            }
                            chars.next();
                        }
                    } else {
                        word.push(ch);
                        width = self.metrics.advance(ch, px);
                    }
                    atoms.push(Atom { kind: AtomKind::Word(word), style, width });
                } else {
                    let width = self.metrics.advance(ch, px).max(px * 0.32);
                    atoms.push(Atom { kind: AtomKind::Char(ch), style, width });
                }
            }
        }
    }

    fn append_segment(cur: &mut Vec<Segment>, atom: &Atom) {
        let count = atom.kind.char_count();
        if count == 0 {
            return;
        }
        if let Some(last) = cur.last_mut() {
            if last.style.same(&atom.style) {
                atom.kind.push_to(&mut last.text);
                last.width += atom.width;
                last.chars += count;
                return;
            }
        }
        let mut text = String::with_capacity(count + 1);
        atom.kind.push_to(&mut text);
        cur.push(Segment {
            text,
            style: atom.style.clone(),
            width: atom.width,
            chars: count,
        });
    }

    fn timed_width(cur: &mut Vec<Segment>) -> f32 {
        // Remove trailing spaces from a wrapped line.
        while let Some(last) = cur.last_mut() {
            if last.text.ends_with(' ') {
                let new_len = last.text.trim_end_matches(' ').len();
                let removed = last.text.len() - new_len;
                last.text.truncate(new_len);
                let unit = if last.chars > 0 { last.width / last.chars as f32 } else { 0.0 };
                last.width -= unit * removed as f32;
                last.chars = last.chars.saturating_sub(removed);
                if last.text.is_empty() {
                    cur.pop();
                }
            } else {
                break;
            }
        }
        cur.iter().map(|s| s.width).sum()
    }

    fn pop_last_char(cur: &mut Vec<Segment>, metrics: &dyn TextMetrics, base_px: f32) -> Option<Atom> {
        let last = cur.last_mut()?;
        let ch = last.text.pop()?;
        let width = metrics.advance(ch, base_px * last.style.size_em).max(base_px * last.style.size_em * 0.2);
        last.width = (last.width - width).max(0.0);
        last.chars = last.chars.saturating_sub(1);
        let style = last.style.clone();
        if last.text.is_empty() {
            cur.pop();
        }
        Some(Atom { style, width, kind: AtomKind::Char(ch) })
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_line(
        &mut self,
        segs: &mut Vec<Segment>,
        justify_ok: bool,
        style: &BlockStyle,
        left: f32,
        avail: f32,
        default_px: f32,
        bg_gray: Option<u8>,
    ) {
        let _total = Self::timed_width(segs);
        // Trim leading spaces too (normally consumed by the wrapper).
        while let Some(first) = segs.first_mut() {
            if first.text.starts_with(' ') {
                let new_len = first.text.trim_start_matches(' ').len();
                let removed = first.text.len() - new_len;
                first.text.drain(..removed);
                let unit = if first.chars > 0 { first.width / first.chars as f32 } else { 0.0 };
                first.width -= unit * removed as f32;
                first.chars = first.chars.saturating_sub(removed);
                if first.text.is_empty() {
                    segs.remove(0);
                }
            } else {
                break;
            }
        }
        let max_font = segs
            .iter()
            .map(|s| self.opts.font_px * s.style.size_em)
            .fold(default_px, f32::max)
            .max(1.0);
        // Never allocate a line box smaller than the glyph box: this is the
        // guard that keeps the bottom line from being sliced at the clip edge.
        let factor = style.line_height.unwrap_or(self.opts.line_factor).max(1.28);
        let line_h = max_font * factor;
        if self.cursor_y + line_h > self.opts.body_bottom + 0.01 && self.page_has_content {
            self.new_page();
        }
        let visible_width = segs.iter().map(|s| s.width).sum::<f32>();
        let mut extra_spacing = 0.0f32;
        if style.align == Align::Justify && !self.opts.prefer_left && justify_ok && visible_width + 2.0 < avail {
            let gaps: usize = segs.iter().map(|s| s.chars).sum::<usize>().saturating_sub(1);
            if gaps > 0 {
                extra_spacing = ((avail - visible_width) / gaps as f32).min(max_font * 0.42);
            }
        }
        let user_spacing = self.opts.letter_spacing_px;
        let drawn_width = visible_width
            + segs
                .iter()
                .map(|s| extra_spacing * s.chars.saturating_sub(1) as f32)
                .sum::<f32>();
        let offset = match style.align {
            Align::Center => ((avail - drawn_width) / 2.0).max(0.0),
            Align::Right => (avail - drawn_width).max(0.0),
            _ => 0.0,
        };
        self.save_bg_rect(bg_gray, left, avail, line_h);
        self.page_has_content = true;
        let night = self.opts.night;
        let ink = move |g: u8| if night { 255 - g } else { g };
        let page = self.pages.last_mut().unwrap();
        let mut x = left + offset;
        for seg in segs.drain(..) {
            let Segment { text, style: seg_style, width, chars } = seg;
            let font_px = self.opts.font_px * seg_style.size_em;
            let vis_w = width + extra_spacing * chars.saturating_sub(1) as f32;
            page.texts.push(PositionedText {
                x,
                y: self.cursor_y,
                width: vis_w,
                text,
                font_px,
                bold: seg_style.bold,
                italic: seg_style.italic,
                letter_spacing: extra_spacing + user_spacing,
                gray: ink(seg_style.gray),
            });
            if seg_style.underline {
                page.rects.push(PositionedRect {
                    x,
                    y: self.cursor_y + font_px * 1.03,
                    width: vis_w.max(2.0),
                    height: (font_px * 0.055).max(1.5),
                    gray: ink(seg_style.gray),
                });
            }
            x += vis_w + extra_spacing;
        }
        self.cursor_y += line_h;
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_text_block(
        &mut self,
        block: &Block,
        left: f32,
        avail: f32,
        bg_gray: Option<u8>,
        style: &BlockStyle,
        default_px: f32,
    ) {
        let mut atoms = std::mem::take(&mut self.atoms);
        self.atomize(&block.runs, &mut atoms);
        if atoms.is_empty() {
            self.atoms = atoms;
            return;
        }
        // Publisher CSS converted from print often carries a positive
        // text-indent on centred titles (e.g. Calibre's `text-align:center;
        // text-indent:3em`). Applying it geometrically shifts the visual
        // centre to the right, making a heading look neither centred nor
        // left-aligned. Optical centring wins for centre-aligned lines.
        let indent = if style.align == Align::Center || self.opts.suppress_indent {
            None
        } else {
            style.indent_first_em.map(|e| e * self.opts.font_px)
        };
        // Take the reusable buffer while this block uses it, then put it back
        // at the end. flush() drains segments in place, preserving capacity
        // across every line instead of allocating per wrapped line.
        let mut cur = std::mem::take(&mut self.segments);
        let mut cur_width = 0.0f32;
        let mut first_line = true;
        let line_avail = |first: bool, indent: Option<f32>| -> f32 {
            if first {
                if let Some(px) = indent {
                    (avail - px).max(40.0)
                } else {
                    avail
                }
            } else {
                avail
            }
        };
        let line_left = |first: bool, indent: Option<f32>| -> f32 {
            if first {
                if let Some(px) = indent {
                    left + px
                } else {
                    left
                }
            } else {
                left
            }
        };
        let flush = |this: &mut Self,
                     cur: &mut Vec<Segment>,
                     cur_width: &mut f32,
                     first_line: &mut bool,
                     justify_ok: bool| {
            let was_first = *first_line;
            // Indent is represented geometrically by changing the line box;
            // emit_line receives per-line left/avail.
            let la = line_avail(was_first, indent);
            let ll = line_left(was_first, indent);
            this.emit_line(cur, justify_ok, style, ll, la, default_px, bg_gray);
            *cur_width = 0.0;
            *first_line = false;
        };

        for atom in &atoms {
            match &atom.kind {
                AtomKind::Break => {
                    if !cur.is_empty() || !first_line {
                        flush(self, &mut cur, &mut cur_width, &mut first_line, false);
                    }
                }
                AtomKind::Space => {
                    if cur.is_empty() {
                        continue;
                    }
                    // Spaces at the start of a line are dropped. A run of
                    // spaces has already been normalized by the parser.
                    if cur.last().map(|s| s.text.ends_with(' ')).unwrap_or(false) {
                        continue;
                    }
                    Self::append_segment(&mut cur, atom);
                    cur_width += atom.width;
                }
                _ => {
                    let la = line_avail(first_line, indent);
                    let first_ch = atom.kind.first_char().unwrap_or(' ');
                    if cur.is_empty() {
                        self.push_atom_with_split(atom, &mut cur, &mut cur_width, la);
                        continue;
                    }
                    if cur_width + atom.width <= la + 0.5 || (cannot_start_line(first_ch) && atom.width <= la * 0.6) {
                        Self::append_segment(&mut cur, atom);
                        cur_width += atom.width;
                        continue;
                    }
                    // Do not leave opening punctuation at the end of a line.
                    let mut carry: Vec<Atom> = Vec::new();
                    loop {
                        let last_ch = cur.last().and_then(|s| s.text.chars().last());
                        if last_ch.map(cannot_end_line).unwrap_or(false) {
                            if let Some(popped) = Self::pop_last_char(&mut cur, self.metrics, self.opts.font_px) {
                                cur_width = (cur_width - popped.width).max(0.0);
                                carry.push(popped);
                            } else {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    if cur.is_empty() {
                        // Entire previous line consisted of opening marks:
                        // keep them attached by putting everything on this line.
                        for c in carry.into_iter().rev() {
                            Self::append_segment(&mut cur, &c);
                            cur_width += c.width;
                        }
                        self.push_atom_with_split(atom, &mut cur, &mut cur_width, la);
                        continue;
                    }
                    flush(self, &mut cur, &mut cur_width, &mut first_line, true);
                    for c in carry.into_iter().rev() {
                        Self::append_segment(&mut cur, &c);
                        cur_width += c.width;
                    }
                    let la2 = line_avail(first_line, indent);
                    self.push_atom_with_split(atom, &mut cur, &mut cur_width, la2);
                }
            }
        }
        if !cur.is_empty() {
            flush(self, &mut cur, &mut cur_width, &mut first_line, false);
        }
        self.atoms = atoms;
        self.segments = cur;
    }

    fn push_atom_with_split(
        &self,
        atom: &Atom,
        cur: &mut Vec<Segment>,
        cur_width: &mut f32,
        avail: f32,
    ) {
        if atom.width <= avail || atom.kind.char_count() <= 1 {
            Self::append_segment(cur, atom);
            *cur_width += atom.width;
            return;
        }
        // A single word longer than the line: split by character.
        let px = self.opts.font_px * atom.style.size_em;
        if let AtomKind::Word(word) = &atom.kind {
            for ch in word.chars() {
                let w = self.metrics.advance(ch, px);
                let tiny = Atom { kind: AtomKind::Char(ch), style: atom.style.clone(), width: w };
                Self::append_segment(cur, &tiny);
                *cur_width += w;
            }
        }
    }

    fn placeholder(&mut self, left: f32, avail: f32, style: &BlockStyle, label: &str) {
        self.image_placeholders += 1;
        let px = self.opts.font_px * 0.8;
        let run = TextRun {
            text: label.to_string(),
            size_em: 0.8,
            bold: false,
            italic: false,
            underline: false,
            gray: 110,
        };
        let run_style = RunStyle::from_run(&run);
        let width = label.chars().map(|c| self.metrics.advance(c, px)).sum();
        let mut segs = vec![Segment { text: label.to_string(), style: run_style, width, chars: label.chars().count() }];
        self.emit_line(
            &mut segs,
            false,
            style,
            left,
            avail,
            px,
            style.background_gray,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_image(
        &mut self,
        block: &Block,
        left: f32,
        avail: f32,
        style: &BlockStyle,
        dims: Option<(u32, u32)>,
        alt: &str,
        width_em: Option<f32>,
        width_percent: Option<f32>,
        height_em: Option<f32>,
        height_percent: Option<f32>,
        max_width_em: Option<f32>,
        max_width_percent: Option<f32>,
        max_height_em: Option<f32>,
        max_height_percent: Option<f32>,
    ) -> bool {
        let Some((iw, ih)) = dims else { return false };
        if iw == 0 || ih == 0 {
            return false;
        }
        let base = self.opts.font_px;
        let content_h = self.opts.body_bottom - self.opts.body_top;
        let nw = iw as f32;
        let nh = ih as f32;
        let scale_css = base / 16.0;
        let mut w: Option<f32> = None;
        let mut h: Option<f32> = None;
        if let Some(e) = width_em {
            w = Some(e * base);
        } else if let Some(p) = width_percent {
            w = Some(avail * p / 100.0);
        }
        if let Some(e) = height_em {
            h = Some(e * base);
        } else if let Some(p) = height_percent {
            h = Some(content_h * p / 100.0);
        }
        let (mut tw, mut th) = match (w, h) {
            // HTML width+height attributes / CSS px are a bounding box for
            // e-book illustrations: fit the natural aspect within it instead
            // of stretching to both values (which squeezed 墨水戰爭1 images).
            (Some(w), Some(h)) => {
                let r = (w / nw).min(h / nh);
                (nw * r, nh * r)
            }
            (Some(w), None) => (w, w * nh / nw),
            (None, Some(h)) => (h * nw / nh, h),
            (None, None) => (nw * scale_css, nh * scale_css),
        };
        if tw <= 0.0 || th <= 0.0 {
            return false;
        }
        let mut max_w = avail;
        if let Some(e) = max_width_em {
            max_w = max_w.min(e * base);
        }
        if let Some(p) = max_width_percent {
            max_w = max_w.min(avail * p / 100.0);
        }
        let mut max_h = content_h * 0.98;
        if let Some(e) = max_height_em {
            max_h = max_h.min(e * base);
        }
        if let Some(p) = max_height_percent {
            max_h = max_h.min(content_h * p / 100.0);
        }
        // Only shrink to fit; explicit width:100% may enlarge smaller images.
        let ratio = (max_w / tw).min(max_h / th).min(1.0);
        tw *= ratio;
        th *= ratio;
        if tw < 4.0 || th < 4.0 {
            return false;
        }
        if self.cursor_y + th > self.opts.body_bottom + 0.01 && self.page_has_content {
            self.new_page();
        }
        let x = match style.align {
            Align::Center => left + ((avail - tw) / 2.0).max(0.0),
            Align::Right => left + (avail - tw).max(0.0),
            _ => left,
        };
        let y = self.cursor_y;
        self.save_bg_rect(style.background_gray, left, avail, th);
        let page = self.pages.last_mut().unwrap();
        let key = match &block.kind {
            BlockKind::Image { key, .. } => key.clone(),
            _ => String::new(),
        };
        page.images.push(PositionedImage { x, y, width: tw, height: th, key, alt: alt.to_string() });
        self.placed_images += 1;
        self.cursor_y += th;
        self.page_has_content = true;
        true
    }
}

pub fn layout_book(book: &Book, metrics: &dyn TextMetrics, opts: &LayoutOptions) -> LayoutResult {
    layout_book_with_progress(book, metrics, opts, &mut |_, _| {})
}

/// Same as `layout_book`, reporting completed block count / total blocks so a
/// slow reflow on the device can drive a progress indicator.
pub fn layout_book_with_progress(
    book: &Book,
    metrics: &dyn TextMetrics,
    opts: &LayoutOptions,
    progress: &mut dyn FnMut(usize, usize),
) -> LayoutResult {
    let mut ignore_pages = |_: &[Page]| {};
    let never_cancel = || false;
    layout_book_controlled(book, metrics, opts, progress, &mut ignore_pages, &never_cancel)
        .expect("non-cancellable layout must finish")
}

/// Paginate in document order while exposing completed pages and a cooperative
/// cancellation point. `on_pages` only ever receives a stable prefix: the
/// current last page may still receive more lines, so it is withheld until a
/// subsequent page is opened (or until layout finishes). Returning `None`
/// means the caller cancelled; no partial `LayoutResult` is exposed as final.
pub fn layout_book_controlled(
    book: &Book,
    metrics: &dyn TextMetrics,
    opts: &LayoutOptions,
    progress: &mut dyn FnMut(usize, usize),
    on_pages: &mut dyn FnMut(&[Page]),
    should_cancel: &dyn Fn() -> bool,
) -> Option<LayoutResult> {
    // User letter-spacing is part of every character advance during line
    // breaking, so extra tracking never pushes glyphs outside a line.
    let spaced = SpacedMetrics { inner: metrics, extra: opts.letter_spacing_px };
    let mut lay = Layouter::new(&spaced, opts);
    let mut block_pages: Vec<usize> = Vec::with_capacity(book.blocks.len());
    let base = opts.font_px;
    let mut prev_margin_bottom = 0.0f32;
    let total_blocks = book.blocks.len().max(1);
    let mut emitted_pages = 0usize;
    for (block_index, block) in book.blocks.iter().enumerate() {
        if should_cancel() {
            return None;
        }
        // Whenever new_page() opens another page, all earlier pages are final.
        // Publish only that stable prefix so a preview can never later change.
        let ready_pages = lay.pages.len().saturating_sub(1);
        if ready_pages > emitted_pages {
            on_pages(&lay.pages[..ready_pages]);
            emitted_pages = ready_pages;
        }
        if block_index % 4 == 0 || block_index + 1 == total_blocks {
            progress(block_index + 1, total_blocks);
        }
        if block.style.page_break_before && lay.page_has_content {
            lay.new_page();
            prev_margin_bottom = 0.0;
        }
        let margin_top = block.style.margin_top_em * base
            + if matches!(block.kind, BlockKind::Paragraph) { opts.paragraph_gap_px } else { 0.0 };
        // CSS margin collapsing between adjacent blocks: the larger of the
        // previous bottom margin and this block's top margin.
        if lay.page_has_content {
            let advance = margin_top.max(prev_margin_bottom);
            // Keep a heading with the first lines of its following text.
            // Without this, a chapter heading can land as the last item on a
            // page while its body starts on the next page.
            let next_is_text = book.blocks.get(block_index + 1).map(|b| {
                matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading(_)) && !b.runs.is_empty()
            }).unwrap_or(false);
            if matches!(block.kind, BlockKind::Heading(_)) && next_is_text {
                let heading_px = block.runs.iter().map(|r| opts.font_px * r.size_em).fold(opts.font_px, f32::max);
                let heading_line = heading_px
                    * block.style.line_height.unwrap_or(opts.line_factor).max(1.28);
                let next_px = book.blocks[block_index + 1]
                    .runs.iter().map(|r| opts.font_px * r.size_em).fold(opts.font_px, f32::max);
                let next_line = next_px * opts.line_factor.max(1.28);
                if lay.cursor_y + advance + heading_line + next_line * 1.8 > opts.body_bottom {
                    lay.new_page();
                    prev_margin_bottom = 0.0;
                } else {
                    lay.cursor_y += advance;
                }
            } else {
                lay.cursor_y += advance;
            }
        }
        // User margin is authoritative for page gutters. Many converted
        // MOBI/EPUB books put symmetric publisher margins on body paragraphs
        // (e.g. 2.5em on both sides); adding those to the user margin creates
        // a narrow central column and inconsistent-looking page margins.
        // Strip only the symmetric part; any asymmetric remainder stays as a
        // relative indent for quotes/lists. Negative CSS margins never expand
        // text outside the user's safe area.
        let style_left = block.style.margin_left_em.max(0.0) * base;
        let style_right = block.style.margin_right_em.max(0.0) * base;
        let symmetric_gutter = style_left.min(style_right);
        let left = opts.margin_px + (style_left - symmetric_gutter);
        let right = opts.page_width - opts.margin_px - (style_right - symmetric_gutter);
        let avail = (right - left).max(120.0);
        // If the vertical gap pushed the cursor beyond the page, roll over.
        if lay.cursor_y > opts.body_bottom - base * 0.9 && lay.page_has_content {
            lay.new_page();
        }
        block_pages.push(lay.pages.len() - 1);
        lay.bg_rect = None;
        let default_px = block
            .runs
            .iter()
            .map(|r| opts.font_px * r.size_em)
            .fold(opts.font_px, f32::max);
        match &block.kind {
            BlockKind::Paragraph | BlockKind::Heading(_) => {
                if !block.runs.is_empty() {
                    let bg = block.style.background_gray;
                    lay.layout_text_block(block, left, avail, bg, &block.style, default_px);
                }
            }
            BlockKind::Rule => {
                let thickness = 2.0f32;
                if lay.cursor_y + thickness > opts.body_bottom && lay.page_has_content {
                    lay.new_page();
                }
                let rule_gray = lay.ink(110);
                let page = lay.pages.last_mut().unwrap();
                page.rects.push(PositionedRect {
                    x: left,
                    y: lay.cursor_y,
                    width: avail,
                    height: thickness,
                    gray: rule_gray,
                });
                lay.cursor_y += thickness;
                lay.page_has_content = true;
            }
            BlockKind::Image {
                key,
                alt,
                width_em,
                width_percent,
                height_em,
                height_percent,
                max_width_em,
                max_width_percent,
                max_height_em,
                max_height_percent,
            } => {
                let dims = book.images.get(key).map(|a| (a.width, a.height));
                let placed = lay.layout_image(
                    block,
                    left,
                    avail,
                    &block.style,
                    dims,
                    alt,
                    *width_em,
                    *width_percent,
                    *height_em,
                    *height_percent,
                    *max_width_em,
                    *max_width_percent,
                    *max_height_em,
                    *max_height_percent,
                );
                if !placed {
                    let label = if alt.trim().is_empty() {
                        "[图片]".to_string()
                    } else {
                        format!("[图片：{}]", alt.trim())
                    };
                    lay.placeholder(left, avail, &block.style, &label);
                }
            }
        }
        prev_margin_bottom = block.style.margin_bottom_em * base;
        // The bottom margin is held until the next block starts, where it
        // collapses with that block's top margin (or disappears at a page top).
        lay.bg_rect = None;
    }
    let toc: Vec<ResolvedTocItem> = book
        .toc
        .iter()
        .map(|t: &TocItem| ResolvedTocItem {
            title: t.title.clone(),
            depth: t.depth,
            page: t.block.and_then(|b| block_pages.get(b).copied()),
            official: t.official,
        })
        .collect();
    if emitted_pages < lay.pages.len() {
        on_pages(&lay.pages);
    }
    Some(LayoutResult {
        pages: lay.pages,
        block_pages,
        toc,
        placed_images: lay.placed_images,
        image_placeholders: lay.image_placeholders,
    })
}

/// Find text heading blocks for heuristic TOC (used when no official TOC).
pub fn heuristic_toc(blocks: &[Block]) -> Vec<TocItem> {
    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let listing = crate::chapters::toc_listing_mask(blocks);
    let title_at = |i: usize| -> Option<String> {
        let b = blocks.get(i)?;
        let title = match b.kind {
            BlockKind::Heading(_) | BlockKind::Paragraph => b.plain_text().trim().to_string(),
            _ => return None,
        };
        if title.is_empty() || title.chars().count() > 70 {
            return None;
        }
        let title_like = matches!(b.kind, BlockKind::Heading(_))
            || crate::html::looks_like_heading_title(&title)
            || crate::chapters::looks_like_chapter_title(&title);
        title_like.then_some(title)
    };
    for (idx, b) in blocks.iter().enumerate() {
        if listing[idx] {
            continue;
        }
        let Some(title) = title_at(idx) else { continue };
        // Printed inline TOC pages are dense runs of title-like paragraphs.
        // Even when the listing mask is split by an unusual separator, an
        // entry sandwiched between other title-like entries is a printed TOC
        // label, not a real chapter opening (real headings are followed by
        // body prose). Exclude those from navigation so the visible ordered
        // list only links to actual reading positions.
        // Look past empty spacer paragraphs only. Do NOT look past a real
        // body paragraph: serialized books often have one short body block
        // between consecutive chapter headings (heading, body, heading), and
        // a fixed +/-2 window wrongly treated those real headings as a
        // printed-TOC cluster (observed: 白骨大圣 only 7 TOC entries).
        let prev_content = (0..idx)
            .rev()
            .find(|&i| !blocks[i].plain_text().trim().is_empty());
        let next_content = (idx + 1..blocks.len())
            .find(|&i| !blocks[i].plain_text().trim().is_empty());
        let dense_before = prev_content.map(|i| title_at(i).is_some()).unwrap_or(false);
        let dense_after = next_content.map(|i| title_at(i).is_some()).unwrap_or(false);
        if dense_before || dense_after {
            continue;
        }
        let is_heading = matches!(b.kind, BlockKind::Heading(_))
            || crate::html::looks_like_heading_title(&title)
            || crate::chapters::looks_like_chapter_title(&title);
        if is_heading && seen.insert(title.clone()) {
            out.push(TocItem { title, depth: 0, block: Some(idx), official: false });
        }
    }
    // Some converted MOBI6 files keep the printed TOC labels but drop the
    // heading markup for the first chapters before the first real Heading
    // block. Recover those leading labels from the masked printed TOC and map
    // them to the first narrative block (the start of the story after the
    // printed TOC), then continue with the exact headings below. Only do this
    // when the printed list actually contains the first detected heading, so
    // unrelated front-matter labels are never invented as chapters.
    if let Some(first_actual) = out.first().cloned() {
        let want = crate::chapters::normalize_title(&first_actual.title);
        // The printed TOC ends at the last masked listing label before the
        // first real heading; the very next block is the start of the story
        // (possibly the missing opening chapters themselves).
        let anchor_block = first_actual.block.unwrap_or(blocks.len());
        let first_narrative = (0..anchor_block).rev().find(|&i| listing[i]).map(|i| (i + 1).min(blocks.len()));
        let mut leading: Vec<String> = Vec::new();
        let mut matched = false;
        if let Some(anchor) = first_narrative {
            for i in 0..anchor {
                if !listing[i] {
                    continue;
                }
                let text = blocks[i].plain_text().trim().to_string();
                let norm = crate::chapters::normalize_title(&text);
                if norm.is_empty() || matches!(norm.as_str(), "目录" | "总目录" | "目錄" | "總目錄" | "contents") {
                    continue;
                }
                if norm == want {
                    matched = true;
                    break;
                }
                if look_like_leading_label(&text) {
                    leading.push(text);
                    if leading.len() > 12 {
                        break;
                    }
                }
            }
        }
        if matched && !leading.is_empty() && leading.len() <= 12 {
            let synthetic: Vec<TocItem> = leading
                .into_iter()
                .map(|title| TocItem {
                    title,
                    depth: first_actual.depth,
                    block: Some(first_narrative.unwrap()),
                    official: false,
                })
                .collect();
            let mut merged = synthetic;
            merged.extend(out);
            return merged;
        }
    }
    out
}

fn look_like_leading_label(text: &str) -> bool {
    let t = text.trim();
    t == "序" || t.starts_with("序章") || t.starts_with("楔子") || t.starts_with("引子")
        || t.starts_with("第") && t.chars().count() <= 34
            && t.chars().take(12).any(|c| matches!(c, '卷' | '章' | '节' | '部' | '篇'))
}

/// Debug helper for image-heavy books: count images per page.
pub fn page_image_counts(pages: &[Page]) -> HashMap<usize, usize> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if p.images.is_empty() { None } else { Some((i, p.images.len())) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockKind, BlockStyle, TextRun};
    use std::collections::HashMap;

    struct FakeMetrics;
    impl TextMetrics for FakeMetrics {
        fn advance(&self, ch: char, px: f32) -> f32 {
            if ch == ' ' {
                px * 0.5
            } else if ch.is_ascii() {
                px * 0.6
            } else {
                px
            }
        }
    }

    fn run(text: &str) -> TextRun {
        TextRun { text: text.to_string(), size_em: 1.0, bold: false, italic: false, underline: false, gray: 0 }
    }

    fn para(text: &str) -> Block {
        Block { kind: BlockKind::Paragraph, runs: vec![run(text)], style: BlockStyle::default(), anchors: vec![] }
    }

    fn opts() -> LayoutOptions {
        LayoutOptions {
            font_px: 40.0,
            line_factor: 1.4,
            margin_px: 48.0,
            night: false,
            page_width: 1072.0,
            page_height: 1448.0,
            body_top: 44.0,
            body_bottom: 1390.0,
            ..LayoutOptions::for_settings(40, 125, 48, false)
        }
    }

    #[test]
    fn every_line_stays_above_footer_and_inside_body() {
        let long: String = "读万卷书行万里路。".repeat(160);
        let book = Book { title: "t".into(), blocks: vec![para(&long)], ..Book::default() };
        let layout = layout_book(&book, &FakeMetrics, &opts());
        assert!(layout.pages.len() >= 3);
        let mut last_y_per_page = vec![f32::NEG_INFINITY; layout.pages.len()];
        let mut total_chars = 0usize;
        for (pi, page) in layout.pages.iter().enumerate() {
            for t in &page.texts {
                assert!(t.x >= 48.0 - 0.1, "x={} page {} on margin", t.x, pi);
                assert!(t.y >= 44.0, "y={} above body", t.y);
                // Glyph box bottom, including a conservative 1.25em font box,
                // must finish above the footer zone.
                assert!(t.y + t.font_px * 1.25 <= 1390.0 + 0.5, "line at y={} px={} crosses footer on page {}", t.y, t.font_px, pi);
                last_y_per_page[pi] = last_y_per_page[pi].max(t.y);
                total_chars += t.text.chars().count();
            }
        }
        assert_eq!(total_chars, long.chars().count(), "no text lost or duplicated");
    }

    #[test]
    fn wrapped_cjk_punctuation_never_starts_a_line() {
        let text = "天地玄黄宇宙洪荒，日月盈昃辰宿列张。".repeat(12);
        let book = Book { title: "t".into(), blocks: vec![para(&text)], ..Book::default() };
        let layout = layout_book(&book, &FakeMetrics, &opts());
        for page in &layout.pages {
            let mut by_y: Vec<f32> = page.texts.iter().map(|t| t.y).collect();
            by_y.sort_by(|a, b| a.partial_cmp(b).unwrap());
            by_y.dedup();
            for y in by_y {
                let line: String = page.texts.iter().filter(|t| (t.y - y).abs() < 0.1).map(|t| t.text.as_str()).collect();
                let first = line.chars().next().unwrap();
                assert!(!matches!(first, '，' | '。'), "line starts with forbidden punctuation: {line}");
            }
        }
    }

    #[test]
    fn inline_styles_keep_exact_order_and_bold() {
        let block = Block {
            kind: BlockKind::Paragraph,
            runs: vec![
                run("普通"),
                TextRun { text: "加粗".into(), size_em: 1.0, bold: true, italic: false, underline: true, gray: 0 },
                run("再普通"),
            ],
            style: BlockStyle::default(),
            anchors: vec![],
        };
        let book = Book { title: "t".into(), blocks: vec![block], ..Book::default() };
        let layout = layout_book(&book, &FakeMetrics, &opts());
        let page = &layout.pages[0];
        assert_eq!(page.texts.len(), 3);
        let all: String = page.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(all, "普通加粗再普通");
        assert!(page.texts[0].x < page.texts[1].x && page.texts[1].x < page.texts[2].x);
        assert!(page.texts[1].bold);
        assert!(page.rects.iter().any(|r| (r.width - 80.0).abs() < 0.5), "underline width for 2 CJK glyphs");
    }

    #[test]
    fn official_toc_maps_anchor_to_page_not_label_search() {
        let mut p1 = para("这里没有目录标题。");
        p1.anchors.push("/c.xhtml#secret".into());
        let mut p2 = para("实为第二章起点".repeat(80).as_str());
        p2.anchors.push("/c.xhtml#ch2".into());
        let book = Book {
            title: "t".into(),
            blocks: vec![p1, p2],
            toc: vec![
                TocItem { title: "第二章".into(), depth: 0, block: Some(1), official: true },
                TocItem { title: "缺失锚点".into(), depth: 0, block: None, official: true },
            ],
            ..Book::default()
        };
        let layout = layout_book(&book, &FakeMetrics, &opts());
        assert!(layout.pages.len() >= 1, "sample paginates");
        assert_eq!(layout.toc[0].page, Some(0));
        assert_eq!(layout.toc[1].page, None, "unresolved official target is not guessed by text");
    }

    #[test]
    fn inline_image_sits_between_text_blocks() {
        let mut b1 = para("前文。");
        b1.runs.truncate(1);
        let img = Block {
            kind: BlockKind::Image {
                key: "/I/a.png".into(), alt: "图".into(),
                width_em: None, width_percent: None, height_em: None, height_percent: None,
                max_width_em: Some(20.0), max_width_percent: None, max_height_em: None, max_height_percent: None,
            },
            runs: vec![],
            style: BlockStyle::default(),
            anchors: vec![],
        };
        let b3 = para("后文。");
        let mut images = HashMap::new();
        images.insert("/I/a.png".to_string(), crate::model::ImageAsset { bytes: vec![], width: 600, height: 300 });
        let book = Book { title: "t".into(), blocks: vec![b1, img, b3], images, ..Book::default() };
        let layout = layout_book(&book, &FakeMetrics, &opts());
        let page = &layout.pages[0];
        assert_eq!(layout.placed_images, 1);
        let image = &page.images[0];
        let before = page.texts.iter().find(|t| t.text == "前文。").unwrap();
        let after = page.texts.iter().find(|t| t.text == "后文。").unwrap();
        assert!(before.y < image.y && image.y + image.height <= after.y + 0.1);
        assert!((image.width / image.height - 2.0).abs() < 0.01, "aspect preserved");
    }

    #[test]
    fn night_inverts_text_and_background() {
        let mut p = para("夜间");
        p.style.background_gray = Some(200);
        let book = Book { title: "t".into(), blocks: vec![p], ..Book::default() };
        let day = layout_book(&book, &FakeMetrics, &opts());
        assert_eq!(day.pages[0].texts[0].gray, 0);
        let mut no = opts();
        no.night = true;
        let night = layout_book(&book, &FakeMetrics, &no);
        assert_eq!(night.pages[0].texts[0].gray, 255);
        assert!(night.pages[0].rects.iter().any(|r| r.gray == 55));
    }

    #[test]
    fn reader_paragraph_gap_alignment_and_indent_overrides_work() {
        let mut p1 = para(&"天".repeat(40));
        p1.style.align = Align::Justify;
        let mut p2 = para("第二段开头。");
        p2.style.indent_first_em = Some(2.0);
        let book = Book { title: "t".into(), blocks: vec![p1, p2], ..Book::default() };
        let base = layout_book(&book, &FakeMetrics, &opts());
        assert!(base.pages[0].texts.iter().any(|t| t.letter_spacing > 0.0), "CSS justify distributes slack");
        let second_base = base.pages[0].texts.iter().find(|t| t.text == "第二段开头。").unwrap().clone();
        assert!(second_base.x > 48.0 + 40.0, "first-line indent shifts geometry");

        let mut no_justify = opts();
        no_justify.prefer_left = true;
        let left = layout_book(&book, &FakeMetrics, &no_justify);
        assert!(left.pages[0].texts.iter().all(|t| t.letter_spacing == 0.0));

        let mut gap = opts();
        gap.paragraph_gap_px = 24.0;
        let spaced = layout_book(&book, &FakeMetrics, &gap);
        let second_spaced = spaced.pages[0].texts.iter().find(|t| t.text == "第二段开头。").unwrap();
        assert!((second_spaced.y - second_base.y - 24.0).abs() < 0.6);

        let mut no_indent = opts();
        no_indent.suppress_indent = true;
        let flush = layout_book(&book, &FakeMetrics, &no_indent);
        let second_flush = flush.pages[0].texts.iter().find(|t| t.text == "第二段开头。").unwrap();
        assert!((second_flush.x - 48.0).abs() < 0.6, "suppressed indent starts on the margin");
    }

    #[test]
    fn heading_is_moved_to_next_page_instead_of_being_left_alone() {
        // Two body lines fill y=44..156; a heading line fits at 156..212 but
        // leaves too little room for its following text on this short test page.
        let filler = para(&"正".repeat(30));
        let mut head = para("第一章 风起");
        head.kind = BlockKind::Heading(1);
        let body = para("章节正文随后开始。");
        let book = Book { title: "t".into(), blocks: vec![filler, head, body], ..Book::default() };
        let mut short = opts();
        short.body_bottom = 260.0;
        let layout = layout_book(&book, &FakeMetrics, &short);
        assert_eq!(layout.block_pages[0], 0);
        assert_eq!(layout.block_pages[1], 1, "heading must not be orphaned at the page bottom");
        assert_eq!(layout.block_pages[2], 1);
        assert!(layout.pages[1].texts.iter().any(|t| t.text.contains("第一章")));
    }

    #[test]
    fn user_margin_replaces_symmetric_publisher_gutters_but_keeps_relative_indent() {
        let opts = opts();
        let base = opts.font_px;
        let mut symmetric = para("正文段落");
        symmetric.style.margin_left_em = 2.5;
        symmetric.style.margin_right_em = 2.5;
        let layout = layout_book(&Book { title: "t".into(), blocks: vec![symmetric], ..Book::default() }, &FakeMetrics, &opts);
        let line = &layout.pages[0].texts[0];
        assert!((line.x - opts.margin_px).abs() < 0.6, "symmetric 2.5em gutter must not stack on user margin");
        assert!(line.x + line.width <= opts.page_width - opts.margin_px + 1.0);

        let mut asymmetric = para("引文段落");
        asymmetric.style.margin_left_em = 3.75;
        asymmetric.style.margin_right_em = 2.5;
        let layout = layout_book(&Book { title: "t".into(), blocks: vec![asymmetric], ..Book::default() }, &FakeMetrics, &opts);
        let line = &layout.pages[0].texts[0];
        assert!((line.x - (opts.margin_px + 1.25 * base)).abs() < 0.6, "asymmetric remainder stays as relative indent");

        let mut negative = para("负边距");
        negative.style.margin_left_em = -2.0;
        negative.style.margin_right_em = -3.0;
        let layout = layout_book(&Book { title: "t".into(), blocks: vec![negative], ..Book::default() }, &FakeMetrics, &opts);
        assert!((layout.pages[0].texts[0].x - opts.margin_px).abs() < 0.6, "negative CSS margins never expand outside user margin");
    }

    #[test]
    fn controlled_layout_only_publishes_stable_prefixes() {
        let mut blocks = Vec::new();
        for i in 0..24 {
            let a = para(&format!("第{i:02}段开始。{}", "春".repeat(280)));
            let mut b = para(&format!("第{i:02}段结尾。{}", "光".repeat(180)));
            b.style.page_break_before = i % 5 == 0;
            blocks.push(a);
            blocks.push(b);
        }
        let book = Book { title: "t".into(), blocks, ..Book::default() };
        let options = opts();
        let baseline = layout_book(&book, &FakeMetrics, &options);
        assert!(baseline.pages.len() >= 20);

        let mut snapshots: Vec<Vec<Page>> = Vec::new();
        let mut on_pages = |pages: &[Page]| snapshots.push(pages.to_vec());
        let never_cancel = || false;
        let streamed = layout_book_controlled(
            &book,
            &FakeMetrics,
            &options,
            &mut |_, _| {},
            &mut on_pages,
            &never_cancel,
        )
        .expect("layout completes");
        assert!(snapshots.len() > 4, "completed pages arrive during layout");
        let mut previous_len = 0usize;
        for snapshot in &snapshots {
            assert!(snapshot.len() > previous_len, "published prefix only grows");
            previous_len = snapshot.len();
            for (i, page) in snapshot.iter().enumerate() {
                assert_eq!(
                    format!("{page:?}"),
                    format!("{:?}", &baseline.pages[i]),
                    "published page {i} must already be final"
                );
            }
        }
        assert_eq!(snapshots.last().unwrap().len(), baseline.pages.len());
        assert_eq!(format!("{:?}", streamed.pages), format!("{:?}", baseline.pages));
        assert_eq!(format!("{:?}", streamed.block_pages), format!("{:?}", baseline.block_pages));
        assert_eq!(format!("{:?}", streamed.toc), format!("{:?}", baseline.toc));
        assert_eq!(streamed.placed_images, baseline.placed_images);
        assert_eq!(streamed.image_placeholders, baseline.image_placeholders);
    }

    #[test]
    fn controlled_layout_cancellation_returns_no_result() {
        let book = Book {
            title: "t".into(),
            blocks: (0..16).map(|i| para(&format!("{i}{}", "文".repeat(400)))).collect(),
            ..Book::default()
        };
        let mut on_pages = |_: &[Page]| {};
        let always_cancel = || true;
        let result = layout_book_controlled(
            &book,
            &FakeMetrics,
            &opts(),
            &mut |_, _| {},
            &mut on_pages,
            &always_cancel,
        );
        assert!(result.is_none(), "cancelled layout never masquerades as complete");
    }
}
