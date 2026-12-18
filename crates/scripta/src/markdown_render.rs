//! Markdown and note-content rendering: editor span styling, live-preview
//! block projection, table/image/mermaid widgets, remote and embedded image
//! resolution, and folder/icon visuals. Extracted from main.rs as the second
//! vertical decomposition unit — these are pure rendering functions over
//! content and caches, not interactive state machines.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use rune::{col, el, icon, text, Color, El, Span};
use rune::tok::type_;
use std::io::Read as _;
use rune_kit::{Kit, Markdown};
use scripta_core::{find_internal_links, split_internal_link_target, Id};

use crate::{color_hex, folder_icon_catalog, icons, MC};
use std::path::PathBuf;

static IMAGE_PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"!\[([^\]\n]*)\]\(([^)\s]+)(?:\s+[^)]*)?\)").expect("Markdown image regex")
});


pub(crate) fn internal_link_pill_spans(content: &str, caret: usize) -> Vec<Span> {
    let accent = MC.accent;
    let chip_bg = accent.alpha(0.26);
    let mut spans = Vec::new();
    let mut offset = 0usize;
    let mut in_fence = false;
    for raw_line in content.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let start = offset;
        let line_end = start + line.len();
        let active = caret != usize::MAX && caret >= start && caret <= line_end;
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && !active {
            for link in find_internal_links(line) {
                spans.push(
                    Span::new(start + link.from, start + link.to)
                        .color(accent)
                        .bg(chip_bg, 2.0),
                );
            }
        }
        offset += raw_line.len();
    }
    spans
}

