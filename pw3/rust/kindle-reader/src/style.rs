//! Small, e-ink oriented HTML/CSS cascade used for EPUB XHTML.
//!
//! Supported author CSS subset: type/class/id/universal selectors with
//! descendant and child combinators; comma selector lists; `@media`/`@supports`
//! blocks; inline `style=""`; `!important`.
//!
//! Supported properties: font-size, font-weight, font-style, color,
//! line-height, text-align, text-indent, margin/padding shorthands and
//! longhands, background/background-color, display/visibility,
//! text-decoration, page-break-before/break-before, and image
//! width/height/max-width/max-height. Unknown properties are ignored.

use crate::model::{Align, BlockStyle, TextRun};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub struct ElementKey {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dimension {
    pub em: Option<f32>,
    pub percent: Option<f32>,
}

impl Dimension {
    fn none() -> Self {
        Self { em: None, percent: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeStyle {
    pub visible: bool,
    pub size_em: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub gray: u8,
    pub align: Align,
    pub line_height: Option<f32>,
    pub text_indent_em: Option<f32>,
    pub margin_top_em: f32,
    pub margin_bottom_em: f32,
    pub margin_left_em: f32,
    pub margin_right_em: f32,
    pub background_gray: Option<u8>,
    pub page_break_before: bool,
    pub width: Dimension,
    pub height: Dimension,
    pub max_width: Dimension,
    pub max_height: Dimension,
}

impl Default for NodeStyle {
    fn default() -> Self {
        Self {
            visible: true,
            size_em: 1.0,
            bold: false,
            italic: false,
            underline: false,
            gray: 0,
            align: Align::Left,
            line_height: None,
            text_indent_em: None,
            margin_top_em: 0.0,
            margin_bottom_em: 0.0,
            margin_left_em: 0.0,
            margin_right_em: 0.0,
            background_gray: None,
            page_break_before: false,
            width: Dimension::none(),
            height: Dimension::none(),
            max_width: Dimension::none(),
            max_height: Dimension::none(),
        }
    }
}

impl NodeStyle {
    pub fn inherit_from(parent: &NodeStyle) -> Self {
        Self {
            visible: parent.visible,
            size_em: parent.size_em,
            bold: parent.bold,
            italic: parent.italic,
            underline: parent.underline,
            gray: parent.gray,
            align: parent.align,
            line_height: parent.line_height,
            text_indent_em: parent.text_indent_em,
            ..Self::default()
        }
    }

    pub fn to_run(&self, text: String) -> TextRun {
        TextRun {
            text,
            size_em: self.size_em,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            gray: self.gray,
        }
    }

    pub fn to_block(&self) -> BlockStyle {
        BlockStyle {
            align: self.align,
            line_height: self.line_height,
            indent_first_em: self.text_indent_em,
            margin_top_em: self.margin_top_em.max(0.0),
            margin_bottom_em: self.margin_bottom_em.max(0.0),
            margin_left_em: self.margin_left_em.max(0.0),
            margin_right_em: self.margin_right_em.max(0.0),
            background_gray: self.background_gray,
            page_break_before: self.page_break_before,
        }
    }
}

#[derive(Clone, Debug)]
struct SelectorPart {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Clone, Debug)]
struct ComplexSelector {
    parts: Vec<SelectorPart>,
    /// `combinators[i]` relates `parts[i]` to `parts[i + 1]`: ' ' or '>'.
    combinators: Vec<char>,
    ids: u32,
    classes: u32,
    tags: u32,
}

type Decl = (String, String, bool);

/// The subset of a parent's computed style that a child can observe.
///
/// Keeping exact bit patterns (rather than a hash) makes cache hits equivalent
/// to recomputing the cascade; `-0.0` and `+0.0` merely get separate entries.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct ParentInherited {
    visible: bool,
    bold: bool,
    italic: bool,
    underline: bool,
    gray: u8,
    align: u8,
    size_bits: u32,
    line_height_bits: Option<u32>,
    text_indent_bits: Option<u32>,
}

impl ParentInherited {
    fn from_style(parent: &NodeStyle) -> Self {
        Self {
            visible: parent.visible,
            bold: parent.bold,
            italic: parent.italic,
            underline: parent.underline,
            gray: parent.gray,
            align: match parent.align {
                Align::Left => 0,
                Align::Center => 1,
                Align::Right => 2,
                Align::Justify => 3,
            },
            size_bits: parent.size_em.to_bits(),
            line_height_bits: parent.line_height.map(f32::to_bits),
            text_indent_bits: parent.text_indent_em.map(f32::to_bits),
        }
    }
}

#[derive(Clone, Debug)]
struct Rule {
    selectors: Vec<ComplexSelector>,
    decls: Vec<Decl>,
    order: u64,
}

#[derive(Clone, Debug)]
pub struct StyleEngine {
    rules: Vec<Rule>,
    next_order: u64,
    by_tag: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_id: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
    /// True while every selector is a single compound selector, so computed
    /// style depends only on the element key and inherited parent style.
    cache_safe: bool,
    /// Borrowed-style-computation memo for simple selector stylesheets:
    /// element key -> (observable inherited parent state, resolved style).
    /// The lookup borrows the keys and never allocates on a hit. Cleared
    /// whenever new CSS is added.
    style_cache: RefCell<HashMap<ElementKey, Vec<(ParentInherited, NodeStyle)>>>,
}

impl Default for StyleEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleEngine {
    pub fn new() -> Self {
        Self {
            rules: Vec::new(),
            next_order: 0,
            by_tag: HashMap::new(),
            by_class: HashMap::new(),
            by_id: HashMap::new(),
            universal: Vec::new(),
            cache_safe: true,
            style_cache: RefCell::new(HashMap::new()),
        }
    }

    fn index_rule(&mut self, rule_index: usize) {
        let selector_count = self.rules[rule_index].selectors.len();
        for selector_index in 0..selector_count {
            let (tag, id, classes, universal) = {
                let right = self.rules[rule_index].selectors[selector_index].parts.last().unwrap();
                (
                    right.tag.clone(),
                    right.id.clone(),
                    right.classes.clone(),
                    right.tag.is_none() && right.id.is_none() && right.classes.is_empty(),
                )
            };
            let mut add = |map: &mut HashMap<String, Vec<usize>>, key: String| {
                let bucket = map.entry(key).or_default();
                if bucket.last().copied() != Some(rule_index) {
                    bucket.push(rule_index);
                }
            };
            if universal {
                if self.universal.last().copied() != Some(rule_index) {
                    self.universal.push(rule_index);
                }
            } else {
                if let Some(tag) = tag {
                    add(&mut self.by_tag, tag);
                }
                if let Some(id) = id {
                    add(&mut self.by_id, id);
                }
                for class in classes {
                    add(&mut self.by_class, class);
                }
            }
        }
    }

    pub fn add_css(&mut self, css: &str) {
        self.style_cache.borrow_mut().clear();
        let cleaned = strip_comments(css);
        self.parse_css_block(&cleaned);
    }

    fn parse_css_block(&mut self, css: &str) {
        let bytes = css.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b';') {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'@' {
                let start = i;
                let (end, open) = scan_until_brace_or_semi(css, start);
                if !open {
                    i = end.saturating_add(1);
                    continue;
                }
                let prelude = css[start + 1..end].trim();
                let name = prelude
                    .split(|c: char| c.is_ascii_whitespace() || c == '(')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let (block, after) = read_braced(css, end);
                if matches!(name.as_str(), "media" | "supports" | "layer" | "container") {
                    let lower = prelude.to_ascii_lowercase();
                    let print_only = lower.contains("print") && !lower.contains("screen") && !lower.contains("all");
                    if !print_only {
                        self.parse_css_block(block);
                    }
                }
                i = after;
                continue;
            }
            let start = i;
            let (end, open) = scan_until_brace_or_semi(css, start);
            if !open {
                break;
            }
            let selector_text = css[start..end].trim();
            let (block, after) = read_braced(css, end);
            i = after;
            let selectors: Vec<ComplexSelector> = selector_text
                .split(',')
                .filter_map(parse_complex_selector)
                .collect();
            if selectors.is_empty() {
                continue;
            }
            let mut decls = Vec::new();
            for raw in split_top_level(block, ';') {
                let raw = raw.trim();
                if raw.is_empty() {
                    continue;
                }
                let Some((prop, val)) = raw.split_once(':') else { continue };
                let prop = prop.trim().to_ascii_lowercase();
                if prop.is_empty() || prop.starts_with('-') {
                    continue;
                }
                let mut val = val.trim().to_string();
                let mut important = false;
                if let Some(stripped) = strip_important(&val) {
                    important = true;
                    val = stripped.to_string();
                }
                if val.is_empty() {
                    continue;
                }
                for (name, value) in expand_shorthand(&prop, &val) {
                    decls.push((name, value, important));
                }
            }
            if !decls.is_empty() {
                if selectors.iter().any(|s| s.parts.len() > 1) {
                    self.cache_safe = false;
                }
                let order = self.next_order;
                self.next_order += 1;
                self.rules.push(Rule { selectors, decls, order });
                let index = self.rules.len() - 1;
                self.index_rule(index);
            }
        }
    }

    /// Compute the style of `me` given ancestor element keys (outermost first).
    pub fn compute(
        &self,
        ancestors: &[ElementKey],
        me: &ElementKey,
        inline_style: Option<&str>,
        parent: &NodeStyle,
    ) -> NodeStyle {
        let refs: Vec<&ElementKey> = ancestors.iter().collect();
        self.compute_ref(&refs, me, inline_style, parent)
    }

    /// Borrowing variant used by the HTML builder: its element stack already
    /// owns keys, so walking a book no longer clones every ancestor String and
    /// class vector for every tag.
    pub fn compute_ref(
        &self,
        ancestors: &[&ElementKey],
        me: &ElementKey,
        inline_style: Option<&str>,
        parent: &NodeStyle,
    ) -> NodeStyle {
        let cache_parent = if self.cache_safe && inline_style.is_none() {
            Some(ParentInherited::from_style(parent))
        } else {
            None
        };
        if let Some(inherited) = cache_parent {
            if let Some(entries) = self.style_cache.borrow().get(me) {
                if let Some((_, cached)) = entries.iter().find(|(state, _)| *state == inherited) {
                    return cached.clone();
                }
            }
        }
        let mut style = NodeStyle::inherit_from(parent);
        apply_ua_default(&mut style, &me.tag, parent);
        let mut stack: Vec<&ElementKey> = ancestors.to_vec();
        stack.push(me);

        // property -> (cascade weight, value)
        type Weight = (u32, u32, u32, u32, u32, u64, u64);
        // Most elements win only a handful of declarations. A tiny linear
        // vector outperforms a newly allocated SipHash map per DOM node and
        // avoids rehashing on every tag of a multi-million-character book.
        let mut winners: Vec<(String, Weight, String)> = Vec::with_capacity(8);
        // Only rules whose right-most compound selector can match this element
        // need a full descendant/child match. Publisher CSS commonly has
        // hundreds of unrelated class rules; the index turns each element's
        // style query from O(all rules) into O(rules touching its tag/classes).
        let mut candidates: Vec<usize> = Vec::new();
        if let Some(id) = &me.id {
            if let Some(bucket) = self.by_id.get(id) {
                candidates.extend_from_slice(bucket);
            }
        }
        for class in &me.classes {
            if let Some(bucket) = self.by_class.get(class) {
                candidates.extend_from_slice(bucket);
            }
        }
        if let Some(bucket) = self.by_tag.get(&me.tag) {
            candidates.extend_from_slice(bucket);
        }
        candidates.extend_from_slice(&self.universal);
        candidates.sort_unstable();
        candidates.dedup();
        for rule_index in candidates {
            let rule = &self.rules[rule_index];
            let mut best_spec: Option<(u32, u32, u32)> = None;
            for selector in &rule.selectors {
                if selector_matches(selector, &stack) {
                    let spec = (selector.ids, selector.classes, selector.tags);
                    if best_spec.map(|b| spec > b).unwrap_or(true) {
                        best_spec = Some(spec);
                    }
                }
            }
            let Some((ids, classes, tags)) = best_spec else { continue };
            for (idx, (prop, value, important)) in rule.decls.iter().enumerate() {
                let weight: Weight = (
                    *important as u32,
                    1,
                    ids,
                    classes,
                    tags,
                    rule.order,
                    idx as u64,
                );
                insert_winner(&mut winners, prop, value, weight);
            }
        }
        if let Some(inline) = inline_style {
            for (idx, raw) in split_top_level(inline, ';').into_iter().enumerate() {
                let raw = raw.trim();
                let Some((prop, val)) = raw.split_once(':') else { continue };
                let prop = prop.trim().to_ascii_lowercase();
                let mut val = val.trim().to_string();
                let mut important = false;
                if let Some(stripped) = strip_important(&val) {
                    important = true;
                    val = stripped.to_string();
                }
                for (name, value) in expand_shorthand(&prop, &val) {
                    let weight: Weight = (important as u32, 2, 0, 0, 0, u64::MAX, idx as u64);
                    insert_winner(&mut winners, &name, &value, weight);
                }
            }
        }

        // Property application is order-sensitive (for example `margin:auto`
        // and a later `padding` add), so keep the same lexical application
        // order as before while retaining the allocation-light winner vector.
        winners.sort_by(|a, b| a.0.cmp(&b.0));
        // font-size first: em-based lengths resolve against the final size.
        if let Some((_, _, v)) = winners.iter().find(|(k, _, _)| k == "font-size") {
            apply_font_size(&mut style, v, parent);
        }
        for (key, _, value) in &winners {
            if key == "font-size" {
                continue;
            }
            apply_property(&mut style, key, value, parent);
            if !style.visible {
                break;
            }
        }
        if let Some(inherited) = cache_parent {
            let mut cache = self.style_cache.borrow_mut();
            let entries = cache.entry(me.clone()).or_default();
            if let Some((_, cached)) = entries.iter_mut().find(|(state, _)| *state == inherited) {
                *cached = style;
            } else {
                entries.push((inherited, style));
            }
            // Re-borrow the final value from the cache so both cold and warm
            // paths return the same owned value without an extra clone.
            return entries
                .iter()
                .find(|(state, _)| *state == inherited)
                .map(|(_, cached)| cached.clone())
                .expect("cache entry inserted above");
        }
        style
    }
}

fn insert_winner(
    winners: &mut Vec<(String, (u32, u32, u32, u32, u32, u64, u64), String)>,
    prop: &str,
    value: &str,
    weight: (u32, u32, u32, u32, u32, u64, u64),
) {
    if let Some(entry) = winners.iter_mut().find(|(name, _, _)| name == prop) {
        if weight > entry.1 {
            entry.1 = weight;
            entry.2.clear();
            entry.2.push_str(value);
        }
    } else {
        winners.push((prop.to_string(), weight, value.to_string()));
    }
}

fn apply_ua_default(style: &mut NodeStyle, tag: &str, parent: &NodeStyle) {
    match tag {
        "b" | "strong" => style.bold = true,
        "i" | "em" | "cite" | "var" | "dfn" => style.italic = true,
        "u" | "ins" => style.underline = true,
        "a" => style.underline = true,
        "small" | "sub" | "sup" => style.size_em = parent.size_em * 0.78,
        "big" => style.size_em = parent.size_em * 1.15,
        "center" => style.align = Align::Center,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let factor = match tag {
                "h1" => 1.7,
                "h2" => 1.45,
                "h3" => 1.28,
                "h4" => 1.15,
                "h5" => 1.08,
                _ => 1.0,
            };
            style.size_em = parent.size_em * factor;
            style.bold = true;
            style.margin_top_em = parent.size_em * 0.65;
            style.margin_bottom_em = parent.size_em * 0.32;
        }
        "p" => {
            // Small separation between paragraphs; author CSS can override.
            style.margin_bottom_em = style.size_em * 0.24;
        }
        "blockquote" => {
            style.margin_left_em = parent.size_em * 1.25;
            style.margin_right_em = parent.size_em * 1.25;
            style.margin_top_em = parent.size_em * 0.3;
            style.margin_bottom_em = parent.size_em * 0.3;
        }
        "ul" | "ol" => {
            style.margin_left_em = parent.size_em * 1.2;
            style.margin_top_em = parent.size_em * 0.25;
            style.margin_bottom_em = parent.size_em * 0.25;
        }
        "li" => {
            style.margin_bottom_em = style.size_em * 0.12;
        }
        _ => {}
    }
}

