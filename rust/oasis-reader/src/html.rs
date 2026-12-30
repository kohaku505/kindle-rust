//! Tolerant HTML/XHTML tokenizer and block/inline builder.
//!
//! The builder is shared by EPUB XHTML and MOBI HTML. It preserves document
//! order: text runs, headings, inline `<img>` placements (as image blocks in
//! the surrounding flow), rules, ids and inline styles.

use crate::model::{anchor_key, resolve_path, Align, Block, BlockKind, BlockStyle, TextRun};
use crate::style::{ElementKey, NodeStyle, StyleEngine};
use std::collections::HashMap;

#[derive(Debug)]
enum Token {
    Start(String, Vec<(String, String)>, bool),
    End(String),
    Text(String),
}

fn decode_entity(ent: &str) -> Option<char> {
    let named = match ent {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{00a0}'),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "hellip" => Some('…'),
        "ldquo" => Some('“'),
        "rdquo" => Some('”'),
        "lsquo" => Some('‘'),
        "rsquo" => Some('’'),
        "laquo" => Some('«'),
        "raquo" => Some('»'),
        "middot" => Some('·'),
        "bull" => Some('•'),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "trade" => Some('™'),
        "times" => Some('×'),
        "divide" => Some('÷'),
        "deg" => Some('°'),
        "plusmn" => Some('±'),
        "yen" => Some('¥'),
        "pound" => Some('£'),
        "euro" => Some('€'),
        "sect" => Some('§'),
        "para" => Some('¶'),
        "zwj" => Some('\u{200d}'),
        "zwnj" => Some('\u{200c}'),
        "shy" => Some('\u{00ad}'),
        "thinsp" => Some('\u{2009}'),
        "ensp" => Some('\u{2002}'),
        "emsp" => Some('\u{2003}'),
        _ => None,
    };
    if let Some(ch) = named {
        return Some(ch);
    }
    let value = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if let Some(dec) = ent.strip_prefix('#') {
        dec.parse::<u32>().ok()
    } else {
        None
    };
    value.and_then(char::from_u32)
}

