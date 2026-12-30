//! Format-independent book model shared by EPUB/MOBI/TXT loaders, layout and UI.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

/// Block-level style. Lengths stored in `em` are relative to the user's base
/// font size (font-size setting); `line_height` is a multiple of the block's
/// own computed font size.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockStyle {
    pub align: Align,
    pub line_height: Option<f32>,
    pub indent_first_em: Option<f32>,
    pub margin_top_em: f32,
    pub margin_bottom_em: f32,
    pub margin_left_em: f32,
    pub margin_right_em: f32,
    pub background_gray: Option<u8>,
    pub page_break_before: bool,
}

impl Default for BlockStyle {
    fn default() -> Self {
        Self {
            align: Align::Left,
            line_height: None,
            indent_first_em: None,
            margin_top_em: 0.0,
            margin_bottom_em: 0.0,
            margin_left_em: 0.0,
            margin_right_em: 0.0,
            background_gray: None,
            page_break_before: false,
        }
    }
}

/// An inline run of text. `size_em` is relative to the user's base font size;
/// `gray` is the CSS text luminance (0 = black, 255 = white).
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub size_em: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub gray: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    Image {
        key: String,
        alt: String,
        width_em: Option<f32>,
        width_percent: Option<f32>,
        height_em: Option<f32>,
        height_percent: Option<f32>,
        max_width_em: Option<f32>,
        max_width_percent: Option<f32>,
        max_height_em: Option<f32>,
        max_height_percent: Option<f32>,
    },
    Rule,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: BlockKind,
    pub runs: Vec<TextRun>,
    pub style: BlockStyle,
    /// Element ids attached to this block, used to resolve TOC destinations.
    pub anchors: Vec<String>,
}

impl Block {
    pub fn plain_text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

#[derive(Clone, Debug)]
pub struct ImageAsset {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct TocItem {
    pub title: String,
    pub depth: usize,
    /// Index into `Book::blocks`; `None` when the destination could not be
    /// resolved to a concrete block in this document.
    pub block: Option<usize>,
    /// True when the entry comes from NCX/EPUB3 nav, false for heuristic TOC.
    pub official: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    pub title: String,
    pub blocks: Vec<Block>,
    pub images: HashMap<String, ImageAsset>,
    pub toc: Vec<TocItem>,
    pub cover: Option<String>,
}

impl Book {
    pub fn text_chars(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| !matches!(b.kind, BlockKind::Image { .. } | BlockKind::Rule))
            .map(|b| b.runs.iter().map(|r| r.text.chars().count()).sum::<usize>())
            .sum()
    }

    pub fn image_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Image { .. }))
            .count()
    }
}

/// A resolved raw TOC destination before pagination.
#[derive(Clone, Debug)]
pub struct RawTocEntry {
    pub title: String,
    pub depth: usize,
    pub href: String,
}

/// Convert a relative resource reference into the same absolute, decoded form
/// used by rbook manifest hrefs (e.g. `/OEBPS/Images/pic.jpg`).
pub fn resolve_path(base_file: &str, reference: &str) -> String {
    let reference = reference.split('#').next().unwrap_or("");
    let reference = reference.split('?').next().unwrap_or("");
    let decoded = percent_decode(reference);
    let combined = if decoded.starts_with('/') {
        decoded
    } else {
        let parent = base_file.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        format!("{parent}/{decoded}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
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

pub fn anchor_key(doc_path: &str, id: &str) -> String {
    format!("{}#{}", doc_path, percent_decode(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_resource_paths() {
        assert_eq!(
            resolve_path("/OEBPS/Text/ch1.xhtml", "../Images/pic%201.jpg"),
            "/OEBPS/Images/pic 1.jpg"
        );
        assert_eq!(
            resolve_path("/OEBPS/Text/ch1.xhtml", "img/a.png#frag"),
            "/OEBPS/Text/img/a.png"
        );
        assert_eq!(resolve_path("/a/b/c.xhtml", "/root/x.css"), "/root/x.css");
    }
}