fn apply_font_size(style: &mut NodeStyle, value: &str, parent: &NodeStyle) {
    let v = value.trim().to_ascii_lowercase();
    if v == "inherit" {
        style.size_em = parent.size_em;
        return;
    }
    let keyword = match v.as_str() {
        "xx-small" => Some(0.58),
        "x-small" => Some(0.68),
        "small" => Some(0.8),
        "medium" => Some(1.0),
        "large" => Some(1.18),
        "x-large" => Some(1.36),
        "xx-large" => Some(1.58),
        "smaller" => Some(0.83),
        "larger" => Some(1.2),
        _ => None,
    };
    if let Some(k) = keyword {
        style.size_em = (parent.size_em * k).clamp(0.55, 3.2);
        return;
    }
    if let Some((num, unit)) = parse_length(&v) {
        let next = match unit {
            Unit::Px => num / 16.0,
            Unit::Pt => num / 12.0,
            Unit::Em => parent.size_em * num,
            Unit::Rem => num,
            Unit::Percent => parent.size_em * num / 100.0,
            Unit::Bare => return,
        };
        if next.is_finite() && next > 0.0 {
            style.size_em = next.clamp(0.45, 3.6);
        }
    }
}

fn apply_property(style: &mut NodeStyle, prop: &str, value: &str, parent: &NodeStyle) {
    let v = value.trim().to_ascii_lowercase();
    match prop {
        "font-weight" => match v.as_str() {
            "bold" | "bolder" => style.bold = true,
            "normal" | "lighter" => style.bold = false,
            "inherit" => style.bold = parent.bold,
            _ => {
                if let Ok(n) = v.parse::<u32>() {
                    style.bold = n >= 600;
                }
            }
        },
        "font-style" => match v.as_str() {
            "italic" | "oblique" => style.italic = true,
            "normal" => style.italic = false,
            "inherit" => style.italic = parent.italic,
            _ => {}
        },
        "color" => {
            if v == "inherit" || v == "currentcolor" {
                style.gray = parent.gray;
            } else if let Some(g) = parse_color(&v) {
                style.gray = g;
            }
        }
        "text-align" => {
            style.align = match v.as_str() {
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                "justify" => Align::Justify,
                "left" | "start" => Align::Left,
                "inherit" => parent.align,
                _ => style.align,
            };
        }
        "line-height" => {
            if v == "inherit" {
                style.line_height = parent.line_height;
            } else if v == "normal" {
                style.line_height = None;
            } else if let Some((num, unit)) = parse_length(&v) {
                let factor = match unit {
                    Unit::Bare => Some(num),
                    Unit::Percent => Some(num / 100.0),
                    Unit::Em => Some(num),
                    Unit::Rem => Some(num / style.size_em),
                    Unit::Px => Some((num / 16.0) / style.size_em),
                    Unit::Pt => Some((num / 12.0) / style.size_em),
                };
                if let Some(f) = factor {
                    if f.is_finite() && f > 0.0 {
                        style.line_height = Some(f.clamp(0.8, 3.0));
                    }
                }
            }
        }
        "text-indent" => {
            if v == "inherit" {
                style.text_indent_em = parent.text_indent_em;
            } else if let Some((num, unit)) = parse_length(&v) {
                let em = match unit {
                    Unit::Em => Some(num * style.size_em),
                    Unit::Rem => Some(num),
                    Unit::Px => Some(num / 16.0),
                    Unit::Pt => Some(num / 12.0),
                    Unit::Bare if num == 0.0 => Some(0.0),
                    _ => None,
                };
                if let Some(e) = em {
                    style.text_indent_em = Some(e);
                }
            }
        }
        "margin-top" | "margin-bottom" | "margin-left" | "margin-right" => {
            if v == "inherit" {
                return;
            }
            let target = match prop {
                "margin-top" => &mut style.margin_top_em,
                "margin-bottom" => &mut style.margin_bottom_em,
                "margin-left" => &mut style.margin_left_em,
                _ => &mut style.margin_right_em,
            };
            if v == "auto" {
                *target = 0.0;
            } else if let Some(em) = length_to_base_em(&v, style.size_em) {
                *target = em;
            }
        }
        "padding-top" | "padding-bottom" | "padding-left" | "padding-right" => {
            if v == "inherit" || v == "auto" {
                return;
            }
            if let Some(em) = length_to_base_em(&v, style.size_em) {
                match prop {
                    "padding-top" => style.margin_top_em += em,
                    "padding-bottom" => style.margin_bottom_em += em,
                    "padding-left" => style.margin_left_em += em,
                    _ => style.margin_right_em += em,
                }
            }
        }
        "background-color" => {
            if v == "transparent" || v == "none" || v == "inherit" {
                style.background_gray = None;
            } else if let Some(g) = parse_color(&v) {
                style.background_gray = Some(g);
            }
        }
        "display" => {
            if v == "none" {
                style.visible = false;
            }
        }
        "visibility" => match v.as_str() {
            "hidden" | "collapse" => style.visible = false,
            "visible" => style.visible = true,
            _ => {}
        },
        "text-decoration" | "text-decoration-line" => {
            if v.contains("underline") {
                style.underline = true;
            } else if v == "none" {
                style.underline = false;
            }
        }
        "page-break-before" | "break-before" => {
            style.page_break_before = matches!(v.as_str(), "always" | "page" | "left" | "right");
        }
        "width" | "height" | "max-width" | "max-height" => {
            let dim = match prop {
                "width" => &mut style.width,
                "height" => &mut style.height,
                "max-width" => &mut style.max_width,
                _ => &mut style.max_height,
            };
            if matches!(v.as_str(), "auto" | "none" | "inherit" | "initial") {
                *dim = Dimension::none();
            } else if let Some((num, unit)) = parse_length(&v) {
                let (mut em, mut percent) = (None, None);
                match unit {
                    Unit::Em => em = Some(num * style.size_em),
                    Unit::Rem => em = Some(num),
                    Unit::Px => em = Some(num / 16.0),
                    Unit::Pt => em = Some(num / 12.0),
                    Unit::Percent => percent = Some(num),
                    Unit::Bare => {}
                }
                if em.is_some() || percent.is_some() {
                    *dim = Dimension { em, percent };
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug)]
enum Unit {
    Px,
    Pt,
    Em,
    Rem,
    Percent,
    Bare,
}

fn parse_length(value: &str) -> Option<(f32, Unit)> {
    let v = value.trim().to_ascii_lowercase();
    if v.is_empty() {
        return None;
    }
    let bytes = v.as_bytes();
    let mut i = 0usize;
    if matches!(bytes.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let start_digits = i;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        i += 1;
    }
    if i == start_digits {
        return None;
    }
    let num: f32 = v[..i].parse().ok()?;
    let unit = match v[i..].trim() {
        "" => Unit::Bare,
        "px" => Unit::Px,
        "pt" => Unit::Pt,
        "em" => Unit::Em,
        "rem" => Unit::Rem,
        "%" => Unit::Percent,
        _ => return None,
    };
    Some((num, unit))
}

fn length_to_base_em(value: &str, element_size_em: f32) -> Option<f32> {
    let (num, unit) = parse_length(value)?;
    match unit {
        Unit::Em => Some(num * element_size_em),
        Unit::Rem => Some(num),
        Unit::Px => Some(num / 16.0),
        Unit::Pt => Some(num / 12.0),
        Unit::Bare if num == 0.0 => Some(0.0),
        _ => None,
    }
}

/// Parse a CSS color into e-ink luminance (0 black .. 255 white).
pub fn parse_color(value: &str) -> Option<u8> {
    let v = value.trim().to_ascii_lowercase();
    if v.is_empty() || matches!(v.as_str(), "transparent" | "none" | "inherit" | "initial" | "unset") {
        return None;
    }
    if let Some(hex) = v.strip_prefix('#') {
        let (r, g, b) = match hex.len() {
            3 | 4 => {
                let d = |idx: usize| u8::from_str_radix(&hex[idx..idx + 1], 16).ok().map(|x| x * 17);
                (d(0)?, d(1)?, d(2)?)
            }
            6 | 8 => {
                let d = |idx: usize| u8::from_str_radix(&hex[idx..idx + 2], 16).ok();
                (d(0)?, d(2)?, d(4)?)
            }
            _ => return None,
        };
        return Some(luma(r, g, b));
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')).or_else(|| {
        v.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')'))
    }) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() >= 3 {
            if parts.len() >= 4 {
                let a: f32 = parts[3].parse().ok()?;
                if a <= 0.0 {
                    return None;
                }
            }
            let c = |s: &str| -> Option<u8> {
                if let Some(p) = s.strip_suffix('%') {
                    Some((p.trim().parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8)
                } else {
                    Some(s.parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8)
                }
            };
            return Some(luma(c(parts[0])?, c(parts[1])?, c(parts[2])?));
        }
    }
    let named: Option<(u8, u8, u8)> = match v.as_str() {
        "black" => Some((0, 0, 0)),
        "white" => Some((255, 255, 255)),
        "gray" | "grey" => Some((128, 128, 128)),
        "darkgray" | "darkgrey" => Some((64, 64, 64)),
        "lightgray" | "lightgrey" => Some((211, 211, 211)),
        "silver" => Some((192, 192, 192)),
        "dimgray" | "dimgrey" => Some((105, 105, 105)),
        "red" => Some((255, 0, 0)),
        "green" => Some((0, 128, 0)),
        "lime" => Some((0, 255, 0)),
        "blue" => Some((0, 0, 255)),
        "navy" => Some((0, 0, 128)),
        "yellow" => Some((255, 255, 0)),
        "orange" => Some((255, 165, 0)),
        "purple" => Some((128, 0, 128)),
        "maroon" => Some((128, 0, 0)),
        "olive" => Some((128, 128, 0)),
        "teal" => Some((0, 128, 128)),
        "aqua" | "cyan" => Some((0, 255, 255)),
        "brown" => Some((165, 42, 42)),
        "pink" => Some((255, 192, 203)),
        _ => None,
    };
    named.map(|(r, g, b)| luma(r, g, b))
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(pos) = rest.find("/*") {
        out.push_str(&rest[..pos]);
        if let Some(end) = rest[pos + 2..].find("*/") {
            rest = &rest[pos + 2 + end + 2..];
            out.push(' ');
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn strip_important(value: &str) -> Option<&str> {
    let trimmed = value.trim_end();
    let idx = trimmed.rfind('!')?;
    if trimmed[idx + 1..].trim().eq_ignore_ascii_case("important") {
        Some(trimmed[..idx].trim_end())
    } else {
        None
    }
}

fn expand_shorthand(prop: &str, value: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match prop {
        "margin" | "padding" => {
            let parts: Vec<&str> = split_ws_tokens(value);
            if parts.is_empty() {
                return out;
            }
            let (top, right, bottom, left) = match parts.len() {
                1 => (parts[0], parts[0], parts[0], parts[0]),
                2 => (parts[0], parts[1], parts[0], parts[1]),
                3 => (parts[0], parts[1], parts[2], parts[1]),
                _ => (parts[0], parts[1], parts[2], parts[3]),
            };
            out.push((format!("{prop}-top"), top.to_string()));
            out.push((format!("{prop}-right"), right.to_string()));
            out.push((format!("{prop}-bottom"), bottom.to_string()));
            out.push((format!("{prop}-left"), left.to_string()));
        }
        "background" => {
            // Last whitespace-separated token that parses as a color wins.
            let mut chosen: Option<String> = None;
            for token in split_ws_tokens(value) {
                let lower = token.to_ascii_lowercase();
                if lower == "none" || lower == "transparent" {
                    chosen = Some(lower);
                } else if parse_color(&lower).is_some() {
                    chosen = Some(token.to_string());
                }
            }
            if let Some(c) = chosen {
                out.push(("background-color".to_string(), c));
            }
        }
        _ => out.push((prop.to_string(), value.to_string())),
    }
    out
}

fn split_ws_tokens(value: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_whitespace() && depth <= 0 => {
                if let Some(s) = start.take() {
                    tokens.push(&value[s..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if let Some(s) = start {
        tokens.push(&value[s..]);
    }
    tokens
}

fn split_top_level(input: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    for (i, ch) in input.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            c if c == sep && depth <= 0 => {
                parts.push(&input[start..i]);
                start = i + ch.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

fn scan_until_brace_or_semi(css: &str, from: usize) -> (usize, bool) {
    let bytes = css.as_bytes();
    let mut i = from;
    let mut quote: Option<u8> = None;
    let mut depth = 0i32;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q && (i == 0 || bytes[i - 1] != b'\\') {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' => quote = Some(b),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'{' if depth <= 0 => return (i, true),
                b';' if depth <= 0 => return (i, false),
                _ => {}
            }
        }
        i += 1;
    }
    (i, false)
}

/// `open` points at '{'; returns (inside, index after matching '}').
fn read_braced(css: &str, open: usize) -> (&str, usize) {
    let bytes = css.as_bytes();
    let mut i = open + 1;
    let mut depth = 1i32;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q && bytes[i - 1] != b'\\' {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' => quote = Some(b),
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return (&css[open + 1..i], i + 1);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    (&css[open + 1..], bytes.len())
}

fn parse_complex_selector(text: &str) -> Option<ComplexSelector> {
    let raw = text.trim();
    if raw.is_empty() || raw.contains('[') || raw.contains(']') {
        return None;
    }
    // Strip pseudo classes/elements; generated content (::before/::after) is
    // not rendered, so reject those selectors instead of over-applying them.
    let lower = raw.to_ascii_lowercase();
    if lower.contains("::before") || lower.contains("::after") || lower.contains(":before") || lower.contains(":after") {
        return None;
    }
    let mut parts: Vec<SelectorPart> = Vec::new();
    let mut combinators: Vec<char> = Vec::new();
    let mut current = String::new();
    let mut pending_comb: Option<char> = None;
    let mut paren_depth = 0i32;
    let flush = |current: &mut String, parts: &mut Vec<SelectorPart>, combinators: &mut Vec<char>, pending: &mut Option<char>| -> Option<()> {
        if current.is_empty() {
            return Some(());
        }
        let part = parse_compound_selector(current)?;
        current.clear();
        if let Some(c) = pending.take() {
            if parts.is_empty() {
                return None;
            }
            combinators.push(c);
        }
        parts.push(part);
        Some(())
    };
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '(' {
            paren_depth += 1;
            current.push(ch);
        } else if ch == ')' {
            paren_depth -= 1;
            current.push(ch);
        } else if paren_depth == 0 && (ch == '+' || ch == '~') {
            return None;
        } else if paren_depth == 0 && ch == '>' {
            flush(&mut current, &mut parts, &mut combinators, &mut pending_comb)?;
            pending_comb = Some('>');
        } else if paren_depth == 0 && ch.is_whitespace() {
            flush(&mut current, &mut parts, &mut combinators, &mut pending_comb)?;
            if pending_comb.is_none() && !parts.is_empty() {
                pending_comb = Some(' ');
            }
        } else {
            current.push(ch);
        }
        i += 1;
    }
    flush(&mut current, &mut parts, &mut combinators, &mut pending_comb)?;
    if parts.is_empty() || combinators.len() + 1 != parts.len() {
        return None;
    }
    let ids = parts.iter().map(|p| p.id.is_some() as u32).sum();
    let classes = parts.iter().map(|p| p.classes.len() as u32).sum();
    let tags = parts.iter().map(|p| p.tag.is_some() as u32).sum();
    Some(ComplexSelector { parts, combinators, ids, classes, tags })
}

fn parse_compound_selector(text: &str) -> Option<SelectorPart> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // Remove pseudo classes such as :hover, :link, :lang(...).
    let mut base = String::new();
    let mut depth = 0i32;
    for ch in text.chars() {
        if ch == '(' {
            depth += 1;
            continue;
        }
        if ch == ')' {
            depth -= 1;
            continue;
        }
        if depth > 0 {
            continue;
        }
        if ch == ':' {
            break;
        }
        base.push(ch);
    }
    if base.is_empty() || base == "*" {
        return Some(SelectorPart { tag: None, id: None, classes: Vec::new() });
    }
    let mut part = SelectorPart { tag: None, id: None, classes: Vec::new() };
    let chars: Vec<char> = base.chars().collect();
    let mut i = 0usize;
    if chars[0] != '.' && chars[0] != '#' {
        let mut tag = String::new();
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_' | '|')) {
            tag.push(chars[i]);
            i += 1;
        }
        if tag.is_empty() {
            return None;
        }
        // Namespace prefixes are not matched against our local names.
        if let Some((_, local)) = tag.rsplit_once('|') {
            if local != "*" {
                part.tag = Some(local.to_ascii_lowercase());
            }
        } else if tag != "*" {
            part.tag = Some(tag.to_ascii_lowercase());
        }
    }
    while i < chars.len() {
        let kind = chars[i];
        if kind != '.' && kind != '#' {
            return None;
        }
        i += 1;
        let mut name = String::new();
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_')) {
            name.push(chars[i]);
            i += 1;
        }
        if name.is_empty() {
            return None;
        }
        if kind == '.' {
            part.classes.push(name);
        } else {
            part.id = Some(name);
        }
    }
    Some(part)
}

fn part_matches(part: &SelectorPart, key: &ElementKey) -> bool {
    if let Some(tag) = &part.tag {
        if !key.tag.eq_ignore_ascii_case(tag) {
            return false;
        }
    }
    if let Some(id) = &part.id {
        if key.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for class in &part.classes {
        if !key.classes.iter().any(|c| c == class) {
            return false;
        }
    }
    true
}

fn selector_matches(selector: &ComplexSelector, stack: &[&ElementKey]) -> bool {
    let last_part = selector.parts.len() - 1;
    if stack.is_empty() || !part_matches(&selector.parts[last_part], stack[stack.len() - 1]) {
        return false;
    }
    match_ancestors(selector, last_part, stack.len() - 1, stack)
}

fn match_ancestors(
    selector: &ComplexSelector,
    part_index: usize,
    key_index: usize,
    stack: &[&ElementKey],
) -> bool {
    if part_index == 0 {
        return true;
    }
    if key_index == 0 {
        return false;
    }
    let rel = selector.combinators[part_index - 1];
    let previous = &selector.parts[part_index - 1];
    if rel == '>' {
        return part_matches(previous, stack[key_index - 1])
            && match_ancestors(selector, part_index - 1, key_index - 1, stack);
    }
    for j in (0..key_index).rev() {
        if part_matches(previous, stack[j])
            && match_ancestors(selector, part_index - 1, j, stack)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(tag: &str, id: Option<&str>, classes: &[&str]) -> ElementKey {
        ElementKey {
            tag: tag.to_string(),
            id: id.map(str::to_string),
            classes: classes.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn parses_colors_to_luminance() {
        assert_eq!(parse_color("#000"), Some(0));
        assert_eq!(parse_color("#fff"), Some(255));
        assert_eq!(parse_color("rgb(255, 0, 0)"), Some(54));
        assert_eq!(parse_color("transparent"), None);
        assert_eq!(parse_color("not-a-color"), None);
    }

    #[test]
    fn cascades_class_inline_and_specificity() {
        let mut engine = StyleEngine::new();
        engine.add_css(
            "p { color: #333; font-size: 1em; margin: 0 0 1em 0; } \
             .lead { font-weight: bold; color: black !important; } \
             #first { font-size: 2em; } \
             div.chapter > p.lead { text-indent: 2em; }",
        );
        let parent = NodeStyle::default();
        let anc = [key("div", None, &["chapter"])];
        let me = key("p", Some("first"), &["lead"]);
        let s = engine.compute(&anc, &me, Some("color: white; line-height: 1.5"), &parent);
        assert!(s.bold);
        assert_eq!(s.gray, 0, "author !important beats inline normal");
        assert_eq!(s.size_em, 2.0);
        assert_eq!(s.line_height, Some(1.5));
        assert_eq!(s.text_indent_em, Some(4.0));
        assert_eq!(s.margin_bottom_em, 2.0, "1em relative to the element's 2em font");
    }

    #[test]
    fn handles_media_blocks_and_ignores_print() {
        let mut engine = StyleEngine::new();
        engine.add_css(
            "@media screen { .a { font-style: italic; } } \
             @media print { .a { display: none; } } \
             @font-face { font-family: x; src: url(x.ttf); }",
        );
        let s = engine.compute(&[], &key("p", None, &["a"]), None, &NodeStyle::default());
        assert!(s.italic);
        assert!(s.visible);
    }

    #[test]
    fn hidden_subtree_stays_hidden() {
        let mut engine = StyleEngine::new();
        engine.add_css(".hide { display: none; }");
        let parent = engine.compute(&[], &key("div", None, &["hide"]), None, &NodeStyle::default());
        let child = engine.compute(
            &[key("div", None, &["hide"])],
            &key("p", None, &[]),
            Some("display: block"),
            &parent,
        );
        assert!(!child.visible);
    }

    #[test]
    fn font_relative_sizes_and_shorthand_padding() {
        let mut engine = StyleEngine::new();
        engine.add_css("div { font-size: 20px; padding: 1em 2em; } span { font-size: 50%; }");
        let parent = NodeStyle::default();
        let d = engine.compute(&[], &key("div", None, &[]), None, &parent);
        assert_eq!(d.size_em, 1.25);
        assert_eq!(d.margin_bottom_em, 1.25);
        assert_eq!(d.margin_left_em, 2.5);
        let s = engine.compute(&[key("div", None, &[])], &key("span", None, &[]), None, &d);
        assert_eq!(s.size_em, 0.625);
    }

    #[test]
    fn simple_selector_cache_is_exact_across_inherited_parent_states() {
        let css = ".lead { font-size: 1.25em; color: #333; } .note { font-weight: bold; text-indent: 2em; }";
        let mut engine = StyleEngine::new();
        engine.add_css(css);
        let mut fresh = StyleEngine::new();
        fresh.add_css(css);

        let me = key("p", None, &["lead", "note"]);
        let normal = NodeStyle::default();
        let cold = engine.compute(&[], &me, None, &normal);
        let warm = engine.compute(&[], &me, None, &normal);
        assert_eq!(cold, warm);
        assert_eq!(warm, fresh.compute(&[], &me, None, &normal));

        // The same element key under a different inherited state must not
        // reuse the first result.
        let mut styled_parent = NodeStyle::default();
        styled_parent.size_em = 1.4;
        styled_parent.bold = true;
        styled_parent.italic = true;
        styled_parent.underline = true;
        styled_parent.gray = 180;
        styled_parent.align = Align::Center;
        styled_parent.line_height = Some(1.7);
        styled_parent.text_indent_em = Some(1.5);
        styled_parent.visible = false;
        let alternate = engine.compute(&[], &me, None, &styled_parent);
        assert_eq!(alternate, fresh.compute(&[], &me, None, &styled_parent));
        assert_ne!(cold, alternate);
        assert_eq!(engine.style_cache.borrow().get(&me).unwrap().len(), 2);
    }

    #[test]
    fn inline_style_bypasses_cache_and_new_css_clears_it() {
        let mut engine = StyleEngine::new();
        engine.add_css("p { color: #333; }");
        let p = key("p", None, &[]);
        let parent = NodeStyle::default();
        let cold = engine.compute(&[], &p, None, &parent);
        let cached = engine.compute(&[], &p, None, &parent);
        assert_eq!(cold, cached);
        assert_eq!(engine.style_cache.borrow().len(), 1);

        let inline = engine.compute(&[], &p, Some("color: #fff"), &parent);
        let mut fresh = StyleEngine::new();
        fresh.add_css("p { color: #333; }");
        assert_eq!(inline, fresh.compute(&[], &p, Some("color: #fff"), &parent));
        assert_ne!(inline, cached);

        engine.add_css("p { color: #555; }");
        assert!(engine.style_cache.borrow().is_empty());
        let updated = engine.compute(&[], &p, None, &parent);
        fresh.add_css("p { color: #555; }");
        assert_eq!(updated, fresh.compute(&[], &p, None, &parent));
        assert_ne!(updated, cached);
    }

    #[test]
    fn complex_descendant_rules_do_not_use_own_key_cache() {
        let mut engine = StyleEngine::new();
        engine.add_css("div p { color: #fff; } p { font-weight: bold; }");
        assert!(!engine.cache_safe);
        let p = key("p", None, &[]);
        let parent = NodeStyle::default();
        let inside = engine.compute(&[key("div", None, &[])], &p, None, &parent);
        let outside = engine.compute(&[], &p, None, &parent);
        assert_ne!(inside.gray, outside.gray);
        assert!(engine.style_cache.borrow().is_empty());
    }
}