pub(crate) fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let semi = after.find(';').filter(|&s| s > 0 && s <= 14);
        if let Some(s) = semi {
            let ent = &after[..s];
            if let Some(ch) = decode_entity(ent) {
                out.push(ch);
                rest = &after[s + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn find_ci(haystack: &str, needle_lower: &str, from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    let lower = haystack[from..].to_ascii_lowercase();
    lower.find(needle_lower).map(|p| p + from)
}

fn tokenize(html: &str) -> Vec<Token> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut text_start = 0usize;
    let flush_text = |tokens: &mut Vec<Token>, start: usize, end: usize, html: &str| {
        if end > start {
            tokens.push(Token::Text(decode_entities(&html[start..end])));
        }
    };
    while i < len {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // Comments and declarations.
        if html[i..].starts_with("<!--") {
            flush_text(&mut tokens, text_start, i, html);
            let end = html[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(len);
            i = end;
            text_start = i;
            continue;
        }
        if html[i..].starts_with("<![CDATA[") {
            flush_text(&mut tokens, text_start, i, html);
            let end = html[i + 9..].find("]]>").map(|p| i + 9 + p).unwrap_or(len);
            tokens.push(Token::Text(html[i + 9..end].to_string()));
            i = (end + 3).min(len);
            text_start = i;
            continue;
        }
        if html[i..].starts_with("<!") || html[i..].starts_with("<?") {
            flush_text(&mut tokens, text_start, i, html);
            let end = html[i..].find('>').map(|p| i + p + 1).unwrap_or(len);
            i = end;
            text_start = i;
            continue;
        }
        // Closing tag.
        if i + 1 < len && bytes[i + 1] == b'/' {
            flush_text(&mut tokens, text_start, i, html);
            let (inner_end, end) = match html[i..].find('>') {
                Some(p) => (i + p, i + p + 1),
                // Malformed trailing closing tag without '>': stop at the
                // string end (which is always a valid UTF-8 boundary).
                None => (len, len),
            };
            let inner = html[(i + 2).min(len)..inner_end.max((i + 2).min(len))].trim();
            let name: String = inner
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-' || *c == '_')
                .collect::<String>()
                .rsplit(':')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !name.is_empty() {
                tokens.push(Token::End(name));
            }
            i = end;
            text_start = i;
            continue;
        }
        // Start or empty tag; '<' followed by whitespace/other is plain text.
        let next = bytes.get(i + 1).copied().unwrap_or(b' ');
        if !(next.is_ascii_alphabetic() || next == b'_' || next == b':') {
            i += 1;
            continue;
        }
        // Find '>' respecting quoted attribute values. A quote only opens a
        // quoted value when it follows '='; converted MOBI files sometimes
        // contain corrupted fragments such as `<f1em">` where treating the
        // stray quote as an opening delimiter would swallow thousands of
        // following characters (entire chapters) up to some later quote.
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        let mut last_nonspace = 0u8;
        let mut malformed = false;
        while j < len {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                    last_nonspace = q;
                }
                j += 1;
                continue;
            }
            if (b == b'"' || b == b'\'') && last_nonspace == b'=' {
                quote = Some(b);
                j += 1;
                continue;
            }
            if b == b'>' {
                break;
            }
            if !b.is_ascii_whitespace() {
                last_nonspace = b;
            }
            if j - i > 8192 {
                malformed = true;
                break;
            }
            j += 1;
        }
        if j >= len || malformed {
            // Not a usable tag: keep the '<' as plain text rather than
            // dropping the remainder of the document.
            i += 1;
            continue;
        }
        flush_text(&mut tokens, text_start, i, html);
        let inner = &html[i + 1..j];
        let self_closing = inner.trim_end().ends_with('/');
        let body = inner.trim_end().trim_end_matches('/');
        // Split name and attributes.
        let mut k = 0usize;
        let b = body.as_bytes();
        while k < b.len() && !b[k].is_ascii_whitespace() {
            k += 1;
        }
        let raw_name = &body[..k];
        let name = raw_name
            .rsplit(':')
            .next()
            .unwrap_or(raw_name)
            .to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut p = k;
        while p < b.len() {
            while p < b.len() && b[p].is_ascii_whitespace() {
                p += 1;
            }
            if p >= b.len() {
                break;
            }
            let ns = p;
            while p < b.len() && !b[p].is_ascii_whitespace() && b[p] != b'=' {
                p += 1;
            }
            let aname = body[ns..p].to_ascii_lowercase();
            while p < b.len() && b[p].is_ascii_whitespace() {
                p += 1;
            }
            let mut value = String::new();
            if p < b.len() && b[p] == b'=' {
                p += 1;
                while p < b.len() && b[p].is_ascii_whitespace() {
                    p += 1;
                }
                if p < b.len() && (b[p] == b'"' || b[p] == b'\'') {
                    let q = b[p];
                    p += 1;
                    let vs = p;
                    while p < b.len() && b[p] != q {
                        p += 1;
                    }
                    value = decode_entities(&body[vs..p]);
                    if p < b.len() {
                        p += 1;
                    }
                } else {
                    let vs = p;
                    while p < b.len() && !b[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    value = decode_entities(&body[vs..p]);
                }
            }
            if !aname.is_empty() {
                attrs.push((aname, value));
            }
        }
        let is_void = self_closing
            || matches!(
                name.as_str(),
                "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link"
                    | "meta" | "param" | "source" | "track" | "wbr"
            );
        tokens.push(Token::Start(name.clone(), attrs, is_void));
        i = j + 1;
        // Raw-text elements: jump to their closing tag.
        if !is_void && matches!(name.as_str(), "script" | "style") {
            let close = format!("</{}", name);
            if let Some(pos) = find_ci(html, &close, i) {
                if pos > i {
                    tokens.push(Token::Text(html[i..pos].to_string()));
                }
                i = pos;
            }
        }
        text_start = i;
    }
    flush_text(&mut tokens, text_start, len, html);
    tokens
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html" | "body" | "div" | "section" | "article" | "main" | "header" | "footer"
            | "aside" | "nav" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote"
            | "pre" | "ul" | "ol" | "li" | "dl" | "dt" | "dd" | "table" | "thead" | "tbody"
            | "tfoot" | "tr" | "td" | "th" | "figure" | "figcaption" | "hr" | "address"
            | "center"
    )
}

fn is_skip_tag(tag: &str) -> bool {
    matches!(tag, "head" | "title" | "script" | "style" | "svg" | "noscript" | "template")
}

fn block_kind_for(tag: &str) -> BlockKind {
    match tag {
        "h1" => BlockKind::Heading(1),
        "h2" => BlockKind::Heading(2),
        "h3" => BlockKind::Heading(3),
        "h4" => BlockKind::Heading(4),
        "h5" => BlockKind::Heading(5),
        "h6" => BlockKind::Heading(6),
        _ => BlockKind::Paragraph,
    }
}

struct Frame {
    tag: String,
    key: ElementKey,
    style: NodeStyle,
    is_block: bool,
    li_prefix: Option<String>,
    ol_count: usize,
}

struct ActiveBlock {
    kind: BlockKind,
    style: BlockStyle,
    runs: Vec<TextRun>,
    anchors: Vec<String>,
    prefix_pending: Option<String>,
}

pub struct HtmlDocument {
    pub blocks: Vec<Block>,
    pub anchors: HashMap<String, usize>,
}

struct Builder<'a> {
    engine: &'a StyleEngine,
    doc_path: &'a str,
    block_offset: usize,
    frames: Vec<Frame>,
    active: Option<ActiveBlock>,
    pending_anchors: Vec<String>,
    blocks: Vec<Block>,
    anchors: HashMap<String, usize>,
    skip: Vec<String>,
}

