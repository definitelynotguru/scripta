//! Scripta: a native massCode rewrite with Markdown Vault storage in Rust and a Rune desktop UI.
//! Run with `cargo run -p scripta`; headless proof: `cargo run -p scripta -- --scene demo --snap masscode.png`.

#![forbid(unsafe_code)]

mod http_scripts;
mod icons;
mod languages;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Read as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use rune::tok::type_;
use rune::{
    AppSpec, Block, CodeBlockStyle, Color, Cursor, Cx, Drag, DragPayload, El, FileDialogOptions,
    GrowthSpec, Icon, Key, KeyEvent, PayloadHoverPhase, Phase, PillStyle, PopupItem, PopupMenu,
    PopupMenuRequest, RichStyle, ScrollSpec, SecretInput, Shape, Span, TextEdit, TextHighlight, Tx,
    canvas, col, el, icon, row, secret_input, spacer, text, text_input,
};
use rune_highlights::{Highlighter, Lang};
use rune_kit::{InputEdit, InputTransform, Kit, Markdown, MarkdownStyle, Menu};
use scripta_core::{
    ContentSortField, ContentSortOrder, FolderPatch, FragmentPatch, HttpAuth, HttpHistorySnapshot,
    HttpImportFile, HttpImportPreview, HttpKeyValue, HttpRequest, HttpRequestPatch,
    HttpResponseSnapshot, HttpRuntimeEvaluation, HttpVault, Id, NewFragment, Note, NotePatch,
    NoteQuery, NotesVault, Snippet, SnippetImportFile, SnippetImportParseResult,
    SnippetImportPreview, SnippetImportSource, SnippetPatch, SnippetQuery, Vault,
    evaluate_http_runtime, evaluate_math_lines, execute_http_request_with_cookie_control,
    export_notes_folder_site_with_previews,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const APP_ID: &str = "dev.scripta.app";

static IMAGE_PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"!\[([^\]\n]*)\]\(([^)\s]+)(?:\s+[^)]*)?\)").expect("Markdown image regex")
});

fn note_export_diagram_previews<'a>(
    contents: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let mut previews = BTreeMap::new();
    for content in contents {
        for code in scripta_core::note_mermaid_code_blocks(content) {
            if previews.contains_key(&code) {
                continue;
            }
            let mut style = rune_mermaid::DiagramStyle::neutral(false).min_scale(0.0);
            style.max_width = 680.0;
            if let Ok(svg) = rune_mermaid::try_render_svg(&code, &style) {
                previews.insert(code, svg);
            }
        }
    }
    previews
}

fn note_folder_scope_ids(notes: &NotesVault, root: Id) -> Vec<Id> {
    let mut scope = vec![root];
    let mut index = 0;
    while index < scope.len() && scope.len() < 512 {
        let current = scope[index];
        for folder in notes
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == Some(current))
        {
            if !scope.contains(&folder.id) {
                scope.push(folder.id);
            }
        }
        index += 1;
    }
    scope
}

fn cached_font_family(family: &str) -> rune::tok::Family {
    static CACHE: LazyLock<Mutex<BTreeMap<String, &'static str>>> =
        LazyLock::new(|| Mutex::new(BTreeMap::new()));
    let family = family.trim();
    if family.is_empty() {
        return rune::tok::Family::Sans;
    }
    let mut cache = CACHE.lock().expect("font family cache");
    if let Some(cached) = cache.get(family) {
        return rune::tok::Family::Named(cached);
    }
    let leaked: &'static str = Box::leak(family.to_string().into_boxed_str());
    cache.insert(family.to_string(), leaked);
    rune::tok::Family::Named(leaked)
}

fn notes_editor_text_style(preferences: &scripta_core::AppPreferences) -> rune::tok::TextStyle {
    let size = preferences.notes_editor_font_size.max(1.0);
    rune::tok::TextStyle::new(size, 400.0)
        .family(cached_font_family(&preferences.notes_editor_font_family))
        .lh((size * preferences.notes_editor_line_height.max(1.0)).max(size + 1.0))
}

fn markdown_editor_spans(content: &str, font_size: f32) -> Vec<Span> {
    static INLINE_CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"`([^`\n]+)`").expect("inline code regex"));
    static BOLD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\*\*([^*\n]+)\*\*").expect("bold regex"));
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\[[^\]\n]+\]\([^\)\n]+\)").expect("link regex"));

    let mut spans = Vec::new();
    let mut in_fence = false;
    let mut offset = 0;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let start = offset;
        let end = start + line.len();
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            spans.push(
                Span::new(start, end)
                    .mono()
                    .color(MC.faint)
                    .bg(MC.hover.alpha(0.45), 2.0),
            );
        } else if in_fence {
            spans.push(Span::new(start, end).mono().color(MC.text));
        } else {
            let heading_level = trimmed.chars().take_while(|ch| *ch == '#').count();
            if (1..=6).contains(&heading_level)
                && trimmed
                    .chars()
                    .nth(heading_level)
                    .is_some_and(char::is_whitespace)
            {
                spans.push(
                    Span::new(start, end)
                        .bold()
                        .size(font_size * (1.35 - heading_level as f32 * 0.05))
                        .color(MC.text_strong),
                );
            }
            if trimmed.starts_with('>') {
                spans.push(Span::new(start, end).color(MC.muted).italic());
                spans.push(
                    Span::new(start + indent, start + indent + 1)
                        .color(MC.accent)
                        .bold(),
                );
            }
            for marker in ["- [ ]", "- [x]", "- [X]", "- ", "* ", "+ "] {
                if trimmed.starts_with(marker) {
                    spans.push(
                        Span::new(start + indent, start + indent + marker.len())
                            .color(MC.accent)
                            .bold(),
                    );
                    break;
                }
            }
            for found in INLINE_CODE.find_iter(line) {
                spans.push(
                    Span::new(start + found.start(), start + found.end())
                        .mono()
                        .bg(MC.hover.alpha(0.65), 2.0),
                );
            }
            for found in BOLD.find_iter(line) {
                spans.push(
                    Span::new(start + found.start(), start + found.end())
                        .bold()
                        .color(MC.text_strong),
                );
            }
            for found in LINK.find_iter(line) {
                spans.push(
                    Span::new(start + found.start(), start + found.end())
                        .color(MC.accent)
                        .underline(MC.accent),
                );
            }
            for link in find_internal_links(line) {
                spans.push(
                    Span::new(start + link.from, start + link.to)
                        .color(MC.accent)
                        .underline(MC.accent),
                );
            }
        }
        offset += raw_line.len();
    }
    spans
}

fn markdown_editor_span_styles(
    content: &str,
    body_family: &str,
    code_family: &str,
    override_code_block_default: bool,
) -> Vec<rune::SpanStyle> {
    static INLINE_CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"`([^`\n]+)`").expect("inline code regex"));
    let body_family = body_family.trim();
    let code_family = code_family.trim();
    if content.is_empty() || body_family.is_empty() || code_family.is_empty() {
        return Vec::new();
    }

    let mut styles = Vec::new();
    let mut in_fence = false;
    let mut offset = 0;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let start = offset;
        let end = start + line.len();
        if start < end {
            let trimmed = line.trim_start();
            let fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
            if fence || in_fence {
                styles.push(rune::SpanStyle::new(start, end).family(code_family));
            } else {
                if override_code_block_default {
                    styles.push(rune::SpanStyle::new(start, end).family(body_family));
                }
                for found in INLINE_CODE.find_iter(line) {
                    styles.push(
                        rune::SpanStyle::new(start + found.start(), start + found.end())
                            .family(code_family),
                    );
                }
            }
            if fence {
                in_fence = !in_fence;
            }
        }
        offset += raw_line.len();
    }
    styles
}

fn markdown_line_bounds(content: &str, offset: usize) -> (usize, usize) {
    let bytes = content.as_bytes();
    let offset = offset.min(bytes.len());
    let start = (0..offset)
        .rev()
        .find(|index| bytes[*index] == b'\n')
        .map_or(0, |index| index + 1);
    let end = (offset..bytes.len())
        .find(|index| bytes[*index] == b'\n')
        .unwrap_or(bytes.len());
    (start, end)
}

fn markdown_live_line_active(content: &str, caret: usize, offset: usize) -> bool {
    caret != usize::MAX
        && markdown_line_bounds(content, caret) == markdown_line_bounds(content, offset)
}

fn markdown_task_marker_at(content: &str, offset: usize) -> Option<(usize, bool)> {
    let mut line_start = 0;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        for (marker, checked) in [
            ("- [ ] ", false),
            ("- [x] ", true),
            ("- [X] ", true),
            ("- [~] ", false),
            ("- [ ]", false),
            ("- [x]", true),
            ("- [X]", true),
            ("- [~]", false),
        ] {
            if trimmed.starts_with(marker) {
                let from = line_start + indent;
                let to = from + marker.len();
                if (from..=to).contains(&offset) {
                    return Some((from + 3, checked));
                }
            }
        }
        line_start += raw_line.len();
    }
    None
}

fn markdown_external_url_at(content: &str, offset: usize) -> Option<String> {
    static MARKDOWN_URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\[[^\]\n]+\]\((https?://[^\s)]+|mailto:[^\s)]+)\)")
            .expect("markdown url regex")
    });
    static PLAIN_URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?:https?|mailto):[^\s<>\)\]]+").expect("plain url regex")
    });
    for found in MARKDOWN_URL.captures_iter(content) {
        let whole = found.get(0)?;
        if (whole.start()..=whole.end()).contains(&offset) {
            return found.get(1).map(|url| url.as_str().to_string());
        }
    }
    for found in PLAIN_URL.find_iter(content) {
        if (found.start()..=found.end()).contains(&offset) {
            return Some(found.as_str().to_string());
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownLiveBlockKind {
    Table,
    Mermaid,
    Image { target: String, alt: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MarkdownLiveBlock {
    range: std::ops::Range<usize>,
    anchor: usize,
    source: String,
    kind: MarkdownLiveBlockKind,
}

fn markdown_table_cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return None;
    }
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or_else(|| trimmed.strip_prefix('|').unwrap_or(trimmed));
    let cells = inner
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect::<Vec<_>>();
    (cells.len() >= 2).then_some(cells)
}

fn markdown_table_separator(line: &str) -> bool {
    let Some(cells) = markdown_table_cells(line) else {
        return false;
    };
    cells.iter().all(|cell| {
        let hyphens = cell.chars().filter(|ch| *ch == '-').count();
        let without_alignment = cell
            .strip_prefix(':')
            .unwrap_or(cell)
            .strip_suffix(':')
            .unwrap_or_else(|| cell.strip_prefix(':').unwrap_or(cell));
        hyphens >= 3
            && cell.chars().all(|ch| matches!(ch, '-' | ':'))
            && cell.chars().filter(|ch| *ch == ':').count() <= 2
            && without_alignment.chars().all(|ch| ch == '-')
    })
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                output.push(value);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn valid_note_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.contains('\0')
}

fn resolve_note_image_path(
    notes_root: &std::path::Path,
    note_path: &std::path::Path,
    source: &str,
) -> Option<PathBuf> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    if let Some(asset) = source.strip_prefix("masscode://notes-asset/") {
        let name = percent_decode_path(asset);
        if !valid_note_asset_name(&name) {
            return None;
        }
        let primary = notes_root.join(".masscode").join("assets").join(&name);
        if primary.exists() {
            return Some(primary);
        }
        let legacy = notes_root.join("assets").join(&name);
        return Some(if legacy.exists() { legacy } else { primary });
    }
    if source.starts_with("masscode://")
        || source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("data:")
    {
        return None;
    }
    let decoded = percent_decode_path(source.strip_prefix("file://").unwrap_or(source));
    let path = PathBuf::from(decoded);
    if path.is_absolute() {
        Some(path)
    } else {
        note_path.parent().map(|parent| parent.join(path))
    }
}

fn note_image_for_source(
    cache: &rune::ImageCache,
    notes_root: &std::path::Path,
    note_path: &std::path::Path,
    source: &str,
    width: f32,
) -> Option<rune::Image> {
    let path = resolve_note_image_path(notes_root, note_path, source)?;
    Some(cache.file_scaled(path, width.max(24.0), 1.0))
}

fn drawing_embed_image(
    cache: &rune::ImageCache,
    drawings: &scripta_core::DrawingsVault,
    id: &str,
    width: f32,
) -> Option<rune::Image> {
    thread_local! {
        static CACHE: RefCell<BTreeMap<String, (u64, rune::Image)>> = RefCell::new(BTreeMap::new());
    }
    let path = drawings.drawing_path(id).ok()?;
    let modified = std::fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_millis() as u64);
    let key = format!("{id}\n{width:.1}");
    CACHE.with(|entries| {
        let mut entries = entries.borrow_mut();
        if let Some((cached_modified, image)) = entries.get(&key)
            && *cached_modified == modified
        {
            return Some(image.clone());
        }
        let content = std::fs::read_to_string(&path).ok()?;
        let strokes = scripta_core::parse_drawing_strokes(&content);
        let svg = scripta_core::drawing_strokes_svg(&strokes).replace(
            "<rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n",
            "",
        );
        let image = cache.svg(svg.into_bytes(), width, 1.0);
        if entries.len() >= 64 {
            entries.clear();
        }
        entries.insert(key, (modified, image.clone()));
        Some(image)
    })
}

fn write_notes_asset_png(notes_root: &std::path::Path, png: &[u8]) -> Result<String, String> {
    use base64::Engine as _;

    if png.len() < 8 || png[..8] != *b"\x89PNG\r\n\x1a\n" {
        return Err("clipboard image is not a valid PNG".into());
    }
    let assets = notes_root.join(".masscode").join("assets");
    std::fs::create_dir_all(&assets)
        .map_err(|error| format!("could not create notes assets directory: {error}"))?;
    for _ in 0..32 {
        let random = uuid::Uuid::new_v4();
        let file_name = format!(
            "{}.png",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&random.as_bytes()[..12])
        );
        let destination = assets.join(&file_name);
        if destination.exists() {
            continue;
        }
        let temporary = assets.join(format!(
            ".{file_name}.{}.tmp",
            uuid::Uuid::new_v4().simple()
        ));
        let write_result = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .and_then(|mut file| std::io::Write::write_all(&mut file, png));
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&temporary);
            return Err(format!("could not write notes asset: {error}"));
        }
        if destination.exists() {
            let _ = std::fs::remove_file(&temporary);
            continue;
        }
        return match std::fs::rename(&temporary, &destination) {
            Ok(()) => Ok(format!("masscode://notes-asset/{file_name}")),
            Err(error) => {
                let _ = std::fs::remove_file(&temporary);
                Err(format!("could not commit notes asset: {error}"))
            }
        };
    }
    Err("could not allocate a unique notes asset name".into())
}

struct RemoteImageEntry {
    in_flight: bool,
    result: Option<Result<(Arc<[u8]>, String), String>>,
    images: BTreeMap<u32, rune::Image>,
}

static REMOTE_IMAGES: LazyLock<Mutex<BTreeMap<String, RemoteImageEntry>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static REMOTE_IMAGE_WAKER: LazyLock<Mutex<Option<rune::Waker>>> =
    LazyLock::new(|| Mutex::new(None));

fn fetch_remote_image(url: &str) -> Result<(Arc<[u8]>, String), String> {
    const MAX_REMOTE_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_millis(15_000)))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| format!("remote image request failed: {error}"))?;
    let mime = response
        .headers()
        .iter()
        .find(|(name, _)| name.as_str().eq_ignore_ascii_case("content-type"))
        .and_then(|(_, value)| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let mut bytes = Vec::new();
    response
        .body_mut()
        .with_config()
        .reader()
        .take(MAX_REMOTE_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("remote image read failed: {error}"))?;
    if bytes.len() as u64 > MAX_REMOTE_IMAGE_BYTES {
        return Err("remote image exceeds 16 MiB".into());
    }
    Ok((bytes.into(), mime))
}

fn data_note_image(cache: &rune::ImageCache, source: &str, width: f32) -> Option<rune::Image> {
    use base64::Engine as _;

    thread_local! {
        static IMAGES: RefCell<BTreeMap<String, rune::Image>> = RefCell::new(BTreeMap::new());
    }
    let rest = source.strip_prefix("data:")?;
    let (metadata, data) = rest.split_once(',')?;
    let mime = metadata
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let base64_encoded = metadata
        .split(';')
        .skip(1)
        .any(|part| part.eq_ignore_ascii_case("base64"));
    let bytes = if base64_encoded {
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .ok()?
    } else {
        percent_decode_path(data).into_bytes()
    };
    if bytes.is_empty() {
        return None;
    }
    let key = format!("{width:.1}\n{source}");
    IMAGES.with(|images| {
        let mut images = images.borrow_mut();
        if let Some(image) = images.get(&key) {
            return Some(image.clone());
        }
        let image = if mime == "image/svg+xml" {
            cache.svg(bytes, width, 1.0)
        } else {
            cache.load_scaled(bytes, width, 1.0)
        };
        if images.len() >= 32 {
            images.clear();
        }
        images.insert(key, image.clone());
        Some(image)
    })
}

fn remote_note_image(cache: &rune::ImageCache, source: &str, width: f32) -> Option<rune::Image> {
    let Ok(remote_url) = url::Url::parse(source) else {
        return None;
    };
    if !matches!(remote_url.scheme(), "http" | "https") {
        return None;
    }
    let key = source.to_string();
    let width_key = width.to_bits();
    let mut should_fetch = false;
    {
        let mut entries = REMOTE_IMAGES.lock().expect("remote image cache");
        if entries.len() >= 128 && !entries.contains_key(&key) {
            entries.retain(|_, entry| entry.in_flight);
        }
        let entry = entries.entry(key.clone()).or_insert(RemoteImageEntry {
            in_flight: false,
            result: None,
            images: BTreeMap::new(),
        });
        if let Some(image) = entry.images.get(&width_key) {
            return Some(image.clone());
        }
        match &entry.result {
            Some(Ok((bytes, mime))) => {
                let image = if mime.eq_ignore_ascii_case("image/svg+xml") {
                    cache.load_mime(bytes.clone(), mime, width, 1.0)
                } else {
                    cache.load_scaled(bytes.clone(), width, 1.0)
                };
                if entry.images.len() >= 8 {
                    entry.images.clear();
                }
                entry.images.insert(width_key, image.clone());
                return Some(image);
            }
            Some(Err(_)) => return None,
            None if !entry.in_flight => {
                entry.in_flight = true;
                should_fetch = true;
            }
            None => {}
        }
    }
    if should_fetch {
        let url = source.to_string();
        std::thread::spawn(move || {
            let result = fetch_remote_image(&url);
            {
                let mut entries = REMOTE_IMAGES.lock().expect("remote image cache");
                if let Some(entry) = entries.get_mut(&key) {
                    entry.in_flight = false;
                    entry.result = Some(result);
                }
            }
            if let Some(waker) = REMOTE_IMAGE_WAKER
                .lock()
                .expect("remote image waker")
                .as_ref()
            {
                waker();
            }
        });
    }
    None
}

fn embedded_note_image_for_source(
    cache: &Option<Arc<rune::ImageCache>>,
    drawings: &scripta_core::DrawingsVault,
    notes_root: &std::path::Path,
    note_path: &std::path::Path,
    source: &str,
    width: f32,
) -> Option<rune::Image> {
    let cache = cache.as_ref()?;
    let width = width.max(24.0);
    if let Some(encoded_id) = source.strip_prefix("masscode://drawing/") {
        let id = percent_decode_path(encoded_id);
        return drawing_embed_image(cache, drawings, &id, width);
    }
    if let Some(image) = data_note_image(cache, source, width) {
        return Some(image);
    }
    if let Some(image) = remote_note_image(cache, source, width) {
        return Some(image);
    }
    note_image_for_source(cache, notes_root, note_path, source, width)
}

fn markdown_live_block_caret_active(caret: usize, range: &std::ops::Range<usize>) -> bool {
    caret != usize::MAX && caret >= range.start && caret <= range.end
}

fn markdown_live_blocks(content: &str, caret: usize) -> Vec<MarkdownLiveBlock> {
    struct Line<'a> {
        start: usize,
        end: usize,
        text: &'a str,
    }

    let mut lines = Vec::new();
    let mut offset = 0;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        lines.push(Line {
            start: offset,
            end: offset + line.len(),
            text: line,
        });
        offset += raw_line.len();
    }
    if content.is_empty() || !content.ends_with('\n') {
        // split_inclusive already represented the final unterminated line.
    }

    let mut blocks = Vec::new();
    let mut index = 0;
    let mut in_fence = false;
    while index < lines.len() {
        let line = lines[index].text;
        let trimmed = line.trim_start();
        let fence = trimmed
            .strip_prefix("```")
            .or_else(|| trimmed.strip_prefix("~~~"));
        if let Some(info) = fence {
            if in_fence {
                in_fence = false;
                index += 1;
                continue;
            }
            let language = info.trim().to_ascii_lowercase();
            in_fence = true;
            if language == "mermaid" {
                let mut close = index + 1;
                while close < lines.len() {
                    let closing = lines[close].text.trim_start();
                    if closing.starts_with("```") || closing.starts_with("~~~") {
                        break;
                    }
                    close += 1;
                }
                if close < lines.len() {
                    let range = lines[index].start..lines[close].end;
                    if !markdown_live_block_caret_active(caret, &range) {
                        let source = lines[index + 1..close]
                            .iter()
                            .map(|line| line.text)
                            .collect::<Vec<_>>()
                            .join("\n");
                        blocks.push(MarkdownLiveBlock {
                            range,
                            anchor: lines[index].start,
                            source,
                            kind: MarkdownLiveBlockKind::Mermaid,
                        });
                    }
                    index = close + 1;
                    in_fence = false;
                    continue;
                }
            }
            index += 1;
            continue;
        }
        if in_fence {
            index += 1;
            continue;
        }
        if let Some(captures) = IMAGE_PATTERN.captures(line) {
            let Some(matched) = captures.get(0) else {
                index += 1;
                continue;
            };
            let range = lines[index].start + matched.start()..lines[index].start + matched.end();
            if !markdown_live_block_caret_active(caret, &range) {
                blocks.push(MarkdownLiveBlock {
                    range,
                    anchor: lines[index].start,
                    source: line[matched.start()..matched.end()].to_string(),
                    kind: MarkdownLiveBlockKind::Image {
                        target: captures
                            .get(2)
                            .map(|target| target.as_str().to_string())
                            .unwrap_or_default(),
                        alt: captures
                            .get(1)
                            .map(|alt| alt.as_str().to_string())
                            .unwrap_or_default(),
                    },
                });
            }
            index += 1;
            continue;
        }

        if index + 1 < lines.len()
            && markdown_table_cells(line).is_some()
            && markdown_table_separator(lines[index + 1].text)
        {
            let mut end = index + 2;
            while end < lines.len() && markdown_table_cells(lines[end].text).is_some() {
                end += 1;
            }
            let range = lines[index].start..lines[end - 1].end;
            if !markdown_live_block_caret_active(caret, &range) {
                blocks.push(MarkdownLiveBlock {
                    range: range.clone(),
                    anchor: lines[index].start,
                    source: content[range].to_string(),
                    kind: MarkdownLiveBlockKind::Table,
                });
            }
            index = end;
            continue;
        }
        index += 1;
    }
    blocks
}

fn markdown_live_table_widget(source: &str, key: usize) -> Option<(f32, El)> {
    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let rows = source.lines().count().saturating_sub(1).max(1) as f32;
    let height = rows * 24.0 + 8.0;
    let source_key = source.to_string();
    let widget = rune::memo(
        format!("notes-live-table-{key}"),
        source_key.clone(),
        move || {
            col()
                .key(format!("notes-live-table-{key}"))
                .w_full()
                .py(4.0)
                .child(Markdown::new(source_key).build(&KIT))
        },
    );
    Some((height, widget))
}

fn markdown_live_image_widget(
    target: &str,
    alt: &str,
    key: usize,
    width: f32,
    cache: &Option<Arc<rune::ImageCache>>,
    drawings: &scripta_core::DrawingsVault,
    notes_root: &std::path::Path,
    note_path: &std::path::Path,
) -> Option<(f32, El)> {
    let width = ((width * 2.0).round() / 2.0).clamp(160.0, 680.0);
    let image =
        embedded_note_image_for_source(cache, drawings, notes_root, note_path, target, width)?;
    if image.error().is_some() || image.is_not_found() {
        return None;
    }
    let intrinsic = image.intrinsic_size();
    let (display_width, display_height) = if let Some([natural_width, natural_height]) = intrinsic
        && natural_width > 0.0
        && natural_height > 0.0
    {
        let display_width = natural_width.min(width).max(1.0);
        (
            display_width,
            (natural_height * display_width / natural_width).max(1.0),
        )
    } else {
        (width.min(320.0), 120.0)
    };
    let height = display_height + 10.0;
    let pixels = image.pixels().clone();
    let target_key = target.to_string();
    let alt = alt.to_string();
    let width_bits = width.to_bits();
    let intrinsic_key = intrinsic.map_or([0, 0], |[width, height]| {
        [width.to_bits(), height.to_bits()]
    });
    let widget = rune::memo(
        format!("notes-live-image-{key}"),
        (target_key, alt.clone(), width_bits, intrinsic_key),
        move || {
            col()
                .key(format!("notes-live-image-{key}"))
                .w_full()
                .py(5.0)
                .child(
                    el().key(format!("notes-live-image-content-{key}"))
                        .role("image")
                        .label(if alt.is_empty() {
                            "Embedded image".to_string()
                        } else {
                            alt.clone()
                        })
                        .size(display_width, display_height)
                        .radius(6.0)
                        .clip_rounded(6.0)
                        .border(1.0, MC.border)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                )
        },
    );
    Some((height, widget))
}

fn markdown_live_mermaid_widget(source: &str, key: usize, width: f32) -> Option<(f32, El)> {
    thread_local! {
        static DRAWINGS: RefCell<BTreeMap<String, (f32, Color, Color, El)>> =
            RefCell::new(BTreeMap::new());
    }
    let width = ((width * 2.0).round() / 2.0).clamp(160.0, 680.0);
    let cache_key = format!("{width:.1}\n{source}");
    let (drawing_height, surface, surface_border, drawing_el) = DRAWINGS.with(|drawings| {
        let mut drawings = drawings.borrow_mut();
        if !drawings.contains_key(&cache_key) {
            let mut style = rune_mermaid::DiagramStyle::neutral(true).min_scale(0.0);
            style.max_width = width;
            let drawing = rune_mermaid::try_render_drawing(
                source,
                &style,
                rune_mermaid::Hover::Off,
                style.text,
            )
            .ok()?;
            if drawings.len() >= 64 {
                drawings.clear();
            }
            drawings.insert(
                cache_key.clone(),
                (
                    drawing.size[1],
                    drawing.surface,
                    drawing.surface_border,
                    drawing.el.clone(),
                ),
            );
        }
        drawings.get(&cache_key).cloned()
    })?;
    let height = drawing_height + 34.0;
    let source_key = source.to_string();
    let width_bits = width.to_bits();
    let widget = rune::memo(
        format!("notes-live-mermaid-{key}"),
        (source_key, width_bits),
        move || {
            col()
                .key(format!("notes-live-mermaid-{key}"))
                .w_full()
                .py(4.0)
                .child(
                    col()
                        .w_full()
                        .fill(surface)
                        .border(1.0, surface_border)
                        .radius(8.0)
                        .px(16.0)
                        .py(16.0)
                        .child(drawing_el),
                )
        },
    );
    Some((height, widget))
}

fn markdown_live_preview_projection(
    content: &str,
    caret: usize,
) -> (
    Vec<std::ops::Range<usize>>,
    Vec<(std::ops::Range<usize>, String)>,
) {
    static INLINE_CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"`([^`\n]+)`").expect("inline code regex"));
    static BOLD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\*\*([^*\n]+)\*\*").expect("bold regex"));
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\[[^\]\n]+\]\([^\)\n]+\)").expect("link regex"));
    static CALLOUT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\s*>\s*(\[!(NOTE|IMPORTANT|WARNING|TODO)\])")
            .expect("callout regex")
    });

    let mut concealed = Vec::new();
    let mut replacements = Vec::new();
    let mut in_fence = false;
    let mut offset = 0;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let start = offset;
        let line_end = start + line.len();
        let raw_end = start + raw_line.len();
        let active = caret != usize::MAX && caret >= start && caret <= line_end;
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            if !active {
                concealed.push(start..raw_end);
            }
        } else if in_fence {
            // Fenced content stays visible; only the fence markers are hidden.
        } else if !active {
            let heading_level = trimmed.chars().take_while(|ch| *ch == '#').count();
            if (1..=6).contains(&heading_level)
                && trimmed
                    .chars()
                    .nth(heading_level)
                    .is_some_and(char::is_whitespace)
            {
                concealed.push(start + indent..start + indent + heading_level + 1);
            }
            if trimmed.starts_with('>') {
                let marker_len = 1 + usize::from(trimmed.chars().nth(1) == Some(' '));
                concealed.push(start + indent..start + indent + marker_len);
                if let Some(captures) = CALLOUT.captures(line)
                    && let Some(marker) = captures.get(1)
                {
                    let title = match captures
                        .get(2)
                        .map(|kind| kind.as_str().to_ascii_uppercase())
                        .as_deref()
                    {
                        Some("TODO") => "Todo",
                        Some("IMPORTANT") => "Important",
                        Some("WARNING") => "Warning",
                        _ => "Note",
                    };
                    replacements.push((
                        start + marker.start()..start + marker.end(),
                        title.to_string(),
                    ));
                }
            }
            for (marker, replacement) in [
                ("- [ ] ", "☐ "),
                ("- [x] ", "☑ "),
                ("- [X] ", "☑ "),
                ("- [~] ", "◐ "),
                ("- [ ]", "☐"),
                ("- [x]", "☑"),
                ("- [X]", "☑"),
                ("- [~]", "◐"),
            ] {
                if trimmed.starts_with(marker) {
                    replacements.push((
                        start + indent..start + indent + marker.len(),
                        replacement.to_string(),
                    ));
                    break;
                }
            }
            for marker in ["- ", "* ", "+ "] {
                if trimmed.starts_with(marker)
                    && !trimmed.starts_with("- [")
                    && !trimmed.starts_with("* [")
                    && !trimmed.starts_with("+ [")
                {
                    replacements.push((start + indent..start + indent + 2, "• ".to_string()));
                    break;
                }
            }
            for found in INLINE_CODE.find_iter(line) {
                if found.len() > 2 {
                    concealed.push(start + found.start()..start + found.start() + 1);
                    concealed.push(start + found.end() - 1..start + found.end());
                }
            }
            for found in BOLD.find_iter(line) {
                if found.len() > 4 {
                    concealed.push(start + found.start()..start + found.start() + 2);
                    concealed.push(start + found.end() - 2..start + found.end());
                }
            }
            for found in LINK.find_iter(line) {
                let text = found.as_str();
                if let Some(label_close) = text.find("](") {
                    concealed.push(start + found.start()..start + found.start() + 1);
                    concealed.push(start + found.start() + label_close..start + found.end());
                }
            }
            for link in find_internal_links(line) {
                let label = link.alias.clone().unwrap_or_else(|| {
                    let (basename, _) = split_internal_link_target(&link.target);
                    if basename.is_empty() {
                        link.target.clone()
                    } else {
                        basename.to_string()
                    }
                });
                replacements.push((start + link.from..start + link.to, label));
            }
        }
        offset += raw_line.len();
    }
    (concealed, replacements)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Space {
    Code,
    Notes,
    Http,
    Math,
    Drawings,
    Tools,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum LibraryMode {
    Inbox,
    Favorites,
    All,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum NoteLibraryMode {
    Inbox,
    Favorites,
    All,
    Trash,
    Tasks,
    Today,
    Upcoming,
    Completed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotesView {
    Workspace,
    Dashboard,
    Graph,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum NotesEditorMode {
    Raw,
    #[default]
    LivePreview,
    Preview,
}

impl NotesEditorMode {
    fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw",
            Self::LivePreview => "Live Preview",
            Self::Preview => "Preview",
        }
    }

    fn editable(self) -> bool {
        !matches!(self, Self::Preview)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpEditorTab {
    Message,
    Params,
    Headers,
    Body,
    Auth,
    Variables,
    Scripts,
    Assertions,
    Description,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpResponseTab {
    Preview,
    Response,
    Cookies,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpResponseSection {
    Tests,
    Body,
    Headers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpTableKind {
    Params,
    Headers,
    FormData,
}

#[derive(Clone, Debug)]
struct SnippetDrag(Vec<Id>);

#[derive(Clone, Debug)]
struct FolderDrag(Vec<Id>);

struct HttpRequestDrag(Id);

#[derive(Clone, Debug)]
struct NoteDrag(Vec<Id>);

#[derive(Clone, Debug)]
struct NoteFolderDrag(Vec<Id>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderDropPosition {
    Before,
    After,
    Center,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LayoutMode {
    #[default]
    AllPanels,
    ListEditor,
    EditorOnly,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedUi {
    active_space: Option<Space>,
    library_mode: Option<LibraryMode>,
    sidebar_hidden: bool,
    code_layout_mode: Option<LayoutMode>,
    notes_layout_mode: Option<LayoutMode>,
    http_layout_mode: Option<LayoutMode>,
    sidebar_width: Option<f32>,
    list_width: Option<f32>,
    selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_note: Option<Id>,
    note_library_mode: Option<NoteLibraryMode>,
    selected_note_folder: Option<Id>,
    selected_note_tag: Option<Id>,
    note_create_task: bool,
    notes_hide_completed_tasks_in_folder: bool,
    note_inspector_open: Option<bool>,
    note_inspector_tab: Option<String>,
    note_editor_mode: Option<NotesEditorMode>,
    note_sort: Option<ContentSortField>,
    note_order: Option<ContentSortOrder>,
    selected_http_request: Option<Id>,
    selected_http_folder: Option<Id>,
    selected_drawing: Option<String>,
    fragment_index: usize,
    sort: Option<ContentSortField>,
    order: Option<ContentSortOrder>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConfirmAction {
    DeleteSnippets(Vec<Id>),
    EmptyTrash,
    DeleteFolder(Id),
    DeleteTag(Id),
    DeleteFragment(Id),
    DeleteNotes(Vec<Id>),
    DeleteNoteFolder(Id),
    CleanupCompletedTasks,
    EmptyNoteTrash,
    DeleteHttpEnvironment(Id),
}

type HttpJobResult = (
    Id,
    HttpRequest,
    (HttpResponseSnapshot, String, u64),
    HttpRuntimeEvaluation,
    Vec<(String, http_scripts::HttpScriptExecution)>,
);

#[derive(Clone, Debug)]
struct HttpRunnerResult {
    id: Id,
    request: HttpRequest,
    response: HttpResponseSnapshot,
    final_url: String,
    duration_ms: u64,
    evaluation: HttpRuntimeEvaluation,
    script_runs: Vec<(String, http_scripts::HttpScriptExecution)>,
}

fn http_runner_result_failed(result: &HttpRunnerResult) -> bool {
    result.response.error.is_some()
        || result.response.status.is_none_or(|status| status >= 400)
        || (result.request.body_type == "graphql"
            && scripta_core::graphql_response_state(
                &result.response.body,
                result.response.truncated,
            ) != "success")
        || result.script_runs.iter().any(|(_, execution)| {
            execution.error.is_some() || execution.tests.iter().any(|test| !test.ok)
        })
        || result
            .evaluation
            .assertions
            .iter()
            .chain(result.evaluation.extractions.iter())
            .any(|check| !check.ok)
}

fn http_script_runs_succeeded(script_runs: &[(String, http_scripts::HttpScriptExecution)]) -> bool {
    script_runs.iter().all(|(_, execution)| {
        execution.error.is_none() && execution.tests.iter().all(|test| test.ok)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HttpConsoleEntry {
    id: u64,
    level: String,
    kind: String,
    message: String,
    details: String,
    status: Option<u16>,
    duration_ms: Option<u64>,
}

struct HttpExecutionInput {
    request: HttpRequest,
    cookie_scope: String,
    cookies_enabled: bool,
    variables: BTreeMap<String, String>,
    environment: BTreeMap<String, String>,
    collection_variables: BTreeMap<String, String>,
    subjects: Vec<(String, (String, String))>,
    trusted: bool,
    post_response_order: String,
}

fn execute_http_job(
    input: HttpExecutionInput,
) -> (
    (HttpResponseSnapshot, String, u64),
    HttpRuntimeEvaluation,
    Vec<(String, http_scripts::HttpScriptExecution)>,
    BTreeMap<String, String>,
) {
    let request = input.request;
    let mut script_runs = Vec::new();
    let mut variables = input.variables;
    let script_input = |response: serde_json::Value, variables: &BTreeMap<String, String>| {
        serde_json::json!({
            "request": {
                "method": request.method,
                "url": request.url,
                "body": request.body,
                "headers": request.headers.iter().map(|entry| serde_json::json!({"key": entry.key, "value": entry.value})).collect::<Vec<_>>(),
            },
            "response": response,
            "environment": input.environment,
            "collectionVariables": input.collection_variables,
            "variables": variables,
        })
    };
    let apply_variables =
        |variables: &mut BTreeMap<String, String>,
         execution: &http_scripts::HttpScriptExecution| {
            for (name, value) in &execution.variables {
                if let Some(value) = value {
                    variables.insert(name.clone(), value.clone());
                } else {
                    variables.remove(name);
                }
            }
        };
    let origin_of = |variables: &BTreeMap<String, String>| {
        url::Url::parse(&scripta_core::interpolate_http_variables(
            &request.url,
            variables,
        ))
        .ok()
        .map(|url| url.origin().ascii_serialization())
    };
    let original_origin = origin_of(&variables);
    let mut script_failed = false;
    for (source, (pre_script, _)) in &input.subjects {
        if pre_script.trim().is_empty() {
            continue;
        }
        let label = format!("{source} preRequest");
        if !input.trusted {
            script_runs.push((
                label,
                http_scripts::HttpScriptExecution {
                    error: Some("untrusted".into()),
                    ..http_scripts::HttpScriptExecution::default()
                },
            ));
            script_failed = true;
            break;
        }
        let execution = http_scripts::execute_http_script(
            pre_script,
            &script_input(serde_json::Value::Null, &variables),
        );
        let succeeded = execution.error.is_none() && execution.tests.iter().all(|test| test.ok);
        if execution.error.is_none() {
            apply_variables(&mut variables, &execution);
        }
        if !succeeded {
            script_failed = true;
        }
        script_runs.push((label, execution));
        if script_failed {
            break;
        }
    }
    if !script_failed && original_origin.is_some() && origin_of(&variables) != original_origin {
        script_runs.push((
            "preRequest destination protection".to_string(),
            http_scripts::HttpScriptExecution {
                error: Some("destination".into()),
                ..http_scripts::HttpScriptExecution::default()
            },
        ));
        script_failed = true;
    }
    let result = if script_failed {
        (
            HttpResponseSnapshot {
                status: None,
                headers: Vec::new(),
                body: "HTTP script failed".into(),
                body_kind: "text".into(),
                truncated: false,
                error: Some("HTTP_SCRIPT_FAILED".into()),
            },
            String::new(),
            0,
        )
    } else {
        execute_http_request_with_cookie_control(
            &request,
            &variables,
            &input.cookie_scope,
            input.cookies_enabled,
        )
    };
    let evaluation = evaluate_http_runtime(request.runtime.as_ref(), &result.0, result.2);
    if !script_failed {
        for (name, value) in &evaluation.values {
            variables.insert(name.clone(), value.clone());
        }
        let mut post_subjects = input.subjects.iter().collect::<Vec<_>>();
        if input.post_response_order != "parent-first" {
            post_subjects.reverse();
        }
        for (source, (_, post_script)) in post_subjects {
            if post_script.trim().is_empty() {
                continue;
            }
            let label = format!("{source} postResponse");
            if !input.trusted {
                script_runs.push((
                    label,
                    http_scripts::HttpScriptExecution {
                        error: Some("untrusted".into()),
                        ..http_scripts::HttpScriptExecution::default()
                    },
                ));
                continue;
            }
            let response_json = serde_json::json!({
                "status": result.0.status,
                "headers": result.0.headers.iter().map(|entry| serde_json::json!({"key": entry.key, "value": entry.value})).collect::<Vec<_>>(),
                "body": result.0.body,
                "bodyKind": result.0.body_kind,
                "truncated": result.0.truncated,
                "durationMs": result.2,
            });
            let execution = http_scripts::execute_http_script(
                post_script,
                &script_input(response_json, &variables),
            );
            if execution.error.is_none() {
                apply_variables(&mut variables, &execution);
            }
            script_runs.push((label, execution));
        }
    }
    (result, evaluation, script_runs, variables)
}

#[derive(Clone, Debug)]
struct HttpWsMessageView {
    outgoing: bool,
    body: String,
    binary: bool,
    bytes: usize,
    truncated: bool,
    time_ms: u64,
}

struct HttpTerminalSession {
    _master: Box<dyn portable_pty::MasterPty>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn std::io::Write + Send>,
    receiver: std::sync::mpsc::Receiver<Vec<u8>>,
    parser: vt100::Parser,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum CommandPaletteTarget {
    Space(Space),
    Snippet(Id),
    Note(Id),
    HttpRequest(Id),
    Drawing(String),
    Tool(usize),
    NewSnippet,
    NewNote,
    NewHttpRequest,
    NewSnippetWithTitle(String),
    NewNoteWithTitle(String),
    NewHttpRequestWithTitle(String),
    NewHttpRequestWithUrl(String),
    NewHttpCollection,
    NewHttpWebSocket,
    OpenHttpSettings,
    OpenHttpEnvironments,
    OpenHttpConsole,
    OpenHttpTerminal,
    OpenHttpCookies,
    ImportPostman,
    ImportOpenApi,
    ImportBruno,
    ImportVSCodeSnippets,
    ImportRaycastSnippets,
    ImportSnippetsLab,
    ImportGitHubGist,
    NewMathSheet,
    NewDrawing,
    Preferences,
    LayoutAllPanels,
    LayoutListEditor,
    LayoutEditorOnly,
    ToggleCompactList,
}

#[derive(Clone, Debug, Default)]
struct HttpImportDialogState {
    files: Vec<HttpImportFile>,
    preview: HttpImportPreview,
}

#[derive(Clone, Debug)]
struct SnippetImportDialogState {
    source: SnippetImportSource,
    files: Vec<SnippetImportFile>,
    parsed: Option<SnippetImportParseResult>,
    source_selected: bool,
    preview: SnippetImportPreview,
}

impl Default for SnippetImportDialogState {
    fn default() -> Self {
        Self {
            source: SnippetImportSource::VSCode,
            files: Vec::new(),
            parsed: None,
            source_selected: false,
            preview: SnippetImportPreview::default(),
        }
    }
}

#[derive(Clone, Debug)]
struct CommandPaletteResult {
    title: String,
    subtitle: String,
    target: CommandPaletteTarget,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CommandPaletteHistory {
    recent: Vec<CommandPaletteTarget>,
    usage: BTreeMap<String, u32>,
}

#[derive(Clone, Debug)]
struct TaskCleanupReceiptEntry {
    id: Id,
    folder_id: Option<Id>,
    undone: bool,
}

fn app_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn tasks_auto_cleanup_interval_ms(value: &str) -> Option<u64> {
    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    match value {
        "1d" => Some(DAY_MS),
        "7d" => Some(7 * DAY_MS),
        "30d" => Some(30 * DAY_MS),
        _ => None,
    }
}

struct State {
    root: PathBuf,
    vault: Vault,
    notes: NotesVault,
    http: HttpVault,
    image_cache: Option<Arc<rune::ImageCache>>,
    visible: Vec<Snippet>,
    http_selected: Option<Id>,
    http_selected_folder: Option<Id>,
    http_folder_panel_open: bool,
    http_collection_config_edit: TextEdit,
    http_collection_dirty: bool,
    http_collection_dirty_deadline: Option<f64>,
    http_library_mode: LibraryMode,
    http_query: TextEdit,
    http_name_edit: TextEdit,
    http_url_edit: TextEdit,
    http_body_edit: TextEdit,
    http_graphql_query_edit: TextEdit,
    http_graphql_variables_edit: TextEdit,
    http_graphql_operation_edit: TextEdit,
    http_graphql_raw_invalid: bool,
    http_description_edit: TextEdit,
    http_body_type: String,
    http_auth_kind: String,
    http_auth_token_edit: TextEdit,
    http_auth_username_edit: TextEdit,
    http_auth_password_edit: TextEdit,
    http_auth_key_edit: TextEdit,
    http_auth_value_edit: TextEdit,
    http_auth_location_query: bool,
    http_pre_script_edit: TextEdit,
    http_post_script_edit: TextEdit,
    http_script_post_phase: bool,
    http_script_trusted: bool,
    http_script_results: Vec<(String, http_scripts::HttpScriptExecution)>,
    http_transport_timeout_edit: TextEdit,
    http_transport_max_response_edit: TextEdit,
    http_transport_max_redirects_edit: TextEdit,
    http_transport_follow_redirects: u8,
    http_transport_skip_certificate_verification: u8,
    http_transport_encode_url: u8,
    http_transport_follow_original_method: u8,
    http_transport_follow_authorization_header: u8,
    http_transport_remove_referer_header: u8,
    http_env_name_edit: TextEdit,
    http_env_key_edits: Vec<TextEdit>,
    http_env_value_edits: Vec<TextEdit>,
    http_env_secret: Vec<bool>,
    http_env_secret_edits: Vec<SecretInput>,
    http_form_key_edits: Vec<TextEdit>,
    http_form_value_edits: Vec<TextEdit>,
    http_form_enabled: Vec<bool>,
    http_form_file: Vec<bool>,
    http_extraction_name_edits: Vec<TextEdit>,
    http_extraction_source: Vec<String>,
    http_extraction_path_edits: Vec<TextEdit>,
    http_assertion_name_edits: Vec<TextEdit>,
    http_assertion_source: Vec<String>,
    http_assertion_path_edits: Vec<TextEdit>,
    http_assertion_operator: Vec<String>,
    http_assertion_expected_edits: Vec<TextEdit>,
    http_param_key_edits: Vec<TextEdit>,
    http_param_value_edits: Vec<TextEdit>,
    http_header_key_edits: Vec<TextEdit>,
    http_header_value_edits: Vec<TextEdit>,
    http_param_enabled: Vec<bool>,
    http_header_enabled: Vec<bool>,
    http_editor_scratch: TextEdit,
    http_editor_tab: HttpEditorTab,
    http_response_tab: HttpResponseTab,
    http_response_section: HttpResponseSection,
    http_preview_interpolate: bool,
    http_response: Option<HttpResponseSnapshot>,
    http_response_body_edit: TextEdit,
    http_history_dialog: Option<(scripta_core::HttpHistoryRecord, HttpHistorySnapshot)>,
    http_history_dialog_request_tab: bool,
    http_history_dialog_edit: TextEdit,
    http_response_duration_ms: Option<u64>,
    http_response_size_bytes: Option<u64>,
    http_runtime_evaluation: Option<HttpRuntimeEvaluation>,
    http_response_receiver: Option<std::sync::mpsc::Receiver<HttpJobResult>>,
    http_runner_receiver: Option<std::sync::mpsc::Receiver<HttpRunnerResult>>,
    http_devtools_open: bool,
    http_devtools_tab: u8,
    http_console_entries: Vec<HttpConsoleEntry>,
    http_console_next_id: u64,
    http_console_selected: Option<u64>,
    http_console_filter: TextEdit,
    http_terminal: Option<HttpTerminalSession>,
    http_terminal_input: TextEdit,
    http_cookie_dialog_open: bool,
    http_cookie_query: TextEdit,
    http_cookie_edit_index: Option<usize>,
    http_cookie_raw_edit: TextEdit,
    http_cookie_raw_mode: bool,
    http_cookie_name_edit: TextEdit,
    http_cookie_value_edit: TextEdit,
    http_cookie_domain_edit: TextEdit,
    http_cookie_path_edit: TextEdit,
    http_cookie_expires_edit: TextEdit,
    http_cookie_max_age: String,
    http_cookie_secure: bool,
    http_cookie_http_only: bool,
    http_cookie_host_only: bool,
    http_cookie_extra: Vec<String>,
    http_cookie_error: Option<String>,
    http_import_dialog: Option<HttpImportDialogState>,
    snippet_import_dialog: Option<SnippetImportDialogState>,
    snippet_import_gist_edit: TextEdit,
    command_palette_open: bool,
    command_palette_query: TextEdit,
    command_palette_index: usize,
    command_palette_recent: Vec<CommandPaletteTarget>,
    command_palette_usage: BTreeMap<String, u32>,
    command_palette_focus_pending: bool,
    http_runner_cancel: Option<Arc<AtomicBool>>,
    http_runner_prepared_folder: Option<Id>,
    http_runner_prepared: Vec<HttpRequest>,
    http_runner_total: usize,
    http_runner_continue_on_failure: bool,
    http_runner_results: Vec<HttpRunnerResult>,
    http_ws_connection: Option<scripta_core::HttpWebSocketConnection>,
    http_ws_request_id: Option<Id>,
    http_ws_state: String,
    http_ws_close_code: Option<u16>,
    http_ws_error: Option<String>,
    http_ws_messages: Vec<HttpWsMessageView>,
    http_ws_dropped: usize,
    http_ws_environment_key: Option<String>,
    http_dirty: bool,
    http_dirty_deadline: Option<f64>,
    http_search_deadline: Option<f64>,
    preferences: scripta_core::PreferencesStore,
    settings_section: usize,
    vault_doctor_report: Option<scripta_core::VaultDoctorReport>,
    settings_http_timeout_edit: TextEdit,
    settings_http_redirects_edit: TextEdit,
    settings_notes_font_size_edit: TextEdit,
    settings_notes_font_family_edit: TextEdit,
    settings_notes_code_font_family_edit: TextEdit,
    settings_notes_indent_size_edit: TextEdit,
    math: scripta_core::MathNotebook,
    math_editor: TextEdit,
    math_name_edit: TextEdit,
    editing_math_sheet: Option<String>,
    math_dirty: bool,
    math_dirty_deadline: Option<f64>,
    drawings: scripta_core::DrawingsVault,
    drawing_items: Vec<scripta_core::DrawingRecord>,
    drawing_selected: Option<String>,
    drawing_name_edit: TextEdit,
    editing_drawing: Option<String>,
    drawing_strokes: Vec<scripta_core::DrawingStroke>,
    drawing_current: Vec<[f32; 2]>,
    drawing_dirty: bool,
    drawing_dirty_deadline: Option<f64>,
    tool_selected: usize,
    tool_input: TextEdit,
    tool_output: TextEdit,
    note_visible: Vec<Note>,
    note_query: TextEdit,
    note_editor: TextEdit,
    note_name_edit: TextEdit,
    selected_note: Option<Id>,
    selected_note_ids: Vec<Id>,
    last_selected_note_id: Option<Id>,
    selected_note_folder: Option<Id>,
    editing_note_folder: Option<Id>,
    selected_note_tag: Option<Id>,
    note_library_mode: NoteLibraryMode,
    note_create_task: bool,
    notes_hide_completed_tasks_in_folder: bool,
    note_sort: ContentSortField,
    note_order: ContentSortOrder,
    task_cleanup_receipt: Vec<TaskCleanupReceiptEntry>,
    next_task_cleanup_check: f64,
    notes_view: NotesView,
    notes_graph_pan: [f32; 2],
    notes_graph_pan_start: [f32; 2],
    notes_graph_zoom: f32,
    notes_graph_hover: Option<Id>,
    notes_dashboard_settings_open: bool,
    note_editor_mode: NotesEditorMode,
    note_live_widget_width: f32,
    note_preview_width: f32,
    note_mindmap_open: bool,
    note_mindmap_zoom: f32,
    note_presentation_open: bool,
    note_presentation_zoom: f32,
    note_presentation_laser: bool,
    note_presentation_pointer: [f32; 2],
    note_link_picker_open: bool,
    note_link_picker_index: usize,
    note_link_hover: Option<(String, [f32; 4])>,
    note_inspector_open: bool,
    note_inspector_tab: String,
    note_annotation_filter: String,
    note_properties_edit: TextEdit,
    note_task_due_edit: TextEdit,
    note_dirty: bool,
    note_dirty_deadline: Option<f64>,
    note_search_deadline: Option<f64>,
    query: TextEdit,
    editor: TextEdit,
    name_edit: TextEdit,
    fragment_label_edit: TextEdit,
    fragment_language_edit: TextEdit,
    tag_edit: TextEdit,
    description_edit: TextEdit,
    folder_name_edit: TextEdit,
    language_query: TextEdit,
    active_space: Space,
    library_mode: LibraryMode,
    sidebar_hidden: bool,
    code_layout_mode: LayoutMode,
    notes_layout_mode: LayoutMode,
    http_layout_mode: LayoutMode,
    sidebar_width: f32,
    list_width: f32,
    selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_snippets: Vec<Id>,
    last_selected_snippet: Option<Id>,
    selected_fragment: Option<Id>,
    fragment_index: usize,
    editing_fragment: Option<Id>,
    popup_menu: Option<PopupMenuRequest>,
    confirm_action: Option<ConfirmAction>,
    tag_input_focused: bool,
    tag_suggestions_open: bool,
    tag_close_deadline: Option<f64>,
    tag_backspace_armed: bool,
    editing_folder: Option<Id>,
    payload_hover_folder: Option<Id>,
    payload_hover_note_folder: Option<Id>,
    folder_expand_deadline: Option<(Id, f64)>,
    show_description: bool,
    language_picker_open: bool,
    language_picker_index: usize,
    content_search_open: bool,
    content_search_query: TextEdit,
    content_search_matches: Vec<(usize, usize)>,
    content_search_index: Option<usize>,
    dirty: bool,
    dirty_deadline: Option<f64>,
    search_deadline: Option<f64>,
    save_retry_attempts: u32,
    sort: ContentSortField,
    order: ContentSortOrder,
    status: String,
}

fn command_palette_history_path(root: &std::path::Path) -> PathBuf {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    let suffix = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/scripta")
        .join(format!("command-palette-{suffix}.json"))
}

fn load_command_palette_history(root: &std::path::Path) -> CommandPaletteHistory {
    std::fs::read(command_palette_history_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn command_palette_target_key(target: &CommandPaletteTarget) -> String {
    serde_json::to_string(target).unwrap_or_else(|_| format!("{target:?}"))
}

fn http_palette_folder_path(
    folders: &[scripta_core::HttpFolder],
    folder: &scripta_core::HttpFolder,
) -> String {
    let mut parts = vec![folder.name.clone()];
    let mut parent_id = folder.parent_id;
    while let Some(id) = parent_id {
        let Some(parent) = folders.iter().find(|candidate| candidate.id == id) else {
            break;
        };
        parts.push(parent.name.clone());
        parent_id = parent.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn load_persisted_ui(root: &std::path::Path) -> PersistedUi {
    std::fs::read(root.join("code").join(".masscode").join("ui-state.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn http_history_headers_text(headers: &[HttpKeyValue]) -> String {
    headers
        .iter()
        .map(|header| format!("{}: {}", header.key, header.value))
        .collect::<Vec<_>>()
        .join("\n")
}

fn http_history_snapshot_content(request_tab: bool, snapshot: &HttpHistorySnapshot) -> String {
    if request_tab {
        format!(
            "{} {}\n{}\n\n{}",
            snapshot.request.method,
            snapshot.request.url,
            http_history_headers_text(&snapshot.request.headers),
            snapshot.request.body
        )
    } else {
        format!(
            "{}\n{}\n\n{}",
            snapshot
                .response
                .status
                .map_or_else(String::new, |status| status.to_string()),
            http_history_headers_text(&snapshot.response.headers),
            snapshot
                .response
                .error
                .as_deref()
                .unwrap_or(&snapshot.response.body)
        )
    }
}

fn http_wrapped_editor(input: El, wrap_lines: bool) -> El {
    if wrap_lines {
        input.wrap()
    } else {
        input.nowrap()
    }
}

fn collect_http_import_dir(
    root: &std::path::Path,
    current: &std::path::Path,
    root_name: &str,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(current)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_http_import_dir(root, &path, root_name, output)?;
        } else if path.is_file() {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            output.push((format!("{root_name}/{relative}"), std::fs::read(&path)?));
        }
    }
    Ok(())
}

fn collect_http_import_path(
    path: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    if path.is_dir() {
        let root_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "folder".into());
        collect_http_import_dir(path, path, &root_name, output)
    } else {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "import".into());
        output.push((name, std::fs::read(path)?));
        Ok(())
    }
}

impl State {
    fn open() -> Self {
        let root = std::env::var_os("MASSCODE_VAULT")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| {
                    PathBuf::from(home)
                        .join(".local")
                        .join("share")
                        .join("scripta")
                        .join("markdown-vault")
                })
            })
            .unwrap_or_else(|| PathBuf::from("masscode-vault"));
        let vault = Vault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Markdown Vault at {}: {error}",
                root.display()
            )
        });
        let notes = NotesVault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Notes Markdown space at {}: {error}",
                root.display()
            )
        });
        let mut http = HttpVault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open HTTP Markdown space at {}: {error}",
                root.display()
            )
        });
        let math = scripta_core::MathNotebook::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Math notebook space at {}: {error}",
                root.display()
            )
        });
        let drawings = scripta_core::DrawingsVault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Drawings space at {}: {error}",
                root.display()
            )
        });
        let drawing_items = drawings.list().unwrap_or_default();
        let preferences = scripta_core::PreferencesStore::open_default()
            .unwrap_or_else(|error| panic!("could not open Scripta preferences: {error}"));
        let preference_snapshot = preferences.preferences().clone();
        http.set_history_limit(preference_snapshot.http_history_limit);
        let persisted = load_persisted_ui(&root);
        let palette_history = load_command_palette_history(&root);
        let mut state = Self {
            root,
            vault,
            notes,
            http,
            image_cache: None,
            visible: Vec::new(),
            http_selected: None,
            http_selected_folder: None,
            http_folder_panel_open: false,
            http_collection_config_edit: TextEdit::new(""),
            http_collection_dirty: false,
            http_collection_dirty_deadline: None,
            http_library_mode: LibraryMode::All,
            http_query: TextEdit::new(""),
            http_name_edit: TextEdit::new(""),
            http_url_edit: TextEdit::new(""),
            http_body_edit: TextEdit::new(""),
            http_graphql_query_edit: TextEdit::new(""),
            http_graphql_variables_edit: TextEdit::new("{}"),
            http_graphql_operation_edit: TextEdit::new(""),
            http_graphql_raw_invalid: false,
            http_description_edit: TextEdit::new(""),
            http_body_type: "none".into(),
            http_auth_kind: "none".into(),
            http_auth_token_edit: TextEdit::new(""),
            http_auth_username_edit: TextEdit::new(""),
            http_auth_password_edit: TextEdit::new(""),
            http_auth_key_edit: TextEdit::new(""),
            http_auth_value_edit: TextEdit::new(""),
            http_auth_location_query: false,
            http_pre_script_edit: TextEdit::new(""),
            http_post_script_edit: TextEdit::new(""),
            http_script_post_phase: false,
            http_script_trusted: false,
            http_script_results: Vec::new(),
            http_transport_timeout_edit: TextEdit::new(""),
            http_transport_max_response_edit: TextEdit::new(""),
            http_transport_max_redirects_edit: TextEdit::new(""),
            http_transport_follow_redirects: 0,
            http_transport_skip_certificate_verification: 0,
            http_transport_encode_url: 0,
            http_transport_follow_original_method: 0,
            http_transport_follow_authorization_header: 0,
            http_transport_remove_referer_header: 0,
            http_env_name_edit: TextEdit::new(""),
            http_env_key_edits: Vec::new(),
            http_env_value_edits: Vec::new(),
            http_env_secret: Vec::new(),
            http_env_secret_edits: Vec::new(),
            http_form_key_edits: Vec::new(),
            http_form_value_edits: Vec::new(),
            http_form_enabled: Vec::new(),
            http_form_file: Vec::new(),
            http_extraction_name_edits: Vec::new(),
            http_extraction_source: Vec::new(),
            http_extraction_path_edits: Vec::new(),
            http_assertion_name_edits: Vec::new(),
            http_assertion_source: Vec::new(),
            http_assertion_path_edits: Vec::new(),
            http_assertion_operator: Vec::new(),
            http_assertion_expected_edits: Vec::new(),
            http_param_key_edits: Vec::new(),
            http_param_value_edits: Vec::new(),
            http_header_key_edits: Vec::new(),
            http_header_value_edits: Vec::new(),
            http_param_enabled: Vec::new(),
            http_header_enabled: Vec::new(),
            http_editor_scratch: TextEdit::new(""),
            http_editor_tab: HttpEditorTab::Params,
            http_response_tab: HttpResponseTab::Preview,
            http_response_section: HttpResponseSection::Body,
            http_preview_interpolate: true,
            http_response: None,
            http_response_body_edit: TextEdit::new(""),
            http_history_dialog: None,
            http_history_dialog_request_tab: false,
            http_history_dialog_edit: TextEdit::new(""),
            http_response_duration_ms: None,
            http_response_size_bytes: None,
            http_runtime_evaluation: None,
            http_response_receiver: None,
            http_runner_receiver: None,
            http_devtools_open: false,
            http_devtools_tab: 0,
            http_console_entries: Vec::new(),
            http_console_next_id: 1,
            http_console_selected: None,
            http_console_filter: TextEdit::new(""),
            http_terminal: None,
            http_terminal_input: TextEdit::new(""),
            http_cookie_dialog_open: false,
            http_cookie_query: TextEdit::new(""),
            http_cookie_edit_index: None,
            http_cookie_raw_edit: TextEdit::new(""),
            http_cookie_raw_mode: false,
            http_cookie_name_edit: TextEdit::new(""),
            http_cookie_value_edit: TextEdit::new(""),
            http_cookie_domain_edit: TextEdit::new(""),
            http_cookie_path_edit: TextEdit::new(""),
            http_cookie_expires_edit: TextEdit::new(""),
            http_cookie_max_age: String::new(),
            http_cookie_secure: false,
            http_cookie_http_only: false,
            http_cookie_host_only: true,
            http_cookie_extra: Vec::new(),
            http_cookie_error: None,
            http_import_dialog: None,
            snippet_import_dialog: None,
            snippet_import_gist_edit: TextEdit::new(""),
            command_palette_open: false,
            command_palette_query: TextEdit::new(""),
            command_palette_index: 0,
            command_palette_recent: palette_history.recent,
            command_palette_usage: palette_history.usage,
            command_palette_focus_pending: false,
            http_runner_cancel: None,
            http_runner_prepared_folder: None,
            http_runner_prepared: Vec::new(),
            http_runner_total: 0,
            http_runner_continue_on_failure: false,
            http_runner_results: Vec::new(),
            http_ws_connection: None,
            http_ws_request_id: None,
            http_ws_state: "closed".into(),
            http_ws_close_code: None,
            http_ws_error: None,
            http_ws_messages: Vec::new(),
            http_ws_dropped: 0,
            http_ws_environment_key: None,
            http_dirty: false,
            http_dirty_deadline: None,
            http_search_deadline: None,
            preferences,
            settings_section: 0,
            vault_doctor_report: None,
            settings_http_timeout_edit: TextEdit::new(
                preference_snapshot.http_timeout_ms.to_string(),
            ),
            settings_http_redirects_edit: TextEdit::new(
                preference_snapshot.http_max_redirects.to_string(),
            ),
            settings_notes_font_size_edit: TextEdit::new(
                preference_snapshot.notes_editor_font_size.to_string(),
            ),
            settings_notes_font_family_edit: TextEdit::new(
                preference_snapshot.notes_editor_font_family.clone(),
            ),
            settings_notes_code_font_family_edit: TextEdit::new(
                preference_snapshot.notes_editor_code_font_family.clone(),
            ),
            settings_notes_indent_size_edit: TextEdit::new(
                preference_snapshot.notes_editor_indent_size.to_string(),
            ),
            math,
            math_editor: TextEdit::new(""),
            math_name_edit: TextEdit::new(""),
            editing_math_sheet: None,
            math_dirty: false,
            math_dirty_deadline: None,
            drawings,
            drawing_items,
            drawing_selected: None,
            drawing_name_edit: TextEdit::new(""),
            editing_drawing: None,
            drawing_strokes: Vec::new(),
            drawing_current: Vec::new(),
            drawing_dirty: false,
            drawing_dirty_deadline: None,
            tool_selected: 0,
            tool_input: TextEdit::new(""),
            tool_output: TextEdit::new(""),
            note_visible: Vec::new(),
            note_query: TextEdit::new(""),
            note_editor: TextEdit::new(""),
            note_name_edit: TextEdit::new(""),
            selected_note: None,
            selected_note_ids: Vec::new(),
            last_selected_note_id: None,
            selected_note_folder: None,
            editing_note_folder: None,
            selected_note_tag: None,
            note_library_mode: NoteLibraryMode::Inbox,
            note_create_task: false,
            notes_hide_completed_tasks_in_folder: false,
            note_sort: ContentSortField::CreatedAt,
            note_order: ContentSortOrder::Desc,
            task_cleanup_receipt: Vec::new(),
            next_task_cleanup_check: 0.0,
            notes_view: NotesView::Workspace,
            notes_graph_pan: [0.0, 0.0],
            notes_graph_pan_start: [0.0, 0.0],
            notes_graph_zoom: 1.0,
            notes_graph_hover: None,
            notes_dashboard_settings_open: false,
            note_editor_mode: persisted.note_editor_mode.unwrap_or_default(),
            note_live_widget_width: 680.0,
            note_preview_width: 680.0,
            note_mindmap_open: false,
            note_mindmap_zoom: 1.0,
            note_presentation_open: false,
            note_presentation_zoom: 1.2,
            note_presentation_laser: false,
            note_presentation_pointer: [0.0, 0.0],
            note_link_picker_open: false,
            note_link_picker_index: 0,
            note_link_hover: None,
            note_inspector_open: true,
            note_inspector_tab: "links".into(),
            note_annotation_filter: "all".into(),
            note_properties_edit: TextEdit::new(""),
            note_task_due_edit: TextEdit::new(""),
            note_dirty: false,
            note_dirty_deadline: None,
            note_search_deadline: None,
            query: TextEdit::new(""),
            editor: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            fragment_label_edit: TextEdit::new(""),
            fragment_language_edit: TextEdit::new(""),
            tag_edit: TextEdit::new(""),
            description_edit: TextEdit::new(""),
            folder_name_edit: TextEdit::new(""),
            language_query: TextEdit::new(""),
            active_space: Space::Code,
            library_mode: LibraryMode::Inbox,
            sidebar_hidden: false,
            code_layout_mode: persisted
                .code_layout_mode
                .unwrap_or(if persisted.sidebar_hidden {
                    LayoutMode::EditorOnly
                } else {
                    LayoutMode::AllPanels
                }),
            notes_layout_mode: persisted.notes_layout_mode.unwrap_or_default(),
            http_layout_mode: persisted.http_layout_mode.unwrap_or_default(),
            sidebar_width: 200.0,
            list_width: 300.0,
            selected_folder: None,
            selected_tag: None,
            selected_snippet: None,
            selected_snippets: Vec::new(),
            last_selected_snippet: None,
            selected_fragment: None,
            fragment_index: persisted.fragment_index,
            editing_fragment: None,
            popup_menu: None,
            confirm_action: None,
            tag_input_focused: false,
            tag_suggestions_open: false,
            tag_close_deadline: None,
            tag_backspace_armed: false,
            editing_folder: None,
            payload_hover_folder: None,
            payload_hover_note_folder: None,
            folder_expand_deadline: None,
            show_description: preference_snapshot.show_snippet_descriptions,
            language_picker_open: false,
            language_picker_index: 0,
            content_search_open: false,
            content_search_query: TextEdit::new(""),
            content_search_matches: Vec::new(),
            content_search_index: None,
            dirty: false,
            dirty_deadline: None,
            search_deadline: None,
            save_retry_attempts: 0,
            sort: persisted.sort.unwrap_or(ContentSortField::CreatedAt),
            order: persisted.order.unwrap_or(ContentSortOrder::Desc),
            status: "Ready".into(),
        };
        if let Some(space) = persisted.active_space {
            state.active_space = space;
        }
        if let Some(mode) = persisted.library_mode {
            state.library_mode = mode;
        }
        state.sidebar_hidden = persisted.sidebar_hidden;
        if let Some(width) = persisted.sidebar_width {
            state.sidebar_width = width.clamp(160.0, 420.0);
        }
        if let Some(width) = persisted.list_width {
            state.list_width = width.clamp(220.0, 520.0);
        }
        state.selected_folder = persisted
            .selected_folder
            .filter(|id| state.vault.folders().iter().any(|folder| folder.id == *id));
        state.selected_tag = persisted
            .selected_tag
            .filter(|id| state.vault.tags().iter().any(|tag| tag.id == *id));
        state.selected_snippet = persisted.selected_snippet.filter(|id| {
            state
                .vault
                .snippets()
                .iter()
                .any(|snippet| snippet.id == *id)
        });
        state.selected_snippets = state.selected_snippet.into_iter().collect();
        state.last_selected_snippet = state.selected_snippet;
        if let Some(mode) = persisted.note_library_mode {
            state.note_library_mode = mode;
        }
        state.note_create_task = persisted.note_create_task;
        state.notes_hide_completed_tasks_in_folder = persisted.notes_hide_completed_tasks_in_folder;
        state.note_inspector_open = persisted.note_inspector_open.unwrap_or(true);
        state.note_inspector_tab = persisted
            .note_inspector_tab
            .filter(|tab| matches!(tab.as_str(), "outline" | "links" | "annotations"))
            .unwrap_or_else(|| "links".into());
        state.note_sort = persisted.note_sort.unwrap_or(ContentSortField::CreatedAt);
        state.note_order = persisted.note_order.unwrap_or(ContentSortOrder::Desc);
        state.selected_note_folder = persisted
            .selected_note_folder
            .filter(|id| state.notes.folders().iter().any(|folder| folder.id == *id));
        state.selected_note_tag = persisted
            .selected_note_tag
            .filter(|id| state.notes.tags().iter().any(|tag| tag.id == *id));
        state.selected_note = persisted
            .selected_note
            .filter(|id| state.notes.notes().iter().any(|note| note.id == *id));
        state.selected_note_ids = state.selected_note.into_iter().collect();
        state.last_selected_note_id = state.selected_note;
        state.http_selected_folder = persisted
            .selected_http_folder
            .filter(|id| state.http.folders().iter().any(|folder| folder.id == *id));
        state.http_selected = persisted.selected_http_request.filter(|id| {
            state
                .http
                .requests()
                .iter()
                .any(|request| request.id == *id)
        });
        state.load_http_editor();
        state.load_http_environment_editor();
        state.load_math_editor();
        state.drawing_selected = persisted
            .selected_drawing
            .filter(|id| state.drawing_items.iter().any(|drawing| drawing.id == *id));
        if state.drawing_selected.is_none() {
            state.drawing_selected = state
                .drawing_items
                .first()
                .map(|drawing| drawing.id.clone());
        }
        state.load_drawing();
        state.refresh_visible();
        state.refresh_note_visible();
        state.load_note_editor();
        state.load_editor_from_selection();
        state
    }

    fn ui_state_path(&self) -> PathBuf {
        self.root
            .join("code")
            .join(".masscode")
            .join("ui-state.json")
    }

    fn persist_ui(&self) {
        let path = self.ui_state_path();
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let persisted = PersistedUi {
            active_space: Some(self.active_space),
            library_mode: Some(self.library_mode),
            sidebar_hidden: self.sidebar_hidden,
            code_layout_mode: Some(self.code_layout_mode),
            notes_layout_mode: Some(self.notes_layout_mode),
            http_layout_mode: Some(self.http_layout_mode),
            sidebar_width: Some(self.sidebar_width),
            list_width: Some(self.list_width),
            selected_folder: self.selected_folder,
            selected_tag: self.selected_tag,
            selected_snippet: self.selected_snippet,
            selected_note: self.selected_note,
            note_library_mode: Some(self.note_library_mode),
            selected_note_folder: self.selected_note_folder,
            selected_note_tag: self.selected_note_tag,
            note_create_task: self.note_create_task,
            notes_hide_completed_tasks_in_folder: self.notes_hide_completed_tasks_in_folder,
            note_inspector_open: Some(self.note_inspector_open),
            note_inspector_tab: Some(self.note_inspector_tab.clone()),
            note_editor_mode: Some(self.note_editor_mode),
            note_sort: Some(self.note_sort),
            note_order: Some(self.note_order),
            selected_http_request: self.http_selected,
            selected_http_folder: self.http_selected_folder,
            selected_drawing: self.drawing_selected.clone(),
            fragment_index: self.fragment_index,
            sort: Some(self.sort),
            order: Some(self.order),
        };
        if let Ok(json) = serde_json::to_vec_pretty(&persisted) {
            let temporary = path.with_extension("json.tmp");
            if std::fs::write(&temporary, json).is_ok() {
                let _ = std::fs::rename(temporary, path);
            }
        }
    }

    fn refresh_visible(&mut self) {
        let search = self.query.text.trim().to_string();
        let mut query = SnippetQuery {
            search: (!search.is_empty()).then_some(search),
            sort: Some(self.sort),
            order: Some(self.order),
            tag_id: self.selected_tag,
            is_deleted: Some(0),
            ..SnippetQuery::default()
        };
        if self.selected_folder.is_some() {
            query.folder_id = self.selected_folder;
        } else {
            match self.library_mode {
                LibraryMode::Inbox => query.is_inbox = Some(true),
                LibraryMode::Favorites => query.is_favorites = Some(1),
                LibraryMode::All => {}
                LibraryMode::Trash => {
                    query.is_deleted = Some(1);
                    query.is_inbox = None;
                }
            }
        }
        if self.library_mode == LibraryMode::Trash && self.selected_folder.is_none() {
            query.folder_id = None;
            query.tag_id = None;
        }
        self.visible = self.vault.search(&query);
        if self
            .selected_snippet
            .is_none_or(|id| !self.visible.iter().any(|snippet| snippet.id == id))
        {
            let first = self.visible.first().map(|snippet| snippet.id);
            self.selected_snippet = first;
            self.load_editor_from_selection();
        }
        self.persist_ui();
    }

    fn cycle_sort_field(&mut self) {
        self.sort = match self.sort {
            ContentSortField::CreatedAt => ContentSortField::UpdatedAt,
            ContentSortField::UpdatedAt => ContentSortField::Name,
            ContentSortField::Name => ContentSortField::CreatedAt,
        };
        self.status = format!(
            "Sorting by {}",
            match self.sort {
                ContentSortField::CreatedAt => "created date",
                ContentSortField::UpdatedAt => "updated date",
                ContentSortField::Name => "name",
            }
        );
        self.refresh_visible();
    }

    fn toggle_sort_order(&mut self) {
        self.order = match self.order {
            ContentSortOrder::Asc => ContentSortOrder::Desc,
            ContentSortOrder::Desc => ContentSortOrder::Asc,
        };
        self.status = match self.order {
            ContentSortOrder::Asc => "Sort ascending".into(),
            ContentSortOrder::Desc => "Sort descending".into(),
        };
        self.refresh_visible();
    }

    fn select_library(&mut self, mode: LibraryMode) {
        self.library_mode = mode;
        self.selected_folder = None;
        self.selected_tag = None;
        self.refresh_visible();
    }

    fn select_folder(&mut self, id: Id) {
        self.selected_folder = Some(id);
        self.selected_tag = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    fn select_tag(&mut self, id: Id) {
        self.selected_tag = Some(id);
        self.selected_folder = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    fn select_space(&mut self, space: Space) {
        if self.dirty {
            self.save_current();
        }
        if self.note_dirty {
            self.save_note_current();
        }
        if self.http_dirty {
            self.save_http_current();
        }
        self.active_space = space;
        self.persist_ui();
    }

    fn active_layout_mode(&self) -> LayoutMode {
        match self.active_space {
            Space::Code => self.code_layout_mode,
            Space::Notes => self.notes_layout_mode,
            Space::Http => self.http_layout_mode,
            _ => LayoutMode::AllPanels,
        }
    }

    fn set_layout_mode(&mut self, mode: LayoutMode) {
        match self.active_space {
            Space::Code => self.code_layout_mode = mode,
            Space::Notes => self.notes_layout_mode = mode,
            Space::Http => self.http_layout_mode = mode,
            _ => return,
        }
        self.sidebar_hidden = mode != LayoutMode::AllPanels;
        self.status = format!(
            "Layout: {}",
            match mode {
                LayoutMode::AllPanels => "all panels",
                LayoutMode::ListEditor => "list + editor",
                LayoutMode::EditorOnly => "editor only",
            }
        );
        self.persist_ui();
    }

    fn toggle_primary_sidebar(&mut self) {
        let next = if self.active_layout_mode() == LayoutMode::AllPanels {
            LayoutMode::ListEditor
        } else {
            LayoutMode::AllPanels
        };
        self.set_layout_mode(next);
    }

    fn refresh_note_visible(&mut self) {
        let search = self.note_query.text.trim().to_string();
        let mut query = NoteQuery {
            search: (!search.is_empty()).then_some(search),
            tag_id: self.selected_note_tag,
            is_deleted: Some(0),
            sort: Some(self.note_sort),
            order: Some(self.note_order),
            ..NoteQuery::default()
        };
        if self.selected_note_folder.is_some() {
            query.folder_id = self.selected_note_folder;
            if self.notes_hide_completed_tasks_in_folder {
                query.hide_completed_tasks = Some(1);
            }
        } else {
            match self.note_library_mode {
                NoteLibraryMode::Inbox => query.is_inbox = Some(true),
                NoteLibraryMode::Favorites => query.is_favorites = Some(1),
                NoteLibraryMode::All => {}
                NoteLibraryMode::Trash => {
                    query.is_deleted = Some(1);
                    query.is_inbox = None;
                }
                NoteLibraryMode::Tasks => query.property_type = Some("task".into()),
                NoteLibraryMode::Today => {
                    query.property_type = Some("task".into());
                    query.property_due = Some("today".into());
                    query.property_status_not = Some("done".into());
                }
                NoteLibraryMode::Upcoming => {
                    query.property_type = Some("task".into());
                    query.property_due = Some("upcoming".into());
                    query.property_status_not = Some("done".into());
                }
                NoteLibraryMode::Completed => {
                    query.property_type = Some("task".into());
                    query.property_status = Some("done".into());
                }
            }
        }
        self.note_visible = self.notes.search(&query);
        self.selected_note_ids
            .retain(|id| self.note_visible.iter().any(|note| note.id == *id));
        if self
            .selected_note
            .is_none_or(|id| !self.note_visible.iter().any(|note| note.id == id))
        {
            self.selected_note = self.note_visible.first().map(|note| note.id);
            self.selected_note_ids = self.selected_note.into_iter().collect();
            self.last_selected_note_id = self.selected_note;
            self.load_note_editor();
        }
        self.persist_ui();
    }

    fn set_note_inspector_tab(&mut self, tab: &str) {
        self.note_inspector_tab = tab.to_string();
        self.persist_ui();
    }

    fn set_note_editor_mode(&mut self, mode: NotesEditorMode) {
        self.note_editor_mode = mode;
        self.sync_note_editor_blocks();
        self.persist_ui();
    }

    fn reveal_note_editor_position(&mut self, position: usize, tx: &mut Tx) {
        self.note_editor_mode = NotesEditorMode::LivePreview;
        self.note_mindmap_open = false;
        self.note_presentation_open = false;
        let position = position.min(self.note_editor.text.len());
        self.note_editor.set_selection(position, position);
        tx.focus("note-editor", true);
    }

    fn set_note_sort_field(&mut self, sort: ContentSortField) {
        self.note_sort = sort;
        self.refresh_note_visible();
    }

    fn set_note_sort_order(&mut self, order: ContentSortOrder) {
        self.note_order = order;
        self.refresh_note_visible();
    }

    fn selected_note_obj(&self) -> Option<&Note> {
        self.selected_note.and_then(|id| self.notes.note(id))
    }

    fn load_note_editor(&mut self) {
        if let Some(note) = self.selected_note_obj().cloned() {
            self.note_editor.replace_text(note.content);
            self.note_name_edit.replace_text(note.name);
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.note_properties_edit.replace_text(properties);
            self.note_task_due_edit.replace_text(
                note.properties
                    .get("due")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default(),
            );
        } else {
            self.note_editor.replace_text("");
            self.note_name_edit.replace_text("");
            self.note_properties_edit.replace_text("");
            self.note_task_due_edit.replace_text("");
        }
        self.sync_note_editor_blocks();
        self.note_annotation_filter = "all".into();
        self.note_dirty = false;
        self.note_dirty_deadline = None;
    }

    fn presentation_step(&mut self, direction: i32) {
        let ids = self
            .note_visible
            .iter()
            .map(|note| note.id)
            .collect::<Vec<_>>();
        let Some(current) = self
            .selected_note
            .and_then(|id| ids.iter().position(|candidate| *candidate == id))
        else {
            return;
        };
        let next = current as i32 + direction;
        if next >= 0 && (next as usize) < ids.len() {
            self.select_note(ids[next as usize]);
        }
    }

    fn select_note(&mut self, id: Id) {
        if self.note_dirty {
            self.save_note_current();
        }
        self.selected_note = Some(id);
        self.selected_note_ids = vec![id];
        self.last_selected_note_id = Some(id);
        self.notes_view = NotesView::Workspace;
        self.load_note_editor();
        self.persist_ui();
    }

    fn select_note_click(&mut self, id: Id, tx: &mut Tx) {
        if self.note_dirty {
            self.save_note_current();
        }
        let mods = tx.mods();
        if mods.shift {
            let anchor = self
                .last_selected_note_id
                .or(self.selected_note)
                .unwrap_or(id);
            let start = self
                .note_visible
                .iter()
                .position(|note| note.id == anchor)
                .unwrap_or_default();
            let end = self
                .note_visible
                .iter()
                .position(|note| note.id == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_note_ids = self.note_visible[start..=end]
                .iter()
                .map(|note| note.id)
                .collect();
        } else if mods.cmd {
            if self.selected_note_ids.contains(&id) {
                self.selected_note_ids.retain(|selected| *selected != id);
            } else {
                self.selected_note_ids.push(id);
            }
        } else {
            self.selected_note_ids = vec![id];
        }
        self.last_selected_note_id = Some(id);
        if self.selected_note_ids.is_empty() {
            self.selected_note = None;
            self.note_editor.replace_text("");
            self.note_name_edit.replace_text("");
            self.note_properties_edit.replace_text("");
            self.note_task_due_edit.replace_text("");
        } else {
            self.selected_note = Some(id);
            self.notes_view = NotesView::Workspace;
            self.load_note_editor();
        }
        self.persist_ui();
    }

    fn note_action_target_ids(&self, fallback: Id) -> Vec<Id> {
        if self.selected_note_ids.len() > 1 && self.selected_note_ids.contains(&fallback) {
            self.selected_note_ids.clone()
        } else {
            vec![fallback]
        }
    }

    fn move_note_selection(&mut self, delta: isize, tx: &mut Tx) {
        if self.note_visible.is_empty() {
            return;
        }
        let current = self
            .selected_note
            .and_then(|selected| {
                self.note_visible
                    .iter()
                    .position(|note| note.id == selected)
            })
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.note_visible.len() - 1);
        let id = self.note_visible[next].id;
        self.select_note(id);
        tx.scroll_into_view_in("note-rows", format!("note-{id}"));
    }

    fn select_note_library(&mut self, mode: NoteLibraryMode) {
        self.notes_view = NotesView::Workspace;
        self.note_library_mode = mode;
        self.selected_note_folder = None;
        self.selected_note_tag = None;
        self.refresh_note_visible();
    }

    fn select_note_folder(&mut self, id: Id) {
        self.notes_view = NotesView::Workspace;
        self.selected_note_folder = Some(id);
        self.selected_note_tag = None;
        self.note_library_mode = NoteLibraryMode::All;
        self.refresh_note_visible();
    }

    fn move_note_to_folder(&mut self, note_id: Id, folder_id: Option<Id>) {
        match self.notes.update_note(
            note_id,
            NotePatch {
                folder_id: Some(folder_id),
                ..NotePatch::default()
            },
        ) {
            Ok(()) => {
                self.status = "Note moved".into();
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Note move failed: {error}"),
        }
    }

    fn move_note_folders_relative(
        &mut self,
        ids: &[Id],
        target_id: Id,
        position: FolderDropPosition,
    ) {
        let Some(target) = self
            .notes
            .folders()
            .iter()
            .find(|folder| folder.id == target_id)
            .cloned()
        else {
            return;
        };
        let moving = ids
            .iter()
            .copied()
            .filter(|id| *id != target_id)
            .collect::<Vec<_>>();
        if moving.is_empty() {
            return;
        }
        let destination_parent = match position {
            FolderDropPosition::Center => Some(target_id),
            FolderDropPosition::Before | FolderDropPosition::After => target.parent_id,
        };
        let mut ordered = self
            .notes
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == destination_parent && !moving.contains(&folder.id))
            .cloned()
            .collect::<Vec<_>>();
        ordered.sort_by_key(|folder| folder.order_index);
        let insert_at = match position {
            FolderDropPosition::Center => ordered.len(),
            FolderDropPosition::Before | FolderDropPosition::After => {
                let target_position = ordered
                    .iter()
                    .position(|folder| folder.id == target_id)
                    .unwrap_or(ordered.len());
                if position == FolderDropPosition::Before {
                    target_position
                } else {
                    target_position + 1
                }
            }
        };
        for (offset, id) in moving.iter().enumerate() {
            ordered.insert(
                (insert_at + offset).min(ordered.len()),
                self.notes
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .expect("dragged note folder exists")
                    .clone(),
            );
        }

        let mut moved = 0_usize;
        for (order_index, folder) in ordered.iter().enumerate() {
            let is_moving = moving.contains(&folder.id);
            if !is_moving && folder.order_index == order_index as u64 {
                continue;
            }
            match self.notes.update_folder(
                folder.id,
                FolderPatch {
                    parent_id: is_moving.then_some(destination_parent),
                    order_index: Some(order_index as u64),
                    ..FolderPatch::default()
                },
            ) {
                Ok(()) => {
                    if is_moving {
                        moved += 1;
                    }
                }
                Err(error) => self.status = format!("Note folder move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Note folder moved".into()
            } else {
                format!("{moved} note folders moved")
            };
            self.refresh_note_visible();
        }
    }

    fn rename_note_folder(&mut self, id: Id) {
        let name = self.folder_name_edit.text.trim().to_string();
        if name.is_empty() {
            self.editing_note_folder = None;
            return;
        }
        match self.notes.update_folder(
            id,
            FolderPatch {
                name: Some(name.clone()),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => {
                self.editing_note_folder = None;
                self.status = format!("Renamed note folder to {name}");
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Rename note folder failed: {error}"),
        }
    }

    fn delete_note_folder(&mut self, id: Id) {
        match self.notes.delete_folder(id) {
            Ok(()) => {
                if self.selected_note_folder == Some(id) {
                    self.selected_note_folder = None;
                    self.note_library_mode = NoteLibraryMode::All;
                }
                self.editing_note_folder = None;
                self.status = "Note folder deleted".into();
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Delete note folder failed: {error}"),
        }
    }

    fn set_note_folder_icon(&mut self, id: Id, icon: Option<String>) {
        match self.notes.update_folder(
            id,
            FolderPatch {
                icon: Some(icon),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => self.status = "Note folder icon updated".into(),
            Err(error) => self.status = format!("Folder icon update failed: {error}"),
        }
    }

    fn select_note_tag(&mut self, id: Id) {
        self.notes_view = NotesView::Workspace;
        self.selected_note_tag = Some(id);
        self.selected_note_folder = None;
        self.note_library_mode = NoteLibraryMode::All;
        self.refresh_note_visible();
    }

    fn remove_note_tag(&mut self, note_id: Id, tag_id: Id) {
        let Some(note) = self.notes.note(note_id).cloned() else {
            return;
        };
        let tags = note.tags.into_iter().filter(|id| *id != tag_id).collect();
        if let Err(error) = self.notes.update_note(
            note_id,
            NotePatch {
                tags: Some(tags),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Remove tag failed: {error}");
        } else {
            self.refresh_note_visible();
        }
    }

    fn toggle_notes_dashboard_widget(&mut self, widget: &'static str) {
        let result = self.preferences.update(|preferences| match widget {
            "stats" => preferences.notes_dashboard_stats = !preferences.notes_dashboard_stats,
            "graph" => {
                preferences.notes_dashboard_graph_preview =
                    !preferences.notes_dashboard_graph_preview;
            }
            "activity" => {
                preferences.notes_dashboard_activity_heatmap =
                    !preferences.notes_dashboard_activity_heatmap;
            }
            "recent" => preferences.notes_dashboard_recent = !preferences.notes_dashboard_recent,
            _ => {
                preferences.notes_dashboard_top_linked = !preferences.notes_dashboard_top_linked;
            }
        });
        if let Err(error) = result {
            self.status = format!("Dashboard preference failed: {error}");
        }
    }

    fn show_all_notes_dashboard_widgets(&mut self) {
        let result = self.preferences.update(|preferences| {
            preferences.notes_dashboard_stats = true;
            preferences.notes_dashboard_graph_preview = true;
            preferences.notes_dashboard_activity_heatmap = true;
            preferences.notes_dashboard_recent = true;
            preferences.notes_dashboard_top_linked = true;
        });
        if let Err(error) = result {
            self.status = format!("Dashboard preference failed: {error}");
        }
    }

    fn paste_note_image(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if content.has_plain() {
            return false;
        }
        let Some(image) = content.image() else {
            return false;
        };
        if self.selected_note.is_none() {
            return false;
        }
        match write_notes_asset_png(self.notes.notes_root(), image.png()) {
            Ok(url) => {
                self.note_editor.insert(&format!("![image]({url})"));
                self.mark_note_dirty(tx);
                self.status = "Inserted notes image".into();
                true
            }
            Err(error) => {
                self.status = format!("Image insert failed: {error}");
                true
            }
        }
    }

    fn save_note_current(&mut self) {
        let Some(id) = self.selected_note else {
            self.note_dirty = false;
            self.note_dirty_deadline = None;
            return;
        };
        let name = self.note_name_edit.text.trim().to_string();
        let content = self.note_editor.text.clone();
        let properties_text = self.note_properties_edit.text.trim();
        let properties = if properties_text.is_empty() {
            BTreeMap::new()
        } else {
            match serde_yaml::from_str::<BTreeMap<String, serde_yaml::Value>>(properties_text) {
                Ok(properties) => properties,
                Err(error) => {
                    self.status = format!("Note properties invalid: {error}");
                    return;
                }
            }
        };
        match self.notes.update_note(
            id,
            NotePatch {
                name: (!name.is_empty()).then_some(name),
                content: Some(content),
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            Ok(()) => {
                self.note_dirty = false;
                self.note_dirty_deadline = None;
                self.status = "Note saved".into();
                self.refresh_note_visible();
            }
            Err(error) => {
                self.status = format!("Note save failed: {error}");
            }
        }
    }

    fn mark_note_dirty(&mut self, tx: &mut Tx) {
        self.sync_note_editor_blocks();
        self.note_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.note_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    fn update_note_link_picker(&mut self) {
        if !self.note_editor_mode.editable() || self.active_space != Space::Notes {
            self.note_link_picker_open = false;
            return;
        }
        let (start, end) = self.note_editor.range();
        if start != end {
            self.note_link_picker_open = false;
            return;
        }
        let open = note_link_picker_match(&self.note_editor.text, end).is_some();
        self.note_link_picker_open = open;
        if !open {
            self.note_link_picker_index = 0;
        }
    }

    fn note_link_picker_state(&self) -> Option<(String, Vec<NoteLinkPickerItem>)> {
        if !self.note_link_picker_open {
            return None;
        }
        let (_, end) = self.note_editor.range();
        let (_, _, query) = note_link_picker_match(&self.note_editor.text, end)?;
        Some((query.clone(), note_link_items(self, &query)))
    }

    fn choose_note_link_picker_item(&mut self, index: usize, tx: &mut Tx) {
        let Some((_, items)) = self.note_link_picker_state() else {
            return;
        };
        let Some(item) = items.get(index) else {
            return;
        };
        let (_, end) = self.note_editor.range();
        let Some((from, to, _)) = note_link_picker_match(&self.note_editor.text, end) else {
            self.note_link_picker_open = false;
            return;
        };
        let insert = note_link_insert_text(item, &items);
        self.note_editor.set_selection(from, to);
        self.note_editor.insert(&insert);
        self.note_link_picker_open = false;
        self.note_link_picker_index = 0;
        self.mark_note_dirty(tx);
    }

    fn new_note(&mut self) {
        let folder = self.selected_note_folder;
        match self.notes.create_note("Untitled note", folder, None) {
            Ok(id) => {
                if folder.is_none()
                    && self.selected_note_tag.is_none()
                    && matches!(
                        self.note_library_mode,
                        NoteLibraryMode::Tasks
                            | NoteLibraryMode::Today
                            | NoteLibraryMode::Upcoming
                            | NoteLibraryMode::Completed
                    )
                {
                    self.note_library_mode = NoteLibraryMode::All;
                }
                self.refresh_note_visible();
                self.select_note(id);
                self.note_editor_mode = NotesEditorMode::LivePreview;
                self.status = "Note created".into();
            }
            Err(error) => self.status = format!("Create note failed: {error}"),
        }
    }

    fn new_task(&mut self) {
        let folder = self.selected_note_folder;
        match self.notes.create_note("Untitled task", folder, None) {
            Ok(id) => {
                let properties = std::collections::BTreeMap::from([
                    (
                        "type".to_string(),
                        serde_yaml::Value::String("task".to_string()),
                    ),
                    (
                        "status".to_string(),
                        serde_yaml::Value::String("todo".to_string()),
                    ),
                ]);
                if let Err(error) = self.notes.update_note(
                    id,
                    NotePatch {
                        properties: Some(properties),
                        ..NotePatch::default()
                    },
                ) {
                    self.status = format!("Create task failed: {error}");
                    return;
                }
                if folder.is_none()
                    && self.selected_note_tag.is_none()
                    && matches!(
                        self.note_library_mode,
                        NoteLibraryMode::Favorites
                            | NoteLibraryMode::Trash
                            | NoteLibraryMode::Today
                            | NoteLibraryMode::Upcoming
                            | NoteLibraryMode::Completed
                    )
                {
                    self.note_library_mode = NoteLibraryMode::Tasks;
                }
                self.refresh_note_visible();
                self.select_note(id);
                self.note_editor_mode = NotesEditorMode::LivePreview;
                self.status = "Task created".into();
            }
            Err(error) => self.status = format!("Create task failed: {error}"),
        }
    }

    fn new_note_by_selected_kind(&mut self) {
        if self.note_create_task {
            self.new_task();
        } else {
            self.new_note();
        }
    }

    fn cleanup_completed_tasks(&mut self) {
        let entries = self
            .notes
            .notes()
            .iter()
            .filter(|note| {
                note.is_deleted == 0
                    && note.properties.get("type").and_then(|value| value.as_str()) == Some("task")
                    && note
                        .properties
                        .get("status")
                        .and_then(|value| value.as_str())
                        == Some("done")
            })
            .map(|note| TaskCleanupReceiptEntry {
                id: note.id,
                folder_id: note.folder_id,
                undone: false,
            })
            .collect::<Vec<_>>();
        match self.notes.cleanup_completed_tasks() {
            Ok(count) => {
                self.task_cleanup_receipt = entries;
                let now = app_now_ms();
                if let Err(error) = self.preferences.update(|preferences| {
                    preferences.notes_last_tasks_cleanup_at = now;
                }) {
                    self.status = format!("Cleanup timestamp save failed: {error}");
                }
                self.refresh_note_visible();
                self.status = if count == 1 {
                    "Moved 1 completed task to trash".into()
                } else {
                    format!("Moved {count} completed tasks to trash")
                };
            }
            Err(error) => self.status = format!("Task cleanup failed: {error}"),
        }
    }

    fn run_tasks_auto_cleanup_if_due(&mut self) -> bool {
        let preferences = self.preferences.preferences();
        let Some(interval) =
            tasks_auto_cleanup_interval_ms(&preferences.tasks_auto_cleanup_completed)
        else {
            return false;
        };
        let now = app_now_ms();
        if now.saturating_sub(preferences.notes_last_tasks_cleanup_at) < interval {
            return false;
        }
        let mut cleanup_failed = None;
        let count = match self.notes.cleanup_completed_tasks() {
            Ok(count) => count,
            Err(error) => {
                cleanup_failed = Some(error);
                0
            }
        };
        let mut timestamp_failed = None;
        if let Err(error) = self.preferences.update(|preferences| {
            preferences.notes_last_tasks_cleanup_at = now;
        }) {
            timestamp_failed = Some(error);
        }
        if let Some(ref error) = cleanup_failed {
            self.status = format!("Auto task cleanup failed: {error}");
        } else if let Some(ref error) = timestamp_failed {
            self.status = format!("Auto cleanup timestamp save failed: {error}");
        } else if count > 0 {
            self.status = if count == 1 {
                "Auto cleanup moved 1 completed task to trash".into()
            } else {
                format!("Auto cleanup moved {count} completed tasks to trash")
            };
        }
        if count > 0 || cleanup_failed.is_some() || timestamp_failed.is_some() {
            self.refresh_note_visible();
            return true;
        }
        false
    }

    fn undo_task_cleanup(&mut self) {
        if self.task_cleanup_receipt.is_empty() {
            self.status = "No task cleanup to undo".into();
            return;
        }
        let entries = self.task_cleanup_receipt.clone();
        let mut restored = 0usize;
        let mut conflicts = 0usize;
        for entry in entries {
            if entry.undone {
                continue;
            }
            let valid = self.notes.note(entry.id).is_some_and(|note| {
                note.is_deleted == 1
                    && note.folder_id.is_none()
                    && entry.folder_id.is_none_or(|folder| {
                        self.notes
                            .folders()
                            .iter()
                            .any(|candidate| candidate.id == folder)
                    })
                    && !self.notes.notes().iter().any(|other| {
                        other.id != entry.id
                            && other.is_deleted == 0
                            && other.folder_id == entry.folder_id
                            && other.name.eq_ignore_ascii_case(&note.name)
                    })
            });
            if !valid {
                conflicts += 1;
                continue;
            }
            let result = self.notes.restore_note(entry.id).and_then(|()| {
                if let Some(folder) = entry.folder_id {
                    self.notes.update_note(
                        entry.id,
                        NotePatch {
                            folder_id: Some(Some(folder)),
                            ..NotePatch::default()
                        },
                    )
                } else {
                    Ok(())
                }
            });
            if result.is_ok() {
                restored += 1;
                if let Some(receipt) = self
                    .task_cleanup_receipt
                    .iter_mut()
                    .find(|receipt| receipt.id == entry.id)
                {
                    receipt.undone = true;
                }
            } else {
                conflicts += 1;
            }
        }
        self.task_cleanup_receipt.retain(|entry| !entry.undone);
        self.refresh_note_visible();
        self.status = if conflicts == 0 {
            format!("Restored {restored} cleaned-up tasks")
        } else {
            format!("Restored {restored} cleaned-up tasks; {conflicts} conflicts")
        };
    }

    fn empty_note_trash(&mut self) {
        match self.notes.empty_trash() {
            Ok(count) => {
                self.selected_note_ids
                    .retain(|id| self.notes.note(*id).is_some());
                if self
                    .selected_note
                    .is_some_and(|id| self.notes.note(id).is_none())
                {
                    self.selected_note = None;
                }
                self.refresh_note_visible();
                self.status = if count == 1 {
                    "Permanently deleted 1 note".into()
                } else {
                    format!("Permanently deleted {count} notes")
                };
            }
            Err(error) => self.status = format!("Empty note trash failed: {error}"),
        }
    }

    fn toggle_note_favorite(&mut self, id: Id) {
        let Some(note) = self.notes.note(id).cloned() else {
            return;
        };
        self.set_note_favorite_for(&[id], note.is_favorites == 0);
    }

    fn set_note_favorite_for(&mut self, ids: &[Id], favorite: bool) {
        let mut failed = None;
        for id in ids {
            if let Err(error) = self.notes.update_note(
                *id,
                NotePatch {
                    is_favorites: Some(u8::from(favorite)),
                    ..NotePatch::default()
                },
            ) {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Favorite failed: {error}");
        } else {
            self.refresh_note_visible();
        }
    }

    fn trash_or_restore_note(&mut self, id: Id, trash: bool) {
        self.trash_or_restore_notes(&[id], trash);
    }

    fn trash_or_restore_notes(&mut self, ids: &[Id], trash: bool) {
        let mut failed = None;
        for id in ids {
            let result = if trash {
                self.notes.trash_note(*id)
            } else {
                self.notes.restore_note(*id)
            };
            if let Err(error) = result {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Note move failed: {error}");
        } else {
            self.selected_note_ids
                .retain(|selected| !ids.contains(selected));
            if self
                .selected_note
                .is_some_and(|selected| ids.contains(&selected))
            {
                self.selected_note = None;
            }
            self.refresh_note_visible();
        }
    }

    fn delete_notes_permanently(&mut self, ids: &[Id]) {
        let mut failed = None;
        for id in ids {
            if let Err(error) = self.notes.delete_note_permanently(*id) {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Delete note failed: {error}");
        } else {
            self.selected_note_ids
                .retain(|selected| !ids.contains(selected));
            if self
                .selected_note
                .is_some_and(|selected| ids.contains(&selected))
            {
                self.selected_note = None;
            }
            self.refresh_note_visible();
        }
    }

    fn duplicate_note(&mut self, id: Id) {
        let Some(note) = self.notes.note(id).cloned() else {
            return;
        };
        let mut name = format!("{} copy", note.name);
        while self.notes.notes().iter().any(|candidate| {
            candidate.folder_id == note.folder_id && candidate.name.eq_ignore_ascii_case(&name)
        }) {
            name.push_str(" copy");
        }
        match self
            .notes
            .create_note(&name, note.folder_id, note.tags.first().copied())
        {
            Ok(new_id) => {
                let result = self.notes.update_note(
                    new_id,
                    NotePatch {
                        description: Some(note.description.clone()),
                        tags: Some(note.tags.clone()),
                        is_favorites: Some(note.is_favorites),
                        content: Some(note.content.clone()),
                        properties: Some(note.properties.clone()),
                        ..NotePatch::default()
                    },
                );
                if let Err(error) = result {
                    self.status = format!("Duplicate note failed: {error}");
                    return;
                }
                self.refresh_note_visible();
                self.select_note(new_id);
                self.status = "Note duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate note failed: {error}"),
        }
    }

    fn sync_note_properties_editor(&mut self, id: Id) {
        if let Some(note) = self.notes.note(id) {
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.note_properties_edit.replace_text(properties);
        }
    }

    fn update_note_task_property(&mut self, id: Id, key: &str, value: Option<&str>) {
        let Some(note) = self.notes.note(id).cloned() else {
            return;
        };
        let mut properties = note.properties;
        properties.insert("type".into(), serde_yaml::Value::String("task".into()));
        if let Some(value) = value {
            properties.insert(
                key.into(),
                serde_yaml::Value::String(value.trim().to_string()),
            );
        } else {
            properties.remove(key);
        }
        if let Err(error) = self.notes.update_note(
            id,
            NotePatch {
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Task update failed: {error}");
        } else {
            self.refresh_note_visible();
            self.sync_note_properties_editor(id);
        }
    }

    fn toggle_note_task_done(&mut self, id: Id) {
        let done = self
            .notes
            .note(id)
            .and_then(|note| note.properties.get("status"))
            .and_then(|value| value.as_str())
            == Some("done");
        self.update_note_task_property(id, "status", Some(if done { "todo" } else { "done" }));
    }

    fn set_note_task_status(&mut self, id: Id, status: &'static str) {
        self.update_note_task_property(id, "status", Some(status));
    }

    fn set_note_task_priority(&mut self, id: Id, priority: Option<&'static str>) {
        self.update_note_task_property(id, "priority", priority);
    }

    fn commit_note_task_due(&mut self) {
        let Some(id) = self.selected_note else {
            return;
        };
        let due = self.note_task_due_edit.text.trim().to_string();
        self.update_note_task_property(id, "due", (!due.is_empty()).then_some(due.as_str()));
    }

    fn convert_note_task(&mut self, id: Id, task: bool) {
        let Some(note) = self.notes.note(id).cloned() else {
            return;
        };
        let mut properties = note.properties;
        if task {
            properties.insert("type".into(), serde_yaml::Value::String("task".into()));
            properties.insert("status".into(), serde_yaml::Value::String("todo".into()));
        } else {
            properties.remove("type");
            properties.remove("status");
            properties.remove("priority");
            properties.remove("due");
        }
        if let Err(error) = self.notes.update_note(
            id,
            NotePatch {
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Convert note failed: {error}");
        } else {
            self.refresh_note_visible();
            if self.selected_note == Some(id) {
                self.load_note_editor();
            }
        }
    }

    fn reveal_note_in_file_manager(&mut self, id: Id) {
        let Some(path) = self.notes.note_absolute_path(id) else {
            return;
        };
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open")
                .arg(path.parent().unwrap_or(path.as_path()))
                .status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Revealed in file manager".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Reveal failed: {error}"),
        }
    }

    fn reveal_note_folder_in_file_manager(&mut self, id: Id) {
        let Some(folder) = self
            .notes
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        let path = self.notes.notes_root().join(folder.path);
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open").arg(&path).status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Revealed in file manager".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Reveal failed: {error}"),
        }
    }

    fn export_note(&mut self, id: Id, format: &'static str, tx: &mut Tx) {
        if self.selected_note == Some(id) && self.note_dirty {
            self.save_note_current();
            if self.note_dirty {
                return;
            }
        }
        let Some(note) = self.notes.note(id).cloned() else {
            return;
        };
        let diagrams = note_export_diagram_previews(std::iter::once(note.content.as_str()));
        let html = scripta_core::note_html_document_with_previews(
            &note.name,
            &note.content,
            &self.notes,
            Some(&self.drawings),
            Some(&diagrams),
        );
        let safe_name = note
            .name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.') {
                    ch
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim()
            .to_string();
        let mut options =
            FileDialogOptions::default().filter(format.to_uppercase().as_str(), &[format]);
        options.title = format!("Export note as {}", format.to_uppercase());
        options.file_name = Some(format!(
            "{}.{format}",
            if safe_name.is_empty() {
                "note"
            } else {
                &safe_name
            }
        ));
        tx.save_file(options, move |s: &mut State, result, _| {
            let Ok(Some(path)) = result else {
                if let Err(error) = result {
                    s.status = format!("Note export failed: {error}");
                }
                return;
            };
            let write_result = if format == "pdf" {
                scripta_core::note_pdf_bytes(&html).and_then(|pdf| {
                    std::fs::write(&path, pdf)
                        .map_err(|_| scripta_core::CoreError::InvalidInput("PDF write failed"))
                })
            } else {
                std::fs::write(&path, html.as_bytes())
                    .map_err(|_| scripta_core::CoreError::InvalidInput("HTML write failed"))
            };
            match write_result {
                Ok(()) => s.status = format!("Note exported to {}", path.display()),
                Err(error) => s.status = format!("Note export failed: {error}"),
            }
        });
    }

    fn unique_inbox_name(
        &self,
        requested: &str,
        fallback: &str,
        kind: InternalLinkTargetKind,
    ) -> String {
        let base = if requested.trim().is_empty() {
            fallback
        } else {
            requested.trim()
        };
        let names = match kind {
            InternalLinkTargetKind::Note => self
                .notes
                .notes()
                .iter()
                .filter(|note| note.is_deleted == 0 && note.folder_id.is_none())
                .map(|note| note.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::Snippet => self
                .vault
                .snippets()
                .iter()
                .filter(|snippet| snippet.is_deleted == 0 && snippet.folder_id.is_none())
                .map(|snippet| snippet.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::HttpRequest => self
                .http
                .requests()
                .iter()
                .filter(|request| request.is_deleted == 0 && request.folder_id.is_none())
                .map(|request| request.name.clone())
                .collect::<Vec<_>>(),
        };
        if !requested.trim().is_empty()
            && !names
                .iter()
                .any(|name| name.trim().eq_ignore_ascii_case(base))
        {
            return base.to_string();
        }
        let lower = base.to_lowercase();
        let mut index = 0_u64;
        for name in names {
            let candidate = name.trim().to_lowercase();
            let suffix = candidate
                .strip_prefix(&lower)
                .and_then(|suffix| suffix.strip_prefix(' '))
                .and_then(|suffix| suffix.parse::<u64>().ok());
            if candidate == lower {
                index = index.max(0);
            } else if let Some(number) = suffix {
                index = index.max(number);
            }
        }
        format!("{base} {}", index + 1)
    }

    fn rewrite_planned_internal_link(
        content: &str,
        kind: &str,
        name: &str,
        replacement: &str,
    ) -> Option<String> {
        let planned = format!("masscode:planned:{kind}");
        let link = find_internal_links(content).into_iter().find(|link| {
            link.target == planned && link.alias.as_deref().unwrap_or(&link.target) == name
        })?;
        let mut next = String::with_capacity(content.len() + replacement.len());
        next.push_str(&content[..link.from]);
        next.push_str(replacement);
        next.push_str(&content[link.to..]);
        Some(next)
    }

    fn activate_planned_internal_link(&mut self, kind: &str, encoded_name: &str) {
        let Some(source_id) = self.selected_note else {
            self.status = "Planned link source is no longer selected".into();
            return;
        };
        let Some(source) = self.notes.note(source_id).cloned() else {
            self.status = "Planned link source is missing".into();
            return;
        };
        let requested_name = decode_note_link_text(encoded_name);
        let target_kind = match kind {
            "snippet" => InternalLinkTargetKind::Snippet,
            "http-request" => InternalLinkTargetKind::HttpRequest,
            _ => InternalLinkTargetKind::Note,
        };
        let fallback = match target_kind {
            InternalLinkTargetKind::Note => "Untitled note",
            InternalLinkTargetKind::Snippet => "Untitled snippet",
            InternalLinkTargetKind::HttpRequest => "Untitled request",
        };
        let name = self.unique_inbox_name(&requested_name, fallback, target_kind);
        let created = match target_kind {
            InternalLinkTargetKind::Note => self.notes.create_note(&name, None, None),
            InternalLinkTargetKind::Snippet => {
                self.vault.create_snippet(&name, None, None).and_then(|id| {
                    self.vault.create_fragment(
                        id,
                        NewFragment {
                            label: "Fragment 1".into(),
                            language: "plain_text".into(),
                            value: String::new(),
                        },
                    )?;
                    Ok(id)
                })
            }
            InternalLinkTargetKind::HttpRequest => self.http.create_request(&name, None),
        };
        let id = match created {
            Ok(id) => id,
            Err(error) => {
                self.status = format!("Planned link creation failed: {error}");
                return;
            }
        };
        let kind_name = match target_kind {
            InternalLinkTargetKind::Note => "note",
            InternalLinkTargetKind::Snippet => "snippet",
            InternalLinkTargetKind::HttpRequest => "http-request",
        };
        let replacement = format!("[[{kind_name}:{id}]]");
        if let Some(content) = Self::rewrite_planned_internal_link(
            &source.content,
            kind_name,
            &requested_name,
            &replacement,
        ) && let Err(error) = self.notes.update_note(
            source_id,
            NotePatch {
                content: Some(content),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Created {name}, but link rewrite failed: {error}");
        }
        match target_kind {
            InternalLinkTargetKind::Note => {
                self.refresh_note_visible();
                self.select_note(id);
            }
            InternalLinkTargetKind::Snippet => {
                self.refresh_visible();
                self.active_space = Space::Code;
                self.select_snippet(id);
            }
            InternalLinkTargetKind::HttpRequest => {
                self.active_space = Space::Http;
                self.select_http_request(id);
            }
        }
        self.status = format!("Created planned {kind_name} {name}");
    }

    fn open_internal_url(&mut self, url: &str) {
        if let Some(planned) = url.strip_prefix("masscode-planned:") {
            if let Some((kind, encoded)) = planned.split_once(':') {
                self.activate_planned_internal_link(kind, encoded);
            }
        } else if url.starts_with("masscode-note:missing:") {
            self.status = "Internal link target does not exist".into();
        } else if let Some(id) = url
            .strip_prefix("masscode-snippet:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.active_space = Space::Code;
            self.select_snippet(id);
        } else if let Some(id) = url
            .strip_prefix("masscode-http:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.active_space = Space::Http;
            self.select_http_request(id);
        } else if let Some(id) = url
            .strip_prefix("masscode-note:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.select_note(id);
        }
    }

    fn selected_http_request(&self) -> Option<&HttpRequest> {
        self.http_selected.and_then(|id| self.http.request(id))
    }

    fn http_request_matches(&self, request: &HttpRequest) -> bool {
        let needle = self.http_query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http_library_mode {
            LibraryMode::Trash => request.is_deleted == 1,
            LibraryMode::Favorites => request.is_deleted == 0 && request.is_favorites == 1,
            LibraryMode::Inbox => request.is_deleted == 0 && request.folder_id.is_none(),
            LibraryMode::All => request.is_deleted == 0,
        };
        let folder_matches = self
            .http_selected_folder
            .is_none_or(|id| request.folder_id == Some(id));
        search_matches && mode_matches && folder_matches
    }

    fn http_request_tree_matches(&self, request: &HttpRequest) -> bool {
        let needle = self.http_query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http_library_mode {
            LibraryMode::Trash => request.is_deleted == 1,
            LibraryMode::Favorites => request.is_deleted == 0 && request.is_favorites == 1,
            LibraryMode::Inbox => request.is_deleted == 0,
            LibraryMode::All => request.is_deleted == 0,
        };
        search_matches && mode_matches
    }

    fn first_http_request(&self) -> Option<Id> {
        self.http
            .requests()
            .iter()
            .find(|request| self.http_request_matches(request))
            .map(|request| request.id)
    }

    fn ensure_http_selection(&mut self) {
        if self.http_selected.is_none_or(|id| {
            self.http
                .request(id)
                .is_none_or(|request| !self.http_request_matches(request))
        }) {
            self.http_selected = self.first_http_request();
            self.load_http_editor();
        }
    }

    fn load_http_editor(&mut self) {
        if self.http_selected.is_none() {
            self.http_selected = self
                .http
                .requests()
                .iter()
                .find(|request| request.is_deleted == 0)
                .map(|request| request.id);
        }
        if let Some(request) = self.selected_http_request().cloned() {
            let script_trusted = self.http_request_scripts_are_trusted(&request);
            self.http_name_edit.replace_text(request.name.clone());
            self.http_url_edit.replace_text(request.url);
            self.http_body_edit
                .replace_text(request.body.clone().unwrap_or_default());
            self.http_description_edit
                .replace_text(request.description.clone());
            self.http_body_type = request.body_type.clone();
            self.load_http_graphql_draft_fields();
            self.http_auth_kind = request.auth.kind.clone();
            self.http_auth_token_edit
                .replace_text(request.auth.token.unwrap_or_default());
            self.http_auth_username_edit
                .replace_text(request.auth.username.unwrap_or_default());
            self.http_auth_password_edit
                .replace_text(request.auth.password.unwrap_or_default());
            self.http_auth_key_edit
                .replace_text(request.auth.key.unwrap_or_default());
            self.http_auth_value_edit
                .replace_text(request.auth.value.unwrap_or_default());
            self.http_auth_location_query = request.auth.location.as_deref() == Some("query");
            let (pre_script, post_script) =
                scripta_core::read_http_runtime_scripts(request.runtime.as_ref());
            self.http_pre_script_edit.replace_text(pre_script);
            self.http_post_script_edit.replace_text(post_script);
            self.http_script_trusted = script_trusted;
            let transport = request
                .runtime
                .as_ref()
                .and_then(|runtime| runtime.get("transport"));
            self.http_transport_timeout_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("timeoutMs"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| value.to_string()),
            );
            self.http_transport_max_response_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("maxResponseBytes"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| {
                        format!("{}", value as f64 / 1024.0 / 1024.0)
                    }),
            );
            self.http_transport_max_redirects_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("maxRedirects"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| value.to_string()),
            );
            self.http_transport_follow_redirects = transport
                .and_then(|transport| transport.get("followRedirects"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_transport_skip_certificate_verification = transport
                .and_then(|transport| transport.get("skipCertificateVerification"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_transport_encode_url = transport
                .and_then(|transport| transport.get("encodeUrl"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_transport_follow_original_method = transport
                .and_then(|transport| transport.get("followOriginalHttpMethod"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_transport_follow_authorization_header = transport
                .and_then(|transport| transport.get("followAuthorizationHeader"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_transport_remove_referer_header = transport
                .and_then(|transport| transport.get("removeRefererHeaderOnRedirect"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http_form_key_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http_form_value_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http_form_enabled = request
                .form_data
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            self.http_form_file = request
                .form_data
                .iter()
                .map(|entry| entry.kind.as_deref() == Some("file"))
                .collect();
            let (extractions, assertions) =
                scripta_core::read_http_runtime_rules(request.runtime.as_ref());
            self.http_extraction_name_edits = extractions
                .iter()
                .map(|rule| TextEdit::new(rule.name.clone()))
                .collect();
            self.http_extraction_source =
                extractions.iter().map(|rule| rule.source.clone()).collect();
            self.http_extraction_path_edits = extractions
                .iter()
                .map(|rule| TextEdit::new(rule.path.clone()))
                .collect();
            self.http_assertion_name_edits = assertions
                .iter()
                .map(|rule| TextEdit::new(rule.name.clone()))
                .collect();
            self.http_assertion_source =
                assertions.iter().map(|rule| rule.source.clone()).collect();
            self.http_assertion_path_edits = assertions
                .iter()
                .map(|rule| TextEdit::new(rule.path.clone().unwrap_or_default()))
                .collect();
            self.http_assertion_operator = assertions
                .iter()
                .map(|rule| rule.operator.clone())
                .collect();
            self.http_assertion_expected_edits = assertions
                .iter()
                .map(|rule| {
                    TextEdit::new(
                        rule.expected
                            .as_ref()
                            .and_then(|value| serde_json::to_string(value).ok())
                            .unwrap_or_default(),
                    )
                })
                .collect();
            self.http_param_key_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http_param_value_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http_param_enabled = request
                .query
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            self.http_header_key_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http_header_value_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http_header_enabled = request
                .headers
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            let websocket = request.protocol.as_deref() == Some("websocket");
            if websocket
                && matches!(
                    self.http_editor_tab,
                    HttpEditorTab::Body
                        | HttpEditorTab::Variables
                        | HttpEditorTab::Scripts
                        | HttpEditorTab::Assertions
                        | HttpEditorTab::Settings
                )
            {
                self.http_editor_tab = HttpEditorTab::Message;
            } else if !websocket && self.http_editor_tab == HttpEditorTab::Message {
                self.http_editor_tab = HttpEditorTab::Params;
            }
        } else {
            self.http_url_edit.replace_text("");
            self.http_body_edit.replace_text("");
            self.http_graphql_query_edit.replace_text("");
            self.http_graphql_variables_edit.replace_text("{}");
            self.http_graphql_operation_edit.replace_text("");
            self.http_graphql_raw_invalid = false;
            self.http_description_edit.replace_text("");
            self.http_body_type = "none".into();
            self.http_auth_kind = "none".into();
            self.http_auth_token_edit.replace_text("");
            self.http_auth_username_edit.replace_text("");
            self.http_auth_password_edit.replace_text("");
            self.http_auth_key_edit.replace_text("");
            self.http_auth_value_edit.replace_text("");
            self.http_auth_location_query = false;
            self.http_pre_script_edit.replace_text("");
            self.http_post_script_edit.replace_text("");
            self.http_script_trusted = false;
            self.http_script_results.clear();
            self.http_transport_timeout_edit.replace_text("");
            self.http_transport_max_response_edit.replace_text("");
            self.http_transport_max_redirects_edit.replace_text("");
            self.http_transport_follow_redirects = 0;
            self.http_transport_skip_certificate_verification = 0;
            self.http_transport_encode_url = 0;
            self.http_transport_follow_original_method = 0;
            self.http_transport_follow_authorization_header = 0;
            self.http_transport_remove_referer_header = 0;
            self.http_form_key_edits.clear();
            self.http_form_value_edits.clear();
            self.http_form_enabled.clear();
            self.http_form_file.clear();
            self.http_extraction_name_edits.clear();
            self.http_extraction_source.clear();
            self.http_extraction_path_edits.clear();
            self.http_assertion_name_edits.clear();
            self.http_assertion_source.clear();
            self.http_assertion_path_edits.clear();
            self.http_assertion_operator.clear();
            self.http_assertion_expected_edits.clear();
            self.http_param_key_edits.clear();
            self.http_param_value_edits.clear();
            self.http_header_key_edits.clear();
            self.http_header_value_edits.clear();
            self.http_param_enabled.clear();
            self.http_header_enabled.clear();
        }
        self.http_dirty = false;
        self.http_dirty_deadline = None;
    }

    fn select_http_request(&mut self, id: Id) {
        if self.http_ws_request_id.is_some_and(|active| active != id) {
            self.close_http_websocket();
        }
        if self.http_dirty {
            self.save_http_current();
        }
        self.http_folder_panel_open = false;
        self.http_selected = Some(id);
        self.load_http_editor();
        self.persist_ui();
    }

    fn select_http_folder(&mut self, id: Option<Id>) {
        if self.http_collection_dirty {
            self.save_http_collection_config();
        }
        self.http_selected_folder = id;
        self.http_library_mode = LibraryMode::All;
        self.http_folder_panel_open = id.is_some();
        self.http_runner_prepared_folder = None;
        self.http_runner_prepared.clear();
        self.http_runner_results.clear();
        self.load_http_collection_editor();
        self.ensure_http_selection();
        self.persist_ui();
    }

    fn select_http_library(&mut self, mode: LibraryMode) {
        if self.http_collection_dirty {
            self.save_http_collection_config();
        }
        self.http_library_mode = mode;
        self.http_selected_folder = None;
        self.http_folder_panel_open = false;
        self.http_runner_prepared_folder = None;
        self.http_runner_prepared.clear();
        self.http_runner_results.clear();
        self.ensure_http_selection();
    }

    fn load_http_collection_editor(&mut self) {
        let source = self
            .http_selected_folder
            .and_then(|id| self.http.folders().iter().find(|folder| folder.id == id))
            .and_then(|folder| folder.collection_config.as_ref())
            .and_then(|config| serde_yaml::to_string(config).ok())
            .unwrap_or_else(|| {
                "documentation: ''
version: ''
headers: []
variables: []
auth:
  type: none
runtime:
  version: 2
  extractions: []
  assertions: []
"
                .into()
            });
        self.http_collection_config_edit.replace_text(source);
        self.http_collection_dirty = false;
        self.http_collection_dirty_deadline = None;
    }

    fn mark_http_collection_dirty(&mut self, tx: &mut Tx) {
        self.http_collection_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.http_collection_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    fn save_http_collection_config(&mut self) {
        let Some(id) = self.http_selected_folder else {
            self.http_collection_dirty = false;
            self.http_collection_dirty_deadline = None;
            return;
        };
        let parsed =
            match serde_yaml::from_str::<serde_yaml::Value>(&self.http_collection_config_edit.text)
            {
                Ok(value) => value,
                Err(error) => {
                    self.status = format!("Collection YAML invalid: {error}");
                    return;
                }
            };
        if let Err(error) =
            serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(parsed.clone())
        {
            self.status = format!("Collection config invalid: {error}");
            return;
        }
        match self.http.update_folder(
            id,
            scripta_core::HttpFolderPatch {
                collection_config: Some(Some(parsed)),
                ..scripta_core::HttpFolderPatch::default()
            },
        ) {
            Ok(()) => {
                self.http_collection_dirty = false;
                self.http_collection_dirty_deadline = None;
                self.status = "Collection config saved".into();
            }
            Err(error) => self.status = format!("Collection save failed: {error}"),
        }
    }

    fn mark_http_dirty(&mut self, tx: &mut Tx) {
        self.http_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.http_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    fn load_http_graphql_draft_fields(&mut self) {
        if self.http_body_type != "graphql" {
            self.http_graphql_raw_invalid = false;
            return;
        }
        let source = self.http_body_edit.text.clone();
        let parsed = serde_json::from_str::<serde_json::Value>(&source).ok();
        let text_field = |value: Option<&serde_json::Value>, fallback: &str| {
            value
                .and_then(|value| value.as_str())
                .unwrap_or(fallback)
                .to_string()
        };
        let valid = source.trim().is_empty()
            || parsed.as_ref().is_some_and(|value| {
                value
                    .get("query")
                    .and_then(|value| value.as_str())
                    .is_some()
                    && value
                        .get("variables")
                        .and_then(|value| value.as_str())
                        .is_some()
                    && value
                        .get("operationName")
                        .and_then(|value| value.as_str())
                        .is_some()
            });
        self.http_graphql_raw_invalid = !valid;
        self.http_graphql_query_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("query")),
            "",
        ));
        self.http_graphql_variables_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("variables")),
            "{}",
        ));
        self.http_graphql_operation_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("operationName")),
            "",
        ));
    }

    fn compose_http_graphql_draft(&self) -> String {
        serde_json::json!({
            "query": self.http_graphql_query_edit.text,
            "variables": self.http_graphql_variables_edit.text,
            "operationName": self.http_graphql_operation_edit.text,
        })
        .to_string()
    }

    fn cycle_http_graphql_operation(&mut self, tx: &mut Tx) {
        let names = scripta_core::graphql_operation_names(&self.http_graphql_query_edit.text)
            .unwrap_or_default();
        if names.is_empty() {
            self.http_graphql_operation_edit.replace_text("");
        } else {
            let current = self.http_graphql_operation_edit.text.clone();
            let index = names
                .iter()
                .position(|name| *name == current)
                .map_or(0, |index| index + 1);
            let next = if index >= names.len() {
                ""
            } else {
                names[index].as_str()
            };
            self.http_graphql_operation_edit.replace_text(next);
        }
        self.mark_http_dirty(tx);
    }

    fn cycle_http_body_type(&mut self, tx: &mut Tx) {
        const TYPES: [&str; 7] = [
            "none",
            "json",
            "graphql",
            "text",
            "form-urlencoded",
            "multipart",
            "binary",
        ];
        let index = TYPES
            .iter()
            .position(|kind| *kind == self.http_body_type)
            .unwrap_or(0);
        self.http_body_type = TYPES[(index + 1) % TYPES.len()].into();
        if self.http_body_type == "graphql" {
            self.load_http_graphql_draft_fields();
        }
        self.mark_http_dirty(tx);
    }

    fn cycle_http_auth_kind(&mut self, tx: &mut Tx) {
        const KINDS: [&str; 5] = ["inherit", "none", "bearer", "basic", "apikey"];
        let index = KINDS
            .iter()
            .position(|kind| *kind == self.http_auth_kind)
            .unwrap_or(0);
        self.http_auth_kind = KINDS[(index + 1) % KINDS.len()].into();
        self.mark_http_dirty(tx);
    }

    fn toggle_http_auth_location(&mut self, tx: &mut Tx) {
        self.http_auth_location_query = !self.http_auth_location_query;
        self.mark_http_dirty(tx);
    }

    fn collect_http_entries(
        keys: &[TextEdit],
        values: &[TextEdit],
        enabled: &[bool],
    ) -> Vec<HttpKeyValue> {
        keys.iter()
            .zip(values)
            .enumerate()
            .filter(|(_, (key, _))| !key.text.trim().is_empty())
            .map(|(index, (key, value))| HttpKeyValue {
                key: key.text.trim().to_string(),
                value: value.text.clone(),
                enabled: Some(enabled.get(index).copied().unwrap_or(true)),
                ..HttpKeyValue::default()
            })
            .collect()
    }

    fn add_http_table_row(&mut self, kind: HttpTableKind, tx: &mut Tx) {
        match kind {
            HttpTableKind::Params => {
                self.http_param_key_edits.push(TextEdit::new(""));
                self.http_param_value_edits.push(TextEdit::new(""));
                self.http_param_enabled.push(true);
            }
            HttpTableKind::Headers => {
                self.http_header_key_edits.push(TextEdit::new(""));
                self.http_header_value_edits.push(TextEdit::new(""));
                self.http_header_enabled.push(true);
            }
            HttpTableKind::FormData => {
                self.http_form_key_edits.push(TextEdit::new(""));
                self.http_form_value_edits.push(TextEdit::new(""));
                self.http_form_enabled.push(true);
                self.http_form_file.push(false);
            }
        }
        self.mark_http_dirty(tx);
    }

    fn remove_http_table_row(&mut self, kind: HttpTableKind, index: usize, tx: &mut Tx) {
        match kind {
            HttpTableKind::Params => {
                if index < self.http_param_key_edits.len() {
                    self.http_param_key_edits.remove(index);
                    self.http_param_value_edits.remove(index);
                    self.http_param_enabled.remove(index);
                }
            }
            HttpTableKind::Headers => {
                if index < self.http_header_key_edits.len() {
                    self.http_header_key_edits.remove(index);
                    self.http_header_value_edits.remove(index);
                    self.http_header_enabled.remove(index);
                }
            }
            HttpTableKind::FormData => {
                if index < self.http_form_key_edits.len() {
                    self.http_form_key_edits.remove(index);
                    self.http_form_value_edits.remove(index);
                    self.http_form_enabled.remove(index);
                    self.http_form_file.remove(index);
                }
            }
        }
        self.mark_http_dirty(tx);
    }

    fn toggle_http_table_row(&mut self, kind: HttpTableKind, index: usize, tx: &mut Tx) {
        let enabled = match kind {
            HttpTableKind::Params => &mut self.http_param_enabled,
            HttpTableKind::Headers => &mut self.http_header_enabled,
            HttpTableKind::FormData => &mut self.http_form_enabled,
        };
        if let Some(value) = enabled.get_mut(index) {
            *value = !*value;
            self.mark_http_dirty(tx);
        }
    }

    fn toggle_http_form_file(&mut self, index: usize, tx: &mut Tx) {
        if let Some(value) = self.http_form_file.get_mut(index) {
            *value = !*value;
            self.mark_http_dirty(tx);
        }
    }

    fn collect_http_form_entries(&self) -> Vec<scripta_core::HttpFormDataEntry> {
        self.http_form_key_edits
            .iter()
            .zip(&self.http_form_value_edits)
            .enumerate()
            .filter(|(_, (key, _))| !key.text.trim().is_empty())
            .map(|(index, (key, value))| scripta_core::HttpFormDataEntry {
                key: key.text.trim().to_string(),
                value: value.text.clone(),
                kind: Some(
                    if self.http_form_file.get(index).copied().unwrap_or(false) {
                        "file"
                    } else {
                        "text"
                    }
                    .into(),
                ),
                enabled: Some(self.http_form_enabled.get(index).copied().unwrap_or(true)),
                ..scripta_core::HttpFormDataEntry::default()
            })
            .collect()
    }

    fn http_script_trust_file() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/http-script-trust.json")
    }

    fn sha256_text(value: &str) -> String {
        format!("{:x}", Sha256::digest(value.as_bytes()))
    }

    fn http_script_key(&self, subject: &str, id: Id, created_at: u64) -> String {
        let root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        Self::sha256_text(&format!(
            "masscode-script-trust:{}:{subject}:{id}:{created_at}",
            root.display()
        ))
    }

    fn http_script_grant(
        &self,
        grants: &BTreeMap<String, String>,
        subject: &str,
        id: Id,
        created_at: u64,
        scripts: &(String, String),
    ) -> bool {
        if scripts.0.trim().is_empty() && scripts.1.trim().is_empty() {
            return true;
        }
        let digest =
            Self::sha256_text(&serde_json::to_string(scripts).unwrap_or_else(|_| "[]".into()));
        grants.get(&self.http_script_key(subject, id, created_at)) == Some(&digest)
    }

    fn http_script_subjects(
        &self,
        request: &HttpRequest,
    ) -> Vec<(String, Id, u64, (String, String))> {
        let mut subjects = Vec::new();
        if let Ok(Some(collection)) = self.http.resolve_collection(request.folder_id) {
            for scope in collection.scopes {
                if let Some(config) = scope.config {
                    let scripts = scripta_core::read_http_runtime_scripts(config.runtime.as_ref());
                    subjects.push((
                        "collection".to_string(),
                        scope.id,
                        scope.created_at,
                        scripts,
                    ));
                }
            }
        }
        subjects.push((
            "request".to_string(),
            request.id,
            request.created_at,
            scripta_core::read_http_runtime_scripts(request.runtime.as_ref()),
        ));
        subjects
    }

    fn http_request_scripts_are_trusted(&self, request: &HttpRequest) -> bool {
        let grants = std::fs::read_to_string(Self::http_script_trust_file())
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        let scripts = scripta_core::read_http_runtime_scripts(request.runtime.as_ref());
        self.http_script_grant(&grants, "request", request.id, request.created_at, &scripts)
    }

    fn http_scripts_are_trusted(&self, request: &HttpRequest) -> bool {
        let grants = std::fs::read_to_string(Self::http_script_trust_file())
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        self.http_script_subjects(request)
            .iter()
            .all(|(subject, id, created_at, scripts)| {
                self.http_script_grant(&grants, subject, *id, *created_at, scripts)
            })
    }

    fn toggle_http_script_trust(&mut self) {
        let Some(request) = self.selected_http_request().cloned() else {
            return;
        };
        let scripts = scripta_core::read_http_runtime_scripts(request.runtime.as_ref());
        if scripts.0.trim().is_empty() && scripts.1.trim().is_empty() {
            self.status = "No request scripts to trust".into();
            return;
        }
        let subjects = vec![(
            "request".to_string(),
            request.id,
            request.created_at,
            scripts,
        )];
        let path = Self::http_script_trust_file();
        let mut grants = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        let trusted = self.http_request_scripts_are_trusted(&request);
        for (subject, id, created_at, scripts) in subjects {
            if scripts.0.trim().is_empty() && scripts.1.trim().is_empty() {
                continue;
            }
            let key = self.http_script_key(&subject, id, created_at);
            if trusted {
                grants.remove(&key);
            } else {
                grants.insert(
                    key,
                    Self::sha256_text(
                        &serde_json::to_string(&scripts).unwrap_or_else(|_| "[]".into()),
                    ),
                );
            }
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let write = serde_json::to_string_pretty(&grants)
            .map_err(|error| error.to_string())
            .and_then(|json| std::fs::write(&path, json).map_err(|error| error.to_string()));
        match write {
            Ok(()) => {
                self.http_script_trusted = !trusted;
                self.status = if trusted {
                    "Scripts untrusted".into()
                } else {
                    "Request scripts trusted".into()
                };
            }
            Err(error) => self.status = format!("Trust update failed: {error}"),
        }
    }

    fn http_collection_scripts(&self, id: Id) -> Option<(u64, (String, String))> {
        let folder = self.http.folders().iter().find(|folder| folder.id == id)?;
        let config = folder.collection_config.as_ref()?;
        Some((
            folder.created_at,
            scripta_core::read_http_runtime_scripts(config.get("runtime")),
        ))
    }

    fn http_collection_scripts_are_trusted(&self, id: Id) -> bool {
        let Some((created_at, scripts)) = self.http_collection_scripts(id) else {
            return false;
        };
        let grants = std::fs::read_to_string(Self::http_script_trust_file())
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        self.http_script_grant(&grants, "collection", id, created_at, &scripts)
    }

    fn toggle_http_collection_script_trust(&mut self) {
        let Some(id) = self.http_selected_folder else {
            return;
        };
        let Some((created_at, scripts)) = self.http_collection_scripts(id) else {
            self.status = "No collection scripts to trust".into();
            return;
        };
        if scripts.0.trim().is_empty() && scripts.1.trim().is_empty() {
            self.status = "No collection scripts to trust".into();
            return;
        }
        let path = Self::http_script_trust_file();
        let mut grants = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        let trusted = self.http_collection_scripts_are_trusted(id);
        let key = self.http_script_key("collection", id, created_at);
        if trusted {
            grants.remove(&key);
        } else {
            grants.insert(
                key,
                Self::sha256_text(&serde_json::to_string(&scripts).unwrap_or_else(|_| "[]".into())),
            );
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&grants)
            .map_err(|error| error.to_string())
            .and_then(|json| std::fs::write(&path, json).map_err(|error| error.to_string()))
        {
            Ok(()) => {
                self.status = if trusted {
                    "Collection scripts untrusted".into()
                } else {
                    "Collection scripts trusted".into()
                };
            }
            Err(error) => self.status = format!("Trust update failed: {error}"),
        }
    }

    fn update_preferences(&mut self, mutate: impl FnOnce(&mut scripta_core::AppPreferences)) {
        if let Err(error) = self.preferences.update(mutate) {
            self.status = format!("Preferences save failed: {error}");
        }
        self.http
            .set_history_limit(self.preferences.preferences().http_history_limit);
    }

    fn sync_note_editor_blocks(&mut self) {
        let lines = 1 + self
            .note_editor
            .text
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        let block = if self.note_editor_mode == NotesEditorMode::Raw {
            Block::Code
        } else {
            Block::Paragraph
        };
        if self.note_editor.blocks().len() != lines
            || self
                .note_editor
                .blocks()
                .iter()
                .any(|existing| *existing != block)
        {
            self.note_editor.set_blocks(vec![block; lines]);
        }
    }

    fn save_notes_editor_settings(&mut self) {
        let font_size = self
            .settings_notes_font_size_edit
            .text
            .trim()
            .parse::<f32>()
            .ok()
            .map(|value| value.max(1.0));
        let indent_size = self
            .settings_notes_indent_size_edit
            .text
            .trim()
            .parse::<u32>()
            .ok()
            .map(|value| value.max(1));
        let font_family = self.settings_notes_font_family_edit.text.trim().to_string();
        let code_font_family = self
            .settings_notes_code_font_family_edit
            .text
            .trim()
            .to_string();
        self.update_preferences(|preferences| {
            if let Some(font_size) = font_size {
                preferences.notes_editor_font_size = font_size;
            }
            if let Some(indent_size) = indent_size {
                preferences.notes_editor_indent_size = indent_size;
            }
            if !font_family.is_empty() {
                preferences.notes_editor_font_family = font_family;
            }
            if !code_font_family.is_empty() {
                preferences.notes_editor_code_font_family = code_font_family;
            }
        });
    }

    fn set_notes_editor_line_height(&mut self, value: f32) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_line_height = value;
        });
    }

    fn toggle_notes_editor_limit_width(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_limit_width = !preferences.notes_editor_limit_width;
        });
    }

    fn toggle_notes_editor_wrap_tables(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_wrap_tables = !preferences.notes_editor_wrap_tables;
        });
    }

    fn toggle_notes_editor_line_numbers(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_line_numbers = !preferences.notes_editor_line_numbers;
        });
    }

    fn toggle_compact_list_mode(&mut self) {
        self.update_preferences(|preferences| {
            preferences.compact_list_mode = !preferences.compact_list_mode;
        });
    }

    fn toggle_preferred_descriptions(&mut self) {
        self.show_description = !self.show_description;
        let visible = self.show_description;
        self.update_preferences(move |preferences| {
            preferences.show_snippet_descriptions = visible;
        });
    }

    fn scan_vault_doctor(&mut self) {
        let report = scripta_core::scan_vault_doctor(&self.root);
        self.status = if report.items.is_empty() && report.warnings.is_empty() {
            "Vault Doctor found no issues".into()
        } else {
            format!(
                "Vault Doctor found {} items and {} warnings",
                report.items.len(),
                report.warnings.len()
            )
        };
        self.vault_doctor_report = Some(report);
    }

    fn apply_vault_doctor(&mut self) {
        let report = scripta_core::apply_vault_doctor(&self.root);
        let _ = self.vault.reload();
        let _ = self.notes.reload();
        let _ = self.http.reload();
        if let Ok(math) = scripta_core::MathNotebook::open(&self.root) {
            self.math = math;
            self.load_math_editor();
        }
        self.refresh_visible();
        self.refresh_note_visible();
        self.status = if report.items.is_empty() && report.warnings.is_empty() {
            "Vault Doctor repairs applied; vault is clean".into()
        } else {
            format!(
                "Vault Doctor applied safe repairs; {} items remain",
                report.items.len()
            )
        };
        self.vault_doctor_report = Some(report);
    }

    fn apply_vault_doctor_duplicate_decision(&mut self, group_id: String, keep_path: String) {
        let report =
            scripta_core::apply_vault_doctor_duplicate_decision(&self.root, &group_id, &keep_path);
        let _ = self.vault.reload();
        let _ = self.notes.reload();
        let _ = self.http.reload();
        self.refresh_visible();
        self.refresh_note_visible();
        self.status = format!("Kept {keep_path}; duplicate ids were reassigned");
        self.vault_doctor_report = Some(report);
    }

    fn save_settings_numbers(&mut self) {
        let timeout = self.settings_http_timeout_edit.text.trim().parse::<u64>();
        let redirects = self.settings_http_redirects_edit.text.trim().parse::<u32>();
        match (timeout, redirects) {
            (Ok(timeout), Ok(redirects)) if timeout <= 300_000 && redirects <= 50 => {
                self.update_preferences(move |preferences| {
                    preferences.http_timeout_ms = timeout;
                    preferences.http_max_redirects = redirects;
                });
                self.status = "Preferences saved".into();
            }
            _ => {
                self.status = "HTTP preferences must be positive numbers within safe limits".into()
            }
        }
    }

    fn toggle_preferred_follow_redirects(&mut self) {
        let follow = !self.preferences.preferences().http_follow_redirects;
        self.update_preferences(move |preferences| {
            preferences.http_follow_redirects = follow;
        });
    }

    fn toggle_preferred_skip_certificate_verification(&mut self) {
        let skip = !self
            .preferences
            .preferences()
            .http_skip_certificate_verification;
        self.update_preferences(move |preferences| {
            preferences.http_skip_certificate_verification = skip;
        });
    }

    fn toggle_preferred_encode_url(&mut self) {
        let encode = !self.preferences.preferences().http_encode_url;
        self.update_preferences(move |preferences| {
            preferences.http_encode_url = encode;
        });
    }

    fn toggle_preferred_http_wrap_lines(&mut self) {
        let wrap = !self.preferences.preferences().http_wrap_lines;
        self.update_preferences(move |preferences| {
            preferences.http_wrap_lines = wrap;
        });
    }

    fn toggle_preferred_http_auto_switch(&mut self) {
        let auto = !self.preferences.preferences().http_auto_switch_to_response;
        self.update_preferences(move |preferences| {
            preferences.http_auto_switch_to_response = auto;
        });
    }

    fn cycle_preferred_preview_format(&mut self) {
        let current = self.preferences.preferences().http_preview_format.clone();
        let next = match current.as_str() {
            "http" => "curl",
            "curl" => "fetch",
            "fetch" => "axios",
            _ => "http",
        };
        self.update_preferences(move |preferences| {
            preferences.http_preview_format = next.into();
        });
    }

    fn apply_http_preferences(&self, request: &mut HttpRequest) {
        let preferences = self.preferences.preferences();
        let mut runtime = match request.runtime.take() {
            Some(serde_yaml::Value::Mapping(mapping)) => mapping,
            _ => serde_yaml::Mapping::new(),
        };
        let transport = runtime
            .entry(serde_yaml::Value::String("transport".into()))
            .or_insert_with(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
        if !transport.is_mapping() {
            *transport = serde_yaml::Value::Mapping(serde_yaml::Mapping::new());
        }
        let Some(transport) = transport.as_mapping_mut() else {
            return;
        };
        let timeout_key = serde_yaml::Value::String("timeoutMs".into());
        if !transport.contains_key(&timeout_key) {
            transport.insert(
                timeout_key,
                serde_yaml::Value::Number(preferences.http_timeout_ms.into()),
            );
        }
        let redirects_key = serde_yaml::Value::String("maxRedirects".into());
        if !transport.contains_key(&redirects_key) {
            transport.insert(
                redirects_key,
                serde_yaml::Value::Number(preferences.http_max_redirects.into()),
            );
        }
        let follow_key = serde_yaml::Value::String("followRedirects".into());
        if !transport.contains_key(&follow_key) {
            transport.insert(
                follow_key,
                serde_yaml::Value::Bool(preferences.http_follow_redirects),
            );
        }
        let certificate_key = serde_yaml::Value::String("skipCertificateVerification".into());
        if !transport.contains_key(&certificate_key) {
            transport.insert(
                certificate_key,
                serde_yaml::Value::Bool(preferences.http_skip_certificate_verification),
            );
        }
        let encode_key = serde_yaml::Value::String("encodeUrl".into());
        if !transport.contains_key(&encode_key) {
            transport.insert(
                encode_key,
                serde_yaml::Value::Bool(preferences.http_encode_url),
            );
        }
        request.runtime = Some(serde_yaml::Value::Mapping(runtime));
    }

    fn open_vault_location(&mut self) {
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg(&self.root).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer").arg(&self.root).status()
        } else {
            Command::new("xdg-open").arg(&self.root).status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Vault location opened".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Open vault failed: {error}"),
        }
    }

    fn load_math_editor(&mut self) {
        let content = self
            .math
            .active_sheet_id()
            .and_then(|id| self.math.sheet(id))
            .map(|sheet| sheet.content.clone())
            .unwrap_or_default();
        self.math_editor.replace_text(content);
        self.math_dirty = false;
        self.math_dirty_deadline = None;
    }

    fn new_math_sheet(&mut self) {
        match self.math.create_sheet() {
            Ok(_) => self.load_math_editor(),
            Err(error) => self.status = format!("Math sheet failed: {error}"),
        }
    }

    fn select_math_sheet(&mut self, id: String) {
        if self.math_dirty {
            self.save_math_current();
        }
        match self.math.select_sheet(Some(id)) {
            Ok(()) => self.load_math_editor(),
            Err(error) => self.status = format!("Math sheet failed: {error}"),
        }
    }

    fn delete_math_sheet(&mut self, id: String) {
        match self.math.delete_sheet(&id) {
            Ok(()) => self.load_math_editor(),
            Err(error) => self.status = format!("Math delete failed: {error}"),
        }
    }

    fn start_rename_math_sheet(&mut self, id: String, tx: &mut Tx) {
        let Some(sheet_name) = self.math.sheet(&id).map(|sheet| sheet.name.clone()) else {
            return;
        };
        if self.math.active_sheet_id() != Some(id.as_str()) {
            self.select_math_sheet(id.clone());
        }
        self.editing_math_sheet = Some(id);
        self.math_name_edit.replace_text(sheet_name);
        tx.focus("math-rename-input", true);
    }

    fn submit_rename_math_sheet(&mut self) {
        let Some(id) = self.editing_math_sheet.clone() else {
            return;
        };
        let name = self.math_name_edit.text.trim().to_string();
        match self.math.rename_sheet(&id, name.clone()) {
            Ok(()) => {
                self.editing_math_sheet = None;
                self.load_math_editor();
                self.status = format!("Renamed math sheet to {name}");
            }
            Err(error) => self.status = format!("Math rename failed: {error}"),
        }
    }

    fn save_math_current(&mut self) {
        let Some(id) = self.math.active_sheet_id().map(str::to_string) else {
            self.math_dirty = false;
            self.math_dirty_deadline = None;
            return;
        };
        match self.math.update_sheet(&id, self.math_editor.text.clone()) {
            Ok(()) => {
                self.math_dirty = false;
                self.math_dirty_deadline = None;
            }
            Err(error) => self.status = format!("Math save failed: {error}"),
        }
    }

    fn mark_math_dirty(&mut self, tx: &mut Tx) {
        self.math_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.math_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    fn refresh_drawings(&mut self) {
        self.drawing_items = self.drawings.list().unwrap_or_default();
    }

    fn load_drawing(&mut self) {
        self.drawing_strokes = self
            .drawing_selected
            .as_deref()
            .and_then(|id| self.drawings.read(id).ok())
            .map(|content| scripta_core::parse_drawing_strokes(&content))
            .unwrap_or_default();
        self.drawing_current.clear();
        self.drawing_dirty = false;
        self.drawing_dirty_deadline = None;
    }

    fn new_drawing(&mut self) {
        match self.drawings.create(None) {
            Ok(drawing) => {
                self.refresh_drawings();
                self.drawing_selected = Some(drawing.id);
                self.load_drawing();
                self.persist_ui();
            }
            Err(error) => self.status = format!("Drawing failed: {error}"),
        }
    }

    fn select_drawing(&mut self, id: String) {
        if self.drawing_dirty {
            self.save_drawing_current();
        }
        self.drawing_selected = Some(id);
        self.load_drawing();
        self.persist_ui();
    }

    fn duplicate_drawing(&mut self, id: String) {
        match self.drawings.duplicate(&id) {
            Ok(drawing) => {
                self.refresh_drawings();
                self.drawing_selected = Some(drawing.id);
                self.load_drawing();
            }
            Err(error) => self.status = format!("Drawing duplicate failed: {error}"),
        }
    }

    fn delete_drawing(&mut self, id: String) {
        match self.drawings.delete(&id) {
            Ok(()) => {
                self.refresh_drawings();
                if self.drawing_selected.as_deref() == Some(id.as_str()) {
                    self.drawing_selected =
                        self.drawing_items.first().map(|drawing| drawing.id.clone());
                    self.load_drawing();
                }
                self.persist_ui();
            }
            Err(error) => self.status = format!("Drawing delete failed: {error}"),
        }
    }

    fn start_rename_drawing(&mut self, id: String, tx: &mut Tx) {
        let Some(drawing_name) = self
            .drawing_items
            .iter()
            .find(|drawing| drawing.id == id)
            .map(|drawing| drawing.name.clone())
        else {
            return;
        };
        if self.drawing_selected.as_deref() != Some(id.as_str()) {
            self.select_drawing(id.clone());
        }
        self.editing_drawing = Some(id);
        self.drawing_name_edit.replace_text(drawing_name);
        tx.focus("drawing-rename-input", true);
    }

    fn submit_rename_drawing(&mut self) {
        let Some(id) = self.editing_drawing.clone() else {
            return;
        };
        let name = self.drawing_name_edit.text.trim().to_string();
        match self.drawings.rename(&id, &name) {
            Ok(drawing) => {
                self.editing_drawing = None;
                self.refresh_drawings();
                if self.drawing_selected.as_deref() == Some(id.as_str()) {
                    self.drawing_selected = Some(drawing.id.clone());
                    self.load_drawing();
                }
                self.status = format!("Renamed drawing to {}", drawing.name);
            }
            Err(error) => self.status = format!("Drawing rename failed: {error}"),
        }
    }

    fn save_drawing_current(&mut self) {
        let Some(id) = self.drawing_selected.clone() else {
            self.drawing_dirty = false;
            self.drawing_dirty_deadline = None;
            return;
        };
        let content = scripta_core::serialize_drawing_strokes(&self.drawing_strokes);
        match self.drawings.write(&id, &content) {
            Ok(()) => {
                self.drawing_dirty = false;
                self.drawing_dirty_deadline = None;
                self.refresh_drawings();
            }
            Err(error) => self.status = format!("Drawing save failed: {error}"),
        }
    }

    fn mark_drawing_dirty(&mut self, tx: &mut Tx) {
        self.drawing_dirty = true;
        let deadline = tx.clock() + 0.4;
        self.drawing_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    fn drawing_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        if self.drawing_selected.is_none() {
            return;
        }
        match drag.phase {
            Phase::Down => {
                self.drawing_current = vec![[drag.x, drag.y]];
            }
            Phase::Move => {
                if self
                    .drawing_current
                    .last()
                    .is_none_or(|point| (point[0] - drag.x).abs() + (point[1] - drag.y).abs() > 1.0)
                {
                    self.drawing_current.push([drag.x, drag.y]);
                    tx.instant();
                }
            }
            Phase::Up => {
                if self.drawing_current.len() >= 2 {
                    self.drawing_strokes.push(scripta_core::DrawingStroke {
                        points: self.drawing_current.clone(),
                        color: "#1f2328".into(),
                    });
                    self.mark_drawing_dirty(tx);
                }
                self.drawing_current.clear();
            }
        }
    }

    fn select_tool(&mut self, index: usize) {
        self.tool_selected = index;
        self.run_tool();
    }

    fn run_tool(&mut self) {
        let output = transform_tool(self.tool_selected, &self.tool_input.text);
        self.tool_output.replace_text(output);
    }

    fn open_http_import_dialog(&mut self) {
        self.http_import_dialog = Some(HttpImportDialogState::default());
        self.status = "Choose HTTP import files".into();
    }

    fn preview_http_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
        if picked.is_empty() {
            return;
        }
        if picked.len() > 1000 {
            self.status = "Import failed: file count or size limit exceeded".into();
            return;
        }
        let mut total_bytes = 0_usize;
        let mut files = Vec::new();
        for (name, bytes) in picked {
            total_bytes += bytes.len();
            let is_zip = name.to_ascii_lowercase().ends_with(".zip");
            if total_bytes > 16 * 1024 * 1024 || (!is_zip && bytes.len() > 2 * 1024 * 1024) {
                self.status = "Import failed: file count or size limit exceeded".into();
                return;
            }
            files.push(scripta_core::http_import_file_from_bytes(name, &bytes));
        }
        match scripta_core::preview_http_import_files(&files) {
            Ok(preview) => {
                self.http_import_dialog = Some(HttpImportDialogState { files, preview });
                self.status = "Import preview ready".into();
            }
            Err(error) => self.status = format!("HTTP import failed: {error}"),
        }
    }

    fn import_http_dropped_files(&mut self, paths: &[PathBuf]) {
        let mut picked = Vec::new();
        for path in paths {
            if let Err(error) = collect_http_import_path(path, &mut picked) {
                self.status = format!("Import read failed: {error}");
                return;
            }
        }
        self.preview_http_import_data(picked);
    }

    fn import_http_documents(&mut self, tx: &mut Tx) {
        tx.pick_files(
            FileDialogOptions {
                title: "Import HTTP collections".into(),
                filters: vec![(
                    "HTTP import files".into(),
                    vec!["json".into(), "yaml".into(), "yml".into(), "zip".into()],
                )],
                ..FileDialogOptions::default()
            },
            |s: &mut State, result, _: &mut Tx| {
                let picked = match result {
                    Ok(Some(files)) => files,
                    Ok(None) => return,
                    Err(error) => {
                        s.status = format!("Import dialog failed: {error}");
                        return;
                    }
                };
                let mut input = Vec::new();
                for file in picked {
                    match file.read_bytes() {
                        Ok(bytes) => input.push((file.name().to_string(), bytes)),
                        Err(error) => {
                            s.status = format!("Import read failed: {error}");
                            return;
                        }
                    }
                }
                s.preview_http_import_data(input);
            },
        );
    }

    fn import_http_postman(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    fn import_http_openapi(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    fn open_snippet_import_dialog(&mut self) {
        self.snippet_import_dialog = Some(SnippetImportDialogState::default());
        self.snippet_import_gist_edit.replace_text("");
        self.status = "Choose snippet import files".into();
    }

    fn close_snippet_import_dialog(&mut self) {
        self.snippet_import_dialog = None;
    }

    fn preview_snippet_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
        if picked.is_empty() {
            return;
        }
        if picked.len() > 1000
            || picked.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > 16 * 1024 * 1024
        {
            self.status = "Import failed: file count or size limit exceeded".into();
            return;
        }
        let files = picked
            .into_iter()
            .map(|(name, bytes)| SnippetImportFile {
                relative_path: name.clone(),
                name: name.rsplit('/').next().unwrap_or(&name).to_string(),
                content: String::from_utf8_lossy(&bytes).into_owned(),
            })
            .collect::<Vec<_>>();
        let Some(mut dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        dialog.files = files;
        if !dialog.source_selected
            && let Some(detected) = scripta_core::detect_snippet_import_source(&dialog.files)
        {
            dialog.source = detected;
        }
        let parsed = scripta_core::parse_snippet_import_files(dialog.source, &dialog.files);
        dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
        dialog.parsed = Some(parsed);
        self.status = "Snippet import preview ready".into();
        self.snippet_import_dialog = Some(dialog);
    }

    fn import_snippet_dropped_files(&mut self, paths: &[PathBuf]) {
        let mut picked = Vec::new();
        for path in paths {
            if let Err(error) = collect_http_import_path(path, &mut picked) {
                self.status = format!("Import read failed: {error}");
                return;
            }
        }
        self.preview_snippet_import_data(picked);
    }

    fn import_snippet_documents(&mut self, tx: &mut Tx) {
        tx.pick_files(
            FileDialogOptions {
                title: "Import snippets".into(),
                filters: vec![(
                    "Snippet import files".into(),
                    vec!["json".into(), "code-snippets".into()],
                )],
                ..FileDialogOptions::default()
            },
            |s: &mut State, result, _: &mut Tx| {
                let picked = match result {
                    Ok(Some(files)) => files,
                    Ok(None) => return,
                    Err(error) => {
                        s.status = format!("Import dialog failed: {error}");
                        return;
                    }
                };
                let mut input = Vec::new();
                for file in picked {
                    match file.read_bytes() {
                        Ok(bytes) => input.push((file.name().to_string(), bytes)),
                        Err(error) => {
                            s.status = format!("Import read failed: {error}");
                            return;
                        }
                    }
                }
                s.preview_snippet_import_data(input);
            },
        );
    }

    fn set_snippet_import_source(&mut self, source: SnippetImportSource) {
        let Some(mut dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        dialog.source = source;
        dialog.source_selected = true;
        if !dialog.files.is_empty() {
            let parsed = scripta_core::parse_snippet_import_files(source, &dialog.files);
            dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
            dialog.parsed = Some(parsed);
        }
        self.snippet_import_dialog = Some(dialog);
    }

    fn preview_github_gist_import(&mut self) {
        let url = self.snippet_import_gist_edit.text.trim().to_string();
        if url.is_empty() {
            return;
        }
        match scripta_core::fetch_github_gist_import(&url) {
            Ok(parsed) => {
                let Some(mut dialog) = self.snippet_import_dialog.take() else {
                    return;
                };
                dialog.source = SnippetImportSource::GitHubGist;
                dialog.source_selected = true;
                dialog.files.clear();
                dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
                dialog.parsed = Some(parsed);
                self.snippet_import_dialog = Some(dialog);
                self.status = "GitHub Gist import preview ready".into();
            }
            Err(error) => self.status = format!("GitHub Gist import failed: {error}"),
        }
    }

    fn apply_snippet_import_dialog(&mut self) {
        let Some(dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        let parsed = dialog.parsed.clone().unwrap_or_else(|| {
            scripta_core::parse_snippet_import_files(dialog.source, &dialog.files)
        });
        match scripta_core::apply_snippet_import_result(&mut self.vault, dialog.source, parsed) {
            Ok(summary) => {
                if let Some(snippet) = summary.first_snippet {
                    self.selected_folder = self
                        .vault
                        .snippet(snippet)
                        .and_then(|snippet| snippet.folder_id);
                    self.library_mode = LibraryMode::All;
                    self.refresh_visible();
                    self.select_snippet(snippet);
                } else {
                    self.refresh_visible();
                }
                self.status = format!(
                    "Imported {} snippets{}{}",
                    summary.snippets,
                    if summary.tags == 0 {
                        String::new()
                    } else {
                        format!(" and {} tags", summary.tags)
                    },
                    if summary.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(" ({} warnings)", summary.warnings.len())
                    }
                );
            }
            Err(error) => self.status = format!("Snippet import failed: {error}"),
        }
    }

    fn close_http_import_dialog(&mut self) {
        self.http_import_dialog = None;
    }

    fn apply_http_import_dialog(&mut self) {
        let Some(dialog) = self.http_import_dialog.take() else {
            return;
        };
        match scripta_core::apply_http_import_files(&mut self.http, &dialog.files) {
            Ok(summary) => {
                if let Some(root) = summary.root_folder {
                    self.http_selected_folder = Some(root);
                    self.http_folder_panel_open = true;
                    self.load_http_collection_editor();
                }
                self.http_selected = summary.first_request;
                self.load_http_editor();
                self.status = format!(
                    "Imported {} requests in {} collections{}{}",
                    summary.requests,
                    summary.collections,
                    if summary.environments == 0 {
                        String::new()
                    } else {
                        format!(" and {} environments", summary.environments)
                    },
                    if summary.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(" ({} warnings)", summary.warnings.len())
                    }
                );
            }
            Err(error) => {
                self.status = format!("HTTP import failed: {error}");
            }
        }
    }

    fn visit_http_run_requests(
        &self,
        folder_id: Id,
        visited: &mut std::collections::BTreeSet<Id>,
        output: &mut Vec<HttpRequest>,
    ) -> Result<(), &'static str> {
        if !visited.insert(folder_id) {
            return Err("collection folders contain a cycle");
        }
        let mut direct = self
            .http
            .requests()
            .iter()
            .filter(|request| {
                request.is_deleted == 0
                    && request.protocol.as_deref() != Some("websocket")
                    && request.folder_id == Some(folder_id)
            })
            .cloned()
            .collect::<Vec<_>>();
        direct.sort_by_key(|request| (request.created_at, request.id));
        for request in direct {
            if output.len() >= 500 {
                return Err("collection run is limited to 500 requests");
            }
            output.push(request);
        }
        let mut children = self
            .http
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == Some(folder_id))
            .cloned()
            .collect::<Vec<_>>();
        children.sort_by_key(|folder| (folder.order_index, folder.created_at, folder.id));
        for child in children {
            self.visit_http_run_requests(child.id, visited, output)?;
        }
        Ok(())
    }

    fn collect_http_run_requests(&self, folder_id: Id) -> Result<Vec<HttpRequest>, &'static str> {
        let mut output = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        self.visit_http_run_requests(folder_id, &mut visited, &mut output)?;
        if output.is_empty() {
            return Err("collection has no runnable requests");
        }
        Ok(output)
    }

    fn http_folder_path(&self, folder_id: Option<Id>) -> String {
        let mut parts = Vec::new();
        let mut current = folder_id;
        for _ in 0..64 {
            let Some(id) = current else { break };
            let Some(folder) = self.http.folders().iter().find(|folder| folder.id == id) else {
                break;
            };
            parts.push(folder.name.clone());
            current = folder.parent_id;
        }
        parts.reverse();
        parts.join(" / ")
    }

    fn prepare_http_collection(&mut self) {
        let Some(folder_id) = self.http_selected_folder else {
            return;
        };
        if self.http_runner_receiver.is_some() {
            self.status = "Collection run already in flight".into();
            return;
        }
        match self.collect_http_run_requests(folder_id) {
            Ok(requests) => {
                let count = requests.len();
                self.http_runner_prepared_folder = Some(folder_id);
                self.http_runner_prepared = requests;
                self.http_runner_total = count;
                self.http_runner_results.clear();
                self.status = format!("Collection run ready: {count} requests");
            }
            Err(error) => {
                self.http_runner_prepared_folder = None;
                self.http_runner_prepared.clear();
                self.http_runner_results.clear();
                self.status = format!("Cannot prepare collection run: {error}");
            }
        }
    }

    fn reorder_http_runner_step(&mut self, id: Id, target: usize) {
        if self.http_runner_receiver.is_some() || !self.http_runner_results.is_empty() {
            return;
        }
        let Some(index) = self
            .http_runner_prepared
            .iter()
            .position(|request| request.id == id)
        else {
            return;
        };
        let request = self.http_runner_prepared.remove(index);
        let target = target.min(self.http_runner_prepared.len());
        self.http_runner_prepared.insert(target, request);
        self.status = "Collection run order updated".into();
    }

    fn cancel_http_collection(&mut self) {
        if let Some(cancel) = &self.http_runner_cancel {
            cancel.store(true, Ordering::Relaxed);
            self.status = "Cancelling collection run…".into();
        } else {
            self.status = "No collection run in flight".into();
        }
    }

    fn run_http_collection(&mut self) {
        let Some(folder_id) = self.http_selected_folder else {
            return;
        };
        if self.http_runner_receiver.is_some() {
            self.status = "Collection run already in flight".into();
            return;
        }
        if self.http_runner_prepared_folder != Some(folder_id)
            || self.http_runner_prepared.is_empty()
        {
            self.prepare_http_collection();
            return;
        }
        let prepared_requests = self.http_runner_prepared.clone();
        let mut environment = self
            .http
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        for (key, value) in self
            .http
            .active_environment_id()
            .and_then(|id| {
                self.http
                    .environments()
                    .iter()
                    .find(|environment| environment.id == id)
            })
            .into_iter()
            .flat_map(|environment| environment.secret_keys.iter())
            .filter_map(|key| self.read_http_secret(key).map(|value| (key.clone(), value)))
        {
            environment.insert(key, value);
        }
        let mut jobs = Vec::new();
        for request in prepared_requests {
            let collection = self
                .http
                .resolve_collection(request.folder_id)
                .ok()
                .flatten();
            let config = collection
                .as_ref()
                .and_then(|collection| collection.config.clone());
            let mut effective = request.clone();
            scripta_core::apply_http_collection(&mut effective, config.as_ref());
            effective.runtime = scripta_core::merge_http_collection_runtime(
                request.runtime.as_ref(),
                config.as_ref().and_then(|config| config.runtime.as_ref()),
            );
            self.apply_http_preferences(&mut effective);
            let collection_variables = scripta_core::http_collection_variables(config.as_ref());
            let mut variables = collection_variables.clone();
            variables.extend(environment.clone());
            let subjects = self
                .http_script_subjects(&request)
                .into_iter()
                .map(|(source, _, _, scripts)| (source, scripts))
                .collect::<Vec<_>>();
            let trusted = self.http_scripts_are_trusted(&request);
            let post_response_order = config
                .as_ref()
                .and_then(|config| config.post_response_order.clone())
                .unwrap_or_else(|| "child-first".into());
            let cookie_scope = self.root.to_string_lossy().into_owned();
            let cookies_enabled =
                scripta_core::http_cookies_enabled(&cookie_scope, &request.id.to_string());
            let input = HttpExecutionInput {
                request: effective,
                cookie_scope,
                cookies_enabled,
                variables,
                environment: environment.clone(),
                collection_variables,
                subjects,
                trusted,
                post_response_order,
            };
            jobs.push(input);
        }
        if jobs.is_empty() {
            self.status = "Collection has no runnable requests".into();
            return;
        }
        let count = jobs.len();
        let (sender, receiver) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = cancel.clone();
        let continue_on_failure = self.http_runner_continue_on_failure;
        std::thread::spawn(move || {
            let mut shared_variables = None;
            for mut input in jobs {
                if thread_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let previous_variables = shared_variables.take();
                if let Some(variables) = previous_variables.clone() {
                    input.variables = variables;
                }
                let request = input.request.clone();
                let id = request.id;
                let ((response, final_url, duration_ms), evaluation, script_runs, variables) =
                    execute_http_job(input);
                shared_variables = if http_script_runs_succeeded(&script_runs) {
                    Some(variables)
                } else {
                    previous_variables
                };
                let result = HttpRunnerResult {
                    id,
                    request,
                    response,
                    final_url,
                    duration_ms,
                    evaluation,
                    script_runs,
                };
                let failed = http_runner_result_failed(&result);
                if sender.send(result).is_err() || (failed && !continue_on_failure) {
                    break;
                }
            }
        });
        self.http_runner_receiver = Some(receiver);
        self.http_runner_cancel = Some(cancel);
        self.http_runner_total = count;
        self.http_runner_results.clear();
        self.status = format!("Running {count} collection requests…");
    }

    fn import_http_bruno(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    fn load_http_environment_editor(&mut self) {
        let environment = self.http.active_environment_id().and_then(|id| {
            self.http
                .environments()
                .iter()
                .find(|environment| environment.id == id)
                .cloned()
        });
        if let Some(environment) = environment {
            self.http_env_name_edit
                .replace_text(environment.name.clone());
            let mut entries = environment
                .variables
                .iter()
                .map(|(key, value)| (key.clone(), value.clone(), false))
                .collect::<Vec<_>>();
            for key in &environment.secret_keys {
                if !entries.iter().any(|(existing, _, _)| existing == key) {
                    entries.push((key.clone(), String::new(), true));
                } else if let Some(entry) =
                    entries.iter_mut().find(|(existing, _, _)| existing == key)
                {
                    entry.1.clear();
                    entry.2 = true;
                }
            }
            self.http_env_key_edits = entries
                .iter()
                .map(|(key, _, _)| TextEdit::new(key.clone()))
                .collect();
            self.http_env_value_edits = entries
                .iter()
                .map(|(_, value, _)| TextEdit::new(value.clone()))
                .collect();
            self.http_env_secret = entries.iter().map(|(_, _, secret)| *secret).collect();
            self.http_env_secret_edits = entries.iter().map(|_| SecretInput::empty()).collect();
        } else {
            self.http_env_name_edit.replace_text("");
            self.http_env_key_edits.clear();
            self.http_env_value_edits.clear();
            self.http_env_secret.clear();
            self.http_env_secret_edits.clear();
        }
    }

    fn http_secret_entry(&self, key: &str) -> std::result::Result<keyring::Entry, String> {
        let id = self
            .http
            .active_environment_id()
            .ok_or_else(|| "no active environment".to_string())?;
        let environment = self
            .http
            .environments()
            .iter()
            .find(|environment| environment.id == id)
            .ok_or_else(|| "environment not found".to_string())?;
        let root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        let service = format!(
            "scripta-http-secrets-{}",
            Self::sha256_text(&root.display().to_string())
        );
        let storage = environment
            .secret_storage_id
            .clone()
            .unwrap_or_else(|| environment.id.to_string());
        keyring::Entry::new(&service, &format!("{storage}/{key}"))
            .map_err(|error| error.to_string())
    }

    fn read_http_secret(&self, key: &str) -> Option<String> {
        self.http_secret_entry(key)
            .and_then(|entry| entry.get_password().map_err(|error| error.to_string()))
            .ok()
    }

    fn write_http_secret(&self, key: &str, value: &str) -> std::result::Result<(), String> {
        self.http_secret_entry(key)?
            .set_password(value)
            .map_err(|error| error.to_string())
    }

    fn delete_http_secret(&self, key: &str) {
        if let Ok(entry) = self.http_secret_entry(key) {
            let _ = entry.delete_credential();
        }
    }

    fn write_http_environment_editor(&mut self) {
        let Some(id) = self.http.active_environment_id() else {
            return;
        };
        let mut variables = BTreeMap::new();
        for index in 0..self.http_env_key_edits.len() {
            let key = self.http_env_key_edits[index].text.trim();
            if key.is_empty() {
                continue;
            }
            if self.http_env_secret.get(index).copied().unwrap_or(false) {
                if let Some(secret) = self.http_env_secret_edits.get(index) {
                    let write = secret.expose_secret(|value| {
                        if value.is_empty() {
                            Ok(())
                        } else {
                            self.write_http_secret(key, value)
                        }
                    });
                    if let Err(error) = write {
                        self.status = format!("Secret save failed: {error}");
                    }
                }
            } else {
                variables.insert(
                    key.to_string(),
                    self.http_env_value_edits
                        .get(index)
                        .map(|value| value.text.clone())
                        .unwrap_or_default(),
                );
            }
        }
        let name = self.http_env_name_edit.text.trim();
        let name = (!name.is_empty()).then(|| name.to_string());
        if let Err(error) = self.http.update_environment(id, name, Some(variables)) {
            self.status = format!("Environment save failed: {error}");
        }
    }

    fn add_http_environment_variable(&mut self) {
        self.http_env_key_edits.push(TextEdit::new(""));
        self.http_env_value_edits.push(TextEdit::new(""));
        self.http_env_secret.push(false);
        self.http_env_secret_edits.push(SecretInput::empty());
    }

    fn remove_http_environment_variable(&mut self, index: usize) {
        let key = self
            .http_env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        let secret = self.http_env_secret.get(index).copied().unwrap_or(false);
        if secret && !key.is_empty() {
            self.delete_http_secret(&key);
        }
        if index < self.http_env_key_edits.len() {
            self.http_env_key_edits.remove(index);
        }
        if index < self.http_env_value_edits.len() {
            self.http_env_value_edits.remove(index);
        }
        if index < self.http_env_secret.len() {
            self.http_env_secret.remove(index);
        }
        if index < self.http_env_secret_edits.len() {
            self.http_env_secret_edits.remove(index);
        }
        self.write_http_environment_editor();
    }

    fn toggle_http_environment_secret(&mut self, index: usize) {
        let Some(id) = self.http.active_environment_id() else {
            return;
        };
        let key = self
            .http_env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        if key.is_empty() {
            self.status = "Enter a variable key before protecting it".into();
            return;
        }
        let secret = self.http_env_secret.get(index).copied().unwrap_or(false);
        if !secret {
            if let Err(error) = keyring::Entry::store_status() {
                self.status = format!("Secret storage unavailable: {error}");
                return;
            }
            let value = self
                .http_env_value_edits
                .get(index)
                .map(|value| value.text.clone())
                .unwrap_or_default();
            if !value.is_empty()
                && let Err(error) = self.write_http_secret(&key, &value)
            {
                self.status = format!("Secret storage unavailable: {error}");
                return;
            }
        } else {
            self.delete_http_secret(&key);
        }
        match self.http.set_environment_secret_key(id, &key, !secret) {
            Ok(()) => {
                self.load_http_environment_editor();
                self.status = if secret {
                    "Variable unprotected".into()
                } else {
                    "Variable protected in the OS secret store".into()
                };
            }
            Err(error) => self.status = format!("Secret update failed: {error}"),
        }
    }

    fn toggle_http_environment_secret_reveal(&mut self, index: usize) {
        let key = self
            .http_env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        let revealed = self
            .http_env_secret_edits
            .get(index)
            .is_some_and(SecretInput::is_revealed);
        if revealed {
            if let Some(secret) = self.http_env_secret_edits.get_mut(index) {
                secret.clear_and_hide();
            }
            return;
        }
        match self.read_http_secret(&key) {
            Some(value) => {
                if let Some(secret) = self.http_env_secret_edits.get_mut(index) {
                    secret.replace_str(&value);
                    secret.set_revealed(true);
                }
            }
            None => self.status = "Secret is unavailable or empty".into(),
        }
    }

    fn open_http_history_entry(&mut self, request_id: Id, entry: scripta_core::HttpHistoryRecord) {
        if self.http_selected != Some(request_id) {
            return;
        }
        match self.http.history_full_snapshot(&entry) {
            Ok(snapshot) => {
                self.http_history_dialog_request_tab = false;
                self.http_history_dialog_edit
                    .replace_text(http_history_snapshot_content(false, &snapshot));
                self.http_history_dialog = Some((entry, snapshot));
            }
            Err(error) => self.status = format!("History snapshot failed: {error}"),
        }
    }

    fn select_http_history_dialog_tab(&mut self, request_tab: bool) {
        self.http_history_dialog_request_tab = request_tab;
        if let Some((_, snapshot)) = &self.http_history_dialog {
            self.http_history_dialog_edit
                .replace_text(http_history_snapshot_content(request_tab, snapshot));
        }
    }

    fn delete_http_environment(&mut self, id: Id) {
        match self.http.delete_environment(id) {
            Ok(()) => {
                self.load_http_environment_editor();
                self.status = "Environment deleted".into();
            }
            Err(error) => self.status = format!("Environment delete failed: {error}"),
        }
    }

    fn create_http_environment(&mut self) {
        match self
            .http
            .create_environment("New environment", BTreeMap::new())
        {
            Ok(id) => {
                let _ = self.http.select_environment(Some(id));
                self.load_http_environment_editor();
                self.status = "Environment created".into();
            }
            Err(error) => self.status = format!("Environment create failed: {error}"),
        }
    }

    fn collect_http_runtime_rules(
        &self,
    ) -> std::result::Result<
        (
            Vec<scripta_core::HttpRuntimeExtraction>,
            Vec<scripta_core::HttpRuntimeAssertion>,
        ),
        String,
    > {
        let extractions = self
            .http_extraction_name_edits
            .iter()
            .enumerate()
            .map(|(index, name)| scripta_core::HttpRuntimeExtraction {
                name: name.text.trim().to_string(),
                source: self
                    .http_extraction_source
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "json".into()),
                path: self
                    .http_extraction_path_edits
                    .get(index)
                    .map(|path| path.text.trim().to_string())
                    .unwrap_or_default(),
            })
            .collect();
        let mut assertions = Vec::new();
        for (index, name) in self.http_assertion_name_edits.iter().enumerate() {
            let expected_text = self
                .http_assertion_expected_edits
                .get(index)
                .map(|expected| expected.text.trim().to_string())
                .unwrap_or_default();
            let expected = if expected_text.is_empty() {
                None
            } else {
                Some(
                    serde_json::from_str::<serde_json::Value>(&expected_text).map_err(|_| {
                        format!("assertion {} expected value must be JSON", index + 1)
                    })?,
                )
            };
            assertions.push(scripta_core::HttpRuntimeAssertion {
                name: name.text.trim().to_string(),
                source: self
                    .http_assertion_source
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "status".into()),
                path: self
                    .http_assertion_path_edits
                    .get(index)
                    .map(|path| path.text.trim().to_string())
                    .filter(|path| !path.is_empty()),
                operator: self
                    .http_assertion_operator
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "eq".into()),
                expected,
            });
        }
        Ok((extractions, assertions))
    }

    fn add_http_extraction(&mut self, tx: &mut Tx) {
        if self.http_extraction_name_edits.len() >= 100 {
            return;
        }
        self.http_extraction_name_edits.push(TextEdit::new(""));
        self.http_extraction_source.push("json".into());
        self.http_extraction_path_edits.push(TextEdit::new(""));
        self.mark_http_dirty(tx);
    }

    fn add_http_assertion(&mut self, tx: &mut Tx) {
        if self.http_assertion_name_edits.len() >= 100 {
            return;
        }
        self.http_assertion_name_edits.push(TextEdit::new(""));
        self.http_assertion_source.push("status".into());
        self.http_assertion_path_edits.push(TextEdit::new(""));
        self.http_assertion_operator.push("eq".into());
        self.http_assertion_expected_edits
            .push(TextEdit::new("200"));
        self.mark_http_dirty(tx);
    }

    fn remove_http_extraction(&mut self, index: usize, tx: &mut Tx) {
        if index < self.http_extraction_name_edits.len() {
            self.http_extraction_name_edits.remove(index);
            self.http_extraction_source.remove(index);
            self.http_extraction_path_edits.remove(index);
            self.mark_http_dirty(tx);
        }
    }

    fn remove_http_assertion(&mut self, index: usize, tx: &mut Tx) {
        if index < self.http_assertion_name_edits.len() {
            self.http_assertion_name_edits.remove(index);
            self.http_assertion_source.remove(index);
            self.http_assertion_path_edits.remove(index);
            self.http_assertion_operator.remove(index);
            self.http_assertion_expected_edits.remove(index);
            self.mark_http_dirty(tx);
        }
    }

    fn cycle_http_runtime_source(&mut self, extraction: bool, index: usize, tx: &mut Tx) {
        const EXTRACTION: [&str; 2] = ["json", "header"];
        const ASSERTION: [&str; 4] = ["status", "json", "header", "durationMs"];
        let values = if extraction {
            &self.http_extraction_source
        } else {
            &self.http_assertion_source
        };
        let choices: &[&str] = if extraction { &EXTRACTION } else { &ASSERTION };
        let current = values.get(index).cloned().unwrap_or_default();
        let next = choices
            .iter()
            .position(|choice| *choice == current)
            .map_or(choices[0], |position| {
                choices[(position + 1) % choices.len()]
            });
        if extraction {
            if let Some(value) = self.http_extraction_source.get_mut(index) {
                *value = next.into();
            }
        } else if let Some(value) = self.http_assertion_source.get_mut(index) {
            *value = next.into();
        }
        self.mark_http_dirty(tx);
    }

    fn cycle_http_assertion_operator(&mut self, index: usize, tx: &mut Tx) {
        const OPERATORS: [&str; 23] = [
            "eq",
            "neq",
            "exists",
            "contains",
            "notContains",
            "startsWith",
            "endsWith",
            "matches",
            "notMatches",
            "length",
            "gt",
            "gte",
            "lt",
            "lte",
            "between",
            "in",
            "notIn",
            "isString",
            "isNumber",
            "isBoolean",
            "isArray",
            "isObject",
            "isNull",
        ];
        let Some(current) = self.http_assertion_operator.get(index).cloned() else {
            return;
        };
        let next = OPERATORS
            .iter()
            .position(|choice| *choice == current)
            .map_or(OPERATORS[0], |position| {
                OPERATORS[(position + 1) % OPERATORS.len()]
            });
        if let Some(value) = self.http_assertion_operator.get_mut(index) {
            *value = next.into();
        }
        self.mark_http_dirty(tx);
    }

    fn apply_http_transport_editor(
        &self,
        runtime: Option<&serde_yaml::Value>,
    ) -> std::result::Result<serde_yaml::Value, String> {
        let mut mapping = match runtime {
            Some(serde_yaml::Value::Mapping(mapping)) => mapping.clone(),
            _ => serde_yaml::Mapping::new(),
        };
        let mut transport = match mapping.get("transport") {
            Some(serde_yaml::Value::Mapping(mapping)) => mapping.clone(),
            _ => serde_yaml::Mapping::new(),
        };
        let timeout = self.http_transport_timeout_edit.text.trim();
        if timeout.is_empty() {
            transport.remove("timeoutMs");
        } else {
            let value = timeout
                .parse::<u64>()
                .map_err(|_| "timeout must be a positive integer".to_string())?;
            transport.insert("timeoutMs".into(), value.into());
        }
        let max_response = self.http_transport_max_response_edit.text.trim();
        if max_response.is_empty() {
            transport.remove("maxResponseBytes");
        } else {
            let value = max_response
                .parse::<f64>()
                .map_err(|_| "maximum response size must be numeric".to_string())?;
            if !(value >= 0.0 && value.is_finite()) {
                return Err("maximum response size must be positive".into());
            }
            transport.insert(
                "maxResponseBytes".into(),
                ((value * 1024.0 * 1024.0).round().min(u64::MAX as f64) as u64).into(),
            );
        }
        let max_redirects = self.http_transport_max_redirects_edit.text.trim();
        if max_redirects.is_empty() {
            transport.remove("maxRedirects");
        } else {
            let value = max_redirects
                .parse::<u64>()
                .map_err(|_| "maximum redirects must be a positive integer".to_string())?;
            if value > 100 {
                return Err("maximum redirects must be at most 100".into());
            }
            transport.insert("maxRedirects".into(), value.into());
        }
        match self.http_transport_follow_redirects {
            1 => transport.insert("followRedirects".into(), true.into()),
            2 => transport.insert("followRedirects".into(), false.into()),
            _ => transport.remove("followRedirects"),
        };
        match self.http_transport_skip_certificate_verification {
            1 => transport.insert("skipCertificateVerification".into(), true.into()),
            2 => transport.insert("skipCertificateVerification".into(), false.into()),
            _ => transport.remove("skipCertificateVerification"),
        };
        match self.http_transport_encode_url {
            1 => transport.insert("encodeUrl".into(), true.into()),
            2 => transport.insert("encodeUrl".into(), false.into()),
            _ => transport.remove("encodeUrl"),
        };
        match self.http_transport_follow_original_method {
            1 => transport.insert("followOriginalHttpMethod".into(), true.into()),
            2 => transport.insert("followOriginalHttpMethod".into(), false.into()),
            _ => transport.remove("followOriginalHttpMethod"),
        };
        match self.http_transport_follow_authorization_header {
            1 => transport.insert("followAuthorizationHeader".into(), true.into()),
            2 => transport.insert("followAuthorizationHeader".into(), false.into()),
            _ => transport.remove("followAuthorizationHeader"),
        };
        match self.http_transport_remove_referer_header {
            1 => transport.insert("removeRefererHeaderOnRedirect".into(), true.into()),
            2 => transport.insert("removeRefererHeaderOnRedirect".into(), false.into()),
            _ => transport.remove("removeRefererHeaderOnRedirect"),
        };
        if transport.is_empty() {
            mapping.remove("transport");
        } else {
            mapping.insert("transport".into(), serde_yaml::Value::Mapping(transport));
        }
        Ok(serde_yaml::Value::Mapping(mapping))
    }

    fn cycle_http_transport_option(value: &mut u8) {
        *value = (*value + 1) % 3;
    }

    fn save_http_current(&mut self) {
        let Some(id) = self.http_selected else {
            self.http_dirty = false;
            self.http_dirty_deadline = None;
            return;
        };
        let body_type = self.http_body_type.clone();
        let body_text = if body_type == "graphql" && !self.http_graphql_raw_invalid {
            self.compose_http_graphql_draft()
        } else {
            self.http_body_edit.text.clone()
        };
        let query = Self::collect_http_entries(
            &self.http_param_key_edits,
            &self.http_param_value_edits,
            &self.http_param_enabled,
        );
        let headers = Self::collect_http_entries(
            &self.http_header_key_edits,
            &self.http_header_value_edits,
            &self.http_header_enabled,
        );
        let (extractions, assertions) = match self.collect_http_runtime_rules() {
            Ok(rules) => rules,
            Err(message) => {
                self.status = format!("Runtime not saved: {message}");
                return;
            }
        };
        let current_runtime = self
            .http
            .request(id)
            .and_then(|request| request.runtime.clone());
        let runtime_with_transport =
            match self.apply_http_transport_editor(current_runtime.as_ref()) {
                Ok(runtime) => runtime,
                Err(message) => {
                    self.status = format!("Transport not saved: {message}");
                    return;
                }
            };
        let runtime_with_scripts = scripta_core::write_http_runtime_scripts(
            Some(&runtime_with_transport),
            &self.http_pre_script_edit.text,
            &self.http_post_script_edit.text,
        );
        let runtime = scripta_core::write_http_runtime_rules(
            Some(&runtime_with_scripts),
            &extractions,
            &assertions,
        );
        match self.http.update_request(
            id,
            HttpRequestPatch {
                name: Some(self.http_name_edit.text.trim().to_string()),
                url: Some(self.http_url_edit.text.trim().to_string()),
                query: Some(query),
                headers: Some(headers),
                form_data: Some(self.collect_http_form_entries()),
                auth: Some(HttpAuth {
                    kind: self.http_auth_kind.clone(),
                    token: (!self.http_auth_token_edit.text.is_empty())
                        .then(|| self.http_auth_token_edit.text.clone()),
                    username: (!self.http_auth_username_edit.text.is_empty())
                        .then(|| self.http_auth_username_edit.text.clone()),
                    password: (!self.http_auth_password_edit.text.is_empty())
                        .then(|| self.http_auth_password_edit.text.clone()),
                    key: (!self.http_auth_key_edit.text.is_empty())
                        .then(|| self.http_auth_key_edit.text.clone()),
                    value: (!self.http_auth_value_edit.text.is_empty())
                        .then(|| self.http_auth_value_edit.text.clone()),
                    location: (self.http_auth_kind == "apikey").then(|| {
                        if self.http_auth_location_query {
                            "query".into()
                        } else {
                            "header".into()
                        }
                    }),
                }),
                body_type: Some(body_type.clone()),
                body: Some(
                    if body_type == "none"
                        || body_type == "form-urlencoded"
                        || body_type == "multipart"
                    {
                        None
                    } else {
                        Some(body_text)
                    },
                ),
                runtime: Some(Some(runtime)),
                description: Some(self.http_description_edit.text.clone()),
                ..HttpRequestPatch::default()
            },
        ) {
            Ok(()) => {
                self.http_dirty = false;
                self.http_dirty_deadline = None;
                self.http_script_trusted = self
                    .http
                    .request(id)
                    .is_some_and(|request| self.http_scripts_are_trusted(request));
                self.status = "Request saved".into();
            }
            Err(error) => self.status = format!("Request save failed: {error}"),
        }
    }

    fn toggle_http_folder_open(&mut self, id: Id) {
        let Some(folder) = self
            .http
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        if let Err(error) = self.http.update_folder(
            id,
            scripta_core::HttpFolderPatch {
                is_open: Some(u8::from(folder.is_open == 0)),
                ..scripta_core::HttpFolderPatch::default()
            },
        ) {
            self.status = format!("Collection update failed: {error}");
        }
    }

    fn duplicate_http_request(&mut self, id: Id) {
        match self.http.duplicate_request(id) {
            Ok(copy) => {
                self.select_http_request(copy);
                self.status = "Request duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate failed: {error}"),
        }
    }

    fn delete_http_folder(&mut self, id: Id) {
        match self.http.delete_folder(id) {
            Ok(()) => {
                if self.http_selected_folder == Some(id) {
                    self.http_selected_folder = None;
                }
                self.ensure_http_selection();
                self.status = "Collection deleted; requests moved to trash".into();
            }
            Err(error) => self.status = format!("Delete collection failed: {error}"),
        }
    }

    fn reveal_http_request_in_file_manager(&mut self, id: Id) {
        let Some(request) = self.http.request(id) else {
            return;
        };
        let path = self.http.http_root().join(&request.path);
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open")
                .arg(path.parent().unwrap_or(path.as_path()))
                .status()
        };
        if result.is_err() {
            self.status = "Could not open file manager".into();
        }
    }

    fn move_http_request_to_folder(&mut self, id: Id, folder_id: Option<Id>) {
        if let Err(error) = self.http.update_request(
            id,
            scripta_core::HttpRequestPatch {
                folder_id: Some(folder_id),
                ..scripta_core::HttpRequestPatch::default()
            },
        ) {
            self.status = format!("Move request failed: {error}");
        }
    }

    fn new_http_request(&mut self) {
        match self
            .http
            .create_request("New request", self.http_selected_folder)
        {
            Ok(id) => {
                self.select_http_request(id);
                self.status = "Request created".into();
            }
            Err(error) => self.status = format!("Create request failed: {error}"),
        }
    }

    fn new_http_request_with_url(&mut self, url: String) {
        match self
            .http
            .create_request("New request", self.http_selected_folder)
        {
            Ok(id) => {
                let result = self.http.update_request(
                    id,
                    HttpRequestPatch {
                        url: Some(url.clone()),
                        ..HttpRequestPatch::default()
                    },
                );
                match result {
                    Ok(()) => {
                        self.select_http_request(id);
                        self.status = "Request created from URL".into();
                    }
                    Err(error) => self.status = format!("Create request failed: {error}"),
                }
            }
            Err(error) => self.status = format!("Create request failed: {error}"),
        }
    }

    fn new_http_websocket_request(&mut self) {
        match self
            .http
            .create_request("New WebSocket", self.http_selected_folder)
        {
            Ok(id) => {
                let result = self.http.update_request(
                    id,
                    HttpRequestPatch {
                        method: Some("GET".into()),
                        protocol: Some(Some("websocket".into())),
                        url: Some("ws://".into()),
                        ..HttpRequestPatch::default()
                    },
                );
                match result {
                    Ok(()) => {
                        self.select_http_request(id);
                        self.status = "WebSocket request created".into();
                    }
                    Err(error) => self.status = format!("Create WebSocket failed: {error}"),
                }
            }
            Err(error) => self.status = format!("Create WebSocket failed: {error}"),
        }
    }

    fn cycle_http_method(&mut self) {
        const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
        let Some(request) = self.selected_http_request().cloned() else {
            return;
        };
        let (method, protocol) = if request.protocol.as_deref() == Some("websocket") {
            ("GET".to_string(), None)
        } else {
            let index = METHODS
                .iter()
                .position(|method| *method == request.method)
                .unwrap_or(0);
            if index + 1 == METHODS.len() {
                ("GET".to_string(), Some("websocket".to_string()))
            } else {
                (METHODS[index + 1].to_string(), None)
            }
        };
        if let Err(error) = self.http.update_request(
            request.id,
            HttpRequestPatch {
                method: Some(method),
                protocol: Some(protocol),
                ..HttpRequestPatch::default()
            },
        ) {
            self.status = format!("Method update failed: {error}");
        }
    }

    fn toggle_http_favorite(&mut self, id: Id) {
        let Some(request) = self.http.request(id).cloned() else {
            return;
        };
        if let Err(error) = self.http.update_request(
            id,
            HttpRequestPatch {
                is_favorites: Some(u8::from(request.is_favorites == 0)),
                ..HttpRequestPatch::default()
            },
        ) {
            self.status = format!("Favorite failed: {error}");
        }
    }

    fn trash_or_restore_http_request(&mut self, id: Id, trash: bool) {
        if let Err(error) = self.http.update_request(
            id,
            HttpRequestPatch {
                is_deleted: Some(u8::from(trash)),
                ..HttpRequestPatch::default()
            },
        ) {
            self.status = format!("Request move failed: {error}");
        } else {
            self.ensure_http_selection();
        }
    }

    fn http_preview_source(&self) -> Option<(HttpRequest, BTreeMap<String, String>)> {
        let id = self.http_selected?;
        let request = self.http.request(id)?.clone();
        let collection = self.http.resolve_collection(request.folder_id).ok()?;
        let collection_config = collection
            .as_ref()
            .and_then(|collection| collection.config.clone());
        let collection_variables =
            scripta_core::http_collection_variables(collection_config.as_ref());
        let mut effective = request;
        scripta_core::apply_http_collection(&mut effective, collection_config.as_ref());
        let mut variables = collection_variables;
        variables.extend(self.active_http_execution_variables());
        Some((effective, variables))
    }

    fn active_http_execution_variables(&self) -> BTreeMap<String, String> {
        let active = self.http.active_environment_id().and_then(|id| {
            self.http
                .environments()
                .iter()
                .find(|environment| environment.id == id)
        });
        let mut variables = active
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if let Some(environment) = active {
            for key in &environment.secret_keys {
                if let Some(value) = self.read_http_secret(key) {
                    variables.insert(key.clone(), value);
                }
            }
        }
        variables.extend(self.http.session_variables().clone());
        variables
    }

    fn active_http_secret_values(&self) -> Vec<String> {
        let mut values = self
            .http
            .active_environment_id()
            .and_then(|id| {
                self.http
                    .environments()
                    .iter()
                    .find(|environment| environment.id == id)
            })
            .map(|environment| {
                environment
                    .secret_keys
                    .iter()
                    .filter_map(|key| self.read_http_secret(key))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        values.extend(self.http.session_variables().values().cloned());
        values.retain(|value| !value.is_empty());
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        values
    }

    fn active_http_preview_variables(&self) -> BTreeMap<String, String> {
        let active = self.http.active_environment_id().and_then(|id| {
            self.http
                .environments()
                .iter()
                .find(|environment| environment.id == id)
        });
        let mut variables = active
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if let Some(environment) = active {
            for key in &environment.secret_keys {
                variables.insert(key.clone(), "••••••".into());
            }
        }
        for key in self.http.session_variables().keys() {
            variables.insert(key.clone(), "••••••".into());
        }
        variables
    }

    fn redact_http_text(text: &mut String, secrets: &[String]) {
        for secret in secrets {
            if !secret.is_empty() && text.contains(secret) {
                *text = text.replace(secret, "••••••");
            }
        }
    }

    fn redact_http_request_snapshot(
        request: &mut HttpRequest,
        final_url: &mut String,
        secrets: &[String],
    ) {
        Self::redact_http_text(&mut request.url, secrets);
        Self::redact_http_text(final_url, secrets);
        for entry in request.headers.iter_mut().chain(request.query.iter_mut()) {
            Self::redact_http_text(&mut entry.key, secrets);
            Self::redact_http_text(&mut entry.value, secrets);
        }
        if let Some(body) = &mut request.body {
            Self::redact_http_text(body, secrets);
        }
        for entry in &mut request.form_data {
            Self::redact_http_text(&mut entry.key, secrets);
            Self::redact_http_text(&mut entry.value, secrets);
        }
        for value in [
            request.auth.token.as_mut(),
            request.auth.username.as_mut(),
            request.auth.password.as_mut(),
            request.auth.key.as_mut(),
            request.auth.value.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            Self::redact_http_text(value, secrets);
        }
    }

    fn redact_http_response_snapshot(response: &mut HttpResponseSnapshot, secrets: &[String]) {
        for header in &mut response.headers {
            Self::redact_http_text(&mut header.key, secrets);
            Self::redact_http_text(&mut header.value, secrets);
        }
        Self::redact_http_text(&mut response.body, secrets);
    }

    fn close_http_websocket(&mut self) {
        if let Some(connection) = self.http_ws_connection.take() {
            connection.disconnect();
        }
        self.http_ws_request_id = None;
        self.http_ws_environment_key = None;
        self.http_ws_state = "closed".into();
    }

    fn http_websocket_materialize(
        &self,
    ) -> std::result::Result<
        (
            HttpRequest,
            BTreeMap<String, String>,
            BTreeMap<String, String>,
        ),
        String,
    > {
        let Some(id) = self.http_selected else {
            return Err("Select a WebSocket request".into());
        };
        let Some(request) = self.http.request(id).cloned() else {
            return Err("Select a WebSocket request".into());
        };
        let collection = self
            .http
            .resolve_collection(request.folder_id)
            .map_err(|error| format!("Collection resolution failed: {error}"))?;
        let collection_config = collection
            .as_ref()
            .and_then(|collection| collection.config.clone());
        let collection_variables =
            scripta_core::http_collection_variables(collection_config.as_ref());
        let mut effective_request = request;
        scripta_core::apply_http_collection(&mut effective_request, collection_config.as_ref());
        let mut variables = collection_variables.clone();
        variables.extend(self.active_http_execution_variables());
        Ok((effective_request, variables, collection_variables))
    }

    fn toggle_http_websocket(&mut self) {
        let Some(id) = self.http_selected else {
            return;
        };
        if self.http_ws_request_id == Some(id)
            && matches!(
                self.http_ws_state.as_str(),
                "connecting" | "open" | "closing"
            )
        {
            self.close_http_websocket();
            self.status = "WebSocket disconnected".into();
            return;
        }
        self.close_http_websocket();
        if self.http_dirty {
            self.save_http_current();
        }
        let Ok((request, variables, _)) = self.http_websocket_materialize() else {
            self.status = "Select a WebSocket request".into();
            return;
        };
        match scripta_core::build_http_websocket_connect_input(&request, &variables) {
            Ok((url, headers)) => {
                self.http_ws_connection = Some(scripta_core::connect_http_websocket_with_headers(
                    url, headers,
                ));
                self.http_ws_request_id = Some(id);
                self.http_ws_environment_key =
                    Some(format!("{:?}", self.http.active_environment_id()));
                self.http_editor_tab = HttpEditorTab::Message;
                self.http_ws_state = "connecting".into();
                self.http_ws_close_code = None;
                self.http_ws_error = None;
                self.http_ws_messages.clear();
                self.http_ws_dropped = 0;
                self.http_response_tab = HttpResponseTab::Response;
                self.status = "Connecting WebSocket…".into();
            }
            Err(error) => {
                self.http_ws_state = "error".into();
                self.http_ws_error = Some(error.clone());
                self.status = format!("WebSocket invalid: {error}");
            }
        }
    }

    fn append_http_console_entry(
        &mut self,
        level: impl Into<String>,
        kind: impl Into<String>,
        message: impl Into<String>,
        details: impl Into<String>,
        status: Option<u16>,
        duration_ms: Option<u64>,
    ) {
        let id = self.http_console_next_id;
        self.http_console_next_id += 1;
        self.http_console_entries.push(HttpConsoleEntry {
            id,
            level: level.into(),
            kind: kind.into(),
            message: message.into(),
            details: details.into(),
            status,
            duration_ms,
        });
        if self.http_console_entries.len() > 200 {
            let excess = self.http_console_entries.len() - 200;
            self.http_console_entries.drain(0..excess);
        }
    }

    fn record_http_console_execution(
        &mut self,
        request: &HttpRequest,
        response: &HttpResponseSnapshot,
        final_url: &str,
        duration_ms: u64,
        script_runs: &[(String, http_scripts::HttpScriptExecution)],
    ) {
        if !final_url.is_empty() || response.status.is_some() || response.error.is_some() {
            let failed =
                response.error.is_some() || response.status.is_none_or(|status| status >= 400);
            self.append_http_console_entry(
                if failed { "error" } else { "info" },
                "network",
                format!("{} {}", request.method, final_url),
                format!(
                    "status: {}
error: {}",
                    response.status.unwrap_or(0),
                    response.error.as_deref().unwrap_or("none")
                ),
                response.status,
                Some(duration_ms),
            );
        }
        for (phase, execution) in script_runs {
            for log in &execution.logs {
                let level = if log.to_lowercase().starts_with("error") {
                    "error"
                } else if log.to_lowercase().starts_with("warn") {
                    "warn"
                } else {
                    "log"
                };
                self.append_http_console_entry(
                    level,
                    "script",
                    format!("{phase}: {log}"),
                    format!(
                        "phase: {phase}
log: {log}"
                    ),
                    None,
                    None,
                );
            }
        }
    }

    fn start_http_terminal(&mut self) {
        if self.http_terminal.is_some() {
            return;
        }
        let pty_system = portable_pty::native_pty_system();
        let size = portable_pty::PtySize {
            rows: 30,
            cols: 110,
            pixel_width: 0,
            pixel_height: 0,
        };
        let result = (|| {
            let pair = pty_system.openpty(size)?;
            let mut command = portable_pty::CommandBuilder::new_default_prog();
            command.cwd(&self.root);
            let child = pair.slave.spawn_command(command)?;
            let mut reader = pair.master.try_clone_reader()?;
            let writer = pair.master.take_writer()?;
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut buffer = [0_u8; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            if sender.send(buffer[..read].to_vec()).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
            Ok::<_, anyhow::Error>(HttpTerminalSession {
                _master: pair.master,
                child,
                writer,
                receiver,
                parser: vt100::Parser::new(
                    core::num::NonZeroU16::new(30).expect("terminal rows"),
                    core::num::NonZeroU16::new(110).expect("terminal columns"),
                    0,
                ),
            })
        })();
        match result {
            Ok(session) => {
                self.http_terminal = Some(session);
                self.status = "Terminal started".into();
            }
            Err(error) => self.status = format!("Terminal failed: {error}"),
        }
    }

    fn submit_http_terminal_command(&mut self) {
        self.start_http_terminal();
        let command = self.http_terminal_input.text.clone();
        self.http_terminal_input.replace_text("");
        if command.trim().is_empty() {
            return;
        }
        if let Some(session) = &mut self.http_terminal {
            if session
                .writer
                .write_all(command.as_bytes())
                .and_then(|()| session.writer.write_all(b"\r"))
                .and_then(|()| session.writer.flush())
                .is_err()
            {
                self.status = "Terminal write failed".into();
            }
        }
    }

    fn interrupt_http_terminal(&mut self) {
        if let Some(session) = &mut self.http_terminal {
            let _ = session.writer.write_all(b"");
            let _ = session.writer.flush();
        }
    }

    fn restart_http_terminal(&mut self) {
        if let Some(session) = &mut self.http_terminal {
            let _ = session.child.kill();
        }
        self.http_terminal = None;
        self.start_http_terminal();
    }

    fn poll_http_terminal(&mut self) -> bool {
        let mut received = false;
        if let Some(session) = &mut self.http_terminal {
            loop {
                match session.receiver.try_recv() {
                    Ok(bytes) => {
                        session.parser.process(&bytes);
                        received = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        }
        received
    }

    fn open_http_cookie_dialog(&mut self) {
        self.http_cookie_dialog_open = true;
        self.http_cookie_query.replace_text("");
        self.http_cookie_edit_index = None;
        self.http_cookie_error = None;
    }

    fn add_http_cookie(&mut self) {
        let scope = self.root.to_string_lossy().into_owned();
        let domain = self
            .selected_http_request()
            .and_then(|request| request.url.parse::<url::Url>().ok())
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        let records = scripta_core::list_http_cookie_records(&scope);
        let mut index = 1;
        loop {
            let name = format!("Cookie_{index}");
            let exists = records.iter().any(|record| {
                record
                    .cookie
                    .split_once('=')
                    .is_some_and(|(key, _)| key.trim() == name)
            });
            if !exists {
                break;
            }
            index += 1;
        }
        let raw = format!("Cookie_{index}=value; Path=/;");
        if scripta_core::save_http_cookie_record(&scope, &domain, &raw, None) {
            let records = scripta_core::list_http_cookie_records(&scope);
            self.http_cookie_edit_index = records.iter().position(|record| record.cookie == raw);
            self.populate_http_cookie_editor(&raw, &domain);
            self.http_cookie_error = None;
            self.status = "Cookie added".into();
        } else {
            self.http_cookie_error = Some("Could not add cookie".into());
        }
    }

    fn populate_http_cookie_editor(&mut self, raw: &str, domain: &str) {
        self.http_cookie_raw_edit.replace_text(raw.to_string());
        self.http_cookie_raw_mode = false;
        if let Ok(fields) = scripta_core::parse_http_cookie_fields(raw, domain) {
            self.http_cookie_name_edit.replace_text(fields.name);
            self.http_cookie_value_edit.replace_text(fields.value);
            self.http_cookie_domain_edit.replace_text(fields.domain);
            self.http_cookie_path_edit.replace_text(fields.path);
            self.http_cookie_expires_edit.replace_text(fields.expires);
            self.http_cookie_max_age = fields.max_age;
            self.http_cookie_secure = fields.secure;
            self.http_cookie_http_only = fields.http_only;
            self.http_cookie_host_only = fields.host_only;
            self.http_cookie_extra = fields.extra;
        } else {
            self.http_cookie_name_edit.replace_text("");
            self.http_cookie_value_edit.replace_text("");
            self.http_cookie_domain_edit
                .replace_text(domain.to_string());
            self.http_cookie_path_edit.replace_text("/");
            self.http_cookie_expires_edit.replace_text("");
            self.http_cookie_max_age.clear();
            self.http_cookie_secure = false;
            self.http_cookie_http_only = false;
            self.http_cookie_host_only = true;
            self.http_cookie_extra.clear();
        }
    }

    fn http_cookie_fields_from_editor(&self) -> scripta_core::HttpCookieFields {
        scripta_core::HttpCookieFields {
            name: self.http_cookie_name_edit.text.clone(),
            value: self.http_cookie_value_edit.text.clone(),
            domain: self.http_cookie_domain_edit.text.clone(),
            path: self.http_cookie_path_edit.text.clone(),
            expires: self.http_cookie_expires_edit.text.clone(),
            max_age: self.http_cookie_max_age.clone(),
            secure: self.http_cookie_secure,
            http_only: self.http_cookie_http_only,
            host_only: self.http_cookie_host_only,
            extra: self.http_cookie_extra.clone(),
        }
    }

    fn set_http_cookie_raw_mode(&mut self, raw_mode: bool) {
        if self.http_cookie_raw_mode == raw_mode {
            return;
        }
        if raw_mode {
            let fields = self.http_cookie_fields_from_editor();
            match scripta_core::serialize_http_cookie_fields(&fields) {
                Ok(raw) => {
                    self.http_cookie_raw_edit.replace_text(raw);
                    self.http_cookie_raw_mode = true;
                    self.http_cookie_error = None;
                }
                Err(_) => self.http_cookie_error = Some("Invalid structured cookie fields".into()),
            }
        } else {
            let fallback = self.http_cookie_domain_edit.text.clone();
            match scripta_core::parse_http_cookie_fields(&self.http_cookie_raw_edit.text, &fallback)
            {
                Ok(fields) => {
                    let raw = self.http_cookie_raw_edit.text.clone();
                    let domain = fields.domain.clone();
                    self.populate_http_cookie_editor(&raw, &domain);
                    self.http_cookie_error = None;
                }
                Err(_) => self.http_cookie_error = Some("Invalid raw cookie".into()),
            }
        }
    }

    fn edit_http_cookie(&mut self, index: usize) {
        let scope = self.root.to_string_lossy().into_owned();
        if let Some(record) = scripta_core::list_http_cookie_records(&scope).get(index) {
            self.http_cookie_edit_index = Some(index);
            let (_, _, domain, _, _, _, _) = cookie_display_fields(record);
            self.populate_http_cookie_editor(&record.cookie, &domain);
            self.http_cookie_error = None;
        }
    }

    fn save_http_cookie_edit(&mut self) {
        let Some(index) = self.http_cookie_edit_index else {
            return;
        };
        let scope = self.root.to_string_lossy().into_owned();
        let records = scripta_core::list_http_cookie_records(&scope);
        let Some(record) = records.get(index) else {
            self.http_cookie_error = Some("Cookie no longer exists".into());
            return;
        };
        let original_domain = record
            .url
            .parse::<url::Url>()
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        let (raw, domain) = if self.http_cookie_raw_mode {
            let raw = self.http_cookie_raw_edit.text.clone();
            let raw_domain = raw.split(';').skip(1).find_map(|attribute| {
                let (key, value) = attribute.split_once('=')?;
                key.trim()
                    .eq_ignore_ascii_case("domain")
                    .then(|| value.trim().to_string())
            });
            (raw, raw_domain.unwrap_or(original_domain))
        } else {
            let mut fields = self.http_cookie_fields_from_editor();
            if !fields.expires.trim().is_empty() {
                fields.max_age.clear();
            }
            let domain = fields.domain.clone();
            match scripta_core::serialize_http_cookie_fields(&fields) {
                Ok(raw) => (raw, domain),
                Err(_) => {
                    self.http_cookie_error = Some("Invalid cookie fields".into());
                    return;
                }
            }
        };
        if scripta_core::save_http_cookie_record(&scope, &domain, &raw, Some(index)) {
            self.http_cookie_edit_index = None;
            self.http_cookie_error = None;
            self.status = "Cookie saved".into();
        } else {
            self.http_cookie_error = Some("Invalid cookie string".into());
        }
    }

    fn delete_http_cookie(&mut self, index: usize) {
        let scope = self.root.to_string_lossy().into_owned();
        if scripta_core::delete_http_cookie_record(&scope, index) {
            if self.http_cookie_edit_index == Some(index) {
                self.http_cookie_edit_index = None;
            }
            self.status = "Cookie deleted".into();
        } else {
            self.http_cookie_error = Some("Cookie was not found".into());
        }
    }

    fn clear_http_cookie_dialog(&mut self) {
        let scope = self.root.to_string_lossy().into_owned();
        if scripta_core::clear_http_cookies(&scope) {
            self.http_cookie_edit_index = None;
            self.status = "Cookies cleared".into();
        }
    }

    fn open_command_palette(&mut self, tx: &mut Tx) {
        self.command_palette_open = true;
        self.command_palette_query.replace_text("");
        self.command_palette_index = 0;
        self.command_palette_focus_pending = true;
        tx.focus("command-palette-search", true);
    }

    fn close_command_palette(&mut self) {
        self.command_palette_open = false;
        self.command_palette_focus_pending = false;
    }

    fn command_palette_result_for_target(
        &self,
        target: &CommandPaletteTarget,
    ) -> Option<CommandPaletteResult> {
        match target {
            CommandPaletteTarget::Space(space) => {
                let name = match space {
                    Space::Code => "Code snippets",
                    Space::Notes => "Notes",
                    Space::Http => "HTTP client",
                    Space::Math => "Math",
                    Space::Drawings => "Drawings",
                    Space::Tools => "Tools",
                    Space::Settings => "Settings",
                };
                Some(CommandPaletteResult {
                    title: format!("Go to {name}"),
                    subtitle: "Spaces".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Snippet(id) => {
                self.vault.snippet(*id).map(|snippet| CommandPaletteResult {
                    title: snippet.name.clone(),
                    subtitle: snippet
                        .fragments
                        .first()
                        .map_or("Snippets".into(), |fragment| fragment.language.clone()),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Note(id) => {
                self.notes.note(*id).map(|note| CommandPaletteResult {
                    title: note.name.clone(),
                    subtitle: "Notes".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::HttpRequest(id) => {
                self.http.request(*id).map(|request| CommandPaletteResult {
                    title: request.name.clone(),
                    subtitle: format!("{} · HTTP client", request.method),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Drawing(id) => self
                .drawing_items
                .iter()
                .find(|drawing| drawing.id == *id)
                .map(|drawing| CommandPaletteResult {
                    title: drawing.name.clone(),
                    subtitle: "Drawings".into(),
                    target: target.clone(),
                }),
            CommandPaletteTarget::Tool(index) => {
                DEV_TOOLS.get(*index).map(|name| CommandPaletteResult {
                    title: (*name).to_string(),
                    subtitle: "Tools".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::NewSnippet => Some(CommandPaletteResult {
                title: "New snippet".into(),
                subtitle: "Create a snippet".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewNote => Some(CommandPaletteResult {
                title: "New note".into(),
                subtitle: "Create a note".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequest => Some(CommandPaletteResult {
                title: "New HTTP request".into(),
                subtitle: "Create an HTTP request".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewSnippetWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create snippet \"{title}\""),
                subtitle: "Create in Code".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewNoteWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create note \"{title}\""),
                subtitle: "Create in Notes".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequestWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create HTTP request \"{title}\""),
                subtitle: "Create in HTTP".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequestWithUrl(url) => Some(CommandPaletteResult {
                title: format!("Create HTTP request for {url}"),
                subtitle: "Create in HTTP with this URL".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpCollection => Some(CommandPaletteResult {
                title: "New HTTP collection".into(),
                subtitle: "Create a collection for requests and folders".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpWebSocket => Some(CommandPaletteResult {
                title: "New HTTP WebSocket".into(),
                subtitle: "Create a WebSocket request".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpSettings => Some(CommandPaletteResult {
                title: "Open HTTP settings".into(),
                subtitle: "HTTP transport preferences".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpEnvironments => Some(CommandPaletteResult {
                title: "Open HTTP environments".into(),
                subtitle: "Environment variables".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpConsole => Some(CommandPaletteResult {
                title: "Open HTTP console".into(),
                subtitle: "Network and script logs".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpTerminal => Some(CommandPaletteResult {
                title: "Open HTTP terminal".into(),
                subtitle: "Integrated shell".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpCookies => Some(CommandPaletteResult {
                title: "Open HTTP cookies".into(),
                subtitle: "Cookie jar".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportPostman => Some(CommandPaletteResult {
                title: "Import Postman collection".into(),
                subtitle: "Import a Postman v2.1 collection file".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportOpenApi => Some(CommandPaletteResult {
                title: "Import OpenAPI collection".into(),
                subtitle: "Import an OpenAPI JSON or YAML document".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportBruno => Some(CommandPaletteResult {
                title: "Import Bruno collection".into(),
                subtitle: "Import a bundled Bruno/OpenCollection file".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportVSCodeSnippets => Some(CommandPaletteResult {
                title: "Import VS Code snippets".into(),
                subtitle: "Import .json or .code-snippets files".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportRaycastSnippets => Some(CommandPaletteResult {
                title: "Import Raycast snippets".into(),
                subtitle: "Import a Raycast snippet export".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportSnippetsLab => Some(CommandPaletteResult {
                title: "Import SnippetsLab snippets".into(),
                subtitle: "Import a SnippetsLab JSON export".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportGitHubGist => Some(CommandPaletteResult {
                title: "Import GitHub Gist".into(),
                subtitle: "Import a public Gist by URL".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewMathSheet => Some(CommandPaletteResult {
                title: "New math sheet".into(),
                subtitle: "Create a math notebook sheet".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewDrawing => Some(CommandPaletteResult {
                title: "New drawing".into(),
                subtitle: "Create a drawing".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::Preferences => Some(CommandPaletteResult {
                title: "Open preferences".into(),
                subtitle: "Application settings".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutAllPanels => Some(CommandPaletteResult {
                title: "Layout: all panels".into(),
                subtitle: "Show sidebar, list, and editor".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutListEditor => Some(CommandPaletteResult {
                title: "Layout: list + editor".into(),
                subtitle: "Hide the primary sidebar".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutEditorOnly => Some(CommandPaletteResult {
                title: "Layout: editor only".into(),
                subtitle: "Hide sidebar and list panels".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ToggleCompactList => Some(CommandPaletteResult {
                title: if self.preferences.preferences().compact_list_mode {
                    "Disable compact list".into()
                } else {
                    "Enable compact list".into()
                },
                subtitle: "Toggle single-line snippet and note rows".into(),
                target: target.clone(),
            }),
        }
    }

    fn command_palette_results(&self) -> Vec<CommandPaletteResult> {
        let display_query = self.command_palette_query.text.trim().to_string();
        let raw_query = display_query.to_lowercase();
        let command_mode = raw_query.starts_with('>');
        let display_modeless = if command_mode {
            display_query.trim_start_matches('>').trim().to_string()
        } else {
            display_query.clone()
        };
        let modeless_query = if command_mode {
            raw_query.trim_start_matches('>').trim().to_string()
        } else {
            raw_query.clone()
        };
        let mut scope_space = None;
        let mut scoped_query = modeless_query.clone();
        let mut display_scoped_query = display_modeless.clone();
        if !command_mode {
            let mut words = modeless_query.split_whitespace();
            if let Some(first) = words.next()
                && first.starts_with('@')
                && first.len() > 1
            {
                let token = &first[1..];
                scope_space = match token {
                    "code" | "snippets" => Some(Space::Code),
                    "notes" => Some(Space::Notes),
                    "http" => Some(Space::Http),
                    _ => None,
                };
                if scope_space.is_some() {
                    scoped_query = words.collect::<Vec<_>>().join(" ");
                    let mut display_words = display_modeless.split_whitespace();
                    display_words.next();
                    display_scoped_query = display_words.collect::<Vec<_>>().join(" ");
                }
            }
        }
        let mut tag_filter = None;
        let mut folder_filter = None;
        let mut display_filter_query = display_scoped_query.clone();
        let query = if scope_space.is_some() {
            let tag_options = self
                .vault
                .tags()
                .iter()
                .map(|tag| (Space::Code, tag.id, tag.name.to_lowercase()))
                .chain(
                    self.notes
                        .tags()
                        .iter()
                        .map(|tag| (Space::Notes, tag.id, tag.name.to_lowercase())),
                )
                .collect::<Vec<_>>();
            let mut folder_options = self
                .vault
                .folders()
                .iter()
                .map(|folder| {
                    (
                        Space::Code,
                        folder.id,
                        folder.name.to_lowercase(),
                        folder.path.display().to_string().to_lowercase(),
                    )
                })
                .chain(self.notes.folders().iter().map(|folder| {
                    (
                        Space::Notes,
                        folder.id,
                        folder.name.to_lowercase(),
                        folder.path.display().to_string().to_lowercase(),
                    )
                }))
                .collect::<Vec<_>>();
            folder_options.extend(self.http.folders().iter().map(|folder| {
                (
                    Space::Http,
                    folder.id,
                    folder.name.to_lowercase(),
                    http_palette_folder_path(self.http.folders(), folder).to_lowercase(),
                )
            }));
            let mut query_words = Vec::new();
            let mut display_words_kept = Vec::new();
            let display_words = display_scoped_query.split_whitespace().collect::<Vec<_>>();
            for (word_index, word) in scoped_query.split_whitespace().enumerate() {
                let display_word = display_words.get(word_index).copied().unwrap_or(word);
                if word.starts_with('#') && word.len() > 1 {
                    let token = &word[1..];
                    if let Some((space, id, _)) = tag_options
                        .iter()
                        .find(|(space, _, name)| Some(*space) == scope_space && name == token)
                    {
                        tag_filter = Some((*space, *id));
                        continue;
                    }
                }
                if word.starts_with('/') && word.len() > 1 {
                    let token = &word[1..];
                    if let Some((space, id, _, _)) =
                        folder_options.iter().find(|(space, _, name, path)| {
                            Some(*space) == scope_space && (name == token || path == token)
                        })
                    {
                        folder_filter = Some((*space, *id));
                        continue;
                    }
                }
                query_words.push(word);
                display_words_kept.push(display_word);
            }
            display_filter_query = display_words_kept.join(" ");
            query_words.join(" ")
        } else {
            scoped_query
        };
        let score = |text: &str| -> Option<usize> {
            if query.is_empty() {
                return Some(100);
            }
            let text = text.to_lowercase();
            if text == query {
                return Some(0);
            }
            if text.starts_with(&query) {
                return Some(2 + text.len().saturating_sub(query.len()));
            }
            if let Some(index) = text.find(&query) {
                return Some(10 + index);
            }
            let mut chars = text.chars();
            if query
                .chars()
                .all(|needle| chars.any(|candidate| candidate == needle))
            {
                return Some(80 + text.len());
            }
            None
        };
        let mut scored = Vec::new();
        let push = |result: CommandPaletteResult,
                    scored: &mut Vec<(usize, CommandPaletteResult)>| {
            let best = [
                score(&result.title),
                score(&result.subtitle).map(|score| score + 20),
                score(&format!("{} {}", result.title, result.subtitle)),
            ]
            .into_iter()
            .flatten()
            .min();
            if let Some(score) = best {
                let usage = self
                    .command_palette_usage
                    .get(&command_palette_target_key(&result.target))
                    .copied()
                    .unwrap_or(0);
                scored.push((score.saturating_sub((usage.min(25) * 3) as usize), result));
            }
        };

        if query.is_empty() && !command_mode {
            for (index, target) in self.command_palette_recent.iter().enumerate() {
                if let Some(result) = self.command_palette_result_for_target(target) {
                    scored.push((index, result));
                }
            }
        }

        for target in [
            CommandPaletteTarget::NewSnippet,
            CommandPaletteTarget::NewNote,
            CommandPaletteTarget::NewHttpRequest,
            CommandPaletteTarget::NewHttpCollection,
            CommandPaletteTarget::NewHttpWebSocket,
            CommandPaletteTarget::OpenHttpSettings,
            CommandPaletteTarget::OpenHttpEnvironments,
            CommandPaletteTarget::OpenHttpConsole,
            CommandPaletteTarget::OpenHttpTerminal,
            CommandPaletteTarget::OpenHttpCookies,
            CommandPaletteTarget::ImportPostman,
            CommandPaletteTarget::ImportOpenApi,
            CommandPaletteTarget::ImportBruno,
            CommandPaletteTarget::ImportVSCodeSnippets,
            CommandPaletteTarget::ImportRaycastSnippets,
            CommandPaletteTarget::ImportSnippetsLab,
            CommandPaletteTarget::ImportGitHubGist,
            CommandPaletteTarget::NewMathSheet,
            CommandPaletteTarget::NewDrawing,
            CommandPaletteTarget::Preferences,
            CommandPaletteTarget::LayoutAllPanels,
            CommandPaletteTarget::LayoutListEditor,
            CommandPaletteTarget::LayoutEditorOnly,
            CommandPaletteTarget::ToggleCompactList,
        ] {
            if let Some(result) = self.command_palette_result_for_target(&target) {
                push(result, &mut scored);
            }
        }
        for space in if command_mode || scope_space.is_some() {
            [].as_slice()
        } else {
            [
                Space::Code,
                Space::Notes,
                Space::Http,
                Space::Math,
                Space::Drawings,
                Space::Tools,
            ]
            .as_slice()
        } {
            if let Some(result) =
                self.command_palette_result_for_target(&CommandPaletteTarget::Space(*space))
            {
                push(result, &mut scored);
            }
        }
        for snippet in self.vault.snippets().iter().filter(|snippet| {
            snippet.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Code)
                && tag_filter
                    .is_none_or(|(space, id)| space != Space::Code || snippet.tags.contains(&id))
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Code || snippet.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: snippet.name.clone(),
                    subtitle: snippet
                        .fragments
                        .first()
                        .map_or("Snippets".into(), |fragment| fragment.language.clone()),
                    target: CommandPaletteTarget::Snippet(snippet.id),
                },
                &mut scored,
            );
        }
        for note in self.notes.notes().iter().filter(|note| {
            note.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Notes)
                && tag_filter
                    .is_none_or(|(space, id)| space != Space::Notes || note.tags.contains(&id))
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Notes || note.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: note.name.clone(),
                    subtitle: "Notes".into(),
                    target: CommandPaletteTarget::Note(note.id),
                },
                &mut scored,
            );
        }
        for request in self.http.requests().iter().filter(|request| {
            request.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Http)
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Http || request.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: request.name.clone(),
                    subtitle: format!("{} · {}", request.method, request.url),
                    target: CommandPaletteTarget::HttpRequest(request.id),
                },
                &mut scored,
            );
        }
        for drawing in &self.drawing_items {
            if command_mode || scope_space.is_some() {
                break;
            }
            push(
                CommandPaletteResult {
                    title: drawing.name.clone(),
                    subtitle: "Drawings".into(),
                    target: CommandPaletteTarget::Drawing(drawing.id.clone()),
                },
                &mut scored,
            );
        }
        for (index, name) in DEV_TOOLS.iter().enumerate() {
            if command_mode || scope_space.is_some() {
                break;
            }
            push(
                CommandPaletteResult {
                    title: (*name).to_string(),
                    subtitle: "Tools".into(),
                    target: CommandPaletteTarget::Tool(index),
                },
                &mut scored,
            );
        }
        if !command_mode && !query.is_empty() {
            let title_query = display_filter_query.chars().take(80).collect::<String>();
            let is_url = !title_query.chars().any(char::is_whitespace)
                && (title_query.to_lowercase().starts_with("http://")
                    || title_query.to_lowercase().starts_with("https://"))
                && url::Url::parse(&title_query)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned))
                    .is_some();
            let create_http = is_url
                .then(|| {
                    (
                        "Create HTTP request from URL".to_string(),
                        "Create in HTTP".to_string(),
                        CommandPaletteTarget::NewHttpRequestWithUrl(title_query.clone()),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        format!("Create HTTP request \"{title_query}\""),
                        "Create in HTTP".to_string(),
                        CommandPaletteTarget::NewHttpRequestWithTitle(title_query.clone()),
                    )
                });
            let create_snippet = (
                format!("Create snippet \"{title_query}\""),
                "Create in Code".to_string(),
                CommandPaletteTarget::NewSnippetWithTitle(title_query.clone()),
            );
            let create_note = (
                format!("Create note \"{title_query}\""),
                "Create in Notes".to_string(),
                CommandPaletteTarget::NewNoteWithTitle(title_query.clone()),
            );
            let fallbacks = match scope_space {
                Some(Space::Code) => vec![create_snippet],
                Some(Space::Notes) => vec![create_note],
                Some(Space::Http) => vec![create_http],
                _ if is_url => vec![create_http, create_snippet, create_note],
                _ => vec![create_snippet, create_note, create_http],
            };
            for (index, (title, subtitle, target)) in fallbacks.into_iter().enumerate() {
                scored.push((
                    30 + index,
                    CommandPaletteResult {
                        title,
                        subtitle,
                        target,
                    },
                ));
            }
        }

        scored.sort_by(|(left_score, left), (right_score, right)| {
            left_score
                .cmp(right_score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });
        let mut seen = std::collections::HashSet::new();
        scored
            .into_iter()
            .map(|(_, result)| result)
            .filter(|result| seen.insert(command_palette_target_key(&result.target)))
            .take(if query.is_empty() { 12 } else { 18 })
            .collect()
    }

    fn move_command_palette_selection(&mut self, delta: isize) {
        let len = self.command_palette_results().len();
        if len == 0 {
            self.command_palette_index = 0;
            return;
        }
        let current = self.command_palette_index.min(len - 1) as isize;
        self.command_palette_index = (current + delta).rem_euclid(len as isize) as usize;
    }

    fn execute_command_palette_index(&mut self, index: usize, tx: &mut Tx) {
        let Some(result) = self.command_palette_results().get(index).cloned() else {
            return;
        };
        self.execute_command_palette_target(result.target, tx);
    }

    fn save_command_palette_history(&mut self) {
        let path = command_palette_history_path(&self.root);
        if let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            self.status = "Command palette history save failed".into();
            return;
        }
        let history = CommandPaletteHistory {
            recent: self.command_palette_recent.clone(),
            usage: self.command_palette_usage.clone(),
        };
        if serde_json::to_vec_pretty(&history)
            .ok()
            .and_then(|bytes| std::fs::write(&path, bytes).ok())
            .is_none()
        {
            self.status = "Command palette history save failed".into();
        }
    }

    fn execute_command_palette_target(&mut self, target: CommandPaletteTarget, tx: &mut Tx) {
        self.close_command_palette();
        *self
            .command_palette_usage
            .entry(command_palette_target_key(&target))
            .or_insert(0) += 1;
        if !matches!(target, CommandPaletteTarget::Space(_)) {
            self.command_palette_recent.retain(|entry| *entry != target);
            self.command_palette_recent.insert(0, target.clone());
            self.command_palette_recent.truncate(8);
        }
        self.save_command_palette_history();
        match target {
            CommandPaletteTarget::Space(space) => self.select_space(space),
            CommandPaletteTarget::Snippet(id) => {
                self.select_space(Space::Code);
                self.select_snippet(id);
            }
            CommandPaletteTarget::Note(id) => {
                self.select_space(Space::Notes);
                self.select_note(id);
            }
            CommandPaletteTarget::HttpRequest(id) => {
                self.select_space(Space::Http);
                self.select_http_request(id);
            }
            CommandPaletteTarget::Drawing(id) => {
                self.select_space(Space::Drawings);
                self.select_drawing(id);
            }
            CommandPaletteTarget::Tool(index) => {
                self.select_space(Space::Tools);
                self.tool_selected = index;
            }
            CommandPaletteTarget::NewSnippet => {
                self.select_space(Space::Code);
                self.new_snippet();
            }
            CommandPaletteTarget::NewNote => {
                self.select_space(Space::Notes);
                self.new_note();
            }
            CommandPaletteTarget::NewHttpRequest => {
                self.select_space(Space::Http);
                self.new_http_request();
            }
            CommandPaletteTarget::NewSnippetWithTitle(title) => {
                self.select_space(Space::Code);
                self.new_snippet();
                if let Some(id) = self.selected_snippet {
                    match self.vault.update_snippet(
                        id,
                        SnippetPatch {
                            name: Some(title.clone()),
                            ..SnippetPatch::default()
                        },
                    ) {
                        Ok(()) => {
                            self.refresh_visible();
                            self.selected_snippet = Some(id);
                            self.selected_snippets = vec![id];
                            self.load_editor_from_selection();
                            self.status = format!("Created {title}");
                        }
                        Err(error) => self.status = format!("Create snippet failed: {error}"),
                    }
                }
            }
            CommandPaletteTarget::NewNoteWithTitle(title) => {
                self.select_space(Space::Notes);
                match self
                    .notes
                    .create_note(&title, self.selected_note_folder, None)
                {
                    Ok(id) => {
                        self.refresh_note_visible();
                        self.select_note(id);
                        self.note_editor_mode = NotesEditorMode::LivePreview;
                        self.status = format!("Created {title}");
                    }
                    Err(error) => self.status = format!("Create note failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpRequestWithTitle(title) => {
                self.select_space(Space::Http);
                match self.http.create_request(&title, self.http_selected_folder) {
                    Ok(id) => {
                        self.select_http_request(id);
                        self.status = format!("Created {title}");
                    }
                    Err(error) => self.status = format!("Create request failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpRequestWithUrl(url) => {
                self.select_space(Space::Http);
                self.new_http_request_with_url(url);
            }
            CommandPaletteTarget::NewHttpCollection => {
                self.select_space(Space::Http);
                match self
                    .http
                    .create_folder("New collection", self.http_selected_folder)
                {
                    Ok(id) => self.select_http_folder(Some(id)),
                    Err(error) => self.status = format!("Create collection failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpWebSocket => {
                self.select_space(Space::Http);
                self.new_http_websocket_request();
            }
            CommandPaletteTarget::OpenHttpSettings => {
                self.select_space(Space::Settings);
                self.settings_section = 1;
            }
            CommandPaletteTarget::OpenHttpEnvironments => {
                self.select_space(Space::Http);
                if self.http.active_environment_id().is_none()
                    && let Some(environment) = self.http.environments().first()
                {
                    let id = environment.id;
                    if let Err(error) = self.http.select_environment(Some(id)) {
                        self.status = format!("Environment select failed: {error}");
                    } else {
                        self.load_http_environment_editor();
                    }
                }
            }
            CommandPaletteTarget::OpenHttpConsole => {
                self.select_space(Space::Http);
                if !self.http_devtools_open || self.http_devtools_tab != 0 {
                    self.toggle_http_devtools(0);
                }
            }
            CommandPaletteTarget::OpenHttpTerminal => {
                self.select_space(Space::Http);
                if !self.http_devtools_open || self.http_devtools_tab != 1 {
                    self.toggle_http_devtools(1);
                }
            }
            CommandPaletteTarget::OpenHttpCookies => {
                self.select_space(Space::Http);
                self.open_http_cookie_dialog();
            }
            CommandPaletteTarget::ImportPostman => {
                self.select_space(Space::Http);
                self.import_http_postman(tx);
            }
            CommandPaletteTarget::ImportOpenApi => {
                self.select_space(Space::Http);
                self.import_http_openapi(tx);
            }
            CommandPaletteTarget::ImportBruno => {
                self.select_space(Space::Http);
                self.import_http_bruno(tx);
            }
            CommandPaletteTarget::ImportVSCodeSnippets => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::VSCode);
            }
            CommandPaletteTarget::ImportRaycastSnippets => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::Raycast);
            }
            CommandPaletteTarget::ImportSnippetsLab => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::SnippetsLab);
            }
            CommandPaletteTarget::ImportGitHubGist => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.status = "Paste a public GitHub Gist URL".into();
            }
            CommandPaletteTarget::NewMathSheet => {
                self.select_space(Space::Math);
                self.new_math_sheet();
            }
            CommandPaletteTarget::NewDrawing => {
                self.select_space(Space::Drawings);
                self.new_drawing();
            }
            CommandPaletteTarget::Preferences => {
                self.select_space(Space::Settings);
            }
            CommandPaletteTarget::LayoutAllPanels => {
                self.set_layout_mode(LayoutMode::AllPanels);
            }
            CommandPaletteTarget::LayoutListEditor => {
                self.set_layout_mode(LayoutMode::ListEditor);
            }
            CommandPaletteTarget::LayoutEditorOnly => {
                self.set_layout_mode(LayoutMode::EditorOnly);
            }
            CommandPaletteTarget::ToggleCompactList => {
                self.toggle_compact_list_mode();
            }
        }
    }

    fn clear_http_console(&mut self) {
        self.http_console_entries.clear();
        self.http_console_selected = None;
        self.status = "HTTP console cleared".into();
    }

    fn toggle_http_devtools(&mut self, tab: u8) {
        if self.http_devtools_open && self.http_devtools_tab == tab {
            self.http_devtools_open = false;
        } else {
            self.http_devtools_open = true;
            self.http_devtools_tab = tab;
            if tab == 1 {
                self.start_http_terminal();
            }
        }
    }

    fn send_http_websocket_message(&mut self) {
        if self.http_ws_state != "open" {
            self.status = "WebSocket is not open".into();
            return;
        }
        let Some(connection) = self.http_ws_connection.as_ref() else {
            self.status = "WebSocket is not connected".into();
            return;
        };
        let draft = self.http_body_edit.text.clone();
        if draft.trim().is_empty() {
            return;
        }
        let Ok((_, variables, collection_variables)) = self.http_websocket_materialize() else {
            self.status = "WebSocket variables unavailable".into();
            return;
        };
        let mut masked_variables = collection_variables;
        masked_variables.extend(self.active_http_preview_variables());
        let actual = scripta_core::interpolate_http_variables(&draft, &variables);
        let display = scripta_core::interpolate_http_variables(&draft, &masked_variables);
        match connection.send_with_display(actual, display) {
            Ok(()) => {
                self.status = "WebSocket message queued".into();
            }
            Err(error) => self.status = format!("WebSocket send failed: {error}"),
        }
    }

    fn clear_http_websocket_log(&mut self) {
        self.http_ws_messages.clear();
        self.http_ws_dropped = 0;
    }

    fn send_http_request(&mut self) {
        if self.http_dirty {
            self.save_http_current();
        }
        let Some(id) = self.http_selected else {
            return;
        };
        if self.http_response_receiver.is_some() {
            self.status = "Request already in flight".into();
            return;
        }
        let Some(request) = self.http.request(id).cloned() else {
            return;
        };
        let collection = match self.http.resolve_collection(request.folder_id) {
            Ok(collection) => collection,
            Err(error) => {
                self.status = format!("Collection resolution failed: {error}");
                return;
            }
        };
        let collection_config = collection
            .as_ref()
            .and_then(|collection| collection.config.clone());
        let collection_variables =
            scripta_core::http_collection_variables(collection_config.as_ref());
        let post_response_order = collection_config
            .as_ref()
            .and_then(|config| config.post_response_order.clone())
            .unwrap_or_else(|| "child-first".into());
        let mut effective_request = request.clone();
        scripta_core::apply_http_collection(&mut effective_request, collection_config.as_ref());
        effective_request.runtime = scripta_core::merge_http_collection_runtime(
            request.runtime.as_ref(),
            collection_config
                .as_ref()
                .and_then(|config| config.runtime.as_ref()),
        );
        self.apply_http_preferences(&mut effective_request);
        let trusted = self.http_scripts_are_trusted(&request);
        self.http_script_trusted = trusted;
        let subjects = self
            .http_script_subjects(&request)
            .into_iter()
            .map(|(source, _, _, scripts)| (source, scripts))
            .collect::<Vec<_>>();
        let mut variables = collection_variables.clone();
        variables.extend(self.active_http_execution_variables());
        let mut environment = self
            .http
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if let Some(active) = self.http.active_environment_id().and_then(|id| {
            self.http
                .environments()
                .iter()
                .find(|environment| environment.id == id)
        }) {
            for key in &active.secret_keys {
                if let Some(value) = self.read_http_secret(key) {
                    environment.insert(key.clone(), value);
                }
            }
        }
        let cookie_scope = self.root.to_string_lossy().into_owned();
        let cookies_enabled =
            scripta_core::http_cookies_enabled(&cookie_scope, &request.id.to_string());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let request = effective_request.clone();
            let input = HttpExecutionInput {
                request: effective_request,
                cookie_scope,
                cookies_enabled,
                variables,
                environment,
                collection_variables,
                subjects,
                trusted,
                post_response_order,
            };
            let (result, evaluation, script_runs, _) = execute_http_job(input);
            let _ = sender.send((id, request, result, evaluation, script_runs));
        });
        self.http_response_receiver = Some(receiver);
        self.http_script_results.clear();
        if self.preferences.preferences().http_auto_switch_to_response {
            self.http_response_tab = HttpResponseTab::Response;
        }
        self.status = "Sending request…".into();
    }

    fn selected(&self) -> Option<&Snippet> {
        self.selected_snippet.and_then(|id| self.vault.snippet(id))
    }

    fn select_snippet(&mut self, id: Id) {
        if self.dirty {
            self.save_current();
        }
        self.selected_snippet = Some(id);
        self.selected_snippets = vec![id];
        self.last_selected_snippet = Some(id);
        self.load_editor_from_selection();
    }

    fn replace_editor_text(&mut self, value: impl Into<String>) {
        self.editor.replace_text(value.into());
        let lines = 1 + self
            .editor
            .text
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        self.editor.set_blocks(vec![Block::Code; lines]);
    }

    fn load_editor_from_selection(&mut self) {
        let selected = self.selected().cloned();
        if let Some(snippet) = selected {
            let fragment_index = if snippet.fragments.is_empty() {
                0
            } else {
                self.fragment_index.min(snippet.fragments.len() - 1)
            };
            self.fragment_index = fragment_index;
            let fragment = snippet.fragments.get(fragment_index);
            self.selected_fragment = fragment.map(|fragment| fragment.id);
            self.editing_fragment = None;
            self.replace_editor_text(fragment.map_or_default(|fragment| fragment.value.as_str()));
            self.name_edit.replace_text(snippet.name.clone());
            self.fragment_label_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.label.as_str()));
            self.fragment_language_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.language.as_str()));
            self.tag_edit.replace_text("");
            self.tag_backspace_armed = false;
            self.description_edit
                .replace_text(snippet.description.clone().unwrap_or_default());
            self.show_description = false;
            self.language_picker_open = false;
            self.language_query.replace_text("");
            self.language_picker_index = 0;
            self.dirty = false;
            self.dirty_deadline = None;
        } else {
            self.selected_fragment = None;
            self.replace_editor_text("");
            self.dirty = false;
            self.dirty_deadline = None;
        }
    }

    fn save_dirty_before_metadata(&mut self) -> bool {
        if self.dirty {
            self.save_current();
        }
        !self.dirty
    }

    fn rename_current(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let name = self.name_edit.text.trim().to_string();
        if name.is_empty() || name == snippet.name {
            self.name_edit.replace_text(snippet.name);
            return;
        }
        match self.vault.update_snippet(
            snippet.id,
            SnippetPatch {
                name: Some(name.clone()),
                ..SnippetPatch::default()
            },
        ) {
            Ok(()) => {
                self.status = format!("Renamed to {name}");
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
            }
            Err(error) => {
                self.status = format!("Rename failed: {error}");
                self.name_edit.replace_text(snippet.name);
            }
        }
    }

    fn save_current(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let description = self.description_edit.text.clone();
        if let Some(snippet) = self.vault.snippet(snippet_id)
            && snippet.description.as_deref().unwrap_or_default() != description
        {
            if let Err(error) = self.vault.update_snippet(
                snippet_id,
                SnippetPatch {
                    description: if description.trim().is_empty() {
                        Some(None)
                    } else {
                        Some(Some(description.clone()))
                    },
                    ..SnippetPatch::default()
                },
            ) {
                self.save_retry_attempts = self.save_retry_attempts.saturating_add(1);
                self.status = format!("Description save failed: {error}");
                return;
            }
        }
        let value = self.editor.text.clone();
        let result = if let Some(fragment_id) = self.selected_fragment {
            self.vault.update_fragment(
                snippet_id,
                fragment_id,
                FragmentPatch {
                    value: Some(value),
                    ..FragmentPatch::default()
                },
            )
        } else {
            self.vault
                .create_fragment(
                    snippet_id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language: "plain_text".into(),
                        value,
                    },
                )
                .map(|_| ())
        };
        match result {
            Ok(()) => {
                self.dirty = false;
                self.dirty_deadline = None;
                self.save_retry_attempts = 0;
                self.status = "Saved".into();
                if self.selected_fragment.is_none()
                    && let Some(snippet) = self.vault.snippet(snippet_id)
                {
                    self.selected_fragment = snippet.fragments.first().map(|fragment| fragment.id);
                }
                self.refresh_visible();
            }
            Err(error) => {
                self.save_retry_attempts = self.save_retry_attempts.saturating_add(1);
                self.status = format!("Save failed: {error}");
            }
        }
    }

    fn new_snippet(&mut self) {
        let base = "Untitled snippet";
        let existing = self
            .vault
            .snippets()
            .iter()
            .filter(|snippet| snippet.folder_id == self.selected_folder)
            .map(|snippet| snippet.name.as_str())
            .collect::<Vec<_>>();
        let mut max_index = 0_u64;
        for name in existing {
            let lower = name.trim().to_lowercase();
            if lower == base.to_lowercase() {
                max_index = max_index.max(0);
            } else if let Some(number) = lower
                .strip_prefix(&format!("{} ", base.to_lowercase()))
                .and_then(|number| number.parse::<u64>().ok())
            {
                max_index = max_index.max(number);
            }
        }
        let name = format!("{base} {}", max_index + 1);
        match self.vault.create_snippet(&name, self.selected_folder, None) {
            Ok(id) => {
                let _ = self.vault.create_fragment(
                    id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language: self
                            .selected_folder
                            .and_then(|folder_id| {
                                self.vault
                                    .folders()
                                    .iter()
                                    .find(|folder| folder.id == folder_id)
                            })
                            .map_or_else(
                                || "plain_text".into(),
                                |folder| folder.default_language.clone(),
                            ),
                        value: String::new(),
                    },
                );
                if matches!(
                    self.library_mode,
                    LibraryMode::Trash | LibraryMode::Favorites
                ) {
                    self.library_mode = LibraryMode::All;
                }
                self.refresh_visible();
                self.selected_snippet = Some(id);
                self.selected_snippets = vec![id];
                self.last_selected_snippet = Some(id);
                self.load_editor_from_selection();
                self.status = format!("Created {name}");
            }
            Err(error) => self.status = format!("Create failed: {error}"),
        }
    }

    fn select_snippet_click(&mut self, id: Id, tx: &mut Tx) {
        if self.dirty {
            self.save_current();
        }
        let mods = tx.mods();
        if mods.shift {
            let anchor = self
                .last_selected_snippet
                .or(self.selected_snippet)
                .unwrap_or(id);
            let start = self
                .visible
                .iter()
                .position(|snippet| snippet.id == anchor)
                .unwrap_or_default();
            let end = self
                .visible
                .iter()
                .position(|snippet| snippet.id == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_snippets = self.visible[start..=end]
                .iter()
                .map(|snippet| snippet.id)
                .collect();
        } else if mods.cmd {
            if self.selected_snippets.contains(&id) {
                self.selected_snippets.retain(|selected| *selected != id);
            } else {
                self.selected_snippets.push(id);
            }
            self.last_selected_snippet = Some(id);
        } else {
            self.selected_snippets = vec![id];
            self.last_selected_snippet = Some(id);
        }
        if self.selected_snippets.is_empty() {
            self.selected_snippet = None;
            self.editor.replace_text("");
            self.name_edit.replace_text("");
        } else {
            self.selected_snippet = Some(id);
            self.load_editor_from_selection();
        }
    }

    fn refresh_content_search(&mut self, select_first: bool) {
        let query = self.content_search_query.text.clone();
        if query.is_empty() {
            self.content_search_matches.clear();
            self.content_search_index = None;
            return;
        }
        let escaped = regex::escape(&query);
        let matches = regex::RegexBuilder::new(&escaped)
            .case_insensitive(true)
            .unicode(true)
            .build()
            .map(|regex| {
                regex
                    .find_iter(&self.editor.text)
                    .map(|found| (found.start(), found.end()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.content_search_matches = matches;
        if self.content_search_matches.is_empty() {
            self.content_search_index = None;
        } else if select_first || self.content_search_index.is_none() {
            self.content_search_index = Some(0);
        } else {
            self.content_search_index = Some(
                self.content_search_index
                    .unwrap_or(0)
                    .min(self.content_search_matches.len() - 1),
            );
        }
        if select_first {
            self.select_content_search_match(0);
        }
    }

    fn select_content_search_match(&mut self, index: isize) {
        if self.content_search_matches.is_empty() {
            self.content_search_index = None;
            return;
        }
        let len = self.content_search_matches.len();
        let index = index.rem_euclid(len as isize) as usize;
        let (start, end) = self.content_search_matches[index];
        self.content_search_index = Some(index);
        self.editor.set_selection(start, end);
    }

    fn open_content_search(&mut self, tx: &mut Tx) {
        if self.selected_snippets.len() > 1 || self.selected_snippet.is_none() {
            return;
        }
        self.content_search_open = true;
        self.refresh_content_search(false);
        tx.focus("content-search-input", true);
    }

    fn close_content_search(&mut self) {
        self.content_search_open = false;
        self.content_search_query.replace_text("");
        self.content_search_matches.clear();
        self.content_search_index = None;
    }

    fn move_folders_relative(&mut self, ids: &[Id], target_id: Id, position: FolderDropPosition) {
        let Some(target) = self
            .vault
            .folders()
            .iter()
            .find(|folder| folder.id == target_id)
            .cloned()
        else {
            return;
        };
        let moving = ids
            .iter()
            .copied()
            .filter(|id| *id != target_id)
            .collect::<Vec<_>>();
        if moving.is_empty() {
            return;
        }
        let destination_parent = match position {
            FolderDropPosition::Center => Some(target_id),
            FolderDropPosition::Before | FolderDropPosition::After => target.parent_id,
        };
        let mut ordered = self
            .vault
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == destination_parent && !moving.contains(&folder.id))
            .cloned()
            .collect::<Vec<_>>();
        ordered.sort_by_key(|folder| folder.order_index);
        let insert_at = match position {
            FolderDropPosition::Center => ordered.len(),
            FolderDropPosition::Before | FolderDropPosition::After => {
                let target_position = ordered
                    .iter()
                    .position(|folder| folder.id == target_id)
                    .unwrap_or(ordered.len());
                if position == FolderDropPosition::Before {
                    target_position
                } else {
                    target_position + 1
                }
            }
        };
        for (offset, id) in moving.iter().enumerate() {
            ordered.insert(
                (insert_at + offset).min(ordered.len()),
                self.vault
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .expect("dragged folder exists")
                    .clone(),
            );
        }

        let mut moved = 0_usize;
        for (order_index, folder) in ordered.iter().enumerate() {
            let is_moving = moving.contains(&folder.id);
            if !is_moving && folder.order_index == order_index as u64 {
                continue;
            }
            match self.vault.update_folder(
                folder.id,
                FolderPatch {
                    parent_id: is_moving.then_some(destination_parent),
                    order_index: Some(order_index as u64),
                    ..FolderPatch::default()
                },
            ) {
                Ok(()) => {
                    if is_moving {
                        moved += 1;
                    }
                }
                Err(error) => self.status = format!("Folder move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Folder moved".into()
            } else {
                format!("{moved} folders moved")
            };
            self.refresh_visible();
        }
    }

    fn move_snippets_to_folder(&mut self, ids: &[Id], folder_id: Option<Id>) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let mut moved = 0_usize;
        for id in ids {
            let Some(snippet) = self.vault.snippet(*id) else {
                continue;
            };
            if snippet.is_deleted == 1 {
                if let Err(error) = self.vault.restore_snippet(*id) {
                    self.status = format!("Restore failed: {error}");
                    continue;
                }
                if folder_id.is_none() {
                    moved += 1;
                    continue;
                }
            } else if snippet.folder_id == folder_id {
                continue;
            }
            match self.vault.update_snippet(
                *id,
                SnippetPatch {
                    folder_id: Some(folder_id),
                    ..SnippetPatch::default()
                },
            ) {
                Ok(()) => moved += 1,
                Err(error) => self.status = format!("Move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Snippet moved".into()
            } else {
                format!("{moved} snippets moved")
            };
            self.refresh_visible();
        }
    }

    fn action_target_ids(&self, fallback: Id) -> Vec<Id> {
        if self.selected_snippets.len() > 1 && self.selected_snippets.contains(&fallback) {
            self.selected_snippets.clone()
        } else {
            vec![fallback]
        }
    }

    fn set_favorite_for(&mut self, ids: &[Id], favorite: u8) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        for id in ids {
            if let Err(error) = self.vault.update_snippet(
                *id,
                SnippetPatch {
                    is_favorites: Some(favorite),
                    ..SnippetPatch::default()
                },
            ) {
                self.status = format!("Favorite failed: {error}");
                return;
            }
        }
        self.status = if favorite == 1 {
            "Added to favorites"
        } else {
            "Removed from favorites"
        }
        .into();
        self.refresh_visible();
    }

    fn trash_or_restore(&mut self, ids: &[Id], trash: bool) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        for id in ids {
            let result = if trash {
                self.vault.trash_snippet(*id)
            } else {
                self.vault.restore_snippet(*id)
            };
            if let Err(error) = result {
                self.status = format!("Trash operation failed: {error}");
                return;
            }
        }
        self.status = if trash { "Moved to trash" } else { "Restored" }.into();
        self.refresh_visible();
    }

    fn delete_permanently(&mut self, ids: &[Id]) {
        for id in ids {
            if let Err(error) = self.vault.delete_snippet_permanently(*id) {
                self.status = format!("Permanent delete failed: {error}");
                return;
            }
        }
        self.status = "Snippet permanently deleted".into();
        self.selected_snippet = None;
        self.selected_snippets.clear();
        self.editor.replace_text("");
        self.name_edit.replace_text("");
        self.refresh_visible();
    }

    fn add_fragment(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        if self.dirty {
            self.save_current();
        }
        let number = self
            .selected()
            .map_or(1, |snippet| snippet.fragments.len() + 1);
        match self.vault.create_fragment(
            snippet_id,
            NewFragment {
                label: format!("Fragment {number}"),
                language: "plain_text".into(),
                value: String::new(),
            },
        ) {
            Ok(fragment_id) => {
                self.selected_fragment = Some(fragment_id);
                self.fragment_index = self
                    .selected()
                    .and_then(|snippet| {
                        snippet
                            .fragments
                            .iter()
                            .position(|fragment| fragment.id == fragment_id)
                    })
                    .unwrap_or(0);
                self.replace_editor_text("");
                self.dirty = false;
                self.dirty_deadline = None;
                self.status = "Fragment added".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Add fragment failed: {error}"),
        }
    }

    fn select_fragment(&mut self, fragment_id: Id) {
        if self.selected_fragment == Some(fragment_id) {
            return;
        }
        if self.dirty {
            self.save_current();
        }
        self.selected_fragment = Some(fragment_id);
        self.fragment_index = self
            .selected()
            .and_then(|snippet| {
                snippet
                    .fragments
                    .iter()
                    .position(|fragment| fragment.id == fragment_id)
            })
            .unwrap_or(0);
        self.editing_fragment = None;
        let fragment_state = self.selected().and_then(|snippet| {
            snippet
                .fragments
                .iter()
                .find(|fragment| fragment.id == fragment_id)
                .map(|fragment| {
                    (
                        fragment.value.clone(),
                        fragment.label.clone(),
                        fragment.language.clone(),
                    )
                })
        });
        if let Some((value, label, language)) = fragment_state {
            self.replace_editor_text(value);
            self.fragment_label_edit.replace_text(label);
            self.fragment_language_edit.replace_text(language);
        }
        self.dirty = false;
        self.dirty_deadline = None;
        self.persist_ui();
    }

    fn apply_fragment_meta(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        let label = self.fragment_label_edit.text.trim().to_string();
        let language = self.fragment_language_edit.text.trim().to_string();
        match self.vault.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                label: (!label.is_empty()).then_some(label),
                language: (!language.is_empty()).then_some(language),
                ..FragmentPatch::default()
            },
        ) {
            Ok(()) => {
                self.editing_fragment = None;
                self.status = "Fragment metadata saved".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Fragment metadata failed: {error}"),
        }
    }

    fn duplicate_current(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.vault.duplicate_snippet(snippet_id) {
            Ok(copy_id) => {
                self.refresh_visible();
                self.selected_snippet = Some(copy_id);
                self.load_editor_from_selection();
                self.status = "Snippet duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate failed: {error}"),
        }
    }

    fn delete_tag(&mut self, id: Id) {
        match self.vault.delete_tag(id) {
            Ok(()) => {
                if self.selected_tag == Some(id) {
                    self.selected_tag = None;
                    self.library_mode = LibraryMode::All;
                }
                self.status = "Tag deleted".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Delete tag failed: {error}"),
        }
    }

    fn create_folder_and_edit(&mut self, parent_id: Option<Id>) -> Option<Id> {
        let base = "Untitled folder";
        let mut max_index = 0_u64;
        for folder in self
            .vault
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == parent_id)
        {
            let lower = folder.name.trim().to_lowercase();
            if lower == base.to_lowercase() {
                max_index = max_index.max(0);
            } else if let Some(number) = lower
                .strip_prefix(&format!("{} ", base.to_lowercase()))
                .and_then(|number| number.parse::<u64>().ok())
            {
                max_index = max_index.max(number);
            }
        }
        let name = format!("{base} {}", max_index + 1);
        match self.vault.create_folder(&name, parent_id) {
            Ok(id) => {
                if let Some(parent_id) = parent_id
                    && self
                        .vault
                        .folders()
                        .iter()
                        .any(|folder| folder.id == parent_id)
                {
                    let _ = self.vault.update_folder(
                        parent_id,
                        FolderPatch {
                            is_open: Some(1),
                            ..FolderPatch::default()
                        },
                    );
                }
                self.editing_folder = Some(id);
                self.folder_name_edit.replace_text(name);
                self.select_folder(id);
                self.status = "Folder created".into();
                Some(id)
            }
            Err(error) => {
                self.status = format!("Create folder failed: {error}");
                None
            }
        }
    }

    fn rename_folder(&mut self, id: Id) {
        let name = self.folder_name_edit.text.trim().to_string();
        if name.is_empty() {
            self.editing_folder = None;
            return;
        }
        match self.vault.update_folder(
            id,
            FolderPatch {
                name: Some(name.clone()),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => {
                self.editing_folder = None;
                self.status = format!("Renamed folder to {name}");
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Rename folder failed: {error}"),
        }
    }

    fn delete_folder(&mut self, id: Id) {
        match self.vault.delete_folder(id) {
            Ok(()) => {
                if self.selected_folder == Some(id) {
                    self.selected_folder = None;
                    self.library_mode = LibraryMode::All;
                }
                self.status = "Folder deleted".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Delete folder failed: {error}"),
        }
    }

    fn toggle_folder_open(&mut self, id: Id) {
        let Some(folder) = self
            .vault
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        let next = u8::from(folder.is_open == 0);
        if let Err(error) = self.vault.update_folder(
            id,
            FolderPatch {
                is_open: Some(next),
                ..FolderPatch::default()
            },
        ) {
            self.status = format!("Folder toggle failed: {error}");
        }
    }

    fn set_folder_default_language(&mut self, id: Id, language: &str) {
        match self.vault.update_folder(
            id,
            FolderPatch {
                default_language: Some(language.into()),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => self.status = "Folder default language updated".into(),
            Err(error) => self.status = format!("Folder language failed: {error}"),
        }
    }

    fn add_tag_to_current(&mut self, tag_id: Id) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.vault.add_tag_to_snippet(snippet_id, tag_id) {
            Ok(()) => {
                self.tag_edit.replace_text("");
                self.tag_suggestions_open = false;
                self.tag_close_deadline = None;
                self.status = "Tag added".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Add tag failed: {error}"),
        }
    }

    fn submit_tag(&mut self) {
        let name = self.tag_edit.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(tag) = self
            .vault
            .tags()
            .iter()
            .find(|tag| tag.name.eq_ignore_ascii_case(&name))
            .map(|tag| tag.id)
        {
            self.add_tag_to_current(tag);
            return;
        }
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.vault.create_tag(&name) {
            Ok(tag_id) => match self.vault.add_tag_to_snippet(snippet_id, tag_id) {
                Ok(()) => {
                    self.tag_edit.replace_text("");
                    self.tag_suggestions_open = false;
                    self.tag_close_deadline = None;
                    self.status = format!("Created tag {name}");
                    self.refresh_visible();
                    self.selected_snippet = Some(snippet_id);
                }
                Err(error) => self.status = format!("Add tag failed: {error}"),
            },
            Err(error) => self.status = format!("Create tag failed: {error}"),
        }
    }

    fn remove_tag_from_current(&mut self, tag_id: Id) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.vault.remove_tag_from_snippet(snippet_id, tag_id) {
            Ok(()) => {
                self.status = "Tag removed".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Remove tag failed: {error}"),
        }
    }

    fn set_fragment_language(&mut self, language: &str) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        match self.vault.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                language: Some(language.into()),
                ..FragmentPatch::default()
            },
        ) {
            Ok(()) => {
                self.fragment_language_edit.replace_text(language);
                self.status = "Language updated".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Language update failed: {error}"),
        }
    }

    fn reorder_fragment(&mut self, fragment_id: Id, target: usize) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let ids = snippet
            .fragments
            .iter()
            .map(|fragment| fragment.id)
            .collect::<Vec<_>>();
        let Some(from) = ids.iter().position(|id| *id == fragment_id) else {
            return;
        };
        if target >= ids.len() || target == from {
            return;
        }
        let mut reordered = ids;
        let moved = reordered.remove(from);
        reordered.insert(target, moved);
        match self.vault.reorder_fragments(snippet.id, &reordered) {
            Ok(()) => {
                self.status = "Fragments reordered".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
                self.selected_fragment = Some(fragment_id);
                self.fragment_index = self
                    .selected()
                    .and_then(|selected| {
                        selected
                            .fragments
                            .iter()
                            .position(|fragment| fragment.id == fragment_id)
                    })
                    .unwrap_or(0);
                if let Some(fragment) = self.selected().and_then(|snippet| {
                    snippet
                        .fragments
                        .iter()
                        .find(|fragment| fragment.id == fragment_id)
                        .cloned()
                }) {
                    self.replace_editor_text(fragment.value);
                    self.fragment_label_edit.replace_text(fragment.label);
                    self.fragment_language_edit.replace_text(fragment.language);
                }
                self.dirty = false;
                self.dirty_deadline = None;
            }
            Err(error) => self.status = format!("Fragment reorder failed: {error}"),
        }
    }

    fn delete_selected_fragment(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        if self
            .selected()
            .is_some_and(|snippet| snippet.fragments.len() <= 1)
        {
            self.status = "The last fragment cannot be deleted".into();
            return;
        }
        match self.vault.delete_fragment(snippet_id, fragment_id) {
            Ok(()) => {
                self.status = "Fragment deleted".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
                self.load_editor_from_selection();
            }
            Err(error) => self.status = format!("Delete fragment failed: {error}"),
        }
    }

    fn toggle_trash(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let result = if snippet.is_deleted == 1 {
            self.vault.restore_snippet(snippet.id)
        } else {
            self.vault.trash_snippet(snippet.id)
        };
        match result {
            Ok(()) => {
                self.status = if snippet.is_deleted == 1 {
                    "Restored"
                } else {
                    "Moved to trash"
                }
                .into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Trash operation failed: {error}"),
        }
    }

    fn empty_trash(&mut self) {
        match self.vault.empty_trash() {
            Ok(()) => {
                self.status = "Trash emptied".into();
                self.selected_snippet = None;
                self.editor.replace_text("");
                self.name_edit.replace_text("");
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Empty trash failed: {error}"),
        }
    }

    fn confirm_copy(&self, action: &ConfirmAction) -> (String, String) {
        match action {
            ConfirmAction::DeleteSnippets(ids) => {
                let name = if ids.len() == 1 {
                    self.vault
                        .snippet(ids[0])
                        .map_or_else(|| "snippet".into(), |snippet| snippet.name.clone())
                } else {
                    format!("{} snippets", ids.len())
                };
                (
                    format!("Delete \"{name}\" permanently?"),
                    "This action cannot be undone.".into(),
                )
            }
            ConfirmAction::EmptyTrash => (
                "Empty trash?".into(),
                "All snippets in trash will be permanently deleted. This action cannot be undone."
                    .into(),
            ),
            ConfirmAction::DeleteFolder(id) => {
                let name = self
                    .vault
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Delete \"{name}\"?"),
                    "Snippets inside will be moved to trash. This action cannot be undone.".into(),
                )
            }
            ConfirmAction::DeleteTag(id) => {
                let name = self
                    .vault
                    .tags()
                    .iter()
                    .find(|tag| tag.id == *id)
                    .map_or_else(|| "tag".into(), |tag| tag.name.clone());
                (
                    format!("Delete \"{name}\"?"),
                    "The tag will be removed from all snippets. This action cannot be undone."
                        .into(),
                )
            }
            ConfirmAction::DeleteNotes(ids) => {
                let name = if ids.len() == 1 {
                    self.notes
                        .note(ids[0])
                        .map_or_else(|| "note".into(), |note| note.name.clone())
                } else {
                    format!("{} notes", ids.len())
                };
                (
                    format!("Delete \"{name}\" permanently?"),
                    "This action cannot be undone.".into(),
                )
            }
            ConfirmAction::DeleteNoteFolder(id) => {
                let name = self
                    .notes
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Delete \"{name}\"?"),
                    "Notes inside will be moved to trash. This action cannot be undone.".into(),
                )
            }
            ConfirmAction::CleanupCompletedTasks => (
                "Clean up completed tasks?".into(),
                "Completed tasks will be moved to trash. This action cannot be undone.".into(),
            ),
            ConfirmAction::EmptyNoteTrash => (
                "Empty notes trash?".into(),
                "All notes in trash will be permanently deleted. This action cannot be undone."
                    .into(),
            ),
            ConfirmAction::DeleteHttpEnvironment(id) => {
                let name = self
                    .http
                    .environments()
                    .iter()
                    .find(|environment| environment.id == *id)
                    .map_or_else(
                        || "environment".into(),
                        |environment| environment.name.clone(),
                    );
                (
                    format!("Delete \"{name}\"?"),
                    "Environment variables will be permanently deleted. This action cannot be undone."
                        .into(),
                )
            }
            ConfirmAction::DeleteFragment(id) => {
                let name = self
                    .selected()
                    .and_then(|snippet| {
                        snippet.fragments.iter().find(|fragment| fragment.id == *id)
                    })
                    .map_or_else(|| "fragment".into(), |fragment| fragment.label.clone());
                (
                    format!("Delete \"{name}\" permanently?"),
                    "This action cannot be undone.".into(),
                )
            }
        }
    }

    fn run_confirmed_action(&mut self) {
        let Some(action) = self.confirm_action.take() else {
            return;
        };
        match action {
            ConfirmAction::DeleteSnippets(ids) => self.delete_permanently(&ids),
            ConfirmAction::EmptyTrash => self.empty_trash(),
            ConfirmAction::DeleteFolder(id) => self.delete_folder(id),
            ConfirmAction::DeleteTag(id) => self.delete_tag(id),
            ConfirmAction::DeleteFragment(_) => self.delete_selected_fragment(),
            ConfirmAction::DeleteNotes(ids) => self.delete_notes_permanently(&ids),
            ConfirmAction::DeleteNoteFolder(id) => self.delete_note_folder(id),
            ConfirmAction::CleanupCompletedTasks => self.cleanup_completed_tasks(),
            ConfirmAction::EmptyNoteTrash => self.empty_note_trash(),
            ConfirmAction::DeleteHttpEnvironment(id) => self.delete_http_environment(id),
        }
    }

    fn move_snippet_selection(&mut self, delta: isize, tx: &mut Tx) {
        if self.visible.is_empty() {
            return;
        }
        let current = self
            .selected_snippet
            .and_then(|selected| {
                self.visible
                    .iter()
                    .position(|snippet| snippet.id == selected)
            })
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.visible.len() - 1);
        let id = self.visible[next].id;
        self.select_snippet(id);
        tx.scroll_into_view_in("snippet-rows", format!("snippet-{id}"));
    }

    fn reveal_current_in_file_manager(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(path) = self.vault.snippet_absolute_path(snippet_id) else {
            return;
        };
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open")
                .arg(path.parent().unwrap_or(path.as_path()))
                .status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Revealed in file manager".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Reveal failed: {error}"),
        }
    }

    fn reload(&mut self) {
        if self.dirty {
            self.save_current();
        }
        match self.vault.reload() {
            Ok(()) => {
                self.status = "Vault reloaded".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Reload failed: {error}"),
        }
    }
}

#[derive(Clone, Copy)]
struct Mc {
    app_bg: Color,
    rail: Color,
    sidebar: Color,
    list: Color,
    editor: Color,
    border: Color,
    hover: Color,
    selected: Color,
    text: Color,
    text_strong: Color,
    muted: Color,
    faint: Color,
    accent: Color,
    success: Color,
    danger: Color,
}

fn channel(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

static MC: LazyLock<Mc> = LazyLock::new(|| Mc {
    app_bg: rgb(33, 33, 33),
    rail: rgb(33, 33, 33),
    sidebar: rgb(33, 33, 33),
    list: rgb(46, 46, 46),
    editor: rgb(33, 33, 33),
    border: rgb(51, 51, 51),
    hover: rgb(51, 51, 51),
    selected: rgb(60, 60, 60),
    text: rgb(190, 190, 190),
    text_strong: rgb(225, 225, 225),
    muted: rgb(139, 139, 139),
    faint: rgb(105, 105, 105),
    accent: rgb(87, 157, 211),
    success: rgb(91, 184, 114),
    danger: rgb(218, 98, 98),
});

fn resize_handle(key: &'static str, sidebar: bool) -> El {
    row()
        .key(key)
        .role("separator")
        .label(if sidebar {
            "Resize sidebar"
        } else {
            "Resize snippet list"
        })
        .w(7.0)
        .h_full()
        .center()
        .cursor(Cursor::ResizeColumn)
        .help("Drag to resize; double-click for the default width")
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            tx.instant();
            let min = if sidebar { 120.0 } else { 150.0 };
            match d.phase {
                Phase::Down => {
                    d.data = if sidebar {
                        s.sidebar_width
                    } else {
                        s.list_width
                    }
                }
                Phase::Move => {
                    let width = (d.data + d.dx).clamp(min, 520.0).round();
                    if sidebar {
                        s.sidebar_width = width;
                    } else {
                        s.list_width = width;
                    }
                }
                Phase::Up if d.cancelled() => {
                    if sidebar {
                        s.sidebar_width = d.data;
                    } else {
                        s.list_width = d.data;
                    }
                }
                Phase::Up => s.persist_ui(),
            }
        })
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            if sidebar {
                s.sidebar_width = 200.0;
            } else {
                s.list_width = 300.0;
            }
            s.persist_ui();
        })
        .child(row().w(1.0).h_full().fill(MC.border))
}

fn divider_vertical(key: &'static str) -> El {
    row().key(key).w(1.0).h_full().fill(MC.border)
}

fn divider_horizontal(key: &'static str) -> El {
    row().key(key).h(1.0).w_full().fill(MC.border)
}

fn rail_button(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    space: Space,
    active: Space,
) -> El {
    let selected = active == space;
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(42.0, 42.0)
        .center()
        .radius(10.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_space(space))
        .child(icon(glyph, 21.0).color(if selected { MC.text_strong } else { MC.muted }))
}

fn space_rail(s: &State) -> El {
    col()
        .key("space-rail")
        .w(72.0)
        .h_full()
        .fill(MC.rail)
        .py(8.0)
        .gap(2.0)
        .child(rail_button(
            "space-code",
            &icons::CODE,
            "Code snippets",
            Space::Code,
            s.active_space,
        ))
        .child(rail_button(
            "space-notes",
            &icons::NOTEBOOK,
            "Notes",
            Space::Notes,
            s.active_space,
        ))
        .child(rail_button(
            "space-http",
            &icons::SEND,
            "HTTP client",
            Space::Http,
            s.active_space,
        ))
        .child(rail_button(
            "space-math",
            &icons::CALCULATOR,
            "Math",
            Space::Math,
            s.active_space,
        ))
        .child(rail_button(
            "space-drawings",
            &icons::PEN_TOOL,
            "Drawings",
            Space::Drawings,
            s.active_space,
        ))
        .child(rail_button(
            "space-tools",
            &icons::BLOCKS,
            "Tools",
            Space::Tools,
            s.active_space,
        ))
        .child(spacer())
        .child(
            row()
                .key("open-preferences")
                .role("button")
                .label("Preferences")
                .help("Preferences")
                .focusable(true)
                .size(42.0, 42.0)
                .center()
                .radius(10.0)
                .hover(MC.hover)
                .press(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| {
                    s.active_space = Space::Settings;
                    s.persist_ui();
                })
                .child(icon(&icons::SETTINGS, 21.0).color(MC.muted)),
        )
}

fn small_icon_button(
    key: String,
    glyph: &'static Icon,
    label: &'static str,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(5.0)
        .hover(MC.hover)
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 14.0).color(MC.muted))
}

fn sidebar_row(
    key: String,
    glyph: &'static Icon,
    title: String,
    selected: bool,
    indent: f32,
    icon_color: Color,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0 + indent)
        .center_y()
        .gap(8.0)
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 15.0).color(icon_color))
        .child(
            text(title)
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn trash_sidebar_row(s: &State) -> El {
    let selected = s.library_mode == LibraryMode::Trash;
    row()
        .key("library-trash")
        .role("listitem")
        .label("Trash")
        .focusable(true)
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .radius(5.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_press(|s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Trash))
        .on_secondary_press(|_: &mut State, press, tx: &mut Tx| {
            let menu = PopupMenu::new().item(PopupItem::new("empty-trash", "Empty Trash"));
            tx.popup_menu(menu, press, |s: &mut State, picked, _: &mut Tx| {
                if picked.as_deref() == Some("empty-trash") {
                    s.confirm_action = Some(ConfirmAction::EmptyTrash);
                }
            });
        })
        .child(icon(&icons::TRASH, 13.0).color(MC.muted))
        .child(
            text("Trash")
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(
                s.vault
                    .snippets()
                    .iter()
                    .filter(|snippet| snippet.is_deleted == 1)
                    .count()
                    .to_string(),
            )
            .font(type_::LABEL)
            .color(MC.faint),
        )
}

fn sidebar_heading(label: &'static str, action_key: &'static str) -> El {
    row()
        .key(format!("heading-{label}"))
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .child(text(label).font(type_::SECTION).color(MC.faint).grow(1.0))
        .child(small_icon_button(
            action_key.into(),
            &icons::PLUS,
            "Add",
            move |s: &mut State, tx: &mut Tx| {
                if let Some(id) = s.create_folder_and_edit(None) {
                    tx.focus(format!("folder-rename-{id}"), true);
                }
            },
        ))
}

fn folder_color(name: &str) -> Color {
    let lower = name.to_ascii_lowercase();
    if lower.contains("javascript") || lower == "js" {
        rgb(240, 219, 79)
    } else if lower.contains("typescript") || lower == "ts" {
        rgb(87, 157, 211)
    } else if lower.contains("python") {
        rgb(82, 162, 197)
    } else if lower.contains("css") || lower.contains("html") {
        rgb(147, 105, 184)
    } else if lower.contains("go") {
        rgb(85, 190, 204)
    } else if lower.contains("shell") {
        rgb(126, 190, 108)
    } else if lower.contains("api") {
        rgb(222, 151, 83)
    } else {
        MC.muted
    }
}

fn tag_sidebar_row(s: &State, tag: &scripta_core::Tag) -> El {
    let id = tag.id;
    let name = tag.name.clone();
    let selected = s.selected_tag == Some(id);
    row()
        .key(format!("tag-{id}"))
        .role("listitem")
        .label(format!("Tag {name}"))
        .focusable(true)
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .radius(5.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_press(move |s: &mut State, _: &mut Tx| s.select_tag(id))
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_tag(id);
            let menu = PopupMenu::new().item(PopupItem::new("delete", "Delete"));
            tx.popup_menu(menu, press, move |s: &mut State, picked, _: &mut Tx| {
                if picked.as_deref() == Some("delete") {
                    s.confirm_action = Some(ConfirmAction::DeleteTag(id));
                }
            });
        })
        .child(icon(&icons::TAG, 12.0).color(MC.muted))
        .child(
            text(name.clone())
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(
                s.vault
                    .snippets()
                    .iter()
                    .filter(|snippet| snippet.is_deleted == 0 && snippet.tags.contains(&id))
                    .count()
                    .to_string(),
            )
            .font(type_::LABEL)
            .color(MC.faint),
        )
}

fn folder_context_menu(name: &str, default_language: &str, has_custom_icon: bool) -> PopupMenu {
    let language_picker = PopupMenu::picker(
        languages::LANGUAGES
            .iter()
            .map(|(display, value)| (*value, *display)),
        default_language,
    );
    PopupMenu::new()
        .item(PopupItem::new("new-folder", "New Folder"))
        .separator()
        .item(PopupItem::new("rename", format!("Rename \"{name}\"")))
        .item(PopupItem::new("delete", format!("Delete \"{name}\"")))
        .separator()
        .item(PopupItem::new("set-custom-icon", "Set Custom Icon").enabled(false))
        .item(PopupItem::new("remove-custom-icon", "Remove Custom Icon").enabled(has_custom_icon))
        .separator()
        .submenu("Default Language", language_picker)
}

fn folder_sidebar_row(s: &State, folder: &scripta_core::Folder, depth: f32) -> El {
    let id = folder.id;
    let name = folder.name.clone();
    let selected = s.selected_folder == Some(id);
    let color = folder_color(&name);
    let editing = s.editing_folder == Some(id);
    let has_children = s
        .vault
        .folders()
        .iter()
        .any(|candidate| candidate.parent_id == Some(id));
    let menu_name = name.clone();
    let default_language = folder.default_language.clone();
    let has_custom_icon = folder.icon.is_some();
    let is_open = folder.is_open == 1;

    let content = if editing {
        text_input(&s.folder_name_edit, type_::BODY)
            .key(format!("folder-rename-{id}"))
            .label(format!("Rename folder {name}"))
            .single_line()
            .color(MC.text_strong)
            .grow(1.0)
            .h(18.0)
            .fill(Color::TRANSPARENT)
            .on_edit(|s: &mut State| &mut s.folder_name_edit)
            .on_submit(move |s: &mut State, _: &mut Tx| s.rename_folder(id))
    } else {
        text(name.clone())
            .font(type_::BODY)
            .color(if selected { MC.text_strong } else { MC.text })
            .grow(1.0)
            .shrink()
            .truncate()
            .into()
    };

    let mut content_row = row()
        .w_full()
        .h_full()
        .center_y()
        .gap(4.0)
        .child(icon(&icons::FOLDER, 13.0).color(color))
        .child(content.clone());

    if has_children {
        content_row = row()
            .w_full()
            .h_full()
            .center_y()
            .gap(3.0)
            .child(
                row()
                    .key(format!("folder-disclosure-{id}"))
                    .role("button")
                    .label(if is_open {
                        "Collapse folder"
                    } else {
                        "Expand folder"
                    })
                    .focusable(true)
                    .size(13.0, 13.0)
                    .center()
                    .on_press(move |s: &mut State, _: &mut Tx| s.toggle_folder_open(id))
                    .child(
                        text(if is_open { "⌄" } else { "›" })
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(icon(&icons::FOLDER, 13.0).color(color))
            .child(content);
    }

    row()
        .key(format!("folder-{id}"))
        .role("treeitem")
        .label(format!("Folder {name}"))
        .focusable(true)
        .w_full()
        .h(24.0)
        .px(8.0)
        .pl(8.0 + depth * 13.0)
        .center_y()
        .radius(5.0)
        .fill(if selected || s.payload_hover_folder == Some(id) {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .accepts_payload(|_: &State, payload: &DragPayload| {
            payload.is::<SnippetDrag>() || payload.is::<FolderDrag>()
        })
        .on_payload_hover(
            move |s: &mut State, hover, tx: &mut Tx| match hover.phase() {
                PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                    s.payload_hover_folder = Some(id);
                    let collapsed = s
                        .vault
                        .folders()
                        .iter()
                        .any(|folder| folder.id == id && folder.is_open == 0);
                    if collapsed
                        && s.folder_expand_deadline
                            .is_none_or(|(current, _)| current != id)
                    {
                        let deadline = tx.clock() + 0.6;
                        s.folder_expand_deadline = Some((id, deadline));
                        tx.wake_at(deadline);
                    }
                }
                PayloadHoverPhase::Leave => {
                    if s.payload_hover_folder == Some(id) {
                        s.payload_hover_folder = None;
                    }
                    if s.folder_expand_deadline
                        .is_some_and(|(current, _)| current == id)
                    {
                        s.folder_expand_deadline = None;
                    }
                }
            },
        )
        .on_payload_drop_as(move |s: &mut State, drag: &SnippetDrag, _, _: &mut Tx| {
            s.move_snippets_to_folder(&drag.0, Some(id));
        })
        .on_payload_drop_as(move |s: &mut State, drag: &FolderDrag, point, _: &mut Tx| {
            let position = if point.y < point.h * 0.25 {
                FolderDropPosition::Before
            } else if point.y > point.h * 0.75 {
                FolderDropPosition::After
            } else {
                FolderDropPosition::Center
            };
            s.move_folders_relative(&drag.0, id, position);
        })
        .on_drag_payload(move |_: &State| {
            Some(DragPayload::tagged(
                "masscode/folders",
                FolderDrag(vec![id]),
            ))
        })
        .drag_preview_label(name.clone())
        .on_press(move |s: &mut State, _: &mut Tx| s.select_folder(id))
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if let Some(folder) = s
                .vault
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .cloned()
            {
                s.editing_folder = Some(id);
                s.folder_name_edit.replace_text(folder.name);
                tx.focus(format!("folder-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_folder(id);
            tx.popup_menu(
                folder_context_menu(&menu_name, &default_language, has_custom_icon),
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("new-folder") => {
                        if let Some(child) = s.create_folder_and_edit(Some(id)) {
                            tx.focus(format!("folder-rename-{child}"), true);
                        }
                    }
                    Some("rename") => {
                        if let Some(folder) = s
                            .vault
                            .folders()
                            .iter()
                            .find(|folder| folder.id == id)
                            .cloned()
                        {
                            s.editing_folder = Some(id);
                            s.folder_name_edit.replace_text(folder.name);
                            tx.focus(format!("folder-rename-{id}"), true);
                        }
                    }
                    Some("delete") => s.confirm_action = Some(ConfirmAction::DeleteFolder(id)),
                    Some("remove-custom-icon") => {
                        if let Err(error) = s.vault.update_folder(
                            id,
                            FolderPatch {
                                icon: Some(None),
                                ..FolderPatch::default()
                            },
                        ) {
                            s.status = format!("Remove folder icon failed: {error}");
                        }
                    }
                    Some(language) if languages::display_name(language).is_some() => {
                        s.set_folder_default_language(id, language);
                    }
                    _ => {}
                },
            );
        })
        .child(content_row)
}

fn folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .vault
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .cloned()
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        rows.push(folder_sidebar_row(s, &folder, depth));
        if folder.is_open == 1 {
            rows.extend(folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

fn sidebar(s: &State) -> El {
    if s.sidebar_hidden {
        return col()
            .key("sidebar")
            .w(0.0)
            .h_full()
            .fill(Color::TRANSPARENT);
    }

    let snippets = s.vault.snippets();
    let inbox_count = snippets
        .iter()
        .filter(|snippet| snippet.is_deleted == 0 && snippet.folder_id.is_none())
        .count();
    let favorites_count = snippets
        .iter()
        .filter(|snippet| snippet.is_deleted == 0 && snippet.is_favorites == 1)
        .count();
    let all_count = snippets
        .iter()
        .filter(|snippet| snippet.is_deleted == 0)
        .count();

    let library_rows = col()
        .key("library-rows")
        .w_full()
        .gap(1.0)
        .child(
            sidebar_row(
                "library-inbox".into(),
                &icons::INBOX,
                "Inbox".into(),
                s.selected_folder.is_none()
                    && s.selected_tag.is_none()
                    && s.library_mode == LibraryMode::Inbox,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Inbox),
            )
            .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<SnippetDrag>())
            .on_payload_drop_as(|s: &mut State, drag: &SnippetDrag, _, _: &mut Tx| {
                s.move_snippets_to_folder(&drag.0, None);
            })
            .child(
                text(inbox_count.to_string())
                    .font(type_::LABEL)
                    .color(MC.faint),
            ),
        )
        .child(
            sidebar_row(
                "library-favorites".into(),
                &icons::STAR,
                "Favorites".into(),
                s.selected_folder.is_none()
                    && s.selected_tag.is_none()
                    && s.library_mode == LibraryMode::Favorites,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Favorites),
            )
            .child(
                text(favorites_count.to_string())
                    .font(type_::LABEL)
                    .color(MC.faint),
            ),
        )
        .child(
            sidebar_row(
                "library-all".into(),
                &icons::LIBRARY,
                "All Snippets".into(),
                s.selected_folder.is_none()
                    && s.selected_tag.is_none()
                    && s.library_mode == LibraryMode::All,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::All),
            )
            .child(
                text(all_count.to_string())
                    .font(type_::LABEL)
                    .color(MC.faint),
            ),
        )
        .child(trash_sidebar_row(s));

    let mut folder_col = col().key("folder-rows").w_full().gap(1.0);
    for row_el in folder_rows(s, None, 0.0) {
        folder_col = folder_col.child(row_el);
    }

    let mut tag_col = col().key("tag-rows").w_full().gap(1.0);
    for tag in s.vault.tags() {
        tag_col = tag_col.child(tag_sidebar_row(s, tag));
    }

    col()
        .key("sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(if s.sidebar_hidden {
            Color::TRANSPARENT
        } else {
            MC.sidebar
        })
        .px(5.0)
        .py(8.0)
        .gap(2.0)
        .child(
            row()
                .key("sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text("Code Snippets")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "import-vault".into(),
                    &icons::UPLOAD,
                    "Import",
                    |s: &mut State, _: &mut Tx| s.open_snippet_import_dialog(),
                )),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(8.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text("LIBRARY")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(library_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(sidebar_heading("FOLDERS", "add-folder"))
                        .child(folder_col),
                ),
        )
        .child(divider_horizontal("sidebar-tags-divider"))
        .child(
            col()
                .w_full()
                .h(180.0)
                .gap(1.0)
                .py(4.0)
                .child(
                    text("TAGS")
                        .font(type_::SECTION)
                        .color(MC.faint)
                        .px(8.0)
                        .h(24.0),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(tag_col),
                ),
        )
        .child(
            row()
                .key("sidebar-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn format_date(ms: u64) -> String {
    Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map_or_else(|| "-".into(), |date| date.format("%d.%m.%Y").to_string())
}

fn snippet_context_menu(favorited: bool, in_trash: bool) -> PopupMenu {
    let mut menu = PopupMenu::new();
    if !in_trash {
        menu = menu
            .item(PopupItem::new(
                "favorite",
                if favorited {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            ))
            .separator()
            .item(PopupItem::new("reveal", "Reveal in File Manager"))
            .item(PopupItem::new("copy", "Copy Snippet"))
            .item(PopupItem::new("copy-link", "Copy Snippet Link"))
            .separator()
            .item(PopupItem::new("duplicate", "Duplicate"));
    }
    menu = menu.item(PopupItem::new(
        "trash",
        if in_trash { "Delete" } else { "Move to Trash" },
    ));
    if in_trash {
        menu = menu.item(PopupItem::new("restore", "Restore"));
    }
    menu
}

fn snippet_row_content(snippet: &scripta_core::Snippet, location: &str, compact: bool) -> El {
    if compact {
        return row()
            .w_full()
            .center_y()
            .gap(6.0)
            .child(
                text(snippet.name.clone())
                    .font(type_::BODY)
                    .color(MC.text_strong)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(if snippet.is_favorites == 1 {
                icon(&icons::STAR, 12.0).color(rgb(230, 190, 80))
            } else {
                text("").font(type_::LABEL)
            })
            .child(
                text(format_date(snippet.created_at))
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .shrink(),
            );
    }
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(snippet.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(if snippet.is_favorites == 1 {
                    icon(&icons::STAR, 12.0).color(rgb(230, 190, 80))
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(location.to_string())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .grow(1.0),
                )
                .child(
                    text(format_date(snippet.created_at))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn snippet_row(s: &State, index: usize) -> El {
    let snippet = &s.visible[index];
    let id = snippet.id;
    let selected = s.selected_snippets.contains(&id) || s.selected_snippet == Some(id);
    let location = snippet
        .folder_id
        .and_then(|folder_id| {
            s.vault
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
        })
        .map_or_else(
            || {
                if snippet.is_deleted == 1 {
                    "Trash".into()
                } else {
                    "Inbox".into()
                }
            },
            |folder| folder.name.clone(),
        );
    let favorited = snippet.is_favorites == 1;
    let in_trash = s.library_mode == LibraryMode::Trash;
    let compact = s.preferences.preferences().compact_list_mode;
    let card = col()
        .key(format!("snippet-card-{id}"))
        .role("listitem")
        .label(snippet.name.clone())
        .focusable(true)
        .w_full()
        .h_full()
        .px(10.0)
        .py(if compact { 3.0 } else { 7.0 })
        .gap(if compact { 0.0 } else { 6.0 })
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_drag_payload(move |s: &State| {
            let ids = if s.selected_snippets.len() > 1 && s.selected_snippets.contains(&id) {
                s.selected_snippets.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged("masscode/snippets", SnippetDrag(ids)))
        })
        .drag_preview_label(snippet.name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_snippet_click(id, tx))
        .on_key(
            move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Backspace | Key::Delete => {
                    let ids = s.action_target_ids(id);
                    if in_trash {
                        s.confirm_action = Some(ConfirmAction::DeleteSnippets(ids));
                    } else {
                        s.trash_or_restore(&ids, true);
                    }
                    true
                }
                Key::Down => {
                    s.move_snippet_selection(1, tx);
                    true
                }
                Key::Up => {
                    s.move_snippet_selection(-1, tx);
                    true
                }
                _ => false,
            },
        )
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            if !s.selected_snippets.contains(&id) {
                s.select_snippet(id);
            }
            tx.popup_menu(
                snippet_context_menu(favorited, in_trash),
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("favorite") => {
                        let favorite = u8::from(s.library_mode != LibraryMode::Favorites);
                        let ids = s.action_target_ids(id);
                        s.set_favorite_for(&ids, favorite);
                    }
                    Some("trash") if in_trash => {
                        let ids = s.action_target_ids(id);
                        s.confirm_action = Some(ConfirmAction::DeleteSnippets(ids));
                    }
                    Some("trash") => {
                        let ids = s.action_target_ids(id);
                        s.trash_or_restore(&ids, true);
                    }
                    Some("restore") => {
                        let ids = s.action_target_ids(id);
                        s.trash_or_restore(&ids, false);
                    }
                    Some("reveal") => s.reveal_current_in_file_manager(),
                    Some("duplicate") => {
                        s.duplicate_current();
                        tx.focus("snippet-name", true);
                    }
                    Some("copy") => {
                        if let Some(snippet) = s.selected()
                            && let Some(fragment) = snippet.fragments.first()
                        {
                            tx.copy(fragment.value.clone());
                            s.status = "Snippet copied".into();
                        }
                    }
                    Some("copy-link") => {
                        if let Some(snippet) = s.selected() {
                            tx.copy(format!("masscode://goto?snippetId={}", snippet.id));
                            s.status = "Snippet link copied".into();
                        }
                    }
                    _ => {}
                },
            );
        })
        .child(snippet_row_content(snippet, &location, compact));
    col()
        .key(format!("snippet-row-{id}"))
        .w_full()
        .h(if compact { 37.0 } else { 61.0 })
        .px(8.0)
        .child(card.h(if compact { 36.0 } else { 60.0 }))
        .child(row().h(1.0).w_full().fill(if selected {
            Color::TRANSPARENT
        } else {
            MC.border
        }))
}

fn search_placeholder(s: &State) -> String {
    if let Some(id) = s.selected_folder {
        if let Some(folder) = s.vault.folders().iter().find(|folder| folder.id == id) {
            return format!("Search in {}", folder.name);
        }
    }
    match s.library_mode {
        LibraryMode::Inbox => "Search in Inbox".into(),
        LibraryMode::Favorites => "Search in Favorites".into(),
        LibraryMode::All => "Search in All Snippets".into(),
        LibraryMode::Trash => "Search in Trash".into(),
    }
}

fn snippet_list(s: &State) -> El {
    let placeholder = search_placeholder(s);
    let search = text_input(&s.query, type_::BODY)
        .key("search")
        .label("Search snippets")
        .placeholder(placeholder, MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(0.0)
        .grow(1.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            if s.query.text.is_empty() {
                s.search_deadline = None;
                s.refresh_visible();
            } else {
                let deadline = tx.clock() + 0.2;
                s.search_deadline = Some(deadline);
                tx.wake_at(deadline);
            }
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Down => {
                s.move_snippet_selection(1, tx);
                true
            }
            Key::Up => {
                s.move_snippet_selection(-1, tx);
                true
            }
            Key::Escape => {
                s.query.replace_text("");
                s.search_deadline = None;
                s.refresh_visible();
                true
            }
            _ => false,
        });

    let rows = col()
        .key("snippet-rows")
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible.len(),
            61.0,
            |s: &State, index| format!("snippet-{}", s.visible[index].id).into(),
            move |s: &State, index| snippet_row(s, index),
        );

    col()
        .key("snippet-list")
        .w(s.list_width)
        .h_full()
        .fill(MC.list)
        .child(
            row()
                .key("snippet-list-search")
                .w_full()
                .h(37.0)
                .px(10.0)
                .center_y()
                .gap(7.0)
                .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
                .child(search)
                .child(if s.query.text.is_empty() {
                    text("").font(type_::LABEL)
                } else {
                    small_icon_button(
                        "clear-search".into(),
                        &icons::X,
                        "Clear search",
                        |s: &mut State, _: &mut Tx| {
                            s.query.replace_text("");
                            s.search_deadline = None;
                            s.refresh_visible();
                        },
                    )
                })
                .child(small_icon_button(
                    "cycle-sort-field".into(),
                    &icons::TEXT,
                    "Cycle sort field",
                    |s: &mut State, _: &mut Tx| s.cycle_sort_field(),
                ))
                .child(small_icon_button(
                    "toggle-sort-order".into(),
                    if s.order == ContentSortOrder::Asc {
                        &icons::CHEVRON_UP
                    } else {
                        &icons::CHEVRON_DOWN
                    },
                    "Toggle sort order",
                    |s: &mut State, _: &mut Tx| s.toggle_sort_order(),
                ))
                .child(small_icon_button(
                    "new-snippet".into(),
                    &icons::PLUS,
                    "New snippet",
                    |s: &mut State, tx: &mut Tx| {
                        s.new_snippet();
                        tx.focus("snippet-name", true);
                    },
                )),
        )
        .child(divider_horizontal("list-header-divider"))
        .child(if s.visible.is_empty() {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(text("No snippets").font(type_::BODY).color(MC.muted))
        } else {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
        })
}

fn syntax_color(token: &str) -> Color {
    if token.starts_with("comment") {
        rgb(106, 153, 85)
    } else if token.starts_with("string") {
        rgb(206, 145, 120)
    } else if token.starts_with("number") || token.starts_with("constant") {
        rgb(181, 206, 168)
    } else if token.starts_with("keyword") || token.starts_with("control") {
        rgb(87, 157, 211)
    } else if token.starts_with("type")
        || token.starts_with("entity")
        || token.starts_with("constructor")
    {
        rgb(78, 201, 176)
    } else if token.starts_with("function") || token.starts_with("support.function") {
        rgb(220, 220, 170)
    } else if token.starts_with("property")
        || token.starts_with("attribute")
        || token.starts_with("variable")
    {
        rgb(156, 220, 254)
    } else if token.starts_with("operator") || token.starts_with("punctuation") {
        rgb(212, 212, 212)
    } else {
        MC.text
    }
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
    static HIGHLIGHT_CACHE: RefCell<Option<(u64, String, Vec<Span>)>> = const { RefCell::new(None) };
}

fn syntax_spans(source: &str, language: &str) -> Vec<Span> {
    let normalized = match language {
        "plain_text" | "plaintext" | "text" => "text",
        "shell" => "bash",
        other => other,
    };
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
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

fn line_col(source: &str, position: usize) -> (usize, usize) {
    let position = position.min(source.len());
    let before = &source[..position];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(1, |tail| tail.chars().count() + 1);
    (line, column)
}

fn fragment_tab(
    s: &State,
    fragment: &scripta_core::Fragment,
    selected: bool,
    can_delete: bool,
) -> El {
    let id = fragment.id;
    let label = fragment.label.clone();
    let menu_label = label.clone();
    let editing = s.editing_fragment == Some(id);
    let fragments = s
        .selected()
        .map_or_default(|snippet| snippet.fragments.clone());
    let index = fragments
        .iter()
        .position(|candidate| candidate.id == id)
        .unwrap_or_default();
    let widths = fragments
        .iter()
        .map(|fragment| (fragment.label.chars().count() as f32 * 7.0 + 32.0).max(44.0))
        .collect::<Vec<_>>();
    let mut next_x = 0.0;
    let centers = widths
        .iter()
        .map(|width| {
            let center = next_x + width / 2.0;
            next_x += width + 4.0;
            center
        })
        .collect::<Vec<_>>();
    let key = format!("fragment-tab-{id}");
    let base = row()
        .key(key)
        .role("tab")
        .label(label.clone())
        .focusable(true)
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .radius(5.0)
        .fill(if selected {
            MC.hover
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_fragment(id))
        .on_drag(
            move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| match d.phase {
                Phase::Down => d.data = index as f32,
                Phase::Move => {
                    if d.dy.abs() > 24.0 || centers.is_empty() {
                        d.data = -1.0;
                    } else {
                        let x = centers.get(index).copied().unwrap_or_default() + d.dx;
                        d.data = centers
                            .iter()
                            .enumerate()
                            .min_by(|(_, left), (_, right)| {
                                (*left - x).abs().total_cmp(&(*right - x).abs())
                            })
                            .map_or(index, |(target, _)| target)
                            as f32;
                    }
                }
                Phase::Up if !d.cancelled() && d.data >= 0.0 => {
                    s.reorder_fragment(id, d.data as usize);
                }
                Phase::Up => {}
            },
        )
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            let label = s.selected().and_then(|snippet| {
                snippet
                    .fragments
                    .iter()
                    .find(|fragment| fragment.id == id)
                    .map(|fragment| fragment.label.clone())
            });
            if let Some(label) = label {
                s.fragment_label_edit.replace_text(label);
                s.editing_fragment = Some(id);
                tx.focus(format!("fragment-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_fragment(id);
            let menu = PopupMenu::new()
                .item(PopupItem::new("rename", format!("Rename \"{menu_label}\"")))
                .separator()
                .item(
                    PopupItem::new("delete", format!("Delete \"{menu_label}\""))
                        .enabled(can_delete),
                );
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("rename") => {
                        let meta = s.selected().and_then(|snippet| {
                            snippet
                                .fragments
                                .iter()
                                .find(|fragment| fragment.id == id)
                                .map(|fragment| (fragment.label.clone(), fragment.language.clone()))
                        });
                        if let Some((label, language)) = meta {
                            s.fragment_label_edit.replace_text(label);
                            s.fragment_language_edit.replace_text(language);
                            s.editing_fragment = Some(id);
                            tx.focus(format!("fragment-rename-{id}"), true);
                        }
                    }
                    Some("delete") => {
                        if let Some(id) = s.selected_fragment {
                            s.confirm_action = Some(ConfirmAction::DeleteFragment(id));
                        }
                    }
                    _ => {}
                },
            );
        });

    if editing {
        base.child(
            text_input(&s.fragment_label_edit, type_::BODY)
                .key(format!("fragment-rename-{id}"))
                .label("Fragment name")
                .single_line()
                .color(MC.text_strong)
                .w((label.chars().count().max(4) as f32 * 8.0).clamp(48.0, 180.0))
                .h(18.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.fragment_label_edit)
                .on_submit(|s: &mut State, _: &mut Tx| s.apply_fragment_meta()),
        )
    } else {
        base.child(text(label).font(type_::BODY).color(if selected {
            MC.text_strong
        } else {
            MC.muted
        }))
    }
}

fn editor_description(s: &State, snippet: &Snippet) -> El {
    let visible = s.show_description || snippet.description.is_some();
    if !visible {
        return col().key("editor-description-empty").h(0.0);
    }
    col()
        .key("editor-description")
        .w_full()
        .px(8.0)
        .py(3.0)
        .child(
            text_input(&s.description_edit, type_::BODY)
                .key("snippet-description")
                .label("Snippet description")
                .placeholder("Description", MC.faint)
                .color(MC.muted)
                .w_full()
                .min_h(24.0)
                .max_h(90.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.description_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| {
                    s.dirty = true;
                    s.save_retry_attempts = 0;
                    let deadline = tx.clock() + 0.5;
                    s.dirty_deadline = Some(deadline);
                    tx.wake_at(deadline);
                    s.status = "Unsaved changes".into();
                }),
        )
        .child(row().h(1.0).w_full().fill(MC.border))
}

fn editor_tags(s: &State, snippet: &Snippet) -> El {
    let mut chips = row().key("snippet-tag-chips").center_y().gap(4.0);
    for tag_id in &snippet.tags {
        let Some(tag) = s.vault.tags().iter().find(|tag| tag.id == *tag_id) else {
            continue;
        };
        let tag_id = tag.id;
        chips = chips.child(
            row()
                .key(format!("snippet-tag-{tag_id}"))
                .h(18.0)
                .px(6.0)
                .center_y()
                .gap(4.0)
                .radius(3.0)
                .fill(MC.selected)
                .child(text(tag.name.clone()).font(type_::LABEL).color(MC.text))
                .child(
                    row()
                        .key(format!("remove-tag-{tag_id}"))
                        .role("button")
                        .label(format!("Remove tag {}", tag.name))
                        .focusable(true)
                        .size(12.0, 12.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.remove_tag_from_current(tag_id);
                        })
                        .child(icon(&icons::X, 9.0).color(MC.muted)),
                ),
        );
    }

    let input = text_input(&s.tag_edit, type_::LABEL)
        .key("snippet-tags-input")
        .label("Add tag")
        .placeholder(
            if snippet.tags.is_empty() {
                "Add tag..."
            } else {
                ""
            },
            MC.faint,
        )
        .single_line()
        .color(MC.text)
        .w(0.0)
        .grow(1.0)
        .min_w(90.0)
        .h(20.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.tag_edit)
        .on_input_change(|s: &mut State, _: &mut Tx| s.tag_backspace_armed = false)
        .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            if ev.key != Key::Backspace || !s.tag_edit.text.is_empty() {
                if ev.key != Key::Backspace {
                    s.tag_backspace_armed = false;
                }
                return false;
            }
            let Some(snippet) = s.selected().cloned() else {
                return false;
            };
            let Some(tag_id) = snippet.tags.last().copied() else {
                return false;
            };
            if s.tag_backspace_armed {
                s.tag_backspace_armed = false;
                s.remove_tag_from_current(tag_id);
            } else {
                s.tag_backspace_armed = true;
            }
            true
        })
        .on_focus_change(|s: &mut State, focused, tx: &mut Tx| {
            s.tag_input_focused = focused;
            if focused {
                s.tag_suggestions_open = true;
                s.tag_close_deadline = None;
            } else if s.tag_suggestions_open && !s.tag_edit.text.trim().is_empty() {
                let deadline = tx.clock() + 0.2;
                s.tag_close_deadline = Some(deadline);
                tx.wake_at(deadline);
            } else {
                s.tag_suggestions_open = false;
            }
        })
        .on_submit(|s: &mut State, _: &mut Tx| s.submit_tag());

    row()
        .key("editor-tags")
        .w_full()
        .h(30.0)
        .px(10.0)
        .center_y()
        .gap(4.0)
        .child(chips)
        .child(input)
}

fn editor_header(s: &State, snippet: &Snippet) -> El {
    let mut tabs = row().key("fragment-tabs").center_y().gap(2.0);
    for fragment in &snippet.fragments {
        tabs = tabs.child(fragment_tab(
            s,
            fragment,
            s.selected_fragment == Some(fragment.id),
            snippet.fragments.len() > 1,
        ));
    }
    tabs = tabs.child(small_icon_button(
        "add-fragment".into(),
        &icons::PLUS,
        "Add fragment",
        |s: &mut State, _: &mut Tx| s.add_fragment(),
    ));

    let name = text_input(&s.name_edit, type_::BODY)
        .key("snippet-name")
        .label("Snippet name")
        .placeholder("Untitled snippet", MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(340.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.name_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.rename_current());

    col()
        .key("editor-header")
        .w_full()
        .child(
            row()
                .w_full()
                .h(36.0)
                .px(12.0)
                .center_y()
                .gap(4.0)
                .child(name)
                .child(spacer())
                .child(small_icon_button(
                    "editor-image".into(),
                    &icons::IMAGE,
                    "Screenshot preview",
                    |s: &mut State, _: &mut Tx| {
                        s.status = "Screenshot preview is not ported yet".into()
                    },
                ))
                .child(small_icon_button(
                    "editor-description".into(),
                    &icons::TEXT,
                    "Add description",
                    |s: &mut State, _: &mut Tx| s.toggle_preferred_descriptions(),
                ))
                .child(small_icon_button(
                    "toggle-sidebar".into(),
                    &icons::PANEL_LEFT,
                    "Hide sidebar",
                    |s: &mut State, _: &mut Tx| s.toggle_primary_sidebar(),
                ))
                .child(small_icon_button(
                    "toggle-secondary".into(),
                    &icons::PANEL_RIGHT,
                    "Secondary sidebar",
                    |s: &mut State, _: &mut Tx| {
                        s.status = "AI secondary sidebar is not ported yet".into()
                    },
                )),
        )
        .child(divider_horizontal("editor-title-divider"))
        .child(
            row()
                .w_full()
                .h(32.0)
                .px(8.0)
                .center_y()
                .child(tabs)
                .child(spacer())
                .child(
                    text(if s.dirty { "Unsaved" } else { "" })
                        .font(type_::LABEL)
                        .color(if s.dirty { MC.accent } else { MC.faint }),
                ),
        )
        .child(divider_horizontal("editor-tabs-divider"))
        .child(editor_description(s, snippet))
        .child(editor_tags(s, snippet))
}

fn editor_footer(s: &State, snippet: &Snippet) -> El {
    let fragment = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first());
    let language_value = fragment
        .map_or("plain_text", |fragment| fragment.language.as_str())
        .to_string();
    let language = languages::display_name(&language_value).map_or_else(
        || {
            let lower = language_value.replace('_', " ");
            let mut chars = lower.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().collect::<String>() + chars.as_str()
            })
        },
        str::to_string,
    );
    let (line, column) = line_col(&s.editor.text, s.editor.focus);
    col()
        .key("editor-footer")
        .w_full()
        .child(divider_horizontal("editor-footer-divider"))
        .child(
            row()
                .w_full()
                .h(22.0)
                .px(12.0)
                .center_y()
                .child(
                    row()
                        .key("language-picker")
                        .role("button")
                        .label(format!("Select language, current {language}"))
                        .focusable(true)
                        .h(20.0)
                        .px(4.0)
                        .center_y()
                        .radius(3.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.language_picker_open = !s.language_picker_open;
                            if s.language_picker_open {
                                s.language_query.replace_text("");
                                s.language_picker_index = 0;
                                tx.focus("language-search", false);
                            }
                        })
                        .child(text(language).font(type_::LABEL).color(MC.faint).grow(1.0)),
                )
                .child(spacer())
                .child(
                    text(format!("Ln {line}, Col {column}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn content_search_panel(s: &State) -> El {
    let count = s.content_search_matches.len();
    let current = s.content_search_index.map_or(0, |index| index + 1);
    let input = text_input(&s.content_search_query, type_::BODY)
        .key("content-search-input")
        .label("Search in snippet")
        .placeholder("Search in snippet...", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .single_line()
        .w_full()
        .h(28.0)
        .px(4.0)
        .on_edit(|s: &mut State| &mut s.content_search_query)
        .on_input_change(|s: &mut State, _: &mut Tx| {
            s.refresh_content_search(true);
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Escape => {
                s.close_content_search();
                tx.focus("snippet-editor", false);
                true
            }
            Key::Enter => {
                let direction = if ev.mods.shift { -1 } else { 1 };
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + direction);
                true
            }
            Key::Down => {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + 1);
                true
            }
            Key::Up => {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current - 1);
                true
            }
            _ => false,
        });

    row()
        .key("content-search-panel")
        .role("search")
        .w_full()
        .h(36.0)
        .px(8.0)
        .center_y()
        .gap(4.0)
        .fill(MC.editor)
        .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
        .child(row().grow(1.0).min_w(0.0).center_y().child(input))
        .child(
            row().w(48.0).center().child(
                text(format!("{current} / {count}"))
                    .font(type_::LABEL)
                    .color(MC.muted),
            ),
        )
        .child(small_icon_button(
            "content-search-previous".into(),
            &icons::CHEVRON_UP,
            "Previous match",
            |s: &mut State, _: &mut Tx| {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current - 1);
            },
        ))
        .child(small_icon_button(
            "content-search-next".into(),
            &icons::CHEVRON_DOWN,
            "Next match",
            |s: &mut State, _: &mut Tx| {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + 1);
            },
        ))
        .child(small_icon_button(
            "content-search-close".into(),
            &icons::X,
            "Close search",
            |s: &mut State, tx: &mut Tx| {
                s.close_content_search();
                tx.focus("snippet-editor", false);
            },
        ))
}

fn detail(s: &State) -> El {
    let Some(snippet) = s.selected().cloned() else {
        return col()
            .key("empty-detail")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("No snippet selected")
                    .font(type_::TITLE)
                    .color(MC.text),
            )
            .child(
                text("Create a snippet or choose one from the list.")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };

    let language = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
        .map_or("text", |fragment| fragment.language.as_str());
    let spans = syntax_spans(&s.editor.text, language);
    let search_highlights = if s.content_search_open {
        s.content_search_matches
            .iter()
            .enumerate()
            .map(|(index, (start, end))| {
                let highlight =
                    TextHighlight::new(*start..*end, rgb(255, 236, 61)).color(rgb(0, 0, 0));
                if Some(index) == s.content_search_index {
                    highlight.ring(MC.text_strong, 1.0)
                } else {
                    highlight
                }
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let editor = text_input(&s.editor, type_::BODY.mono().lh(20.0))
        .key("snippet-editor")
        .label("Snippet editor")
        .placeholder("", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .py(8.0)
        .fill(MC.editor)
        .return_inserts_newline(true)
        .spans(spans)
        .text_highlights(search_highlights)
        .rich_style(RichStyle {
            code_bg: Color::TRANSPARENT,
            code_block_bg: Color::TRANSPARENT,
            ..RichStyle::default()
        })
        .code_block_style(
            CodeBlockStyle::new()
                .line_numbers(true)
                .padding(0.0, 0.0)
                .spacing(0.0)
                .line_number_color(MC.faint)
                .gutter_divider(Color::TRANSPARENT),
        )
        .on_edit(|s: &mut State| &mut s.editor)
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            s.dirty = true;
            s.save_retry_attempts = 0;
            let deadline = tx.clock() + 0.5;
            s.dirty_deadline = Some(deadline);
            tx.wake_at(deadline);
            s.status = "Unsaved changes".into();
            if s.content_search_open {
                s.refresh_content_search(false);
            }
        });

    let mut detail = col()
        .key("detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(editor_header(s, &snippet));
    if s.content_search_open {
        detail = detail.child(content_search_panel(s));
    }
    detail.child(editor).child(editor_footer(s, &snippet))
}

fn note_library_context_menu(can_undo_cleanup: bool) -> PopupMenu {
    PopupMenu::new()
        .item(PopupItem::new(
            "cleanup-completed",
            "Clean Up Completed Tasks",
        ))
        .item(PopupItem::new("undo-cleanup", "Undo Last Cleanup").enabled(can_undo_cleanup))
        .separator()
        .item(PopupItem::new("empty-trash", "Empty Trash"))
}

fn note_library_context_pick(s: &mut State, picked: Option<&str>) {
    match picked.as_deref() {
        Some("cleanup-completed") => {
            s.confirm_action = Some(ConfirmAction::CleanupCompletedTasks);
        }
        Some("undo-cleanup") => s.undo_task_cleanup(),
        Some("empty-trash") => {
            s.confirm_action = Some(ConfirmAction::EmptyNoteTrash);
        }
        _ => {}
    }
}

fn note_library_rows(s: &State) -> El {
    col()
        .key("note-library-rows")
        .w_full()
        .gap(1.0)
        .child(sidebar_row(
            "note-library-inbox".into(),
            &icons::INBOX,
            format!(
                "Inbox  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        is_inbox: Some(true),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::Inbox && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Inbox),
        ))
        .child(sidebar_row(
            "note-library-favorites".into(),
            &icons::STAR,
            format!(
                "Favorites  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        is_favorites: Some(1),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::Favorites && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Favorites),
        ))
        .child(sidebar_row(
            "note-library-all".into(),
            &icons::LIBRARY,
            format!(
                "All Notes  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::All && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::All),
        ))
        .child(
            sidebar_row(
                "note-library-tasks".into(),
                &icons::CHECK,
                format!(
                    "Tasks  {}",
                    s.notes
                        .search(&NoteQuery {
                            is_deleted: Some(0),
                            property_type: Some("task".into()),
                            ..NoteQuery::default()
                        })
                        .len()
                ),
                s.note_library_mode == NoteLibraryMode::Tasks && s.selected_note_folder.is_none(),
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Tasks),
            )
            .on_secondary_press(|s: &mut State, press, tx: &mut Tx| {
                tx.popup_menu(
                    note_library_context_menu(!s.task_cleanup_receipt.is_empty()),
                    press,
                    |s: &mut State, picked, _: &mut Tx| note_library_context_pick(s, picked),
                );
            }),
        )
        .child(sidebar_row(
            "note-library-today".into(),
            &icons::CALENDAR,
            format!(
                "Today  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        property_type: Some("task".into()),
                        property_due: Some("today".into()),
                        property_status_not: Some("done".into()),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::Today && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Today),
        ))
        .child(sidebar_row(
            "note-library-upcoming".into(),
            &icons::CLOCK,
            format!(
                "Upcoming  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        property_type: Some("task".into()),
                        property_due: Some("upcoming".into()),
                        property_status_not: Some("done".into()),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::Upcoming && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Upcoming),
        ))
        .child(sidebar_row(
            "note-library-completed".into(),
            &icons::CHECK,
            format!(
                "Completed  {}",
                s.notes
                    .search(&NoteQuery {
                        is_deleted: Some(0),
                        property_type: Some("task".into()),
                        property_status: Some("done".into()),
                        ..NoteQuery::default()
                    })
                    .len()
            ),
            s.note_library_mode == NoteLibraryMode::Completed && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Completed),
        ))
        .child(
            sidebar_row(
                "note-library-trash".into(),
                &icons::TRASH,
                format!(
                    "Trash  {}",
                    s.notes
                        .search(&NoteQuery {
                            is_deleted: Some(1),
                            ..NoteQuery::default()
                        })
                        .len()
                ),
                s.note_library_mode == NoteLibraryMode::Trash,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Trash),
            )
            .on_secondary_press(|s: &mut State, press, tx: &mut Tx| {
                tx.popup_menu(
                    note_library_context_menu(!s.task_cleanup_receipt.is_empty()),
                    press,
                    |s: &mut State, picked, _: &mut Tx| note_library_context_pick(s, picked),
                );
            }),
        )
}

fn note_folder_sidebar_row(s: &State, folder: &scripta_core::Folder, depth: f32) -> El {
    let id = folder.id;
    let name = folder.name.clone();
    let selected = s.selected_note_folder == Some(id);
    let editing = s.editing_note_folder == Some(id);
    let icon_value = folder.icon.clone();
    let has_custom_icon = icon_value.is_some();
    let menu_icon = icon_value.clone().unwrap_or_default();
    let has_children = s
        .notes
        .folders()
        .iter()
        .any(|candidate| candidate.parent_id == Some(id));
    let is_open = folder.is_open == 1;

    let content: El = if editing {
        text_input(&s.folder_name_edit, type_::BODY)
            .key(format!("note-folder-rename-{id}"))
            .label(format!("Rename note folder {name}"))
            .single_line()
            .color(MC.text_strong)
            .grow(1.0)
            .h(18.0)
            .fill(Color::TRANSPARENT)
            .on_edit(|s: &mut State| &mut s.folder_name_edit)
            .on_submit(move |s: &mut State, _: &mut Tx| s.rename_note_folder(id))
            .into()
    } else {
        text(name.clone())
            .font(type_::BODY)
            .color(if selected { MC.text_strong } else { MC.text })
            .grow(1.0)
            .shrink()
            .truncate()
            .into()
    };

    let icon_el: El = if let Some(emoji) = icon_value
        .as_deref()
        .and_then(|icon| icon.strip_prefix("emoji:"))
    {
        text(emoji.to_string()).font(type_::BODY).into()
    } else {
        icon(&icons::FOLDER, 15.0)
            .color(if selected { MC.accent } else { MC.muted })
            .into()
    };

    row()
        .key(format!("note-folder-{id}"))
        .role("treeitem")
        .label(format!("Folder {name}"))
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0)
        .pl(8.0 + depth * 13.0)
        .center_y()
        .gap(8.0)
        .radius(6.0)
        .fill(if selected || s.payload_hover_note_folder == Some(id) {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .accepts_payload(|_: &State, payload: &DragPayload| {
            payload.is::<NoteDrag>() || payload.is::<NoteFolderDrag>()
        })
        .on_payload_hover(
            move |s: &mut State, hover, _: &mut Tx| match hover.phase() {
                PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                    s.payload_hover_note_folder = Some(id);
                }
                PayloadHoverPhase::Leave => {
                    if s.payload_hover_note_folder == Some(id) {
                        s.payload_hover_note_folder = None;
                    }
                }
            },
        )
        .on_payload_drop_as(move |s: &mut State, drag: &NoteDrag, _, _: &mut Tx| {
            for note_id in &drag.0 {
                s.move_note_to_folder(*note_id, Some(id));
            }
            s.payload_hover_note_folder = None;
        })
        .on_payload_drop_as(
            move |s: &mut State, drag: &NoteFolderDrag, point, _: &mut Tx| {
                let position = if point.y < point.h * 0.25 {
                    FolderDropPosition::Before
                } else if point.y > point.h * 0.75 {
                    FolderDropPosition::After
                } else {
                    FolderDropPosition::Center
                };
                s.move_note_folders_relative(&drag.0, id, position);
                s.payload_hover_note_folder = None;
            },
        )
        .on_drag_payload(move |_: &State| {
            Some(DragPayload::tagged(
                "masscode/note-folders",
                NoteFolderDrag(vec![id]),
            ))
        })
        .drag_preview_label(name.clone())
        .on_press(move |s: &mut State, _: &mut Tx| s.select_note_folder(id))
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if let Some(folder) = s
                .notes
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .cloned()
            {
                s.editing_note_folder = Some(id);
                s.folder_name_edit.replace_text(folder.name);
                tx.focus(format!("note-folder-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_note_folder(id);
            let hide_completed = s.notes_hide_completed_tasks_in_folder;
            let emojis = ["📁", "📂", "📝", "📌", "⭐", "🧠", "💡", "🚀", "🔥", "✅"];
            let icon_picker = PopupMenu::picker(
                emojis.iter().map(|emoji| (format!("icon-{emoji}"), *emoji)),
                "",
            );
            let menu = PopupMenu::new()
                .item(PopupItem::new("new-folder", "New Folder"))
                .separator()
                .item(PopupItem::new("rename", format!("Rename \"{name}\"")))
                .item(PopupItem::new("reveal", "Reveal in File Manager"))
                .item(PopupItem::new("export-site", "Export Folder to HTML Site"))
                .separator()
                .item(
                    PopupItem::new("toggle-hide-completed", "Hide Completed Tasks in Folders")
                        .checked(hide_completed),
                )
                .separator()
                .item(PopupItem::new("delete", format!("Delete \"{name}\"")))
                .separator()
                .submenu("Set Custom Icon", icon_picker)
                .item(
                    PopupItem::new("remove-custom-icon", "Remove Custom Icon")
                        .enabled(has_custom_icon),
                );
            let _ = menu_icon;
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("new-folder") => match s.notes.create_folder("New Folder", Some(id)) {
                        Ok(child) => {
                            s.select_note_folder(child);
                            if let Some(folder) = s
                                .notes
                                .folders()
                                .iter()
                                .find(|folder| folder.id == child)
                                .cloned()
                            {
                                s.editing_note_folder = Some(child);
                                s.folder_name_edit.replace_text(folder.name);
                                tx.focus(format!("note-folder-rename-{child}"), true);
                            }
                            s.status = "Note folder created".into();
                        }
                        Err(error) => s.status = format!("New note folder failed: {error}"),
                    },
                    Some("rename") => {
                        if let Some(folder) = s
                            .notes
                            .folders()
                            .iter()
                            .find(|folder| folder.id == id)
                            .cloned()
                        {
                            s.editing_note_folder = Some(id);
                            s.folder_name_edit.replace_text(folder.name);
                            tx.focus(format!("note-folder-rename-{id}"), true);
                        }
                    }
                    Some("toggle-hide-completed") => {
                        s.notes_hide_completed_tasks_in_folder =
                            !s.notes_hide_completed_tasks_in_folder;
                        s.refresh_note_visible();
                    }
                    Some("delete") => s.confirm_action = Some(ConfirmAction::DeleteNoteFolder(id)),
                    Some("reveal") => s.reveal_note_folder_in_file_manager(id),
                    Some("remove-custom-icon") => s.set_note_folder_icon(id, None),
                    Some("export-site") => {
                        let mut options = FileDialogOptions::default();
                        options.title = "Choose Notes Site Export Destination".into();
                        tx.open_folder(options, move |s: &mut State, result, _tx: &mut Tx| {
                            match result {
                                Ok(Some(parent)) => {
                                    let scope_ids = note_folder_scope_ids(&s.notes, id);
                                    let diagrams = note_export_diagram_previews(
                                        s.notes
                                            .notes()
                                            .iter()
                                            .filter(|note| {
                                                note.is_deleted == 0
                                                    && note.folder_id.is_some_and(|folder| {
                                                        scope_ids.contains(&folder)
                                                    })
                                            })
                                            .map(|note| note.content.as_str()),
                                    );
                                    match export_notes_folder_site_with_previews(
                                        &s.notes,
                                        id,
                                        &parent,
                                        Some(&s.drawings),
                                        Some(&diagrams),
                                    ) {
                                        Ok(export) => {
                                            s.status = format!(
                                                "Exported {} notes to {}",
                                                export.notes,
                                                export.destination.display()
                                            );
                                        }
                                        Err(error) => {
                                            s.status = format!("Site export failed: {error}")
                                        }
                                    }
                                }
                                Ok(None) => s.status = "Site export cancelled".into(),
                                Err(error) => {
                                    s.status = format!("Site export dialog failed: {error}")
                                }
                            }
                        });
                    }
                    Some(value) if value.starts_with("icon-") => {
                        if let Some(emoji) = value.strip_prefix("icon-") {
                            s.set_note_folder_icon(id, Some(format!("emoji:{emoji}")));
                        }
                    }
                    _ => {}
                },
            );
        })
        .child({
            let mut line = row().w_full().h_full().center_y().gap(3.0);
            if has_children {
                line = line.child(
                    row()
                        .key(format!("note-folder-disclosure-{id}"))
                        .role("button")
                        .label(if is_open {
                            "Collapse folder"
                        } else {
                            "Expand folder"
                        })
                        .focusable(true)
                        .size(13.0, 13.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            let next = u8::from(
                                s.notes
                                    .folders()
                                    .iter()
                                    .find(|folder| folder.id == id)
                                    .is_some_and(|folder| folder.is_open == 0),
                            );
                            if let Err(error) = s.notes.update_folder(
                                id,
                                FolderPatch {
                                    is_open: Some(next),
                                    ..FolderPatch::default()
                                },
                            ) {
                                s.status = format!("Folder expansion failed: {error}");
                            }
                        })
                        .child(
                            text(if is_open { "⌄" } else { "›" })
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            }
            line.child(icon_el).child(content)
        })
}

fn note_folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .notes
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        rows.push(note_folder_sidebar_row(s, folder, depth));
        let is_open = folder.is_open == 1;
        if is_open {
            rows.extend(note_folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

fn notes_sidebar(s: &State) -> El {
    let mut folders = col().key("note-folder-rows").w_full().gap(1.0);
    for row_el in note_folder_rows(s, None, 0.0) {
        folders = folders.child(row_el);
    }
    let mut tags = col().key("note-tag-rows").w_full().gap(1.0);
    for tag in s.notes.tags() {
        let id = tag.id;
        tags = tags.child(sidebar_row(
            format!("note-tag-{id}"),
            &icons::TAG,
            tag.name.clone(),
            s.selected_note_tag == Some(id),
            0.0,
            MC.muted,
            move |s: &mut State, _: &mut Tx| s.select_note_tag(id),
        ));
    }
    col()
        .key("notes-sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(if s.sidebar_hidden {
            Color::TRANSPARENT
        } else {
            MC.sidebar
        })
        .px(5.0)
        .py(8.0)
        .gap(8.0)
        .child(
            row()
                .key("notes-sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text("Notes")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "notes-dashboard-open".into(),
                    &icons::BLOCKS,
                    "Open notes dashboard",
                    |s: &mut State, _: &mut Tx| s.notes_view = NotesView::Dashboard,
                )),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(10.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text("LIBRARY")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(note_library_rows(s)),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("note-folders-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text("FOLDERS")
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                                .child(small_icon_button(
                                    "add-note-folder".into(),
                                    &icons::PLUS,
                                    "New folder",
                                    |s: &mut State, _: &mut Tx| match s
                                        .notes
                                        .create_folder("New folder", s.selected_note_folder)
                                    {
                                        Ok(id) => {
                                            s.selected_note_folder = Some(id);
                                            s.status = "Folder created".into();
                                            s.refresh_note_visible();
                                        }
                                        Err(error) => {
                                            s.status = format!("Create folder failed: {error}")
                                        }
                                    },
                                )),
                        )
                        .child(folders),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text("TAGS")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(tags),
                ),
        )
        .child(
            row()
                .key("notes-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn note_context_menu(favorited: bool, in_trash: bool, is_task: bool) -> PopupMenu {
    let mut menu = PopupMenu::new();
    if !in_trash {
        menu = menu
            .item(PopupItem::new(
                "favorite",
                if favorited {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            ))
            .item(PopupItem::new(
                "convert",
                if is_task {
                    "Convert to Note"
                } else {
                    "Convert to Task"
                },
            ))
            .separator();
    }
    menu = menu
        .item(PopupItem::new("reveal", "Reveal in File Manager"))
        .item(PopupItem::new("copy", "Copy Note"))
        .item(PopupItem::new("copy-link", "Copy Note Link"))
        .separator()
        .item(PopupItem::new("export-html", "Export to HTML"))
        .item(PopupItem::new("export-pdf", "Export to PDF"))
        .separator();
    if !in_trash {
        menu = menu
            .item(PopupItem::new("duplicate", "Duplicate"))
            .item(PopupItem::new("trash", "Move to Trash"));
    } else {
        menu = menu
            .item(PopupItem::new("restore", "Restore"))
            .item(PopupItem::new("delete", "Delete Permanently"));
    }
    menu
}

fn note_row(s: &State, note: &Note) -> El {
    let id = note.id;
    let selected = s.selected_note_ids.contains(&id) || s.selected_note == Some(id);
    let note_content = note.content.clone();
    let note_favorited = note.is_favorites == 1;
    let note_in_trash = note.is_deleted == 1;
    let compact = s.preferences.preferences().compact_list_mode;
    let note_is_task = note.properties.get("type").and_then(|value| value.as_str()) == Some("task");
    let task_status = note
        .properties
        .get("status")
        .and_then(|value| value.as_str())
        .unwrap_or("todo");
    let task_done = note_is_task && task_status == "done";
    let task_priority = note
        .properties
        .get("priority")
        .and_then(|value| value.as_str());
    let task_due_date = note
        .properties
        .get("due")
        .and_then(|value| value.as_str())
        .and_then(|value| NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok());
    let today = Local::now().date_naive();
    let task_overdue = task_due_date.is_some_and(|due| due < today) && !task_done;
    let task_due_label = if !note_is_task {
        format_date(note.updated_at)
    } else if task_due_date == Some(today) {
        "Today".to_string()
    } else if let Some(due) = task_due_date {
        due.format("%b %-d, %Y").to_string()
    } else {
        note.properties
            .get("due")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("No due")
            .to_string()
    };
    let folder_name = note
        .folder_id
        .and_then(|folder_id| {
            s.notes
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
        })
        .map_or("Inbox", |folder| folder.name.as_str())
        .to_string();
    let mut title_row = if compact {
        row().center_y().gap(6.0).grow(1.0).shrink()
    } else {
        row().w_full().center_y().gap(6.0)
    };
    if note_is_task {
        title_row = title_row.child(
            row()
                .key(format!("note-task-row-toggle-{id}"))
                .role("checkbox")
                .label(if task_done {
                    "Mark task as not done"
                } else {
                    "Mark task as done"
                })
                .focusable(true)
                .size(15.0, 15.0)
                .center()
                .radius(3.0)
                .fill(if task_done {
                    MC.accent.alpha(0.55)
                } else {
                    MC.editor.alpha(0.7)
                })
                .border(1.0, MC.border)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.toggle_note_task_done(id);
                })
                .child(if task_done {
                    icon(&icons::CHECK, 10.0).color(MC.text_strong)
                } else {
                    icon(&icons::CHECK, 10.0).color(Color::TRANSPARENT)
                }),
        );
    }
    title_row = title_row.child(
        text(note.name.clone())
            .font(type_::BODY)
            .color(if task_done { MC.muted } else { MC.text_strong })
            .grow(1.0)
            .shrink()
            .truncate(),
    );
    if note_is_task && task_priority.is_some() {
        title_row = title_row.child(icon(&icons::FLAG, 12.0).color(match task_priority {
            Some("high") => MC.danger,
            Some("medium") => rgb(216, 166, 62),
            _ => MC.accent,
        }));
    }
    let mut trailing_meta = row().center_y().gap(3.0);
    if note_is_task {
        trailing_meta = trailing_meta.child(icon(&icons::CLOCK, 11.0).color(if task_overdue {
            MC.danger
        } else {
            MC.faint
        }));
    }
    trailing_meta = trailing_meta.child(
        text(task_due_label)
            .font(type_::LABEL)
            .color(if task_overdue { MC.danger } else { MC.faint }),
    );
    row()
        .key(format!("note-{id}"))
        .role("listitem")
        .label(format!("Note {}", note.name))
        .focusable(true)
        .w_full()
        .h(if compact { 37.0 } else { 61.0 })
        .px(12.0)
        .py(if compact { 3.0 } else { 8.0 })
        .gap(if compact { 0.0 } else { 5.0 })
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_drag_payload(move |s: &State| {
            let ids = if s.selected_note_ids.len() > 1 && s.selected_note_ids.contains(&id) {
                s.selected_note_ids.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged("masscode/notes", NoteDrag(ids)))
        })
        .drag_preview_label(note.name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_note_click(id, tx))
        .on_key(
            move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Backspace | Key::Delete => {
                    let ids = s.note_action_target_ids(id);
                    if note_in_trash {
                        s.confirm_action = Some(ConfirmAction::DeleteNotes(ids));
                    } else {
                        s.trash_or_restore_notes(&ids, true);
                    }
                    true
                }
                Key::Down => {
                    s.move_note_selection(1, tx);
                    true
                }
                Key::Up => {
                    s.move_note_selection(-1, tx);
                    true
                }
                _ => false,
            },
        )
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            if !s.selected_note_ids.contains(&id) {
                s.select_note(id);
            }
            let menu = note_context_menu(note_favorited, note_in_trash, note_is_task);
            let note_content = note_content.clone();
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("favorite") => {
                        let ids = s.note_action_target_ids(id);
                        let favorite = !ids.iter().all(|target| {
                            s.notes
                                .note(*target)
                                .is_some_and(|note| note.is_favorites == 1)
                        });
                        s.set_note_favorite_for(&ids, favorite);
                    }
                    Some("convert") => {
                        s.convert_note_task(id, !note_is_task);
                    }
                    Some("reveal") => s.reveal_note_in_file_manager(id),
                    Some("copy") => {
                        tx.copy(note_content.clone());
                        s.status = "Note copied".into();
                    }
                    Some("copy-link") => {
                        tx.copy(format!("masscode://goto?noteId={id}"));
                        s.status = "Note link copied".into();
                    }
                    Some("export-html") => s.export_note(id, "html", tx),
                    Some("export-pdf") => s.export_note(id, "pdf", tx),
                    Some("duplicate") => s.duplicate_note(id),
                    Some("trash") => {
                        let ids = s.note_action_target_ids(id);
                        s.trash_or_restore_notes(&ids, true);
                    }
                    Some("restore") => {
                        let ids = s.note_action_target_ids(id);
                        s.trash_or_restore_notes(&ids, false);
                    }
                    Some("delete") => {
                        let ids = s.note_action_target_ids(id);
                        s.confirm_action = Some(ConfirmAction::DeleteNotes(ids));
                    }
                    _ => {}
                },
            );
        })
        .child(if compact {
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(title_row)
                .child(trailing_meta)
        } else {
            col().w_full().gap(6.0).child(title_row).child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        text(folder_name)
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(trailing_meta),
            )
        })
}

fn notes_list(s: &State) -> El {
    let mut rows = col().key("note-rows").w_full().gap(0.0);
    for note in &s.note_visible {
        rows = rows.child(note_row(s, note));
    }
    col()
        .key("notes-list")
        .w(s.list_width)
        .h_full()
        .fill(MC.list)
        .child(
            row()
                .key("notes-list-header")
                .h(52.0)
                .px(10.0)
                .center_y()
                .gap(6.0)
                .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
                .child(
                    text_input(&s.note_query, type_::BODY)
                        .key("note-search")
                        .label("Search notes")
                        .placeholder("Search notes", MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(26.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.note_query)
                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                            let deadline = tx.clock() + 0.2;
                            s.note_search_deadline = Some(deadline);
                            tx.wake_at(deadline);
                        }),
                )
                .child(
                    row()
                        .key("note-sort-menu")
                        .role("button")
                        .label("Choose notes sorting")
                        .help("Choose notes sorting")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("sort-created", "Created At")
                                        .checked(s.note_sort == ContentSortField::CreatedAt),
                                )
                                .item(
                                    PopupItem::new("sort-updated", "Updated At")
                                        .checked(s.note_sort == ContentSortField::UpdatedAt),
                                )
                                .item(
                                    PopupItem::new("sort-name", "Name")
                                        .checked(s.note_sort == ContentSortField::Name),
                                )
                                .separator()
                                .item(
                                    PopupItem::new("order-asc", "Ascending")
                                        .checked(s.note_order == ContentSortOrder::Asc),
                                )
                                .item(
                                    PopupItem::new("order-desc", "Descending")
                                        .checked(s.note_order == ContentSortOrder::Desc),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 510.0, y: 38.0 },
                                |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                                    Some("sort-created") => {
                                        s.set_note_sort_field(ContentSortField::CreatedAt);
                                    }
                                    Some("sort-updated") => {
                                        s.set_note_sort_field(ContentSortField::UpdatedAt);
                                    }
                                    Some("sort-name") => {
                                        s.set_note_sort_field(ContentSortField::Name);
                                    }
                                    Some("order-asc") => {
                                        s.set_note_sort_order(ContentSortOrder::Asc);
                                    }
                                    Some("order-desc") => {
                                        s.set_note_sort_order(ContentSortOrder::Desc);
                                    }
                                    _ => {}
                                },
                            );
                        })
                        .child(icon(&icons::TEXT, 14.0).color(MC.muted)),
                )
                .child(small_icon_button(
                    "new-note".into(),
                    &icons::PLUS,
                    if s.note_create_task {
                        "New task"
                    } else {
                        "New note"
                    },
                    |s: &mut State, _: &mut Tx| s.new_note_by_selected_kind(),
                ))
                .child(
                    row()
                        .key("new-note-kind-menu")
                        .role("button")
                        .label("Choose note or task creation")
                        .help("Choose note or task creation")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("note", "New Note").checked(!s.note_create_task),
                                )
                                .item(
                                    PopupItem::new("task", "New Task").checked(s.note_create_task),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 548.0, y: 38.0 },
                                |s: &mut State, picked, _: &mut Tx| {
                                    match picked.as_deref() {
                                        Some("note") => s.note_create_task = false,
                                        Some("task") => s.note_create_task = true,
                                        _ => return,
                                    }
                                    s.persist_ui();
                                },
                            );
                        })
                        .child(icon(&icons::MORE_HORIZONTAL, 14.0).color(MC.muted)),
                ),
        )
        .child(divider_horizontal("notes-list-header-divider"))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteLinkItemKind {
    Snippet,
    HttpRequest,
    Note,
    PlannedNote,
    PlannedSnippet,
    PlannedHttpRequest,
}

#[derive(Clone, Debug)]
struct NoteLinkPickerItem {
    kind: NoteLinkItemKind,
    id: Option<Id>,
    name: String,
    location: String,
    folder_path: String,
}

fn note_link_picker_match(text: &str, caret: usize) -> Option<(usize, usize, String)> {
    if caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let line = &before[line_start..];
    let trigger = line.rfind("[[")?;
    let query = &line[trigger + 2..];
    if query.contains(']') || query.contains('|') {
        return None;
    }
    Some((line_start + trigger, caret, query.to_string()))
}

fn note_link_items(s: &State, query: &str) -> Vec<NoteLinkPickerItem> {
    let needle = query.trim().to_lowercase();
    let matches = |name: &str| needle.is_empty() || name.to_lowercase().contains(&needle);
    let mut items = Vec::new();
    for snippet in s
        .vault
        .snippets()
        .iter()
        .filter(|snippet| snippet.is_deleted == 0 && matches(&snippet.name))
    {
        let location = snippet
            .folder_id
            .and_then(|id| s.vault.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::Snippet,
            id: Some(snippet.id),
            name: snippet.name.clone(),
            location,
            folder_path: String::new(),
        });
    }
    for request in s
        .http
        .requests()
        .iter()
        .filter(|request| request.is_deleted == 0 && matches(&request.name))
    {
        let location = request
            .folder_id
            .and_then(|id| s.http.folders().iter().find(|folder| folder.id == id))
            .map_or("HTTP".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::HttpRequest,
            id: Some(request.id),
            name: request.name.clone(),
            location,
            folder_path: http_folder_path(&s.http, request.folder_id),
        });
    }
    for note in s
        .notes
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0 && matches(&note.name))
    {
        let location = note
            .folder_id
            .and_then(|id| s.notes.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::Note,
            id: Some(note.id),
            name: note.name.clone(),
            location,
            folder_path: note_folder_path(&s.notes, note.folder_id),
        });
    }
    items.truncate(18);
    if !query.trim().is_empty() {
        for (kind, label) in [
            (NoteLinkItemKind::PlannedNote, "note"),
            (NoteLinkItemKind::PlannedSnippet, "snippet"),
            (NoteLinkItemKind::PlannedHttpRequest, "HTTP request"),
        ] {
            items.push(NoteLinkPickerItem {
                kind,
                id: None,
                name: format!("Create {label} \"{}\"", query.trim()),
                location: "Planned link".into(),
                folder_path: String::new(),
            });
        }
    }
    items
}

fn encode_link_part(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(']', "\\]")
}

fn note_link_insert_text(item: &NoteLinkPickerItem, items: &[NoteLinkPickerItem]) -> String {
    if item.id.is_none() {
        let kind = match item.kind {
            NoteLinkItemKind::PlannedSnippet => "snippet",
            NoteLinkItemKind::PlannedHttpRequest => "http-request",
            _ => "note",
        };
        let title = item
            .name
            .strip_prefix("Create note \"")
            .or_else(|| item.name.strip_prefix("Create snippet \""))
            .or_else(|| item.name.strip_prefix("Create HTTP request \""))
            .and_then(|name| name.strip_suffix('"'))
            .unwrap_or(&item.name);
        return format!("[[masscode:planned:{kind}|{}]]", encode_link_part(title));
    }
    let id = item.id.expect("stored internal link id");
    if item.kind == NoteLinkItemKind::HttpRequest {
        return format!("[[http-request:{}|{}]]", id, encode_link_part(&item.name));
    }
    let normalized = item.name.trim().to_lowercase();
    let cross_type_collision = items.iter().any(|candidate| {
        candidate.id != item.id
            && candidate.id.is_some()
            && candidate.kind != item.kind
            && candidate.name.trim().eq_ignore_ascii_case(&normalized)
    });
    if item.kind == NoteLinkItemKind::Note && cross_type_collision {
        return format!("[[note:{}|{}]]", id, encode_link_part(&item.name));
    }
    let same_type_collision = items.iter().any(|candidate| {
        candidate.id != item.id
            && candidate.id.is_some()
            && candidate.kind == item.kind
            && candidate.name.trim().eq_ignore_ascii_case(&normalized)
    });
    if item.kind == NoteLinkItemKind::Note && same_type_collision && !item.folder_path.is_empty() {
        return format!(
            "[[{}/{}]]",
            encode_link_part(&item.folder_path),
            encode_link_part(&item.name)
        );
    }
    format!("[[{}]]", encode_link_part(&item.name))
}

fn encode_note_link_text(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn decode_note_link_text(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16)
        {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| value.into())
}

#[derive(Clone, Debug)]
struct InternalLinkMatch {
    from: usize,
    to: usize,
    target: String,
    alias: Option<String>,
}

fn unescape_link_part(value: &str) -> String {
    let mut result = String::new();
    let mut chars = value.chars().peekable();
    while let Some(char) = chars.next() {
        if char == '\\'
            && chars
                .peek()
                .is_some_and(|next| matches!(next, '\\' | '|' | ']'))
        {
            result.push(chars.next().expect("escaped link character"));
        } else {
            result.push(char);
        }
    }
    result
}

fn read_link_part(bytes: &[u8], mut index: usize) -> Option<(String, usize, u8)> {
    let mut raw = Vec::new();
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\n' || byte == b'\r' {
            return None;
        }
        if byte == b'\\' && index + 1 < bytes.len() {
            raw.push(byte);
            raw.push(bytes[index + 1]);
            index += 2;
            continue;
        }
        if byte == b'|' {
            return String::from_utf8(raw)
                .ok()
                .map(|value| (value, index + 1, b'|'));
        }
        if byte == b']' && bytes.get(index + 1) == Some(&b']') {
            return String::from_utf8(raw)
                .ok()
                .map(|value| (value, index + 2, b']'));
        }
        raw.push(byte);
        index += 1;
    }
    None
}

fn parse_internal_link_at(text: &str, from: usize) -> Option<InternalLinkMatch> {
    let bytes = text.as_bytes();
    if bytes.get(from..from + 2) != Some(b"[[") {
        return None;
    }
    let (raw_target, mut to, separator) = read_link_part(bytes, from + 2)?;
    let target = unescape_link_part(&raw_target);
    if target.is_empty() {
        return None;
    }
    let mut alias = None;
    if separator == b'|' {
        let (raw_alias, alias_end, alias_separator) = read_link_part(bytes, to)?;
        if alias_separator != b']' {
            return None;
        }
        let parsed_alias = unescape_link_part(&raw_alias);
        if parsed_alias.is_empty() {
            return None;
        }
        alias = Some(parsed_alias);
        to = alias_end;
    }
    Some(InternalLinkMatch {
        from,
        to,
        target,
        alias,
    })
}

fn find_internal_links(text: &str) -> Vec<InternalLinkMatch> {
    let bytes = text.as_bytes();
    let mut matches = Vec::new();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] != b'[' || bytes[index + 1] != b'[' {
            index += 1;
            continue;
        }
        if let Some(link) = parse_internal_link_at(text, index) {
            index = link.to;
            matches.push(link);
        } else {
            index += 1;
        }
    }
    matches
}

fn split_internal_link_target(target: &str) -> (&str, Vec<&str>) {
    static LEGACY_TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:snippet|note|http-request):\d+$").expect("legacy target regex")
    });
    if target.is_empty() || LEGACY_TARGET.is_match(target) {
        return (target, Vec::new());
    }
    let segments = target
        .split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let basename = segments.last().copied().unwrap_or("");
    let path_len = segments.len().saturating_sub(1);
    (basename, segments.into_iter().take(path_len).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InternalLinkTargetKind {
    Snippet,
    Note,
    HttpRequest,
}

#[derive(Clone, Debug)]
struct InternalLinkLookupItem {
    id: Id,
    kind: InternalLinkTargetKind,
    name: String,
    folder_path: String,
}

fn normalize_link_lookup_key(value: &str) -> String {
    value.trim().to_lowercase()
}

fn normalize_link_folder_path(path: &str) -> String {
    path.split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn link_path_key(segments: &[String], basename: &str) -> String {
    segments
        .iter()
        .chain(std::iter::once(&basename.to_string()))
        .map(|segment| normalize_link_lookup_key(segment))
        .collect::<Vec<_>>()
        .join("/")
}

fn candidate_link_path_key(item: &InternalLinkLookupItem) -> String {
    let segments = normalize_link_folder_path(&item.folder_path)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    link_path_key(&segments, &item.name)
}

fn folder_ancestor_walk(folder_path: &str) -> Vec<String> {
    let normalized = normalize_link_folder_path(folder_path);
    if normalized.is_empty() {
        return vec![String::new()];
    }
    let segments = normalized.split('/').collect::<Vec<_>>();
    (0..=segments.len())
        .rev()
        .map(|len| segments[..len].join("/"))
        .collect()
}

fn resolve_internal_link_target(
    target: &str,
    items: &[InternalLinkLookupItem],
    linker_folder_path: &str,
) -> Option<(InternalLinkTargetKind, Id)> {
    if target.starts_with("masscode:planned:") {
        return None;
    }
    let (basename, path_segments) = split_internal_link_target(target);
    if basename.is_empty() {
        return None;
    }
    if !path_segments.is_empty() {
        let path_strings = path_segments
            .iter()
            .map(|segment| (*segment).to_string())
            .collect::<Vec<_>>();
        let target_path = link_path_key(&path_strings, basename);
        return items
            .iter()
            .find(|item| {
                matches!(
                    item.kind,
                    InternalLinkTargetKind::Note | InternalLinkTargetKind::HttpRequest
                ) && candidate_link_path_key(item) == target_path
            })
            .map(|item| (item.kind, item.id));
    }
    let normalized = normalize_link_lookup_key(basename);
    if let Some(snippet) = items.iter().find(|item| {
        item.kind == InternalLinkTargetKind::Snippet
            && normalize_link_lookup_key(&item.name) == normalized
    }) {
        return Some((snippet.kind, snippet.id));
    }
    let note_candidates = items
        .iter()
        .filter(|item| {
            item.kind == InternalLinkTargetKind::Note
                && normalize_link_lookup_key(&item.name) == normalized
        })
        .collect::<Vec<_>>();
    if note_candidates.is_empty() {
        return items
            .iter()
            .find(|item| {
                item.kind == InternalLinkTargetKind::HttpRequest
                    && normalize_link_lookup_key(&item.name) == normalized
            })
            .map(|item| (item.kind, item.id));
    }
    if note_candidates.len() == 1 {
        return Some((note_candidates[0].kind, note_candidates[0].id));
    }
    for ancestor in folder_ancestor_walk(linker_folder_path) {
        if let Some(candidate) = note_candidates
            .iter()
            .find(|candidate| normalize_link_folder_path(&candidate.folder_path) == ancestor)
        {
            return Some((candidate.kind, candidate.id));
        }
    }
    Some((note_candidates[0].kind, note_candidates[0].id))
}

fn note_folder_path(notes: &NotesVault, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = notes.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn http_folder_path(http: &scripta_core::HttpVault, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = http.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn snippet_folder_path(vault: &Vault, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = vault.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn internal_link_lookup_items(s: &State) -> Vec<InternalLinkLookupItem> {
    let mut items = Vec::new();
    for snippet in s
        .vault
        .snippets()
        .iter()
        .filter(|snippet| snippet.is_deleted == 0)
    {
        items.push(InternalLinkLookupItem {
            id: snippet.id,
            kind: InternalLinkTargetKind::Snippet,
            name: snippet.name.clone(),
            folder_path: snippet_folder_path(&s.vault, snippet.folder_id),
        });
    }
    for request in s
        .http
        .requests()
        .iter()
        .filter(|request| request.is_deleted == 0)
    {
        items.push(InternalLinkLookupItem {
            id: request.id,
            kind: InternalLinkTargetKind::HttpRequest,
            name: request.name.clone(),
            folder_path: http_folder_path(&s.http, request.folder_id),
        });
    }
    for note in s.notes.notes().iter().filter(|note| note.is_deleted == 0) {
        items.push(InternalLinkLookupItem {
            id: note.id,
            kind: InternalLinkTargetKind::Note,
            name: note.name.clone(),
            folder_path: note_folder_path(&s.notes, note.folder_id),
        });
    }
    items
}

fn internal_link_markdown_replacement(
    link: &InternalLinkMatch,
    items: &[InternalLinkLookupItem],
    linker_folder_path: &str,
) -> String {
    static TYPED_TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(snippet|note|http-request):(\d+)$").expect("typed link regex")
    });
    let label = link.alias.clone().unwrap_or_else(|| link.target.clone());
    if let Some(kind) = link
        .target
        .strip_prefix("masscode:planned:")
        .filter(|kind| matches!(*kind, "note" | "snippet" | "http-request"))
    {
        format!(
            "[{label}](masscode-planned:{kind}:{})",
            encode_note_link_text(&label)
        )
    } else if let Some(typed) = TYPED_TARGET.captures(&link.target) {
        let kind = typed.get(1).map_or("", |kind| kind.as_str());
        let id = typed.get(2).map_or("", |id| id.as_str());
        let scheme = match kind {
            "snippet" => "masscode-snippet",
            "http-request" => "masscode-http",
            _ => "masscode-note",
        };
        format!("[{label}]({scheme}:{id})")
    } else if let Some((kind, id)) =
        resolve_internal_link_target(&link.target, items, linker_folder_path)
    {
        let scheme = match kind {
            InternalLinkTargetKind::Snippet => "masscode-snippet",
            InternalLinkTargetKind::HttpRequest => "masscode-http",
            InternalLinkTargetKind::Note => "masscode-note",
        };
        format!("[{label}]({scheme}:{id})")
    } else {
        let (basename, _) = split_internal_link_target(&link.target);
        let missing_label = if link.alias.is_some() {
            label.as_str()
        } else {
            basename
        };
        format!(
            "[{label}](masscode-note:missing:{})",
            encode_note_link_text(missing_label)
        )
    }
}

fn note_link_transform(s: &State) -> (InputTransform, String) {
    let items = internal_link_lookup_items(s);
    let linker_folder_path = s
        .selected_note_obj()
        .map(|note| note_folder_path(&s.notes, note.folder_id))
        .unwrap_or_default();
    let item_count = items.len();
    let key = format!("links:{item_count}");
    let transform = InputTransform::new(move |source| {
        static CALLOUT: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?im)^\s*>\s*(\[!(NOTE|IMPORTANT|WARNING|TODO)\])")
                .expect("callout transform regex")
        });
        let mut edits = Vec::new();
        for link in find_internal_links(source) {
            let replacement =
                internal_link_markdown_replacement(&link, &items, &linker_folder_path);
            edits.push(InputEdit::new(link.from..link.to, replacement));
        }
        for captures in CALLOUT.captures_iter(source) {
            let Some(marker) = captures.get(1) else {
                continue;
            };
            let title = match captures
                .get(2)
                .map(|kind| kind.as_str().to_ascii_uppercase())
                .as_deref()
            {
                Some("TODO") => "Todo",
                Some("IMPORTANT") => "Important",
                Some("WARNING") => "Warning",
                _ => "Note",
            };
            edits.push(InputEdit::new(marker.start()..marker.end(), title));
        }
        edits
    })
    .key(key.clone());
    (transform, key)
}

fn note_link_targets(content: &str, notes: &NotesVault) -> Vec<Id> {
    static MARKDOWN_NOTE_LINK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"masscode-note:(\d+)").expect("note markdown link regex")
    });
    let mut targets = Vec::new();
    for link in find_internal_links(content) {
        let resolved = link
            .target
            .strip_prefix("note:")
            .and_then(|id| id.parse::<Id>().ok())
            .filter(|id| notes.note(*id).is_some())
            .or_else(|| {
                let (basename, _) = split_internal_link_target(&link.target);
                notes
                    .notes()
                    .iter()
                    .find(|note| note.name.eq_ignore_ascii_case(basename))
                    .map(|note| note.id)
            });
        if let Some(id) = resolved
            && !targets.contains(&id)
        {
            targets.push(id);
        }
    }
    for capture in MARKDOWN_NOTE_LINK.captures_iter(content) {
        if let Some(id) = capture.get(1).and_then(|id| id.as_str().parse::<Id>().ok())
            && notes.note(id).is_some()
            && !targets.contains(&id)
        {
            targets.push(id);
        }
    }
    targets
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteOutgoingStatus {
    Linked,
    Planned,
    Missing,
}

#[derive(Clone, Debug)]
struct NoteOutgoingLink {
    status: NoteOutgoingStatus,
    kind: InternalLinkTargetKind,
    id: Option<Id>,
    name: String,
    path: String,
    encoded_name: String,
}

fn outgoing_internal_links(s: &State, note: &Note, content: &str) -> Vec<NoteOutgoingLink> {
    let items = internal_link_lookup_items(s);
    let linker_folder_path = note_folder_path(&s.notes, note.folder_id);
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for link in find_internal_links(content) {
        let row = if let Some(kind_name) = link
            .target
            .strip_prefix("masscode:planned:")
            .filter(|kind| matches!(*kind, "note" | "snippet" | "http-request"))
        {
            let kind = match kind_name {
                "snippet" => InternalLinkTargetKind::Snippet,
                "http-request" => InternalLinkTargetKind::HttpRequest,
                _ => InternalLinkTargetKind::Note,
            };
            let name = link.alias.clone().unwrap_or_else(|| kind_name.to_string());
            NoteOutgoingLink {
                status: NoteOutgoingStatus::Planned,
                kind,
                id: None,
                encoded_name: encode_note_link_text(&name),
                name,
                path: "Planned link".into(),
            }
        } else if let Some((kind_name, id_text)) = link.target.split_once(':')
            && matches!(kind_name, "note" | "snippet" | "http-request")
            && let Ok(id) = id_text.parse::<Id>()
        {
            let kind = match kind_name {
                "snippet" => InternalLinkTargetKind::Snippet,
                "http-request" => InternalLinkTargetKind::HttpRequest,
                _ => InternalLinkTargetKind::Note,
            };
            if let Some(item) = items.iter().find(|item| item.kind == kind && item.id == id) {
                NoteOutgoingLink {
                    status: NoteOutgoingStatus::Linked,
                    kind,
                    id: Some(id),
                    name: item.name.clone(),
                    path: item.folder_path.clone(),
                    encoded_name: String::new(),
                }
            } else {
                NoteOutgoingLink {
                    status: NoteOutgoingStatus::Missing,
                    kind,
                    id: None,
                    name: link.alias.clone().unwrap_or_else(|| link.target.clone()),
                    path: String::new(),
                    encoded_name: String::new(),
                }
            }
        } else if let Some((kind, id)) =
            resolve_internal_link_target(&link.target, &items, &linker_folder_path)
        {
            let item = items
                .iter()
                .find(|item| item.kind == kind && item.id == id)
                .expect("resolved internal link item");
            NoteOutgoingLink {
                status: NoteOutgoingStatus::Linked,
                kind,
                id: Some(id),
                name: item.name.clone(),
                path: item.folder_path.clone(),
                encoded_name: String::new(),
            }
        } else {
            let (basename, _) = split_internal_link_target(&link.target);
            NoteOutgoingLink {
                status: NoteOutgoingStatus::Missing,
                kind: InternalLinkTargetKind::Note,
                id: None,
                name: link.alias.clone().unwrap_or_else(|| basename.to_string()),
                path: String::new(),
                encoded_name: String::new(),
            }
        };
        let key = format!(
            "{:?}:{:?}:{}:{}",
            row.status,
            row.kind,
            row.id.unwrap_or_default(),
            row.name
        );
        if seen.insert(key) {
            rows.push(row);
        }
    }
    rows
}

fn outgoing_internal_link_rows(rows_data: &[NoteOutgoingLink]) -> El {
    let mut rows = col().key("note-outgoing-internal-rows").w_full().gap(1.0);
    if rows_data.is_empty() {
        rows = rows.child(
            text("No outgoing links")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(2.0),
        );
    }
    for (index, link) in rows_data.iter().enumerate() {
        let status = link.status;
        let kind = link.kind;
        let id = link.id;
        let encoded_name = link.encoded_name.clone();
        let glyph = match kind {
            InternalLinkTargetKind::Snippet => &icons::CODE,
            InternalLinkTargetKind::HttpRequest => &icons::SEND,
            InternalLinkTargetKind::Note => &icons::NOTEBOOK,
        };
        let status_label = match status {
            NoteOutgoingStatus::Linked => {
                if link.path.is_empty() {
                    "Linked".to_string()
                } else {
                    link.path.clone()
                }
            }
            NoteOutgoingStatus::Planned => "Planned".into(),
            NoteOutgoingStatus::Missing => "Missing".into(),
        };
        rows = rows.child(
            row()
                .key(format!("note-outgoing-internal-{index}"))
                .role("button")
                .label(format!("Open outgoing link {}", link.name))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(6.0)
                .center_y()
                .gap(5.0)
                .radius(4.0)
                .fill(Color::TRANSPARENT)
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| match status {
                    NoteOutgoingStatus::Linked => match (kind, id) {
                        (InternalLinkTargetKind::Snippet, Some(id)) => {
                            s.active_space = Space::Code;
                            s.select_snippet(id);
                        }
                        (InternalLinkTargetKind::HttpRequest, Some(id)) => {
                            s.active_space = Space::Http;
                            s.select_http_request(id);
                        }
                        (InternalLinkTargetKind::Note, Some(id)) => s.select_note(id),
                        _ => {}
                    },
                    NoteOutgoingStatus::Planned => {
                        let kind_name = match kind {
                            InternalLinkTargetKind::Snippet => "snippet",
                            InternalLinkTargetKind::HttpRequest => "http-request",
                            InternalLinkTargetKind::Note => "note",
                        };
                        s.activate_planned_internal_link(kind_name, &encoded_name);
                    }
                    NoteOutgoingStatus::Missing => {
                        s.status = "Internal link target does not exist".into();
                    }
                })
                .child(
                    icon(glyph, 11.0).color(if status == NoteOutgoingStatus::Missing {
                        MC.danger
                    } else {
                        MC.accent
                    }),
                )
                .child(
                    text(link.name.clone())
                        .font(type_::LABEL)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(status_label)
                        .font(type_::SECTION)
                        .color(if status == NoteOutgoingStatus::Missing {
                            MC.danger
                        } else {
                            MC.faint
                        })
                        .truncate(),
                ),
        );
    }
    rows.into()
}

fn note_link_rows(s: &State, ids: &[Id], empty: &str, section: &str) -> El {
    let mut rows = col().key(format!("note-{section}-rows")).w_full().gap(1.0);
    if ids.is_empty() {
        rows = rows.child(text(empty).font(type_::LABEL).color(MC.faint).px(2.0));
    }
    for id in ids {
        let Some(note) = notes_note(s, *id) else {
            continue;
        };
        let id = *id;
        rows = rows.child(
            row()
                .key(format!("note-{section}-{id}"))
                .role("button")
                .label(format!("Open linked note {}", note.name))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(6.0)
                .center_y()
                .radius(4.0)
                .fill(Color::TRANSPARENT)
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_note(id))
                .child(icon(&icons::NOTEBOOK, 11.0).color(MC.accent))
                .child(
                    text(note.name.clone())
                        .font(type_::LABEL)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    rows.into()
}

fn notes_note(s: &State, id: Id) -> Option<&Note> {
    s.notes.note(id)
}

fn note_inspector(s: &State, note: &Note) -> El {
    let outgoing = outgoing_internal_links(s, note, &s.note_editor.text);
    let mut backlinks = Vec::new();
    for candidate in s.notes.notes() {
        if candidate.id != note.id
            && candidate.is_deleted == 0
            && note_link_targets(&candidate.content, &s.notes).contains(&note.id)
        {
            backlinks.push(candidate.id);
        }
    }

    let mut tabs = row().key("note-inspector-tabs").w_full().gap(3.0);
    for (tab, label) in [
        ("outline", "Outline"),
        ("links", "Links"),
        ("annotations", "Annotations"),
    ] {
        let active = s.note_inspector_tab == tab;
        tabs = tabs.child(
            row()
                .key(format!("note-inspector-tab-{tab}"))
                .role("button")
                .label(format!("Show note {label}"))
                .focusable(true)
                .h(25.0)
                .px(7.0)
                .center()
                .radius(5.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.set_note_inspector_tab(tab))
                .child(text(label).font(type_::LABEL).color(if active {
                    MC.text_strong
                } else {
                    MC.muted
                })),
        );
    }

    let content: El = match s.note_inspector_tab.as_str() {
        "outline" => {
            let headings = scripta_core::note_outline(&s.note_editor.text);
            let mut rows = col().key("note-outline-rows").w_full().gap(1.0);
            if headings.is_empty() {
                rows = rows.child(
                    text("No headings in this note")
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .px(2.0),
                );
            }
            for heading in headings {
                let position = heading.from;
                let title = if heading.title.is_empty() {
                    "Untitled heading".to_string()
                } else {
                    heading.title.clone()
                };
                rows = rows.child(
                    row()
                        .key(format!("note-outline-{position}"))
                        .role("button")
                        .label(format!("Reveal heading {title}"))
                        .focusable(true)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .pl(6.0 + heading.depth as f32 * 13.0)
                        .center_y()
                        .radius(4.0)
                        .fill(Color::TRANSPARENT)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.reveal_note_editor_position(position, tx);
                        })
                        .child(
                            text(format!("H{} {}", heading.level, title))
                                .font(type_::LABEL)
                                .color(MC.text)
                                .truncate(),
                        ),
                );
            }
            rows.into()
        }
        "annotations" => {
            let annotations = scripta_core::note_annotations(&s.note_editor.text);
            let filter = s.note_annotation_filter.clone();
            let count_for = |kind: &str| {
                annotations
                    .iter()
                    .filter(|annotation| kind == "all" || annotation.kind == kind)
                    .count()
            };
            let visible = annotations
                .iter()
                .filter(|annotation| filter == "all" || annotation.kind == filter)
                .cloned()
                .collect::<Vec<_>>();
            let mut rows = col().key("note-annotation-rows").w_full().gap(5.0);
            rows = rows.child(
                text(format!("{} annotations", annotations.len()))
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(2.0),
            );
            let filter_label = if filter == "all" {
                format!("All · {}", count_for("all"))
            } else {
                format!("{} · {}", filter, count_for(&filter))
            };
            let filter_is_all = filter == "all";
            let filter_is_todo = filter == "TODO";
            let filter_is_note = filter == "NOTE";
            let filter_is_important = filter == "IMPORTANT";
            let filter_is_warning = filter == "WARNING";
            rows = rows.child(
                row()
                    .key("note-annotation-filter-menu")
                    .role("button")
                    .label(format!("Filter annotations: {filter_label}"))
                    .focusable(true)
                    .h(25.0)
                    .px(7.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(move |_s: &mut State, tx: &mut Tx| {
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("all", "All").checked(filter_is_all))
                            .item(PopupItem::new("TODO", "Todo").checked(filter_is_todo))
                            .item(PopupItem::new("NOTE", "Note").checked(filter_is_note))
                            .item(
                                PopupItem::new("IMPORTANT", "Important")
                                    .checked(filter_is_important),
                            )
                            .item(PopupItem::new("WARNING", "Warning").checked(filter_is_warning));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress {
                                x: 1010.0,
                                y: 142.0,
                            },
                            move |s: &mut State, picked, _: &mut Tx| {
                                if let Some(filter) = picked {
                                    s.note_annotation_filter = filter.to_string();
                                }
                            },
                        );
                    })
                    .child(text(filter_label).font(type_::LABEL).color(MC.text)),
            );
            if visible.is_empty() {
                rows = rows.child(
                    text(if annotations.is_empty() {
                        "No TODO, NOTE, IMPORTANT, or WARNING callouts"
                    } else {
                        "No annotations match this filter"
                    })
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(2.0),
                );
            }
            for kind in ["TODO", "NOTE", "IMPORTANT", "WARNING"] {
                let group = visible
                    .iter()
                    .filter(|annotation| annotation.kind == kind)
                    .collect::<Vec<_>>();
                if group.is_empty() {
                    continue;
                }
                rows = rows.child(
                    text(format!("{} · {}", kind, group.len()))
                        .font(type_::LABEL)
                        .color(MC.text_strong)
                        .px(2.0),
                );
                for annotation in group {
                    let position = annotation.from;
                    let summary = if annotation.text.is_empty() {
                        "Empty callout".to_string()
                    } else {
                        annotation
                            .text
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .to_string()
                    };
                    let color = match annotation.kind.as_str() {
                        "TODO" => MC.accent,
                        "IMPORTANT" => MC.danger,
                        "WARNING" => rgb(216, 166, 62),
                        _ => MC.muted,
                    };
                    rows = rows.child(
                        row()
                            .key(format!("note-annotation-{position}"))
                            .role("button")
                            .label(format!("Reveal {} annotation", annotation.kind))
                            .focusable(true)
                            .w_full()
                            .min_h(32.0)
                            .px(6.0)
                            .py(5.0)
                            .center_y()
                            .gap(6.0)
                            .radius(4.0)
                            .fill(Color::TRANSPARENT)
                            .hover(MC.hover)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                s.reveal_note_editor_position(position, tx);
                            })
                            .child(
                                text(annotation.kind.clone())
                                    .font(type_::SECTION)
                                    .color(color)
                                    .shrink(),
                            )
                            .child(
                                text(summary)
                                    .font(type_::LABEL)
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            ),
                    );
                }
            }
            rows.into()
        }
        _ => col()
            .key("note-links-content")
            .w_full()
            .gap(10.0)
            .child(
                col()
                    .key("note-properties-section")
                    .w_full()
                    .gap(5.0)
                    .child(text("Properties").font(type_::LABEL).color(MC.text_strong))
                    .child(
                        text_input(&s.note_properties_edit, type_::LABEL.mono())
                            .key("note-properties")
                            .label("YAML note properties")
                            .placeholder("key: value", MC.faint)
                            .color(MC.text)
                            .w_full()
                            .h(118.0)
                            .px(7.0)
                            .py(6.0)
                            .fill(MC.editor)
                            .border(1.0, MC.border)
                            .radius(4.0)
                            .return_inserts_newline(true)
                            .on_edit(|s: &mut State| &mut s.note_properties_edit)
                            .on_input_change(|s: &mut State, tx: &mut Tx| {
                                s.mark_note_dirty(tx);
                                s.update_note_link_picker();
                            }),
                    ),
            )
            .child(
                col()
                    .key("note-backlinks-section")
                    .w_full()
                    .gap(4.0)
                    .child(
                        text(format!("Backlinks {}", backlinks.len()))
                            .font(type_::LABEL)
                            .color(MC.text_strong),
                    )
                    .child(note_link_rows(s, &backlinks, "No backlinks", "backlink")),
            )
            .child(
                col()
                    .key("note-outgoing-section")
                    .w_full()
                    .gap(4.0)
                    .child(
                        text(format!("Outgoing links {}", outgoing.len()))
                            .font(type_::LABEL)
                            .color(MC.text_strong),
                    )
                    .child(outgoing_internal_link_rows(&outgoing)),
            )
            .into(),
    };

    col()
        .key("note-inspector")
        .w(250.0)
        .h_full()
        .fill(MC.sidebar)
        .px(10.0)
        .py(10.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(text("INSPECTOR").font(type_::SECTION).color(MC.faint))
        .child(tabs)
        .child(content)
}

fn mindmap_node_text(markdown: &str) -> String {
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"!?\[([^\]]*)\]\([^\)]*\)").expect("link regex"));
    static MARKUP: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[`*_~]").expect("markup regex"));
    let linked = LINK.replace_all(markdown, "$1");
    let plain = MARKUP.replace_all(&linked, "");
    plain
        .chars()
        .map(|ch| {
            if matches!(ch, '[' | ']' | '(' | ')' | '{' | '}' | '\n' | '\r') {
                ' '
            } else {
                ch
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn markdown_to_mindmap(markdown: &str, fallback_root: &str) -> String {
    let mut entries: Vec<(usize, String)> = Vec::new();
    let mut in_fence = false;
    let mut heading_depth = 0_usize;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() {
            continue;
        }
        let heading = trimmed.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&heading) && trimmed.chars().nth(heading) == Some(' ') {
            let depth = heading - 1;
            let text = mindmap_node_text(trimmed[heading..].trim());
            if !text.is_empty() {
                entries.push((depth, text));
                heading_depth = heading;
            }
            continue;
        }
        let indent = line.chars().take_while(|ch| *ch == ' ').count() / 2;
        let marker_len = if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            Some(2)
        } else if trimmed.starts_with("+ ") {
            Some(2)
        } else {
            trimmed
                .find(". ")
                .filter(|index| trimmed[..*index].chars().all(|ch| ch.is_ascii_digit()))
                .map(|index| index + 2)
        };
        if let Some(marker_len) = marker_len {
            let mut item = trimmed[marker_len..].trim().to_string();
            for checkbox in ["[ ] ", "[x] ", "[X] "] {
                if let Some(rest) = item.strip_prefix(checkbox) {
                    item = rest.to_string();
                    break;
                }
            }
            let text = mindmap_node_text(&item);
            if !text.is_empty() {
                entries.push((heading_depth + indent + 1, text));
            }
        }
    }
    if entries.is_empty() {
        entries.push((0, mindmap_node_text(fallback_root)));
    }
    let minimum = entries.iter().map(|(depth, _)| *depth).min().unwrap_or(0);
    if minimum > 0 {
        for (depth, _) in &mut entries {
            *depth -= minimum;
        }
    }
    if entries.first().is_none_or(|(depth, _)| *depth != 0) {
        entries.insert(0, (0, mindmap_node_text(fallback_root)));
    }
    let mut source = String::from("mindmap\n");
    for (depth, text) in entries.into_iter().take(180) {
        source.push_str(&"  ".repeat(depth + 1));
        source.push_str(&text);
        source.push('\n');
    }
    source
}

fn mindmap_svg_to_png(svg: &str) -> Result<Vec<u8>, String> {
    let mut options = resvg::usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options)
        .map_err(|error| format!("SVG parse failed: {error}"))?;
    let scale = 2.0;
    let size = tree.size().to_int_size();
    let width = ((size.width() as f32) * scale).ceil() as u32;
    let height = ((size.height() as f32) * scale).ceil() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1))
        .ok_or_else(|| "PNG surface allocation failed".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
        .encode_png()
        .map_err(|error| format!("PNG encoding failed: {error}"))
}

fn note_mindmap(s: &State, note: &Note) -> El {
    let source = markdown_to_mindmap(&s.note_editor.text, &note.name);
    let mut style = rune_mermaid::DiagramStyle::neutral(true).min_scale(0.0);
    style.max_width = 860.0;
    let mut toolbar = row()
        .key("note-mindmap-toolbar")
        .h(34.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .fill(MC.sidebar)
        .child(small_icon_button(
            "note-mindmap-zoom-in".into(),
            &icons::PLUS,
            "Zoom in",
            |s: &mut State, _: &mut Tx| {
                s.note_mindmap_zoom = (s.note_mindmap_zoom * 1.25).min(4.0);
            },
        ))
        .child(small_icon_button(
            "note-mindmap-zoom-out".into(),
            &icons::MINUS,
            "Zoom out",
            |s: &mut State, _: &mut Tx| {
                s.note_mindmap_zoom = (s.note_mindmap_zoom * 0.8).max(0.35);
            },
        ))
        .child(small_icon_button(
            "note-mindmap-fit".into(),
            &icons::MAXIMIZE,
            "Fit mindmap",
            |s: &mut State, _: &mut Tx| s.note_mindmap_zoom = 1.0,
        ))
        .child(spacer());
    let export_source = source.clone();
    let export_name = note.name.clone();
    toolbar = toolbar.child(
        row()
            .key("note-mindmap-export-svg")
            .role("button")
            .label("Save mindmap as SVG")
            .help("Save mindmap as SVG")
            .focusable(true)
            .h(24.0)
            .px(8.0)
            .center_y()
            .gap(4.0)
            .radius(5.0)
            .hover(MC.hover)
            .press(MC.selected)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let Ok(svg) = rune_mermaid::try_render_svg(&export_source, &style) else {
                    s.status = "Mindmap export failed: unable to render SVG".into();
                    return;
                };
                let mut options = FileDialogOptions::default().filter("SVG", &["svg"]);
                options.title = "Save mindmap as SVG".into();
                options.file_name = Some(format!("{export_name}.svg"));
                tx.save_file(options, move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => match std::fs::write(&path, svg.as_bytes()) {
                        Ok(()) => s.status = format!("Saved mindmap SVG to {}", path.display()),
                        Err(error) => s.status = format!("Mindmap export failed: {error}"),
                    },
                    Ok(None) => {}
                    Err(error) => s.status = format!("Mindmap export failed: {error}"),
                });
            })
            .child(text("SVG").font(type_::LABEL).color(MC.text))
            .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
    );
    let export_png_source = source.clone();
    let export_png_name = note.name.clone();
    toolbar = toolbar.child(
        row()
            .key("note-mindmap-export-png")
            .role("button")
            .label("Save mindmap as PNG")
            .help("Save mindmap as PNG")
            .focusable(true)
            .h(24.0)
            .px(8.0)
            .center_y()
            .gap(4.0)
            .radius(5.0)
            .hover(MC.hover)
            .press(MC.selected)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let Ok(svg) = rune_mermaid::try_render_svg(&export_png_source, &style) else {
                    s.status = "Mindmap export failed: unable to render SVG".into();
                    return;
                };
                let png = match mindmap_svg_to_png(&svg) {
                    Ok(png) => png,
                    Err(error) => {
                        s.status = format!("Mindmap export failed: {error}");
                        return;
                    }
                };
                let mut options = FileDialogOptions::default().filter("PNG", &["png"]);
                options.title = "Save mindmap as PNG".into();
                options.file_name = Some(format!("{export_png_name}.png"));
                tx.save_file(options, move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => match std::fs::write(&path, png) {
                        Ok(()) => s.status = format!("Saved mindmap PNG to {}", path.display()),
                        Err(error) => s.status = format!("Mindmap export failed: {error}"),
                    },
                    Ok(None) => {}
                    Err(error) => s.status = format!("Mindmap export failed: {error}"),
                });
            })
            .child(text("PNG").font(type_::LABEL).color(MC.text))
            .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
    );
    let diagram = rune_mermaid::try_render(&source, &style).unwrap_or_else(|error| {
        col()
            .key("note-mindmap-error")
            .center()
            .child(
                text(format!("Unable to render mindmap: {error}"))
                    .font(type_::LABEL)
                    .color(MC.muted),
            )
            .into()
    });
    col()
        .key("note-mindmap")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.editor)
        .child(toolbar)
        .child(divider_horizontal("note-mindmap-toolbar-divider"))
        .child(
            col()
                .key("note-mindmap-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .center()
                .py(20.0)
                .child(
                    row()
                        .key("note-mindmap-content")
                        .scale(s.note_mindmap_zoom)
                        .child(diagram),
                ),
        )
        .into()
}

#[derive(Clone, Debug)]
struct NotesGraphNode {
    id: Id,
    name: String,
}

fn notes_graph_data(s: &State) -> (Vec<NotesGraphNode>, Vec<(Id, Id)>) {
    let nodes = s
        .notes
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0)
        .map(|note| NotesGraphNode {
            id: note.id,
            name: note.name.clone(),
        })
        .collect::<Vec<_>>();
    let ids = nodes.iter().map(|node| node.id).collect::<Vec<_>>();
    let mut edges = Vec::new();
    for note in s.notes.notes().iter().filter(|note| note.is_deleted == 0) {
        for target in note_link_targets(&note.content, &s.notes) {
            if target != note.id && ids.contains(&target) {
                let edge = (note.id, target);
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
        }
    }
    (nodes, edges)
}

fn notes_graph_layout(
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    width: f32,
    height: f32,
) -> std::collections::HashMap<Id, (f32, f32)> {
    static CACHE: LazyLock<
        Mutex<
            std::collections::HashMap<(u64, u32, u32), std::collections::HashMap<Id, (f32, f32)>>,
        >,
    > = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
    let mut hasher = DefaultHasher::new();
    for node in nodes {
        node.id.hash(&mut hasher);
        node.name.hash(&mut hasher);
    }
    for edge in edges {
        edge.hash(&mut hasher);
    }
    let fingerprint = hasher.finish();
    let cache_key = (fingerprint, width.to_bits(), height.to_bits());
    if let Some(layout) = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&cache_key)
        .cloned()
    {
        return layout;
    }

    let center_x = width / 2.0;
    let center_y = height / 2.0;
    let radius_x = (width / 2.0 - 70.0).max(40.0);
    let radius_y = (height / 2.0 - 55.0).max(35.0);
    let mut positions = std::collections::HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let angle = index as f32 * 2.399_963_2;
        let spread = 0.28 + 0.72 * ((index % 7) as f32 / 6.0).max(0.15);
        positions.insert(
            node.id,
            (
                center_x + angle.cos() * radius_x * spread,
                center_y + angle.sin() * radius_y * spread,
            ),
        );
    }
    for _ in 0..110 {
        let mut forces = nodes
            .iter()
            .map(|node| (node.id, (0.0_f32, 0.0_f32)))
            .collect::<std::collections::HashMap<_, _>>();
        for (left_index, left) in nodes.iter().enumerate() {
            for right in nodes.iter().skip(left_index + 1) {
                let Some(&(lx, ly)) = positions.get(&left.id) else {
                    continue;
                };
                let Some(&(rx, ry)) = positions.get(&right.id) else {
                    continue;
                };
                let dx = lx - rx;
                let dy = ly - ry;
                let distance_sq = (dx * dx + dy * dy).max(80.0);
                let distance = distance_sq.sqrt();
                let force = 15_000.0 / distance_sq;
                if let Some(value) = forces.get_mut(&left.id) {
                    value.0 += dx / distance * force;
                    value.1 += dy / distance * force;
                }
                if let Some(value) = forces.get_mut(&right.id) {
                    value.0 -= dx / distance * force;
                    value.1 -= dy / distance * force;
                }
            }
        }
        for (source, target) in edges {
            let Some(&(sx, sy)) = positions.get(source) else {
                continue;
            };
            let Some(&(tx, ty)) = positions.get(target) else {
                continue;
            };
            let dx = tx - sx;
            let dy = ty - sy;
            let distance = (dx * dx + dy * dy).sqrt().max(1.0);
            let force = (distance - 115.0) * 0.035;
            if let Some(value) = forces.get_mut(source) {
                value.0 += dx / distance * force;
                value.1 += dy / distance * force;
            }
            if let Some(value) = forces.get_mut(target) {
                value.0 -= dx / distance * force;
                value.1 -= dy / distance * force;
            }
        }
        for node in nodes {
            let Some(&(x, y)) = positions.get(&node.id) else {
                continue;
            };
            let Some((fx, fy)) = forces.get(&node.id).copied() else {
                continue;
            };
            let step_x = ((fx + (center_x - x) * 0.005) * 0.72).clamp(-12.0, 12.0);
            let step_y = ((fy + (center_y - y) * 0.005) * 0.72).clamp(-12.0, 12.0);
            positions.insert(
                node.id,
                (
                    (x + step_x).clamp(28.0, width - 28.0),
                    (y + step_y).clamp(24.0, height - 24.0),
                ),
            );
        }
    }
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= 16 {
        cache.clear();
    }
    cache.insert(cache_key, positions.clone());
    positions
}

fn circle_points(center: (f32, f32), radius: f32) -> Vec<[f32; 2]> {
    (0..18)
        .map(|index| {
            let angle = index as f32 / 18.0 * std::f32::consts::TAU;
            [
                center.0 + angle.cos() * radius,
                center.1 + angle.sin() * radius,
            ]
        })
        .collect()
}

fn notes_graph_shape(
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    layout: &std::collections::HashMap<Id, (f32, f32)>,
    active: Option<Id>,
) -> Shape {
    let mut degree = std::collections::HashMap::<Id, usize>::new();
    for (source, target) in edges {
        *degree.entry(*source).or_insert(0) += 1;
        *degree.entry(*target).or_insert(0) += 1;
    }
    let mut shape = Shape::new();
    for (source, target) in edges {
        let Some(&a) = layout.get(source) else {
            continue;
        };
        let Some(&b) = layout.get(target) else {
            continue;
        };
        let emphasized = active.is_some_and(|id| id == *source || id == *target);
        shape = shape.line(
            [a.0, a.1],
            [b.0, b.1],
            if emphasized { 1.7 } else { 1.0 },
            rune::LineCap::Round,
            if emphasized {
                MC.accent.alpha(0.75)
            } else {
                MC.faint.alpha(0.28)
            },
        );
    }
    for node in nodes {
        let Some(&position) = layout.get(&node.id) else {
            continue;
        };
        let radius = 5.0 + (degree.get(&node.id).copied().unwrap_or(0).min(7) as f32 * 0.8);
        let is_active = active == Some(node.id);
        shape = shape.fill(
            circle_points(position, radius + 5.0),
            if is_active {
                MC.accent.alpha(0.18)
            } else {
                Color::TRANSPARENT
            },
        );
        shape = shape.fill(
            circle_points(position, radius),
            if is_active {
                MC.accent
            } else if degree.get(&node.id).copied().unwrap_or(0) > 2 {
                MC.accent.alpha(0.72)
            } else {
                MC.faint.alpha(0.72)
            },
        );
    }
    shape
}

fn notes_graph_hover_at(s: &State, width: f32, height: f32, x: f32, y: f32) -> Option<Id> {
    let (nodes, edges) = notes_graph_data(s);
    let layout = notes_graph_layout(&nodes, &edges, width, height);
    let mut nearest = None;
    let mut nearest_distance = f32::INFINITY;
    for node in &nodes {
        let Some((raw_x, raw_y)) = layout.get(&node.id).copied() else {
            continue;
        };
        let node_x =
            (raw_x - width * 0.5) * s.notes_graph_zoom + width * 0.5 + s.notes_graph_pan[0];
        let node_y =
            (raw_y - height * 0.5) * s.notes_graph_zoom + height * 0.5 + s.notes_graph_pan[1];
        let distance = ((x - node_x).powi(2) + (y - node_y).powi(2)).sqrt();
        if distance < nearest_distance {
            nearest = Some(node.id);
            nearest_distance = distance;
        }
    }
    (nearest_distance <= 18.0).then_some(nearest).flatten()
}

fn notes_graph_panel(
    s: &State,
    key: &'static str,
    width: f32,
    height: f32,
    interactive: bool,
) -> El {
    let (nodes, edges) = notes_graph_data(s);
    let layout = notes_graph_layout(&nodes, &edges, width, height);
    let (zoom, pan) = if interactive {
        (s.notes_graph_zoom, s.notes_graph_pan)
    } else {
        (1.0, [0.0, 0.0])
    };
    let view_layout = layout
        .iter()
        .map(|(id, (x, y))| {
            (
                *id,
                (
                    (x - width * 0.5) * zoom + width * 0.5 + pan[0],
                    (y - height * 0.5) * zoom + height * 0.5 + pan[1],
                ),
            )
        })
        .collect::<std::collections::HashMap<_, _>>();
    let active_node = if interactive {
        s.notes_graph_hover
    } else {
        None
    };
    let shape = notes_graph_shape(&nodes, &edges, &view_layout, active_node);
    let mut graph_canvas = canvas(shape)
        .key(format!("{key}-canvas"))
        .label("Notes graph")
        .absolute(0.0, 0.0)
        .w(width)
        .h(height);
    if interactive {
        graph_canvas = graph_canvas
            .on_drag(
                |s: &mut State, drag: &mut Drag, tx: &mut Tx| match drag.phase {
                    Phase::Down => s.notes_graph_pan_start = s.notes_graph_pan,
                    Phase::Move => {
                        s.notes_graph_pan = [
                            s.notes_graph_pan_start[0] + drag.dx,
                            s.notes_graph_pan_start[1] + drag.dy,
                        ];
                        tx.instant();
                    }
                    Phase::Up => {
                        if drag.cancelled() {
                            s.notes_graph_pan = s.notes_graph_pan_start;
                        } else {
                            s.notes_graph_pan = [
                                s.notes_graph_pan_start[0] + drag.dx,
                                s.notes_graph_pan_start[1] + drag.dy,
                            ];
                        }
                    }
                },
            )
            .on_wheel(|s: &mut State, event, tx: &mut Tx| {
                let factor = if event.dy < 0.0 { 1.12 } else { 1.0 / 1.12 };
                s.notes_graph_zoom = (s.notes_graph_zoom * factor).clamp(0.35, 3.0);
                tx.instant();
                true
            })
            .on_pointer_move_local(move |s: &mut State, pointer, tx: &mut Tx| {
                let next = notes_graph_hover_at(s, width, height, pointer.x, pointer.y);
                if s.notes_graph_hover != next {
                    s.notes_graph_hover = next;
                    tx.instant();
                }
            });
    }
    let mut surface = col()
        .key(key)
        .w(width)
        .h(height)
        .radius(7.0)
        .clip_rounded(7.0)
        .fill(rgb(31, 32, 34))
        .border(1.0, MC.border)
        .child(graph_canvas);
    for node in &nodes {
        let Some((x, y)) = view_layout.get(&node.id).copied() else {
            continue;
        };
        let id = node.id;
        if interactive {
            surface = surface.child(
                row()
                    .key(format!("{key}-node-hit-{id}"))
                    .role("button")
                    .label(format!("Open graph note {}", node.name))
                    .focusable(true)
                    .absolute((x - 12.0).max(0.0), (y - 12.0).max(0.0))
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .on_hover_change(move |s: &mut State, inside, _| {
                        s.notes_graph_hover = inside.then_some(id);
                    })
                    .on_press(move |s: &mut State, _: &mut Tx| s.select_note(id)),
            );
        }
        let show_label = active_node.is_some_and(|active| {
            if active == id {
                true
            } else {
                interactive
                    && width >= 500.0
                    && edges.iter().any(|(source, target)| {
                        (*source == active && *target == id) || (*target == active && *source == id)
                    })
            }
        });
        if show_label {
            let is_active = active_node == Some(id);
            let estimated_width = (node.name.chars().count() as f32
                * if is_active { 8.0 } else { 6.4 })
            .min(if is_active { 240.0 } else { 180.0 });
            let (label_x, label_y) = if is_active {
                (
                    (x - estimated_width * 0.5)
                        .clamp(4.0, (width - estimated_width - 4.0).max(4.0)),
                    (y + 12.0).clamp(3.0, height - 22.0),
                )
            } else if x < width * 0.5 {
                (
                    (x - estimated_width - 12.0).max(4.0),
                    (y - 8.0).clamp(3.0, height - 20.0),
                )
            } else {
                (
                    (x + 12.0).min((width - estimated_width - 4.0).max(4.0)),
                    (y - 8.0).clamp(3.0, height - 20.0),
                )
            };
            let label = row()
                .key(format!("{key}-node-label-{id}"))
                .absolute(label_x, label_y)
                .h(if is_active { 22.0 } else { 17.0 })
                .px(2.0)
                .center_y()
                .child(
                    text(node.name.clone())
                        .font(if is_active { type_::BODY } else { type_::LABEL })
                        .color(if is_active { MC.text_strong } else { MC.muted })
                        .truncate(),
                );
            surface = surface.child(label);
        }
    }
    if interactive {
        surface = surface.on_pointer_move_local(move |s: &mut State, pointer, tx: &mut Tx| {
            let next = notes_graph_hover_at(s, width, height, pointer.x, pointer.y);
            if s.notes_graph_hover != next {
                s.notes_graph_hover = next;
                tx.instant();
            }
        });
        let overlay = s.notes_graph_hover.map_or_else(
            || "Drag to pan, use the mouse wheel to zoom, and click a note to open it.".to_string(),
            |id| {
                let incoming = edges.iter().filter(|(_, target)| *target == id).count();
                let mut neighbors = std::collections::HashSet::new();
                for (source, target) in &edges {
                    if *source == id {
                        neighbors.insert(*target);
                    }
                    if *target == id {
                        neighbors.insert(*source);
                    }
                }
                format!(
                    "{} incoming links · {} connected notes",
                    incoming,
                    neighbors.len()
                )
            },
        );
        surface = surface.child(
            row()
                .key("notes-graph-hint")
                .absolute((width - 430.0).max(8.0), height - 25.0)
                .w(420.0)
                .h(17.0)
                .center_y()
                .child(text(overlay).font(type_::LABEL).color(MC.faint).truncate()),
        );
    }
    surface.into()
}

fn notes_stat(label: &str, value: String, accent: bool) -> El {
    col()
        .key(format!("notes-stat-{label}"))
        .w(180.0)
        .gap(7.0)
        .child(
            text(label.to_uppercase())
                .font(type_::LABEL)
                .color(if accent { MC.success } else { MC.faint }),
        )
        .child(text(value).font(type_::TITLE).color(MC.text_strong))
        .into()
}

fn notes_activity_shape(s: &State) -> Shape {
    let today = Local::now().date_naive();
    let monday_offset = today.weekday().num_days_from_monday() as i64;
    let start = today - chrono::Duration::days(52 * 7 + monday_offset);
    let mut counts = [0_u32; 371];
    for note in s.notes.notes().iter().filter(|note| note.is_deleted == 0) {
        let Some(date) = Local
            .timestamp_millis_opt(note.updated_at as i64)
            .single()
            .map(|value| value.date_naive())
        else {
            continue;
        };
        let age = (today - date).num_days();
        if !(0..371).contains(&age) {
            continue;
        }
        let index = (date - start).num_days();
        if (0..371).contains(&index) {
            counts[index as usize] += 1;
        }
    }
    let mut shape = Shape::new();
    for (index, count) in counts.iter().enumerate() {
        let column = index / 7;
        let row = index % 7;
        let color = match count {
            0 => MC.faint.alpha(0.10),
            1 => MC.success.alpha(0.30),
            2 => MC.success.alpha(0.52),
            3 => MC.success.alpha(0.74),
            _ => MC.success,
        };
        shape = shape.rect([column as f32 * 11.0, row as f32 * 11.0, 9.0, 9.0], color);
    }
    shape
}

fn notes_dashboard_note_row(note: &Note, detail: String, section: &'static str) -> El {
    let id = note.id;
    row()
        .key(format!("{section}-{id}"))
        .role("button")
        .label(format!("Open note {}", note.name))
        .focusable(true)
        .w_full()
        .h(43.0)
        .px(9.0)
        .py(5.0)
        .gap(7.0)
        .radius(4.0)
        .fill(Color::TRANSPARENT)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_note(id))
        .child(
            col()
                .w_full()
                .gap(3.0)
                .child(
                    text(note.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .truncate(),
                )
                .child(text(detail).font(type_::LABEL).color(MC.faint).truncate()),
        )
        .into()
}

fn notes_dashboard_widget_row(
    key: &'static str,
    widget: &'static str,
    label: &'static str,
    visible: bool,
) -> El {
    row()
        .key(format!("notes-dashboard-widget-{key}"))
        .role("button")
        .label(format!("Toggle {label} dashboard widget"))
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(4.0)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| {
            s.toggle_notes_dashboard_widget(widget);
        })
        .child(text(label).font(type_::BODY).color(MC.text).grow(1.0))
        .child(
            text(if visible { "✓" } else { "" })
                .font(type_::BODY)
                .color(MC.accent),
        )
        .into()
}

fn notes_dashboard(s: &State) -> El {
    let preferences = s.preferences.preferences();
    let show_stats = preferences.notes_dashboard_stats;
    let show_graph = preferences.notes_dashboard_graph_preview;
    let show_activity = preferences.notes_dashboard_activity_heatmap;
    let show_recent = preferences.notes_dashboard_recent;
    let show_top_linked = preferences.notes_dashboard_top_linked;
    let active_notes = s
        .notes
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0)
        .collect::<Vec<_>>();
    let words = active_notes
        .iter()
        .map(|note| note.content.split_whitespace().count())
        .sum::<usize>();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let today = now / 86_400_000;
    let updated_today = active_notes
        .iter()
        .filter(|note| note.updated_at / 86_400_000 == today)
        .count();
    let updated_week = active_notes
        .iter()
        .filter(|note| note.updated_at.saturating_add(7 * 86_400_000) >= now)
        .count();
    let mut recent = active_notes.clone();
    recent.sort_by_key(|note| std::cmp::Reverse(note.updated_at));
    recent.truncate(6);
    let mut incoming = std::collections::HashMap::<Id, usize>::new();
    let (_, edges) = notes_graph_data(s);
    for (_, target) in &edges {
        *incoming.entry(*target).or_insert(0) += 1;
    }
    let mut top = active_notes
        .iter()
        .copied()
        .filter(|note| incoming.get(&note.id).copied().unwrap_or(0) > 0)
        .collect::<Vec<_>>();
    top.sort_by_key(|note| std::cmp::Reverse(incoming.get(&note.id).copied().unwrap_or(0)));
    top.truncate(6);

    let mut overview = col()
        .key("notes-dashboard-overview-grid")
        .w_full()
        .gap(18.0);
    overview = overview.child(
        row()
            .w_full()
            .h(74.0)
            .child(notes_stat("notes", active_notes.len().to_string(), false))
            .child(notes_stat("words", words.to_string(), false))
            .child(notes_stat(
                "updated in 7 days",
                updated_week.to_string(),
                true,
            )),
    );
    overview = overview.child(
        row()
            .w_full()
            .h(74.0)
            .child(notes_stat(
                "folders",
                s.notes.folders().len().to_string(),
                false,
            ))
            .child(notes_stat("tags", s.notes.tags().len().to_string(), false))
            .child(notes_stat("updated today", updated_today.to_string(), true)),
    );

    let mut recent_rows = col().key("notes-dashboard-recent-rows").w_full().gap(1.0);
    for note in recent {
        let folder = note
            .folder_id
            .and_then(|id| s.notes.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox", |folder| folder.name.as_str());
        recent_rows = recent_rows.child(notes_dashboard_note_row(
            note,
            format!("{folder} · updated {}", format_date(note.updated_at)),
            "notes-dashboard-recent",
        ));
    }
    let mut top_rows = col().key("notes-dashboard-top-rows").w_full().gap(1.0);
    for note in top {
        let count = incoming.get(&note.id).copied().unwrap_or(0);
        top_rows = top_rows.child(notes_dashboard_note_row(
            note,
            format!("{count} incoming links"),
            "notes-dashboard-top",
        ));
    }

    let overview_width = if show_graph { 520.0 } else { 894.0 };
    let graph_width = if show_stats { 360.0 } else { 894.0 };
    let bottom_width = if show_recent && show_top_linked {
        440.0
    } else {
        894.0
    };
    let overview_card = col()
        .key("notes-dashboard-overview-card")
        .w(overview_width)
        .h(310.0)
        .px(14.0)
        .py(11.0)
        .gap(10.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(text("Overview").font(type_::BODY).color(MC.text_strong))
        .child(overview);
    let graph_preview = col()
        .key("notes-dashboard-graph-card")
        .w(graph_width)
        .h(310.0)
        .px(12.0)
        .py(10.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text("Notes Graph")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("open-notes-graph")
                        .role("button")
                        .label("Open full notes graph")
                        .focusable(true)
                        .h(22.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.notes_view = NotesView::Graph)
                        .child(text("Open").font(type_::LABEL).color(MC.accent)),
                ),
        )
        .child(notes_graph_panel(
            s,
            "notes-dashboard-graph-preview",
            graph_width - 30.0,
            238.0,
            false,
        ));
    let activity_card = col()
        .key("notes-dashboard-activity-card")
        .w(894.0)
        .h(158.0)
        .px(14.0)
        .py(11.0)
        .gap(8.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            text("Activity Heatmap")
                .font(type_::BODY)
                .color(MC.text_strong),
        )
        .child(
            text("Recent note updates by day.")
                .font(type_::LABEL)
                .color(MC.faint),
        )
        .child(
            canvas(notes_activity_shape(s))
                .key("notes-activity-heatmap")
                .label("Notes activity heatmap")
                .w(572.0)
                .h(77.0),
        )
        .child(
            text(format!(
                "{} note updates in the last 53 weeks",
                active_notes.len()
            ))
            .font(type_::LABEL)
            .color(MC.faint),
        );
    let recent_card = col()
        .key("notes-dashboard-recent-card")
        .w(bottom_width)
        .h(245.0)
        .px(14.0)
        .py(11.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(text("Recent Notes").font(type_::BODY).color(MC.text_strong))
        .child(recent_rows);
    let top_linked_card = col()
        .key("notes-dashboard-top-linked-card")
        .w(bottom_width)
        .h(245.0)
        .px(14.0)
        .py(11.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            text("Top Linked Notes")
                .font(type_::BODY)
                .color(MC.text_strong),
        )
        .child(top_rows);

    let mut content = col()
        .key("notes-dashboard-content")
        .w_full()
        .px(22.0)
        .py(18.0)
        .gap(14.0)
        .child(
            row()
                .key("notes-dashboard-heading")
                .w_full()
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .gap(3.0)
                        .child(
                            text("Notes Dashboard")
                                .font(type_::TITLE)
                                .color(MC.text_strong),
                        )
                        .child(
                            text("Your notes activity, links, and structure.")
                                .font(type_::BODY)
                                .color(MC.muted),
                        ),
                )
                .child(small_icon_button(
                    "notes-dashboard-settings".into(),
                    &icons::SETTINGS,
                    "Configure visible dashboard widgets",
                    |s: &mut State, _: &mut Tx| {
                        s.notes_dashboard_settings_open = !s.notes_dashboard_settings_open;
                    },
                )),
        );

    if s.notes_dashboard_settings_open {
        content = content.child(
            col()
                .key("notes-dashboard-settings-panel")
                .w(320.0)
                .px(10.0)
                .py(9.0)
                .gap(3.0)
                .radius(7.0)
                .fill(MC.list)
                .border(1.0, MC.border)
                .child(
                    text("Visible Widgets")
                        .font(type_::BODY)
                        .color(MC.text_strong),
                )
                .child(
                    text("Choose which blocks appear on the dashboard.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(notes_dashboard_widget_row(
                    "stats", "stats", "Overview", show_stats,
                ))
                .child(notes_dashboard_widget_row(
                    "graph",
                    "graph",
                    "Notes Graph",
                    show_graph,
                ))
                .child(notes_dashboard_widget_row(
                    "activity",
                    "activity",
                    "Activity Heatmap",
                    show_activity,
                ))
                .child(notes_dashboard_widget_row(
                    "recent",
                    "recent",
                    "Recent Notes",
                    show_recent,
                ))
                .child(notes_dashboard_widget_row(
                    "top-linked",
                    "top-linked",
                    "Top Linked Notes",
                    show_top_linked,
                ))
                .child(
                    row()
                        .key("notes-dashboard-show-all")
                        .role("button")
                        .label("Show all dashboard widgets")
                        .focusable(true)
                        .h(28.0)
                        .px(8.0)
                        .center_y()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.show_all_notes_dashboard_widgets();
                        })
                        .child(text("Show All Widgets").font(type_::LABEL).color(MC.accent)),
                ),
        );
    }

    if !(show_stats || show_graph || show_activity || show_recent || show_top_linked) {
        content = content.child(
            row()
                .key("notes-dashboard-empty")
                .w_full()
                .h(120.0)
                .center()
                .child(
                    text("All dashboard widgets are hidden.")
                        .font(type_::BODY)
                        .color(MC.muted),
                ),
        );
    } else {
        if show_stats || show_graph {
            let mut top_row = row().key("notes-dashboard-top").w_full().gap(14.0);
            if show_stats {
                top_row = top_row.child(overview_card);
            }
            if show_graph {
                top_row = top_row.child(graph_preview);
            }
            content = content.child(top_row);
        }
        if show_activity {
            content = content.child(activity_card);
        }
        if show_recent || show_top_linked {
            let mut bottom_row = row().key("notes-dashboard-bottom").w_full().gap(14.0);
            if show_recent {
                bottom_row = bottom_row.child(recent_card);
            }
            if show_top_linked {
                bottom_row = bottom_row.child(top_linked_card);
            }
            content = content.child(bottom_row);
        }
    }

    col()
        .key("notes-dashboard")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            col()
                .key("notes-dashboard-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content),
        )
}

fn notes_graph_view(s: &State) -> El {
    col()
        .key("notes-graph-view")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("notes-graph-header")
                .h(50.0)
                .px(16.0)
                .center_y()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .gap(2.0)
                        .child(text("Notes Graph").font(type_::TITLE).color(MC.text_strong))
                        .child(
                            text(
                                "Explore connections between notes and open them in the workspace.",
                            )
                            .font(type_::LABEL)
                            .color(MC.faint),
                        ),
                )
                .child(
                    row()
                        .key("notes-graph-reset")
                        .role("button")
                        .label("Reset notes graph viewport")
                        .focusable(true)
                        .h(26.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.notes_graph_zoom = 1.0;
                            s.notes_graph_pan = [0.0, 0.0];
                        })
                        .child(text("Reset").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("notes-graph-back")
                        .role("button")
                        .label("Back to notes dashboard")
                        .focusable(true)
                        .h(26.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.notes_view = NotesView::Dashboard)
                        .child(text("Dashboard").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(divider_horizontal("notes-graph-divider"))
        .child(
            col()
                .key("notes-graph-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    row()
                        .key("notes-graph-center")
                        .w_full()
                        .center()
                        .py(16.0)
                        .child(notes_graph_panel(s, "notes-graph-full", 900.0, 590.0, true)),
                ),
        )
}

fn plain_excerpt(content: &str, max_chars: usize) -> String {
    let mut excerpt = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("---") {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches('#')
            .trim_start()
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim();
        if cleaned.is_empty() {
            continue;
        }
        if !excerpt.is_empty() {
            excerpt.push_str("  ");
        }
        excerpt.push_str(cleaned);
        if excerpt.chars().count() >= max_chars {
            break;
        }
    }
    excerpt.chars().take(max_chars).collect()
}

fn note_link_hover_content(s: &State, url: &str) -> Option<(String, String, &'static str)> {
    if let Some(id) = url
        .strip_prefix("masscode-note:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let note = s.notes.note(id)?;
        return Some((note.name.clone(), plain_excerpt(&note.content, 700), "Note"));
    }
    if let Some(id) = url
        .strip_prefix("masscode-snippet:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let snippet = s.vault.snippet(id)?;
        return Some((
            snippet.name.clone(),
            snippet
                .fragments
                .first()
                .map(|fragment| fragment.value.trim().chars().take(700).collect())
                .unwrap_or_default(),
            "Snippet",
        ));
    }
    if let Some(id) = url
        .strip_prefix("masscode-http:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let request = s.http.request(id)?;
        let body = [
            format!("{} {}", request.method, request.url),
            request.description.trim().to_string(),
        ]
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
        return Some((request.name.clone(), body, "HTTP request"));
    }
    if url.starts_with("masscode-planned:") {
        return Some((
            "Planned internal link".into(),
            "Activate this link to create its target and rewrite the source Markdown.".into(),
            "Planned",
        ));
    }
    if url.starts_with("masscode-note:missing:") {
        return Some((
            "Missing internal link".into(),
            "No snippet, note, or HTTP request currently resolves this target.".into(),
            "Missing",
        ));
    }
    None
}

fn note_link_hover_overlay(s: &State, note_has_tags: bool) -> Option<El> {
    let (url, rect) = s.note_link_hover.as_ref()?;
    let (title, body, kind) = note_link_hover_content(s, url)?;
    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let origin_x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0;
    let origin_y = 52.0 + if note_has_tags { 32.0 } else { 0.0 };
    let x = (rect[0] - origin_x).max(8.0);
    let y = (rect[1] + rect[3] + 8.0 - origin_y).max(8.0);
    Some(
        col()
            .key("note-link-hover-preview")
            .role("tooltip")
            .label(format!("Internal link preview {title}"))
            .absolute(x, y)
            .w(420.0)
            .max_h(200.0)
            .px(12.0)
            .py(10.0)
            .gap(7.0)
            .radius(7.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(title)
                            .font(type_::BODY)
                            .color(MC.text_strong)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(text(kind).font(type_::SECTION).color(MC.faint)),
            )
            .child(text(body).font(type_::LABEL.mono()).color(MC.text))
            .into(),
    )
}

fn note_link_picker_overlay(s: &State) -> Option<El> {
    let (_, items) = s.note_link_picker_state()?;
    let mut list = col().key("note-link-picker-list").w_full().gap(2.0);
    let mut last_kind = None;
    for (index, item) in items.iter().enumerate() {
        if last_kind != Some(item.kind) {
            let title = match item.kind {
                NoteLinkItemKind::Snippet => "Snippets",
                NoteLinkItemKind::HttpRequest => "HTTP Requests",
                NoteLinkItemKind::Note => "Notes",
                NoteLinkItemKind::PlannedNote
                | NoteLinkItemKind::PlannedSnippet
                | NoteLinkItemKind::PlannedHttpRequest => "Planned",
            };
            list = list.child(
                text(title)
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(8.0)
                    .py(3.0),
            );
            last_kind = Some(item.kind);
        }
        let active = index == s.note_link_picker_index.min(items.len().saturating_sub(1));
        let glyph = match item.kind {
            NoteLinkItemKind::Snippet => &icons::CODE,
            NoteLinkItemKind::HttpRequest => &icons::SEND,
            NoteLinkItemKind::Note => &icons::NOTEBOOK,
            NoteLinkItemKind::PlannedNote
            | NoteLinkItemKind::PlannedSnippet
            | NoteLinkItemKind::PlannedHttpRequest => &icons::PLUS,
        };
        list = list.child(
            row()
                .key(format!("note-link-picker-{index}"))
                .role("button")
                .label(item.name.clone())
                .focusable(true)
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .gap(8.0)
                .radius(5.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.choose_note_link_picker_item(index, tx);
                })
                .child(icon(glyph, 13.0).color(MC.muted))
                .child(
                    text(item.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(item.location.clone())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .truncate(),
                ),
        );
    }
    if items.is_empty() {
        list = list.child(
            text("No matching links")
                .font(type_::BODY)
                .color(MC.muted)
                .px(8.0)
                .py(8.0),
        );
    }
    Some(
        col()
            .key("note-link-picker")
            .role("dialog")
            .label("Internal link picker")
            .absolute(18.0, 38.0)
            .w(380.0)
            .max_h(320.0)
            .py(5.0)
            .radius(7.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(list)
            .into(),
    )
}

fn note_task_metadata_bar(s: &State, note: &Note) -> El {
    let id = note.id;
    let status = note
        .properties
        .get("status")
        .and_then(|value| value.as_str())
        .unwrap_or("todo");
    let priority = note
        .properties
        .get("priority")
        .and_then(|value| value.as_str())
        .unwrap_or("none");
    let done = status == "done";
    let status_is_todo = status == "todo";
    let status_is_in_progress = status == "inProgress";
    let status_is_blocked = status == "blocked";
    let priority_is_none = priority == "none";
    let priority_is_low = priority == "low";
    let priority_is_medium = priority == "medium";
    let priority_is_high = priority == "high";
    let status_label = match status {
        "inProgress" => "In progress",
        "blocked" => "Blocked",
        "done" => "Done",
        _ => "Todo",
    };
    let priority_label = match priority {
        "low" => "Low priority",
        "medium" => "Medium priority",
        "high" => "High priority",
        _ => "No priority",
    };
    row()
        .key("note-task-metadata")
        .w_full()
        .h(38.0)
        .px(14.0)
        .center_y()
        .gap(8.0)
        .fill(MC.list)
        .child(
            row()
                .key("note-task-complete")
                .role("checkbox")
                .label(if done {
                    "Mark task as not done"
                } else {
                    "Mark task as done"
                })
                .focusable(true)
                .size(22.0, 22.0)
                .center()
                .radius(4.0)
                .fill(if done {
                    MC.accent.alpha(0.35)
                } else {
                    MC.hover
                })
                .hover(MC.selected)
                .on_press(move |s: &mut State, _: &mut Tx| s.toggle_note_task_done(id))
                .child(if done {
                    icon(&icons::CHECK, 13.0).color(MC.text_strong)
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .child(
            row()
                .key("note-task-status")
                .role("button")
                .label(format!(
                    "Task status {status_label}; activate to choose status"
                ))
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(move |_s: &mut State, tx: &mut Tx| {
                    let menu = PopupMenu::new()
                        .item(PopupItem::new("status-todo", "Todo").checked(status_is_todo))
                        .item(
                            PopupItem::new("status-in-progress", "In Progress")
                                .checked(status_is_in_progress),
                        )
                        .item(
                            PopupItem::new("status-blocked", "Blocked").checked(status_is_blocked),
                        )
                        .item(PopupItem::new("status-done", "Done").checked(done));
                    tx.popup_menu(
                        menu,
                        rune::PointerPress { x: 870.0, y: 96.0 },
                        move |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                            Some("status-todo") => s.set_note_task_status(id, "todo"),
                            Some("status-in-progress") => {
                                s.set_note_task_status(id, "inProgress");
                            }
                            Some("status-blocked") => s.set_note_task_status(id, "blocked"),
                            Some("status-done") => s.set_note_task_status(id, "done"),
                            _ => {}
                        },
                    );
                })
                .child(text(status_label).font(type_::LABEL).color(match status {
                    "done" => MC.success,
                    "blocked" => MC.danger,
                    "inProgress" => MC.accent,
                    _ => MC.text,
                })),
        )
        .child(
            row()
                .key("note-task-priority")
                .role("button")
                .label(format!("{priority_label}; activate to choose priority"))
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(move |_s: &mut State, tx: &mut Tx| {
                    let menu = PopupMenu::new()
                        .item(
                            PopupItem::new("priority-none", "No Priority")
                                .checked(priority_is_none),
                        )
                        .item(
                            PopupItem::new("priority-low", "Low Priority").checked(priority_is_low),
                        )
                        .item(
                            PopupItem::new("priority-medium", "Medium Priority")
                                .checked(priority_is_medium),
                        )
                        .item(
                            PopupItem::new("priority-high", "High Priority")
                                .checked(priority_is_high),
                        );
                    tx.popup_menu(
                        menu,
                        rune::PointerPress { x: 950.0, y: 96.0 },
                        move |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                            Some("priority-none") => s.set_note_task_priority(id, None),
                            Some("priority-low") => s.set_note_task_priority(id, Some("low")),
                            Some("priority-medium") => {
                                s.set_note_task_priority(id, Some("medium"));
                            }
                            Some("priority-high") => s.set_note_task_priority(id, Some("high")),
                            _ => {}
                        },
                    );
                })
                .child(text(priority_label).font(type_::LABEL).color(MC.text)),
        )
        .child(text("Due").font(type_::LABEL).color(MC.faint))
        .child(
            text_input(&s.note_task_due_edit, type_::LABEL.mono())
                .key("note-task-due-input")
                .label("Task due date")
                .placeholder("YYYY-MM-DD", MC.faint)
                .single_line()
                .color(MC.text)
                .w(96.0)
                .h(24.0)
                .px(6.0)
                .fill(MC.editor)
                .on_edit(|s: &mut State| &mut s.note_task_due_edit)
                .on_input_change(|s: &mut State, _: &mut Tx| s.commit_note_task_due()),
        )
        .child(small_icon_button(
            "note-task-clear-due".into(),
            &icons::X,
            "Clear due date",
            move |s: &mut State, _: &mut Tx| {
                s.note_task_due_edit.replace_text("");
                s.update_note_task_property(id, "due", None);
            },
        ))
        .into()
}

fn note_detail(s: &State) -> El {
    let Some(note) = s.selected_note_obj().cloned() else {
        return col()
            .key("note-empty")
            .w(0.0)
            .grow(1.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("Select or create a note")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };
    let id = note.id;
    let in_trash = note.is_deleted == 1;
    let header = row()
        .key("note-header")
        .h(52.0)
        .px(14.0)
        .center_y()
        .gap(8.0)
        .child(
            text_input(&s.note_name_edit, type_::TITLE)
                .key("note-title")
                .label("Note title")
                .single_line()
                .color(MC.text_strong)
                .grow(1.0)
                .h(30.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.note_name_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_note_dirty(tx)),
        )
        .child(small_icon_button(
            "note-favorite".into(),
            &icons::STAR,
            if note.is_favorites == 1 {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
            move |s: &mut State, _: &mut Tx| s.toggle_note_favorite(id),
        ))
        .child(small_icon_button(
            "note-mindmap-toggle".into(),
            &icons::NETWORK,
            if s.note_mindmap_open {
                "Close mindmap"
            } else {
                "Open mindmap"
            },
            |s: &mut State, _: &mut Tx| s.note_mindmap_open = !s.note_mindmap_open,
        ))
        .child(small_icon_button(
            "note-presentation-toggle".into(),
            &icons::PRESENTATION,
            "Open presentation",
            |s: &mut State, _: &mut Tx| s.note_presentation_open = true,
        ))
        .child(small_icon_button(
            "note-inspector-toggle".into(),
            &icons::PANEL_RIGHT,
            "Toggle note inspector",
            |s: &mut State, _: &mut Tx| s.note_inspector_open = !s.note_inspector_open,
        ))
        .child(small_icon_button(
            "note-trash".into(),
            &icons::TRASH,
            if in_trash {
                "Restore note"
            } else {
                "Move note to trash"
            },
            move |s: &mut State, _: &mut Tx| s.trash_or_restore_note(id, !in_trash),
        ));

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let (link_transform, link_key) = note_link_transform(s);
    let body = if s.note_mindmap_open {
        note_mindmap(s, &note)
    } else if s.note_editor_mode.editable() {
        let notes_editor_preferences = s.preferences.preferences();
        let editor = text_input(
            &s.note_editor,
            notes_editor_text_style(notes_editor_preferences),
        )
        .key("note-editor")
        .label("Markdown note editor")
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(14.0)
        .py(12.0)
        .fill(MC.editor)
        .return_inserts_newline(true)
        .spans(markdown_editor_spans(
            &s.note_editor.text,
            notes_editor_preferences.notes_editor_font_size,
        ))
        .span_styles(markdown_editor_span_styles(
            &s.note_editor.text,
            &notes_editor_preferences.notes_editor_font_family,
            &notes_editor_preferences.notes_editor_code_font_family,
            s.note_editor_mode == NotesEditorMode::Raw,
        ))
        .rich_style(RichStyle {
            code_bg: Color::TRANSPARENT,
            code_block_bg: Color::TRANSPARENT,
            ..RichStyle::default()
        })
        .code_block_style(
            CodeBlockStyle::new()
                .line_numbers(
                    s.note_editor_mode == NotesEditorMode::Raw
                        && notes_editor_preferences.notes_editor_line_numbers,
                )
                .padding(0.0, 0.0)
                .spacing(0.0)
                .line_number_color(MC.faint)
                .gutter_divider(Color::TRANSPARENT),
        )
        .on_edit(|s: &mut State| &mut s.note_editor)
        .on_input_paste(|s: &mut State, content, tx| s.paste_note_image(content, tx))
        .on_input_press(|s: &mut State, press: &rune::InputPress, tx: &mut Tx| {
            if s.note_editor_mode != NotesEditorMode::LivePreview {
                return false;
            }
            let Some(offset) = press.glyph_offset().or_else(|| press.offset()) else {
                return false;
            };
            let caret = if s.note_editor.focused {
                s.note_editor.range().0
            } else {
                usize::MAX
            };
            if markdown_live_line_active(&s.note_editor.text, caret, offset) {
                return false;
            }
            if !press.mods().cmd
                && let Some((marker, checked)) =
                    markdown_task_marker_at(&s.note_editor.text, offset)
            {
                s.note_editor.set_selection(marker, marker + 1);
                s.note_editor.insert(if checked { " " } else { "x" });
                s.mark_note_dirty(tx);
                return true;
            }
            if press.mods().cmd {
                if let Some(url) = markdown_external_url_at(&s.note_editor.text, offset) {
                    if let Err(error) = tx.open_url(&url) {
                        s.status = format!("Could not open link: {error}");
                    }
                    return true;
                }
                if let Some(link) = find_internal_links(&s.note_editor.text)
                    .into_iter()
                    .find(|link| (link.from..=link.to).contains(&offset))
                {
                    let items = internal_link_lookup_items(s);
                    let linker_folder_path = s
                        .selected_note_obj()
                        .map(|note| note_folder_path(&s.notes, note.folder_id))
                        .unwrap_or_default();
                    let replacement =
                        internal_link_markdown_replacement(&link, &items, &linker_folder_path);
                    if let Some(url_start) = replacement.rfind("](") {
                        let url = replacement[url_start + 2..replacement.len().saturating_sub(1)]
                            .to_string();
                        s.open_internal_url(&url);
                    }
                    return true;
                }
            }
            false
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key != Key::Tab {
                return false;
            }
            let indent_size = s.preferences.preferences().notes_editor_indent_size.max(1) as usize;
            let (start, end) = s.note_editor.range();
            if ev.mods.shift {
                let line_start = s.note_editor.text[..start]
                    .rfind('\n')
                    .map_or(0, |index| index + 1);
                let removable = s.note_editor.text[line_start..]
                    .chars()
                    .take(indent_size)
                    .take_while(|ch| *ch == ' ')
                    .count();
                if removable > 0 {
                    s.note_editor
                        .set_selection(line_start, line_start + removable);
                    s.note_editor.insert("");
                    s.note_editor.set_selection(
                        start.saturating_sub(removable),
                        start.saturating_sub(removable),
                    );
                    s.mark_note_dirty(tx);
                }
            } else {
                s.note_editor.set_selection(start, end);
                s.note_editor.insert(&" ".repeat(indent_size));
                s.mark_note_dirty(tx);
            }
            s.update_note_link_picker();
            true
        })
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            s.mark_note_dirty(tx);
            s.update_note_link_picker();
        });
        let editor = if s.note_editor_mode == NotesEditorMode::LivePreview {
            let caret = if s.note_editor.focused {
                s.note_editor.range().0
            } else {
                usize::MAX
            };
            let (mut concealed, replacements) =
                markdown_live_preview_projection(&s.note_editor.text, caret);
            let blocks = markdown_live_blocks(&s.note_editor.text, caret);
            let note_image_context = s.selected_note_obj().and_then(|note| {
                s.notes
                    .note_absolute_path(note.id)
                    .map(|path| (s.notes.notes_root().to_path_buf(), path))
            });
            let mut line_widgets = Vec::new();
            for (index, block) in blocks.iter().enumerate() {
                let widget = match &block.kind {
                    MarkdownLiveBlockKind::Table => {
                        markdown_live_table_widget(&block.source, index)
                    }
                    MarkdownLiveBlockKind::Mermaid => {
                        markdown_live_mermaid_widget(&block.source, index, s.note_live_widget_width)
                    }
                    MarkdownLiveBlockKind::Image { target, alt } => {
                        note_image_context.as_ref().and_then(|(root, path)| {
                            markdown_live_image_widget(
                                target,
                                alt,
                                index,
                                s.note_live_widget_width,
                                &s.image_cache,
                                &s.drawings,
                                root,
                                path,
                            )
                        })
                    }
                };
                let conceal_source =
                    widget.is_some() || !matches!(block.kind, MarkdownLiveBlockKind::Image { .. });
                if conceal_source {
                    concealed.push(block.range.clone());
                }
                if let Some((height, child)) = widget {
                    let drawing_open_id = match &block.kind {
                        MarkdownLiveBlockKind::Image { target, .. } => target
                            .strip_prefix("masscode://drawing/")
                            .map(percent_decode_path),
                        _ => None,
                    };
                    line_widgets.push((block.anchor, height, child, drawing_open_id));
                }
            }
            let mut editor = editor.conceal(concealed).replace_ranges(replacements);
            for (anchor, height, child, drawing_open_id) in line_widgets {
                let child = child
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if tx.mods().primary()
                            && let Some(id) = drawing_open_id.clone()
                        {
                            s.select_space(Space::Drawings);
                            s.select_drawing(id);
                        } else {
                            s.reveal_note_editor_position(anchor, tx);
                        }
                    })
                    .on_layout_tx(|s: &mut State, rect, _| {
                        s.note_live_widget_width = rect[2];
                    });
                editor = editor.line_widget(anchor, height, child);
            }
            editor
        } else {
            editor
        };
        let editor = if s.note_editor_mode == NotesEditorMode::LivePreview
            && notes_editor_preferences.notes_editor_limit_width
        {
            editor.max_w(700.0).self_center()
        } else {
            editor
        };
        if let Some(picker) = note_link_picker_overlay(s) {
            col()
                .key("note-editor-with-link-picker")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(editor)
                .child(picker)
                .into()
        } else {
            editor
        }
    } else {
        let notes_editor_preferences = s.preferences.preferences();
        let markdown_width = (s.note_preview_width - 36.0).clamp(120.0, 680.0);
        let markdown_style = MarkdownStyle::from_kit(&KIT).diagram_max_width(markdown_width);
        let preview_image_context = s.selected_note_obj().and_then(|note| {
            s.notes
                .note_absolute_path(note.id)
                .map(|path| (s.notes.notes_root().to_path_buf(), path))
        });
        let preview_image_cache = s.image_cache.clone();
        let preview_drawings = s.drawings.clone();
        let preview_content = col()
            .key("note-preview-content")
            .w_full()
            .px(18.0)
            .py(16.0)
            .on_layout_tx(|s: &mut State, rect, _| {
                s.note_preview_width = rect[2];
            })
            .child(
                Markdown::new(s.note_editor.text.clone())
                    .style(markdown_style)
                    .images(move |source| {
                        let (root, path) = preview_image_context.as_ref()?;
                        let image = embedded_note_image_for_source(
                            &preview_image_cache,
                            &preview_drawings,
                            root,
                            path,
                            source,
                            (markdown_width / 24.0).ceil() * 24.0,
                        )?;
                        if !image.is_ready() && image.error().is_none() {
                            let _ = image.wait();
                        }
                        Some(image)
                    })
                    .input_transform(link_transform)
                    .image_frame(|element, frame| {
                        if let Some(encoded_id) = frame.src.strip_prefix("masscode://drawing/") {
                            let id = percent_decode_path(encoded_id);
                            element
                                .key(format!("note-drawing-preview-{id}"))
                                .role("button")
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.select_space(Space::Drawings);
                                    s.select_drawing(id.clone());
                                })
                        } else {
                            element
                        }
                    })
                    .link_pill(|url| {
                        (url.starts_with("masscode-note:")
                            || url.starts_with("masscode-snippet:")
                            || url.starts_with("masscode-http:")
                            || url.starts_with("masscode-planned:"))
                        .then(|| {
                            (
                                if url.starts_with("masscode-note:missing:") {
                                    PillStyle::new()
                                        .bg(MC.danger.alpha(0.14))
                                        .ring(MC.danger.alpha(0.42), 1.0)
                                        .radius(999.0)
                                } else {
                                    PillStyle::new()
                                        .bg(MC.accent.alpha(0.22))
                                        .ring(MC.accent.alpha(0.45), 1.0)
                                        .radius(999.0)
                                },
                                None,
                            )
                        })
                    })
                    .link_pill_key(link_key)
                    .selectable(true)
                    .on_link_hover(|s: &mut State, url, rect, _: &mut Tx| {
                        s.note_link_hover =
                            url.zip(rect).map(|(url, rect)| (url.to_string(), rect));
                    })
                    .on_link_hover_key("notes-internal-links")
                    .on_link(|s: &mut State, url| s.open_internal_url(url))
                    .on_task(|s: &mut State, _: &str, offset: usize, checked: bool| {
                        let marker = offset + 1;
                        if marker < s.note_editor.text.len() {
                            let mut source = s.note_editor.text.clone();
                            source
                                .replace_range(marker..marker + 1, if checked { "x" } else { " " });
                            s.note_editor.replace_text(source);
                            s.note_dirty = true;
                        }
                    })
                    .build(&KIT),
            );
        let preview_content = if notes_editor_preferences.notes_editor_limit_width {
            preview_content.max_w(700.0).self_center()
        } else {
            preview_content
        };
        let preview = col()
            .key("note-preview-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(preview_content);
        if let Some(hover) = note_link_hover_overlay(s, !note.tags.is_empty()) {
            col()
                .key("note-preview-with-link-hover")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(preview)
                .child(hover)
                .into()
        } else {
            preview.into()
        }
    };

    let body_area: El = if s.note_inspector_open {
        row()
            .key("note-body-with-inspector")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(body)
            .child(note_inspector(s, &note))
            .into()
    } else {
        body
    };

    let words = s.note_editor.text.split_whitespace().count();
    let symbols = s.note_editor.text.chars().count();
    let mut detail = col()
        .key("note-detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(header);
    if !note.tags.is_empty() {
        let mut tags_row = row()
            .key("note-tags-row")
            .h(32.0)
            .px(14.0)
            .center_y()
            .gap(7.0);
        for tag_id in &note.tags {
            let Some(tag) = s.notes.tags().iter().find(|tag| tag.id == *tag_id) else {
                continue;
            };
            let tag_id = *tag_id;
            tags_row = tags_row.child(
                row()
                    .key(format!("note-chip-{tag_id}"))
                    .role("button")
                    .label(format!("Remove tag {}", tag.name))
                    .help("Remove tag")
                    .focusable(true)
                    .h(20.0)
                    .px(7.0)
                    .center_y()
                    .gap(4.0)
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(move |s: &mut State, _: &mut Tx| s.remove_note_tag(id, tag_id))
                    .child(text(tag.name.clone()).font(type_::LABEL).color(MC.text))
                    .child(text("×").font(type_::LABEL).color(MC.faint)),
            );
        }
        detail = detail.child(tags_row);
    }
    if note.properties.get("type").and_then(|value| value.as_str()) == Some("task") {
        detail = detail.child(note_task_metadata_bar(s, &note));
    }
    detail
        .child(divider_horizontal("note-header-divider"))
        .child(body_area)
        .child(
            row()
                .key("note-footer")
                .h(28.0)
                .px(14.0)
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .key("note-editor-mode-menu")
                        .role("button")
                        .label(format!("Notes editor mode: {}", s.note_editor_mode.label()))
                        .focusable(true)
                        .h(22.0)
                        .px(6.0)
                        .center_y()
                        .gap(4.0)
                        .radius(4.0)
                        .fill(Color::TRANSPARENT)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let current = s.note_editor_mode;
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("mode-raw", "Raw")
                                        .checked(current == NotesEditorMode::Raw),
                                )
                                .item(
                                    PopupItem::new("mode-live-preview", "Live Preview")
                                        .checked(current == NotesEditorMode::LivePreview),
                                )
                                .item(
                                    PopupItem::new("mode-preview", "Preview")
                                        .checked(current == NotesEditorMode::Preview),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 790.0, y: 700.0 },
                                |s: &mut State, picked, _: &mut Tx| {
                                    let mode = match picked.as_deref() {
                                        Some("mode-raw") => Some(NotesEditorMode::Raw),
                                        Some("mode-live-preview") => {
                                            Some(NotesEditorMode::LivePreview)
                                        }
                                        Some("mode-preview") => Some(NotesEditorMode::Preview),
                                        _ => None,
                                    };
                                    if let Some(mode) = mode {
                                        s.set_note_editor_mode(mode);
                                    }
                                },
                            );
                        })
                        .child(
                            text(s.note_editor_mode.label())
                                .font(type_::LABEL)
                                .color(MC.faint),
                        )
                        .child(text("⌄").font(type_::LABEL).color(MC.faint)),
                )
                .child(spacer().w(0.0))
                .child(
                    text(format!("Words {words}, Symbols {symbols}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn laser_points(radius: f32) -> Vec<[f32; 2]> {
    (0..20)
        .map(|index| {
            let angle = index as f32 / 20.0 * std::f32::consts::TAU;
            [radius + angle.cos() * radius, radius + angle.sin() * radius]
        })
        .collect()
}

fn note_presentation(s: &State) -> El {
    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let Some(note) = s.selected_note_obj() else {
        return col()
            .key("notes-presentation-empty")
            .w_full()
            .grow(1.0)
            .center()
            .fill(MC.editor)
            .child(text("No note selected").font(type_::BODY).color(MC.muted))
            .into();
    };
    let ids = s
        .note_visible
        .iter()
        .map(|note| note.id)
        .collect::<Vec<_>>();
    let index = ids
        .iter()
        .position(|id| Some(*id) == s.selected_note)
        .unwrap_or(0);
    let (link_transform, link_key) = note_link_transform(s);
    let content = col()
        .key("notes-presentation-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .center()
        .py(28.0)
        .child(
            col()
                .key("notes-presentation-content")
                .w(760.0)
                .scale(s.note_presentation_zoom)
                .child(
                    Markdown::new(s.note_editor.text.clone())
                        .input_transform(link_transform)
                        .link_pill(|url| {
                            (url.starts_with("masscode-note:")
                                || url.starts_with("masscode-snippet:")
                                || url.starts_with("masscode-http:")
                                || url.starts_with("masscode-planned:"))
                            .then(|| {
                                (
                                    if url.starts_with("masscode-note:missing:") {
                                        PillStyle::new()
                                            .bg(MC.danger.alpha(0.14))
                                            .ring(MC.danger.alpha(0.42), 1.0)
                                            .radius(999.0)
                                    } else {
                                        PillStyle::new()
                                            .bg(MC.accent.alpha(0.22))
                                            .ring(MC.accent.alpha(0.45), 1.0)
                                            .radius(999.0)
                                    },
                                    None,
                                )
                            })
                        })
                        .link_pill_key(link_key)
                        .selectable(true)
                        .on_link(|s: &mut State, url| {
                            if let Some(id) = url
                                .strip_prefix("masscode-note:")
                                .and_then(|id| id.parse::<Id>().ok())
                            {
                                s.select_note(id);
                            }
                        })
                        .build(&KIT),
                ),
        );
    let mut root = col()
        .key("notes-presentation")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.editor)
        .on_pointer_move_local(|s: &mut State, pointer, tx: &mut Tx| {
            s.note_presentation_pointer = [pointer.x, pointer.y];
            if s.note_presentation_laser {
                tx.instant();
            }
        })
        .child(content)
        .child(
            row()
                .key("notes-presentation-controls")
                .h(40.0)
                .px(24.0)
                .center_y()
                .gap(5.0)
                .fill(MC.sidebar)
                .child(small_icon_button(
                    "notes-presentation-fullscreen".into(),
                    &icons::MAXIMIZE,
                    "Toggle fullscreen",
                    |_: &mut State, tx: &mut Tx| tx.toggle_full_screen(),
                ))
                .child(small_icon_button(
                    "notes-presentation-prev".into(),
                    &icons::ARROW_LEFT,
                    "Previous note",
                    |s: &mut State, _: &mut Tx| s.presentation_step(-1),
                ))
                .child(small_icon_button(
                    "notes-presentation-next".into(),
                    &icons::ARROW_RIGHT,
                    "Next note",
                    |s: &mut State, _: &mut Tx| s.presentation_step(1),
                ))
                .child(small_icon_button(
                    "notes-presentation-laser".into(),
                    &icons::ZAP,
                    "Toggle laser pointer",
                    |s: &mut State, _: &mut Tx| {
                        s.note_presentation_laser = !s.note_presentation_laser;
                    },
                ))
                .child(small_icon_button(
                    "notes-presentation-zoom-out".into(),
                    &icons::MINUS,
                    "Zoom out",
                    |s: &mut State, _: &mut Tx| {
                        s.note_presentation_zoom = (s.note_presentation_zoom - 0.1).max(0.6);
                    },
                ))
                .child(
                    text(format!("{:.0}%", s.note_presentation_zoom * 100.0))
                        .font(type_::LABEL)
                        .color(MC.muted),
                )
                .child(small_icon_button(
                    "notes-presentation-zoom-in".into(),
                    &icons::PLUS,
                    "Zoom in",
                    |s: &mut State, _: &mut Tx| {
                        s.note_presentation_zoom = (s.note_presentation_zoom + 0.1).min(2.5);
                    },
                ))
                .child(spacer())
                .child(
                    text(format!("{} / {}", index + 1, ids.len().max(1)))
                        .font(type_::LABEL)
                        .color(MC.muted),
                ),
        );
    root = root.child(
        small_icon_button(
            "notes-presentation-close".into(),
            &icons::X,
            "Close presentation",
            |s: &mut State, _: &mut Tx| s.note_presentation_open = false,
        )
        .absolute(8.0, 8.0),
    );
    if s.note_presentation_laser {
        let [x, y] = s.note_presentation_pointer;
        root = root.child(
            canvas(Shape::new().fill(laser_points(7.0), MC.accent.alpha(0.22)))
                .key("notes-presentation-laser-dot")
                .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
                .size(14.0, 14.0),
        );
        root = root.child(
            canvas(Shape::new().fill(laser_points(3.0), rgb(255, 70, 70)))
                .key("notes-presentation-laser-core")
                .absolute((x - 3.0).max(0.0), (y - 3.0).max(0.0))
                .size(6.0, 6.0),
        );
    }
    let _ = note;
    root.into()
}

fn notes_space(s: &State) -> El {
    if s.note_presentation_open {
        return note_presentation(s);
    }
    let content: El = match s.notes_view {
        NotesView::Workspace => {
            let mut workspace = row()
                .key("notes-workspace-columns")
                .w_full()
                .grow(1.0)
                .min_h(0.0);
            if s.notes_layout_mode != LayoutMode::EditorOnly {
                workspace = workspace
                    .child(notes_list(s))
                    .child(resize_handle("list-resize", false));
            }
            workspace.child(note_detail(s)).into()
        }
        NotesView::Dashboard => notes_dashboard(s),
        NotesView::Graph => notes_graph_view(s),
    };
    let mut space = row().key("notes-space").w_full().grow(1.0).min_h(0.0);
    if s.notes_layout_mode == LayoutMode::AllPanels {
        space = space
            .child(notes_sidebar(s))
            .child(resize_handle("sidebar-resize", true));
    }
    space.child(content)
}

fn http_method_label(request: &HttpRequest) -> String {
    if request.protocol.as_deref() == Some("websocket") {
        "WS".into()
    } else {
        request.method.clone()
    }
}

fn http_method_color(method: &str) -> Color {
    match method {
        "GET" => rgb(78, 178, 112),
        "POST" => rgb(225, 164, 54),
        "PUT" => rgb(79, 140, 201),
        "PATCH" => rgb(172, 116, 216),
        "DELETE" => rgb(215, 91, 91),
        "WS" => rgb(91, 171, 215),
        _ => rgb(130, 130, 130),
    }
}

fn http_editor_tab_button(
    key: &'static str,
    label: &'static str,
    tab: HttpEditorTab,
    active: bool,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(9.0)
        .center()
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http_editor_tab = tab)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { MC.text_strong } else { MC.muted }),
        )
}

fn format_http_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f32 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f32 / (1024.0 * 1024.0))
    }
}

fn http_response_tab_button(
    key: &'static str,
    label: &'static str,
    tab: HttpResponseTab,
    active: bool,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(9.0)
        .center()
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http_response_tab = tab)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { MC.text_strong } else { MC.muted }),
        )
}

fn response_meta_text(content: String, color: Color) -> El {
    row()
        .pl(12.0)
        .center_y()
        .child(text(content).font(type_::LABEL.mono()).color(color))
        .into()
}

fn http_response_section_button(
    key: String,
    label: String,
    section: HttpResponseSection,
    active: bool,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(26.0)
        .px(8.0)
        .center()
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http_response_section = section)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { MC.text_strong } else { MC.muted }),
        )
}

fn http_response_result_counts(s: &State) -> (usize, usize, usize, usize) {
    let script_results = s
        .http_script_results
        .iter()
        .map(|(_, execution)| {
            usize::from(execution.error.is_none() && execution.tests.iter().all(|test| test.ok))
        })
        .sum::<usize>();
    let runtime_total = s.http_script_results.len()
        + s.http_runtime_evaluation
            .as_ref()
            .map(|evaluation| evaluation.extractions.len() + evaluation.assertions.len())
            .unwrap_or_default();
    let runtime_passed = script_results
        + s.http_runtime_evaluation
            .as_ref()
            .map(|evaluation| {
                evaluation
                    .extractions
                    .iter()
                    .chain(evaluation.assertions.iter())
                    .filter(|result| result.ok)
                    .count()
            })
            .unwrap_or_default();
    let assertion_total = s
        .http_script_results
        .iter()
        .map(|(_, execution)| {
            if execution.error.is_some() {
                1
            } else {
                execution.tests.len()
            }
        })
        .sum::<usize>()
        + s.http_runtime_evaluation
            .as_ref()
            .map(|evaluation| evaluation.assertions.len())
            .unwrap_or_default();
    let assertion_passed = s
        .http_script_results
        .iter()
        .flat_map(|(_, execution)| execution.tests.iter())
        .filter(|test| test.ok)
        .count()
        + s.http_runtime_evaluation
            .as_ref()
            .map(|evaluation| {
                evaluation
                    .assertions
                    .iter()
                    .filter(|result| result.ok)
                    .count()
            })
            .unwrap_or_default();
    (
        runtime_total,
        runtime_passed,
        assertion_total,
        assertion_passed,
    )
}

fn http_response_tests_view(s: &State) -> El {
    let mut rows = col()
        .key("http-response-test-rows")
        .w_full()
        .gap(4.0)
        .py(6.0);
    for (phase_index, (phase, execution)) in s.http_script_results.iter().enumerate() {
        let mut card = col()
            .key(format!("http-response-script-{phase_index}"))
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(3.0)
            .fill(
                if execution.error.is_some() || execution.tests.iter().any(|test| !test.ok) {
                    rgb(82, 42, 42)
                } else {
                    MC.list
                },
            )
            .child(
                row()
                    .h(20.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(if execution.error.is_some() {
                            "✕"
                        } else {
                            "✓"
                        })
                        .font(type_::LABEL)
                        .color(if execution.error.is_some() {
                            rgb(215, 91, 91)
                        } else {
                            rgb(78, 178, 112)
                        }),
                    )
                    .child(text(phase.clone()).font(type_::LABEL).color(MC.text)),
            );
        if let Some(error) = &execution.error {
            card = card.child(
                text(error.clone())
                    .font(type_::LABEL.mono())
                    .color(rgb(215, 91, 91))
                    .wrap(),
            );
        }
        for test in &execution.tests {
            card = card.child(
                row()
                    .h(19.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(if test.ok { "✓" } else { "✕" })
                            .font(type_::LABEL)
                            .color(if test.ok {
                                rgb(78, 178, 112)
                            } else {
                                rgb(215, 91, 91)
                            }),
                    )
                    .child(text(test.name.clone()).font(type_::LABEL).color(MC.text)),
            );
        }
        for log in execution.logs.iter().take(20) {
            card = card.child(
                text(log.clone())
                    .font(type_::LABEL.mono())
                    .color(MC.faint)
                    .wrap(),
            );
        }
        rows = rows.child(card);
    }
    if let Some(evaluation) = &s.http_runtime_evaluation {
        for (kind, results) in [
            ("extraction", &evaluation.extractions),
            ("assertion", &evaluation.assertions),
        ] {
            for (index, result) in results.iter().enumerate() {
                rows = rows.child(
                    row()
                        .key(format!("http-response-runtime-{kind}-{index}"))
                        .w_full()
                        .min_h(28.0)
                        .px(10.0)
                        .center_y()
                        .gap(8.0)
                        .fill(if result.ok { MC.list } else { rgb(82, 42, 42) })
                        .child(
                            text(if result.ok { "✓" } else { "✕" })
                                .font(type_::LABEL)
                                .color(if result.ok {
                                    rgb(78, 178, 112)
                                } else {
                                    rgb(215, 91, 91)
                                }),
                        )
                        .child(
                            text(result.name.clone())
                                .font(type_::BODY)
                                .color(MC.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(result.error_code.clone().unwrap_or_else(|| kind.into()))
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            }
        }
    }
    col()
        .key("http-response-tests-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(rows)
        .into()
}

fn formatted_http_response_body(response: &HttpResponseSnapshot) -> String {
    if response.body_kind == "json" {
        serde_json::from_str::<serde_json::Value>(&response.body)
            .ok()
            .and_then(|value| serde_json::to_string_pretty(&value).ok())
            .unwrap_or_else(|| response.body.clone())
    } else {
        response.body.clone()
    }
}

fn http_response_body_view(s: &State, response: &HttpResponseSnapshot) -> El {
    if response.body_kind == "binary" {
        return col()
            .key("http-response-binary")
            .w_full()
            .grow(1.0)
            .center()
            .child(
                text("Binary response body is not displayed")
                    .font(type_::BODY)
                    .color(MC.muted),
            )
            .into();
    }
    let language = if response.body_kind == "json" {
        "json"
    } else {
        "text"
    };
    let spans = syntax_spans(&s.http_response_body_edit.text, language);
    let input = text_input(&s.http_response_body_edit, type_::BODY.mono().lh(20.0))
        .key("http-response-body-viewer")
        .label("HTTP response body")
        .placeholder("", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .py(6.0)
        .fill(MC.editor)
        .read_only(true)
        .return_inserts_newline(true)
        .spans(spans)
        .rich_style(RichStyle {
            code_bg: Color::TRANSPARENT,
            code_block_bg: Color::TRANSPARENT,
            ..RichStyle::default()
        })
        .code_block_style(
            CodeBlockStyle::new()
                .line_numbers(true)
                .padding(0.0, 0.0)
                .spacing(0.0)
                .line_number_color(MC.faint)
                .gutter_divider(Color::TRANSPARENT),
        )
        .on_edit(|s: &mut State| &mut s.http_response_body_edit);
    http_wrapped_editor(input, s.preferences.preferences().http_wrap_lines).into()
}

fn http_response_headers_view(response: &HttpResponseSnapshot) -> El {
    let mut rows = col().key("http-response-header-rows").w_full().gap(1.0);
    for (index, header) in response.headers.iter().enumerate() {
        rows = rows.child(
            row()
                .key(format!("response-header-{index}"))
                .min_h(26.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(header.key.clone())
                        .font(type_::BODY.mono())
                        .color(MC.faint)
                        .w(190.0)
                        .truncate(),
                )
                .child(
                    text(header.value.clone())
                        .font(type_::BODY.mono())
                        .color(MC.text)
                        .grow(1.0)
                        .wrap(),
                ),
        );
    }
    col()
        .key("http-response-headers-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(rows)
        .into()
}

fn http_request_sidebar_row(s: &State, request: &HttpRequest, depth: f32) -> El {
    let id = request.id;
    let selected = s.http_selected == Some(id);
    let in_trash = request.is_deleted == 1;
    let is_favorite = request.is_favorites == 1;
    row()
        .key(format!("http-request-{id}"))
        .role("listitem")
        .label(format!("HTTP request {}", request.name))
        .focusable(true)
        .w_full()
        .h(30.0)
        .pl(8.0 + depth * 14.0)
        .pr(5.0)
        .center_y()
        .gap(5.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_drag_payload(move |_: &State| {
            Some(DragPayload::tagged(
                "masscode/http-requests",
                HttpRequestDrag(id),
            ))
        })
        .drag_preview_label(request.name.clone())
        .on_press(move |s: &mut State, _: &mut Tx| s.select_http_request(id))
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_http_request(id);
            let mut menu = PopupMenu::new()
                .item(PopupItem::new(
                    "favorite",
                    if is_favorite {
                        "Remove from Favorites"
                    } else {
                        "Add to Favorites"
                    },
                ))
                .item(PopupItem::new("reveal", "Reveal in File Manager"))
                .item(PopupItem::new("copy-request", "Copy as cURL"))
                .item(PopupItem::new("copy-link", "Copy Request Link"))
                .item(PopupItem::new("duplicate", "Duplicate"));
            menu = if in_trash {
                menu.item(PopupItem::new("restore", "Restore"))
                    .item(PopupItem::new("delete", "Delete Permanently"))
            } else {
                menu.item(PopupItem::new("trash", "Move to Trash"))
            };
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("favorite") => s.toggle_http_favorite(id),
                    Some("reveal") => s.reveal_http_request_in_file_manager(id),
                    Some("copy-request") => {
                        if let Some(request) = s.http.request(id) {
                            let variables = s.active_http_preview_variables();
                            let url =
                                scripta_core::interpolate_http_variables(&request.url, &variables);
                            let scope = s.root.to_string_lossy().into_owned();
                            let automatic = scripta_core::http_cookie_header_for_url(&scope, &url);
                            let automatic = if automatic.is_empty() {
                                None
                            } else {
                                Some(automatic.as_str())
                            };
                            match scripta_core::build_http_curl_preview(
                                request, &variables, automatic,
                            ) {
                                Ok(command) => {
                                    tx.copy(command);
                                    s.status = "cURL command copied".into();
                                }
                                Err(error) => s.status = format!("cURL preview failed: {error}"),
                            }
                        }
                    }
                    Some("copy-link") => {
                        let link = format!("masscode://goto?httpRequestId={id}");
                        tx.copy(link);
                        s.status = "Request link copied".into();
                    }
                    Some("duplicate") => s.duplicate_http_request(id),
                    Some("restore") => s.trash_or_restore_http_request(id, false),
                    Some("delete") => {
                        if let Err(error) = s.http.delete_request_permanently(id) {
                            s.status = format!("Delete failed: {error}");
                        } else {
                            s.ensure_http_selection();
                        }
                    }
                    Some("trash") => s.trash_or_restore_http_request(id, true),
                    _ => {}
                },
            );
        })
        .child(
            text(http_method_label(request))
                .font(type_::LABEL)
                .color(http_method_color(&http_method_label(request)))
                .w(48.0),
        )
        .child(
            text(request.name.clone())
                .font(type_::BODY)
                .color(if in_trash { MC.muted } else { MC.text })
                .grow(1.0)
                .truncate(),
        )
        .child(if request.is_favorites == 1 {
            icon(&icons::STAR, 11.0).color(rgb(225, 164, 54)).into()
        } else {
            text("").font(type_::LABEL).into()
        })
}

fn http_folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .http
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .cloned()
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        let selected = s.http_selected_folder == Some(id);
        rows.push(
            row()
                .key(format!("http-folder-{id}"))
                .role("treeitem")
                .label(format!("HTTP collection {}", folder.name))
                .focusable(true)
                .w_full()
                .h(30.0)
                .pl(8.0 + depth * 14.0)
                .pr(6.0)
                .center_y()
                .gap(6.0)
                .fill(if selected {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(if selected { MC.selected } else { MC.hover })
                .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<HttpRequestDrag>())
                .on_payload_drop_as(
                    move |s: &mut State, drag: &HttpRequestDrag, _, _: &mut Tx| {
                        s.move_http_request_to_folder(drag.0, Some(id));
                    },
                )
                .on_press(move |s: &mut State, _: &mut Tx| s.select_http_folder(Some(id)))
                .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
                    s.select_http_folder(Some(id));
                    let menu = PopupMenu::new()
                        .item(PopupItem::new(
                            "toggle",
                            if folder.is_open == 1 {
                                "Collapse"
                            } else {
                                "Expand"
                            },
                        ))
                        .item(PopupItem::new("new-request", "New Request"))
                        .item(PopupItem::new("delete", "Delete Collection"));
                    tx.popup_menu(
                        menu,
                        press,
                        move |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                            Some("toggle") => s.toggle_http_folder_open(id),
                            Some("new-request") => s.new_http_request(),
                            Some("delete") => s.delete_http_folder(id),
                            _ => {}
                        },
                    );
                })
                .child(
                    row()
                        .key(format!("http-folder-disclosure-{id}"))
                        .role("button")
                        .label(if folder.is_open == 1 {
                            "Collapse collection"
                        } else {
                            "Expand collection"
                        })
                        .focusable(true)
                        .w(16.0)
                        .h(18.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| s.toggle_http_folder_open(id))
                        .child(
                            icon(
                                if folder.is_open == 1 {
                                    &icons::CHEVRON_DOWN
                                } else {
                                    &icons::CHEVRON_UP
                                },
                                10.0,
                            )
                            .color(MC.faint),
                        ),
                )
                .child(icon(&icons::FOLDER, 13.0).color(MC.faint))
                .child(
                    text(folder.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
        if folder.is_open == 1 {
            let mut requests = s
                .http
                .requests()
                .iter()
                .filter(|request| {
                    request.folder_id == Some(id) && s.http_request_tree_matches(request)
                })
                .cloned()
                .collect::<Vec<_>>();
            requests.sort_by_key(|request| request.name.to_lowercase());
            for request in requests {
                rows.push(http_request_sidebar_row(s, &request, depth + 1.0));
            }
            rows.extend(http_folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

fn http_sidebar(s: &State) -> El {
    let library_rows = col()
        .key("http-library-rows")
        .w_full()
        .gap(1.0)
        .child(
            sidebar_row(
                "http-library-inbox".into(),
                &icons::INBOX,
                "Inbox".into(),
                s.http_selected_folder.is_none() && s.http_library_mode == LibraryMode::Inbox,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_http_library(LibraryMode::Inbox),
            )
            .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<HttpRequestDrag>())
            .on_payload_drop_as(
                |s: &mut State, drag: &HttpRequestDrag, _, _: &mut Tx| {
                    s.move_http_request_to_folder(drag.0, None);
                },
            ),
        )
        .child(sidebar_row(
            "http-library-favorites".into(),
            &icons::STAR,
            "Favorites".into(),
            s.http_selected_folder.is_none() && s.http_library_mode == LibraryMode::Favorites,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_http_library(LibraryMode::Favorites),
        ))
        .child(
            sidebar_row(
                "http-library-all".into(),
                &icons::LIBRARY,
                "All Requests".into(),
                s.http_selected_folder.is_none() && s.http_library_mode == LibraryMode::All,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_http_library(LibraryMode::All),
            )
            .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<HttpRequestDrag>())
            .on_payload_drop_as(
                |s: &mut State, drag: &HttpRequestDrag, _, _: &mut Tx| {
                    s.move_http_request_to_folder(drag.0, None);
                },
            ),
        )
        .child(
            sidebar_row(
                "http-library-trash".into(),
                &icons::TRASH,
                "Trash".into(),
                s.http_library_mode == LibraryMode::Trash,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_http_library(LibraryMode::Trash),
            )
            .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<HttpRequestDrag>())
            .on_payload_drop_as(
                |s: &mut State, drag: &HttpRequestDrag, _, _: &mut Tx| {
                    s.trash_or_restore_http_request(drag.0, true);
                },
            ),
        );

    let mut collection_rows = col().key("http-collection-rows").w_full().gap(1.0);
    for row_el in http_folder_rows(s, None, 0.0) {
        collection_rows = collection_rows.child(row_el);
    }
    let mut unfiled = s
        .http
        .requests()
        .iter()
        .filter(|request| {
            request.folder_id.is_none()
                && s.http_selected_folder.is_none()
                && s.http_request_matches(request)
        })
        .cloned()
        .collect::<Vec<_>>();
    unfiled.sort_by_key(|request| request.name.to_lowercase());
    for request in unfiled {
        collection_rows = collection_rows.child(http_request_sidebar_row(s, &request, 0.0));
    }

    let mut environment_rows = col().key("http-environment-rows").w_full().gap(1.0);
    for environment in s.http.environments() {
        let id = environment.id;
        let active = s.http.active_environment_id() == Some(id);
        environment_rows = environment_rows.child(
            row()
                .key(format!("http-environment-{id}"))
                .role("button")
                .label(format!("Use HTTP environment {}", environment.name))
                .focusable(true)
                .w_full()
                .h(26.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    if let Err(error) = s.http.select_environment(Some(id)) {
                        s.status = format!("Environment failed: {error}");
                    } else {
                        s.load_http_environment_editor();
                    }
                })
                .child(text("●").font(type_::LABEL).color(if active {
                    rgb(78, 178, 112)
                } else {
                    MC.faint
                }))
                .child(
                    text(environment.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    col()
        .key("http-sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(MC.sidebar)
        .px(5.0)
        .py(8.0)
        .gap(2.0)
        .child(
            row()
                .key("http-sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text("HTTP Client")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "import-http".into(),
                    &icons::UPLOAD,
                    "Import HTTP collections",
                    |s: &mut State, _: &mut Tx| s.open_http_import_dialog(),
                ))
                .child(small_icon_button(
                    "new-http-request".into(),
                    &icons::PLUS,
                    "New request",
                    |s: &mut State, _: &mut Tx| s.new_http_request(),
                )),
        )
        .child(
            row()
                .key("http-search-row")
                .h(36.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .child(icon(&icons::SEARCH, 13.0).color(MC.faint))
                .child(
                    text_input(&s.http_query, type_::BODY)
                        .key("http-search")
                        .label("Search HTTP requests")
                        .placeholder("Search requests", MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(27.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.http_query)
                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                            let deadline = tx.clock() + 0.2;
                            s.http_search_deadline = Some(deadline);
                            tx.wake_at(deadline);
                        }),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(8.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text("LIBRARY")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(library_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("http-collections-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text("COLLECTIONS")
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                                .child(small_icon_button(
                                    "add-http-collection".into(),
                                    &icons::PLUS,
                                    "New collection",
                                    |s: &mut State, _: &mut Tx| match s
                                        .http
                                        .create_folder("New collection", s.http_selected_folder)
                                    {
                                        Ok(id) => s.select_http_folder(Some(id)),
                                        Err(error) => {
                                            s.status = format!("Create collection failed: {error}")
                                        }
                                    },
                                )),
                        )
                        .child(collection_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("http-environments-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text("ENVIRONMENTS")
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                                .child(
                                    row()
                                        .key("http-environment-add")
                                        .role("button")
                                        .label("Create HTTP environment")
                                        .focusable(true)
                                        .w(20.0)
                                        .h(20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, _: &mut Tx| {
                                            s.create_http_environment()
                                        })
                                        .child(text("+").font(type_::LABEL).color(MC.muted)),
                                ),
                        )
                        .child(environment_rows),
                ),
        )
        .child(
            row()
                .key("http-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn http_editable_key_value_rows(s: &State, kind: HttpTableKind) -> El {
    http_editable_key_value_rows_height(s, kind, 176.0)
}

fn http_editable_key_value_rows_height(s: &State, kind: HttpTableKind, height: f32) -> El {
    let (key_edits, value_edits, enabled, prefix, empty_label) = match kind {
        HttpTableKind::Params => (
            &s.http_param_key_edits,
            &s.http_param_value_edits,
            &s.http_param_enabled,
            "http-param-edit",
            "Add query parameter",
        ),
        HttpTableKind::Headers => (
            &s.http_header_key_edits,
            &s.http_header_value_edits,
            &s.http_header_enabled,
            "http-header-edit",
            "Add header",
        ),
        HttpTableKind::FormData => (
            &s.http_form_key_edits,
            &s.http_form_value_edits,
            &s.http_form_enabled,
            "http-form-edit",
            "Add form entry",
        ),
    };
    let mut rows = col().key(prefix).w_full().gap(1.0);
    for index in 0..key_edits.len() {
        let row_enabled = enabled.get(index).copied().unwrap_or(true);
        rows = rows.child(
            row()
                .key(format!("{prefix}-{index}"))
                .h(34.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .fill(if index % 2 == 0 {
                    MC.hover.alpha(0.35)
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    row()
                        .key(format!("{prefix}-enabled-{index}"))
                        .role("checkbox")
                        .label("Toggle entry")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .fill(if row_enabled {
                            MC.accent.alpha(0.25)
                        } else {
                            MC.hover
                        })
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.toggle_http_table_row(kind, index, tx)
                        })
                        .child(
                            text(if row_enabled { "✓" } else { "" })
                                .font(type_::LABEL)
                                .color(MC.text_strong),
                        ),
                )
                .child(
                    text_input(&key_edits[index], type_::BODY.mono())
                        .key(format!("{prefix}-key-{index}"))
                        .label("Entry key")
                        .placeholder("key", MC.faint)
                        .single_line()
                        .color(if row_enabled { MC.text } else { MC.faint })
                        .w(190.0)
                        .h(28.0)
                        .px(5.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            let edits = match kind {
                                HttpTableKind::Params => &mut s.http_param_key_edits,
                                HttpTableKind::Headers => &mut s.http_header_key_edits,
                                HttpTableKind::FormData => &mut s.http_form_key_edits,
                            };
                            edits.get_mut(index).unwrap_or(&mut s.http_editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    text_input(&value_edits[index], type_::BODY.mono())
                        .key(format!("{prefix}-value-{index}"))
                        .label("Entry value")
                        .placeholder("value", MC.faint)
                        .single_line()
                        .color(if row_enabled { MC.text } else { MC.faint })
                        .grow(1.0)
                        .h(28.0)
                        .px(5.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            let edits = match kind {
                                HttpTableKind::Params => &mut s.http_param_value_edits,
                                HttpTableKind::Headers => &mut s.http_header_value_edits,
                                HttpTableKind::FormData => &mut s.http_form_value_edits,
                            };
                            edits.get_mut(index).unwrap_or(&mut s.http_editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(if kind == HttpTableKind::FormData {
                    row()
                        .key(format!("{prefix}-kind-{index}"))
                        .role("button")
                        .label("Toggle form entry file mode")
                        .focusable(true)
                        .w(34.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.toggle_http_form_file(index, tx)
                        })
                        .child(
                            text(if s.http_form_file.get(index).copied().unwrap_or(false) {
                                "file"
                            } else {
                                "text"
                            })
                            .font(type_::LABEL)
                            .color(MC.faint),
                        )
                } else {
                    row()
                        .key(format!("{prefix}-kind-empty-{index}"))
                        .w(0.0)
                        .h(0.0)
                })
                .child(
                    row()
                        .key(format!("{prefix}-delete-{index}"))
                        .role("button")
                        .label("Delete entry")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.remove_http_table_row(kind, index, tx)
                        })
                        .child(icon(&icons::X, 11.0).color(MC.faint)),
                ),
        );
    }
    rows = rows.child(
        row()
            .key(format!("{prefix}-add"))
            .role("button")
            .label(empty_label)
            .focusable(true)
            .h(31.0)
            .px(10.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(move |s: &mut State, tx: &mut Tx| s.add_http_table_row(kind, tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text(empty_label).font(type_::BODY).color(MC.muted)),
    );
    col()
        .key(format!("{prefix}-scroll"))
        .w_full()
        .h(height)
        .scroll(ScrollSpec::default())
        .child(rows)
        .into()
}

fn http_operator_needs_expected(operator: &str) -> bool {
    !matches!(
        operator,
        "exists" | "isString" | "isNumber" | "isBoolean" | "isArray" | "isObject" | "isNull"
    )
}

fn http_extraction_editor_rows(s: &State) -> El {
    let mut rows = col().key("http-extraction-editor-rows").w_full().gap(3.0);
    for index in 0..s.http_extraction_name_edits.len() {
        let source = s
            .http_extraction_source
            .get(index)
            .cloned()
            .unwrap_or_else(|| "json".into());
        rows = rows.child(
            row()
                .key(format!("http-extraction-row-{index}"))
                .h(30.0)
                .px(3.0)
                .center_y()
                .gap(4.0)
                .fill(if index % 2 == 0 {
                    MC.hover.alpha(0.28)
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text_input(&s.http_extraction_name_edits[index], type_::BODY.mono())
                        .key(format!("http-extraction-name-{index}"))
                        .label("Extraction variable name")
                        .placeholder("variableName", MC.faint)
                        .single_line()
                        .color(MC.text)
                        .w(130.0)
                        .h(26.0)
                        .px(4.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            s.http_extraction_name_edits
                                .get_mut(index)
                                .unwrap_or(&mut s.http_editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    row()
                        .key(format!("http-extraction-source-{index}"))
                        .role("button")
                        .label("Change extraction source")
                        .focusable(true)
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.cycle_http_runtime_source(true, index, tx)
                        })
                        .child(text(source).font(type_::LABEL).color(MC.text)),
                )
                .child(
                    text_input(&s.http_extraction_path_edits[index], type_::BODY.mono())
                        .key(format!("http-extraction-path-{index}"))
                        .label("Extraction path")
                        .placeholder("/json/pointer or x-header", MC.faint)
                        .single_line()
                        .color(MC.text)
                        .grow(1.0)
                        .h(26.0)
                        .px(4.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            s.http_extraction_path_edits
                                .get_mut(index)
                                .unwrap_or(&mut s.http_editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    row()
                        .key(format!("http-extraction-delete-{index}"))
                        .role("button")
                        .label("Remove extraction")
                        .focusable(true)
                        .w(23.0)
                        .h(23.0)
                        .center()
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.remove_http_extraction(index, tx)
                        })
                        .child(icon(&icons::TRASH, 11.0).color(MC.faint)),
                ),
        );
    }
    rows.child(
        row()
            .key("http-extraction-add")
            .role("button")
            .label("Add extraction")
            .focusable(true)
            .h(28.0)
            .px(8.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(|s: &mut State, tx: &mut Tx| s.add_http_extraction(tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text("Add extraction").font(type_::BODY).color(MC.muted)),
    )
}

fn http_assertion_editor_rows(s: &State) -> El {
    let mut rows = col().key("http-assertion-editor-rows").w_full().gap(4.0);
    for index in 0..s.http_assertion_name_edits.len() {
        let source = s
            .http_assertion_source
            .get(index)
            .cloned()
            .unwrap_or_else(|| "status".into());
        let operator = s
            .http_assertion_operator
            .get(index)
            .cloned()
            .unwrap_or_else(|| "eq".into());
        let needs_path = source == "json" || source == "header";
        let needs_expected = http_operator_needs_expected(&operator);
        rows = rows.child(
            col()
                .key(format!("http-assertion-card-{index}"))
                .w_full()
                .h(57.0)
                .px(4.0)
                .py(3.0)
                .gap(3.0)
                .fill(MC.hover.alpha(0.28))
                .child(
                    row()
                        .key(format!("http-assertion-head-{index}"))
                        .h(24.0)
                        .center_y()
                        .gap(4.0)
                        .child(
                            text_input(&s.http_assertion_name_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-name-{index}"))
                                .label("Assertion name")
                                .placeholder("assertion name", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http_assertion_name_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http_editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        )
                        .child(
                            row()
                                .key(format!("http-assertion-delete-{index}"))
                                .role("button")
                                .label("Remove assertion")
                                .focusable(true)
                                .w(22.0)
                                .h(22.0)
                                .center()
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.remove_http_assertion(index, tx)
                                })
                                .child(icon(&icons::TRASH, 11.0).color(MC.faint)),
                        ),
                )
                .child(
                    row()
                        .key(format!("http-assertion-controls-{index}"))
                        .h(24.0)
                        .center_y()
                        .gap(4.0)
                        .child(
                            row()
                                .key(format!("http-assertion-source-{index}"))
                                .role("button")
                                .label("Change assertion source")
                                .focusable(true)
                                .h(23.0)
                                .px(6.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.cycle_http_runtime_source(false, index, tx)
                                })
                                .child(text(source.clone()).font(type_::LABEL).color(MC.text)),
                        )
                        .child(if needs_path {
                            text_input(&s.http_assertion_path_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-path-{index}"))
                                .label("Assertion path")
                                .placeholder("/pointer or x-header", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .w(145.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http_assertion_path_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http_editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
                        } else {
                            row()
                                .key(format!("http-assertion-path-empty-{index}"))
                                .w(0.0)
                                .h(0.0)
                        })
                        .child(
                            row()
                                .key(format!("http-assertion-operator-{index}"))
                                .role("button")
                                .label("Change assertion operator")
                                .focusable(true)
                                .h(23.0)
                                .px(6.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.cycle_http_assertion_operator(index, tx)
                                })
                                .child(text(operator.clone()).font(type_::LABEL).color(MC.text)),
                        )
                        .child(if needs_expected {
                            text_input(&s.http_assertion_expected_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-expected-{index}"))
                                .label("Assertion expected JSON value")
                                .placeholder(r#"200, "ok", true, [200, 201]"#, MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http_assertion_expected_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http_editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
                        } else {
                            row()
                                .key(format!("http-assertion-expected-empty-{index}"))
                                .w(0.0)
                                .h(0.0)
                        }),
                ),
        );
    }
    rows.child(
        row()
            .key("http-assertion-add")
            .role("button")
            .label("Add assertion")
            .focusable(true)
            .h(28.0)
            .px(8.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(|s: &mut State, tx: &mut Tx| s.add_http_assertion(tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text("Add assertion").font(type_::BODY).color(MC.muted)),
    )
}

fn http_websocket_panel(s: &State) -> El {
    let state_color = match s.http_ws_state.as_str() {
        "open" => rgb(78, 178, 112),
        "connecting" | "closing" => rgb(225, 164, 54),
        "error" => rgb(215, 91, 91),
        _ => MC.faint,
    };
    let mut rows = col().key("http-ws-message-rows").w_full().gap(2.0);
    if s.http_ws_messages.is_empty() {
        rows = rows.child(
            row()
                .key("http-ws-empty")
                .h(42.0)
                .px(10.0)
                .center_y()
                .child(
                    text("No WebSocket messages yet")
                        .font(type_::BODY)
                        .color(MC.faint),
                ),
        );
    }
    for (index, message) in s.http_ws_messages.iter().enumerate() {
        let time = chrono::Local
            .timestamp_millis_opt(message.time_ms as i64)
            .single()
            .map(|time| time.format("%H:%M:%S").to_string())
            .unwrap_or_default();
        let mut item = col()
            .key(format!("http-ws-message-{index}"))
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(3.0)
            .fill(if message.outgoing {
                MC.accent.alpha(0.07)
            } else {
                Color::TRANSPARENT
            })
            .child(
                row()
                    .key(format!("http-ws-message-meta-{index}"))
                    .w_full()
                    .h(18.0)
                    .center_y()
                    .gap(6.0)
                    .child(
                        text(if message.outgoing { "↗" } else { "↙" })
                            .font(type_::LABEL)
                            .color(if message.outgoing {
                                MC.accent
                            } else {
                                rgb(78, 178, 112)
                            })
                            .w(14.0),
                    )
                    .child(
                        text(if message.outgoing {
                            "outgoing"
                        } else {
                            "incoming"
                        })
                        .font(type_::LABEL)
                        .color(MC.text),
                    )
                    .child(
                        text(time)
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(format!("{} B", message.bytes))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    )
                    .child(
                        text(if message.binary { "binary" } else { "text" })
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .w(42.0),
                    ),
            )
            .child(
                text(message.body.clone())
                    .font(type_::BODY.mono())
                    .color(MC.text)
                    .w_full()
                    .wrap(),
            );
        if message.truncated {
            item = item.child(text("truncated").font(type_::LABEL).color(MC.faint));
        }
        rows = rows.child(item);
    }

    col()
        .key("http-ws-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            row()
                .key("http-ws-status-row")
                .h(32.0)
                .px(8.0)
                .center_y()
                .gap(7.0)
                .fill(MC.list)
                .child(text("●").font(type_::LABEL).color(state_color))
                .child(
                    text(match s.http_ws_close_code {
                        Some(code) => format!("{} · {code}", s.http_ws_state),
                        None => s.http_ws_state.clone(),
                    })
                    .font(type_::LABEL)
                    .color(MC.text)
                    .grow(1.0),
                )
                .child(
                    text(s.http_ws_error.clone().unwrap_or_default())
                        .font(type_::LABEL)
                        .color(rgb(215, 91, 91))
                        .truncate(),
                )
                .child(if s.http_ws_dropped > 0 {
                    text(format!("{} dropped", s.http_ws_dropped))
                        .font(type_::LABEL)
                        .color(MC.faint)
                } else {
                    text("").font(type_::LABEL).color(MC.faint)
                })
                .child(
                    row()
                        .key("http-ws-clear")
                        .role("button")
                        .label("Clear WebSocket log")
                        .focusable(true)
                        .h(23.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.clear_http_websocket_log())
                        .child(text("Clear").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("http-ws-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .into()
}

fn http_detail(s: &State) -> El {
    let Some(request) = s.selected_http_request().cloned() else {
        return col()
            .key("http-empty")
            .w(0.0)
            .grow(1.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("Select or create a request")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };
    let id = request.id;
    let in_trash = request.is_deleted == 1;
    let is_websocket = request.protocol.as_deref() == Some("websocket");
    let header = row()
        .key("http-detail-header")
        .h(52.0)
        .px(12.0)
        .center_y()
        .gap(8.0)
        .child(
            row()
                .key("http-method-cycle")
                .role("button")
                .label("Change HTTP method")
                .help("Click to cycle methods")
                .focusable(true)
                .h(28.0)
                .px(9.0)
                .center()
                .radius(5.0)
                .fill(http_method_color(&http_method_label(&request)).alpha(0.16))
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.cycle_http_method())
                .child(
                    text(http_method_label(&request))
                        .font(type_::LABEL)
                        .color(http_method_color(&http_method_label(&request))),
                ),
        )
        .child(
            text_input(&s.http_url_edit, type_::BODY.mono())
                .key("http-url-editor")
                .label("Request URL")
                .placeholder("https://api.example.com", MC.faint)
                .single_line()
                .color(MC.text_strong)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .grow(1.0)
                .h(32.0)
                .px(7.0)
                .fill(MC.hover.alpha(0.35))
                .on_edit(|s: &mut State| &mut s.http_url_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
        )
        .child(
            row()
                .key("http-send")
                .role("button")
                .label(if is_websocket {
                    if matches!(s.http_ws_state.as_str(), "connecting" | "open") {
                        "Disconnect WebSocket"
                    } else {
                        "Connect WebSocket"
                    }
                } else {
                    "Send request"
                })
                .focusable(true)
                .h(30.0)
                .px(11.0)
                .center()
                .gap(5.0)
                .radius(5.0)
                .fill(MC.accent)
                .hover(MC.accent)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    if is_websocket {
                        s.toggle_http_websocket();
                    } else {
                        s.send_http_request();
                    }
                })
                .child(icon(&icons::SEND, 13.0).color(MC.text_strong))
                .child(
                    text(if is_websocket {
                        if matches!(s.http_ws_state.as_str(), "connecting" | "open") {
                            "Disconnect"
                        } else {
                            "Connect"
                        }
                    } else {
                        "Send"
                    })
                    .font(type_::LABEL)
                    .color(MC.text_strong),
                ),
        )
        .child(small_icon_button(
            "http-favorite".into(),
            &icons::STAR,
            if request.is_favorites == 1 {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
            move |s: &mut State, _: &mut Tx| s.toggle_http_favorite(id),
        ))
        .child(small_icon_button(
            "http-trash".into(),
            &icons::TRASH,
            if in_trash {
                "Restore request"
            } else {
                "Move request to trash"
            },
            move |s: &mut State, _: &mut Tx| s.trash_or_restore_http_request(id, !in_trash),
        ));

    let mut tabs = row()
        .key("http-editor-tabs")
        .h(30.0)
        .px(8.0)
        .center_y()
        .fill(MC.list);
    if is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-message",
            "Message",
            HttpEditorTab::Message,
            s.http_editor_tab == HttpEditorTab::Message,
        ));
    }
    tabs = tabs
        .child(http_editor_tab_button(
            "http-tab-params",
            "Params",
            HttpEditorTab::Params,
            s.http_editor_tab == HttpEditorTab::Params,
        ))
        .child(http_editor_tab_button(
            "http-tab-headers",
            "Headers",
            HttpEditorTab::Headers,
            s.http_editor_tab == HttpEditorTab::Headers,
        ));
    if !is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-body",
            "Body",
            HttpEditorTab::Body,
            s.http_editor_tab == HttpEditorTab::Body,
        ));
    }
    tabs = tabs.child(http_editor_tab_button(
        "http-tab-auth",
        "Auth",
        HttpEditorTab::Auth,
        s.http_editor_tab == HttpEditorTab::Auth,
    ));
    if !is_websocket {
        tabs = tabs
            .child(http_editor_tab_button(
                "http-tab-variables",
                "Variables",
                HttpEditorTab::Variables,
                s.http_editor_tab == HttpEditorTab::Variables,
            ))
            .child(http_editor_tab_button(
                "http-tab-scripts",
                "Scripts",
                HttpEditorTab::Scripts,
                s.http_editor_tab == HttpEditorTab::Scripts,
            ))
            .child(http_editor_tab_button(
                "http-tab-assertions",
                "Assertions",
                HttpEditorTab::Assertions,
                s.http_editor_tab == HttpEditorTab::Assertions,
            ));
    }
    tabs = tabs.child(http_editor_tab_button(
        "http-tab-description",
        "Description",
        HttpEditorTab::Description,
        s.http_editor_tab == HttpEditorTab::Description,
    ));
    if !is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-settings",
            "Settings",
            HttpEditorTab::Settings,
            s.http_editor_tab == HttpEditorTab::Settings,
        ));
    }

    let editor_content: El = match s.http_editor_tab {
        HttpEditorTab::Message => col()
            .key("http-ws-message-panel")
            .w_full()
            .h(176.0)
            .child(
                row()
                    .key("http-ws-message-hint-row")
                    .h(28.0)
                    .px(8.0)
                    .center_y()
                    .child(
                        text("Variables interpolate when the message is sent")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                text_input(&s.http_body_edit, type_::BODY.mono().lh(18.0))
                    .key("http-ws-message-editor")
                    .label("WebSocket message")
                    .placeholder("Message", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(112.0)
                    .px(10.0)
                    .py(8.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.http_body_edit)
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
            )
            .child(
                row()
                    .key("http-ws-message-actions")
                    .h(34.0)
                    .px(8.0)
                    .center_y()
                    .child(spacer())
                    .child(
                        row()
                            .key("http-ws-send-message")
                            .role("button")
                            .label("Send WebSocket message")
                            .focusable(true)
                            .h(26.0)
                            .px(10.0)
                            .center()
                            .radius(5.0)
                            .fill(MC.accent)
                            .hover(MC.accent)
                            .on_press(|s: &mut State, _: &mut Tx| s.send_http_websocket_message())
                            .child(text("Send").font(type_::LABEL).color(MC.text_strong)),
                    ),
            )
            .into(),
        HttpEditorTab::Params => http_editable_key_value_rows(s, HttpTableKind::Params),
        HttpEditorTab::Headers => http_editable_key_value_rows(s, HttpTableKind::Headers),
        HttpEditorTab::Body => col()
            .key("http-body-panel")
            .w_full()
            .h(176.0)
            .child(
                row()
                    .key("http-body-type-row")
                    .h(29.0)
                    .px(8.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        row()
                            .key("http-body-type")
                            .role("button")
                            .label("Change body type")
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, tx: &mut Tx| s.cycle_http_body_type(tx))
                            .child(
                                text(s.http_body_type.clone())
                                    .font(type_::LABEL)
                                    .color(MC.text),
                            ),
                    )
                    .child(
                        text(match s.http_body_type.as_str() {
                            "binary" => "Path to a binary file",
                            "graphql" => "GraphQL query, operation, and variables editors",
                            "form-urlencoded" | "multipart" => {
                                "Structured form entries or legacy raw body"
                            }
                            _ => "Raw request body",
                        })
                        .font(type_::LABEL)
                        .color(MC.faint),
                    ),
            )
            .child(
                if matches!(s.http_body_type.as_str(), "form-urlencoded" | "multipart") {
                    http_editable_key_value_rows_height(s, HttpTableKind::FormData, 145.0)
                } else if s.http_body_type == "graphql" && !s.http_graphql_raw_invalid {
                    let query_spans = syntax_spans(&s.http_graphql_query_edit.text, "graphql");
                    let variables_spans = syntax_spans(&s.http_graphql_variables_edit.text, "json");
                    col()
                        .key("http-graphql-editor")
                        .w_full()
                        .h(145.0)
                        .px(8.0)
                        .py(5.0)
                        .gap(4.0)
                        .child(http_wrapped_editor(
                            text_input(&s.http_graphql_query_edit, type_::BODY.mono().lh(17.0))
                                .key("http-graphql-query-editor")
                                .label("GraphQL query")
                                .placeholder("query NamedOperation { field }", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(72.0)
                                .px(7.0)
                                .py(5.0)
                                .fill(MC.editor)
                                .return_inserts_newline(true)
                                .spans(query_spans)
                                .on_edit(|s: &mut State| &mut s.http_graphql_query_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                            s.preferences.preferences().http_wrap_lines,
                        ))
                        .child(
                            row()
                                .key("http-graphql-operation-row")
                                .h(25.0)
                                .center_y()
                                .gap(6.0)
                                .child(text("Operation").font(type_::LABEL).color(MC.faint).w(58.0))
                                .child(
                                    text_input(&s.http_graphql_operation_edit, type_::LABEL.mono())
                                        .key("http-graphql-operation-editor")
                                        .label("GraphQL operation name")
                                        .placeholder("auto", MC.faint)
                                        .single_line()
                                        .color(MC.text)
                                        .caret(MC.text_strong, MC.accent.alpha(0.25))
                                        .w(150.0)
                                        .h(22.0)
                                        .px(6.0)
                                        .fill(MC.editor)
                                        .on_edit(|s: &mut State| &mut s.http_graphql_operation_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                )
                                .child(
                                    row()
                                        .key("http-graphql-cycle-operation")
                                        .role("button")
                                        .label("Cycle GraphQL operation")
                                        .focusable(true)
                                        .h(22.0)
                                        .px(7.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.cycle_http_graphql_operation(tx)
                                        })
                                        .child(text("choose").font(type_::LABEL).color(MC.text)),
                                ),
                        )
                        .child(http_wrapped_editor(
                            text_input(&s.http_graphql_variables_edit, type_::BODY.mono().lh(16.0))
                                .key("http-graphql-variables-editor")
                                .label("GraphQL variables JSON")
                                .placeholder("{}", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(38.0)
                                .px(7.0)
                                .py(4.0)
                                .fill(MC.editor)
                                .return_inserts_newline(true)
                                .spans(variables_spans)
                                .on_edit(|s: &mut State| &mut s.http_graphql_variables_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                            s.preferences.preferences().http_wrap_lines,
                        ))
                        .into()
                } else {
                    http_wrapped_editor(
                        text_input(&s.http_body_edit, type_::BODY.mono().lh(18.0))
                            .key("http-body-editor")
                            .label("Request body")
                            .placeholder("Request body", MC.faint)
                            .color(MC.text)
                            .caret(MC.text_strong, MC.accent.alpha(0.25))
                            .w_full()
                            .h(145.0)
                            .px(10.0)
                            .py(8.0)
                            .fill(MC.editor)
                            .return_inserts_newline(true)
                            .on_edit(|s: &mut State| &mut s.http_body_edit)
                            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                        s.preferences.preferences().http_wrap_lines,
                    )
                },
            )
            .into(),
        HttpEditorTab::Description => {
            text_input(&s.http_description_edit, type_::BODY.mono().lh(18.0))
                .key("http-description-editor")
                .label("Request description")
                .placeholder("Markdown description", MC.faint)
                .color(MC.text)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .w_full()
                .h(176.0)
                .px(10.0)
                .py(8.0)
                .fill(MC.editor)
                .return_inserts_newline(true)
                .on_edit(|s: &mut State| &mut s.http_description_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
        }
        HttpEditorTab::Auth => {
            let mut panel = col()
                .key("http-auth-panel")
                .w_full()
                .h(176.0)
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .child(
                    row()
                        .key("http-auth-kind-row")
                        .h(26.0)
                        .center_y()
                        .gap(7.0)
                        .child(
                            row()
                                .key("http-auth-kind")
                                .role("button")
                                .label("Change auth type")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, tx: &mut Tx| s.cycle_http_auth_kind(tx))
                                .child(
                                    text(s.http_auth_kind.clone())
                                        .font(type_::LABEL)
                                        .color(MC.text),
                                ),
                        )
                        .child(
                            text("Click to cycle inherit, none, bearer, basic, apikey")
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            match s.http_auth_kind.as_str() {
                "bearer" => {
                    panel = panel.child(
                        row()
                            .key("http-auth-token-row")
                            .h(32.0)
                            .center_y()
                            .gap(7.0)
                            .child(text("Token").font(type_::LABEL).color(MC.faint).w(70.0))
                            .child(
                                text_input(&s.http_auth_token_edit, type_::BODY.mono())
                                    .key("http-auth-token")
                                    .label("Bearer token")
                                    .placeholder("token", MC.faint)
                                    .single_line()
                                    .color(MC.text)
                                    .grow(1.0)
                                    .h(28.0)
                                    .px(5.0)
                                    .fill(MC.hover.alpha(0.35))
                                    .on_edit(|s: &mut State| &mut s.http_auth_token_edit)
                                    .on_input_change(|s: &mut State, tx: &mut Tx| {
                                        s.mark_http_dirty(tx)
                                    }),
                            ),
                    );
                }
                "basic" => {
                    panel = panel
                        .child(
                            row()
                                .key("http-auth-username-row")
                                .h(32.0)
                                .center_y()
                                .gap(7.0)
                                .child(text("Username").font(type_::LABEL).color(MC.faint).w(70.0))
                                .child(
                                    text_input(&s.http_auth_username_edit, type_::BODY.mono())
                                        .key("http-auth-username")
                                        .label("Basic auth username")
                                        .single_line()
                                        .color(MC.text)
                                        .grow(1.0)
                                        .h(28.0)
                                        .px(5.0)
                                        .fill(MC.hover.alpha(0.35))
                                        .on_edit(|s: &mut State| &mut s.http_auth_username_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                ),
                        )
                        .child(
                            row()
                                .key("http-auth-password-row")
                                .h(32.0)
                                .center_y()
                                .gap(7.0)
                                .child(text("Password").font(type_::LABEL).color(MC.faint).w(70.0))
                                .child(
                                    text_input(&s.http_auth_password_edit, type_::BODY.mono())
                                        .key("http-auth-password")
                                        .label("Basic auth password")
                                        .single_line()
                                        .color(MC.text)
                                        .grow(1.0)
                                        .h(28.0)
                                        .px(5.0)
                                        .fill(MC.hover.alpha(0.35))
                                        .on_edit(|s: &mut State| &mut s.http_auth_password_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                ),
                        );
                }
                "apikey" => {
                    panel = panel
                        .child(
                            row()
                                .key("http-auth-key-row")
                                .h(32.0)
                                .center_y()
                                .gap(7.0)
                                .child(text("Key").font(type_::LABEL).color(MC.faint).w(70.0))
                                .child(
                                    text_input(&s.http_auth_key_edit, type_::BODY.mono())
                                        .key("http-auth-key")
                                        .label("API key name")
                                        .single_line()
                                        .color(MC.text)
                                        .w(180.0)
                                        .h(28.0)
                                        .px(5.0)
                                        .fill(MC.hover.alpha(0.35))
                                        .on_edit(|s: &mut State| &mut s.http_auth_key_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                )
                                .child(
                                    text_input(&s.http_auth_value_edit, type_::BODY.mono())
                                        .key("http-auth-value")
                                        .label("API key value")
                                        .single_line()
                                        .color(MC.text)
                                        .grow(1.0)
                                        .h(28.0)
                                        .px(5.0)
                                        .fill(MC.hover.alpha(0.35))
                                        .on_edit(|s: &mut State| &mut s.http_auth_value_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                ),
                        )
                        .child(
                            row()
                                .key("http-auth-location")
                                .role("button")
                                .label("Toggle API key location")
                                .focusable(true)
                                .h(24.0)
                                .px(8.0)
                                .center_y()
                                .gap(5.0)
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, tx: &mut Tx| {
                                    s.toggle_http_auth_location(tx)
                                })
                                .child(text("in").font(type_::LABEL).color(MC.faint))
                                .child(
                                    text(if s.http_auth_location_query {
                                        "query"
                                    } else {
                                        "header"
                                    })
                                    .font(type_::LABEL)
                                    .color(MC.text),
                                ),
                        );
                }
                "inherit" => {
                    panel = panel.child(
                        text("Inherited collection authentication is applied when sending")
                            .font(type_::BODY)
                            .color(MC.muted),
                    );
                }
                _ => {
                    panel =
                        panel.child(text("No authentication").font(type_::BODY).color(MC.muted));
                }
            }
            panel.into()
        }
        HttpEditorTab::Variables => {
            let active = s.http.active_environment_id().and_then(|id| {
                s.http
                    .environments()
                    .iter()
                    .find(|environment| environment.id == id)
            });
            let mut rows = http_extraction_editor_rows(s).child(
                text("Active environment")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(20.0)
                    .px(8.0),
            );
            if let Some(environment) = active {
                let environment_id = environment.id;
                rows = rows.child(
                    row()
                        .key("http-environment-name-row")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .gap(6.0)
                        .child(
                            text_input(&s.http_env_name_edit, type_::BODY)
                                .key("http-environment-name")
                                .label("Environment name")
                                .placeholder("Environment name", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .w(190.0)
                                .h(27.0)
                                .px(5.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(|s: &mut State| &mut s.http_env_name_edit)
                                .on_input_change(|s: &mut State, _: &mut Tx| {
                                    s.write_http_environment_editor()
                                }),
                        )
                        .child(
                            text("variables")
                                .font(type_::LABEL)
                                .color(MC.muted)
                                .grow(1.0),
                        )
                        .child(
                            row()
                                .key("http-environment-delete")
                                .role("button")
                                .label("Delete environment")
                                .focusable(true)
                                .w(24.0)
                                .h(24.0)
                                .center()
                                .radius(4.0)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.confirm_action =
                                        Some(ConfirmAction::DeleteHttpEnvironment(environment_id))
                                })
                                .child(icon(&icons::TRASH, 11.0).color(MC.danger)),
                        ),
                );
                for index in 0..s.http_env_key_edits.len() {
                    let is_secret = s.http_env_secret.get(index).copied().unwrap_or(false);
                    rows = rows.child(
                        row()
                            .key(format!("http-variable-row-{index}"))
                            .h(32.0)
                            .px(8.0)
                            .center_y()
                            .gap(6.0)
                            .fill(if index % 2 == 0 {
                                MC.hover.alpha(0.35)
                            } else {
                                Color::TRANSPARENT
                            })
                            .child(if is_secret {
                                text(s.http_env_key_edits[index].text.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.muted)
                                    .w(130.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .truncate()
                            } else {
                                text_input(&s.http_env_key_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-key-{index}"))
                                    .label("Environment variable key")
                                    .placeholder("key", MC.faint)
                                    .single_line()
                                    .color(MC.text)
                                    .w(130.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_edit(move |s: &mut State| &mut s.http_env_key_edits[index])
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            })
                            .child(if is_secret {
                                secret_input(&s.http_env_secret_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-secret-{index}"))
                                    .label("Secret environment variable value")
                                    .placeholder("stored secret", MC.faint)
                                    .color(MC.text)
                                    .w(172.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_secret_edit(move |s: &mut State| {
                                        &mut s.http_env_secret_edits[index]
                                    })
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            } else {
                                text_input(&s.http_env_value_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-value-{index}"))
                                    .label("Environment variable value")
                                    .placeholder("value", MC.faint)
                                    .single_line()
                                    .color(MC.text)
                                    .w(172.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_edit(move |s: &mut State| {
                                        &mut s.http_env_value_edits[index]
                                    })
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            })
                            .child(
                                row()
                                    .key(format!("http-env-protect-{index}"))
                                    .role("button")
                                    .label("Toggle secret protection")
                                    .focusable(true)
                                    .w(48.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if is_secret {
                                        MC.accent.alpha(0.18)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        s.toggle_http_environment_secret(index)
                                    })
                                    .child(
                                        text(if is_secret { "secret" } else { "plain" })
                                            .font(type_::LABEL)
                                            .color(if is_secret { MC.accent } else { MC.faint }),
                                    ),
                            )
                            .child(
                                row()
                                    .key(format!("http-env-reveal-{index}"))
                                    .role("button")
                                    .label("Reveal secret")
                                    .focusable(true)
                                    .w(38.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        if is_secret {
                                            s.toggle_http_environment_secret_reveal(index)
                                        }
                                    })
                                    .child(
                                        text(if is_secret { "eye" } else { "" })
                                            .font(type_::LABEL)
                                            .color(MC.faint),
                                    ),
                            )
                            .child(
                                row()
                                    .key(format!("http-env-remove-{index}"))
                                    .role("button")
                                    .label("Remove environment variable")
                                    .focusable(true)
                                    .w(24.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        s.remove_http_environment_variable(index)
                                    })
                                    .child(text("×").font(type_::LABEL).color(MC.faint)),
                            ),
                    );
                }
                rows = rows.child(
                    row()
                        .key("http-env-variable-add")
                        .role("button")
                        .label("Add environment variable")
                        .focusable(true)
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .gap(6.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.add_http_environment_variable())
                        .child(text("+").font(type_::LABEL).color(MC.accent))
                        .child(
                            text("Add environment variable")
                                .font(type_::BODY)
                                .color(MC.muted),
                        ),
                );
                for (key, value) in s.http.session_variables() {
                    rows = rows.child(
                        row()
                            .key(format!("http-session-variable-{key}"))
                            .h(28.0)
                            .px(10.0)
                            .center_y()
                            .gap(8.0)
                            .child(
                                text(key.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.accent)
                                    .w(180.0),
                            )
                            .child(
                                text(value.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(text("session").font(type_::LABEL).color(MC.faint)),
                    );
                }
            } else {
                rows = rows.child(
                    row()
                        .key("http-variable-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("No active environment")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-variables-scroll")
                .w_full()
                .h(176.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpEditorTab::Assertions => {
            let mut rows = http_assertion_editor_rows(s).child(
                text("Latest runtime results")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(20.0)
                    .px(8.0),
            );
            if let Some(evaluation) = &s.http_runtime_evaluation {
                for result in evaluation.assertions.iter().chain(&evaluation.extractions) {
                    rows = rows.child(
                        row()
                            .key(format!(
                                "http-runtime-result-{}-{}",
                                result.source.clone().unwrap_or_default(),
                                result.index
                            ))
                            .h(28.0)
                            .px(10.0)
                            .center_y()
                            .gap(8.0)
                            .child(
                                text(if result.ok { "✓" } else { "×" })
                                    .font(type_::LABEL)
                                    .color(if result.ok {
                                        rgb(78, 178, 112)
                                    } else {
                                        rgb(215, 91, 91)
                                    })
                                    .w(18.0),
                            )
                            .child(
                                text(result.name.clone())
                                    .font(type_::BODY)
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(
                                text(result.error_code.clone().unwrap_or_else(|| "pass".into()))
                                    .font(type_::LABEL)
                                    .color(MC.faint),
                            ),
                    );
                }
            } else {
                rows = rows.child(
                    row()
                        .key("http-assertion-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("Send a request to evaluate runtime assertions")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-assertions-scroll")
                .w_full()
                .h(176.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpEditorTab::Scripts => {
            let mut results = col().key("http-script-results").w_full().gap(3.0);
            if s.http_script_results.is_empty() {
                results = results.child(
                    text(if s.http_script_trusted {
                        "Trusted scripts run with Send"
                    } else {
                        "Scripts are untrusted and will not run"
                    })
                    .font(type_::LABEL)
                    .color(if s.http_script_trusted {
                        MC.success
                    } else {
                        MC.danger
                    }),
                );
            } else {
                for (phase, execution) in &s.http_script_results {
                    let mut line = format!("{phase}: ");
                    if let Some(error) = &execution.error {
                        line.push_str(error);
                    } else {
                        line.push_str(&format!(
                            "{} tests, {} variable writes",
                            execution.tests.len(),
                            execution.variables.len()
                        ));
                    }
                    for test in &execution.tests {
                        line.push_str(&format!(
                            " · {} {}",
                            if test.ok { "✓" } else { "×" },
                            test.name
                        ));
                    }
                    results = results.child(text(line).font(type_::LABEL).color(
                        if execution.error.is_some() {
                            MC.danger
                        } else {
                            MC.text
                        },
                    ));
                }
            }
            col()
                .key("http-scripts-panel")
                .w_full()
                .h(176.0)
                .px(8.0)
                .py(6.0)
                .gap(5.0)
                .child(
                    row()
                        .key("http-script-toolbar")
                        .h(25.0)
                        .center_y()
                        .gap(6.0)
                        .child(
                            row()
                                .key("http-script-pre-tab")
                                .role("button")
                                .label("Edit pre-request script")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http_script_post_phase {
                                    MC.hover
                                } else {
                                    MC.selected
                                })
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http_script_post_phase = false
                                })
                                .child(text("Pre-request").font(type_::LABEL).color(MC.text)),
                        )
                        .child(
                            row()
                                .key("http-script-post-tab")
                                .role("button")
                                .label("Edit post-response script")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http_script_post_phase {
                                    MC.selected
                                } else {
                                    MC.hover
                                })
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http_script_post_phase = true
                                })
                                .child(text("Post-response").font(type_::LABEL).color(MC.text)),
                        )
                        .child(spacer())
                        .child(
                            row()
                                .key("http-script-trust")
                                .role("button")
                                .label("Toggle script trust")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http_script_trusted {
                                    MC.success.alpha(0.18)
                                } else {
                                    MC.danger.alpha(0.18)
                                })
                                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_script_trust())
                                .child(
                                    text(if s.http_script_trusted {
                                        "Trusted"
                                    } else {
                                        "Trust scripts"
                                    })
                                    .font(type_::LABEL)
                                    .color(
                                        if s.http_script_trusted {
                                            MC.success
                                        } else {
                                            MC.danger
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    text_input(
                        if s.http_script_post_phase {
                            &s.http_post_script_edit
                        } else {
                            &s.http_pre_script_edit
                        },
                        type_::BODY.mono().lh(16.0),
                    )
                    .key(if s.http_script_post_phase {
                        "http-post-script-editor"
                    } else {
                        "http-pre-script-editor"
                    })
                    .label("Request script")
                    .placeholder("mc.variables.set('token', 'value');", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(86.0)
                    .px(8.0)
                    .py(6.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| {
                        if s.http_script_post_phase {
                            &mut s.http_post_script_edit
                        } else {
                            &mut s.http_pre_script_edit
                        }
                    })
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    col()
                        .key("http-script-results-scroll")
                        .w_full()
                        .h(48.0)
                        .scroll(ScrollSpec::default())
                        .child(results),
                )
                .into()
        }
        HttpEditorTab::Settings => {
            let input_row = |key: &'static str,
                             label: &'static str,
                             edit: &TextEdit,
                             unit: &'static str,
                             width: f32| {
                row()
                    .key(key)
                    .h(34.0)
                    .center_y()
                    .gap(6.0)
                    .child(text(label).font(type_::BODY).color(MC.text).w(112.0))
                    .child(
                        text_input(edit, type_::BODY.mono())
                            .key(format!("{key}-input"))
                            .label(label)
                            .placeholder("inherit", MC.faint)
                            .single_line()
                            .color(MC.text)
                            .w(width)
                            .h(27.0)
                            .px(5.0)
                            .fill(MC.editor)
                            .on_edit(move |s: &mut State| match key {
                                "http-transport-timeout" => &mut s.http_transport_timeout_edit,
                                "http-transport-size" => &mut s.http_transport_max_response_edit,
                                _ => &mut s.http_transport_max_redirects_edit,
                            })
                            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                    )
                    .child(text(unit).font(type_::LABEL).color(MC.faint))
            };
            let transport_bool_row = |key: &'static str,
                                      label: &'static str,
                                      value: u8,
                                      hint: &'static str| {
                row()
                    .key(format!("{key}-row"))
                    .h(28.0)
                    .center_y()
                    .gap(7.0)
                    .child(text(label).font(type_::BODY).color(MC.text).w(112.0))
                    .child(
                        row()
                            .key(key)
                            .role("button")
                            .label(format!("Change {label}"))
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                match key {
                                    "http-transport-follow" => State::cycle_http_transport_option(
                                        &mut s.http_transport_follow_redirects,
                                    ),
                                    "http-transport-original-method" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http_transport_follow_original_method,
                                        );
                                    }
                                    "http-transport-authorization" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http_transport_follow_authorization_header,
                                        );
                                    }
                                    "http-transport-skip-certificate" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http_transport_skip_certificate_verification,
                                        );
                                    }
                                    "http-transport-encode-url" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http_transport_encode_url,
                                        );
                                    }
                                    _ => State::cycle_http_transport_option(
                                        &mut s.http_transport_remove_referer_header,
                                    ),
                                }
                                s.mark_http_dirty(tx);
                            })
                            .child(
                                text(match value {
                                    1 => "true",
                                    2 => "false",
                                    _ => "inherit",
                                })
                                .font(type_::LABEL)
                                .color(MC.text),
                            ),
                    )
                    .child(text(hint).font(type_::LABEL).color(MC.faint))
            };
            let cookie_scope = s.root.to_string_lossy().into_owned();
            let cookies_enabled =
                scripta_core::http_cookies_enabled(&cookie_scope, &id.to_string());
            col()
                .key("http-settings-panel")
                .w_full()
                .h(314.0)
                .px(10.0)
                .py(8.0)
                .gap(5.0)
                .child(
                    text("Transport overrides; blank values inherit massCode defaults")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(input_row(
                    "http-transport-timeout",
                    "Timeout",
                    &s.http_transport_timeout_edit,
                    "ms",
                    82.0,
                ))
                .child(input_row(
                    "http-transport-size",
                    "Max response",
                    &s.http_transport_max_response_edit,
                    "MiB",
                    82.0,
                ))
                .child(input_row(
                    "http-transport-redirects",
                    "Max redirects",
                    &s.http_transport_max_redirects_edit,
                    "hops",
                    62.0,
                ))
                .child(transport_bool_row(
                    "http-transport-follow",
                    "Follow redirects",
                    s.http_transport_follow_redirects,
                    "Redirect behavior is persisted in frontmatter",
                ))
                .child(transport_bool_row(
                    "http-transport-original-method",
                    "Original method",
                    s.http_transport_follow_original_method,
                    "Preserve POST on 301/302 when enabled",
                ))
                .child(transport_bool_row(
                    "http-transport-authorization",
                    "Forward auth",
                    s.http_transport_follow_authorization_header,
                    "Authorization across cross-origin redirects",
                ))
                .child(transport_bool_row(
                    "http-transport-skip-certificate",
                    "Skip TLS verify",
                    s.http_transport_skip_certificate_verification,
                    "Disable certificate verification for this request",
                ))
                .child(transport_bool_row(
                    "http-transport-encode-url",
                    "Encode URL",
                    s.http_transport_encode_url,
                    "Percent-encode query keys and values",
                ))
                .child(transport_bool_row(
                    "http-transport-referer",
                    "Remove referer",
                    s.http_transport_remove_referer_header,
                    "Strip Referer after every redirect",
                ))
                .child(
                    row()
                        .key("http-cookies-enabled-row")
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Cookie jar").font(type_::BODY).color(MC.text).w(112.0))
                        .child(
                            row()
                                .key("http-cookies-enabled")
                                .role("button")
                                .label("Toggle request cookie jar")
                                .focusable(true)
                                .h(25.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    let enabled = !cookies_enabled;
                                    if scripta_core::set_http_cookies_enabled(
                                        &cookie_scope,
                                        &id.to_string(),
                                        enabled,
                                    ) {
                                        s.status = if enabled {
                                            "Cookie jar enabled for request".into()
                                        } else {
                                            "Cookie jar disabled for request".into()
                                        };
                                    } else {
                                        s.status = "Cookie jar preference failed".into();
                                    }
                                })
                                .child(
                                    text(if cookies_enabled {
                                        "enabled"
                                    } else {
                                        "disabled"
                                    })
                                    .font(type_::LABEL)
                                    .color(
                                        if cookies_enabled {
                                            MC.success
                                        } else {
                                            MC.muted
                                        },
                                    ),
                                ),
                        )
                        .child(
                            text("Stored outside the vault")
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                )
                .into()
        }
    };

    let mut response_tabs = row()
        .key("http-response-tabs")
        .h(30.0)
        .px(8.0)
        .center_y()
        .fill(MC.list)
        .child(http_response_tab_button(
            "http-response-preview",
            "Preview",
            HttpResponseTab::Preview,
            s.http_response_tab == HttpResponseTab::Preview,
        ))
        .child(http_response_tab_button(
            "http-response-response",
            if is_websocket { "Messages" } else { "Response" },
            HttpResponseTab::Response,
            s.http_response_tab == HttpResponseTab::Response,
        ));
    if !is_websocket {
        response_tabs = response_tabs
            .child(http_response_tab_button(
                "http-response-cookies",
                "Cookies",
                HttpResponseTab::Cookies,
                s.http_response_tab == HttpResponseTab::Cookies,
            ))
            .child(http_response_tab_button(
                "http-response-history",
                "History",
                HttpResponseTab::History,
                s.http_response_tab == HttpResponseTab::History,
            ));
    }
    if !is_websocket {
        response_tabs = response_tabs.child(spacer());
        if s.http_response_tab == HttpResponseTab::Response
            && let Some(response) = &s.http_response
        {
            let status = response
                .status
                .map_or_else(|| "—".into(), |status| status.to_string());
            let status_color = if response.status.is_some_and(|status| status < 400) {
                rgb(78, 178, 112)
            } else {
                rgb(215, 91, 91)
            };
            response_tabs = response_tabs.child(response_meta_text(
                format!("Status: {status}"),
                status_color,
            ));
            if request.body_type == "graphql" {
                let graphql =
                    scripta_core::graphql_response_state(&response.body, response.truncated);
                response_tabs = response_tabs.child(response_meta_text(
                    format!("GraphQL: {graphql}"),
                    if graphql == "success" {
                        MC.success
                    } else {
                        MC.danger
                    },
                ));
            }
            response_tabs = response_tabs
                .child(response_meta_text(
                    format!(
                        "Time: {}",
                        s.http_response_duration_ms
                            .map(|duration| format!("{duration} ms"))
                            .unwrap_or_else(|| "—".into())
                    ),
                    MC.faint,
                ))
                .child(response_meta_text(
                    format!(
                        "Size: {}",
                        s.http_response_size_bytes
                            .map(format_http_size)
                            .unwrap_or_else(|| "—".into())
                    ),
                    MC.faint,
                ));
            if response.truncated {
                response_tabs =
                    response_tabs.child(text("truncated").font(type_::LABEL).color(MC.faint));
            }
        }
    }

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let response_body: El = match s.http_response_tab {
        HttpResponseTab::Preview => {
            let format = match s.preferences.preferences().http_preview_format.as_str() {
                "curl" | "fetch" | "axios" => {
                    s.preferences.preferences().http_preview_format.clone()
                }
                _ => "http".to_string(),
            };
            let generated = s.http_preview_source().map(|(request, variables)| {
                let resolution_url =
                    scripta_core::interpolate_http_variables(&request.url, &variables);
                let cookie_scope = s.root.to_string_lossy().into_owned();
                let automatic_cookie =
                    scripta_core::http_cookie_header_for_url(&cookie_scope, &resolution_url);
                let automatic_cookie = if automatic_cookie.is_empty() {
                    None
                } else {
                    Some(automatic_cookie.as_str())
                };
                let variables = if s.http_preview_interpolate {
                    variables
                } else {
                    BTreeMap::new()
                };
                match format.as_str() {
                    "curl" => scripta_core::build_http_curl_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    "fetch" => scripta_core::build_http_fetch_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    "axios" => scripta_core::build_http_axios_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    _ => {
                        scripta_core::build_http_raw_preview(&request, &variables, automatic_cookie)
                    }
                }
            });
            let (content, error) = match generated {
                Some(Ok(content)) => (content, String::new()),
                Some(Err(error)) => (String::new(), error),
                None => (String::new(), "Select a request".into()),
            };
            let mut format_row = row()
                .key("http-preview-formats")
                .h(32.0)
                .px(8.0)
                .center_y()
                .gap(4.0)
                .fill(MC.list);
            for candidate in ["http", "curl", "fetch", "axios"] {
                let active = format == candidate;
                format_row = format_row.child(
                    row()
                        .key(format!("http-preview-format-{candidate}"))
                        .role("button")
                        .label(format!("Use {candidate} preview format"))
                        .focusable(true)
                        .h(24.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if active {
                            MC.editor
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.update_preferences(move |preferences| {
                                preferences.http_preview_format = candidate.into();
                            });
                        })
                        .child(text(candidate).font(type_::LABEL).color(if active {
                            MC.text_strong
                        } else {
                            MC.muted
                        })),
                );
            }
            format_row = format_row.child(
                row()
                    .key("http-preview-interpolate")
                    .role("button")
                    .label("Toggle variable interpolation")
                    .focusable(true)
                    .h(24.0)
                    .px(7.0)
                    .center()
                    .radius(4.0)
                    .fill(if s.http_preview_interpolate {
                        MC.editor
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.http_preview_interpolate = !s.http_preview_interpolate;
                    })
                    .child(
                        text(if s.http_preview_interpolate {
                            "☑"
                        } else {
                            "☐"
                        })
                        .font(type_::LABEL)
                        .color(MC.text),
                    )
                    .child(text("variables").font(type_::LABEL).color(MC.muted)),
            );
            let copy_content = content.clone();
            format_row = format_row.child(
                row()
                    .key("http-preview-copy")
                    .role("button")
                    .label("Copy request preview")
                    .focusable(true)
                    .h(24.0)
                    .px(8.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if copy_content.is_empty() {
                            s.status = "No request preview to copy".into();
                        } else {
                            tx.copy(copy_content.clone());
                            s.status = "Request preview copied".into();
                        }
                    })
                    .child(text("Copy").font(type_::LABEL).color(MC.text)),
            );
            let body: El = if error.is_empty() {
                col()
                    .key("http-request-preview-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .key("http-request-preview-markdown")
                            .w_full()
                            .px(12.0)
                            .py(10.0)
                            .child(
                                Markdown::new(format!(
                                    "```{}
{}
```",
                                    match format.as_str() {
                                        "curl" => "bash",
                                        "fetch" | "axios" => "javascript",
                                        _ => "http",
                                    },
                                    content
                                ))
                                .wrap_code(s.preferences.preferences().http_wrap_lines)
                                .build(&KIT),
                            ),
                    )
                    .into()
            } else {
                col()
                    .key("http-request-preview-error")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(text(error).font(type_::BODY).color(MC.muted))
                    .into()
            };
            col()
                .key("http-request-preview")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(format_row)
                .child(body)
                .into()
        }
        HttpResponseTab::Response => {
            if is_websocket {
                http_websocket_panel(s)
            } else if let Some(response) = &s.http_response {
                let (runtime_total, _, assertion_total, assertion_passed) =
                    http_response_result_counts(s);
                let has_runtime_results = runtime_total > 0;
                let section = if s.http_response_section == HttpResponseSection::Tests
                    && !has_runtime_results
                {
                    HttpResponseSection::Body
                } else {
                    s.http_response_section
                };
                let mut section_tabs = row()
                    .key("http-response-section-tabs")
                    .h(31.0)
                    .px(8.0)
                    .center_y()
                    .gap(4.0)
                    .fill(MC.list);
                if has_runtime_results {
                    let label = if assertion_total > 0 {
                        format!("Test Results ({assertion_passed}/{assertion_total})")
                    } else {
                        "Extraction Results".into()
                    };
                    section_tabs = section_tabs.child(http_response_section_button(
                        "http-response-section-tests".into(),
                        label,
                        HttpResponseSection::Tests,
                        section == HttpResponseSection::Tests,
                    ));
                }
                section_tabs = section_tabs
                    .child(http_response_section_button(
                        "http-response-section-body".into(),
                        "Body".into(),
                        HttpResponseSection::Body,
                        section == HttpResponseSection::Body,
                    ))
                    .child(http_response_section_button(
                        "http-response-section-headers".into(),
                        format!("Headers {}", response.headers.len()),
                        HttpResponseSection::Headers,
                        section == HttpResponseSection::Headers,
                    ))
                    .child(spacer());
                let copy_text = match section {
                    HttpResponseSection::Body if response.body_kind != "binary" => {
                        response.body.clone()
                    }
                    HttpResponseSection::Headers => response
                        .headers
                        .iter()
                        .map(|header| format!("{}: {}", header.key, header.value))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                if !copy_text.is_empty() {
                    let copied = copy_text.clone();
                    section_tabs = section_tabs.child(
                        row()
                            .key("http-response-copy")
                            .role("button")
                            .label("Copy response section")
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                tx.copy(copied.clone());
                                s.status = "Response copied".into();
                            })
                            .child(text("Copy").font(type_::LABEL).color(MC.text)),
                    );
                }
                let content: El = match section {
                    HttpResponseSection::Tests => http_response_tests_view(s),
                    HttpResponseSection::Body => http_response_body_view(s, response),
                    HttpResponseSection::Headers => http_response_headers_view(response),
                };
                let mut panel = col()
                    .key("http-response-panel")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(section_tabs)
                    .child(content);
                if let Some(error) = &response.error {
                    panel = panel.child(
                        row()
                            .key("http-response-error")
                            .min_h(27.0)
                            .px(10.0)
                            .center_y()
                            .fill(rgb(82, 42, 42))
                            .child(
                                text(format!("Response error: {error}"))
                                    .font(type_::LABEL)
                                    .color(rgb(235, 145, 145))
                                    .wrap(),
                            ),
                    );
                }
                panel.into()
            } else {
                col()
                    .key("http-response-empty")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(
                        text("Send a request to see the response")
                            .font(type_::BODY)
                            .color(MC.muted),
                    )
                    .into()
            }
        }
        HttpResponseTab::Cookies => {
            let mut rows = col().key("http-cookie-rows").w_full().gap(1.0);
            let cookies = s
                .http_response
                .as_ref()
                .map(|response| {
                    response
                        .headers
                        .iter()
                        .filter(|header| header.key.eq_ignore_ascii_case("set-cookie"))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if cookies.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-cookies-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("No response cookies")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            for (index, header) in cookies.iter().enumerate() {
                let mut parts = header.value.split(';').map(str::trim);
                let pair = parts.next().unwrap_or_default();
                let (name, value) = pair
                    .split_once('=')
                    .map_or((pair, ""), |(name, value)| (name, value));
                let attributes = parts.collect::<Vec<_>>().join(" · ");
                rows = rows.child(
                    col()
                        .key(format!("response-cookie-{index}"))
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .gap(2.0)
                        .child(
                            row()
                                .h(22.0)
                                .center_y()
                                .gap(8.0)
                                .child(
                                    text(name.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.text)
                                        .w(170.0)
                                        .truncate(),
                                )
                                .child(
                                    text(value.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.muted)
                                        .grow(1.0)
                                        .truncate(),
                                ),
                        )
                        .child(
                            text(attributes)
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                );
            }
            let cookie_scope = s.root.to_string_lossy().into_owned();
            let jar_records = scripta_core::list_http_cookie_records(&cookie_scope);
            let clear_scope = cookie_scope.clone();
            rows = rows.child(
                row()
                    .key("http-cookie-jar-header")
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(format!("Cookie jar · {} stored", jar_records.len()))
                            .font(type_::LABEL)
                            .color(MC.text)
                            .grow(1.0),
                    )
                    .child(
                        row()
                            .key("http-cookie-jar-clear")
                            .role("button")
                            .label("Clear cookie jar")
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                if scripta_core::clear_http_cookies(&clear_scope) {
                                    s.status = "Cookie jar cleared".into();
                                } else {
                                    s.status = "Cookie jar is not initialized".into();
                                }
                            })
                            .child(text("Clear").font(type_::LABEL).color(MC.text)),
                    ),
            );
            if jar_records.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-cookie-jar-empty")
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .child(text("No stored cookies").font(type_::BODY).color(MC.faint)),
                );
            }
            for (index, record) in jar_records.iter().enumerate() {
                let mut parts = record.cookie.split(';').map(str::trim);
                let pair = parts.next().unwrap_or_default();
                let (name, value) = pair
                    .split_once('=')
                    .map_or((pair, ""), |(name, value)| (name, value));
                let host = record
                    .url
                    .strip_prefix("https://")
                    .or_else(|| record.url.strip_prefix("http://"))
                    .unwrap_or(&record.url)
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let attributes = parts.collect::<Vec<_>>().join(" · ");
                let delete_scope = cookie_scope.clone();
                rows = rows.child(
                    col()
                        .key(format!("cookie-jar-record-{index}"))
                        .w_full()
                        .px(10.0)
                        .py(5.0)
                        .gap(2.0)
                        .child(
                            row()
                                .h(22.0)
                                .center_y()
                                .gap(8.0)
                                .child(
                                    text(name.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.text)
                                        .w(150.0)
                                        .truncate(),
                                )
                                .child(
                                    text(value.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.muted)
                                        .grow(1.0)
                                        .truncate(),
                                )
                                .child(
                                    row()
                                        .key(format!("cookie-jar-delete-{index}"))
                                        .role("button")
                                        .label("Delete stored cookie")
                                        .focusable(true)
                                        .w(24.0)
                                        .h(22.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(move |s: &mut State, _: &mut Tx| {
                                            if scripta_core::delete_http_cookie_record(
                                                &delete_scope,
                                                index,
                                            ) {
                                                s.status = "Stored cookie deleted".into();
                                            } else {
                                                s.status = "Stored cookie was not found".into();
                                            }
                                        })
                                        .child(text("×").font(type_::LABEL).color(MC.text)),
                                ),
                        )
                        .child(
                            text(format!("{host} · {attributes}"))
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                );
            }
            col()
                .key("http-cookies-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpResponseTab::History => {
            let mut rows = col().key("http-history-rows").w_full().gap(1.0);
            let entries = s.http.history_entries(id);
            if entries.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-history-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(text("No history yet").font(type_::BODY).color(MC.faint)),
                );
            }
            for entry in entries.iter().take(50).cloned() {
                let restore_entry = entry.clone();
                rows = rows.child(
                    row()
                        .key(format!("http-history-{}", entry.id))
                        .role("button")
                        .label("Open history snapshot")
                        .focusable(true)
                        .h(29.0)
                        .px(10.0)
                        .center_y()
                        .gap(8.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.open_http_history_entry(id, restore_entry.clone())
                        })
                        .child(
                            text(entry.method.clone())
                                .font(type_::LABEL)
                                .color(http_method_color(&entry.method))
                                .w(48.0),
                        )
                        .child(
                            text(entry.url.clone())
                                .font(type_::BODY.mono())
                                .color(MC.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(
                                entry
                                    .status
                                    .map_or_else(|| "error".into(), |status| status.to_string()),
                            )
                            .font(type_::LABEL)
                            .color(
                                if entry.status.is_some_and(|status| status < 400) {
                                    rgb(78, 178, 112)
                                } else {
                                    rgb(215, 91, 91)
                                },
                            ),
                        )
                        .child(
                            text(format!("{} ms", entry.duration_ms))
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-history-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
    };

    col()
        .key("http-detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("http-name-row")
                .h(38.0)
                .px(12.0)
                .center_y()
                .child(
                    text_input(&s.http_name_edit, type_::BODY)
                        .key("http-name-editor")
                        .label("Request name")
                        .placeholder("Request name", MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .caret(MC.text_strong, MC.accent.alpha(0.25))
                        .w_full()
                        .h(30.0)
                        .px(2.0)
                        .on_edit(|s: &mut State| &mut s.http_name_edit)
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                ),
        )
        .child(divider_horizontal("http-name-divider"))
        .child(header)
        .child(divider_horizontal("http-header-divider"))
        .child(tabs)
        .child(divider_horizontal("http-tabs-divider"))
        .child(editor_content)
        .child(divider_horizontal("http-response-divider"))
        .child(response_tabs)
        .child(response_body)
}

fn http_collection_panel(s: &State) -> El {
    let Some(folder_id) = s.http_selected_folder else {
        return col().key("http-collection-empty").into();
    };
    let folder = s
        .http
        .folders()
        .iter()
        .find(|folder| folder.id == folder_id);
    let Some(folder) = folder else {
        return col().key("http-collection-missing").into();
    };
    let mut folder_ids = vec![folder_id];
    let mut cursor = 0;
    while cursor < folder_ids.len() {
        let parent = folder_ids[cursor];
        cursor += 1;
        folder_ids.extend(
            s.http
                .folders()
                .iter()
                .filter(|folder| folder.parent_id == Some(parent))
                .map(|folder| folder.id),
        );
    }
    let request_count = s
        .http
        .requests()
        .iter()
        .filter(|request| {
            request.is_deleted == 0 && request.folder_id.is_some_and(|id| folder_ids.contains(&id))
        })
        .count();
    let folder_count = folder_ids.len().saturating_sub(1);
    let method_counts = s
        .http
        .requests()
        .iter()
        .filter(|request| {
            request.is_deleted == 0 && request.folder_id.is_some_and(|id| folder_ids.contains(&id))
        })
        .fold(BTreeMap::<String, usize>::new(), |mut counts, request| {
            *counts.entry(request.method.clone()).or_insert(0) += 1;
            counts
        });
    let methods = method_counts
        .iter()
        .map(|(method, count)| format!("{method} {count}"))
        .collect::<Vec<_>>()
        .join("  ");
    let scripts_present = s
        .http_collection_scripts(folder_id)
        .is_some_and(|(_, (pre, post))| !pre.trim().is_empty() || !post.trim().is_empty());
    let scripts_trusted = scripts_present && s.http_collection_scripts_are_trusted(folder_id);
    let runner_section: El = if s.http_runner_prepared.is_empty()
        && s.http_runner_results.is_empty()
    {
        col().key("http-runner-empty").into()
    } else {
        let running = s.http_runner_receiver.is_some();
        let ready =
            !s.http_runner_prepared.is_empty() && !running && s.http_runner_results.is_empty();
        let passed = s
            .http_runner_results
            .iter()
            .filter(|result| !http_runner_result_failed(result))
            .count();
        let failed = s.http_runner_results.len().saturating_sub(passed);
        let mut rows = col().key("http-runner-rows").w_full().gap(2.0);
        for (index, request) in s.http_runner_prepared.iter().enumerate() {
            let id = request.id;
            let result = s.http_runner_results.iter().find(|result| result.id == id);
            let result_failed = result.map(http_runner_result_failed).unwrap_or(false);
            let running_step = running && result.is_none() && s.http_runner_results.len() == index;
            let state_label = if result.is_some() {
                if result_failed { "failed" } else { "passed" }
            } else if running_step {
                "running"
            } else {
                "pending"
            };
            let method = request.method.clone();
            let folder_path = s.http_folder_path(request.folder_id);
            let step_count = s.http_runner_prepared.len();
            let mut head = row()
                .key(format!("http-runner-step-{id}"))
                .w_full()
                .min_h(31.0)
                .px(8.0)
                .center_y()
                .gap(7.0)
                .radius(4.0)
                .fill(if result_failed {
                    rgb(82, 42, 42)
                } else {
                    MC.list
                });
            if ready {
                head = head.on_drag(move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| {
                    match d.phase {
                        Phase::Down => d.data = index as f32,
                        Phase::Move => {
                            d.data = (index as f32 + d.dy / 32.0)
                                .round()
                                .clamp(0.0, step_count.saturating_sub(1) as f32);
                        }
                        Phase::Up if !d.cancelled() => {
                            s.reorder_http_runner_step(id, d.data as usize);
                        }
                        Phase::Up => {}
                    }
                });
            }
            head = head
                .child(
                    text(if running_step {
                        "…"
                    } else if result.is_some() {
                        if result_failed { "✕" } else { "✓" }
                    } else {
                        "○"
                    })
                    .font(type_::LABEL)
                    .color(if result_failed {
                        MC.danger
                    } else if result.is_some() {
                        MC.success
                    } else {
                        MC.faint
                    })
                    .w(16.0),
                )
                .child(
                    text((index + 1).to_string())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .w(20.0),
                )
                .child(
                    text(method)
                        .font(type_::LABEL.mono())
                        .color(http_method_color(&request.method))
                        .w(48.0),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            text(request.name.clone())
                                .font(type_::LABEL)
                                .color(MC.text)
                                .truncate(),
                        )
                        .child(
                            text(folder_path)
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                )
                .child(
                    text(if let Some(result) = result {
                        let base = format!(
                            "{} · {}ms",
                            result.response.status.unwrap_or(0),
                            result.duration_ms
                        );
                        if result.request.body_type == "graphql" {
                            format!(
                                "{base} · graphql {}",
                                scripta_core::graphql_response_state(
                                    &result.response.body,
                                    result.response.truncated,
                                )
                            )
                        } else {
                            base
                        }
                    } else {
                        state_label.into()
                    })
                    .font(type_::LABEL)
                    .color(if result_failed { MC.danger } else { MC.faint }),
                );
            let mut item = col()
                .key(format!("http-runner-result-{id}"))
                .w_full()
                .child(head);
            if let Some(result) = result {
                if let Some(error) = &result.response.error {
                    item = item.child(
                        text(format!("transport: {error}"))
                            .key(format!("http-runner-error-{id}"))
                            .font(type_::LABEL)
                            .color(MC.danger)
                            .px(72.0),
                    );
                }
                for (script_index, (phase, execution)) in result.script_runs.iter().enumerate() {
                    let mut line = format!("{phase}: ");
                    if let Some(error) = &execution.error {
                        line.push_str(error);
                    } else {
                        line.push_str(&format!(
                            "{} tests, {} variable writes",
                            execution.tests.len(),
                            execution.variables.len()
                        ));
                    }
                    for test in &execution.tests {
                        line.push_str(&format!(
                            " · {} {}",
                            if test.ok { "✓" } else { "×" },
                            test.name
                        ));
                    }
                    item = item.child(
                        text(line)
                            .key(format!("http-runner-script-{}-{script_index}", result.id))
                            .font(type_::LABEL)
                            .color(
                                if execution.error.is_some()
                                    || execution.tests.iter().any(|test| !test.ok)
                                {
                                    MC.danger
                                } else {
                                    MC.faint
                                },
                            )
                            .px(72.0),
                    );
                }
                for (check_index, check) in result
                    .evaluation
                    .assertions
                    .iter()
                    .chain(result.evaluation.extractions.iter())
                    .enumerate()
                {
                    item = item.child(
                        row()
                            .key(format!("http-runner-check-{}-{check_index}", result.id))
                            .w_full()
                            .h(20.0)
                            .px(72.0)
                            .center_y()
                            .gap(6.0)
                            .child(
                                text(if check.ok { "✓" } else { "×" })
                                    .font(type_::LABEL)
                                    .color(if check.ok { MC.success } else { MC.danger }),
                            )
                            .child(
                                text(check.name.clone())
                                    .font(type_::LABEL)
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(
                                text(check.error_code.clone().unwrap_or_else(|| "pass".into()))
                                    .font(type_::LABEL)
                                    .color(if check.ok { MC.faint } else { MC.danger }),
                            ),
                    );
                }
            }
            rows = rows.child(item);
        }
        let controls: El = if ready {
            row()
                .key("start-http-collection")
                .role("button")
                .label("Start collection run")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(MC.accent)
                .hover(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| s.run_http_collection())
                .child(
                    text(format!("Start {} requests", s.http_runner_prepared.len()))
                        .font(type_::LABEL)
                        .color(rgb(20, 24, 28)),
                )
                .into()
        } else if !running {
            row()
                .key("prepare-http-collection-again")
                .role("button")
                .label("Prepare a new collection run")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| s.prepare_http_collection())
                .child(text("New run").font(type_::LABEL).color(MC.text))
                .into()
        } else {
            row()
                .key("http-runner-running-note")
                .h(24.0)
                .center_y()
                .child(
                    text("Close is disabled in massCode while a run is active; cancellation stops after the in-flight request")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .into()
        };
        col()
            .key("http-runner-section")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .h(26.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        text("Collection runner")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text(format!(
                            "{}/{} · {passed} passed · {failed} failed",
                            s.http_runner_results.len(),
                            s.http_runner_prepared.len().max(s.http_runner_total)
                        ))
                        .font(type_::LABEL)
                        .color(MC.faint),
                    ),
            )
            .child(
                text(if ready {
                    "Drag rows to reorder the prepared snapshot before starting"
                } else {
                    "Prepared request snapshot"
                })
                .font(type_::LABEL)
                .color(MC.faint),
            )
            .child(rows)
            .child(controls)
            .into()
    };
    col()
        .key("http-collection-panel")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("http-collection-header")
                .h(39.0)
                .px(10.0)
                .center_y()
                .gap(7.0)
                .child(icon(&icons::FOLDER, 14.0).color(MC.muted))
                .child(
                    text(folder.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .truncate(),
                )
                .child(small_icon_button(
                    "run-http-collection".into(),
                    &icons::SEND,
                    "Prepare collection requests",
                    |s: &mut State, _: &mut Tx| s.prepare_http_collection(),
                ))
                .child(small_icon_button(
                    "cancel-http-collection".into(),
                    &icons::X,
                    "Cancel collection run",
                    |s: &mut State, _: &mut Tx| s.cancel_http_collection(),
                ))
                .child(
                    row()
                        .key("http-collection-script-trust")
                        .role("button")
                        .label("Toggle collection script trust")
                        .focusable(true)
                        .h(23.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(if scripts_trusted {
                            MC.success.alpha(0.18)
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.toggle_http_collection_script_trust()
                        })
                        .child(
                            text(if !scripts_present {
                                "No scripts"
                            } else if scripts_trusted {
                                "Scripts trusted"
                            } else {
                                "Trust scripts"
                            })
                            .font(type_::LABEL)
                            .color(if scripts_trusted { MC.success } else { MC.muted }),
                        ),
                )
                .child(
                    text(if s.http_collection_dirty {
                        "Saving…"
                    } else {
                        "Saved"
                    })
                    .font(type_::LABEL)
                    .color(if s.http_collection_dirty { MC.accent } else { MC.success }),
                ),
        )
        .child(divider_horizontal("http-collection-header-divider"))
        .child(
            col()
                .key("http-collection-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .key("http-collection-content")
                        .w_full()
                        .px(14.0)
                        .py(12.0)
                        .gap(10.0)
                        .child(
                            row()
                                .key("http-collection-stats")
                                .h(82.0)
                                .gap(10.0)
                                .child(
                                    col()
                                        .key("http-collection-requests-card")
                                        .w(190.0)
                                        .h_full()
                                        .px(12.0)
                                        .py(9.0)
                                        .gap(5.0)
                                        .radius(6.0)
                                        .fill(MC.list)
                                        .border(1.0, MC.border)
                                        .child(text("Requests").font(type_::LABEL).color(MC.faint))
                                        .child(
                                            text(request_count.to_string())
                                                .font(type_::TITLE)
                                                .color(MC.text_strong),
                                        )
                                        .child(text(methods).font(type_::LABEL).color(MC.muted)),
                                )
                                .child(
                                    col()
                                        .key("http-collection-folders-card")
                                        .w(150.0)
                                        .h_full()
                                        .px(12.0)
                                        .py(9.0)
                                        .gap(5.0)
                                        .radius(6.0)
                                        .fill(MC.list)
                                        .border(1.0, MC.border)
                                        .child(text("Folders").font(type_::LABEL).color(MC.faint))
                                        .child(
                                            text(folder_count.to_string())
                                                .font(type_::TITLE)
                                                .color(MC.text_strong),
                                        )
                                        .child(text("nested").font(type_::LABEL).color(MC.muted)),
                                ),
                        )
                        .child(
                            row()
                                .key("toggle-http-runner-continue")
                                .role("button")
                                .label("Toggle continue on failure")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(6.0)
                                .radius(4.0)
                                .fill(if s.http_runner_continue_on_failure {
                                    MC.selected
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover(MC.hover)
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http_runner_continue_on_failure =
                                        !s.http_runner_continue_on_failure;
                                })
                                .child(
                                    text(if s.http_runner_continue_on_failure { "☑" } else { "☐" })
                                        .font(type_::LABEL)
                                        .color(if s.http_runner_continue_on_failure {
                                            MC.accent
                                        } else {
                                            MC.faint
                                        }),
                                )
                                .child(
                                    text("Continue collection run after a failed request")
                                        .font(type_::LABEL)
                                        .color(MC.text),
                                ),
                        )
                        .child(runner_section)
                        .child(
                            text("Collection configuration")
                                .font(type_::BODY)
                                .color(MC.text_strong),
                        )
                        .child(
                            text("massCode-compatible YAML: documentation, headers, variables, auth, runtime scripts, extractions, assertions, and transport inheritance")
                                .font(type_::LABEL)
                                .color(MC.faint),
                        )
                        .child(
                            text_input(&s.http_collection_config_edit, type_::BODY.mono().lh(17.0))
                                .key("http-collection-config-editor")
                                .label("Collection configuration YAML")
                                .placeholder("headers: []", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(360.0)
                                .px(10.0)
                                .py(8.0)
                                .fill(MC.editor)
                                .border(1.0, MC.border)
                                .radius(5.0)
                                .return_inserts_newline(true)
                                .on_edit(|s: &mut State| &mut s.http_collection_config_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_collection_dirty(tx)
                                }),
                        ),
                ),
        )
        .into()
}

fn http_devtools_panel(s: &State) -> El {
    let filter = s.http_console_filter.text.to_lowercase();
    let visible = s
        .http_console_entries
        .iter()
        .filter(|entry| {
            filter.is_empty()
                || entry.message.to_lowercase().contains(&filter)
                || entry.details.to_lowercase().contains(&filter)
        })
        .collect::<Vec<_>>();
    let content: El = if s.http_devtools_tab == 1 {
        let terminal_output = s
            .http_terminal
            .as_ref()
            .map(|session| {
                let mut lines = session
                    .parser
                    .screen()
                    .contents()
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                while lines.last().is_some_and(|line| line.trim().is_empty()) {
                    lines.pop();
                }
                if lines.is_empty() {
                    "Terminal ready".to_owned()
                } else {
                    lines
                        .into_iter()
                        .rev()
                        .take(8)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join(
                            "
",
                        )
                }
            })
            .unwrap_or_else(|| "Terminal starting…".into());
        col()
            .key("http-terminal-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(8.0)
            .py(5.0)
            .gap(5.0)
            .child(
                col()
                    .key("http-terminal-output")
                    .w_full()
                    .grow(1.0)
                    .px(7.0)
                    .py(5.0)
                    .radius(4.0)
                    .fill(rgb(15, 18, 22))
                    .child(
                        text(terminal_output)
                            .font(type_::LABEL)
                            .color(rgb(205, 214, 224)),
                    ),
            )
            .child(
                row()
                    .key("http-terminal-controls")
                    .w_full()
                    .h(27.0)
                    .gap(6.0)
                    .center_y()
                    .child(
                        text_input(&s.http_terminal_input, type_::LABEL)
                            .key("http-terminal-input")
                            .label("Terminal command")
                            .single_line()
                            .color(MC.text)
                            .grow(1.0)
                            .h(22.0)
                            .px(6.0)
                            .fill(MC.list)
                            .radius(4.0)
                            .on_edit(|s: &mut State| &mut s.http_terminal_input)
                            .on_submit(|s: &mut State, _: &mut Tx| {
                                s.submit_http_terminal_command()
                            }),
                    )
                    .child(
                        row()
                            .key("http-terminal-interrupt")
                            .role("button")
                            .label("Interrupt terminal process")
                            .focusable(true)
                            .h(22.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(|s: &mut State, _: &mut Tx| s.interrupt_http_terminal())
                            .child(text("Ctrl-C").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        row()
                            .key("http-terminal-restart")
                            .role("button")
                            .label("Restart terminal")
                            .focusable(true)
                            .h(22.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(|s: &mut State, _: &mut Tx| s.restart_http_terminal())
                            .child(text("Restart").font(type_::LABEL).color(MC.faint)),
                    ),
            )
            .into()
    } else {
        let mut rows = col().key("http-console-rows").w_full().gap(1.0);
        if visible.is_empty() {
            rows = rows.child(
                row()
                    .key("http-console-empty")
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .child(text("No console entries").font(type_::BODY).color(MC.faint)),
            );
        }
        for entry in &visible {
            let id = entry.id;
            let expanded = s.http_console_selected == Some(id);
            let level_color = match entry.level.as_str() {
                "error" => MC.danger,
                "warn" => rgb(218, 165, 72),
                _ => MC.text,
            };
            let mut row_content = row()
                .key(format!("http-console-entry-{id}"))
                .role("button")
                .label("Toggle console entry details")
                .focusable(true)
                .w_full()
                .min_h(27.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .fill(if expanded {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.http_console_selected = if s.http_console_selected == Some(id) {
                        None
                    } else {
                        Some(id)
                    };
                })
                .child(
                    text(entry.level.clone())
                        .font(type_::LABEL.mono())
                        .color(level_color)
                        .w(42.0),
                )
                .child(
                    text(entry.message.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                );
            if let Some(status) = entry.status {
                row_content = row_content.child(
                    text(status.to_string())
                        .font(type_::LABEL.mono())
                        .color(MC.faint),
                );
            }
            if let Some(duration) = entry.duration_ms {
                row_content = row_content.child(
                    text(format!("{duration} ms"))
                        .font(type_::LABEL.mono())
                        .color(MC.faint),
                );
            }
            let mut item = col()
                .key(format!("http-console-item-{id}"))
                .w_full()
                .child(row_content);
            if expanded {
                item = item.child(
                    text(entry.details.clone())
                        .key(format!("http-console-details-{id}"))
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .px(58.0)
                        .py(4.0),
                );
            }
            rows = rows.child(item);
        }
        let copied = visible
            .iter()
            .map(|entry| {
                format!(
                    "{{\"level\":\"{}\",\"kind\":\"{}\",\"message\":{}}}",
                    entry.level,
                    entry.kind,
                    serde_json::to_string(&entry.message).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        col()
            .key("http-console-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                row()
                    .key("http-console-toolbar")
                    .h(30.0)
                    .px(7.0)
                    .center_y()
                    .gap(6.0)
                    .child(
                        text_input(&s.http_console_filter, type_::LABEL)
                            .key("http-console-filter")
                            .label("Filter HTTP console")
                            .placeholder("Filter", MC.faint)
                            .single_line()
                            .w(190.0)
                            .h(22.0)
                            .px(6.0)
                            .fill(MC.editor)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.http_console_filter),
                    )
                    .child(spacer())
                    .child(
                        row()
                            .key("http-console-copy")
                            .role("button")
                            .label("Copy HTTP console entries")
                            .focusable(true)
                            .h(22.0)
                            .px(7.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                tx.copy(copied.clone());
                                s.status = "HTTP console copied".into();
                            })
                            .child(text("Copy").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key("http-console-clear")
                            .role("button")
                            .label("Clear HTTP console")
                            .focusable(true)
                            .h(22.0)
                            .px(7.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, _: &mut Tx| s.clear_http_console())
                            .child(text("Clear").font(type_::LABEL).color(MC.text)),
                    ),
            )
            .child(
                col()
                    .key("http-console-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(rows),
            )
            .into()
    };
    col()
        .key("http-devtools-dock")
        .w_full()
        .h(190.0)
        .fill(MC.list)
        .child(
            row()
                .key("http-devtools-tabs")
                .h(31.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .child(
                    row()
                        .key("http-devtools-tab-console")
                        .role("button")
                        .label("Show HTTP console")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if s.http_devtools_tab == 0 {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .on_press(|s: &mut State, _: &mut Tx| s.http_devtools_tab = 0)
                        .child(text("Console").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("http-devtools-tab-terminal")
                        .role("button")
                        .label("Show HTTP terminal")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if s.http_devtools_tab == 1 {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .on_press(|s: &mut State, _: &mut Tx| s.http_devtools_tab = 1)
                        .child(text("Terminal").font(type_::LABEL).color(MC.text)),
                )
                .child(spacer())
                .child(
                    row()
                        .key("http-devtools-close")
                        .role("button")
                        .label("Close HTTP devtools")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.http_devtools_open = false)
                        .child(text("×").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(content)
        .into()
}

fn http_devtools_footer(s: &State) -> El {
    row()
        .key("http-devtools-footer")
        .w_full()
        .h(28.0)
        .px(7.0)
        .center_y()
        .gap(5.0)
        .fill(MC.list)
        .child(
            row()
                .key("http-devtools-console-toggle")
                .role("button")
                .label("Toggle HTTP console")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .fill(if s.http_devtools_open && s.http_devtools_tab == 0 {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_devtools(0))
                .child(text("Console").font(type_::LABEL).color(MC.text)),
        )
        .child(
            row()
                .key("http-devtools-terminal-toggle")
                .role("button")
                .label("Toggle HTTP terminal")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .fill(if s.http_devtools_open && s.http_devtools_tab == 1 {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_devtools(1))
                .child(text("Terminal").font(type_::LABEL).color(MC.text)),
        )
        .child(spacer())
        .child(
            row()
                .key("http-devtools-cookies")
                .role("button")
                .label("Open HTTP cookies")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.open_http_cookie_dialog())
                .child(text("Cookies").font(type_::LABEL).color(MC.text)),
        )
        .into()
}

fn http_space(s: &State) -> El {
    let dock: El = if s.http_devtools_open {
        http_devtools_panel(s)
    } else {
        col().key("http-devtools-hidden").h(0.0).into()
    };
    col()
        .key("http-space-shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child({
            let mut space = row().key("http-space").w_full().grow(1.0).min_h(0.0);
            if s.http_layout_mode == LayoutMode::AllPanels {
                space = space
                    .child(http_sidebar(s))
                    .child(resize_handle("sidebar-resize", true));
            }
            space.child(if s.http_folder_panel_open {
                http_collection_panel(s)
            } else {
                http_detail(s)
            })
        })
        .child(dock)
        .child(http_devtools_footer(s))
        .into()
}

fn drawing_shape(strokes: &[scripta_core::DrawingStroke], current: &[[f32; 2]]) -> Shape {
    let mut shape = Shape::new();
    for stroke in strokes {
        shape = shape.stroke(
            stroke.points.clone(),
            2.0,
            hex_color(&stroke.color).unwrap_or(rgb(31, 35, 40)),
        );
    }
    if current.len() >= 2 {
        shape = shape.stroke(current.to_vec(), 2.0, rgb(31, 35, 40));
    }
    shape
}

fn hex_color(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel_value = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
    Some(rgb(channel_value(0)?, channel_value(2)?, channel_value(4)?))
}

fn drawings_space(s: &State) -> El {
    let mut drawing_rows = col().key("drawing-rows").w_full().gap(1.0);
    for drawing in &s.drawing_items {
        let id = drawing.id.clone();
        let menu_id = drawing.id.clone();
        let active = s.drawing_selected.as_deref() == Some(drawing.id.as_str());
        drawing_rows = drawing_rows.child(
            row()
                .key(format!("drawing-{id}"))
                .role("button")
                .label(format!("Open drawing {}", drawing.name))
                .focusable(true)
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_drawing(id.clone()))
                .on_secondary_press(move |_: &mut State, press, tx: &mut Tx| {
                    let id = menu_id.clone();
                    tx.popup_menu(
                        PopupMenu::new()
                            .item(PopupItem::new("rename", "Rename Drawing"))
                            .item(PopupItem::new("duplicate", "Duplicate Drawing"))
                            .item(PopupItem::new("delete", "Delete Drawing")),
                        press,
                        move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                            Some("rename") => s.start_rename_drawing(id.clone(), tx),
                            Some("duplicate") => s.duplicate_drawing(id.clone()),
                            Some("delete") => s.delete_drawing(id.clone()),
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::PEN_TOOL, 13.0).color(if active {
                    MC.accent
                } else {
                    MC.faint
                }))
                .child(
                    text(drawing.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    let active_name = s
        .drawing_selected
        .as_deref()
        .and_then(|id| s.drawing_items.iter().find(|drawing| drawing.id == id))
        .map(|drawing| drawing.name.clone());
    let drawing_title: El =
        if s.editing_drawing.is_some() && s.editing_drawing == s.drawing_selected {
            text_input(&s.drawing_name_edit, type_::TITLE)
                .key("drawing-rename-input")
                .label("Rename drawing")
                .single_line()
                .color(MC.text_strong)
                .grow(1.0)
                .h(27.0)
                .px(6.0)
                .fill(MC.list)
                .radius(4.0)
                .on_edit(|s: &mut State| &mut s.drawing_name_edit)
                .on_submit(|s: &mut State, _: &mut Tx| s.submit_rename_drawing())
                .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                    if ev.key == Key::Escape {
                        s.editing_drawing = None;
                        true
                    } else {
                        false
                    }
                })
        } else {
            text(active_name.clone().unwrap_or_else(|| "Drawings".into()))
                .font(type_::TITLE)
                .color(MC.text_strong)
                .grow(1.0)
                .truncate()
        };
    let export_name = active_name.clone().unwrap_or_else(|| "drawing".into());
    let export_svg = scripta_core::drawing_strokes_svg(&s.drawing_strokes);
    let canvas_or_empty: El = if active_name.is_some() {
        canvas(drawing_shape(&s.drawing_strokes, &s.drawing_current))
            .key("drawing-canvas")
            .label("Drawing canvas")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(Color::WHITE)
            .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| s.drawing_drag(drag, tx))
            .into()
    } else {
        col()
            .key("drawing-empty")
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .fill(MC.editor)
            .child(text("No drawings").font(type_::TITLE).color(MC.text_strong))
            .child(
                text("Create a drawing to start sketching")
                    .font(type_::BODY)
                    .color(MC.muted),
            )
            .into()
    };

    row()
        .key("drawings-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("drawings-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(5.0)
                .py(8.0)
                .gap(4.0)
                .child(
                    row()
                        .key("drawings-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Drawings")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        )
                        .child(small_icon_button(
                            "new-drawing".into(),
                            &icons::PLUS,
                            "New drawing",
                            |s: &mut State, _: &mut Tx| s.new_drawing(),
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(drawing_rows),
                ),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("drawing-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .child(
                    row()
                        .key("drawing-titlebar")
                        .h(40.0)
                        .px(12.0)
                        .center_y()
                        .gap(8.0)
                        .child(drawing_title)
                        .child({
                            let svg = export_svg.clone();
                            let name = export_name.clone();
                            row()
                                .key("drawing-export-svg")
                                .role("button")
                                .label("Save drawing as SVG")
                                .help("Save drawing as SVG")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(4.0)
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.border)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    if s.drawing_selected.is_none() {
                                        return;
                                    }
                                    let mut options =
                                        FileDialogOptions::default().filter("SVG", &["svg"]);
                                    options.title = "Save drawing as SVG".into();
                                    options.file_name = Some(format!("{name}.svg"));
                                    let svg = svg.clone();
                                    tx.save_file(options, move |s: &mut State, result, _| {
                                        match result {
                                            Ok(Some(path)) => {
                                                match std::fs::write(&path, svg.as_bytes()) {
                                                    Ok(()) => {
                                                        s.status = format!(
                                                            "Saved drawing SVG to {}",
                                                            path.display()
                                                        );
                                                    }
                                                    Err(error) => {
                                                        s.status = format!(
                                                            "Drawing export failed: {error}"
                                                        );
                                                    }
                                                }
                                            }
                                            Ok(None) => {}
                                            Err(error) => {
                                                s.status =
                                                    format!("Drawing export failed: {error}");
                                            }
                                        }
                                    });
                                })
                                .child(text("SVG").font(type_::LABEL).color(MC.text))
                                .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted))
                        })
                        .child({
                            let svg = export_svg.clone();
                            let name = export_name.clone();
                            row()
                                .key("drawing-export-png")
                                .role("button")
                                .label("Save drawing as PNG")
                                .help("Save drawing as PNG")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(4.0)
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.border)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    if s.drawing_selected.is_none() {
                                        return;
                                    }
                                    let png = match mindmap_svg_to_png(&svg) {
                                        Ok(png) => png,
                                        Err(error) => {
                                            s.status = format!("Drawing export failed: {error}");
                                            return;
                                        }
                                    };
                                    let mut options =
                                        FileDialogOptions::default().filter("PNG", &["png"]);
                                    options.title = "Save drawing as PNG".into();
                                    options.file_name = Some(format!("{name}.png"));
                                    tx.save_file(options, move |s: &mut State, result, _| {
                                        match result {
                                            Ok(Some(path)) => match std::fs::write(&path, png) {
                                                Ok(()) => {
                                                    s.status = format!(
                                                        "Saved drawing PNG to {}",
                                                        path.display()
                                                    );
                                                }
                                                Err(error) => {
                                                    s.status =
                                                        format!("Drawing export failed: {error}");
                                                }
                                            },
                                            Ok(None) => {}
                                            Err(error) => {
                                                s.status =
                                                    format!("Drawing export failed: {error}");
                                            }
                                        }
                                    });
                                })
                                .child(text("PNG").font(type_::LABEL).color(MC.text))
                                .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted))
                        })
                        .child(
                            text(if s.drawing_dirty {
                                "Saving…"
                            } else {
                                "Saved"
                            })
                            .font(type_::LABEL)
                            .color(if s.drawing_dirty {
                                MC.accent
                            } else {
                                MC.success
                            }),
                        ),
                )
                .child(canvas_or_empty),
        )
}

fn vault_doctor_settings_panel(s: &State) -> El {
    let Some(report) = &s.vault_doctor_report else {
        return col().key("vault-doctor-report-empty").h(0.0).into();
    };

    let mut item_rows = col().key("vault-doctor-item-rows").w_full().gap(1.0);
    if report.items.is_empty() && report.warnings.is_empty() {
        item_rows = item_rows.child(
            row().key("vault-doctor-clean").h(34.0).center().child(
                text("No vault integrity issues found")
                    .font(type_::BODY)
                    .color(MC.success),
            ),
        );
    }
    for (group_index, group) in report
        .conflict_groups
        .iter()
        .filter(|group| group.reason == "duplicate-id")
        .take(3)
        .enumerate()
    {
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-duplicate-heading-{group_index}"))
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text("Duplicate id: choose which file keeps it")
                        .font(type_::LABEL)
                        .color(rgb(224, 166, 70)),
                ),
        );
        for (item_index, item) in group.items.iter().take(4).enumerate() {
            let group_id = group.id.clone();
            let keep_path = item.path.clone();
            item_rows = item_rows.child(
                row()
                    .key(format!(
                        "vault-doctor-duplicate-choice-{group_index}-{item_index}"
                    ))
                    .w_full()
                    .h(29.0)
                    .px(7.0)
                    .center_y()
                    .gap(6.0)
                    .fill(MC.hover.alpha(0.28))
                    .child(
                        text(item.path.clone())
                            .font(type_::LABEL.mono())
                            .color(MC.text)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        row()
                            .key(format!("vault-doctor-keep-{group_index}-{item_index}"))
                            .role("button")
                            .label(format!("Keep {}", item.path))
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(3.0)
                            .fill(MC.selected)
                            .hover(MC.accent.alpha(0.4))
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                s.apply_vault_doctor_duplicate_decision(
                                    group_id.clone(),
                                    keep_path.clone(),
                                );
                            })
                            .child(text("Keep").font(type_::LABEL).color(MC.text)),
                    ),
            );
        }
    }
    for (index, item) in report.items.iter().take(12).enumerate() {
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-item-{index}"))
                .w_full()
                .h(28.0)
                .px(7.0)
                .center_y()
                .gap(6.0)
                .fill(if index % 2 == 0 {
                    Color::TRANSPARENT
                } else {
                    MC.hover.alpha(0.35)
                })
                .child(
                    text(match item.status.as_str() {
                        "blocked" => "blocked",
                        "needs-decision" => "decision",
                        "pending" => "pending",
                        "skipped" => "skipped",
                        _ => "item",
                    })
                    .font(type_::LABEL)
                    .color(match item.status.as_str() {
                        "blocked" => MC.danger,
                        "needs-decision" => rgb(224, 166, 70),
                        "pending" => MC.accent,
                        _ => MC.muted,
                    })
                    .w(62.0),
                )
                .child(
                    text(format!("{} · {}", item.space, item.action))
                        .font(type_::LABEL)
                        .color(MC.text)
                        .w(158.0)
                        .truncate(),
                )
                .child(
                    text(item.path.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    for (index, warning) in report.warnings.iter().take(4).enumerate() {
        item_rows = item_rows.child(
            row()
                .key(format!("vault-doctor-warning-{index}"))
                .w_full()
                .h(25.0)
                .px(7.0)
                .center_y()
                .gap(6.0)
                .child(
                    text("warning")
                        .font(type_::LABEL)
                        .color(rgb(224, 166, 70))
                        .w(62.0),
                )
                .child(
                    text(warning.code.clone())
                        .font(type_::LABEL)
                        .color(MC.text)
                        .w(158.0)
                        .truncate(),
                )
                .child(
                    text(warning.path.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    col()
        .key("vault-doctor-report")
        .w_full()
        .gap(6.0)
        .px(9.0)
        .py(8.0)
        .radius(5.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            row()
                .key("vault-doctor-summary")
                .w_full()
                .center_y()
                .child(
                    text("Vault Doctor")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    text(format!(
                        "{} pending · {} blocked · {} conflicts · {} warnings",
                        report.summary.affected_files,
                        report.summary.blocked,
                        report.summary.conflicts,
                        report.summary.warnings
                    ))
                    .font(type_::LABEL)
                    .color(MC.muted),
                ),
        )
        .child(
            col()
                .key("vault-doctor-results-scroll")
                .w_full()
                .h(250.0)
                .scroll(ScrollSpec::default())
                .child(item_rows),
        )
        .child(
            text("Choose duplicate-id winners explicitly; merge-conflict ownership is never guessed.")
                .font(type_::LABEL)
                .color(MC.faint),
        )
        .into()
}

fn settings_input_row(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    edit: &TextEdit,
    access: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + Copy + 'static,
    on_change: impl Fn(&mut State) + Copy + 'static,
) -> El {
    col()
        .key(format!("{key}-row"))
        .w_full()
        .gap(4.0)
        .child(text(title).font(type_::LABEL).color(MC.text))
        .child(text(description).font(type_::LABEL).color(MC.faint))
        .child(
            text_input(edit, type_::BODY.mono())
                .key(key)
                .label(title)
                .single_line()
                .w(280.0)
                .h(30.0)
                .px(8.0)
                .fill(MC.editor)
                .border(1.0, MC.border)
                .radius(4.0)
                .color(MC.text)
                .on_edit(move |s: &mut State| access(s))
                .on_input_change(move |s: &mut State, _: &mut Tx| on_change(s)),
        )
}

fn settings_toggle_row(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    value: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("Toggle {title}"))
        .focusable(true)
        .min_h(42.0)
        .px(10.0)
        .center_y()
        .radius(5.0)
        .fill(MC.list)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| on_press(s))
        .child(
            col()
                .grow(1.0)
                .child(text(title).font(type_::BODY).color(MC.text))
                .child(text(description).font(type_::LABEL).color(MC.faint)),
        )
        .child(
            text(if value { "On" } else { "Off" })
                .font(type_::LABEL)
                .color(if value { MC.success } else { MC.muted }),
        )
}

fn settings_space(s: &State) -> El {
    const SECTIONS: &[&str] = &["General", "HTTP", "Storage", "About", "Notes"];
    let mut section_rows = col().key("settings-sections").w_full().gap(1.0);
    for (index, name) in SECTIONS.iter().enumerate() {
        let active = s.settings_section == index;
        section_rows = section_rows.child(
            row()
                .key(format!("settings-section-{index}"))
                .role("button")
                .label(format!("Open settings section {name}"))
                .focusable(true)
                .w_full()
                .h(30.0)
                .px(9.0)
                .center_y()
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.settings_section = index)
                .child(text(*name).font(type_::BODY).color(MC.text)),
        );
    }
    let preferences = s.preferences.preferences();
    let content: El = match s.settings_section {
        0 => col()
            .key("settings-general")
            .w_full()
            .gap(10.0)
            .child(text("General").font(type_::TITLE).color(MC.text_strong))
            .child(
                row()
                    .key("setting-show-descriptions")
                    .role("button")
                    .label("Toggle snippet descriptions")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_descriptions())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Show snippet descriptions").font(type_::BODY).color(MC.text))
                            .child(text("Used by the Code workspace list").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.show_snippet_descriptions { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.show_snippet_descriptions { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-compact-list")
                    .role("button")
                    .label("Toggle compact list mode")
                    .focusable(true)
                    .w_full()
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_compact_list_mode())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Compact List").font(type_::BODY).color(MC.text))
                            .child(text("Show snippet and note rows in a single line").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.compact_list_mode { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.compact_list_mode { MC.success } else { MC.muted }),
                    ),
            )
            .into(),
        1 => col()
            .key("settings-http")
            .w_full()
            .gap(10.0)
            .child(text("HTTP").font(type_::TITLE).color(MC.text_strong))
            .child(text("Defaults apply only when a request or collection does not override transport settings.").font(type_::LABEL).color(MC.faint))
            .child(
                col()
                    .key("setting-http-timeout-row")
                    .w_full()
                    .gap(4.0)
                    .child(text("Request timeout (ms)").font(type_::LABEL).color(MC.text))
                    .child(
                        text_input(&s.settings_http_timeout_edit, type_::BODY.mono())
                            .key("settings-http-timeout")
                            .label("HTTP default timeout milliseconds")
                            .single_line()
                            .w(180.0)
                            .h(30.0)
                            .px(8.0)
                            .fill(MC.editor)
                            .border(1.0, MC.border)
                            .radius(4.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.settings_http_timeout_edit)
                            .on_input_change(|s: &mut State, _: &mut Tx| s.save_settings_numbers()),
                    ),
            )
            .child(
                col()
                    .key("setting-http-redirects-row")
                    .w_full()
                    .gap(4.0)
                    .child(text("Maximum redirects").font(type_::LABEL).color(MC.text))
                    .child(
                        text_input(&s.settings_http_redirects_edit, type_::BODY.mono())
                            .key("settings-http-redirects")
                            .label("HTTP default maximum redirects")
                            .single_line()
                            .w(180.0)
                            .h(30.0)
                            .px(8.0)
                            .fill(MC.editor)
                            .border(1.0, MC.border)
                            .radius(4.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.settings_http_redirects_edit)
                            .on_input_change(|s: &mut State, _: &mut Tx| s.save_settings_numbers()),
                    ),
            )
            .child(
                row()
                    .key("setting-http-follow-redirects")
                    .role("button")
                    .label("Toggle follow redirects")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_follow_redirects())
                    .child(text("Follow redirects").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_follow_redirects { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_follow_redirects { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-skip-certificate")
                    .role("button")
                    .label("Toggle certificate verification")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.toggle_preferred_skip_certificate_verification()
                    })
                    .child(text("Skip certificate verification").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_skip_certificate_verification { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_skip_certificate_verification { MC.danger } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-encode-url")
                    .role("button")
                    .label("Toggle URL encoding")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_encode_url())
                    .child(text("Encode URL").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(if preferences.http_encode_url { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_encode_url { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-wrap-lines")
                    .role("button")
                    .label("Toggle HTTP line wrapping")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_http_wrap_lines())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Wrap lines").font(type_::BODY).color(MC.text))
                            .child(text("Wrap long lines in HTTP editors and viewers").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_wrap_lines { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_wrap_lines { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-auto-response")
                    .role("button")
                    .label("Toggle automatic response focus")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.toggle_preferred_http_auto_switch())
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Auto-switch to response").font(type_::BODY).color(MC.text))
                            .child(text("Focus the response when a request starts or finishes").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_auto_switch_to_response { "On" } else { "Off" })
                            .font(type_::LABEL)
                            .color(if preferences.http_auto_switch_to_response { MC.success } else { MC.muted }),
                    ),
            )
            .child(
                row()
                    .key("setting-http-preview-format")
                    .role("button")
                    .label("Cycle default preview format")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| s.cycle_preferred_preview_format())
                    .child(text("Default request preview").font(type_::BODY).color(MC.text).grow(1.0))
                    .child(
                        text(preferences.http_preview_format.clone())
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .child(
                row()
                    .key("setting-http-history-limit")
                    .role("button")
                    .label("Choose HTTP history limit")
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().http_history_limit;
                        let item = |value: u32, label: &'static str| {
                            PopupItem::new(format!("history-{value}"), label).checked(current == value)
                        };
                        let menu = PopupMenu::new()
                            .item(item(0, "Off"))
                            .item(item(10, "10"))
                            .item(item(20, "20"))
                            .item(item(50, "50"))
                            .item(item(100, "100"));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 420.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = picked
                                    .as_deref()
                                    .and_then(|picked| picked.strip_prefix("history-"))
                                    .and_then(|value| value.parse::<u32>().ok());
                                if let Some(value) = value {
                                    s.update_preferences(move |preferences| {
                                        preferences.http_history_limit = value;
                                    });
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("History").font(type_::BODY).color(MC.text))
                            .child(text("Responses kept per request").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(if preferences.http_history_limit == 0 {
                            "Off".into()
                        } else {
                            preferences.http_history_limit.to_string()
                        })
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .into(),
        2 => col()
            .key("settings-storage")
            .w_full()
            .gap(10.0)
            .child(text("Storage").font(type_::TITLE).color(MC.text_strong))
            .child(text("Markdown Vault location").font(type_::LABEL).color(MC.faint))
            .child(text(s.root.display().to_string()).font(type_::BODY.mono()).color(MC.text))
            .child(
                row()
                    .key("settings-open-vault")
                    .role("button")
                    .label("Open vault location")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(|s: &mut State, _: &mut Tx| s.open_vault_location())
                    .child(text("Open location").font(type_::LABEL).color(MC.text)),
            )
            .child(
                row()
                    .key("settings-vault-doctor-scan")
                    .role("button")
                    .label("Scan vault integrity")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(|s: &mut State, _: &mut Tx| s.scan_vault_doctor())
                    .child(text("Scan with Vault Doctor").font(type_::LABEL).color(MC.text)),
            )
            .child(
                row()
                    .key("settings-vault-doctor-apply")
                    .role("button")
                    .label("Apply safe Vault Doctor repairs")
                    .focusable(true)
                    .h(30.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(|s: &mut State, _: &mut Tx| s.apply_vault_doctor())
                    .child(text("Apply safe repairs").font(type_::LABEL).color(MC.text)),
            )
            .child(vault_doctor_settings_panel(s))
            .into(),
        4 => col()
            .key("settings-notes")
            .w_full()
            .gap(10.0)
            .child(text("Notes").font(type_::TITLE).color(MC.text_strong))
            .child(text("Notes editor").font(type_::SECTION).color(MC.faint))
            .child(settings_input_row(
                "settings-notes-font-size",
                "Font size",
                "Editor text size in points",
                &s.settings_notes_font_size_edit,
                |s: &mut State| &mut s.settings_notes_font_size_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-notes-font-family",
                "Font family",
                "CSS-style family list for note text",
                &s.settings_notes_font_family_edit,
                |s: &mut State| &mut s.settings_notes_font_family_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_input_row(
                "settings-notes-code-font-family",
                "Code font family",
                "CSS-style family list for code blocks",
                &s.settings_notes_code_font_family_edit,
                |s: &mut State| &mut s.settings_notes_code_font_family_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(
                row()
                    .key("settings-notes-line-height-menu")
                    .role("button")
                    .label("Choose notes editor line height")
                    .focusable(true)
                    .min_h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().notes_editor_line_height;
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("lh-compact", "Compact (1.4)").checked((current - 1.4).abs() < 0.01))
                            .item(PopupItem::new("lh-default", "Default (1.54)").checked((current - 1.54).abs() < 0.01))
                            .item(PopupItem::new("lh-relaxed", "Relaxed (1.7)").checked((current - 1.7).abs() < 0.01));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 300.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = match picked.as_deref() {
                                    Some("lh-compact") => Some(1.4),
                                    Some("lh-default") => Some(1.54),
                                    Some("lh-relaxed") => Some(1.7),
                                    _ => None,
                                };
                                if let Some(value) = value {
                                    s.set_notes_editor_line_height(value);
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Line height").font(type_::BODY).color(MC.text))
                            .child(text("Spacing between lines").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(format!("{:.2}", preferences.notes_editor_line_height))
                            .font(type_::LABEL)
                            .color(MC.success),
                    ),
            )
            .child(settings_input_row(
                "settings-notes-indent-size",
                "Indent size",
                "Spaces per indentation level",
                &s.settings_notes_indent_size_edit,
                |s: &mut State| &mut s.settings_notes_indent_size_edit,
                |s: &mut State| s.save_notes_editor_settings(),
            ))
            .child(settings_toggle_row(
                "settings-notes-limit-width",
                "Limit editor width",
                "Center long-form text in a readable column",
                preferences.notes_editor_limit_width,
                |s: &mut State| s.toggle_notes_editor_limit_width(),
            ))
            .child(settings_toggle_row(
                "settings-notes-wrap-tables",
                "Wrap tables",
                "Wrap wide table content in the editor",
                preferences.notes_editor_wrap_tables,
                |s: &mut State| s.toggle_notes_editor_wrap_tables(),
            ))
            .child(settings_toggle_row(
                "settings-notes-line-numbers",
                "Line numbers",
                "Show line numbers in the editor",
                preferences.notes_editor_line_numbers,
                |s: &mut State| s.toggle_notes_editor_line_numbers(),
            ))
            .child(text("Tasks").font(type_::SECTION).color(MC.faint))
            .child(
                row()
                    .key("settings-task-auto-cleanup-menu")
                    .role("button")
                    .label("Choose automatic completed-task cleanup interval")
                    .focusable(true)
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let current = s.preferences.preferences().tasks_auto_cleanup_completed.clone();
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("auto-never", "Never").checked(current == "never"))
                            .item(PopupItem::new("auto-1d", "Every day").checked(current == "1d"))
                            .item(PopupItem::new("auto-7d", "Every 7 days").checked(current == "7d"))
                            .item(PopupItem::new("auto-30d", "Every 30 days").checked(current == "30d"));
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: 720.0, y: 130.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                let value = match picked.as_deref() {
                                    Some("auto-never") => Some("never"),
                                    Some("auto-1d") => Some("1d"),
                                    Some("auto-7d") => Some("7d"),
                                    Some("auto-30d") => Some("30d"),
                                    _ => None,
                                };
                                if let Some(value) = value {
                                    s.update_preferences(|preferences| {
                                        preferences.tasks_auto_cleanup_completed = value.into();
                                    });
                                }
                            },
                        );
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Auto-clean completed").font(type_::BODY).color(MC.text))
                            .child(text("Move completed tasks to trash on a schedule. They stay in trash until you empty it.").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        text(match preferences.tasks_auto_cleanup_completed.as_str() {
                            "1d" => "Every day",
                            "7d" => "Every 7 days",
                            "30d" => "Every 30 days",
                            _ => "Never",
                        })
                        .font(type_::LABEL)
                        .color(MC.success),
                    ),
            )
            .child(
                row()
                    .key("settings-task-cleanup-now")
                    .role("button")
                    .label("Move completed tasks to trash now")
                    .focusable(true)
                    .h(42.0)
                    .px(10.0)
                    .center_y()
                    .radius(5.0)
                    .fill(MC.list)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.confirm_action = Some(ConfirmAction::CleanupCompletedTasks);
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .child(text("Clean up now").font(type_::BODY).color(MC.text))
                            .child(text("Move all completed tasks to trash right now.").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(text("Move completed to trash").font(type_::LABEL).color(MC.danger)),
            )
            .into(),
        _ => col()
            .key("settings-about")
            .w_full()
            .gap(8.0)
            .child(text("Scripta").font(type_::TITLE).color(MC.text_strong))
            .child(text("A native Rust + Rune rewrite of massCode.").font(type_::BODY).color(MC.text))
            .child(text("Version 0.1.0").font(type_::LABEL).color(MC.faint))
            .child(text("Vault format: massCode Markdown Vault").font(type_::LABEL).color(MC.faint))
            .into(),
    };
    row()
        .key("settings-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("settings-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(6.0)
                .py(8.0)
                .gap(5.0)
                .child(
                    row()
                        .h(32.0)
                        .px(8.0)
                        .center_y()
                        .child(text("Settings").font(type_::BODY).color(MC.text_strong)),
                )
                .child(section_rows),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("settings-content")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .px(24.0)
                .py(20.0)
                .child(content),
        )
}

fn tools_space(s: &State) -> El {
    let mut tool_rows = col().key("tool-rows").w_full().gap(1.0);
    for (index, name) in DEV_TOOLS.iter().enumerate() {
        let active = s.tool_selected == index;
        tool_rows = tool_rows.child(
            row()
                .key(format!("tool-{index}"))
                .role("button")
                .label(format!("Open developer tool {name}"))
                .focusable(true)
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_tool(index))
                .child(icon(&icons::BLOCKS, 13.0).color(if active { MC.accent } else { MC.faint }))
                .child(
                    text(*name)
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    let tool_name = DEV_TOOLS.get(s.tool_selected).copied().unwrap_or("Tool");
    let generator = matches!(s.tool_selected, 9 | 10 | 15);
    let input_panel: El = if generator {
        col().key("tool-input-empty").w(0.0).into()
    } else {
        col()
            .key("tool-input-panel")
            .w(0.0)
            .grow(1.0)
            .h_full()
            .fill(MC.editor)
            .child(
                row()
                    .key("tool-input-title")
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .child(text("INPUT").font(type_::SECTION).color(MC.faint)),
            )
            .child(
                text_input(&s.tool_input, type_::BODY.mono())
                    .key("tool-input")
                    .label("Developer tool input")
                    .placeholder("Enter input", MC.faint)
                    .color(MC.text_strong)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(10.0)
                    .py(8.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.tool_input)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool()),
            )
            .into()
    };

    row()
        .key("tools-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("tools-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(5.0)
                .py(8.0)
                .gap(4.0)
                .child(
                    row()
                        .key("tools-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("DevTools")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(tool_rows),
                ),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("tool-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .child(
                    row()
                        .key("tool-titlebar")
                        .h(42.0)
                        .px(12.0)
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(tool_name)
                                .font(type_::TITLE)
                                .color(MC.text_strong)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(if generator {
                            row()
                                .key("tool-generate")
                                .role("button")
                                .label("Generate")
                                .focusable(true)
                                .h(26.0)
                                .px(9.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.accent.alpha(0.2))
                                .hover(MC.hover)
                                .on_press(|s: &mut State, _: &mut Tx| s.run_tool())
                                .child(text("Generate").font(type_::LABEL).color(MC.accent))
                                .into()
                        } else {
                            col().key("tool-generate-empty").w(0.0).into()
                        })
                        .child(
                            row()
                                .key("tool-copy")
                                .role("button")
                                .label("Copy tool output")
                                .focusable(true)
                                .h(26.0)
                                .px(9.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, tx: &mut Tx| {
                                    tx.copy(s.tool_output.text.clone());
                                    s.status = "Tool output copied".into();
                                })
                                .child(text("Copy").font(type_::LABEL).color(MC.text)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(input_panel)
                        .child(
                            col()
                                .key("tool-output-panel")
                                .w(0.0)
                                .grow(1.0)
                                .h_full()
                                .fill(MC.sidebar)
                                .child(
                                    row()
                                        .key("tool-output-title")
                                        .h(34.0)
                                        .px(10.0)
                                        .center_y()
                                        .child(text("OUTPUT").font(type_::SECTION).color(MC.faint)),
                                )
                                .child(
                                    text_input(&s.tool_output, type_::BODY.mono())
                                        .key("tool-output")
                                        .label("Developer tool output")
                                        .color(MC.text_strong)
                                        .w_full()
                                        .grow(1.0)
                                        .min_h(0.0)
                                        .px(10.0)
                                        .py(8.0)
                                        .fill(MC.sidebar)
                                        .read_only(true)
                                        .return_inserts_newline(true)
                                        .on_edit(|s: &mut State| &mut s.tool_output),
                                ),
                        ),
                ),
        )
}

fn math_space(s: &State) -> El {
    let mut sheet_rows = col().key("math-sheet-rows").w_full().gap(1.0);
    for sheet in s.math.sheets() {
        let id = sheet.id.clone();
        let menu_id = sheet.id.clone();
        let active = s.math.active_sheet_id() == Some(sheet.id.as_str());
        sheet_rows = sheet_rows.child(
            row()
                .key(format!("math-sheet-{id}"))
                .role("button")
                .label(format!("Open math sheet {}", sheet.name))
                .focusable(true)
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_math_sheet(id.clone()))
                .on_secondary_press(move |_: &mut State, press, tx: &mut Tx| {
                    let id = menu_id.clone();
                    tx.popup_menu(
                        PopupMenu::new()
                            .item(PopupItem::new("rename", "Rename Sheet"))
                            .item(PopupItem::new("delete", "Delete Sheet")),
                        press,
                        move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                            Some("rename") => s.start_rename_math_sheet(id.clone(), tx),
                            Some("delete") => s.delete_math_sheet(id.clone()),
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::CALCULATOR, 13.0).color(if active {
                    MC.accent
                } else {
                    MC.faint
                }))
                .child(
                    text(sheet.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    let active_sheet_id = s.math.active_sheet_id().map(str::to_string);
    let active_name = active_sheet_id
        .as_deref()
        .and_then(|id| s.math.sheet(id))
        .map(|sheet| sheet.name.clone());
    let math_title: El = if active_sheet_id.is_some() && s.editing_math_sheet == active_sheet_id {
        text_input(&s.math_name_edit, type_::TITLE)
            .key("math-rename-input")
            .label("Rename math sheet")
            .single_line()
            .color(MC.text_strong)
            .grow(1.0)
            .h(27.0)
            .px(6.0)
            .fill(MC.list)
            .radius(4.0)
            .on_edit(|s: &mut State| &mut s.math_name_edit)
            .on_submit(|s: &mut State, _: &mut Tx| s.submit_rename_math_sheet())
            .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                if ev.key == Key::Escape {
                    s.editing_math_sheet = None;
                    true
                } else {
                    false
                }
            })
    } else {
        text(active_name.clone().unwrap_or_else(|| "Math".into()))
            .font(type_::TITLE)
            .color(MC.text_strong)
            .grow(1.0)
            .truncate()
    };
    let editor_or_empty: El = if active_name.is_some() {
        text_input(&s.math_editor, type_::BODY.mono())
            .key("math-editor")
            .label("Math sheet expressions")
            .placeholder("price = 12", MC.faint)
            .color(MC.text_strong)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(14.0)
            .py(12.0)
            .fill(MC.editor)
            .return_inserts_newline(true)
            .on_edit(|s: &mut State| &mut s.math_editor)
            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_math_dirty(tx))
            .into()
    } else {
        col()
            .key("math-empty")
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .fill(MC.editor)
            .child(
                text("No math sheet")
                    .font(type_::TITLE)
                    .color(MC.text_strong),
            )
            .child(
                text("Create a sheet to start calculating")
                    .font(type_::BODY)
                    .color(MC.muted),
            )
            .into()
    };

    let evaluated = evaluate_math_lines(&s.math_editor.text);
    let mut result_rows = col().key("math-result-rows").w_full().gap(0.0);
    for (index, _) in s.math_editor.text.lines().take(1000).enumerate() {
        let line = index + 1;
        let result = evaluated.iter().find(|result| result.line == line);
        let output = result.map_or("", |result| result.output.as_str());
        let error = result.is_some_and(|result| result.error);
        result_rows = result_rows.child(
            row()
                .key(format!("math-result-{line}"))
                .h(22.0)
                .px(10.0)
                .center_y()
                .child(
                    text(output)
                        .font(type_::BODY.mono())
                        .color(if error {
                            MC.danger
                        } else if output.is_empty() {
                            MC.faint
                        } else {
                            MC.success
                        })
                        .truncate(),
                ),
        );
    }
    let results_panel: El = if active_name.is_some() {
        col()
            .key("math-results")
            .w(220.0)
            .h_full()
            .fill(MC.sidebar)
            .child(
                row()
                    .key("math-results-title")
                    .h(38.0)
                    .px(12.0)
                    .center_y()
                    .child(text("RESULTS").font(type_::SECTION).color(MC.faint)),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(result_rows),
            )
            .into()
    } else {
        col().key("math-results-empty").w(0.0).into()
    };

    row()
        .key("math-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("math-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(5.0)
                .py(8.0)
                .gap(4.0)
                .child(
                    row()
                        .key("math-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Math Notebook")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        )
                        .child(small_icon_button(
                            "new-math-sheet".into(),
                            &icons::PLUS,
                            "New math sheet",
                            |s: &mut State, _: &mut Tx| s.new_math_sheet(),
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(sheet_rows),
                ),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("math-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .child(
                    row()
                        .key("math-titlebar")
                        .h(40.0)
                        .px(12.0)
                        .center_y()
                        .gap(8.0)
                        .child(math_title)
                        .child(
                            text(if s.math_dirty { "Saving…" } else { "Saved" })
                                .font(type_::LABEL)
                                .color(if s.math_dirty { MC.accent } else { MC.success }),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(editor_or_empty)
                        .child(results_panel),
                ),
        )
}

fn space_placeholder(space: Space) -> El {
    let (title, description) = match space {
        Space::Code => ("Code", "Snippet workspace"),
        Space::Notes => ("Notes", "Markdown notes workspace"),
        Space::Http => ("HTTP", "HTTP client workspace"),
        Space::Math => ("Math", "Calculation notebook workspace"),
        Space::Drawings => ("Drawings", "Drawing workspace"),
        Space::Tools => ("Tools", "Developer tools workspace"),
        Space::Settings => ("Settings", "Application preferences"),
    };
    col()
        .key("space-placeholder")
        .w(0.0)
        .grow(1.0)
        .h_full()
        .center()
        .gap(8.0)
        .fill(MC.editor)
        .child(text(title).font(type_::TITLE).color(MC.text_strong))
        .child(
            text(format!("{description} is being ported."))
                .font(type_::BODY)
                .color(MC.muted),
        )
}

const DEV_TOOLS: &[&str] = &[
    "Case Converter",
    "Text to Unicode",
    "Text to ASCII/Binary",
    "Line Break Normalizer",
    "Base64 Converter",
    "JSON to YAML",
    "JSON to TOML",
    "JSON to XML",
    "Hash",
    "Password Generator",
    "UUID Generator",
    "URL Parser",
    "Slugify",
    "URL Encoder",
    "Color Converter",
    "Lorem Ipsum Generator",
];

fn slugify_text(input: &str) -> String {
    let mut output = String::new();
    let mut dash = false;
    for ch in input.trim().chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            if dash && !output.is_empty() {
                output.push('-');
            }
            dash = false;
            output.push(ch);
        } else {
            dash = true;
        }
    }
    output
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json_xml(value: &serde_json::Value, name: &str, depth: usize, output: &mut String) {
    let indent = "  ".repeat(depth);
    match value {
        serde_json::Value::Object(map) => {
            output.push_str(&format!("{indent}<{name}>\n"));
            for (key, value) in map {
                let key = if key
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic())
                {
                    key.as_str()
                } else {
                    "item"
                };
                json_xml(value, key, depth + 1, output);
            }
            output.push_str(&format!("{indent}</{name}>\n"));
        }
        serde_json::Value::Array(values) => {
            output.push_str(&format!("{indent}<{name}>\n"));
            for value in values {
                json_xml(value, "item", depth + 1, output);
            }
            output.push_str(&format!("{indent}</{name}>\n"));
        }
        serde_json::Value::String(text) => {
            output.push_str(&format!("{indent}<{name}>{}</{name}>\n", xml_escape(text)));
        }
        other => output.push_str(&format!("{indent}<{name}>{other}</{name}>\n")),
    }
}

fn json_to_toml_value(value: &serde_json::Value) -> toml::Value {
    match value {
        serde_json::Value::Null => toml::Value::String("null".into()),
        serde_json::Value::Bool(value) => toml::Value::Boolean(*value),
        serde_json::Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                toml::Value::Integer(value)
            } else {
                toml::Value::Float(value.as_f64().unwrap_or_default())
            }
        }
        serde_json::Value::String(value) => toml::Value::String(value.clone()),
        serde_json::Value::Array(values) => {
            toml::Value::Array(values.iter().map(json_to_toml_value).collect())
        }
        serde_json::Value::Object(values) => toml::Value::Table(
            values
                .iter()
                .map(|(key, value)| (key.clone(), json_to_toml_value(value)))
                .collect(),
        ),
    }
}

fn analyze_color(input: &str) -> Result<String, String> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return Err("Enter a #rrggbb color".into());
    }
    let value = |index: usize| {
        u8::from_str_radix(&hex[index..index + 2], 16).map_err(|_| "Invalid hex color".to_string())
    };
    let (r, g, b) = (value(0)?, value(2)?, value(4)?);
    let (rf, gf, bf) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    let saturation = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hue = if delta == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    let hue = hue.rem_euclid(360.0);
    Ok(format!(
        "hex: #{hex}\nrgb: rgb({r}, {g}, {b})\nhsl: hsl({hue:.1}, {:.1}%, {:.1}%)",
        saturation * 100.0,
        lightness * 100.0
    ))
}

fn transform_tool(tool: usize, input: &str) -> String {
    use base64::Engine as _;
    match tool {
        0 => {
            let words = input
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>();
            let lower = input.to_lowercase();
            let upper = input.to_uppercase();
            let camel = words
                .iter()
                .enumerate()
                .map(|(index, word)| {
                    let lower = word.to_lowercase();
                    if index == 0 {
                        lower
                    } else {
                        let mut chars = lower.chars();
                        chars.next().map_or_else(String::new, |first| {
                            first.to_uppercase().collect::<String>() + chars.as_str()
                        })
                    }
                })
                .collect::<String>();
            format!(
                "lower: {lower}\nupper: {upper}\ncamel: {camel}\nkebab: {}\nsnake: {}",
                slugify_text(input),
                slugify_text(input).replace('-', "_")
            )
        }
        1 => input
            .chars()
            .map(|ch| format!("U+{:04X} {}", ch as u32, ch))
            .collect::<Vec<_>>()
            .join("\n"),
        2 => input
            .chars()
            .map(|ch| format!("{} {:03} {:08b}", ch, ch as u32, ch as u32))
            .collect::<Vec<_>>()
            .join("\n"),
        3 => format!(
            "LF count: {}\nCRLF count: {}\nCR-only count: {}\nNormalized LF:\n{}",
            input.matches('\n').count(),
            input.matches("\r\n").count(),
            input.replace("\r\n", "").matches('\r').count(),
            input.replace("\r\n", "\n").replace('\r', "\n")
        ),
        4 => {
            let encoded = base64::engine::general_purpose::STANDARD.encode(input);
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(input.trim())
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .unwrap_or_else(|| "input is not valid UTF-8 base64".into());
            format!("encoded:\n{encoded}\n\ndecoded:\n{decoded}")
        }
        5 => serde_json::from_str::<serde_json::Value>(input)
            .map_err(|error| error.to_string())
            .and_then(|json| serde_yaml::to_string(&json).map_err(|error| error.to_string()))
            .unwrap_or_else(|error| format!("JSON error: {error}")),
        6 => serde_json::from_str::<serde_json::Value>(input)
            .map_err(|error| error.to_string())
            .and_then(|json| {
                toml::to_string_pretty(&json_to_toml_value(&json)).map_err(|error| error.to_string())
            })
            .unwrap_or_else(|error| format!("JSON/TOML error: {error}")),
        7 => match serde_json::from_str::<serde_json::Value>(input) {
            Ok(json) => {
                let mut output = String::new();
                json_xml(&json, "root", 0, &mut output);
                output
            }
            Err(error) => format!("JSON error: {error}"),
        },
        8 => format!(
            "SHA-256:\n{:x}\n\nSHA-512:\n{:x}",
            Sha256::digest(input.as_bytes()),
            sha2::Sha512::digest(input.as_bytes())
        ),
        9 => (0..4)
            .map(|_| uuid::Uuid::new_v4().simple().to_string())
            .collect::<String>()
            .chars()
            .take(32)
            .collect(),
        10 => uuid::Uuid::new_v4().to_string(),
        11 => match url::Url::parse(input.trim()) {
            Ok(url) => format!(
                "scheme: {}\nhost: {}\nport: {}\npath: {}\nquery: {}\nfragment: {}",
                url.scheme(),
                url.host_str().unwrap_or_default(),
                url.port().map_or_else(String::new, |port| port.to_string()),
                url.path(),
                url.query().unwrap_or_default(),
                url.fragment().unwrap_or_default()
            ),
            Err(error) => format!("URL error: {error}"),
        },
        12 => slugify_text(input),
        13 => {
            let encoded = input
                .bytes()
                .map(|byte| {
                    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                        (byte as char).to_string()
                    } else {
                        format!("%{byte:02X}")
                    }
                })
                .collect::<String>();
            let mut decoded_bytes = Vec::new();
            let bytes = input.as_bytes();
            let mut index = 0;
            while index < bytes.len() {
                if bytes[index] == b'%' && index + 2 < bytes.len() {
                    if let Ok(value) = u8::from_str_radix(&input[index + 1..index + 3], 16) {
                        decoded_bytes.push(value);
                        index += 3;
                        continue;
                    }
                }
                decoded_bytes.push(bytes[index]);
                index += 1;
            }
            let decoded = String::from_utf8(decoded_bytes)
                .unwrap_or_else(|_| "input is not valid UTF-8 percent-encoding".into());
            format!("encoded:\n{encoded}\n\ndecoded:\n{decoded}")
        }
        14 => analyze_color(input).unwrap_or_else(|error| error),
        15 => "Lorem ipsum dolor sit amet, consectetur adipiscing elit. Integer nec odio. Praesent libero. Sed cursus ante dapibus diam.\n\nSed nisi. Nulla quis sem at nibh elementum imperdiet. Duis sagittis ipsum. Praesent mauris. Fusce nec tellus sed augue semper porta.".into(),
        _ => String::new(),
    }
}

fn fuzzy_language_match(name: &str, query: &str) -> bool {
    let mut position = 0;
    query.chars().all(|needle| {
        name.to_lowercase()[position..]
            .find(needle.to_ascii_lowercase())
            .is_some_and(|index| {
                position += index + needle.len_utf8();
                true
            })
    })
}

fn filtered_languages(query: &str) -> Vec<(&'static str, &'static str)> {
    languages::LANGUAGES
        .iter()
        .filter(|(name, _)| query.trim().is_empty() || fuzzy_language_match(name, query.trim()))
        .copied()
        .collect()
}

fn language_picker_overlay(s: &State, window_height: f32) -> Option<El> {
    if !s.language_picker_open {
        return None;
    }
    let current_language = s.selected().and_then(|snippet| {
        snippet
            .fragments
            .iter()
            .find(|fragment| s.selected_fragment == Some(fragment.id))
            .or_else(|| snippet.fragments.first())
            .map(|fragment| fragment.language.clone())
    })?;
    let matches = filtered_languages(&s.language_query.text);
    let selected_index = s.language_picker_index.min(matches.len().saturating_sub(1));
    let mut rows = col().key("language-picker-rows").w_full().gap(1.0);
    for (index, (name, value)) in matches.iter().enumerate() {
        let value = *value;
        rows = rows.child(
            row()
                .key(format!("language-option-{name}-{value}"))
                .role("option")
                .label(format!("Select language {name}"))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(3.0)
                .fill(if index == selected_index {
                    MC.hover
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.language_picker_open = false;
                    s.set_fragment_language(value);
                })
                .child(text(*name).font(type_::BODY).color(MC.text).grow(1.0))
                .child(if current_language == value {
                    text("✓").font(type_::BODY).color(MC.text)
                } else {
                    text("").font(type_::BODY)
                }),
        );
    }
    if matches.is_empty() {
        rows = rows.child(
            row()
                .key("language-picker-empty")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(text("No language found").font(type_::BODY).color(MC.muted)),
        );
    }

    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0 + 8.0;
    let height = 194.0_f32.min(window_height - 40.0).max(80.0);
    Some(
        col()
            .key("language-picker-popover")
            .role("dialog")
            .label("Select Language Mode")
            .absolute(x, (window_height - 24.0 - height - 4.0).max(4.0))
            .w(220.0)
            .h(height)
            .py(4.0)
            .px(4.0)
            .gap(4.0)
            .radius(6.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .child(
                text_input(&s.language_query, type_::BODY)
                    .key("language-search")
                    .label("Select Language Mode")
                    .placeholder("Select Language Mode", MC.faint)
                    .single_line()
                    .color(MC.text)
                    .w_full()
                    .h(32.0)
                    .px(6.0)
                    .fill(MC.hover)
                    .on_edit(|s: &mut State| &mut s.language_query)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.language_picker_index = 0)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                        let matches = filtered_languages(&s.language_query.text);
                        match ev.key {
                            Key::Down if !matches.is_empty() => {
                                s.language_picker_index =
                                    (s.language_picker_index + 1).min(matches.len() - 1);
                                true
                            }
                            Key::Up => {
                                s.language_picker_index = s.language_picker_index.saturating_sub(1);
                                true
                            }
                            Key::Enter if !matches.is_empty() => {
                                let index =
                                    s.language_picker_index.min(matches.len().saturating_sub(1));
                                let (_, value) = matches[index];
                                s.language_picker_open = false;
                                s.set_fragment_language(value);
                                true
                            }
                            Key::Escape => {
                                s.language_picker_open = false;
                                true
                            }
                            _ => false,
                        }
                    }),
            )
            .child(
                col()
                    .key("language-picker-list")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(rows),
            ),
    )
}

fn tag_suggestions_overlay(s: &State) -> Option<El> {
    if !s.tag_suggestions_open {
        return None;
    }
    let query = s.tag_edit.text.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let snippet = s.selected()?;
    let suggestions = s
        .vault
        .tags()
        .iter()
        .filter(|tag| !snippet.tags.contains(&tag.id))
        .filter(|tag| tag.name.to_lowercase().contains(&query))
        .map(|tag| (tag.id, tag.name.clone()))
        .collect::<Vec<_>>();
    if suggestions.is_empty() {
        return None;
    }

    let mut rows = col().key("tag-suggestion-rows").w_full().gap(1.0);
    for (id, name) in suggestions.iter().take(10) {
        let id = *id;
        rows = rows.child(
            row()
                .key(format!("tag-suggestion-{id}"))
                .role("option")
                .label(format!("Add tag {name}"))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(3.0)
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.add_tag_to_current(id);
                    tx.focus("snippet-tags-input", false);
                })
                .child(text(name.clone()).font(type_::BODY).color(MC.text)),
        );
    }

    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0 + 10.0;
    Some(
        col()
            .key("tag-suggestions")
            .role("listbox")
            .label("Tag suggestions")
            .absolute(x, 101.0)
            .w(320.0)
            .max_h(244.0)
            .py(4.0)
            .px(4.0)
            .radius(6.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(rows),
    )
}

fn cookie_display_fields(
    record: &scripta_core::HttpCookieRecord,
) -> (String, String, String, String, String, bool, bool) {
    let mut parts = record.cookie.split(';').map(str::trim);
    let pair = parts.next().unwrap_or_default();
    let (name, value) = pair
        .split_once('=')
        .map_or((pair, ""), |(name, value)| (name.trim(), value.trim()));
    let host = record
        .url
        .parse::<url::Url>()
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| record.url.clone());
    let mut domain = host;
    let mut path = "/".to_string();
    let mut expires = "Session".to_string();
    let mut secure = false;
    let mut http_only = false;
    for attribute in parts {
        let (key, attribute_value) = attribute
            .split_once('=')
            .map_or((attribute, ""), |(key, value)| (key.trim(), value.trim()));
        match key.to_ascii_lowercase().as_str() {
            "domain" if !attribute_value.is_empty() => {
                domain = attribute_value.trim_start_matches('.').to_string();
            }
            "path" if !attribute_value.is_empty() => path = attribute_value.to_string(),
            "expires" if !attribute_value.is_empty() => expires = attribute_value.to_string(),
            "max-age" if !attribute_value.is_empty() => {
                expires = format!("Max-Age {attribute_value}");
            }
            "secure" => secure = true,
            "httponly" => http_only = true,
            _ => {}
        }
    }
    (
        name.to_string(),
        value.to_string(),
        domain,
        path,
        expires,
        secure,
        http_only,
    )
}

fn cookie_table_header() -> El {
    row()
        .key("http-cookie-table-header")
        .w_full()
        .h(25.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .child(text("Name").font(type_::LABEL).color(MC.faint).w(108.0))
        .child(text("Value").font(type_::LABEL).color(MC.faint).w(136.0))
        .child(text("Domain").font(type_::LABEL).color(MC.faint).w(126.0))
        .child(text("Path").font(type_::LABEL).color(MC.faint).w(52.0))
        .child(text("Expires").font(type_::LABEL).color(MC.faint).w(122.0))
        .child(text("Flags").font(type_::LABEL).color(MC.faint).w(64.0))
        .child(spacer())
        .into()
}

fn http_history_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let (entry, snapshot) = s.http_history_dialog.as_ref()?;
    let request_tab = s.http_history_dialog_request_tab;
    let truncated = if request_tab {
        snapshot.request.truncated
    } else {
        snapshot.response.truncated
    };
    let active_content = &s.http_history_dialog_edit.text;
    let spans = syntax_spans(active_content, "text");

    let tab_button = |key: &'static str, label: &'static str, active: bool, value: bool| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .h(28.0)
            .px(11.0)
            .center()
            .radius(4.0)
            .fill(if active {
                MC.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(MC.hover)
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.select_http_history_dialog_tab(value);
            })
            .child(text(label).font(type_::LABEL).color(if active {
                MC.text_strong
            } else {
                MC.muted
            }))
    };

    let mut notices = col().key("http-history-dialog-notices").w_full().gap(2.0);
    notices = notices.child(
        text("Secret values are masked.")
            .font(type_::LABEL)
            .color(MC.faint),
    );
    if truncated {
        notices = notices.child(
            text("Snapshot body is truncated.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
    }
    if !request_tab && snapshot.response.body_kind == "binary" {
        notices = notices.child(
            text("Binary response body is not displayed.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
    }

    let description = format!(
        "{} {} · {}",
        entry.method,
        entry.url,
        format_date(entry.requested_at)
    );
    let metadata = format!(
        "{} · {} ms",
        entry
            .status
            .map_or_else(|| "error".into(), |status| status.to_string()),
        entry.duration_ms
    );

    let dialog = col()
        .key("http-history-dialog")
        .role("dialog")
        .label("HTTP history")
        .w(780.0)
        .h(500.0)
        .px(13.0)
        .py(11.0)
        .gap(8.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-history-dialog-title-row")
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text("History")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-history-dialog-close")
                        .role("button")
                        .label("Close history snapshot")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.http_history_dialog = None)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            text(description)
                .font(type_::BODY)
                .color(MC.muted)
                .truncate(),
        )
        .child(text(metadata).font(type_::LABEL).color(MC.faint))
        .child(
            row()
                .key("http-history-dialog-tabs")
                .w_full()
                .h(30.0)
                .gap(3.0)
                .child(tab_button(
                    "http-history-dialog-tab-request",
                    "Request",
                    request_tab,
                    true,
                ))
                .child(tab_button(
                    "http-history-dialog-tab-response",
                    "Response",
                    !request_tab,
                    false,
                )),
        )
        .child(notices)
        .child(
            text_input(&s.http_history_dialog_edit, type_::BODY.mono().lh(20.0))
                .key("http-history-dialog-viewer")
                .label("HTTP history snapshot")
                .placeholder("", MC.faint)
                .color(MC.text)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(8.0)
                .py(6.0)
                .fill(MC.editor)
                .radius(5.0)
                .read_only(true)
                .return_inserts_newline(true)
                .spans(spans)
                .rich_style(RichStyle {
                    code_bg: Color::TRANSPARENT,
                    code_block_bg: Color::TRANSPARENT,
                    ..RichStyle::default()
                })
                .code_block_style(
                    CodeBlockStyle::new()
                        .line_numbers(true)
                        .padding(0.0, 0.0)
                        .spacing(0.0)
                        .line_number_color(MC.faint)
                        .gutter_divider(Color::TRANSPARENT),
                )
                .on_edit(|s: &mut State| &mut s.http_history_dialog_edit),
        );

    Some(
        row()
            .key("http-history-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.http_history_dialog = None)
            .child(dialog),
    )
}

fn snippet_import_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let dialog = s.snippet_import_dialog.as_ref()?;
    let file_names = dialog
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut body = col().key("snippet-import-dialog-body").w_full().gap(8.0);

    let source_button = |source: SnippetImportSource, key: &'static str| {
        let selected = dialog.source == source;
        row()
            .key(key)
            .role("button")
            .label(format!("Use {} import format", source.label()))
            .focusable(true)
            .h(27.0)
            .px(10.0)
            .center()
            .radius(5.0)
            .fill(if selected { MC.accent } else { MC.hover })
            .hover(if selected { MC.accent } else { MC.border })
            .on_press(move |s: &mut State, _: &mut Tx| s.set_snippet_import_source(source))
            .child(text(source.label()).font(type_::LABEL).color(if selected {
                rgb(255, 255, 255)
            } else {
                MC.text
            }))
    };
    body = body.child(
        row()
            .key("snippet-import-sources")
            .w_full()
            .h(29.0)
            .gap(6.0)
            .child(source_button(
                SnippetImportSource::VSCode,
                "snippet-import-source-vscode",
            ))
            .child(source_button(
                SnippetImportSource::Raycast,
                "snippet-import-source-raycast",
            ))
            .child(source_button(
                SnippetImportSource::SnippetsLab,
                "snippet-import-source-snippetslab",
            ))
            .child(source_button(
                SnippetImportSource::GitHubGist,
                "snippet-import-source-gist",
            )),
    );

    body = body.child(
        row()
            .key("snippet-import-dropzone")
            .on_drop_files(|s: &mut State, files, _| s.import_snippet_dropped_files(files))
            .w_full()
            .h(58.0)
            .px(10.0)
            .center_y()
            .gap(8.0)
            .radius(5.0)
            .fill(MC.editor)
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        text("VS Code, Raycast, or SnippetsLab")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text("Choose or drop .json or .code-snippets files")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                row()
                    .key("snippet-import-choose-files")
                    .role("button")
                    .label("Choose snippet import files")
                    .focusable(true)
                    .h(28.0)
                    .px(11.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.border)
                    .on_press(|s: &mut State, tx: &mut Tx| s.import_snippet_documents(tx))
                    .child(text("Choose files").font(type_::LABEL).color(MC.text)),
            ),
    );

    body = body.child(
        col()
            .key("snippet-import-gist-section")
            .w_full()
            .gap(4.0)
            .child(text("GitHub Gist URL").font(type_::LABEL).color(MC.faint))
            .child(
                row()
                    .w_full()
                    .h(30.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text_input(&s.snippet_import_gist_edit, type_::LABEL)
                            .key("snippet-import-gist-url")
                            .label("GitHub Gist URL")
                            .placeholder("https://gist.github.com/user/gist-id", MC.faint)
                            .single_line()
                            .grow(1.0)
                            .h(27.0)
                            .px(7.0)
                            .fill(MC.editor)
                            .radius(5.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.snippet_import_gist_edit),
                    )
                    .child({
                        let enabled = !s.snippet_import_gist_edit.text.trim().is_empty();
                        row()
                            .key("snippet-import-gist-preview")
                            .role("button")
                            .label("Preview GitHub Gist import")
                            .focusable(true)
                            .h(27.0)
                            .px(10.0)
                            .center()
                            .radius(5.0)
                            .fill(if enabled { MC.hover } else { MC.editor })
                            .hover(if enabled { MC.border } else { MC.editor })
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                if enabled {
                                    s.preview_github_gist_import();
                                }
                            })
                            .child(text("Preview").font(type_::LABEL).color(if enabled {
                                MC.text
                            } else {
                                MC.faint
                            }))
                    }),
            ),
    );

    if !dialog.files.is_empty() || dialog.parsed.is_some() {
        body = body.child(
            col()
                .key("snippet-import-source-files")
                .w_full()
                .gap(2.0)
                .child(
                    text(if dialog.source == SnippetImportSource::GitHubGist {
                        format!(
                            "Source: GitHub Gist {}",
                            s.snippet_import_gist_edit.text.trim()
                        )
                    } else {
                        format!(
                            "Source files: {}",
                            if file_names.is_empty() {
                                "none".into()
                            } else {
                                file_names
                            }
                        )
                    })
                    .font(type_::BODY)
                    .color(MC.muted)
                    .truncate(),
                )
                .child(
                    text("Review the snippets before writing them into the vault.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );

        let stat = |key: &'static str, label: &'static str, value: usize| {
            col()
                .key(key)
                .grow(1.0)
                .px(9.0)
                .py(7.0)
                .gap(1.0)
                .radius(5.0)
                .fill(MC.editor)
                .child(text(label).font(type_::LABEL).color(MC.faint))
                .child(
                    text(value.to_string())
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
        };
        body = body.child(
            row()
                .key("snippet-import-summary")
                .w_full()
                .gap(7.0)
                .child(stat(
                    "snippet-import-summary-snippets",
                    "Snippets",
                    dialog.preview.snippets,
                ))
                .child(stat(
                    "snippet-import-summary-folders",
                    "Folders",
                    dialog.preview.folders.len(),
                ))
                .child(stat(
                    "snippet-import-summary-tags",
                    "Tags",
                    dialog.preview.tags.len(),
                )),
        );

        body = body.child(text("Folders").font(type_::LABEL).color(MC.text_strong));
        if dialog.preview.folders.is_empty() {
            body = body.child(
                text("Snippets will be imported into the source collection root.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, (folder, count)) in dialog.preview.folders.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("snippet-import-folder-{index}"))
                    .w_full()
                    .h(27.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.editor)
                    .child(
                        text(folder.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .truncate()
                            .grow(1.0),
                    )
                    .child(
                        text(format!("{count} snippets"))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }

        body = body.child(text("Tags").font(type_::LABEL).color(MC.text_strong));
        body = body.child(
            text(if dialog.preview.tags.is_empty() {
                "No tags will be imported.".into()
            } else {
                dialog.preview.tags.join(", ")
            })
            .key("snippet-import-tags")
            .font(type_::BODY)
            .color(MC.muted)
            .w_full(),
        );

        if !dialog.preview.warnings.is_empty() {
            body = body.child(text("Warnings").font(type_::LABEL).color(MC.text_strong));
            for (index, warning) in dialog.preview.warnings.iter().enumerate() {
                body = body.child(
                    text(format!("• {warning}"))
                        .key(format!("snippet-import-warning-{index}"))
                        .font(type_::LABEL)
                        .color(rgb(185, 120, 30))
                        .w_full(),
                );
            }
        }
    }

    let dialog_ui = col()
        .key("snippet-import-dialog")
        .role("dialog")
        .label("Import snippets")
        .w(640.0)
        .h(500.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("snippet-import-dialog-title-row")
                .w_full()
                .h(29.0)
                .center_y()
                .child(
                    text("Import")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("snippet-import-close")
                        .role("button")
                        .label("Close import preview")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("snippet-import-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .key("snippet-import-dialog-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(spacer())
                .child(
                    row()
                        .key("snippet-import-cancel")
                        .role("button")
                        .label("Cancel import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                )
                .child({
                    let importable = dialog.preview.snippets > 0;
                    row()
                        .key("snippet-import-apply")
                        .role("button")
                        .label("Apply snippet import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if importable { MC.accent } else { MC.hover })
                        .hover(if importable { MC.accent } else { MC.hover })
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if importable {
                                s.apply_snippet_import_dialog();
                            }
                        })
                        .child(text("Import").font(type_::LABEL).color(if importable {
                            rgb(255, 255, 255)
                        } else {
                            MC.faint
                        }))
                }),
        );

    Some(
        row()
            .key("snippet-import-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
            .child(dialog_ui),
    )
}

fn http_import_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let dialog = s.http_import_dialog.as_ref()?;
    let file_names = dialog
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut body = col().key("http-import-dialog-body").w_full().gap(8.0);

    body = body.child(
        row()
            .key("http-import-dropzone")
            .on_drop_files(|s: &mut State, files, _| s.import_http_dropped_files(files))
            .w_full()
            .h(58.0)
            .px(10.0)
            .center_y()
            .gap(8.0)
            .radius(5.0)
            .fill(MC.editor)
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        text("Postman, OpenAPI, or Bruno/OpenCollection")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text("Choose .json, .yaml, .yml, or .zip files")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                row()
                    .key("http-import-choose-files")
                    .role("button")
                    .label("Choose HTTP import files")
                    .focusable(true)
                    .h(28.0)
                    .px(11.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.border)
                    .on_press(|s: &mut State, tx: &mut Tx| s.import_http_documents(tx))
                    .child(text("Choose files").font(type_::LABEL).color(MC.text)),
            ),
    );

    if !dialog.files.is_empty() {
        body = body.child(
        col()
            .key("http-import-source")
            .w_full()
            .gap(2.0)
            .child(
                text(format!(
                    "Source files: {}",
                    if file_names.is_empty() {
                        "none".into()
                    } else {
                        file_names.clone()
                    }
                ))
                .font(type_::BODY)
                .color(MC.muted)
                .truncate(),
            )
            .child(
                text("Review the collections and environments before writing them into the vault.")
                    .font(type_::LABEL)
                    .color(MC.faint),
            ),
    );

        let total_requests = dialog
            .preview
            .collections
            .iter()
            .map(|collection| collection.requests)
            .sum::<usize>();
        let stat = |key: &'static str, label: &'static str, value: usize| {
            col()
                .key(key)
                .grow(1.0)
                .px(9.0)
                .py(7.0)
                .gap(1.0)
                .radius(5.0)
                .fill(MC.editor)
                .child(text(label).font(type_::LABEL).color(MC.faint))
                .child(
                    text(value.to_string())
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
        };
        body = body.child(
            row()
                .key("http-import-summary")
                .w_full()
                .gap(7.0)
                .child(stat(
                    "http-import-summary-collections",
                    "Collections",
                    dialog.preview.collections.len(),
                ))
                .child(stat(
                    "http-import-summary-requests",
                    "Requests",
                    total_requests,
                ))
                .child(stat(
                    "http-import-summary-environments",
                    "Environments",
                    dialog.preview.environments.len(),
                )),
        );

        body = body.child(text("Collections").font(type_::LABEL).color(MC.text_strong));
        if dialog.preview.collections.is_empty() {
            body = body.child(
                text("No collections will be imported.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, collection) in dialog.preview.collections.iter().enumerate() {
            body = body.child(
                col()
                    .key(format!("http-import-collection-{index}"))
                    .w_full()
                    .px(9.0)
                    .py(7.0)
                    .gap(4.0)
                    .radius(5.0)
                    .fill(MC.editor)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .child(
                                text(collection.name.clone())
                                    .font(type_::BODY)
                                    .color(MC.text_strong)
                                    .truncate()
                                    .grow(1.0),
                            )
                            .child(
                                text(format!(
                                    "{} folders · {} requests",
                                    collection.folders, collection.requests
                                ))
                                .font(type_::LABEL)
                                .color(MC.faint),
                            ),
                    ),
            );
        }

        body = body.child(
            text("Environments")
                .font(type_::LABEL)
                .color(MC.text_strong),
        );
        if dialog.preview.environments.is_empty() {
            body = body.child(
                text("No environments will be imported.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, environment) in dialog.preview.environments.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("http-import-environment-{index}"))
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.editor)
                    .child(
                        text(environment.name.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .truncate()
                            .grow(1.0),
                    )
                    .child(
                        text(format!("{} variables", environment.variables))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }

        if !dialog.preview.environments.is_empty() {
            body = body.child(
            text("Environment values are imported as plain text. Review secrets before sharing the vault.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
        }

        let runtime_rows = dialog
            .preview
            .collections
            .iter()
            .flat_map(|collection| {
                collection
                    .runtime
                    .iter()
                    .map(move |request| (collection.name.clone(), request))
            })
            .collect::<Vec<_>>();
        if !runtime_rows.is_empty() {
            body = body.child(
                text("Runtime review")
                    .font(type_::LABEL)
                    .color(MC.text_strong),
            );
            for (index, (collection, request)) in runtime_rows.iter().enumerate() {
                body = body.child(
                    col()
                        .key(format!("http-import-runtime-{index}"))
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .gap(1.0)
                        .radius(4.0)
                        .fill(MC.editor)
                        .child(
                            text(format!("{collection} / {}", request.name))
                                .font(type_::LABEL)
                                .color(MC.text)
                                .truncate(),
                        )
                        .child(
                            text(format!(
                                "Assertions: {} · scripts: {}",
                                request.assertions, request.scripts
                            ))
                            .font(type_::LABEL)
                            .color(if request.scripts == "blocked" {
                                rgb(185, 120, 30)
                            } else {
                                MC.faint
                            }),
                        ),
                );
            }
            body = body.child(
                text("Imported scripts stay untrusted until you explicitly trust each request.")
                    .font(type_::LABEL)
                    .color(MC.faint),
            );
        }

        if !dialog.preview.warnings.is_empty() {
            body = body.child(text("Warnings").font(type_::LABEL).color(MC.text_strong));
            for (index, warning) in dialog.preview.warnings.iter().enumerate() {
                body = body.child(
                    text(format!("• {warning}"))
                        .key(format!("http-import-warning-{index}"))
                        .font(type_::LABEL)
                        .color(rgb(185, 120, 30))
                        .w_full(),
                );
            }
        }
    }

    let dialog_ui = col()
        .key("http-import-dialog")
        .role("dialog")
        .label("Import HTTP files")
        .w(700.0)
        .h(520.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-import-dialog-title-row")
                .w_full()
                .h(29.0)
                .center_y()
                .child(
                    text("Import")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-import-close")
                        .role("button")
                        .label("Close import preview")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("http-import-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .key("http-import-dialog-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(spacer())
                .child(
                    row()
                        .key("http-import-cancel")
                        .role("button")
                        .label("Cancel import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                )
                .child({
                    let importable = !dialog.preview.collections.is_empty()
                        || !dialog.preview.environments.is_empty();
                    row()
                        .key("http-import-apply")
                        .role("button")
                        .label("Apply import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if importable { MC.accent } else { MC.hover })
                        .hover(if importable { MC.accent } else { MC.hover })
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if importable {
                                s.apply_http_import_dialog();
                            }
                        })
                        .child(text("Import").font(type_::LABEL).color(if importable {
                            rgb(255, 255, 255)
                        } else {
                            MC.faint
                        }))
                }),
        );

    Some(
        row()
            .key("http-import-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
            .child(dialog_ui),
    )
}

fn cookie_editor_input<F>(
    edit: &TextEdit,
    key: &'static str,
    label: &'static str,
    width: f32,
    on_edit: F,
) -> El
where
    F: for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static,
{
    text_input(edit, type_::LABEL)
        .key(key)
        .label(label)
        .single_line()
        .color(MC.text)
        .w(width)
        .h(25.0)
        .px(6.0)
        .fill(MC.app_bg)
        .radius(4.0)
        .on_edit(on_edit)
        .into()
}

fn http_cookie_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.http_cookie_dialog_open {
        return None;
    }
    let scope = s.root.to_string_lossy().into_owned();
    let records = scripta_core::list_http_cookie_records(&scope);
    let query = s.http_cookie_query.text.to_lowercase();
    let visible = records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            let (name, value, domain, path, _, _, _) = cookie_display_fields(record);
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || value.to_lowercase().contains(&query)
                || domain.to_lowercase().contains(&query)
                || path.to_lowercase().contains(&query)
        })
        .collect::<Vec<_>>();

    let mut rows = col().key("http-cookie-dialog-rows").w_full().gap(1.0);
    if visible.is_empty() {
        rows = rows.child(
            row()
                .key("http-cookie-dialog-empty")
                .h(52.0)
                .center()
                .child(text("No cookies").font(type_::BODY).color(MC.faint)),
        );
    }
    for (index, record) in visible {
        let (name, value, domain, path, expires, secure, http_only) = cookie_display_fields(record);
        if s.http_cookie_edit_index == Some(index) {
            rows = rows.child(
                col()
                    .key(format!("http-cookie-editor-{index}"))
                    .w_full()
                    .px(8.0)
                    .py(7.0)
                    .gap(7.0)
                    .fill(MC.selected)
                    .child(
                        row()
                            .key("http-cookie-editor-modes")
                            .w_full()
                            .h(24.0)
                            .gap(5.0)
                            .child(
                                row()
                                    .key("http-cookie-structured-mode")
                                    .role("button")
                                    .label("Structured cookie editor")
                                    .focusable(true)
                                    .h(23.0)
                                    .px(8.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if s.http_cookie_raw_mode {
                                        Color::TRANSPARENT
                                    } else {
                                        MC.hover
                                    })
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.set_http_cookie_raw_mode(false)
                                    })
                                    .child(text("Structured").font(type_::LABEL).color(MC.text)),
                            )
                            .child(
                                row()
                                    .key("http-cookie-raw-mode")
                                    .role("button")
                                    .label("Raw cookie editor")
                                    .focusable(true)
                                    .h(23.0)
                                    .px(8.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if s.http_cookie_raw_mode {
                                        MC.hover
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.set_http_cookie_raw_mode(true)
                                    })
                                    .child(text("Raw").font(type_::LABEL).color(MC.text)),
                            ),
                    )
                    .child(if s.http_cookie_raw_mode {
                        text_input(&s.http_cookie_raw_edit, type_::LABEL)
                            .key("http-cookie-raw-editor")
                            .label("Raw cookie")
                            .single_line()
                            .color(MC.text)
                            .w_full()
                            .h(25.0)
                            .px(6.0)
                            .fill(MC.app_bg)
                            .radius(4.0)
                            .on_edit(|s: &mut State| &mut s.http_cookie_raw_edit)
                            .into()
                    } else {
                        col()
                            .key("http-cookie-structured-editor")
                            .w_full()
                            .gap(5.0)
                            .child(
                                row()
                                    .key("http-cookie-structured-row-main")
                                    .w_full()
                                    .gap(5.0)
                                    .child(cookie_editor_input(
                                        &s.http_cookie_name_edit,
                                        "http-cookie-name-editor",
                                        "Cookie name",
                                        112.0,
                                        |s: &mut State| &mut s.http_cookie_name_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http_cookie_value_edit,
                                        "http-cookie-value-editor",
                                        "Cookie value",
                                        150.0,
                                        |s: &mut State| &mut s.http_cookie_value_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http_cookie_domain_edit,
                                        "http-cookie-domain-editor",
                                        "Cookie domain",
                                        145.0,
                                        |s: &mut State| &mut s.http_cookie_domain_edit,
                                    )),
                            )
                            .child(
                                row()
                                    .key("http-cookie-structured-row-metadata")
                                    .w_full()
                                    .center_y()
                                    .gap(5.0)
                                    .child(cookie_editor_input(
                                        &s.http_cookie_path_edit,
                                        "http-cookie-path-editor",
                                        "Cookie path",
                                        78.0,
                                        |s: &mut State| &mut s.http_cookie_path_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http_cookie_expires_edit,
                                        "http-cookie-expires-editor",
                                        "Cookie expiry",
                                        176.0,
                                        |s: &mut State| &mut s.http_cookie_expires_edit,
                                    ))
                                    .child(
                                        row()
                                            .key("http-cookie-toggle-secure")
                                            .role("button")
                                            .label("Toggle Secure cookie flag")
                                            .focusable(true)
                                            .h(25.0)
                                            .px(8.0)
                                            .center()
                                            .radius(4.0)
                                            .fill(if s.http_cookie_secure {
                                                MC.selected
                                            } else {
                                                MC.app_bg
                                            })
                                            .hover(MC.border)
                                            .on_press(|s: &mut State, _: &mut Tx| {
                                                s.http_cookie_secure = !s.http_cookie_secure;
                                            })
                                            .child(
                                                text("Secure").font(type_::LABEL).color(MC.text),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .key("http-cookie-toggle-httponly")
                                            .role("button")
                                            .label("Toggle HttpOnly cookie flag")
                                            .focusable(true)
                                            .h(25.0)
                                            .px(8.0)
                                            .center()
                                            .radius(4.0)
                                            .fill(if s.http_cookie_http_only {
                                                MC.selected
                                            } else {
                                                MC.app_bg
                                            })
                                            .hover(MC.border)
                                            .on_press(|s: &mut State, _: &mut Tx| {
                                                s.http_cookie_http_only = !s.http_cookie_http_only;
                                            })
                                            .child(
                                                text("HttpOnly").font(type_::LABEL).color(MC.text),
                                            ),
                                    ),
                            )
                            .into()
                    })
                    .child(
                        row()
                            .key(format!("http-cookie-editor-actions-{index}"))
                            .w_full()
                            .gap(7.0)
                            .child(spacer())
                            .child(
                                row()
                                    .key("http-cookie-cancel-edit")
                                    .role("button")
                                    .label("Cancel cookie edit")
                                    .focusable(true)
                                    .h(25.0)
                                    .px(9.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(MC.hover)
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.http_cookie_edit_index = None;
                                        s.http_cookie_error = None;
                                    })
                                    .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                            )
                            .child(
                                row()
                                    .key("http-cookie-save-raw")
                                    .role("button")
                                    .label("Save raw cookie")
                                    .focusable(true)
                                    .h(25.0)
                                    .px(9.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(MC.accent)
                                    .hover(MC.accent)
                                    .on_press(|s: &mut State, _: &mut Tx| s.save_http_cookie_edit())
                                    .child(
                                        text("Save").font(type_::LABEL).color(rgb(255, 255, 255)),
                                    ),
                            ),
                    ),
            );
        } else {
            rows = rows.child(
                row()
                    .key(format!("http-cookie-row-{index}"))
                    .w_full()
                    .h(31.0)
                    .px(8.0)
                    .center_y()
                    .gap(6.0)
                    .fill(if index % 2 == 0 {
                        Color::TRANSPARENT
                    } else {
                        MC.hover.alpha(0.35)
                    })
                    .child(
                        text(name)
                            .font(type_::LABEL)
                            .color(MC.text)
                            .w(108.0)
                            .truncate(),
                    )
                    .child(
                        text(value)
                            .font(type_::LABEL)
                            .color(MC.muted)
                            .w(136.0)
                            .truncate(),
                    )
                    .child(
                        text(domain)
                            .font(type_::LABEL)
                            .color(MC.text)
                            .w(126.0)
                            .truncate(),
                    )
                    .child(
                        text(path)
                            .font(type_::LABEL)
                            .color(MC.muted)
                            .w(52.0)
                            .truncate(),
                    )
                    .child(
                        text(expires)
                            .font(type_::LABEL)
                            .color(MC.muted)
                            .w(122.0)
                            .truncate(),
                    )
                    .child(
                        text(format!(
                            "{}{}",
                            if secure { "S" } else { "" },
                            if http_only { " H" } else { "" }
                        ))
                        .font(type_::LABEL)
                        .color(MC.muted)
                        .w(64.0),
                    )
                    .child(spacer())
                    .child(
                        row()
                            .key(format!("http-cookie-edit-{index}"))
                            .role("button")
                            .label("Edit raw cookie")
                            .focusable(true)
                            .w(27.0)
                            .h(23.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.border)
                            .on_press(move |s: &mut State, _: &mut Tx| s.edit_http_cookie(index))
                            .child(text("</>").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key(format!("http-cookie-delete-{index}"))
                            .role("button")
                            .label("Delete cookie")
                            .focusable(true)
                            .w(27.0)
                            .h(23.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.border)
                            .on_press(move |s: &mut State, _: &mut Tx| s.delete_http_cookie(index))
                            .child(text("×").font(type_::LABEL).color(MC.danger)),
                    ),
            );
        }
    }

    let mut dialog = col()
        .key("http-cookie-dialog")
        .role("dialog")
        .label("Cookies")
        .w(790.0)
        .h(480.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-cookie-dialog-title-row")
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text("Cookies")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-cookie-close")
                        .role("button")
                        .label("Close cookies")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.http_cookie_dialog_open = false)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            text_input(&s.http_cookie_query, type_::BODY)
                .key("http-cookie-search")
                .label("Search cookies")
                .single_line()
                .color(MC.text)
                .w_full()
                .h(29.0)
                .px(8.0)
                .fill(MC.app_bg)
                .radius(4.0)
                .on_edit(|s: &mut State| &mut s.http_cookie_query),
        );

    if let Some(error) = &s.http_cookie_error {
        dialog = dialog.child(
            row()
                .key("http-cookie-error")
                .w_full()
                .px(8.0)
                .py(5.0)
                .radius(4.0)
                .fill(rgb(82, 42, 42))
                .child(
                    text(error.clone())
                        .font(type_::LABEL)
                        .color(rgb(235, 145, 145)),
                ),
        );
    }

    dialog = dialog
        .child(
            col()
                .key("http-cookie-table")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .border(1.0, MC.border)
                .radius(5.0)
                .child(cookie_table_header())
                .child(
                    col()
                        .key("http-cookie-table-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(rows),
                ),
        )
        .child(
            row()
                .key("http-cookie-dialog-actions")
                .w_full()
                .h(29.0)
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .key("http-cookie-add")
                        .role("button")
                        .label("Add cookie")
                        .focusable(true)
                        .h(27.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.add_http_cookie())
                        .child(text("+ Add cookie").font(type_::LABEL).color(MC.text)),
                )
                .child(spacer())
                .child(
                    row()
                        .key("http-cookie-clear")
                        .role("button")
                        .label("Clear all cookies")
                        .focusable(true)
                        .h(27.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(rgb(82, 42, 42))
                        .hover(rgb(103, 51, 51))
                        .on_press(|s: &mut State, _: &mut Tx| s.clear_http_cookie_dialog())
                        .child(
                            text("Clear all")
                                .font(type_::LABEL)
                                .color(rgb(235, 145, 145)),
                        ),
                ),
        );

    Some(
        row()
            .key("http-cookie-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.http_cookie_dialog_open = false)
            .child(dialog),
    )
}

fn command_palette_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.command_palette_open {
        return None;
    }
    let results = s.command_palette_results();
    let selected = if results.is_empty() {
        None
    } else {
        Some(s.command_palette_index.min(results.len() - 1))
    };
    let mut rows = col().key("command-palette-rows").w_full().gap(2.0);
    if results.is_empty() {
        rows = rows.child(
            row()
                .key("command-palette-empty")
                .h(54.0)
                .center()
                .child(text("No results").font(type_::BODY).color(MC.faint)),
        );
    }
    for (index, result) in results.iter().enumerate() {
        let glyph = match result.target {
            CommandPaletteTarget::Snippet(_)
            | CommandPaletteTarget::NewSnippet
            | CommandPaletteTarget::NewSnippetWithTitle(_) => "</>",
            CommandPaletteTarget::Note(_)
            | CommandPaletteTarget::NewNote
            | CommandPaletteTarget::NewNoteWithTitle(_) => "≡",
            CommandPaletteTarget::HttpRequest(_)
            | CommandPaletteTarget::NewHttpRequest
            | CommandPaletteTarget::NewHttpRequestWithTitle(_)
            | CommandPaletteTarget::NewHttpRequestWithUrl(_) => "↗",
            CommandPaletteTarget::NewHttpWebSocket => "⌁",
            CommandPaletteTarget::OpenHttpConsole => "≡",
            CommandPaletteTarget::OpenHttpTerminal => ">_",
            CommandPaletteTarget::OpenHttpCookies => "◉",
            CommandPaletteTarget::Drawing(_) | CommandPaletteTarget::NewDrawing => "✎",
            CommandPaletteTarget::Tool(_) => "▦",
            CommandPaletteTarget::Space(_) => "→",
            CommandPaletteTarget::NewHttpCollection => "▤",
            CommandPaletteTarget::ImportPostman
            | CommandPaletteTarget::ImportOpenApi
            | CommandPaletteTarget::ImportBruno
            | CommandPaletteTarget::ImportVSCodeSnippets
            | CommandPaletteTarget::ImportRaycastSnippets
            | CommandPaletteTarget::ImportSnippetsLab
            | CommandPaletteTarget::ImportGitHubGist => "⇪",
            CommandPaletteTarget::NewMathSheet => "∑",
            CommandPaletteTarget::OpenHttpSettings | CommandPaletteTarget::Preferences => "⚙",
            CommandPaletteTarget::OpenHttpEnvironments => "◎",
            CommandPaletteTarget::LayoutAllPanels
            | CommandPaletteTarget::LayoutListEditor
            | CommandPaletteTarget::LayoutEditorOnly
            | CommandPaletteTarget::ToggleCompactList => "▦",
        };
        let selected_row = selected == Some(index);
        let target = result.target.clone();
        rows = rows.child(
            row()
                .key(format!("command-palette-result-{index}"))
                .role("button")
                .label(format!("Open {}", result.title))
                .focusable(true)
                .w_full()
                .h(50.0)
                .px(10.0)
                .center_y()
                .gap(10.0)
                .radius(5.0)
                .fill(if selected_row {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.execute_command_palette_target(target.clone(), tx)
                })
                .child(
                    text(glyph)
                        .font(type_::BODY)
                        .color(if selected_row {
                            MC.text_strong
                        } else {
                            MC.muted
                        })
                        .w(24.0)
                        .center(),
                )
                .child(
                    col()
                        .key(format!("command-palette-result-copy-{index}"))
                        .grow(1.0)
                        .gap(2.0)
                        .child(
                            text(result.title.clone())
                                .font(type_::BODY)
                                .color(if selected_row {
                                    MC.text_strong
                                } else {
                                    MC.text
                                })
                                .truncate(),
                        )
                        .child(
                            text(result.subtitle.clone())
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                ),
        );
    }

    let result_rows = results.len().max(1) as f32;
    let height = (82.0 + result_rows * 52.0 + 34.0).min(540.0);
    let dialog = col()
        .key("command-palette-dialog")
        .role("dialog")
        .label("Command palette")
        .w(580.0)
        .h(height)
        .radius(8.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("command-palette-input-row")
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .gap(9.0)
                .border(1.0, MC.border)
                .child(text("⌕").font(type_::TITLE).color(MC.muted))
                .child(
                    text_input(&s.command_palette_query, type_::BODY)
                        .key("command-palette-search")
                        .label("Search or run command")
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(28.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.command_palette_query)
                        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                            let len = s.command_palette_results().len();
                            match ev.key {
                                Key::Escape => {
                                    s.close_command_palette();
                                    true
                                }
                                Key::Down if len > 0 => {
                                    s.move_command_palette_selection(1);
                                    true
                                }
                                Key::Up if len > 0 => {
                                    s.move_command_palette_selection(-1);
                                    true
                                }
                                Key::Enter if len > 0 => {
                                    let index = s.command_palette_index.min(len - 1);
                                    s.execute_command_palette_index(index, tx);
                                    true
                                }
                                _ => false,
                            }
                        }),
                ),
        )
        .child(
            col()
                .key("command-palette-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(5.0)
                .py(5.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .child(
            row()
                .key("command-palette-footer")
                .w_full()
                .h(30.0)
                .px(12.0)
                .center_y()
                .border(1.0, MC.border)
                .child(spacer())
                .child(text("Jump").font(type_::LABEL).color(MC.faint))
                .child(
                    text("↵")
                        .font(type_::LABEL)
                        .color(MC.muted)
                        .w(22.0)
                        .center(),
                ),
        );

    Some(
        row()
            .key("command-palette-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.5))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_command_palette())
            .child(dialog),
    )
}

fn confirmation_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let action = s.confirm_action.as_ref()?;
    let (title, body) = s.confirm_copy(action);
    let cancel = row()
        .key("confirm-cancel")
        .role("button")
        .label("Cancel")
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .center()
        .radius(4.0)
        .fill(MC.hover)
        .hover(MC.border)
        .on_press(|s: &mut State, _: &mut Tx| s.confirm_action = None)
        .child(text("Cancel").font(type_::BODY).color(MC.text));
    let delete = row()
        .key("confirm-delete")
        .role("button")
        .label(title.clone())
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .center()
        .radius(4.0)
        .fill(rgb(141, 48, 48))
        .hover(rgb(170, 58, 58))
        .on_press(|s: &mut State, _: &mut Tx| s.run_confirmed_action())
        .child(text("Confirm").font(type_::BODY).color(MC.text_strong));
    let dialog = col()
        .key("confirm-dialog")
        .role("dialog")
        .label(title.clone())
        .w(360.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(text(title).font(type_::TITLE).color(MC.text_strong))
        .child(text(body).font(type_::BODY).color(MC.muted))
        .child(
            row()
                .key("confirm-actions")
                .w_full()
                .gap(8.0)
                .child(spacer())
                .child(cancel)
                .child(delete),
        );
    Some(
        row()
            .key("confirm-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.confirm_action = None)
            .child(dialog),
    )
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let content = if s.active_space == Space::Notes {
        notes_space(s)
    } else if s.active_space == Space::Http {
        http_space(s)
    } else if s.active_space == Space::Math {
        math_space(s)
    } else if s.active_space == Space::Drawings {
        drawings_space(s)
    } else if s.active_space == Space::Tools {
        tools_space(s)
    } else if s.active_space == Space::Settings {
        settings_space(s)
    } else if s.active_space == Space::Code {
        let mut space = row().key("code-space").w_full().grow(1.0).min_h(0.0);
        if s.code_layout_mode == LayoutMode::AllPanels {
            space = space
                .child(sidebar(s))
                .child(resize_handle("sidebar-resize", true));
        }
        if s.code_layout_mode != LayoutMode::EditorOnly {
            space = space
                .child(snippet_list(s))
                .child(resize_handle("list-resize", false));
        }
        space.child(detail(s))
    } else {
        row()
            .key("unported-space")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(space_placeholder(s.active_space))
    };

    let frame = row()
        .key("app")
        .w_full()
        .h_full()
        .fill(MC.app_bg)
        .child(space_rail(s))
        .child(divider_vertical("rail-divider"))
        .child(content);

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let mut overlays = Vec::new();
    if let Some(suggestions) = tag_suggestions_overlay(s) {
        overlays.push(suggestions);
    }
    let (window_width, window_height) = cx.window_size();
    if let Some(picker) = language_picker_overlay(s, window_height) {
        overlays.push(picker);
    }
    if let Some(import) = snippet_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(import) = http_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(cookies) = http_cookie_dialog_overlay(s, window_width, window_height) {
        overlays.push(cookies);
    }
    if let Some(history) = http_history_dialog_overlay(s, window_width, window_height) {
        overlays.push(history);
    }
    if let Some(palette) = command_palette_overlay(s, window_width, window_height) {
        overlays.push(palette);
    }
    if let Some(confirmation) = confirmation_overlay(s, window_width, window_height) {
        overlays.push(confirmation);
    }
    if let Some(request) = &s.popup_menu {
        let _ = Menu::from_popup_menu(
            "masscode-popup-menu",
            request,
            |s: &mut State, picked, tx: &mut Tx| {
                s.popup_menu = None;
                tx.resolve_popup_menu(picked);
            },
        )
        .build(&KIT, &mut overlays);
    }
    rune_kit::root(frame, overlays)
}

fn seed_snippet(
    s: &mut State,
    name: &str,
    folder: Option<Id>,
    tag: Option<Id>,
    label: &str,
    language: &str,
    value: &str,
) -> Id {
    let snippet = s
        .vault
        .create_snippet(name, folder, tag)
        .expect("demo snippet");
    s.vault
        .create_fragment(
            snippet,
            NewFragment {
                label: label.into(),
                language: language.into(),
                value: value.into(),
            },
        )
        .expect("demo fragment");
    snippet
}

fn seed_notes_demo(s: &mut State) {
    if !s.notes.notes().is_empty() {
        return;
    }
    let development = s
        .notes
        .create_folder("Development", None)
        .expect("demo notes folder");
    s.notes
        .create_folder("Architecture", None)
        .expect("demo notes folder");
    let devops = s.notes.create_tag("devops").expect("demo notes tag");
    let reference = s.notes.create_tag("reference").expect("demo notes tag");
    let rollout = s
        .notes
        .create_note("Release Rollout Matrix", Some(development), None)
        .expect("demo note");
    let content = r#"# Release Rollout Matrix

Operational checklist for coordinating the 5.8 release across product, docs, QA, and support.

This note links directly to [[Release Readiness Review]], [[Feature Rollout Timeline]], [[QA Smoke Test Matrix]], [[Git Workflow Guide]], and [[Weekly Ops Review]].

## Rollout Owners

| Area | Owner | Status | Next check |
| --- | --- | --- | --- |
| Release branch | Anton | In progress | Confirm final docs commit and tag readiness |
| Notes editor QA | Maya | Review | Verify context menu commands and table editing |
| Demo vault | Sam | In progress | Add realistic notes that show editable tables |
| Website docs | Nina | Review | Check version labels and screenshots before deploy |
| Support copy | Alex | Todo | Prepare short notes for common upgrade questions |

## Daily Metrics

- [x] Notes storage writes plain Markdown
- [x] Task checkboxes toggle the source
- [ ] Backlinks inspector
- [ ] Graph view
"#;
    s.notes
        .update_note(
            rollout,
            NotePatch {
                description: Some(Some("Operational release checklist".into())),
                content: Some(content.into()),
                tags: Some(vec![devops, reference]),
                ..NotePatch::default()
            },
        )
        .expect("demo note content");
    for (name, body) in [
        (
            "API integration checklist",
            "# API integration checklist\n\n- [ ] Validate webhook retries\n- [ ] Document token rotation\n",
        ),
        (
            "Review onboarding checklist",
            "# Review onboarding checklist\n\n- [ ] Create first note\n- [ ] Link it to the project index\n",
        ),
        (
            "Ship notes task properties",
            "# Ship notes task properties\n\nstatus: active\n",
        ),
        (
            "QA Smoke Test Matrix",
            "# QA Smoke Test Matrix\n\nCore flows for release validation.\n",
        ),
        (
            "Feature Rollout Timeline",
            "# Feature Rollout Timeline\n\nMilestones and launch gates.\n",
        ),
        (
            "Release Readiness Review",
            "# Release Readiness Review\n\nFinal release gate and owner signoff.\n",
        ),
        (
            "Git Workflow Guide",
            "# Git Workflow Guide\n\nBranch, review, and release-tagging workflow.\n",
        ),
        (
            "Weekly Ops Review",
            "# Weekly Ops Review\n\nRecurring operational review notes.\n",
        ),
    ] {
        let id = s
            .notes
            .create_note(name, Some(development), None)
            .expect("demo note");
        s.notes
            .update_note(
                id,
                NotePatch {
                    content: Some(body.into()),
                    ..NotePatch::default()
                },
            )
            .expect("demo note body");
    }
    s.selected_note_folder = Some(development);
    s.note_library_mode = NoteLibraryMode::All;
    s.selected_note = Some(rollout);
    s.refresh_note_visible();
    s.load_note_editor();
}

fn seed_http_demo(s: &mut State) {
    if !s.http.requests().is_empty() {
        return;
    }
    let store = s
        .http
        .create_folder("E-commerce store", None)
        .expect("demo HTTP collection");
    let marketing = s
        .http
        .create_folder("Marketing site", None)
        .expect("demo HTTP collection");
    s.http
        .create_folder("Internal admin", None)
        .expect("demo HTTP collection");
    let mut variables = std::collections::BTreeMap::new();
    variables.insert(
        "baseUrl".to_string(),
        std::env::var("MASSCODE_DEMO_HTTP_BASE")
            .unwrap_or_else(|_| "https://api.masscode.io".into()),
    );
    variables.insert(
        "wsBase".to_string(),
        std::env::var("MASSCODE_DEMO_WS_BASE")
            .unwrap_or_else(|_| "wss://echo.websocket.org".into()),
    );
    s.http
        .create_environment("Demo API", variables)
        .expect("demo HTTP environment");
    for (folder, name, method, url, body, description) in [
        (
            store,
            "Products list",
            "GET",
            "{{baseUrl}}/products",
            None,
            "List storefront products with pagination and category filters.",
        ),
        (
            store,
            "Create product",
            "POST",
            "{{baseUrl}}/products",
            Some(
                r#"{
  "name": "Snippet expansion pack",
  "price": 19
}"#,
            ),
            "Create a product in the demo store.",
        ),
        (
            marketing,
            "Campaign metrics",
            "GET",
            "{{baseUrl}}/marketing/campaigns",
            None,
            "Marketing campaign metrics endpoint.",
        ),
    ] {
        let id = s
            .http
            .create_request(name, Some(folder))
            .expect("demo HTTP request");
        s.http
            .update_request(
                id,
                HttpRequestPatch {
                    method: Some(method.into()),
                    url: Some(url.into()),
                    headers: Some(vec![
                        HttpKeyValue {
                            key: "accept".into(),
                            value: "application/json".into(),
                            enabled: Some(true),
                            ..HttpKeyValue::default()
                        },
                        HttpKeyValue {
                            key: "x-demo-space".into(),
                            value: "masscode".into(),
                            enabled: Some(true),
                            ..HttpKeyValue::default()
                        },
                    ]),
                    query: Some(vec![HttpKeyValue {
                        key: "limit".into(),
                        value: "25".into(),
                        enabled: Some(true),
                        ..HttpKeyValue::default()
                    }]),
                    body_type: Some(if body.is_some() { "json" } else { "none" }.into()),
                    body: Some(body.map(str::to_string)),
                    description: Some(description.into()),
                    ..HttpRequestPatch::default()
                },
            )
            .expect("demo HTTP request patch");
        if name == "Products list" {
            s.http_selected = Some(id);
            s.load_http_editor();
        }
    }
    let socket = s
        .http
        .create_request("Store events", Some(store))
        .expect("demo websocket request");
    s.http
        .update_request(
            socket,
            HttpRequestPatch {
                protocol: Some(Some("websocket".into())),
                method: Some("GET".into()),
                url: Some("{{wsBase}}/events".into()),
                headers: Some(vec![HttpKeyValue {
                    key: "x-demo-space".into(),
                    value: "masscode".into(),
                    enabled: Some(true),
                    ..HttpKeyValue::default()
                }]),
                description: Some("Realtime store event stream.".into()),
                ..HttpRequestPatch::default()
            },
        )
        .expect("demo websocket request patch");
}

fn seed_demo(s: &mut State) {
    seed_notes_demo(s);
    seed_http_demo(s);
    if !s.vault.snippets().is_empty() {
        s.refresh_visible();
        return;
    }

    let javascript = s
        .vault
        .create_folder("JavaScript", None)
        .expect("demo folder");
    let typescript = s
        .vault
        .create_folder("TypeScript", None)
        .expect("demo folder");
    s.vault.create_folder("Python", None).expect("demo folder");
    s.vault
        .create_folder("CSS & HTML", None)
        .expect("demo folder");
    s.vault.create_folder("Go", None).expect("demo folder");
    s.vault.create_folder("Shell", None).expect("demo folder");
    s.vault
        .create_folder("Blog API", None)
        .expect("demo folder");
    let api = s.vault.create_tag("api").expect("demo tag");
    s.vault.create_tag("async").expect("demo tag");
    s.vault.create_tag("concurrency").expect("demo tag");
    s.vault.create_tag("devops").expect("demo tag");
    let pattern = s.vault.create_tag("pattern").expect("demo tag");

    seed_snippet(
        s,
        "API Response Example",
        Some(typescript),
        Some(api),
        "response",
        "typescript",
        "interface ApiResponse<T> {\n  data: T\n  status: number\n  message?: string\n}\n\nexport function ok<T>(data: T): ApiResponse<T> {\n  return { data, status: 200 }\n}",
    );
    seed_snippet(
        s,
        "Discriminated Union Helpers",
        Some(typescript),
        None,
        "helpers",
        "typescript",
        "type Result<T, E> =\n  | { ok: true; value: T }\n  | { ok: false; error: E }\n\nexport const isOk = <T, E>(result: Result<T, E>) => result.ok",
    );
    seed_snippet(
        s,
        "Retry with Exponential Backoff",
        Some(typescript),
        Some(api),
        "retry",
        "typescript",
        "export async function retry<T>(fn: () => Promise<T>, tries = 3): Promise<T> {\n  let delay = 100\n  for (let attempt = 1; attempt <= tries; attempt++) {\n    try {\n      return await fn()\n    } catch (error) {\n      if (attempt === tries) throw error\n      await new Promise(resolve => setTimeout(resolve, delay))\n      delay *= 2\n    }\n  }\n  throw new Error('unreachable')\n}",
    );
    seed_snippet(
        s,
        "Command Pattern with Undo",
        Some(typescript),
        Some(pattern),
        "command",
        "typescript",
        "interface Command {\n  execute(): void\n  undo(): void\n}\n\nclass CommandHistory {\n  private commands: Command[] = []\n\n  run(command: Command) {\n    command.execute()\n    this.commands.push(command)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Config Loader",
        Some(typescript),
        None,
        "config",
        "typescript",
        "type ConfigSchema<T> = {\n  [K in keyof T]: (value: string | undefined) => T[K]\n}\n\nexport function loadConfig<T>(schema: ConfigSchema<T>): T {\n  return Object.fromEntries(\n    Object.entries(schema).map(([key, parse]) => [key, parse(process.env[key])]),\n  ) as T\n}",
    );
    let plugin_system = seed_snippet(
        s,
        "Plugin System",
        Some(typescript),
        Some(pattern),
        "pattern",
        "typescript",
        "interface PluginContext {\n  config: Record<string, unknown>\n  hooks: HookRegistry\n  logger: Logger\n}\n\ninterface Plugin {\n  name: string\n  version: string\n  setup(ctx: PluginContext): void | Promise<void>\n  teardown?(): void | Promise<void>\n}\n\ntype HookCallback = (...args: any[]) => any | Promise<any>\n\nclass HookRegistry {\n  private hooks = new Map<string, HookCallback[]>()\n\n  register(name: string, callback: HookCallback) {\n    if (!this.hooks.has(name)) {\n      this.hooks.set(name, [])\n    }\n    this.hooks.get(name)!.push(callback)\n  }\n\n  async call<T = void>(name: string, ...args: any[]): Promise<T[]> {\n    const callbacks = this.hooks.get(name) ?? []\n    const results: T[] = []\n    for (const cb of callbacks) {\n      results.push(await cb(...args))\n    }\n    return results\n  }\n\n  async waterfall<T>(name: string, initial: T): Promise<T> {\n    let value = initial\n    for (const cb of this.hooks.get(name) ?? []) {\n      value = await cb(value)\n    }\n    return value\n  }\n}",
    );
    seed_snippet(
        s,
        "Mapped Types Utilities",
        Some(typescript),
        None,
        "types",
        "typescript",
        "type Mutable<T> = {\n  -readonly [K in keyof T]: T[K]\n}\n\ntype Nullable<T> = {\n  [K in keyof T]: T[K] | null\n}",
    );
    seed_snippet(
        s,
        "Type Guards Collection",
        Some(typescript),
        None,
        "guards",
        "typescript",
        "export const isString = (value: unknown): value is string => typeof value === 'string'\nexport const isNumber = (value: unknown): value is number => typeof value === 'number'\nexport const isRecord = (value: unknown): value is Record<string, unknown> =>\n  typeof value === 'object' && value !== null && !Array.isArray(value)",
    );
    seed_snippet(
        s,
        "Middleware Pipeline",
        Some(typescript),
        Some(pattern),
        "pipeline",
        "typescript",
        "type Middleware<T> = (ctx: T, next: () => Promise<void>) => Promise<void>\n\nexport function compose<T>(middleware: Middleware<T>[]): (ctx: T) => Promise<void> {\n  return async ctx => {\n    const dispatch = async (index: number): Promise<void> => {\n      if (index >= middleware.length) return\n      await middleware[index](ctx, () => dispatch(index + 1))\n    }\n    await dispatch(0)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Router",
        Some(typescript),
        None,
        "router",
        "typescript",
        "type Route<Path extends string, Params> = {\n  path: Path\n  parse: (input: string) => Params | null\n}\n\nexport function route<Path extends string, Params>(route: Route<Path, Params>) {\n  return route\n}",
    );
    seed_snippet(
        s,
        "Observable Store",
        Some(typescript),
        Some(pattern),
        "store",
        "typescript",
        "type Listener<T> = (value: T) => void\n\nexport class Store<T> {\n  private listeners = new Set<Listener<T>>()\n\n  constructor(private value: T) {}\n\n  subscribe(listener: Listener<T>) {\n    this.listeners.add(listener)\n    return () => this.listeners.delete(listener)\n  }\n}",
    );
    seed_snippet(
        s,
        "Async Queue",
        Some(typescript),
        Some(api),
        "queue",
        "typescript",
        "export class AsyncQueue<T> {\n  private queue: T[] = []\n  private waiting: Array<(value: T) => void> = []\n\n  push(value: T) {\n    const resolve = this.waiting.shift()\n    if (resolve) resolve(value)\n    else this.queue.push(value)\n  }\n}",
    );
    seed_snippet(
        s,
        "Branded Types",
        Some(typescript),
        None,
        "brand",
        "typescript",
        "declare const brand: unique symbol\n\ntype Brand<T, Name extends string> = T & { readonly [brand]: Name }\n\ntype UserId = Brand<string, 'UserId'>\ntype Email = Brand<string, 'Email'>",
    );
    seed_snippet(
        s,
        "Debounce Search Input",
        Some(javascript),
        None,
        "debounce",
        "javascript",
        "function debounce(fn, delay) {\n  let timer\n  return (...args) => {\n    clearTimeout(timer)\n    timer = setTimeout(() => fn(...args), delay)\n  }\n}",
    );

    let demo_time = |day: u32| {
        NaiveDate::from_ymd_opt(2026, 3, day)
            .and_then(|date| date.and_hms_opt(12, 0, 0))
            .expect("demo date")
            .and_utc()
            .timestamp_millis() as u64
    };
    for (name, day) in [
        ("API Response Example", 28),
        ("Discriminated Union Helpers", 27),
        ("Retry with Exponential Backoff", 25),
        ("Command Pattern with Undo", 23),
        ("Type-Safe Config Loader", 22),
        ("Plugin System", 20),
        ("Mapped Types Utilities", 19),
        ("Type Guards Collection", 17),
        ("Middleware Pipeline", 16),
        ("Type-Safe Router", 14),
        ("Observable Store", 13),
        ("Async Queue", 11),
        ("Branded Types", 10),
    ] {
        let id = s
            .vault
            .snippets()
            .iter()
            .find(|snippet| snippet.name == name)
            .expect("demo snippet")
            .id;
        let timestamp = demo_time(day);
        s.vault
            .set_snippet_times(id, timestamp, timestamp)
            .expect("demo timestamp");
    }

    s.selected_folder = Some(typescript);
    s.selected_tag = None;
    s.refresh_visible();
    s.selected_snippet = Some(plugin_system);
    s.load_editor_from_selection();
    s.status = "Demo vault seeded".into();
}

fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.http_devtools_open && s.http_devtools_tab == 1 {
        tx.wake_at(clock + 0.1);
        if s.poll_http_terminal() {
            return true;
        }
    }
    if tasks_auto_cleanup_interval_ms(&s.preferences.preferences().tasks_auto_cleanup_completed)
        .is_some()
    {
        if s.next_task_cleanup_check == 0.0 {
            s.next_task_cleanup_check = clock;
        }
        if clock >= s.next_task_cleanup_check {
            s.next_task_cleanup_check = clock + 3600.0;
            tx.wake_at(s.next_task_cleanup_check);
            if s.run_tasks_auto_cleanup_if_due() {
                return true;
            }
        } else {
            tx.wake_at(s.next_task_cleanup_check);
        }
    } else {
        s.next_task_cleanup_check = 0.0;
    }
    if s.command_palette_open && s.command_palette_focus_pending {
        s.command_palette_focus_pending = false;
        tx.focus("command-palette-search", true);
        return true;
    }
    if s.tag_close_deadline
        .is_some_and(|deadline| clock >= deadline)
    {
        s.tag_close_deadline = None;
        s.tag_suggestions_open = false;
        return true;
    }
    if s.search_deadline.is_some_and(|deadline| clock >= deadline) {
        s.search_deadline = None;
        s.refresh_visible();
        return true;
    }
    if let Some((folder_id, deadline)) = s.folder_expand_deadline
        && clock >= deadline
    {
        s.folder_expand_deadline = None;
        if s.vault
            .folders()
            .iter()
            .any(|folder| folder.id == folder_id && folder.is_open == 0)
        {
            s.toggle_folder_open(folder_id);
        }
        return true;
    }
    if let Some(deadline) = s.note_search_deadline
        && clock >= deadline
    {
        s.note_search_deadline = None;
        s.refresh_note_visible();
        return true;
    }
    if let Some(deadline) = s.http_search_deadline
        && clock >= deadline
    {
        s.http_search_deadline = None;
        s.ensure_http_selection();
        return true;
    }
    let current_http_environment_key = format!("{:?}", s.http.active_environment_id());
    if s.http_ws_connection.is_some()
        && s.http_ws_environment_key.as_deref() != Some(current_http_environment_key.as_str())
    {
        s.close_http_websocket();
        s.http_ws_error = Some("contextChanged".into());
        s.status = "WebSocket closed: environment changed".into();
    }
    let mut websocket_events = Vec::new();
    if let Some(connection) = s.http_ws_connection.as_ref() {
        loop {
            match connection.try_recv() {
                Ok(event) => websocket_events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    websocket_events.push(scripta_core::HttpWebSocketEvent::Closed {
                        code: None,
                        reason: "connection worker stopped".into(),
                    });
                    break;
                }
            }
        }
    }
    if !websocket_events.is_empty() {
        for event in websocket_events {
            match event {
                scripta_core::HttpWebSocketEvent::Connected => {
                    s.http_ws_state = "open".into();
                    s.http_ws_error = None;
                    s.status = "WebSocket connected".into();
                }
                scripta_core::HttpWebSocketEvent::Sent {
                    body,
                    bytes,
                    time_ms,
                } => {
                    s.http_ws_messages.push(HttpWsMessageView {
                        outgoing: true,
                        body,
                        binary: false,
                        bytes,
                        truncated: false,
                        time_ms,
                    });
                }
                scripta_core::HttpWebSocketEvent::Message {
                    body,
                    binary,
                    bytes,
                    truncated,
                    time_ms,
                } => {
                    s.http_ws_messages.push(HttpWsMessageView {
                        outgoing: false,
                        body,
                        binary,
                        bytes,
                        truncated,
                        time_ms,
                    });
                }
                scripta_core::HttpWebSocketEvent::Closed { code, reason } => {
                    s.http_ws_state = "closed".into();
                    s.http_ws_close_code = code;
                    s.status = match code {
                        Some(code) if reason.is_empty() => format!("WebSocket closed ({code})"),
                        Some(code) => format!("WebSocket closed ({code}): {reason}"),
                        None if reason.is_empty() => "WebSocket closed".into(),
                        None => format!("WebSocket closed: {reason}"),
                    };
                }
                scripta_core::HttpWebSocketEvent::HandshakeError { status } => {
                    s.http_ws_state = "error".into();
                    s.http_ws_error = Some(format!("handshake ({status})"));
                    s.status = format!("WebSocket handshake failed ({status})");
                }
                scripta_core::HttpWebSocketEvent::Error(error) => {
                    s.http_ws_state = "error".into();
                    s.http_ws_error = Some(error.clone());
                    s.status = format!("WebSocket error: {error}");
                }
            }
        }
        if s.http_ws_messages.len() > 100 {
            let excess = s.http_ws_messages.len() - 100;
            s.http_ws_messages.drain(0..excess);
            s.http_ws_dropped += excess;
        }
        return true;
    }
    let received = s
        .http_response_receiver
        .as_ref()
        .and_then(|receiver| receiver.try_recv().ok());
    if let Some((id, request, (response, final_url, duration_ms), evaluation, script_runs)) =
        received
    {
        s.http_response_receiver = None;
        let secret_values = s.active_http_secret_values();
        let mut history_request = request.clone();
        let mut history_url = final_url.clone();
        State::redact_http_request_snapshot(&mut history_request, &mut history_url, &secret_values);
        history_request.url = history_url;
        let mut history_response = response.clone();
        State::redact_http_response_snapshot(&mut history_response, &secret_values);
        let error = response.error.clone();
        if let Err(history_error) = s.http.record_history(
            &history_request,
            &history_response,
            duration_ms,
            error.clone(),
        ) {
            s.status = format!("History write failed: {history_error}");
        } else if let Some(message) = error {
            s.status = format!("Request failed: {message}");
        } else {
            s.status = format!("HTTP {}", response.status.unwrap_or(0));
        }
        if http_script_runs_succeeded(&script_runs) {
            let extracted = evaluation.values.clone();
            s.http.commit_session_values(extracted);
            let mut writes = BTreeMap::new();
            for (_, execution) in &script_runs {
                writes.extend(execution.variables.clone());
            }
            s.http.commit_session_write_values(writes);
        }
        s.record_http_console_execution(&request, &response, &final_url, duration_ms, &script_runs);
        s.http_script_results = script_runs;
        if s.http_selected == Some(id) {
            if s.preferences.preferences().http_auto_switch_to_response {
                s.http_response_tab = HttpResponseTab::Response;
            }
            s.http_response_size_bytes = Some(response.body.len() as u64);
            s.http_response_duration_ms = Some(duration_ms);
            let response_body = formatted_http_response_body(&response);
            let response_lines = 1 + response_body.bytes().filter(|byte| *byte == b'\n').count();
            s.http_response_body_edit.replace_text(response_body);
            s.http_response_body_edit
                .set_blocks(vec![Block::Code; response_lines]);
            s.http_response = Some(response);
            s.http_runtime_evaluation = Some(evaluation);
        }
        return true;
    }
    let mut runner_results = Vec::new();
    let mut runner_finished = false;
    if let Some(receiver) = s.http_runner_receiver.as_ref() {
        loop {
            match receiver.try_recv() {
                Ok(result) => runner_results.push(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    runner_finished = true;
                    break;
                }
            }
        }
    }
    if !runner_results.is_empty() || runner_finished {
        let secret_values = s.active_http_secret_values();
        for result in runner_results {
            let mut history_request = result.request.clone();
            let mut history_url = result.final_url.clone();
            State::redact_http_request_snapshot(
                &mut history_request,
                &mut history_url,
                &secret_values,
            );
            history_request.url = history_url;
            let mut history_response = result.response.clone();
            State::redact_http_response_snapshot(&mut history_response, &secret_values);
            if let Err(error) = s.http.record_history(
                &history_request,
                &history_response,
                result.duration_ms,
                result.response.error.clone(),
            ) {
                s.status = format!("Runner history write failed: {error}");
            }
            s.record_http_console_execution(
                &result.request,
                &result.response,
                &result.final_url,
                result.duration_ms,
                &result.script_runs,
            );
            if http_script_runs_succeeded(&result.script_runs) {
                s.http
                    .commit_session_values(result.evaluation.values.clone());
                let mut writes = BTreeMap::new();
                for (_, execution) in &result.script_runs {
                    writes.extend(execution.variables.clone());
                }
                s.http.commit_session_write_values(writes);
            }
            s.http_runner_results.push(result);
        }
        if runner_finished {
            s.http_runner_receiver = None;
            let cancelled = s
                .http_runner_cancel
                .take()
                .is_some_and(|cancel| cancel.load(Ordering::Relaxed));
            let count = s.http_runner_results.len();
            let total = s.http_runner_total;
            let failures = s
                .http_runner_results
                .iter()
                .filter(|result| http_runner_result_failed(result))
                .count();
            s.status = if cancelled {
                format!("Collection run cancelled: {count}/{total} requests completed")
            } else if failures == 0 {
                format!("Collection run complete: {count}/{count} requests passed")
            } else {
                format!("Collection run complete: {failures}/{count} requests failed")
            };
        } else {
            s.status = format!(
                "Running collection: {}/{} requests",
                s.http_runner_results.len(),
                s.http_runner_total
            );
        }
        return true;
    }

    if s.http_collection_dirty
        && s.http_collection_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_http_collection_config();
        return true;
    }
    if s.http_dirty
        && s.http_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_http_current();
        return true;
    }
    if s.drawing_dirty
        && s.drawing_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_drawing_current();
        return true;
    }
    if s.math_dirty
        && s.math_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_math_current();
        return true;
    }
    if s.note_dirty
        && s.note_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_note_current();
        return true;
    }
    if s.dirty && s.dirty_deadline.is_none() && s.save_retry_attempts > 0 {
        let exponent = s.save_retry_attempts.saturating_sub(1).min(5);
        let delay = 2.0 * 2.0_f32.powi(exponent as i32) as f64;
        let deadline = clock + delay.min(60.0);
        s.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
        return false;
    }
    if s.dirty && s.dirty_deadline.is_some_and(|deadline| clock >= deadline) {
        s.save_current();
        return true;
    }
    false
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.command_palette_open {
        let len = s.command_palette_results().len();
        match ev.key {
            Key::Escape => {
                s.close_command_palette();
                return true;
            }
            Key::Down if len > 0 => {
                s.move_command_palette_selection(1);
                return true;
            }
            Key::Up if len > 0 => {
                s.move_command_palette_selection(-1);
                return true;
            }
            Key::Enter if len > 0 => {
                let index = s.command_palette_index.min(len - 1);
                s.execute_command_palette_index(index, tx);
                return true;
            }
            _ => {}
        }
    }
    if s.confirm_action.is_some() {
        match ev.key {
            Key::Escape => {
                s.confirm_action = None;
                return true;
            }
            Key::Enter => {
                s.run_confirmed_action();
                return true;
            }
            _ => return true,
        }
    }
    if s.note_link_picker_open && s.active_space == Space::Notes {
        let item_count = s
            .note_link_picker_state()
            .map_or(0, |(_, items)| items.len());
        match ev.key {
            Key::Escape => {
                s.note_link_picker_open = false;
                return true;
            }
            Key::Down if item_count > 0 => {
                s.note_link_picker_index = (s.note_link_picker_index + 1) % item_count;
                return true;
            }
            Key::Up if item_count > 0 => {
                s.note_link_picker_index = if s.note_link_picker_index == 0 {
                    item_count - 1
                } else {
                    s.note_link_picker_index - 1
                };
                return true;
            }
            Key::Enter if item_count > 0 => {
                let index = s.note_link_picker_index.min(item_count - 1);
                s.choose_note_link_picker_item(index, tx);
                return true;
            }
            _ => {}
        }
    }
    if s.note_presentation_open && s.active_space == Space::Notes {
        match ev.key {
            Key::Left => {
                s.presentation_step(-1);
                return true;
            }
            Key::Right => {
                s.presentation_step(1);
                return true;
            }
            Key::Escape => {
                s.note_presentation_open = false;
                return true;
            }
            Key::Command('l') => {
                s.note_presentation_laser = !s.note_presentation_laser;
                return true;
            }
            _ => {}
        }
    }
    match ev.key {
        Key::Command('k') => {
            s.open_command_palette(tx);
            true
        }
        Key::Command('f') => {
            if ev.mods.shift {
                tx.focus("search", true);
            } else {
                s.open_content_search(tx);
            }
            true
        }
        Key::Command('s') => {
            s.save_current();
            true
        }
        Key::Command('n') => {
            if s.active_space == Space::Notes {
                s.new_note();
                tx.focus("note-title", true);
            } else {
                s.new_snippet();
                tx.focus("snippet-name", true);
            }
            true
        }
        Key::Command('t') if s.active_space == Space::Notes => {
            s.new_task();
            tx.focus("note-title", true);
            true
        }
        Key::Command('r') => {
            s.reload();
            true
        }
        Key::Command('b') => {
            s.toggle_primary_sidebar();
            true
        }
        Key::Delete => {
            s.toggle_trash();
            true
        }
        _ => false,
    }
}

fn close_request(s: &mut State, _: &mut Tx) -> rune::CloseResponse {
    if s.dirty {
        s.save_current();
    }
    if s.dirty {
        rune::CloseResponse::Defer
    } else {
        rune::CloseResponse::Close
    }
}

fn setup(s: &mut State, waker: rune::Waker) {
    *REMOTE_IMAGE_WAKER.lock().expect("remote image waker") = Some(waker.clone());
    s.image_cache = Some(Arc::new(rune::ImageCache::new(waker)));
}

fn quit_request(s: &mut State, _: &mut Tx) -> rune::QuitResponse {
    if s.dirty {
        s.save_current();
    }
    if s.dirty {
        rune::QuitResponse::Defer
    } else {
        rune::QuitResponse::Quit
    }
}

fn main() {
    rune::set_app_id(APP_ID);
    rune::App::new(AppSpec::<State> {
        scenes: &[("demo", seed_demo)],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Scripta", (1180.0, 760.0), State::open, view)
    })
    .on_popup_menu(|s: &mut State, request, _: &mut Tx| {
        s.popup_menu = Some(request);
    })
    .on_close_request(close_request)
    .on_quit_request(quit_request)
    .run();
}
