//! Syntax highlighting: tree-sitter token mapping, theme color resolution, span generation, bracket matching, cursor line/col. Extracted from main.rs.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rune::{Color, Span};
use rune_highlights::{Highlighter, Lang};

use crate::theme::*;

fn cm_token_for(ts_token: &str) -> &'static str {
    if ts_token.starts_with("punctuation.bracket") || ts_token.starts_with("bracket") {
        "bracket"
    } else if ts_token.starts_with("comment") {
        "comment"
    } else if ts_token.starts_with("string") {
        "string"
    } else if ts_token.starts_with("number") || ts_token.starts_with("float") {
        "number"
    } else if ts_token.starts_with("constant") {
        "atom"
    } else if ts_token.starts_with("keyword")
        || ts_token.starts_with("control")
        || ts_token.starts_with("conditional")
        || ts_token.starts_with("repeat")
        || ts_token.starts_with("include")
        || ts_token.starts_with("storageclass")
    {
        "keyword"
    } else if ts_token.starts_with("function")
        || ts_token.starts_with("method")
        || ts_token.starts_with("constructor")
    {
        "def"
    } else if ts_token.starts_with("property")
        || ts_token.starts_with("field")
        || ts_token.starts_with("member")
    {
        "property"
    } else if ts_token.starts_with("attribute") {
        "attribute"
    } else if ts_token.starts_with("tag") {
        "tag"
    } else if ts_token.starts_with("operator") || ts_token.starts_with("punctuation") {
        "operator"
    } else {
        "variable"
    }
}
fn editor_token_override(token: &str) -> Option<Color> {
    let guard = EDITOR_TOKEN_OVERRIDE.lock().unwrap();
    let map = guard.as_ref()?;
    map.get(cm_token_for(token)).copied()
}
fn syntax_color(token: &str) -> Color {
    if let Some(override_color) = editor_token_override(token) {
        return override_color;
    }
    let dark = mc_is_dark();
    if dark {
        // massCode darkHighlightStyle verbatim (oklch converted to srgb):
        // keywords violet, strings green, numbers orange, types teal
        if token.starts_with("comment") {
            rgb(99, 99, 99) // oklch(50% 0 0)
        } else if token.starts_with("string.escape")
            || token.starts_with("string.regex")
            || token.starts_with("regexp")
            || token.starts_with("escape")
        {
            rgb(255, 111, 105) // oklch(72% 0.18 25)
        } else if token.starts_with("string") || token.starts_with("quote") {
            rgb(83, 190, 112) // oklch(72% 0.15 150)
        } else if token.starts_with("number")
            || token.starts_with("constant")
            || token.starts_with("atom")
            || token.starts_with("bool")
            || token.starts_with("attribute")
        {
            rgb(249, 143, 58) // oklch(75% 0.16 55)
        } else if token.starts_with("keyword")
            || token.starts_with("control")
            || token.starts_with("tag")
        {
            rgb(165, 143, 255) // oklch(72% 0.17 290)
        } else if token.starts_with("type")
            || token.starts_with("entity")
            || token.starts_with("constructor")
            || token.starts_with("namespace")
            || token.starts_with("class")
            || token.starts_with("enum")
            || token.starts_with("variant")
        {
            rgb(0, 191, 184) // oklch(72% 0.14 190)
        } else if token.starts_with("function")
            || token.starts_with("support.function")
            || token.starts_with("def")
            || token.starts_with("label")
        {
            rgb(44, 185, 255) // oklch(75% 0.16 240)
        } else if token.starts_with("property") {
            rgb(230, 134, 119) // oklch(72% 0.12 30)
        } else if token.starts_with("operator") || token.starts_with("meta") {
            rgb(183, 129, 99) // oklch(65% 0.08 50)
        } else if token.starts_with("punctuation") {
            rgb(128, 128, 128) // oklch(60% 0 0)
        } else {
            // plain variableName and everything else: base text tone
            rgb(174, 174, 174) // oklch(75% 0 0)
        }
    } else {
        // light theme: upstream uses codemirror's defaultHighlightStyle verbatim
        if token.starts_with("comment") {
            rgb(153, 68, 0) // #940
        } else if token.starts_with("string") {
            rgb(170, 17, 17) // #a11
        } else if token.starts_with("regexp") || token.starts_with("escape") {
            rgb(238, 68, 0) // #e40
        } else if token.starts_with("constant")
            || token.starts_with("atom")
            || token.starts_with("bool")
        {
            rgb(34, 34, 153) // #219
        } else if token.starts_with("keyword") || token.starts_with("control") {
            rgb(119, 0, 136) // #708
        } else if token.starts_with("type") || token.starts_with("namespace") {
            rgb(0, 136, 85) // #085
        } else if token.starts_with("constructor") || token.starts_with("class") {
            rgb(17, 102, 119) // #167
        } else if token.starts_with("entity") {
            rgb(0, 136, 85)
        } else if token.starts_with("function") || token.starts_with("def") {
            rgb(0, 0, 255) // #00f
        } else if token.starts_with("meta") {
            rgb(64, 71, 64) // #404740
        } else {
            // number, operator, punctuation, property, plain variables: unstyled
            MC.text
        }
    }
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
    static HIGHLIGHT_CACHE: RefCell<Option<(u64, String, Vec<Span>)>> = const { RefCell::new(None) };
}