impl<'a> Builder<'a> {
    fn push_block(&mut self, block: Block) {
        let global = self.block_offset + self.blocks.len();
        for a in &block.anchors {
            self.anchors.insert(a.clone(), global);
        }
        self.blocks.push(block);
    }

    fn flush(&mut self) {
        let Some(mut active) = self.active.take() else { return };
        // Trim leading/trailing whitespace and newlines across the runs.
        while let Some(first) = active.runs.first_mut() {
            let trimmed_len = first.text.trim_start_matches([' ', '\t', '\n', '\r', '\u{00a0}']).len();
            if trimmed_len == 0 {
                active.runs.remove(0);
            } else {
                let cut = first.text.len() - trimmed_len;
                if cut > 0 {
                    first.text.drain(..cut);
                }
                break;
            }
        }
        while let Some(last) = active.runs.last_mut() {
            let trimmed_len = last.text.trim_end_matches([' ', '\t', '\n', '\r', '\u{00a0}']).len();
            if trimmed_len == 0 {
                active.runs.pop();
            } else {
                last.text.truncate(trimmed_len);
                break;
            }
        }
        let meaningful = active.runs.iter().any(|r| !r.text.trim().is_empty());
        if !meaningful {
            // Keep ids from empty blocks available for the next real block.
            let mut anchors = active.anchors;
            anchors.append(&mut self.pending_anchors);
            self.pending_anchors = anchors;
            return;
        }
        let mut anchors = active.anchors;
        anchors.append(&mut self.pending_anchors);
        active.anchors = anchors;
        let mut block_style = active.style;
        if matches!(active.kind, BlockKind::Paragraph) && block_style.indent_first_em.is_none() {
            // The old path joined the whole paragraph (often thousands of
            // chars) twice just to ask a heuristic that rejects anything over
            // 70 chars. Scan once for CJK and keep only a bounded prefix; the
            // first/last runs are already trimmed, so no boundary whitespace
            // can be hidden beyond the probe.
            const HEADING_PROBE_CHARS: usize = 71;
            let mut has_cjk = false;
            let mut probe = String::with_capacity(HEADING_PROBE_CHARS);
            let mut total_chars = 0usize;
            for run in &active.runs {
                for c in run.text.chars() {
                    if ('\u{4e00}'..='\u{9fff}').contains(&c) {
                        has_cjk = true;
                    }
                    if total_chars < HEADING_PROBE_CHARS {
                        probe.push(if c == '\n' { ' ' } else { c });
                    }
                    total_chars += 1;
                }
            }
            if has_cjk && (total_chars > 70 || !looks_like_heading_title(&probe)) {
                // Preserve the established Chinese paragraph style unless an
                // author rule (including `text-indent: 0`) overrides it.
                let em = active.runs.first().map(|r| r.size_em).unwrap_or(1.0);
                block_style.indent_first_em = Some(2.0 * em);
            }
        }
        self.push_block(Block {
            kind: active.kind,
            runs: active.runs,
            style: block_style,
            anchors: active.anchors,
        });
    }