pub(crate) fn markdown_editor_spans(content: &str, font_size: f32) -> Vec<Span> {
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
                        .color(MC.muted),
                );
            }
            for marker in ["- [ ]", "- [x]", "- [X]", "- ", "* ", "+ "] {
                if trimmed.starts_with(marker) {
                    spans.push(
                        Span::new(start + indent, start + indent + marker.len())
                            .color(MC.muted),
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

pub(crate) fn markdown_editor_span_styles(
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

pub(crate) fn markdown_live_line_active(content: &str, caret: usize, offset: usize) -> bool {
    caret != usize::MAX
        && markdown_line_bounds(content, caret) == markdown_line_bounds(content, offset)
}

pub(crate) fn markdown_task_marker_at(content: &str, offset: usize) -> Option<(usize, bool)> {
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

pub(crate) fn markdown_external_url_at(content: &str, offset: usize) -> Option<String> {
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
pub(crate) enum MarkdownLiveBlockKind {
    Table,
    Mermaid,
    Image { target: String, alt: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MarkdownLiveBlock {
    pub(crate) range: std::ops::Range<usize>,
    pub(crate) anchor: usize,
    pub(crate) source: String,
    pub(crate) kind: MarkdownLiveBlockKind,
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

pub(crate) fn percent_decode_path(input: &str) -> String {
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
        let images = scripta_core::parse_drawing_images(&content);
        let svg = scripta_core::drawing_strokes_svg(&strokes, &images);
        let image = cache.svg(svg.into_bytes(), width, 1.0);
        if entries.len() >= 64 {
            entries.clear();
        }
        entries.insert(key, (modified, image.clone()));
        Some(image)
    })
}

/// Decode a drawing image's data URL into pixels, memoized by file id and display width so
/// the canvas does not re-decode every frame.
pub(crate) fn drawing_image_pixels(
    cache: &Option<Arc<rune::ImageCache>>,
    image: &scripta_core::DrawingImage,
    display_width: f32,
) -> Option<rune::Pixels> {
    use base64::Engine as _;

    let cache = cache.as_ref()?;
    let bytes = image
        .data_url
        .split_once(",")
        .map(|(_, payload)| payload)
        .and_then(|payload| {
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .ok()
        })?;
    thread_local! {
        static CACHE: RefCell<BTreeMap<String, rune::Pixels>> = RefCell::new(BTreeMap::new());
    }
    let key = format!(
        "{}
{display_width:.1}",
        image.file_id
    );
    CACHE.with(|entries| {
        let mut entries = entries.borrow_mut();
        if let Some(pixels) = entries.get(&key) {
            return Some(pixels.clone());
        }
        let decoded = cache.load_mime(bytes, &image.mime, display_width.max(24.0), 1.0);
        if decoded.error().is_some() || decoded.is_not_found() {
            return None;
        }
        let pixels = decoded.pixels().clone();
        if entries.len() >= 64 {
            entries.clear();
        }
        entries.insert(key, pixels.clone());
        Some(pixels)
    })
}

pub(crate) fn write_notes_asset_png(notes_root: &std::path::Path, png: &[u8]) -> Result<String, String> {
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
pub(crate) static REMOTE_IMAGE_WAKER: LazyLock<Mutex<Option<rune::Waker>>> =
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

/// Resolve a folder's icon value to pixels for the sidebar row. Emoji values
/// render as text by the caller; catalog references fall back to the generic
/// folder glyph until the material/lucide catalogs are embedded; custom
/// values load the content-addressed `.icon.png` from the folder directory,
/// cached by the content hash embedded in the value itself.

/// Render any massCode folder icon value: `emoji:` as text, `custom:` as the
/// stored raster image, `material:` and bare legacy names as embedded catalog
/// SVGs, with `lucide:` and unknown values falling back to the generic glyph.
pub(crate) fn folder_icon_el(
    cache: Option<&Arc<rune::ImageCache>>,
    folder_dir: &std::path::Path,
    icon_value: Option<&str>,
    size: f32,
    fallback_color: Color,
) -> El {
    let Some(value) = icon_value.filter(|value| !value.is_empty()) else {
        return icon(&icons::FOLDER, size).color(fallback_color).into();
    };
    if let Some(emoji) = value.strip_prefix("emoji:") {
        return text(emoji.to_string()).font(type_::BODY).into();
    }
    if value.starts_with("custom:")
        && let Some(cache) = cache
        && let Some(pixels) = custom_folder_icon_pixels(cache, folder_dir, value, size)
    {
        return el()
            .size(size, size)
            .radius(3.0)
            .clip_rounded(3.0)
            .pixels_fit(&pixels, rune::SurfaceFit::Fit)
            .into();
    }
    let material_name = value.strip_prefix("material:").or(if !value.contains(':') {
        Some(value)
    } else {
        None
    });
    if let Some(name) = material_name
        && let Some(cache) = cache
        && let Some(svg) = folder_icon_catalog::material_icon_svg(name)
    {
        let image = cache.svg(svg.to_vec(), size * 2.0, 1.0);
        if image.error().is_none() && !image.is_not_found() {
            return el()
                .size(size, size)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                .into();
        }
    }
    if let Some(name) = value.strip_prefix("lucide:")
        && let Some(cache) = cache
        && let Some(svg) = folder_icon_catalog::lucide_icon_svg(name)
    {
        // lucide icons stroke currentColor; tint to the row's icon color like upstream
        let tinted =
            String::from_utf8_lossy(svg).replace("currentColor", &color_hex(fallback_color));
        let image = cache.svg(tinted.into_bytes(), size * 2.0, 1.0);
        if image.error().is_none() && !image.is_not_found() {
            return el()
                .size(size, size)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                .into();
        }
    }
    icon(&icons::FOLDER, size).color(fallback_color).into()
}

/// massCode's unicode emoji catalog (unicode-emoji v2.8.0 data, exact upstream
/// set) with upstream's category mapping and keyword format.
pub(crate) mod emoji_catalog {
    use serde::Deserialize;
    use std::sync::OnceLock;

    #[derive(Deserialize)]
    struct RawEmoji {
        e: String,
        c: String,
        d: String,
        k: String,
    }

    pub struct EmojiEntry {
        pub emoji: String,
        pub category: &'static str,
        pub keywords: String,
    }

    fn map_category(raw: &str) -> &'static str {
        match raw {
            "face-emotion" | "person-people" => "people",
            "animals-nature" => "nature",
            "food-drink" => "food",
            "activities-events" => "activities",
            "travel-places" => "travel",
            "objects" => "objects",
            "symbols" => "symbols",
            "flags" => "flags",
            _ => "symbols",
        }
    }

    pub const EMOJI_CATEGORIES: &[&str] = &[
        "people",
        "nature",
        "food",
        "activities",
        "travel",
        "objects",
        "symbols",
        "flags",
    ];

    pub fn emojis() -> &'static [EmojiEntry] {
        static DATA: OnceLock<Vec<EmojiEntry>> = OnceLock::new();
        DATA.get_or_init(|| {
            let raw: Vec<RawEmoji> = serde_json::from_str(include_str!("../assets/emojis.json"))
                .expect("emoji catalog json");
            raw.into_iter()
                .map(|entry| EmojiEntry {
                    emoji: entry.e,
                    category: map_category(&entry.c),
                    keywords: format!("{} {}", entry.d, entry.k).to_lowercase(),
                })
                .collect()
        })
    }
}

fn custom_folder_icon_pixels(
    cache: &rune::ImageCache,
    folder_dir: &std::path::Path,
    value: &str,
    size: f32,
) -> Option<rune::Pixels> {
    let hash = value.strip_prefix("custom:")?;
    thread_local! {
        static ICONS: RefCell<BTreeMap<String, Option<rune::Pixels>>> = RefCell::new(BTreeMap::new());
    }
    let key = format!("{hash}:{size:.0}");
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some(cached) = icons.get(&key) {
            return cached.clone();
        }
        let pixels = std::fs::read(scripta_core::folder_icons::icon_path(folder_dir))
            .ok()
            .and_then(|bytes| {
                let image = cache.load_scaled(bytes, size * 2.0, 1.0);
                if image.error().is_some() || image.is_not_found() {
                    None
                } else {
                    Some(image.pixels().clone())
                }
            });
        if icons.len() >= 64 {
            icons.clear();
        }
        icons.insert(key, pixels.clone());
        pixels
    })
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

pub(crate) fn embedded_note_image_for_source(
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

pub(crate) fn markdown_live_blocks(content: &str, caret: usize) -> Vec<MarkdownLiveBlock> {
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

pub(crate) fn markdown_live_table_widget(source: &str, key: usize, width: f32) -> Option<(f32, El)> {
    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let rows = source
        .lines()
        .filter_map(markdown_table_cells)
        .filter(|cells| {
            !cells
                .iter()
                .all(|cell| cell.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
        })
        .collect::<Vec<_>>();
    let height = {
        let mut font = KIT.ty.body;
        font.line_height = KIT.text_size(22.4);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let mut natural = vec![0.0_f32; columns];
        let mut fit = vec![0.0_f32; columns];
        for row in &rows {
            for (column, cell) in row.iter().enumerate() {
                let (min, max) = rune::text::content_widths(cell, &[], font);
                fit[column] = fit[column].max(min + 20.01);
                natural[column] = natural[column].max(max + 20.01);
            }
        }
        let available = (width - 1.0).max(0.0);
        let widest: f32 = natural.iter().sum();
        let narrowest: f32 = fit.iter().sum();
        let widths = if widest <= available {
            natural.clone()
        } else if narrowest >= available || widest <= narrowest {
            fit.clone()
        } else {
            let scale = (available - narrowest) / (widest - narrowest);
            natural
                .iter()
                .zip(&fit)
                .map(|(natural, fit)| fit + (natural - fit).max(0.0) * scale)
                .collect::<Vec<_>>()
        };
        let mut height = 8.0 + 1.0 + rows.len().saturating_sub(1) as f32 * 0.5;
        for row in &rows {
            let mut row_height = 22.4_f32;
            for (column, cell) in row.iter().enumerate() {
                if cell.is_empty() {
                    continue;
                }
                let inner = (widths.get(column).copied().unwrap_or(20.0) - 20.0).max(1.0);
                row_height = row_height.max(rune::text::measure(cell, &[], font, Some(inner)).1);
            }
            height += row_height + 12.0;
        }
        height
    };
    let source_key = source.to_string();
    let width_bits = width.to_bits();
    let widget = rune::memo(
        format!("notes-live-table-{key}"),
        (source_key.clone(), width_bits),
        move || {
            col()
                .key(format!("notes-live-table-{key}"))
                .w_full()
                .py(4.0)
                .child(Markdown::new(source_key).selectable(true).build(&KIT))
        },
    );
    Some((height, widget))
}

pub(crate) fn markdown_live_image_widget(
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

pub(crate) fn markdown_live_mermaid_widget(source: &str, key: usize, width: f32) -> Option<(f32, El)> {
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

pub(crate) fn markdown_live_preview_projection(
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