pub(crate) fn syntax_spans(source: &str, language: &str) -> Vec<Span> {
    let normalized = match language {
        "plain_text" | "plaintext" | "text" => "text",
        "shell" => "bash",
        other => other,
    };
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    HIGHLIGHT_GENERATION
        .load(std::sync::atomic::Ordering::Relaxed)
        .hash(&mut hash);
    let key = hash.finish();
    if let Some(cached) = HIGHLIGHT_CACHE.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .filter(|(cached_key, cached_language, _)| {
                *cached_key == key && cached_language == normalized
            })
            .map(|(_, _, spans)| spans.clone())
    }) {
        return cached;
    }
    let Some(lang) = Lang::from_name(normalized) else {
        return Vec::new();
    };
    let spans = HIGHLIGHTER.with(|highlighter| {
        highlighter
            .borrow_mut()
            .highlight(lang, source)
            .into_iter()
            .map(|(range, token)| {
                Span::new(range.start, range.end).color(syntax_color(token.name()))
            })
            .collect::<Vec<_>>()
    });
    HIGHLIGHT_CACHE.with(|cache| {
        *cache.borrow_mut() = Some((key, normalized.to_owned(), spans.clone()));
    });
    spans
}

pub(crate) fn bracket_pair_at(source: &str, caret: usize) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let pairs = |byte: u8| match byte {
        b'(' => Some((b'(', b')', 1i32)),
        b'[' => Some((b'[', b']', 1i32)),
        b'{' => Some((b'{', b'}', 1i32)),
        b')' => Some((b'(', b')', -1i32)),
        b']' => Some((b'[', b']', -1i32)),
        b'}' => Some((b'{', b'}', -1i32)),
        _ => None,
    };
    let candidates = [
        caret
            .checked_sub(1)
            .filter(|position| *position < bytes.len()),
        (caret < bytes.len()).then_some(caret),
    ];
    for candidate in candidates.into_iter().flatten() {
        let Some((open, close, direction)) = pairs(bytes[candidate]) else {
            continue;
        };
        let mut depth = 0i32;
        if direction > 0 {
            let mut index = candidate;
            while index < bytes.len() {
                if bytes[index] == open {
                    depth += 1;
                } else if bytes[index] == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some((candidate, index));
                    }
                }
                index += 1;
            }
        } else {
            let mut index = candidate as i64;
            while index >= 0 {
                let byte = bytes[index as usize];
                if byte == close {
                    depth += 1;
                } else if byte == open {
                    depth -= 1;
                    if depth == 0 {
                        return Some((index as usize, candidate));
                    }
                }
                index -= 1;
            }
        }
    }
    None
}

pub(crate) fn line_col(source: &str, position: usize) -> (usize, usize) {
    let position = position.min(source.len());
    let before = &source[..position];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(1, |tail| tail.chars().count() + 1);
    (line, column)
}