    fn ensure_active(&mut self) -> Option<&mut ActiveBlock> {
        if self.active.is_none() {
            let frame_index = self.frames.iter().rposition(|f| f.is_block)?;
            let frame = &self.frames[frame_index];
            let mut block_style = frame.style.to_block();
            // Nested block containers add their own horizontal margins to
            // the content box. This is especially visible in publisher TOCs
            // built from nested <blockquote> levels: a sub-entry must sit
            // deeper than its parent entry, not at the same indent.
            for ancestor in &self.frames[..frame_index] {
                if ancestor.is_block {
                    block_style.margin_left_em += ancestor.style.margin_left_em;
                    block_style.margin_right_em += ancestor.style.margin_right_em;
                }
            }
            let prefix = frame.li_prefix.clone();
            let active = ActiveBlock {
                kind: block_kind_for(&frame.tag),
                style: block_style,
                runs: Vec::new(),
                anchors: std::mem::take(&mut self.pending_anchors),
                prefix_pending: prefix,
            };
            self.active = Some(active);
        }
        self.active.as_mut()
    }

    fn append_text(&mut self, raw: &str) {
        if self.frames.is_empty() {
            return;
        }
        let frame_style = self.frames.last().unwrap().style.clone();
        if !frame_style.visible {
            return;
        }
        let mut normalized = String::with_capacity(raw.len());
        let mut in_ws = false;
        for ch in raw.chars() {
            if ch == '\0' || ch == '\u{fffd}' || (ch.is_control() && !ch.is_whitespace()) {
                continue;
            }
            // Soft hyphens are optional hyphenation hints from KF8/EPUB
            // publishers; keeping them as glyphs would reserve a full CJK
            // advance inside Latin words. Zero-width space is dropped too.
            if ch == '\u{00ad}' || ch == '\u{200b}' {
                continue;
            }
            if ch.is_whitespace() || ch == '\u{00a0}' {
                if !in_ws {
                    normalized.push(' ');
                    in_ws = true;
                }
            } else {
                normalized.push(ch);
                in_ws = false;
            }
        }
        if normalized.is_empty() {
            return;
        }
        let starts_ws = normalized.starts_with(' ');
        let Some(active) = self.ensure_active() else { return };
        if let Some(prefix) = active.prefix_pending.take() {
            let run = frame_style.to_run(prefix);
            active.runs.push(run);
        }
        let prev_ends_ws = active
            .runs
            .last()
            .and_then(|r| r.text.chars().last())
            .map(|c| c.is_whitespace())
            .unwrap_or(true);
        let text = if starts_ws && prev_ends_ws {
            normalized.trim_start().to_string()
        } else {
            normalized
        };
        if text.is_empty() {
            return;
        }
        let new_run = frame_style.to_run(text);
        if let Some(last) = active.runs.last_mut() {
            if last.size_em == new_run.size_em
                && last.bold == new_run.bold
                && last.italic == new_run.italic
                && last.underline == new_run.underline
                && last.gray == new_run.gray
            {
                last.text.push_str(&new_run.text);
                return;
            }
        }
        active.runs.push(new_run);
    }

    fn register_anchor(&mut self, id: &str) {
        let key = anchor_key(self.doc_path, id);
        if let Some(active) = self.active.as_mut() {
            if !active.anchors.contains(&key) {
                active.anchors.push(key);
            }
            return;
        }
        if !self.pending_anchors.contains(&key) {
            self.pending_anchors.push(key);
        }
    }

    fn compute_style(
        &self,
        tag: &str,
        attrs: &[(String, String)],
    ) -> (ElementKey, NodeStyle) {
        let get = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let classes: Vec<String> = get("class")
            .map(|s| s.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default();
        let key = ElementKey {
            tag: tag.to_string(),
            id: get("id").map(str::to_string),
            classes,
        };
        let parent = self.frames.last().map(|f| &f.style);
        let default = NodeStyle::default();
        let parent = parent.unwrap_or(&default);
        let anc: Vec<&ElementKey> = self.frames.iter().map(|f| &f.key).collect();
        let style = self.engine.compute_ref(&anc, &key, get("style"), parent);
        (key, style)
    }

    fn handle_start(&mut self, tag: String, attrs: Vec<(String, String)>, is_void: bool) {
        if !self.skip.is_empty() {
            if !is_void && self.skip.last().map(|s| s == &tag).unwrap_or(false) {
                // Nested same-tag inside a skipped subtree is rare; ignore.
            }
            return;
        }
        if is_skip_tag(&tag) {
            if !is_void {
                self.skip.push(tag);
            }
            return;
        }
        let get = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        if tag == "br" {
            let style = self.frames.last().map(|f| f.style.clone()).unwrap_or_default();
            if let Some(active) = self.ensure_active() {
                active.runs.push(style.to_run("\n".to_string()));
            }
            return;
        }
        if tag == "img" {
            // Images terminate the preceding inline text and then continue the
            // same paragraph style for any trailing text as a new block.
            self.flush();
        }
        if is_block_tag(&tag) {
            self.flush();
        }
        let (key, style) = self.compute_style(&tag, &attrs);
        if let Some(id) = key.id.clone() {
            self.register_anchor(&id);
        } else if tag == "a" {
            if let Some(name) = get("name") {
                self.register_anchor(name);
            }
        }
        if tag == "img" {
            let raw_src = get("src").unwrap_or("");
            let resolved = if let Some(rest) = raw_src.strip_prefix("kindle:embed:") {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u32>().ok().map(|n| format!("kf8-image:{n}"))
            } else if !raw_src.is_empty() {
                Some(resolve_path(self.doc_path, raw_src))
            } else {
                get("recindex").and_then(|v| v.trim().parse::<u32>().ok()).map(|n| format!("mobi-image:{n}"))
            };
            if let Some(resolved) = resolved.filter(|_| style.visible) {
                let mut st = style.clone();
                // Standalone illustrations read best centred on an e-ink page;
                // right/center authored alignment is preserved, while default
                // left/justify flow centres the image block.
                if matches!(st.align, Align::Left | Align::Justify) {
                    st.align = Align::Center;
                }
                if st.width.em.is_none() && st.width.percent.is_none() {
                    if let Some(v) = get("width") {
                        apply_html_dimension(&mut st.width, v, st.size_em);
                    }
                }
                if st.height.em.is_none() && st.height.percent.is_none() {
                    if let Some(v) = get("height") {
                        apply_html_dimension(&mut st.height, v, st.size_em);
                    }
                }
                let block_style = st.to_block();
                let alt = get("alt").unwrap_or("").to_string();
                let anchors = std::mem::take(&mut self.pending_anchors);
                let kind = BlockKind::Image {
                    key: resolved,
                    alt,
                    width_em: st.width.em,
                    width_percent: st.width.percent,
                    height_em: st.height.em,
                    height_percent: st.height.percent,
                    max_width_em: st.max_width.em,
                    max_width_percent: st.max_width.percent,
                    max_height_em: st.max_height.em,
                    max_height_percent: st.max_height.percent,
                };
                self.push_block(Block { kind, runs: Vec::new(), style: block_style, anchors });
            }
            return;
        }
        if tag == "hr" {
            if style.visible {
                let mut block_style = style.to_block();
                if block_style.margin_top_em == 0.0 {
                    block_style.margin_top_em = 0.6;
                }
                if block_style.margin_bottom_em == 0.0 {
                    block_style.margin_bottom_em = 0.6;
                }
                let anchors = std::mem::take(&mut self.pending_anchors);
                self.push_block(Block {
                    kind: BlockKind::Rule,
                    runs: Vec::new(),
                    style: block_style,
                    anchors,
                });
            }
            return;
        }
        if is_void {
            return;
        }
        // List item prefix.
        let mut li_prefix = None;
        if tag == "li" {
            let parent_tag = self.frames.last().map(|f| f.tag.as_str()).unwrap_or("");
            if parent_tag == "ol" {
                if let Some(parent) = self.frames.last_mut() {
                    parent.ol_count += 1;
                    li_prefix = Some(format!("{}. ", parent.ol_count));
                }
            } else {
                li_prefix = Some("• ".to_string());
            }
        }
        self.frames.push(Frame {
            tag: tag.clone(),
            key,
            style,
            is_block: is_block_tag(&tag),
            li_prefix,
            ol_count: 0,
        });
        // Pending anchors are attached lazily when text/img appears.
    }

    fn handle_end(&mut self, tag: &str) {
        if !self.skip.is_empty() {
            if self.skip.last().map(|s| s.as_str()) == Some(tag) {
                self.skip.pop();
            }
            return;
        }
        if is_block_tag(tag) {
            self.flush();
        }
        if let Some(pos) = self.frames.iter().rposition(|f| f.tag == tag) {
            self.frames.truncate(pos);
            // Active text belonging to an inline element that was force-closed
            // can continue in the surrounding block frame.
        }
    }
}

fn apply_html_dimension(dim: &mut crate::style::Dimension, raw: &str, size_em: f32) {
    let v = raw.trim().to_ascii_lowercase();
    if v.is_empty() {
        return;
    }
    if let Some(p) = v.strip_suffix('%') {
        if let Ok(num) = p.trim().parse::<f32>() {
            dim.percent = Some(num);
        }
        return;
    }
    let numeric: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    if let Ok(num) = numeric.parse::<f32>() {
        if v.ends_with("em") {
            dim.em = Some(num * size_em);
        } else {
            // HTML width/height attributes are CSS pixels.
            dim.em = Some(num / 16.0);
        }
    }
}

pub fn parse_html(html: &str, doc_path: &str, engine: &StyleEngine, block_offset: usize) -> HtmlDocument {
    let mut builder = Builder {
        engine,
        doc_path,
        block_offset,
        frames: Vec::new(),
        active: None,
        pending_anchors: Vec::new(),
        blocks: Vec::new(),
        anchors: HashMap::new(),
        skip: Vec::new(),
    };
    for token in tokenize(html) {
        match token {
            Token::Start(tag, attrs, is_void) => builder.handle_start(tag, attrs, is_void),
            Token::End(tag) => builder.handle_end(&tag),
            Token::Text(text) => {
                if builder.skip.is_empty() {
                    builder.append_text(&text);
                }
            }
        }
    }
    builder.flush();
    HtmlDocument { blocks: builder.blocks, anchors: builder.anchors }
}

/// Heuristic TOC recognition, retained as fallback for TXT/MOBI books without
/// an official navigation document.
pub fn looks_like_heading_title(line: &str) -> bool {
    let t = line.trim();
    let count = t.chars().count();
    if t.is_empty() || count > 60 {
        return false;
    }
    if t.starts_with('第')
        && count <= 32
        && t.chars().any(|c| matches!(c, '章' | '节' | '回' | '卷' | '篇'))
    {
        return true;
    }
    if count <= 12
        && ["序", "序言", "前言", "引子", "后记", "尾声", "附录"]
            .iter()
            .any(|p| t.starts_with(p))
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

/// Convert an HTML fragment into plain inline flow runs with basic tags.
pub fn html_to_blocks(html: &str, doc_path: &str, block_offset: usize) -> Vec<Block> {
    let engine = StyleEngine::new();
    parse_html(html, doc_path, &engine, block_offset).blocks
}

pub fn align_name(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "justify",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_inline_styles_and_anchors_in_order() {
        let mut engine = StyleEngine::new();
        engine.add_css("p { margin: 0 0 0.5em 0; } .red { color: #c00; } h1 { font-size: 1.5em; }");
        let html = r#"<html><head><title>ignored</title><style>p{color:red}</style></head><body>
            <h1 id="c1">第一章 <small>开始</small></h1>
            <p id="p1">普通<b>加粗</b><span class="red">红字</span>。</p>
            <p>前文<img src="../Images/a.jpg" width="300" height="200" alt="插图"/>后文<br/>下一行。</p>
            <hr/><p>结尾 &amp; 实体 &#x4e2d;</p></body></html>"#;
        let doc = parse_html(html, "/OEBPS/Text/ch1.xhtml", &engine, 10);
        assert_eq!(doc.blocks.len(), 7, "h1, p, p-before-img, img, p-after-img, hr, p");
        assert!(matches!(doc.blocks[0].kind, BlockKind::Heading(1)));
        assert_eq!(doc.blocks[0].plain_text(), "第一章 开始");
        assert!(doc.blocks[0].runs.iter().any(|r| r.text.contains("开始") && r.size_em < 1.2));
        let p = &doc.blocks[1];
        assert_eq!(p.plain_text(), "普通加粗红字。");
        assert!(p.runs.iter().any(|r| r.text == "加粗" && r.bold));
        assert!(p.runs.iter().any(|r| r.text == "红字" && r.gray == parse_red()));
        assert_eq!(doc.anchors.get("/OEBPS/Text/ch1.xhtml#c1"), Some(&10));
        assert_eq!(doc.anchors.get("/OEBPS/Text/ch1.xhtml#p1"), Some(&11));
        let img = &doc.blocks[3];
        match &img.kind {
            BlockKind::Image { key, alt, width_em, height_em, .. } => {
                assert_eq!(key, "/OEBPS/Images/a.jpg");
                assert_eq!(alt, "插图");
                assert_eq!(*width_em, Some(300.0 / 16.0));
                assert_eq!(*height_em, Some(200.0 / 16.0));
            }
            _ => panic!("expected image block"),
        }
        assert_eq!(doc.blocks[4].plain_text(), "后文\n下一行。");
        assert!(matches!(doc.blocks[5].kind, BlockKind::Rule));
        assert_eq!(doc.blocks[6].plain_text(), "结尾 & 实体 中");
    }

    fn parse_red() -> u8 {
        crate::style::parse_color("#c00").unwrap()
    }

    #[test]
    fn ignores_script_style_and_hidden_subtrees() {
        let mut engine = StyleEngine::new();
        engine.add_css(".hidden { display: none; }");
        let html = "<body><p>visible<script>if (a < b) { x(); }</script><span class='hidden'>secret</span> text</p></body>";
        let doc = parse_html(html, "/x.xhtml", &engine, 0);
        assert_eq!(doc.blocks.len(), 1);
        assert_eq!(doc.blocks[0].plain_text(), "visible text");
    }

    #[test]
    fn forced_nested_end_tags_do_not_panic() {
        let html = "<body><div><p>one<b>two</p>three</div></body>";
        let doc = parse_html(html, "/x.xhtml", &StyleEngine::new(), 0);
        let all: String = doc.blocks.iter().map(|b| b.plain_text()).collect();
        assert!(all.contains("one"));
        assert!(all.contains("three"));
    }

    #[test]
    fn stray_quote_in_corrupt_tag_does_not_swallow_following_text() {
        // Converted MOBI files can contain tags like `<f1em">`: the stray
        // quote is not an attribute delimiter and must not swallow the rest
        // of the document up to some later quote.
        let html = "<body><p>第一卷 旧日之始</p><f1em\"><p>序章正文</p><p title=\"须保留\">后续正文</p></body>";
        let doc = parse_html(html, "/mobi", &StyleEngine::new(), 0);
        let texts: Vec<String> = doc.blocks.iter().map(|b| b.plain_text()).collect();
        assert!(texts.iter().any(|t| t == "第一卷 旧日之始"));
        assert!(texts.iter().any(|t| t == "序章正文"));
        assert!(texts.iter().any(|t| t == "后续正文"));
    }

    #[test]
    fn list_items_get_prefix() {
        let doc = parse_html("<body><ul><li>甲</li><li>乙</li></ul><ol><li>一</li><li>二</li></ol></body>", "/x.xhtml", &StyleEngine::new(), 0);
        let texts: Vec<String> = doc.blocks.iter().map(|b| b.plain_text()).collect();
        assert_eq!(texts, vec!["• 甲", "• 乙", "1. 一", "2. 二"]);
    }

    #[test]
    fn nested_blockquotes_accumulate_indent_for_original_toc_hierarchy() {
        let mut engine = StyleEngine::new();
        engine.add_css(
            ".top { margin: 0 0 0 2em; text-indent: 2em; } \
             .lvl1 { display: block; margin: 0 0 0 2em; } \
             .lvl2 { display: block; margin: 0 0 0 2em; text-indent: 2em; }",
        );
        let html = "<body><p class='top'>之一：余青鸾</p><blockquote class='lvl1'><blockquote class='lvl2'><a href='x.xhtml'>第一章</a></blockquote></blockquote></body>";
        let doc = parse_html(html, "/toc.xhtml", &engine, 0);
        assert_eq!(doc.blocks.len(), 2);
        assert_eq!(doc.blocks[0].plain_text(), "之一：余青鸾");
        assert_eq!(doc.blocks[1].plain_text(), "第一章");
        assert_eq!(doc.blocks[0].style.align, Align::Left);
        assert!((doc.blocks[0].style.margin_left_em - 2.0).abs() < 0.001);
        assert!((doc.blocks[1].style.margin_left_em - 4.0).abs() < 0.001, "nested levels accumulate 2em + 2em");
        assert_eq!(doc.blocks[1].style.indent_first_em, Some(2.0));
    }
}
