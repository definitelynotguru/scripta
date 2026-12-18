//! Scripta: a native massCode rewrite with Markdown Vault storage in Rust and a Rune desktop UI.
//! Run with `cargo run -p scripta`; headless proof: `cargo run -p scripta -- --scene demo --snap masscode.png`.

#![forbid(unsafe_code)]

mod api;
mod detached_console;
mod folder_icon_catalog;
mod picker;
use detached_console::{
    append_console_entry, append_console_entry_pending, clear_console_entries, console_entries,
    update_console_entry,
};
mod http_execution;
use http_execution::{execute_http_job, http_runner_result_failed, http_script_runs_succeeded, mcp_execute_http_scripted, HttpExecutionInput, HttpJobResult, HttpRunnerResult};
mod http_scripts;
mod icons;
mod languages;
mod lorem_words;
mod markdown_render;
mod theme;
mod semantic_actions;
mod pickers_actions;
mod vault_actions;
mod ai_actions;
mod snippets_actions;
mod drawings_actions;
mod http_actions;
mod notes_actions;
mod nav_actions;
mod menu_actions;
pub(crate) use menu_actions::*;
use menu_actions::{AiPendingEdit, AiStreamEvent, AiWriteRequest, CommunityEvent, SemanticEvent, SemanticJob, UpdateCheckResult, app_menu_items, load_ai_prompt_history, percent_decode, save_ai_prompt_history, spawn_semantic_worker, tr, vault_fingerprint};
mod poll_loop;
use poll_loop::{format_recorded_shortcut, poll, terminal_dimensions};
mod seed_data;
use seed_data::{seed_demo};
mod ai_panel_ui;
use ai_panel_ui::{ai_panel_overlay, toast_overlay};
mod overlays_ui;
use overlays_ui::{command_palette_overlay, confirmation_overlay, cookie_display_fields, drawing_export_dialog_overlay, http_cookie_dialog_overlay, http_history_dialog_overlay, http_import_dialog_overlay, icon_picker_overlay, json_node_dialog_overlay, language_picker_overlay, note_due_calendar_overlay, note_import_dialog_overlay, snippet_import_dialog_overlay, tag_suggestions_overlay};
mod tool_logic;
use tool_logic::{LoremType, format_color_fields, lorem_tool_output, parse_color_any, password_tool_output, transform_tool};
mod devtools_ui;
use devtools_ui::{math_space, tools_space};
mod settings_ui;
use settings_ui::{settings_space};
mod drawings_ui;
use drawings_ui::{drawings_space};
mod http_ui;
use http_ui::{formatted_http_response_body, http_space};
mod note_editor_ui;
use note_editor_ui::{notes_space};
mod notes_detail_ui;
use notes_detail_ui::{mindmap_svg_to_png, mindmap_svg_to_png_scaled, note_inspector, note_inspector_help_overlay, note_link_hover_content, note_link_hover_overlay, note_link_picker_overlay, note_mindmap, note_task_metadata_bar, notes_dashboard, notes_graph_view};
mod note_links;
use note_links::{NoteLinkPickerItem, decode_note_link_text, group_note_external_links, http_folder_path, internal_link_lookup_items, internal_link_markdown_replacement, note_folder_path, note_link_insert_text, note_link_items, note_link_picker_match, note_link_targets, note_link_transform, note_links_inspector_content, outgoing_internal_links, write_shared_asset};
mod notes_ui;
use notes_ui::{NoteLinkItemKind, notes_list, notes_sidebar};
mod editor_chrome;
use editor_chrome::{detail};
mod editor_render;
use editor_render::{code_image_gradient, code_image_view, code_preview_available, code_preview_view, color_hex, editor_description, editor_tags, fragment_tab};
mod syntax_highlight;
use syntax_highlight::{bracket_pair_at, line_col, syntax_spans};
mod snippet_list_ui;
use snippet_list_ui::{snippet_list};
mod sidebar;
use sidebar::{divider_horizontal, divider_vertical, drop_position_line, note_inspector_resize_handle, resize_handle, sidebar, sidebar_row, small_icon_button, space_rail};
use theme::{hsl_to_rgb, hsv_to_rgb, rgb_to_hsl_hsv, apply_community_theme, apply_community_theme_tracked, channel, mc_is_dark, rgb, scripta_config_dir, Mc, MC, APPLIED_COMMUNITY_THEME, EDITOR_TOKEN_OVERRIDE, HIGHLIGHT_GENERATION, MC_IS_DARK};
use markdown_render::{drawing_image_pixels, embedded_note_image_for_source, folder_icon_el, internal_link_pill_spans, markdown_editor_span_styles, markdown_editor_spans, markdown_external_url_at, markdown_live_blocks, markdown_live_image_widget, markdown_live_line_active, markdown_live_mermaid_widget, markdown_live_preview_projection, markdown_live_table_widget, markdown_task_marker_at, percent_decode_path, write_notes_asset_png, MarkdownLiveBlock, MarkdownLiveBlockKind, REMOTE_IMAGE_WAKER};
use markdown_render::emoji_catalog;
mod mcp;
mod typebox;

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::Read as _;
use std::io::Write as _;
use std::num::NonZeroU8;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use rune::tok::type_;
use rune::{
    AppSpec, Block, CodeBlockStyle, Color, Cursor, Cx, Drag, DragPayload, El, FileDialogOptions,
    GrowthSpec, Icon, Key, KeyEvent, MenuItem, PayloadHoverPhase, Phase, PillStyle, PopupItem,
    PopupMenu, PopupMenuRequest, RichStyle, ScrollSpec, SecretInput, Shape, Span, TextEdit,
    TextHighlight, Tx, canvas, col, el, icon, row, secret_input, spacer, text, text_input,
};
use rune_highlights::{Highlighter, Lang};
use rune_kit::{
    InputEdit, InputTransform, Kit, Markdown, MarkdownStyle, Menu, MenubarState, native_menu_bar,
};
use scripta_core::{
    ContentSortField, ContentSortOrder, FolderPatch, FragmentPatch, HttpAuth, HttpHistorySnapshot,
    HttpImportFile, HttpImportPreview, HttpKeyValue, HttpRequest, HttpRequestPatch,
    HttpResponseSnapshot, HttpRuntimeEvaluation, HttpVault, Id, InternalLinkLookupItem,
    InternalLinkMatch, InternalLinkTargetKind, MathFormatSettings, MathHighlightKind, NewFragment,
    Note, NoteBacklinkLinker, NoteImportFile, NoteImportParseResult, NoteImportPreview,
    NoteOutlineMove, NotePatch, NoteQuery, NotesGraphLayoutNode, NotesGraphViewportPadding,
    NotesVault, Snippet, SnippetImportFile, SnippetImportParseResult, SnippetImportPreview,
    SnippetImportSource, SnippetPatch, SnippetQuery, Vault, compare_math_sheets,
    create_note_outline_move, evaluate_http_runtime, evaluate_math_lines,
    execute_http_request_with_cookie_control, export_notes_folder_site_with_previews,
    find_internal_links, format_math_output, math_highlight_tokens,
    normalize_internal_link_lookup_key, notes_graph_node_radius,
    notes_graph_reset_viewport_transform, notes_graph_zoom,
    promote_bare_backlinks_after_note_create, remap_collapsed_note_headings,
    resolve_internal_link_target, rewrite_backlinks_after_folder_update,
    rewrite_backlinks_after_note_update, run_note_editor_command, run_note_table_command,
    split_internal_link_target,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const APP_ID: &str = "dev.scripta.app";
const NOTE_LINK_PREVIEW_OPEN_WAKE: rune::WakeKey = rune::WakeKey::new(0x4e4c_485f_4f50_454e);
const NOTE_LINK_PREVIEW_CLOSE_WAKE: rune::WakeKey = rune::WakeKey::new(0x4e4c_485f_434c_4f53);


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

fn note_folder_scope_ids(notes: &scripta_core::NotesSnapshot, root: Id) -> Vec<Id> {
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

fn virgil_font(base: rune::tok::TextStyle) -> rune::tok::TextStyle {
    base.family(rune::tok::Family::Named("Virgil"))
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

fn math_editor_spans(source: &str) -> Vec<Span> {
    math_highlight_tokens(source)
        .into_iter()
        .map(|token| {
            let color = match token.kind {
                MathHighlightKind::Variable => rgb(86, 211, 134),
                MathHighlightKind::Builtin => rgb(174, 132, 226),
                MathHighlightKind::Unit => rgb(222, 118, 196),
                MathHighlightKind::Keyword => rgb(128, 116, 154),
            };
            Span::new(token.start, token.end).color(color)
        })
        .collect()
}

fn format_math_total(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.10}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn notes_editor_text_style(preferences: &scripta_core::AppPreferences) -> rune::tok::TextStyle {
    let size = preferences.notes_editor_font_size.max(1.0);
    rune::tok::TextStyle::new(size, 400.0)
        .family(cached_font_family(&preferences.notes_editor_font_family))
        .lh((size * preferences.notes_editor_line_height.max(1.0)).max(size + 1.0))
}

fn code_editor_text_style(preferences: &scripta_core::AppPreferences) -> rune::tok::TextStyle {
    let size = preferences.editor_font_size.max(1.0);
    rune::tok::TextStyle::new(size, 400.0)
        .family(cached_font_family(&preferences.editor_font_family))
        .lh((size * 1.43).max(size + 1.0))
}

/// Rounded-chip spans over authored `[[internal link]]` ranges in live preview, so the
/// replacement labels read as massCode's blue link pills. The caret's own line is skipped:
/// there the raw markdown shows through, as upstream's live preview does.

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

/// upstream useNavigationHistory entries: routes capture the notes subroute,
/// entities capture the selection across spaces
#[derive(Clone, Debug, PartialEq)]
enum NavEntry {
    NotesDashboard,
    NotesGraph,
    Snippet(Id),
    Note(Id),
    HttpRequest(Id),
    HttpFolder(Id),
    Drawing(String),
}

/// latest observed y-offset of each tracked entity-list scroll viewport, fed by
/// on_scroll_offset handlers for nav-history UI-state capture
thread_local! {
    static NAV_LIST_SCROLLS: RefCell<BTreeMap<&'static str, f32>> = RefCell::new(BTreeMap::new());
}

fn track_list_scroll(key: &'static str, y: f32) {
    NAV_LIST_SCROLLS.with(|map| {
        map.borrow_mut().insert(key, y);
    });
}

fn list_scroll_y(key: &'static str) -> Option<f32> {
    NAV_LIST_SCROLLS.with(|map| map.borrow().get(key).copied())
}

fn nav_list_scroll_key(entry: &NavEntry) -> Option<&'static str> {
    match entry {
        NavEntry::Snippet(_) => Some("snippet-rows"),
        NavEntry::Note(_) => Some("note-rows"),
        _ => None,
    }
}

/// a history entry plus the list scroll position captured when it was last current,
/// mirroring upstream's per-entry navigation UI-state capture
#[derive(Clone)]
struct NavRecord {
    entry: NavEntry,
    scroll_y: Option<f32>,
}

/// upstream MAX_HISTORY_SIZE
const NAV_HISTORY_SIZE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum LibraryMode {
    /// upstream state.libraryFilter === undefined — fresh-install default:
    /// no library row active, unfiltered non-deleted set, generic placeholder
    None,
    Inbox,
    Favorites,
    All,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum NoteLibraryMode {
    /// upstream notesState.libraryFilter === undefined — fresh-install default:
    /// no library row active, the list is the unfiltered non-deleted set
    None,
    Inbox,
    Favorites,
    All,
    Trash,
    Tasks,
    Today,
    Upcoming,
    Completed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum NotesView {
    #[default]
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
    Events,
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

#[derive(Clone, Debug)]
struct NoteOutlineDrag {
    from: usize,
    content: String,
}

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

static WINDOW_SIZE_BITS: AtomicU64 = AtomicU64::new(0);

type SavedPlacementTuple = (
    (i32, i32),
    (u32, u32),
    f64,
    bool,
    bool,
    Option<((i32, i32), (u32, u32))>,
);

static LATEST_PLACEMENT: std::sync::Mutex<Option<SavedPlacementTuple>> =
    std::sync::Mutex::new(None);

fn default_vault_root() -> PathBuf {
    std::env::var_os("MASSCODE_VAULT")
        .map(PathBuf::from)
        .or_else(stored_vault_root)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| {
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("scripta")
                    .join("markdown-vault")
            })
        })
        .unwrap_or_else(|| PathBuf::from("masscode-vault"))
}

/// Upstream `storage.vaultPath`: a relocation target chosen in Settings →
/// Storage persists here and the next launch opens the vault there.
fn stored_vault_root() -> Option<PathBuf> {
    let path = std::env::var_os("HOME")
        .map(PathBuf::from)?
        .join(".config/scripta/preferences.json");
    let source = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&source).ok()?;
    let value = json.get("vaultPath")?.as_str()?;
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

fn encode_placement(p: rune::WindowPlacement) -> SavedPlacementTuple {
    (
        p.position,
        p.content_size,
        p.scale,
        p.maximized,
        p.full_screen,
        p.restore,
    )
}

fn decode_placement(s: SavedPlacementTuple) -> rune::WindowPlacement {
    rune::WindowPlacement {
        position: s.0,
        content_size: s.1,
        scale: s.2,
        maximized: s.3,
        full_screen: s.4,
        restore: s.5,
        ..rune::WindowPlacement::default()
    }
}

fn store_window_size(size: (f32, f32)) {
    let bits = ((size.0.to_bits() as u64) << 32) | size.1.to_bits() as u64;
    WINDOW_SIZE_BITS.store(bits, Ordering::Relaxed);
}

fn load_window_size() -> (f32, f32) {
    let bits = WINDOW_SIZE_BITS.load(Ordering::Relaxed);
    (
        f32::from_bits((bits >> 32) as u32),
        f32::from_bits(bits as u32),
    )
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
    window_size: Option<(f32, f32)>,
    /// upstream's windowBounds+isMaximized persistence: the full placement
    /// tuple in rune's SavedPlacement shape (position, content size, scale,
    /// maximized, full screen, restore frame)
    window_placement: Option<(
        (i32, i32),
        (u32, u32),
        f64,
        bool,
        bool,
        Option<((i32, i32), (u32, u32))>,
    )>,
    note_inspector_width: Option<f32>,
    http_devtools_height: Option<f32>,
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
    notes_view: Option<NotesView>,
    note_sort: Option<ContentSortField>,
    note_order: Option<ContentSortOrder>,
    math_sort: Option<ContentSortField>,
    math_order: Option<ContentSortOrder>,
    http_sort: Option<ContentSortField>,
    http_order: Option<ContentSortOrder>,
    drawing_sort: Option<ContentSortField>,
    drawing_order: Option<ContentSortOrder>,
    selected_http_request: Option<Id>,
    selected_http_folder: Option<Id>,
    selected_drawing: Option<String>,
    drawing_viewports: std::collections::BTreeMap<String, [f32; 3]>,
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
    DeleteMathSheet(String),
    OverwriteCommunityTheme {
        id: String,
        name: String,
        untracked: bool,
        expected_sha: String,
    },
    UninstallCommunityTheme {
        id: String,
        name: String,
        expected_sha: String,
    },
    MoveVault {
        target: PathBuf,
    },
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
    NewHttpFolder,
    OpenHttpRunner,
    OpenHttpRequestSettings,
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
    ImportObsidian,
    NewMathSheet,
    MathSortCreated,
    MathSortUpdated,
    MathSortName,
    MathSortAscending,
    MathSortDescending,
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

#[derive(Clone, Debug, Default)]
struct NoteImportDialogState {
    files: Vec<NoteImportFile>,
    parsed: Option<NoteImportParseResult>,
    preview: NoteImportPreview,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Success,
    Error,
    Warning,
    Info,
}
struct Toast {
    id: u64,
    kind: ToastKind,
    message: String,
    expires_at_ms: u64,
    /// Donation toasts are sticky (upstream's `duration: Infinity`) and carry
    /// the support body plus a Support action opening the donate page.
    body: Option<String>,
    action_label: Option<String>,
    action_url: Option<String>,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IconPickerSpace {
    Code,
    Notes,
    Http,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IconPickerTab {
    Icons,
    Emoji,
}

struct IconPickerState {
    space: IconPickerSpace,
    folder_id: Id,
    index: usize,
    tab: IconPickerTab,
}

struct GenFieldRow {
    id: usize,
    name: TextEdit,
    type_index: usize,
}

struct State {
    api_root: std::sync::Arc<std::sync::RwLock<PathBuf>>,
    root: PathBuf,
    vault_snap: Arc<scripta_core::VaultSnapshot>,
    notes_snap: Arc<scripta_core::NotesSnapshot>,
    http_snap: Arc<scripta_core::HttpSnapshot>,
    image_cache: Option<Arc<rune::ImageCache>>,
    visible: Vec<Snippet>,
    http_selected: Option<Id>,
    http_selected_folder: Option<Id>,
    http_rename_target: Option<(bool, Id)>,
    http_rename_edit: TextEdit,
    http_last_row_click: Option<(String, f64)>,
    http_folder_panel_open: bool,
    http_inspector_open: bool,
    http_inspector_query: TextEdit,
    http_collection_config_edit: TextEdit,
    http_collection_tab: usize,
    http_collection_doc_edit: TextEdit,
    http_collection_dirty: bool,
    http_collection_dirty_deadline: Option<f64>,
    http_library_mode: LibraryMode,
    http_trash_open: bool,
    http_query: TextEdit,
    drawing_query: TextEdit,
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
    http_transport_protocol_version: u8,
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
    http_bulk_edit_kind: Option<HttpTableKind>,
    http_bulk_edit: TextEdit,
    http_param_description_edits: Vec<TextEdit>,
    http_header_description_edits: Vec<TextEdit>,
    http_form_description_edits: Vec<TextEdit>,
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
    http_cancel: Option<Arc<AtomicBool>>,
    http_sse: Option<Arc<scripta_core::SseStreamState>>,
    http_sse_format_json: bool,
    http_sse_auto_scroll: bool,
    http_sse_switched: bool,
    update_receiver: Option<std::sync::mpsc::Receiver<UpdateCheckResult>>,
    semantic_sender: Option<std::sync::mpsc::Sender<SemanticJob>>,
    semantic_event_receiver: Option<std::sync::mpsc::Receiver<SemanticEvent>>,
    community_receiver: Option<std::sync::mpsc::Receiver<CommunityEvent>>,
    community_registry: Vec<scripta_core::community_themes::CommunityThemeEntry>,
    community_registry_status: String,
    community_search: TextEdit,
    community_filter: usize,
    diff_nodes: Vec<scripta_core::json_diff::DiffNode>,
    diff_expanded: BTreeMap<String, bool>,
    diff_filter_added: bool,
    diff_filter_removed: bool,
    diff_filter_modified: bool,
    diff_error: String,
    gen_fields: Vec<GenFieldRow>,
    gen_next_id: usize,
    gen_count: TextEdit,
    community_installed: Vec<(String, String, String)>,
    community_error: String,
    semantic_status: String,
    semantic_indexed: usize,
    semantic_progress_done: usize,
    semantic_progress_total: usize,
    semantic_palette_hits: Vec<(String, String, u64, String, f32, String)>,
    semantic_last_query: String,
    ai_store: Option<scripta_core::AiSettingsStore>,
    ai_provider_edit: String,
    ai_base_url_edit: TextEdit,
    ai_model_edit: TextEdit,
    ai_api_key_edit: SecretInput,
    ai_instructions_edit: TextEdit,
    ai_models: Vec<String>,
    ai_models_receiver: Option<std::sync::mpsc::Receiver<Result<Vec<String>, String>>>,
    ai_panel_open: bool,
    ai_input: TextEdit,
    ai_conversation: scripta_core::AiConversation,
    ai_stream_receiver: Option<std::sync::mpsc::Receiver<AiStreamEvent>>,
    ai_write_sender: std::sync::mpsc::Sender<AiWriteRequest>,
    ai_write_receiver: std::sync::mpsc::Receiver<AiWriteRequest>,
    ai_undo_stack: Vec<Vec<scripta_core::UndoEntry>>,
    ai_pending_edit: Option<AiPendingEdit>,
    ai_streaming: bool,
    ai_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ai_status: String,
    semantic_query_seq: u64,
    update_result: Option<UpdateCheckResult>,
    update_download_receiver:
        Option<std::sync::mpsc::Receiver<std::result::Result<String, String>>>,
    update_download_status: String,
    update_manual: bool,
    update_next_check: f64,
    sponsor_index: usize,
    cloud_next_check: f64,
    cloud_last_busy: usize,
    ai_prompt_history: scripta_core::PromptHistory,
    license_store: Option<scripta_core::LicenseStore>,
    license_input: TextEdit,
    picker_shortcut_edit: TextEdit,
    picker_shortcut_recording: bool,
    picker_shortcut_invalid: bool,
    license_feedback: Option<String>,
    http_runner_receiver: Option<std::sync::mpsc::Receiver<HttpRunnerResult>>,
    http_devtools_open: bool,
    http_devtools_tab: u8,
    http_console_selected: Option<u64>,
    me: Option<rune::AppHandle<State>>,
    http_pending_console_entry: Option<u64>,
    detached_console_open_count: u64,
    detached_console_filter: TextEdit,
    detached_console_selected: Option<u64>,
    http_console_filter: TextEdit,
    http_devtools_height: f32,
    http_dock_maximized: bool,
    http_terminal: Option<HttpTerminalSession>,
    http_terminal_input: TextEdit,
    http_cookie_dialog_open: bool,
    drawing_export_open: bool,
    drawing_export_png: bool,
    drawing_export_scale: u32,
    drawing_export_background: bool,
    toasts: Vec<Toast>,
    donations: scripta_core::donations::DonationsState,
    next_toast_id: u64,
    http_cookie_query: TextEdit,
    http_cookie_edit_index: Option<usize>,
    http_cookie_editing_cell: Option<(usize, usize)>,
    http_cookie_cell_edit: TextEdit,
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
    note_import_dialog: Option<NoteImportDialogState>,
    command_palette_open: bool,
    icon_picker: Option<IconPickerState>,
    icon_picker_query: TextEdit,
    command_palette_query: TextEdit,
    command_palette_index: usize,
    command_palette_recent: Vec<CommandPaletteTarget>,
    command_palette_usage: BTreeMap<String, u32>,
    command_palette_focus_pending: bool,
    http_runner_cancel: Option<Arc<AtomicBool>>,
    http_runner_prepared_folder: Option<Id>,
    http_runner_prepared: Vec<HttpRequest>,
    /// upstream startHttpRun context capture: the vault path and active environment
    /// id at prepare time — a run whose context drifted is refused/aborted
    http_runner_context: Option<(std::path::PathBuf, Option<Id>)>,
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
    /// upstream websocket session currency: the vault path at connect time —
    /// the socket drops when the vault moves out from under it
    http_ws_vault_root: Option<std::path::PathBuf>,
    http_dirty: bool,
    http_dirty_deadline: Option<f64>,
    http_search_deadline: Option<f64>,
    preferences: scripta_core::PreferencesStore,
    api_integration: Arc<Mutex<api::ApiIntegrationConfig>>,
    mcp_config: Arc<Mutex<mcp::McpConfig>>,
    api_bound_port: Option<u16>,
    api_error: Option<String>,
    generated_api_token: String,
    settings_section: usize,
    vault_doctor_report: Option<scripta_core::VaultDoctorReport>,
    settings_http_timeout_edit: TextEdit,
    settings_http_redirects_edit: TextEdit,
    settings_editor_font_size_edit: TextEdit,
    settings_editor_font_family_edit: TextEdit,
    settings_editor_tab_size_edit: TextEdit,
    settings_api_port_edit: TextEdit,
    settings_notes_font_size_edit: TextEdit,
    settings_notes_font_family_edit: TextEdit,
    settings_notes_code_font_family_edit: TextEdit,
    settings_notes_indent_size_edit: TextEdit,
    math: scripta_core::MathNotebook,
    math_editor: TextEdit,
    math_search_edit: TextEdit,
    math_name_edit: TextEdit,
    editing_math_sheet: Option<String>,
    math_dirty: bool,
    math_dirty_deadline: Option<f64>,
    math_total_visible: bool,
    math_sort: ContentSortField,
    math_order: ContentSortOrder,
    http_sort: ContentSortField,
    http_order: ContentSortOrder,
    drawing_sort: ContentSortField,
    drawing_order: ContentSortOrder,
    drawings: scripta_core::DrawingsVault,
    drawing_items: Vec<scripta_core::DrawingRecord>,
    drawing_selected: Option<String>,
    nav_entries: Vec<NavRecord>,
    nav_cursor: usize,
    drawing_name_edit: TextEdit,
    editing_drawing: Option<String>,
    drawing_strokes: Vec<scripta_core::DrawingStroke>,
    drawing_images: Vec<scripta_core::DrawingImage>,
    drawing_current: Vec<[f32; 2]>,
    drawing_tool: scripta_core::DrawingElementKind,
    drawing_shape_start: Option<[f32; 2]>,
    drawing_eraser: bool,
    drawing_text_input: TextEdit,
    drawing_text_position: Option<[f32; 2]>,
    drawing_selecting: bool,
    drawing_selected_stroke: Option<usize>,
    drawing_stroke_color: String,
    drawing_fill_color: String,
    drawing_selected_image: Option<usize>,
    drawing_resize_corner: Option<usize>,
    drawing_rotate_grab: Option<([f32; 2], f32, f32)>,
    drawing_editing_text_stroke: Option<usize>,
    drawing_text_edit_candidate: Option<usize>,
    drawing_move_last: Option<[f32; 2]>,
    drawing_zoom: f32,
    drawing_pan: [f32; 2],
    drawing_viewports: std::collections::BTreeMap<String, [f32; 3]>,
    drawing_viewport_dirty_deadline: Option<f64>,
    drawing_last_flushed_view: (f32, [f32; 2]),
    drawing_pan_last: Option<[f32; 2]>,
    drawing_undo: Vec<(
        Vec<scripta_core::DrawingStroke>,
        Vec<scripta_core::DrawingImage>,
    )>,
    drawing_redo: Vec<(
        Vec<scripta_core::DrawingStroke>,
        Vec<scripta_core::DrawingImage>,
    )>,
    drawing_dirty: bool,
    drawing_dirty_deadline: Option<f64>,
    tool_selected: usize,
    tool_input: TextEdit,
    tool_secret_input: TextEdit,
    tool_output: TextEdit,
    tool_password_length: TextEdit,
    tool_password_numbers: bool,
    tool_password_symbols: bool,
    tool_password_uppercase: bool,
    tool_password_lowercase: bool,
    tool_lorem_count: TextEdit,
    tool_lorem_type: usize,
    tool_unicode_decode: bool,
    tool_ascii_decode: bool,
    tool_base64_decode: bool,
    tool_url_decode: bool,
    tool_color_hex: TextEdit,
    tool_color_rgb: TextEdit,
    tool_color_hsl: TextEdit,
    tool_color_hsv: TextEdit,
    tool_color_syncing: bool,
    note_visible: Vec<Note>,
    note_query: TextEdit,
    note_editor: TextEdit,
    note_name_edit: TextEdit,
    selected_note: Option<Id>,
    selected_note_ids: Vec<Id>,
    last_selected_note_id: Option<Id>,
    selected_note_folder: Option<Id>,
    selected_note_folders: Vec<Id>,
    last_selected_note_folder: Option<Id>,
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
    notes_graph_viewport_manipulated: bool,
    notes_graph_node_positions: BTreeMap<Id, (f32, f32)>,
    notes_graph_node_drag: Option<(Id, (f32, f32), bool)>,
    notes_graph_hover: Option<Id>,
    notes_dashboard_settings_open: bool,
    settings_return_space: Space,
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
    note_link_hover_target: Option<(String, [f32; 4])>,
    note_link_hover_open_deadline: Option<f64>,
    note_link_hover_close_deadline: Option<f64>,
    note_link_hover_popup: bool,
    note_link_primary_modifier: bool,
    note_inspector_open: bool,
    note_inspector_tab: String,
    note_annotation_filter: String,
    note_properties_edit: TextEdit,
    note_tag_edit: TextEdit,
    note_tag_suggestions_open: bool,
    note_tag_suggestion_index: isize,
    note_tag_close_deadline: Option<f64>,
    note_tag_backspace_armed: bool,
    note_tag_warning_index: Option<usize>,
    note_link_occurrence_indexes: BTreeMap<String, usize>,
    note_outline_collapsed: BTreeSet<usize>,
    note_outline_content: String,
    note_link_status_filter: String,
    note_link_space_filter: String,
    note_inspector_help_open: bool,
    note_due_button_rect: Option<[f32; 4]>,
    note_due_month_rect: Option<[f32; 4]>,
    note_due_year_rect: Option<[f32; 4]>,
    note_due_calendar_open: bool,
    note_due_calendar_month: Option<NaiveDate>,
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
    restore_window_size: Option<(f32, f32)>,
    last_flushed_placement: Option<SavedPlacementTuple>,
    window_size_restored: bool,
    watch_fingerprint: u64,
    watch_next_check: f64,
    list_width: f32,
    note_inspector_width: f32,
    notes_workspace_width: f32,
    selected_folder: Option<Id>,
    selected_folders: Vec<Id>,
    last_selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_snippets: Vec<Id>,
    last_selected_snippet: Option<Id>,
    selected_fragment: Option<Id>,
    fragment_index: usize,
    editing_fragment: Option<Id>,
    popup_menu: Option<PopupMenuRequest>,
    menubar_state: MenubarState,
    confirm_action: Option<ConfirmAction>,
    tag_input_focused: bool,
    tag_suggestions_open: bool,
    tag_close_deadline: Option<f64>,
    tag_backspace_armed: bool,
    editing_folder: Option<Id>,
    payload_hover_folder: Option<Id>,
    payload_hover_folder_position: FolderDropPosition,
    payload_hover_note_folder_position: FolderDropPosition,
    payload_hover_note_folder: Option<Id>,
    folder_expand_deadline: Option<(Id, f64)>,
    show_description: bool,
    language_picker_open: bool,
    language_picker_index: usize,
    json_visualizer_open: bool,
    json_visualizer_zoom: f32,
    json_visualizer_pan: [f32; 2],
    json_visualizer_pan_start: [f32; 2],
    /// upstream parity: vue-flow starts non-interactive (`setInteractive(false)`);
    /// the lock toggle enables node dragging.
    json_visualizer_interactive: bool,
    /// user-dragged node world positions keyed by graph node index; applied over
    /// the tree layout exactly like vue-flow's freeform node positions.
    json_node_positions: std::collections::HashMap<usize, [f32; 2]>,
    json_drag_node: Option<(usize, [f32; 2], bool)>,
    json_node_dialog: Option<String>,
    json_node_dialog_edit: TextEdit,
    code_image_open: bool,
    code_preview_open: bool,
    code_preview_dark: bool,
    code_image_dark: bool,
    code_image_background: bool,
    code_image_gradient: usize,
    code_image_width: f32,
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

fn collect_note_import_dir(
    root: &std::path::Path,
    current: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(current)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_note_import_dir(root, &path, output)?;
        } else if metadata.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            output.push((relative, std::fs::read(&path)?));
        }
    }
    Ok(())
}

fn collect_note_import_path(
    path: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    if path.is_dir() {
        collect_note_import_dir(path, path, output)
    } else if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "note.md".into());
        output.push((name, std::fs::read(path)?));
        Ok(())
    } else {
        Ok(())
    }
}

fn move_note_outline_section(
    s: &mut State,
    drag: &NoteOutlineDrag,
    target: usize,
    after: bool,
    inside: bool,
    tx: &mut Tx,
) {
    if drag.content != s.note_editor.text {
        s.status = "Outline drag is stale after note edits".into();
        return;
    }
    let Some((content, anchor)) = create_note_outline_move(
        &s.note_editor.text,
        &NoteOutlineMove {
            from: drag.from,
            target,
            after,
            inside,
        },
    ) else {
        s.status = "That outline section cannot be moved there".into();
        return;
    };
    s.note_editor.replace_text_recorded(content);
    s.note_editor.set_caret(anchor);
    s.mark_note_dirty(tx);
}

impl State {
    fn open() -> Self {
        let (write_sender, write_receiver) = std::sync::mpsc::channel::<AiWriteRequest>();
        let root = default_vault_root();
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
        let api_integration = Arc::new(Mutex::new(api::ApiIntegrationConfig {
            enabled: preference_snapshot.api_integrations_enabled,
            token_hash: preference_snapshot.api_integrations_token_hash.clone(),
        }));
        let mcp_config = Arc::new(Mutex::new(mcp::McpConfig {
            enabled: preference_snapshot.api_mcp_enabled,
            allow_edits: preference_snapshot.api_mcp_allow_edits,
        }));
        let api_session_token = std::env::var("SCRIPTA_API_TOKEN")
            .ok()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty())
            .unwrap_or_else(api::generate_session_token);
        let api_port = if (1024..=65535).contains(&preference_snapshot.api_port) {
            preference_snapshot.api_port as u16
        } else {
            4321
        };
        let api_root = std::sync::Arc::new(std::sync::RwLock::new(root.clone()));
        let api_server = api::start_api_server(
            std::sync::Arc::clone(&api_root),
            api_port,
            api_session_token,
            Arc::clone(&api_integration),
            Arc::clone(&mcp_config),
        );
        let persisted = load_persisted_ui(&root);
        let palette_history = load_command_palette_history(&root);
        let mut state = Self {
            api_root,
            root,
            vault_snap: Arc::new(scripta_core::VaultSnapshot {
                folders: Vec::new(),
                snippets: Vec::new(),
                tags: Vec::new(),
            }),
            notes_snap: Arc::new(scripta_core::NotesSnapshot {
                folders: Vec::new(),
                notes: Vec::new(),
                tags: Vec::new(),
            }),
            http_snap: Arc::new(scripta_core::HttpSnapshot {
                folders: Vec::new(),
                requests: Vec::new(),
                environments: Vec::new(),
                active_environment_id: None,
                session_variables: std::collections::BTreeMap::new(),
            }),
            image_cache: None,
            visible: Vec::new(),
            http_selected: None,
            http_selected_folder: None,
            http_rename_target: None,
            http_rename_edit: TextEdit::new(""),
            http_last_row_click: None,
            http_folder_panel_open: false,
            http_inspector_open: false,
            http_inspector_query: TextEdit::new(""),
            http_collection_config_edit: TextEdit::new(""),
            http_collection_tab: 0,
            http_collection_doc_edit: TextEdit::new(""),
            http_collection_dirty: false,
            http_collection_dirty_deadline: None,
            http_library_mode: LibraryMode::All,
            http_trash_open: false,
            http_query: TextEdit::new(""),
            drawing_query: TextEdit::new(""),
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
            http_transport_protocol_version: 0,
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
            http_bulk_edit_kind: None,
            http_bulk_edit: TextEdit::new(""),
            http_param_description_edits: Vec::new(),
            http_header_description_edits: Vec::new(),
            http_form_description_edits: Vec::new(),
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
            http_cancel: None,
            http_sse: None,
            http_sse_format_json: true,
            http_sse_auto_scroll: true,
            http_sse_switched: false,
            update_receiver: None,
            semantic_sender: None,
            semantic_event_receiver: None,
            community_receiver: None,
            community_registry: Vec::new(),
            community_registry_status: String::new(),
            community_search: TextEdit::new(""),
            community_filter: 0,
            diff_nodes: Vec::new(),
            diff_expanded: BTreeMap::new(),
            diff_filter_added: false,
            diff_filter_removed: false,
            diff_filter_modified: false,
            diff_error: String::new(),
            gen_fields: vec![
                GenFieldRow {
                    id: 1,
                    name: TextEdit::new("id"),
                    type_index: 1,
                },
                GenFieldRow {
                    id: 2,
                    name: TextEdit::new("firstName"),
                    type_index: 2,
                },
                GenFieldRow {
                    id: 3,
                    name: TextEdit::new("lastName"),
                    type_index: 3,
                },
                GenFieldRow {
                    id: 4,
                    name: TextEdit::new("email"),
                    type_index: 7,
                },
            ],
            gen_next_id: 5,
            gen_count: TextEdit::new("10"),
            community_installed: Vec::new(),
            community_error: String::new(),
            ai_store: None,
            ai_provider_edit: String::new(),
            ai_base_url_edit: TextEdit::new(""),
            ai_model_edit: TextEdit::new(""),
            ai_api_key_edit: SecretInput::empty(),
            ai_instructions_edit: TextEdit::new(""),
            ai_models: Vec::new(),
            ai_models_receiver: None,
            ai_panel_open: false,
            ai_input: TextEdit::new(""),
            ai_conversation: scripta_core::AiConversation::default(),
            ai_stream_receiver: None,
            ai_write_sender: write_sender,
            ai_write_receiver: write_receiver,
            ai_undo_stack: Vec::new(),
            ai_pending_edit: None,
            ai_streaming: false,
            ai_cancel: None,
            ai_status: String::new(),
            semantic_status: "off".into(),
            semantic_indexed: 0,
            semantic_progress_done: 0,
            semantic_progress_total: 0,
            semantic_palette_hits: Vec::new(),
            semantic_last_query: String::new(),
            semantic_query_seq: 0,
            update_result: None,
            update_download_receiver: None,
            update_download_status: String::new(),
            update_manual: false,
            update_next_check: 5.0,
            sponsor_index: usize::MAX,
            cloud_next_check: 2.0,
            cloud_last_busy: 0,
            ai_prompt_history: scripta_core::PromptHistory::new(load_ai_prompt_history()),
            license_store: scripta_core::LicenseStore::open_default().ok(),
            license_input: TextEdit::default(),
            picker_shortcut_edit: TextEdit::new(
                &scripta_core::PreferencesStore::open_default()
                    .map(|store| store.preferences().global_picker_shortcut.clone())
                    .unwrap_or_else(|_| scripta_core::DEFAULT_GLOBAL_PICKER_SHORTCUT.to_string()),
            ),
            picker_shortcut_recording: false,
            picker_shortcut_invalid: false,
            license_feedback: None,
            http_runner_receiver: None,
            http_devtools_open: false,
            http_devtools_tab: 0,
            http_console_selected: None,
            me: None,
            http_pending_console_entry: None,
            detached_console_open_count: 0,
            detached_console_filter: TextEdit::new(""),
            detached_console_selected: None,
            http_console_filter: TextEdit::new(""),
            http_devtools_height: 190.0,
            http_dock_maximized: false,
            http_terminal: None,
            http_terminal_input: TextEdit::new(""),
            http_cookie_dialog_open: false,
            drawing_export_open: false,
            drawing_export_png: true,
            drawing_export_scale: 2,
            drawing_export_background: true,
            toasts: Vec::new(),
            donations: scripta_core::donations::DonationsState::load(),
            next_toast_id: 1,
            http_cookie_query: TextEdit::new(""),
            http_cookie_edit_index: None,
            http_cookie_editing_cell: None,
            http_cookie_cell_edit: TextEdit::new(""),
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
            note_import_dialog: None,
            command_palette_open: false,
            icon_picker: None,
            icon_picker_query: TextEdit::new(""),
            command_palette_query: TextEdit::new(""),
            command_palette_index: 0,
            command_palette_recent: palette_history.recent,
            command_palette_usage: palette_history.usage,
            command_palette_focus_pending: false,
            http_runner_cancel: None,
            http_runner_prepared_folder: None,
            http_runner_prepared: Vec::new(),
            http_runner_context: None,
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
            http_ws_vault_root: None,
            http_dirty: false,
            http_dirty_deadline: None,
            http_search_deadline: None,
            preferences,
            api_integration,
            mcp_config: Arc::clone(&mcp_config),
            api_bound_port: api_server.bound_port,
            api_error: api_server.error,
            generated_api_token: String::new(),
            settings_section: 0,
            vault_doctor_report: None,
            settings_http_timeout_edit: TextEdit::new(
                preference_snapshot.http_timeout_ms.to_string(),
            ),
            settings_http_redirects_edit: TextEdit::new(
                preference_snapshot.http_max_redirects.to_string(),
            ),
            settings_editor_font_size_edit: TextEdit::new(
                preference_snapshot.editor_font_size.to_string(),
            ),
            settings_editor_font_family_edit: TextEdit::new(
                preference_snapshot.editor_font_family.clone(),
            ),
            settings_editor_tab_size_edit: TextEdit::new(
                preference_snapshot.editor_tab_size.to_string(),
            ),
            settings_api_port_edit: TextEdit::new(preference_snapshot.api_port.to_string()),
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
            math_search_edit: TextEdit::new(""),
            math_name_edit: TextEdit::new(""),
            editing_math_sheet: None,
            math_dirty: false,
            math_dirty_deadline: None,
            math_total_visible: true,
            math_sort: persisted.math_sort.unwrap_or(ContentSortField::CreatedAt),
            math_order: persisted.math_order.unwrap_or(ContentSortOrder::Desc),
            http_sort: persisted.http_sort.unwrap_or(ContentSortField::CreatedAt),
            http_order: persisted.http_order.unwrap_or(ContentSortOrder::Desc),
            drawing_sort: persisted
                .drawing_sort
                .unwrap_or(ContentSortField::CreatedAt),
            drawing_order: persisted.drawing_order.unwrap_or(ContentSortOrder::Desc),
            drawings,
            drawing_items,
            drawing_selected: None,
            nav_entries: Vec::new(),
            nav_cursor: 0,
            drawing_name_edit: TextEdit::new(""),
            editing_drawing: None,
            drawing_strokes: Vec::new(),
            drawing_images: Vec::new(),
            drawing_current: Vec::new(),
            drawing_tool: scripta_core::DrawingElementKind::Freedraw,
            drawing_shape_start: None,
            drawing_eraser: false,
            drawing_text_input: TextEdit::new(""),
            drawing_text_position: None,
            drawing_selecting: false,
            drawing_selected_stroke: None,
            drawing_stroke_color: "#ececf1".into(),
            drawing_fill_color: "transparent".into(),
            drawing_selected_image: None,
            drawing_resize_corner: None,
            drawing_rotate_grab: None,
            drawing_editing_text_stroke: None,
            drawing_text_edit_candidate: None,
            drawing_move_last: None,
            drawing_zoom: 1.0,
            drawing_pan: [0.0, 0.0],
            drawing_viewports: persisted.drawing_viewports.clone(),
            drawing_viewport_dirty_deadline: None,
            drawing_last_flushed_view: (1.0, [0.0, 0.0]),
            drawing_pan_last: None,
            drawing_undo: Vec::new(),
            drawing_redo: Vec::new(),
            drawing_dirty: false,
            drawing_dirty_deadline: None,
            tool_selected: 0,
            tool_input: TextEdit::new(""),
            tool_secret_input: TextEdit::new(""),
            tool_output: TextEdit::new(""),
            tool_password_length: TextEdit::new("12"),
            tool_password_numbers: true,
            tool_password_symbols: true,
            tool_password_uppercase: true,
            tool_password_lowercase: true,
            tool_lorem_count: TextEdit::new("10"),
            tool_lorem_type: 1,
            tool_unicode_decode: false,
            tool_ascii_decode: false,
            tool_base64_decode: false,
            tool_url_decode: false,
            tool_color_hex: TextEdit::new(""),
            tool_color_rgb: TextEdit::new(""),
            tool_color_hsl: TextEdit::new(""),
            tool_color_hsv: TextEdit::new(""),
            tool_color_syncing: false,
            note_visible: Vec::new(),
            note_query: TextEdit::new(""),
            note_editor: TextEdit::new(""),
            note_name_edit: TextEdit::new(""),
            selected_note: None,
            selected_note_ids: Vec::new(),
            last_selected_note_id: None,
            selected_note_folder: None,
            selected_note_folders: Vec::new(),
            last_selected_note_folder: None,
            editing_note_folder: None,
            selected_note_tag: None,
            note_library_mode: NoteLibraryMode::None,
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
            notes_graph_viewport_manipulated: false,
            notes_graph_node_positions: BTreeMap::new(),
            notes_graph_node_drag: None,
            notes_graph_hover: None,
            notes_dashboard_settings_open: false,
            settings_return_space: Space::Code,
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
            note_link_hover_target: None,
            note_link_hover_open_deadline: None,
            note_link_hover_close_deadline: None,
            note_link_hover_popup: false,
            note_link_primary_modifier: false,
            note_inspector_open: false,
            note_inspector_tab: "links".into(),
            note_annotation_filter: "all".into(),
            note_properties_edit: TextEdit::new(""),
            note_tag_edit: TextEdit::new(""),
            note_tag_suggestions_open: false,
            note_tag_suggestion_index: -1,
            note_tag_close_deadline: None,
            note_tag_backspace_armed: false,
            note_tag_warning_index: None,
            note_link_occurrence_indexes: BTreeMap::new(),
            note_outline_collapsed: BTreeSet::new(),
            note_outline_content: String::new(),
            note_link_status_filter: "all".into(),
            note_link_space_filter: "all".into(),
            note_inspector_help_open: false,
            note_due_button_rect: None,
            note_due_month_rect: None,
            note_due_year_rect: None,
            note_due_calendar_open: false,
            note_due_calendar_month: None,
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
            library_mode: LibraryMode::None,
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
            restore_window_size: None,
            last_flushed_placement: None,
            window_size_restored: false,
            watch_fingerprint: 0,
            watch_next_check: 0.0,
            list_width: 300.0,
            note_inspector_width: 300.0,
            notes_workspace_width: 1180.0,
            selected_folder: None,
            selected_folders: Vec::new(),
            last_selected_folder: None,
            selected_tag: None,
            selected_snippet: None,
            selected_snippets: Vec::new(),
            last_selected_snippet: None,
            selected_fragment: None,
            fragment_index: persisted.fragment_index,
            editing_fragment: None,
            popup_menu: None,
            menubar_state: MenubarState::default(),
            confirm_action: None,
            tag_input_focused: false,
            tag_suggestions_open: false,
            tag_close_deadline: None,
            tag_backspace_armed: false,
            editing_folder: None,
            payload_hover_folder: None,
            payload_hover_folder_position: FolderDropPosition::Center,
            payload_hover_note_folder_position: FolderDropPosition::Center,
            payload_hover_note_folder: None,
            folder_expand_deadline: None,
            show_description: preference_snapshot.show_snippet_descriptions,
            language_picker_open: false,
            language_picker_index: 0,
            json_visualizer_open: false,
            json_visualizer_zoom: 1.0,
            json_visualizer_pan: [0.0, 0.0],
            json_visualizer_pan_start: [0.0, 0.0],
            json_visualizer_interactive: false,
            json_node_positions: std::collections::HashMap::new(),
            json_drag_node: None,
            json_node_dialog: None,
            json_node_dialog_edit: TextEdit::new(""),
            code_image_open: false,
            code_preview_open: false,
            code_preview_dark: true,
            code_image_dark: true,
            code_image_background: true,
            code_image_gradient: 0,
            code_image_width: 620.0,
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
        {
            let history_limit = state
                .preferences
                .preferences()
                .http_history_limit;
            let _ = state.service().with_http(|v| {
                v.set_history_limit(history_limit);
                Ok(())
            });
        }
        if let Some(space) = persisted.active_space {
            state.active_space = space;
        }
        if let Some(mode) = persisted.library_mode {
            state.library_mode = mode;
        }
        state.sidebar_hidden = persisted.sidebar_hidden;
        if persisted.window_placement.is_none()
            && let Some(size) = persisted.window_size
        {
            state.restore_window_size = Some(size);
        }
        state.watch_fingerprint = vault_fingerprint(&state.root);
        state.refresh_installed_themes();
        let persisted_theme = state.preferences.preferences().community_theme.clone();
        if !persisted_theme.is_empty() {
            apply_community_theme_tracked(Some(&persisted_theme));
        }
        if state.preferences.preferences().semantic_search_enabled {
            state.semantic_start();
        }
        if let Some(width) = persisted.sidebar_width {
            state.sidebar_width = width.clamp(160.0, 420.0);
        }
        if let Some(width) = persisted.list_width {
            state.list_width = width.clamp(220.0, 520.0);
        }
        if let Some(width) = persisted.note_inspector_width {
            state.note_inspector_width = width.max(240.0);
        }
        if let Some(height) = persisted.http_devtools_height {
            state.http_devtools_height = height.clamp(120.0, 480.0);
        }
        state.selected_folder = persisted
            .selected_folder
            .filter(|id| state.vault_snap.folders().iter().any(|folder| folder.id == *id));
        state.selected_folders = state.selected_folder.into_iter().collect();
        state.last_selected_folder = state.selected_folder;
        state.selected_tag = persisted
            .selected_tag
            .filter(|id| state.vault_snap.tags().iter().any(|tag| tag.id == *id));
        state.selected_snippet = persisted.selected_snippet.filter(|id| {
            state
                .vault_snap
                .snippets()
                .iter()
                .any(|snippet| snippet.id == *id)
        });
        state.selected_snippets = state.selected_snippet.into_iter().collect();
        state.last_selected_snippet = state.selected_snippet;
        if let Some(mode) = persisted.note_library_mode {
            state.note_library_mode = mode;
        }
        // upstream store.app `notes.route`: the notes rail icon restores the
        // last active notes subroute (workspace/dashboard/graph)
        if let Some(view) = persisted.notes_view {
            state.notes_view = view;
        }
        state.note_create_task = persisted.note_create_task;
        state.notes_hide_completed_tasks_in_folder = persisted.notes_hide_completed_tasks_in_folder;
        state.note_inspector_open = persisted.note_inspector_open.unwrap_or(false);
        state.note_inspector_tab = persisted
            .note_inspector_tab
            .filter(|tab| matches!(tab.as_str(), "outline" | "links" | "annotations"))
            .unwrap_or_else(|| "links".into());
        state.note_sort = persisted.note_sort.unwrap_or(ContentSortField::CreatedAt);
        state.note_order = persisted.note_order.unwrap_or(ContentSortOrder::Desc);
        state.selected_note_folder = persisted
            .selected_note_folder
            .filter(|id| state.notes_snap.folders().iter().any(|folder| folder.id == *id));
        state.selected_note_tag = persisted
            .selected_note_tag
            .filter(|id| state.notes_snap.tags().iter().any(|tag| tag.id == *id));
        state.selected_note = persisted
            .selected_note
            .filter(|id| state.notes_snap.notes().iter().any(|note| note.id == *id));
        state.selected_note_ids = state.selected_note.into_iter().collect();
        state.last_selected_note_id = state.selected_note;
        state.http_selected_folder = persisted
            .selected_http_folder
            .filter(|id| state.http_snap.folders().iter().any(|folder| folder.id == *id));
        state.http_selected = persisted.selected_http_request.filter(|id| {
            state
                .http_snap
                .requests()
                .iter()
                .any(|request| request.id == *id)
        });
        state.load_http_editor();
        state.load_http_environment_editor();
        {
            // mirror massCode's currency service: resolve fiat+crypto rates in
            // the background, publish them to the math evaluator, and wake a
            // frame so open sheets re-render with live conversions.
            let root = state.root.clone();
            std::thread::spawn(move || {
                if let Some(cache) = scripta_core::currency::resolve_currency_rates(&root) {
                    scripta_core::currency::set_active_currency_rates(cache.rates);
                    if let Some(waker) = REMOTE_IMAGE_WAKER
                        .lock()
                        .expect("remote image waker")
                        .as_ref()
                    {
                        waker();
                    }
                }
            });
        }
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
            window_size: Some(load_window_size()),
            window_placement: LATEST_PLACEMENT
                .lock()
                .ok()
                .and_then(|placement| *placement),
            note_inspector_width: Some(self.note_inspector_width),
            http_devtools_height: Some(self.http_devtools_height),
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
            notes_view: Some(self.notes_view),
            note_sort: Some(self.note_sort),
            note_order: Some(self.note_order),
            math_sort: Some(self.math_sort),
            math_order: Some(self.math_order),
            http_sort: Some(self.http_sort),
            http_order: Some(self.http_order),
            drawing_sort: Some(self.drawing_sort),
            drawing_order: Some(self.drawing_order),
            selected_http_request: self.http_selected,
            selected_http_folder: self.http_selected_folder,
            selected_drawing: self.drawing_selected.clone(),
            drawing_viewports: self.drawing_viewports.clone(),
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

    /// The canonical vault service for this root — the same instance the
    /// REST and MCP servers use. Panics mirror the vault-open behavior at
    /// startup: a vault that cannot scan is fatal everywhere.
    fn service(&self) -> Arc<scripta_core::vault_service::VaultService> {
        scripta_core::vault_service::shared_vault_service(&self.root)
            .unwrap_or_else(|error| panic!("could not open shared vault service: {error}"))
    }

    /// Service access for the snippet vault with snapshot republication:
    /// writes through the service bump the write epoch, and any read of
    /// snapshot state in the same tick must see them, so every funnelled
    /// access ends by refreshing snapshots. The refresh is an epoch check —
    /// cheap when the access did not write.
    fn svc_vault<T>(
        &mut self,
        action: impl FnOnce(&mut Vault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_vault(action);
        self.refresh_snapshots();
        result
    }

    /// See [`State::svc_vault`].
    fn svc_notes<T>(
        &mut self,
        action: impl FnOnce(&mut NotesVault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_notes(action);
        self.refresh_snapshots();
        result
    }

    /// See [`State::svc_vault`].
    fn svc_http<T>(
        &mut self,
        action: impl FnOnce(&mut scripta_core::HttpVault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_http(action);
        self.refresh_snapshots();
        result
    }

    /// Pull fresh copy-on-read snapshots. Cheap per frame: each snapshot is
    /// an Arc clone unless the service write epoch advanced since the last
    /// publication, in which case one deep clone rebuilds it.
    fn refresh_snapshots(&mut self) {
        let service = self.service();
        self.vault_snap = service.vault_snapshot();
        self.notes_snap = service.notes_snapshot();
        self.http_snap = service.http_snapshot();
    }

    fn navigate_deep_link(&mut self, url: &str, tx: &mut Tx) {
        let Some(rest) = url.strip_prefix("masscode://") else {
            self.status = format!("Ignored external link {url}");
            return;
        };
        let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
        if host == "activate" {
            self.status = "Supporter licensing is not ported yet".into();
            return;
        }
        if host == "drawing" {
            let drawing = rest.strip_prefix("drawing/").unwrap_or("");
            let drawing = drawing.split('?').next().unwrap_or("");
            if !drawing.is_empty() {
                self.select_space(Space::Drawings);
                self.drawing_selected = Some(percent_decode(drawing));
                self.persist_ui();
            }
            return;
        }
        let params: Vec<(&str, &str)> = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let param = |name: &str| {
            params
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        if let Some(snippet_id) = param("snippetId").and_then(|value| value.parse::<Id>().ok()) {
            if self.vault_snap.snippet(snippet_id).is_some() {
                self.select_space(Space::Code);
                self.library_mode = LibraryMode::All;
                self.query.replace_text(String::new());
                if let Some(folder_id) =
                    param("folderId").and_then(|value| value.parse::<Id>().ok())
                    && self
                        .vault_snap
                        .folders()
                        .iter()
                        .any(|folder| folder.id == folder_id)
                {
                    self.selected_folder = Some(folder_id);
                } else {
                    self.selected_folder = None;
                }
                self.select_snippet(snippet_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link snippet {snippet_id} does not exist");
            }
            return;
        }
        if let Some(note_id) = param("noteId").and_then(|value| value.parse::<Id>().ok()) {
            if self.notes_snap.note(note_id).is_some() {
                self.select_space(Space::Notes);
                self.note_library_mode = NoteLibraryMode::All;
                self.note_query.replace_text(String::new());
                self.select_note(note_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link note {note_id} does not exist");
            }
            return;
        }
        if let Some(request_id) = param("httpRequestId").and_then(|value| value.parse::<Id>().ok())
        {
            if self.http_snap.request(request_id).is_some() {
                self.select_space(Space::Http);
                self.http_library_mode = LibraryMode::All;
                self.select_http_request(request_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link HTTP request {request_id} does not exist");
            }
            return;
        }
        self.status = format!("Unsupported deep link {url}");
        let _ = tx;
    }

    fn select_space(&mut self, space: Space) {
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying in this space".into();
            return;
        }
        if !self.flush_note_dirty_guarded() {
            self.status = "Unsaved note changes: save is failing, staying in this space".into();
            return;
        }
        if self.http_dirty {
            self.save_http_current();
        }
        self.active_space = space;
        if space == Space::Drawings {
            // upstream useDrawings init: entering the space reloads the list and
            // normalizes the active selection before anything renders
            self.refresh_drawings();
        }
        if space == Space::Notes {
            // upstream notes restore: entering the space with no valid selection
            // opens the first visible note rather than the empty placeholder
            self.refresh_note_visible();
            self.select_first_note_if_selection_missing();
        }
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
        self.refresh_snapshots();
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
                NoteLibraryMode::None => {}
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
        self.note_visible = self.svc_notes(|v| Ok(v.search(&query))).unwrap_or_default();
        self.selected_note_ids
            .retain(|id| self.note_visible.iter().any(|note| note.id == *id));
        if self
            .selected_note
            .is_none_or(|id| !self.note_visible.iter().any(|note| note.id == id))
        {
            let guard_dirty = self.note_dirty && self.selected_note.is_some();
            if !guard_dirty {
                self.selected_note = self.note_visible.first().map(|note| note.id);
                self.selected_note_ids = self.selected_note.into_iter().collect();
                self.last_selected_note_id = self.selected_note;
                self.load_note_editor();
            }
            // Same refresh guard as snippets: a filtered-out note selection is
            // kept while unsaved edits exist rather than dropping the buffer.
        }
        self.persist_ui();
    }

    /// upstream selectFirstNote — entering a folder or library filter loads the
    /// list and selects its first note; a selection that is already valid inside
    /// the list is kept (upstream selectFirstNoteIfCurrentSelectionIsMissing).
    fn select_first_note_if_selection_missing(&mut self) {
        let selection_valid = self
            .selected_note
            .is_some_and(|id| self.note_visible.iter().any(|note| note.id == id));
        if selection_valid {
            return;
        }
        let Some(first) = self.note_visible.first().map(|note| note.id) else {
            return;
        };
        if self.flush_note_dirty_guarded() {
            self.selected_note = Some(first);
            self.selected_note_ids = vec![first];
            self.last_selected_note_id = Some(first);
            self.load_note_editor();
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
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    /// Upstream #1031: pasting a cURL command into the request URL input replaces the
    /// current request draft with the parsed command — method, url, query, headers,
    /// body, and auth all round-trip through the vault so the editor reloads exactly
    /// what upstream's draft mutation produces. Multi-command pastes apply the first
    /// command and report the count, upstream's curlMultipleNotice semantics.
    fn paste_curl_into_request(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if self.active_space != Space::Http || self.http_selected.is_none() {
            return false;
        }
        if !content.has_plain() {
            return false;
        }
        let text = content.text().to_string();
        if !scripta_core::curl_import::looks_like_curl_command(&text) {
            return false;
        }
        let Some(id) = self.http_selected else {
            return false;
        };
        match scripta_core::curl_import::parse_curl_command_list(&text, "cURL") {
            Ok(parsed) => {
                let Some(first) = parsed.requests.first() else {
                    return true;
                };
                let patch = scripta_core::HttpRequestPatch {
                    method: Some(first.method.clone()),
                    url: Some(first.url.clone()),
                    query: Some(first.query.clone()),
                    headers: Some(first.headers.clone()),
                    body_type: Some(first.body_type.clone()),
                    body: Some(first.body.clone()),
                    form_data: Some(first.form_data.clone()),
                    auth: Some(first.auth.clone()),
                    ..scripta_core::HttpRequestPatch::default()
                };
                match self.svc_http(|v| v.update_request(id, patch)) {
                    Ok(()) => {
                        self.http_dirty = false;
                        self.http_dirty_deadline = None;
                        self.load_http_editor();
                        let warning_count = parsed.warnings.len();
                        let message = if parsed.requests.len() > 1 {
                            format!(
                                "cURL import applied the first of {} commands",
                                parsed.requests.len()
                            )
                        } else if warning_count > 0 {
                            format!(
                                "cURL command applied with {warning_count} warning{}",
                                if warning_count == 1 { "" } else { "s" }
                            )
                        } else {
                            "cURL command applied".into()
                        };
                        self.status = message.clone();
                        if warning_count > 0 || parsed.requests.len() > 1 {
                            self.toast(ToastKind::Warning, message);
                        } else {
                            self.toast(ToastKind::Success, message);
                        }
                    }
                    Err(error) => {
                        self.status = format!("cURL import failed: {error}");
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
                    }
                }
            }
            Err(error) => {
                let message = format!("cURL import failed: {error}");
                self.status = message.clone();
                self.toast(ToastKind::Error, message);
            }
        }
        tx.instant();
        true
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
        match write_notes_asset_png(&self.svc_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default(), image.png()) {
            Ok(url) => {
                self.note_editor.insert(&format!("![image]({url})"));
                self.mark_note_dirty(tx);
                self.status = "Inserted notes image".into();
                true
            }
            Err(error) => {
                self.status = format!("Image insert failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
            }
        };
        match self.update_note_with_backlinks(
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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

    fn new_note(&mut self) {
        let folder = self.selected_note_folder;
        match self.create_note_with_backlinks("Untitled note", folder, None) {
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
                self.donation_created("notes");
            }
            Err(error) => self.status = format!("Create note failed: {error}"),
        }
    }

    fn new_task(&mut self) {
        let folder = self.selected_note_folder;
        match self.create_note_with_backlinks("Untitled task", folder, None) {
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
                if let Err(error) = self.update_note_with_backlinks(
                    id,
                    NotePatch {
                        properties: Some(properties),
                        ..NotePatch::default()
                    },
                ) {
                    self.status = format!("Create task failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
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
            .notes_snap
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
        match self.svc_notes(|v| v.cleanup_completed_tasks()) {
            Ok(count) => {
                self.task_cleanup_receipt = entries;
                let now = app_now_ms();
                if let Err(error) = self.preferences.update(|preferences| {
                    preferences.notes_last_tasks_cleanup_at = now;
                }) {
                    self.status = format!("Cleanup timestamp save failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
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
        let count = match self.svc_notes(|v| v.cleanup_completed_tasks()) {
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
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else if let Some(ref error) = timestamp_failed {
            self.status = format!("Auto cleanup timestamp save failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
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
            let valid = self.notes_snap.note(entry.id).is_some_and(|note| {
                note.is_deleted == 1
                    && note.folder_id.is_none()
                    && entry.folder_id.is_none_or(|folder| {
                        self.notes_snap
                            .folders()
                            .iter()
                            .any(|candidate| candidate.id == folder)
                    })
                    && !self.notes_snap.notes().iter().any(|other| {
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
            let result = self.svc_notes(|v| v.restore_note(entry.id)).and_then(|()| {
                if let Some(folder) = entry.folder_id {
                    self.update_note_with_backlinks(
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
        match self.svc_notes(|v| v.empty_trash()) {
            Ok(count) => {
                self.selected_note_ids
                    .retain(|id| self.notes_snap.note(*id).is_some());
                if self
                    .selected_note
                    .is_some_and(|id| self.notes_snap.note(id).is_none())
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

    fn trash_or_restore_notes(&mut self, ids: &[Id], trash: bool) {
        let mut failed = None;
        for id in ids {
            let result = if trash {
                self.svc_notes(|v| v.trash_note(*id))
            } else {
                self.svc_notes(|v| v.restore_note(*id))
            };
            if let Err(error) = result {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Note move failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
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
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let mut name = format!("{} copy", note.name);
        while self.notes_snap.notes().iter().any(|candidate| {
            candidate.folder_id == note.folder_id && candidate.name.eq_ignore_ascii_case(&name)
        }) {
            name.push_str(" copy");
        }
        match self.create_note_with_backlinks(&name, note.folder_id, note.tags.first().copied()) {
            Ok(new_id) => {
                let result = self.update_note_with_backlinks(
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
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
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
        if let Some(note) = self.notes_snap.note(id) {
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.note_properties_edit.replace_text(properties);
        }
    }

    fn toggle_note_task_done(&mut self, id: Id) {
        let done = self
            .notes_snap
            .note(id)
            .and_then(|note| note.properties.get("status"))
            .and_then(|value| value.as_str())
            == Some("done");
        self.update_note_task_property(id, "status", Some(if done { "todo" } else { "done" }));
    }

    fn open_note_due_calendar(&mut self, id: Id) {
        let due = self
            .notes_snap
            .note(id)
            .and_then(|note| note.properties.get("due"))
            .and_then(|value| value.as_str())
            .and_then(|value| NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok());
        let base = due.unwrap_or_else(|| Local::now().date_naive());
        self.note_due_calendar_month = NaiveDate::from_ymd_opt(base.year(), base.month(), 1);
        self.note_due_calendar_open = true;
    }

    fn shift_note_due_calendar_month(&mut self, delta: i32) {
        let current = self
            .note_due_calendar_month
            .unwrap_or_else(|| Local::now().date_naive());
        let month_index = current.year() * 12 + current.month0() as i32 + delta;
        let year = month_index.div_euclid(12);
        let month0 = month_index.rem_euclid(12) as u32;
        self.set_note_due_calendar_month(year, month0);
    }

    fn clear_note_due_date(&mut self, id: Id) {
        self.update_note_task_property(id, "due", None);
        self.note_due_calendar_open = false;
    }

    fn convert_note_task(&mut self, id: Id, task: bool) {
        let Some(note) = self.notes_snap.note(id).cloned() else {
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
        if let Err(error) = self.update_note_with_backlinks(
            id,
            NotePatch {
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Convert note failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.refresh_note_visible();
            if self.selected_note == Some(id) {
                self.load_note_editor();
            }
        }
    }

    fn export_note(&mut self, id: Id, format: &'static str, tx: &mut Tx) {
        if self.selected_note == Some(id) && self.note_dirty {
            self.save_note_current();
            if self.note_dirty {
                return;
            }
        }
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let diagrams = note_export_diagram_previews(std::iter::once(note.content.as_str()));
        let warnings = self
            .service()
            .with_notes(|v| {
                Ok(scripta_core::note_export_warnings(
                    &note.content,
                    v,
                    Some(&self.drawings),
                    Some(&diagrams),
                ))
            })
            .unwrap_or_default();
        let html = self
            .service()
            .with_notes(|v| {
                Ok(scripta_core::note_html_document_with_previews(
                    &note.name,
                    &note.content,
                    v,
                    Some(&self.drawings),
                    Some(&diagrams),
                ))
            })
            .unwrap_or_default();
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
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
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
                Ok(()) => {
                    s.status = format!("Note exported to {}", path.display());
                    if !warnings.is_empty() {
                        s.toast(
                            ToastKind::Warning,
                            format!("Export saved with limitations: {}", warnings.details()),
                        );
                    }
                }
                Err(error) => {
                    s.status = format!("Note export failed: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                }
            }
        });
    }

    fn ensure_planned_http_collection(&mut self) -> scripta_core::Result<Id> {
        if let Some(id) = self
            .http_snap
            .folders()
            .iter()
            .find(|folder| folder.parent_id.is_none() && folder.name == "Inbox")
            .map(|folder| folder.id)
        {
            return Ok(id);
        }
        self.svc_http(|v| v.create_folder("Inbox", None))
    }

    fn unique_inbox_name(
        &self,
        requested: &str,
        fallback: &str,
        kind: InternalLinkTargetKind,
        http_folder_id: Option<Id>,
    ) -> String {
        let base = if requested.trim().is_empty() {
            fallback
        } else {
            requested.trim()
        };
        let names = match kind {
            InternalLinkTargetKind::Note => self
                .notes_snap
                .notes()
                .iter()
                .filter(|note| note.is_deleted == 0 && note.folder_id.is_none())
                .map(|note| note.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::Snippet => self
                .vault_snap
                .snippets()
                .iter()
                .filter(|snippet| snippet.is_deleted == 0 && snippet.folder_id.is_none())
                .map(|snippet| snippet.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::HttpRequest => self
                .http_snap
                .requests()
                .iter()
                .filter(|request| request.is_deleted == 0 && request.folder_id == http_folder_id)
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

    fn schedule_note_link_preview_open(&mut self, clock: f64, tx: &mut Tx) {
        self.note_link_hover_open_deadline = Some(clock + 0.3);
        tx.wake_after_key(
            NOTE_LINK_PREVIEW_OPEN_WAKE,
            std::time::Duration::from_millis(300),
        );
    }

    fn schedule_note_link_preview_close(&mut self, clock: f64, tx: &mut Tx) {
        self.note_link_hover_close_deadline = Some(clock + 0.3);
        tx.wake_after_key(
            NOTE_LINK_PREVIEW_CLOSE_WAKE,
            std::time::Duration::from_millis(300),
        );
    }

    fn dismiss_note_link_preview(&mut self, tx: &mut Tx) {
        self.note_link_hover = None;
        self.note_link_hover_target = None;
        self.note_link_hover_open_deadline = None;
        self.note_link_hover_close_deadline = None;
        tx.cancel_wake(NOTE_LINK_PREVIEW_OPEN_WAKE);
        tx.cancel_wake(NOTE_LINK_PREVIEW_CLOSE_WAKE);
    }

    fn rewrite_planned_internal_link(
        content: &str,
        kind: &str,
        name: &str,
        replacement: &str,
    ) -> Option<String> {
        let planned = format!("masscode:planned:{kind}");
        let link = find_internal_links(content).into_iter().find(|link| {
            link.target == planned
                && if name.is_empty() {
                    link.alias.is_none()
                } else {
                    link.alias.as_deref().unwrap_or(&link.target) == name
                }
        })?;
        let mut next = String::with_capacity(content.len() + replacement.len());
        next.push_str(&content[..link.from]);
        next.push_str(replacement);
        next.push_str(&content[link.to..]);
        Some(next)
    }

    fn activate_planned_internal_link(&mut self, kind: &str, encoded_name: &str, tx: &mut Tx) {
        let Some(source_id) = self.selected_note else {
            self.status = "Planned link source is no longer selected".into();
            return;
        };
        if self.note_dirty {
            self.save_note_current();
        }
        let Some(source) = self.notes_snap.note(source_id).cloned() else {
            self.status = "Planned link source is missing".into();
            return;
        };
        let requested_name = decode_note_link_text(encoded_name);
        let target_kind = match kind {
            "snippet" => InternalLinkTargetKind::Snippet,
            "http-request" => InternalLinkTargetKind::HttpRequest,
            _ => InternalLinkTargetKind::Note,
        };
        let kind_name = match target_kind {
            InternalLinkTargetKind::Note => "note",
            InternalLinkTargetKind::Snippet => "snippet",
            InternalLinkTargetKind::HttpRequest => "http-request",
        };
        let planned = format!("masscode:planned:{kind_name}");
        let source_has_link = find_internal_links(&source.content)
            .into_iter()
            .any(|link| {
                link.target == planned
                    && if requested_name.is_empty() {
                        link.alias.is_none()
                    } else {
                        link.alias.as_deref().unwrap_or(&link.target) == requested_name
                    }
            });
        if !source_has_link {
            self.status = "Planned link source changed before activation".into();
            return;
        }
        let fallback = match target_kind {
            InternalLinkTargetKind::Note => "Untitled note",
            InternalLinkTargetKind::Snippet => "Untitled snippet",
            InternalLinkTargetKind::HttpRequest => "Untitled request",
        };
        let http_folder_id = if target_kind == InternalLinkTargetKind::HttpRequest {
            match self.ensure_planned_http_collection() {
                Ok(id) => Some(id),
                Err(error) => {
                    self.status = format!("Planned HTTP collection failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
            }
        } else {
            None
        };
        let name = self.unique_inbox_name(&requested_name, fallback, target_kind, http_folder_id);
        let created = match target_kind {
            InternalLinkTargetKind::Note => self.create_note_with_backlinks(&name, None, None),
            InternalLinkTargetKind::Snippet => {
                self.svc_vault(|v| v.create_snippet(&name, None, None)).and_then(|id| {
                    self.svc_vault(|v| v.create_fragment(
                        id,
                        NewFragment {
                            label: "Fragment 1".into(),
                            language: "plain_text".into(),
                            value: String::new(),
                        },
                    ))?;
                    Ok(id)
                })
            }
            InternalLinkTargetKind::HttpRequest => self.svc_http(|v| v.create_request(&name, http_folder_id)),
        };
        let id = match created {
            Ok(id) => id,
            Err(error) => {
                self.status = format!("Planned link creation failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        };
        let replacement = format!("[[{kind_name}:{id}]]");
        if let Some(content) = Self::rewrite_planned_internal_link(
            &source.content,
            kind_name,
            &requested_name,
            &replacement,
        ) && let Err(error) = self.update_note_with_backlinks(
            source_id,
            NotePatch {
                content: Some(content),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Created {name}, but link rewrite failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
        match target_kind {
            InternalLinkTargetKind::Note => {
                self.refresh_note_visible();
                self.select_note(id);
                tx.focus_when_shown("note-title", false);
                let len = self.note_name_edit.text.len();
                self.note_name_edit.set_selection(0, len);
            }
            InternalLinkTargetKind::Snippet => {
                self.refresh_visible();
                self.active_space = Space::Code;
                self.select_snippet(id);
                tx.focus_when_shown("snippet-name", false);
                let len = self.name_edit.text.len();
                self.name_edit.set_selection(0, len);
            }
            InternalLinkTargetKind::HttpRequest => {
                self.active_space = Space::Http;
                self.select_http_request(id);
                tx.focus_when_shown("http-name-editor", false);
                let len = self.http_name_edit.text.len();
                self.http_name_edit.set_selection(0, len);
            }
        }
        self.status = format!("Created planned {kind_name} {name}");
    }

    fn open_internal_url(&mut self, url: &str, tx: &mut Tx) {
        if let Some(planned) = url.strip_prefix("masscode-planned:") {
            if let Some((kind, encoded)) = planned.split_once(':') {
                self.activate_planned_internal_link(kind, encoded, tx);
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
        } else if url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("mailto:")
        {
            if let Err(error) = tx.open_url(url) {
                self.status = format!("Could not open link: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    fn selected_http_request(&self) -> Option<&HttpRequest> {
        self.http_selected.and_then(|id| self.http_snap.request(id))
    }

    fn first_http_request(&self) -> Option<Id> {
        self.http_snap
            .requests()
            .iter()
            .find(|request| self.http_request_matches(request))
            .map(|request| request.id)
    }

    fn ensure_http_selection(&mut self) {
        if self.http_selected.is_none_or(|id| {
            self.http_snap
                .request(id)
                .is_none_or(|request| !self.http_request_matches(request))
        }) {
            self.http_selected = self.first_http_request();
            self.load_http_editor();
        }
    }

    fn start_http_rename(&mut self, is_folder: bool, id: Id, tx: &mut Tx) {
        let current_name = if is_folder {
            self.http_snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.name.clone())
        } else {
            self.http_snap.request(id).map(|request| request.name.clone())
        };
        let Some(name) = current_name else {
            return;
        };
        self.http_rename_target = Some((is_folder, id));
        self.http_rename_edit.replace_text(name);
        tx.focus("http-rename-input", true);
    }

    fn submit_http_rename(&mut self) {
        if self.http_rename_validation().is_some() {
            return;
        }
        let Some((is_folder, id)) = self.http_rename_target else {
            return;
        };
        let name = self.http_rename_edit.text.trim().to_string();
        let result = if is_folder {
            self.svc_http(|v| v.update_folder(
                    id,
                    scripta_core::HttpFolderPatch {
                        name: Some(name.clone()),
                        ..scripta_core::HttpFolderPatch::default()
                    },
                ))
                .map(|_| ())
        } else {
            self.svc_http(|v| v.update_request(
                    id,
                    HttpRequestPatch {
                        name: Some(name.clone()),
                        ..HttpRequestPatch::default()
                    },
                ))
                .map(|_| ())
        };
        match result {
            Ok(()) => {
                self.http_rename_target = None;
                self.status = format!("Renamed to {name}");
                if !is_folder {
                    self.load_http_editor();
                }
            }
            Err(error) => {
                self.status = format!("Rename failed: {error}");
                let message = self.status.clone();
                self.toast(ToastKind::Error, message);
            }
        }
    }

    // Upstream `@dblclick-node="rename"`: a second press on the same row inside
    // half a second enters rename mode (trash rows excluded).
    fn press_http_row(&mut self, is_folder: bool, id: Id, tx: &mut Tx) {
        let now = tx.clock();
        let key = format!("{}{id}", if is_folder { "f" } else { "r" });
        let dblclick =
            matches!(&self.http_last_row_click, Some((last, at)) if *last == key && now - at < 0.5);
        self.http_last_row_click = Some((key, now));
        if is_folder {
            self.select_http_folder(Some(id));
        } else {
            self.select_http_request(id);
        }
        if dblclick {
            let in_trash = !is_folder
                && self
                    .http_snap
                    .request(id)
                    .is_some_and(|request| request.is_deleted == 1);
            if !in_trash {
                self.start_http_rename(is_folder, id, tx);
            }
        }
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
        let headers = Self::collect_http_entries(
            &self.http_header_key_edits,
            &self.http_header_value_edits,
            &self.http_header_enabled,
            &self.http_header_description_edits,
        );
        let variables = Self::collect_http_entries(
            &self.http_param_key_edits,
            &self.http_param_value_edits,
            &self.http_param_enabled,
            &self.http_param_description_edits,
        );
        let (extractions, assertions) = match self.collect_http_runtime_rules() {
            Ok(rules) => rules,
            Err(message) => {
                self.status = format!("Collection runtime not saved: {message}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        };
        // preserve unknown yaml keys (postResponseOrder, version, transport) by
        // editing the existing config mapping in place, upstream's update semantics
        let existing = self
            .http_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .and_then(|folder| folder.collection_config.clone());
        let mut mapping = match existing {
            Some(serde_yaml::Value::Mapping(mapping)) => mapping,
            _ => serde_yaml::Mapping::new(),
        };
        let runtime = mapping
            .get(serde_yaml::Value::String("runtime".into()))
            .cloned();
        let runtime = scripta_core::write_http_runtime_scripts(
            runtime.as_ref(),
            &self.http_pre_script_edit.text,
            &self.http_post_script_edit.text,
        );
        let runtime =
            scripta_core::write_http_runtime_rules(Some(&runtime), &extractions, &assertions);
        let entries_yaml = |entries: &[scripta_core::HttpKeyValue]| {
            serde_yaml::to_value(entries).unwrap_or_default()
        };
        mapping.insert(
            serde_yaml::Value::String("documentation".into()),
            self.http_collection_doc_edit.text.clone().into(),
        );
        mapping.insert(
            serde_yaml::Value::String("headers".into()),
            entries_yaml(&headers),
        );
        mapping.insert(
            serde_yaml::Value::String("variables".into()),
            entries_yaml(&variables),
        );
        let auth = HttpAuth {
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
        };
        mapping.insert(
            serde_yaml::Value::String("auth".into()),
            serde_yaml::to_value(&auth).unwrap_or_default(),
        );
        mapping.insert(serde_yaml::Value::String("runtime".into()), runtime);
        let value = serde_yaml::Value::Mapping(mapping);
        match self.svc_http(|v| v.update_folder(
            id,
            scripta_core::HttpFolderPatch {
                collection_config: Some(Some(value)),
                ..scripta_core::HttpFolderPatch::default()
            },
        )) {
            Ok(()) => {
                self.http_collection_dirty = false;
                self.http_collection_dirty_deadline = None;
                self.status = "Collection config saved".into();
            }
            Err(error) => {
                self.status = format!("Collection save failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    fn mark_http_dirty(&mut self, tx: &mut Tx) {
        // the collection panel reuses the request editing scratch vectors, so
        // commits must route to the collection config while it is open
        if self.http_folder_panel_open && self.http_selected_folder.is_some() {
            self.mark_http_collection_dirty(tx);
            return;
        }
        self.http_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.http_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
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
        descriptions: &[TextEdit],
    ) -> Vec<HttpKeyValue> {
        keys.iter()
            .zip(values)
            .enumerate()
            .filter(|(_, (key, _))| !key.text.trim().is_empty())
            .map(|(index, (key, value))| HttpKeyValue {
                key: key.text.trim().to_string(),
                value: value.text.clone(),
                enabled: Some(enabled.get(index).copied().unwrap_or(true)),
                description: descriptions
                    .get(index)
                    .map(|edit| edit.text.trim().to_string())
                    .filter(|text| !text.is_empty()),
                ..HttpKeyValue::default()
            })
            .collect()
    }

    fn apply_http_table_entries(
        &mut self,
        kind: HttpTableKind,
        entries: &[scripta_core::HttpKeyValue],
    ) {
        let keys: Vec<TextEdit> = entries
            .iter()
            .map(|entry| TextEdit::new(entry.key.clone()))
            .collect();
        let values: Vec<TextEdit> = entries
            .iter()
            .map(|entry| TextEdit::new(entry.value.clone()))
            .collect();
        let descriptions: Vec<TextEdit> = entries
            .iter()
            .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
            .collect();
        let enabled: Vec<bool> = entries
            .iter()
            .map(|entry| entry.enabled.unwrap_or(true))
            .collect();
        match kind {
            HttpTableKind::Params => {
                self.http_param_key_edits = keys;
                self.http_param_value_edits = values;
                self.http_param_enabled = enabled;
                self.http_param_description_edits = descriptions;
            }
            HttpTableKind::Headers => {
                self.http_header_key_edits = keys;
                self.http_header_value_edits = values;
                self.http_header_enabled = enabled;
                self.http_header_description_edits = descriptions;
            }
            HttpTableKind::FormData => {
                self.http_form_key_edits = keys;
                self.http_form_value_edits = values;
                self.http_form_enabled = enabled;
                self.http_form_description_edits = descriptions;
                self.http_form_file = entries.iter().map(|_| false).collect();
            }
        }
    }

    fn toggle_http_bulk_edit(&mut self, kind: HttpTableKind, tx: &mut Tx) {
        if self.http_bulk_edit_kind == Some(kind) {
            let previous = self.http_table_entries(kind);
            let parsed = scripta_core::parse_bulk_entries(&self.http_bulk_edit.text, &previous);
            self.apply_http_table_entries(kind, &parsed);
            self.http_bulk_edit_kind = None;
            self.mark_http_dirty(tx);
            return;
        }
        if let Some(open) = self.http_bulk_edit_kind {
            let previous = self.http_table_entries(open);
            let parsed = scripta_core::parse_bulk_entries(&self.http_bulk_edit.text, &previous);
            self.apply_http_table_entries(open, &parsed);
        }
        let entries = self.http_table_entries(kind);
        self.http_bulk_edit
            .replace_text(scripta_core::serialize_bulk_entries(&entries));
        self.http_bulk_edit_kind = Some(kind);
    }

    fn add_http_table_row(&mut self, kind: HttpTableKind, tx: &mut Tx) {
        match kind {
            HttpTableKind::Params => {
                self.http_param_key_edits.push(TextEdit::new(""));
                self.http_param_value_edits.push(TextEdit::new(""));
                self.http_param_enabled.push(true);
                self.http_param_description_edits.push(TextEdit::new(""));
            }
            HttpTableKind::Headers => {
                self.http_header_key_edits.push(TextEdit::new(""));
                self.http_header_value_edits.push(TextEdit::new(""));
                self.http_header_enabled.push(true);
                self.http_header_description_edits.push(TextEdit::new(""));
            }
            HttpTableKind::FormData => {
                self.http_form_key_edits.push(TextEdit::new(""));
                self.http_form_value_edits.push(TextEdit::new(""));
                self.http_form_enabled.push(true);
                self.http_form_file.push(false);
                self.http_form_description_edits.push(TextEdit::new(""));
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
                    if index < self.http_param_description_edits.len() {
                        self.http_param_description_edits.remove(index);
                    }
                    self.http_param_enabled.remove(index);
                }
            }
            HttpTableKind::Headers => {
                if index < self.http_header_key_edits.len() {
                    self.http_header_key_edits.remove(index);
                    self.http_header_value_edits.remove(index);
                    self.http_header_enabled.remove(index);
                    if index < self.http_header_description_edits.len() {
                        self.http_header_description_edits.remove(index);
                    }
                }
            }
            HttpTableKind::FormData => {
                if index < self.http_form_key_edits.len() {
                    self.http_form_key_edits.remove(index);
                    self.http_form_value_edits.remove(index);
                    self.http_form_enabled.remove(index);
                    self.http_form_file.remove(index);
                    if index < self.http_form_description_edits.len() {
                        self.http_form_description_edits.remove(index);
                    }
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
                description: self
                    .http_form_description_edits
                    .get(index)
                    .map(|edit| edit.text.trim().to_string())
                    .filter(|text| !text.is_empty()),
                ..scripta_core::HttpFormDataEntry::default()
            })
            .collect()
    }

    fn sha256_text(value: &str) -> String {
        format!("{:x}", Sha256::digest(value.as_bytes()))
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
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
        let history_limit = self.preferences.preferences().http_history_limit;
        self.svc_http(|v| Ok(v.set_history_limit(history_limit)));
    }

    fn sync_note_editor_blocks(&mut self) {
        if self.note_outline_content != self.note_editor.text {
            self.note_outline_collapsed = remap_collapsed_note_headings(
                &self.note_outline_content,
                &self.note_editor.text,
                &self.note_outline_collapsed,
            );
            self.note_outline_content = self.note_editor.text.clone();
        }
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

    fn sync_api_integration_config(&self) {
        let preferences = self.preferences.preferences();
        *self.api_integration.lock().expect("API integration config") = api::ApiIntegrationConfig {
            enabled: preferences.api_integrations_enabled,
            token_hash: preferences.api_integrations_token_hash.clone(),
        };
    }

    fn sync_mcp_config(&self) {
        let preferences = self.preferences.preferences();
        *self.mcp_config.lock().expect("MCP config") = mcp::McpConfig {
            enabled: preferences.api_mcp_enabled,
            allow_edits: preferences.api_mcp_allow_edits,
        };
    }

    fn toggle_api_mcp(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_mcp_enabled = !preferences.api_mcp_enabled;
        });
        self.sync_mcp_config();
    }

    fn toggle_api_mcp_edits(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_mcp_allow_edits = !preferences.api_mcp_allow_edits;
        });
        self.sync_mcp_config();
    }

    fn set_theme(&mut self, theme: &'static str, tx: &mut Tx) {
        self.update_preferences(move |preferences| {
            preferences.theme = theme.into();
        });
        tx.set_color_scheme(match theme {
            "light" => rune::ColorScheme::Light,
            "dark" => rune::ColorScheme::Dark,
            _ => rune::ColorScheme::System,
        });
    }

    fn save_api_settings(&mut self) {
        if let Ok(port) = self.settings_api_port_edit.text.trim().parse::<u32>()
            && (1024..=65535).contains(&port)
        {
            self.update_preferences(move |preferences| {
                preferences.api_port = port;
            });
            self.status = "API port saved; restart Scripta to bind the new port".into();
        } else {
            self.status = "API port must be between 1024 and 65535".into();
        }
    }

    fn toggle_api_integrations(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_integrations_enabled = !preferences.api_integrations_enabled;
        });
        self.sync_api_integration_config();
    }

    fn generate_api_token(&mut self) {
        let (token, hash, preview) = api::generate_integration_token();
        self.generated_api_token = token;
        self.update_preferences(move |preferences| {
            preferences.api_integrations_enabled = true;
            preferences.api_integrations_token_hash = Some(hash);
            preferences.api_integrations_token_preview = Some(preview);
        });
        self.sync_api_integration_config();
        self.status = "API integration token generated".into();
    }

    fn revoke_api_token(&mut self) {
        self.generated_api_token.clear();
        self.update_preferences(|preferences| {
            preferences.api_integrations_enabled = false;
            preferences.api_integrations_token_hash = None;
            preferences.api_integrations_token_preview = None;
        });
        self.sync_api_integration_config();
        self.status = "API integration token revoked".into();
    }

    fn save_editor_settings(&mut self) {
        let font_size = self
            .settings_editor_font_size_edit
            .text
            .trim()
            .parse::<f32>()
            .ok()
            .map(|value| value.max(1.0));
        let tab_size = self
            .settings_editor_tab_size_edit
            .text
            .trim()
            .parse::<u32>()
            .ok()
            .map(|value| value.clamp(1, 16));
        let font_family = self
            .settings_editor_font_family_edit
            .text
            .trim()
            .to_string();
        self.update_preferences(|preferences| {
            if let Some(font_size) = font_size {
                preferences.editor_font_size = font_size;
            }
            if let Some(tab_size) = tab_size {
                preferences.editor_tab_size = tab_size;
            }
            if !font_family.is_empty() {
                preferences.editor_font_family = font_family;
            }
        });
    }

    fn toggle_editor_wrap(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_wrap = !preferences.editor_wrap;
        });
    }

    fn toggle_editor_match_brackets(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_match_brackets = !preferences.editor_match_brackets;
        });
    }

    fn toggle_editor_highlight_line(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_highlight_line = !preferences.editor_highlight_line;
        });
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

    fn license_active(&self) -> bool {
        self.license_store
            .as_ref()
            .is_some_and(|store| store.is_active())
    }

    fn license_activate(&mut self) {
        let key = self.license_input.text.trim().to_string();
        if key.is_empty() {
            return;
        }
        let mut store = match self.license_store.take() {
            Some(store) => store,
            None => match scripta_core::LicenseStore::open_default() {
                Ok(store) => store,
                Err(_) => return,
            },
        };
        // verify the key offline against massCode's public key, exactly like upstream
        if store.activate(&key) {
            self.license_input.replace_text_recorded("");
            self.license_feedback = None;
            self.license_store = Some(store);
            self.status = "License activated — thank you for your support".into();
        } else {
            self.license_feedback = Some("Invalid license key".into());
            self.license_store = Some(store);
        }
    }

    fn toggle_ai_panel(&mut self) {
        self.ai_panel_open = !self.ai_panel_open;
        if self.ai_panel_open && self.ai_conversation.messages.is_empty() {
            self.ai_conversation = scripta_core::AiConversation::load();
        }
    }

    fn refresh_installed_themes(&mut self) {
        let Some(dir) = scripta_config_dir().map(|dir| dir.join("themes")) else {
            return;
        };
        self.community_installed = scripta_core::community_themes::CommunityThemes::open(dir)
            .map(|themes| {
                themes
                    .installed()
                    .into_iter()
                    .map(|meta| (meta.id, meta.name, meta.theme_type))
                    .collect()
            })
            .unwrap_or_default();
    }

    fn set_community_theme(&mut self, id: &str) {
        let owned = id.to_string();
        // Upstream: while the theme follows the system, applying a community
        // theme assigns the slot matching the theme's own type rather than a
        // global override.
        if self.preferences.preferences().theme == "auto" {
            let theme_type = self
                .community_installed
                .iter()
                .find(|(installed_id, _, _)| *installed_id == owned)
                .map(|(_, _, theme_type)| theme_type.clone())
                .or_else(|| {
                    self.community_registry
                        .iter()
                        .find(|entry| entry.id == owned)
                        .map(|entry| entry.theme_type.clone())
                })
                .unwrap_or_else(|| "dark".to_string());
            self.update_preferences(move |preferences| {
                if theme_type == "light" {
                    preferences.light_theme = owned;
                } else {
                    preferences.dark_theme = owned;
                }
            });
        } else {
            self.update_preferences(move |preferences| {
                preferences.community_theme = owned;
            });
            apply_community_theme_tracked((!id.is_empty()).then_some(id));
        }
        self.refresh_installed_themes();
    }

    fn browse_community_themes(&mut self) {
        if self.community_receiver.is_some() {
            return;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = scripta_core::community_themes::fetch_registry(
                scripta_core::community_themes::REGISTRY_URL,
            )
            .map(|registry| registry.themes);
            let _ = sender.send(CommunityEvent::Registry(result));
        });
        self.community_receiver = Some(receiver);
        self.community_registry_status = "loading".into();
    }

    fn install_community_theme(&mut self, id: &str, expected_sha: Option<String>) {
        let Some(entry) = self
            .community_registry
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
        else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let outcome = (|| {
                let (content, _document) = scripta_core::community_themes::fetch_theme_document(
                    scripta_core::community_themes::RAW_BASE_URL,
                    &entry,
                )?;
                let dir = scripta_config_dir()
                    .ok_or_else(|| "no config directory".to_string())?
                    .join("themes");
                let themes = scripta_core::community_themes::CommunityThemes::open(dir)
                    .map_err(|error| error.to_string())?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or(0);
                themes.install(&entry, &content, now, expected_sha.as_deref())
            })();
            let _ = sender.send(CommunityEvent::Installed {
                id: entry.id.clone(),
                name: entry.name.clone(),
                outcome,
            });
        });
        self.community_receiver = Some(receiver);
    }

    fn uninstall_community_theme(&mut self, id: &str, expected_sha: Option<String>) {
        use scripta_core::community_themes::UninstallOutcome;
        let mut outcome = UninstallOutcome::NotManaged;
        if let Some(dir) = scripta_config_dir().map(|dir| dir.join("themes")) {
            if let Ok(themes) = scripta_core::community_themes::CommunityThemes::open(dir) {
                if let Ok(result) = themes.uninstall(id, expected_sha.as_deref()) {
                    outcome = result;
                }
            }
        }
        match outcome {
            UninstallOutcome::Uninstalled | UninstallOutcome::NotManaged => {
                if self.preferences.preferences().community_theme == id {
                    self.set_community_theme("");
                }
                self.refresh_installed_themes();
            }
            UninstallOutcome::Conflict { local_sha256 } => {
                let name = self
                    .community_registry
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.name.clone())
                    .unwrap_or_else(|| id.to_string());
                self.confirm_action = Some(ConfirmAction::UninstallCommunityTheme {
                    id: id.to_string(),
                    name,
                    expected_sha: local_sha256,
                });
            }
        }
    }

    fn toggle_semantic_search(&mut self) {
        let enabled = !self.preferences.preferences().semantic_search_enabled;
        self.update_preferences(|preferences| {
            preferences.semantic_search_enabled = enabled;
        });
        if enabled {
            self.semantic_start();
        } else {
            self.semantic_stop();
        }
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

    fn refresh_currency_rates(&mut self, crypto_only: bool) {
        let root = self.root.clone();
        std::thread::spawn(move || {
            if let Some(cache) = scripta_core::currency::refresh_currency_rates(&root, crypto_only)
            {
                scripta_core::currency::set_active_currency_rates(cache.rates);
                if let Some(waker) = REMOTE_IMAGE_WAKER
                    .lock()
                    .expect("remote image waker")
                    .as_ref()
                {
                    waker();
                }
            }
        });
    }

    fn load_math_editor(&mut self) {
        let content = self
            .math
            .active_sheet_id()
            .and_then(|id| self.math.sheet(id))
            .map(|sheet| sheet.content.clone())
            .unwrap_or_default();
        let line_count = content.bytes().filter(|byte| *byte == b'\n').count() + 1;
        self.math_editor.replace_text(content);
        self.math_editor.set_blocks(vec![Block::Code; line_count]);
        self.math_dirty = false;
        self.math_dirty_deadline = None;
    }

    fn new_math_sheet(&mut self) {
        if self.math_dirty {
            self.save_math_current();
        }
        match self.math.create_sheet() {
            Ok(_) => {
                self.load_math_editor();
                self.donation_created("math");
            }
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

    fn select_tool(&mut self, index: usize) {
        self.tool_selected = index;
        self.run_tool();
    }

    fn sync_color_fields(&mut self, source: usize) {
        if self.tool_color_syncing {
            return;
        }
        let text = match source {
            0 => self.tool_color_hex.text.clone(),
            1 => self.tool_color_rgb.text.clone(),
            2 => self.tool_color_hsl.text.clone(),
            _ => self.tool_color_hsv.text.clone(),
        };
        let Some((r, g, b, a)) = parse_color_any(&text) else {
            return;
        };
        self.tool_color_syncing = true;
        let (hex, rgb, hsl, hsv) = format_color_fields(r, g, b, a);
        if source != 0 {
            self.tool_color_hex.replace_text(hex);
        }
        if source != 1 {
            self.tool_color_rgb.replace_text(rgb);
        }
        if source != 2 {
            self.tool_color_hsl.replace_text(hsl);
        }
        if source != 3 {
            self.tool_color_hsv.replace_text(hsv);
        }
        self.tool_color_syncing = false;
        self.run_tool();
    }

    fn run_tool(&mut self) {
        if self.tool_selected == 16 {
            use scripta_core::json_generator::{FIELD_TYPES, generate_json_rows};
            let count = self
                .gen_count
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(10)
                .clamp(1, 1000);
            let fields: Vec<(String, String)> = self
                .gen_fields
                .iter()
                .map(|field| {
                    (
                        field.name.text.trim().to_string(),
                        FIELD_TYPES
                            .get(field.type_index)
                            .map(|(value, _)| (*value).to_string())
                            .unwrap_or_else(|| "person.firstName".to_string()),
                    )
                })
                .collect();
            self.tool_output.text = generate_json_rows(&fields, count);
            return;
        }
        if self.tool_selected == 18 {
            let left_text = self.tool_input.text.trim().to_string();
            let right_text = self.tool_secret_input.text.trim().to_string();
            self.diff_nodes.clear();
            self.diff_error.clear();
            if left_text.is_empty() || right_text.is_empty() {
                self.tool_output.text.clear();
                return;
            }
            let left = serde_json::from_str::<serde_json::Value>(&left_text);
            let right = serde_json::from_str::<serde_json::Value>(&right_text);
            match (left, right) {
                (Err(left_error), Err(_)) => {
                    self.diff_error = format!("left JSON error: {left_error}");
                }
                (Err(left_error), Ok(_)) => {
                    self.diff_error = format!("left JSON error: {left_error}");
                }
                (Ok(_), Err(right_error)) => {
                    self.diff_error = format!("right JSON error: {right_error}");
                }
                (Ok(left), Ok(right)) => {
                    // Upstream useJsonDiff auto-formats each input the moment it
                    // holds valid JSON — paste or type anything parseable and it
                    // reflows to indented form in place.
                    for (value, edit) in [
                        (&left, &mut self.tool_input),
                        (&right, &mut self.tool_secret_input),
                    ] {
                        if let Ok(pretty) = serde_json::to_string_pretty(value)
                            && pretty.trim() != edit.text.trim()
                        {
                            edit.text = pretty.clone();
                        }
                    }
                    self.diff_nodes = scripta_core::json_diff::diff_json_trees(&left, &right);
                }
            }
            self.tool_output.text.clear();
            return;
        }
        let output = if self.tool_selected == 17 {
            let count = self
                .tool_lorem_count
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(10)
                .min(1000);
            let lorem_type = match self.tool_lorem_type {
                0 => LoremType::Words,
                2 => LoremType::Paragraphs,
                _ => LoremType::Sentences,
            };
            lorem_tool_output(count, lorem_type)
        } else if self.tool_selected == 11 {
            let length = self
                .tool_password_length
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(12)
                .min(2048);
            password_tool_output(
                length,
                self.tool_password_numbers,
                self.tool_password_symbols,
                self.tool_password_uppercase,
                self.tool_password_lowercase,
            )
        } else {
            let color_input;
            let tool_text = if self.tool_selected == 8 {
                color_input = self.tool_color_hex.text.clone();
                &color_input
            } else {
                &self.tool_input.text
            };
            transform_tool(
                self.tool_selected,
                tool_text,
                &self.tool_secret_input.text,
                match self.tool_selected {
                    1 => self.tool_unicode_decode,
                    2 => self.tool_ascii_decode,
                    4 => self.tool_base64_decode,
                    14 => self.tool_url_decode,
                    _ => false,
                },
            )
        };
        self.tool_output.replace_text(output);
    }

    /// massCode's sonner surface: success toasts live 3s, errors 8s, the rest
    /// 5s; duplicates replace themselves and at most three are visible.
    fn toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        let message = message.into();
        if kind == ToastKind::Success && message == "Copied to clipboard" {
            let space = self.donation_space_key().to_string();
            if let Some(trigger) = self.donations.increment_copy(&space) {
                self.donations.save();
                // upstream counts first, toasts second: the copy toast itself
                // still fires, then the donation toast joins it.
                let trigger = trigger.clone();
                self.push_copy_toast(kind, message);
                self.donation_trigger_fired(trigger);
                return;
            }
            self.donations.save();
        }
        self.push_copy_toast(kind, message);
    }

    fn push_copy_toast(&mut self, kind: ToastKind, message: String) {
        let duration = match kind {
            ToastKind::Success => 3000,
            ToastKind::Error => 8000,
            _ => 5000,
        };
        self.toasts.retain(|toast| toast.message != message);
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            message,
            expires_at_ms: app_now_ms() + duration,
            body: None,
            action_label: None,
            action_url: None,
        });
        while self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }
    /// upstream's donation triggers: milestone toasts are sticky, carry the
    /// full greeting once per day (short otherwise), and are suppressed while
    /// another donation toast is visible.
    fn donation_trigger_fired(&mut self, trigger: scripta_core::donations::DonationTrigger) {
        use scripta_core::donations::{DONATE_BODY_FULL, DONATE_BODY_SHORT, trigger_title};
        if self.toasts.iter().any(|toast| toast.action_url.is_some()) {
            self.donations.save();
            return;
        }
        let variant = self.donations.greeting_variant();
        let title = trigger_title(&trigger);
        let body = if variant == "full" {
            DONATE_BODY_FULL
        } else {
            DONATE_BODY_SHORT
        };
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind: ToastKind::Info,
            message: title,
            expires_at_ms: u64::MAX,
            body: Some(body.into()),
            action_label: Some("Support".into()),
            action_url: Some("https://masscode.io/donate".into()),
        });
        self.donations.save();
    }

    fn donation_space_key(&self) -> &'static str {
        match self.active_space {
            Space::Code => "code",
            Space::Notes => "notes",
            Space::Http => "http",
            Space::Math => "math",
            Space::Drawings => "drawings",
            _ => "tools",
        }
    }

    fn donation_created(&mut self, space: &str) {
        if let Some(trigger) = self.donations.increment_created(space) {
            self.donation_trigger_fired(trigger);
        } else {
            self.donations.save();
        }
    }

    fn donation_sent(&mut self) {
        if let Some(trigger) = self.donations.increment_sent() {
            self.donation_trigger_fired(trigger);
        } else {
            self.donations.save();
        }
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let mut input = Vec::new();
                for file in picked {
                    match file.read_bytes() {
                        Ok(bytes) => input.push((file.name().to_string(), bytes)),
                        Err(error) => {
                            s.status = format!("Import read failed: {error}");
                            let toast_message = s.status.clone();
                            s.toast(ToastKind::Error, toast_message);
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

    fn open_note_import_dialog(&mut self) {
        self.note_import_dialog = Some(NoteImportDialogState::default());
        self.status = "Choose an Obsidian Markdown folder".into();
    }

    fn close_note_import_dialog(&mut self) {
        self.note_import_dialog = None;
    }

    fn preview_note_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
        if picked.len() > 1000
            || picked.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > 16 * 1024 * 1024
        {
            self.status = "Import failed: file count or size limit exceeded".into();
            return;
        }
        let files = picked
            .into_iter()
            .map(|(name, bytes)| NoteImportFile {
                relative_path: name.clone(),
                name: name.rsplit('/').next().unwrap_or(&name).to_string(),
                content: String::from_utf8_lossy(&bytes).into_owned(),
            })
            .collect::<Vec<_>>();
        let Some(mut dialog) = self.note_import_dialog.take() else {
            return;
        };
        dialog.files = files;
        let parsed = scripta_core::parse_obsidian_markdown_files(&dialog.files);
        dialog.preview = scripta_core::preview_obsidian_import_result(&parsed);
        dialog.parsed = Some(parsed);
        self.note_import_dialog = Some(dialog);
        self.status = "Obsidian import preview ready".into();
    }

    fn import_note_dropped_files(&mut self, paths: &[PathBuf]) {
        let mut picked = Vec::new();
        for path in paths {
            if let Err(error) = collect_note_import_path(path, &mut picked) {
                self.status = format!("Import read failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.preview_note_import_data(picked);
    }

    fn import_obsidian_folder(&mut self, tx: &mut Tx) {
        let mut options = FileDialogOptions::default();
        options.title = "Choose Obsidian Markdown folder".into();
        tx.open_folder(options, |s: &mut State, result, _: &mut Tx| {
            let folder = match result {
                Ok(Some(folder)) => folder,
                Ok(None) => return,
                Err(error) => {
                    s.status = format!("Import dialog failed: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                    return;
                }
            };
            let mut picked = Vec::new();
            match collect_note_import_dir(&folder, &folder, &mut picked) {
                Ok(()) => s.preview_note_import_data(picked),
                Err(error) => s.status = format!("Import read failed: {error}"),
            }
        });
    }

    fn apply_note_import_dialog(&mut self) {
        let Some(dialog) = self.note_import_dialog.take() else {
            return;
        };
        let parsed = dialog
            .parsed
            .clone()
            .unwrap_or_else(|| scripta_core::parse_obsidian_markdown_files(&dialog.files));
        match self.svc_notes(|v| scripta_core::apply_obsidian_import_result(v, parsed)) {
            Ok(summary) => {
                if let Some(note) = summary.first_note {
                    self.selected_note_folder =
                        self.notes_snap.note(note).and_then(|note| note.folder_id);
                    self.note_library_mode = NoteLibraryMode::All;
                    self.refresh_note_visible();
                    self.select_note(note);
                } else {
                    self.refresh_note_visible();
                }
                self.status = format!(
                    "Imported {} notes{}{}",
                    summary.notes,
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
            Err(error) => self.status = format!("Obsidian import failed: {error}"),
        }
    }

    fn close_http_import_dialog(&mut self) {
        self.http_import_dialog = None;
    }

    fn apply_http_import_dialog(&mut self) {
        let Some(dialog) = self.http_import_dialog.take() else {
            return;
        };
        match self.svc_http(|v| scripta_core::apply_http_import_files(v, &dialog.files)) {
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
            .http_snap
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
            .http_snap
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
                self.http_runner_context =
                    Some((self.root.clone(), self.http_snap.active_environment_id()));
                self.http_runner_total = count;
                self.http_runner_results.clear();
                self.status = format!("Collection run ready: {count} requests");
            }
            Err(error) => {
                self.http_runner_prepared_folder = None;
                self.http_runner_prepared.clear();
                self.http_runner_results.clear();
                self.status = format!("Cannot prepare collection run: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
        // upstream startHttpRun: a prepared run whose context drifted (vault moved,
        // active environment switched) is refused rather than run stale
        let context_current = self
            .http_runner_context
            .as_ref()
            .is_some_and(|(root, environment)| {
                *root == self.root && *environment == self.http_snap.active_environment_id()
            });
        if !context_current {
            self.status = "Collection run context changed — prepare the run again".into();
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
            self.http_runner_prepared_folder = None;
            self.http_runner_prepared.clear();
            self.http_runner_context = None;
            return;
        }
        let prepared_requests = self.http_runner_prepared.clone();
        let mut environment = self
            .http_snap
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http_snap.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        for (key, value) in self
            .http_snap
            .active_environment_id()
            .and_then(|id| {
                self.http_snap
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
        let cancel = Arc::new(AtomicBool::new(false));
        let mut jobs = Vec::new();
        for request in prepared_requests {
            let collection = self
                .service().with_http(|v| v.resolve_collection(request.folder_id))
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
                cancel: Some(cancel.clone()),
                post_response_order,
                sse: None,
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

    fn write_http_environment_editor(&mut self) {
        let Some(id) = self.http_snap.active_environment_id() else {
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
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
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
        if let Err(error) = self.svc_http(|v| v.update_environment(id, name, Some(variables))) {
            self.status = format!("Environment save failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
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
        let Some(id) = self.http_snap.active_environment_id() else {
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        } else {
            self.delete_http_secret(&key);
        }
        match self.svc_http(|v| v.set_environment_secret_key(id, &key, !secret)) {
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
        match self.svc_http(|v| v.history_full_snapshot(&entry)) {
            Ok(snapshot) => {
                self.http_history_dialog_request_tab = false;
                self.http_history_dialog_edit
                    .replace_text(http_history_snapshot_content(false, &snapshot));
                self.http_history_dialog = Some((entry, snapshot));
            }
            Err(error) => self.status = format!("History snapshot failed: {error}"),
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
        match self.http_transport_protocol_version {
            1 => transport.insert("protocolVersion".into(), "http1".into()),
            2 => transport.insert("protocolVersion".into(), "http2".into()),
            _ => transport.remove("protocolVersion"),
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
            &self.http_param_description_edits,
        );
        let headers = Self::collect_http_entries(
            &self.http_header_key_edits,
            &self.http_header_value_edits,
            &self.http_header_enabled,
            &self.http_header_description_edits,
        );
        let (extractions, assertions) = match self.collect_http_runtime_rules() {
            Ok(rules) => rules,
            Err(message) => {
                self.status = format!("Runtime not saved: {message}");
                return;
            }
        };
        let current_runtime = self
            .http_snap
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
        let patch_name = self.http_name_edit.text.trim().to_string();
        let patch_url = self.http_url_edit.text.trim().to_string();
        let patch_form = self.collect_http_form_entries();
        let patch_auth_kind = self.http_auth_kind.clone();
        let patch_auth_token = (!self.http_auth_token_edit.text.is_empty())
            .then(|| self.http_auth_token_edit.text.clone());
        let patch_auth_username = (!self.http_auth_username_edit.text.is_empty())
            .then(|| self.http_auth_username_edit.text.clone());
        let patch_auth_password = (!self.http_auth_password_edit.text.is_empty())
            .then(|| self.http_auth_password_edit.text.clone());
        let patch_auth_key = (!self.http_auth_key_edit.text.is_empty())
            .then(|| self.http_auth_key_edit.text.clone());
        let patch_auth_value = (!self.http_auth_value_edit.text.is_empty())
            .then(|| self.http_auth_value_edit.text.clone());
        let patch_auth_location = (self.http_auth_kind == "apikey").then(|| {
            if self.http_auth_location_query {
                "query".into()
            } else {
                "header".into()
            }
        });
        let patch_description = self.http_description_edit.text.clone();
        let patch = HttpRequestPatch {
            name: Some(patch_name),
            url: Some(patch_url),
            query: Some(query),
            headers: Some(headers),
            form_data: Some(patch_form),
            auth: Some(HttpAuth {
                kind: patch_auth_kind,
                token: patch_auth_token,
                username: patch_auth_username,
                password: patch_auth_password,
                key: patch_auth_key,
                value: patch_auth_value,
                location: patch_auth_location,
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
            description: Some(patch_description),
            ..HttpRequestPatch::default()
        };
        match self.svc_http(|v| v.update_request(
            id,
            patch,
        )) {
            Ok(()) => {
                self.http_dirty = false;
                self.http_dirty_deadline = None;
                self.http_script_trusted = self
                    .http_snap
                    .request(id)
                    .is_some_and(|request| self.http_scripts_are_trusted(request));
                self.status = "Request saved".into();
            }
            Err(error) => self.status = format!("Request save failed: {error}"),
        }
    }

    fn toggle_http_folder_open(&mut self, id: Id) {
        let Some(folder) = self
            .http_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        if let Err(error) = self.svc_http(|v| v.update_folder(
            id,
            scripta_core::HttpFolderPatch {
                is_open: Some(u8::from(folder.is_open == 0)),
                ..scripta_core::HttpFolderPatch::default()
            },
        )) {
            self.status = format!("Collection update failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    fn duplicate_http_request(&mut self, id: Id) {
        match self.svc_http(|v| v.duplicate_request(id)) {
            Ok(copy) => {
                self.select_http_request(copy);
                self.status = "Request duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate failed: {error}"),
        }
    }

    fn reveal_http_request_in_file_manager(&mut self, id: Id) {
        let Some(request) = self.http_snap.request(id) else {
            return;
        };
        let request_path = request.path.clone();
        let path = self.svc_http(|v| Ok(v.http_root().to_path_buf())).unwrap_or_default().join(&request_path);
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

    fn new_http_request(&mut self) {
        match self
            .service().with_http(|v| v.create_request("New request", self.http_selected_folder))
        {
            Ok(id) => {
                self.select_http_request(id);
                self.status = "Request created".into();
                self.donation_created("http");
            }
            Err(error) => self.status = format!("Create request failed: {error}"),
        }
    }

    fn new_http_request_with_url(&mut self, url: String) {
        match self
            .service().with_http(|v| v.create_request("New request", self.http_selected_folder))
        {
            Ok(id) => {
                let result = self.svc_http(|v| v.update_request(
                    id,
                    HttpRequestPatch {
                        url: Some(url.clone()),
                        ..HttpRequestPatch::default()
                    },
                ));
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
            .service().with_http(|v| v.create_request("New WebSocket", self.http_selected_folder))
        {
            Ok(id) => {
                let result = self.svc_http(|v| v.update_request(
                    id,
                    HttpRequestPatch {
                        method: Some("GET".into()),
                        protocol: Some(Some("websocket".into())),
                        url: Some("ws://".into()),
                        ..HttpRequestPatch::default()
                    },
                ));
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
        if let Err(error) = self.svc_http(|v| v.update_request(
            request.id,
            HttpRequestPatch {
                method: Some(method),
                protocol: Some(protocol),
                ..HttpRequestPatch::default()
            },
        )) {
            self.status = format!("Method update failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    fn toggle_http_favorite(&mut self, id: Id) {
        let Some(request) = self.http_snap.request(id).cloned() else {
            return;
        };
        if let Err(error) = self.svc_http(|v| v.update_request(
            id,
            HttpRequestPatch {
                is_favorites: Some(u8::from(request.is_favorites == 0)),
                ..HttpRequestPatch::default()
            },
        )) {
            self.status = format!("Favorite failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    fn trash_or_restore_http_request(&mut self, id: Id, trash: bool) {
        if let Err(error) = self.svc_http(|v| v.update_request(
            id,
            HttpRequestPatch {
                is_deleted: Some(u8::from(trash)),
                ..HttpRequestPatch::default()
            },
        )) {
            self.status = format!("Request move failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.ensure_http_selection();
        }
    }

    fn active_http_execution_variables(&self) -> BTreeMap<String, String> {
        let active = self.http_snap.active_environment_id().and_then(|id| {
            self.http_snap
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
        variables.extend(self.http_snap.session_variables().clone());
        variables
    }

    fn active_http_secret_values(&self) -> Vec<String> {
        let mut values = self
            .http_snap
            .active_environment_id()
            .and_then(|id| {
                self.http_snap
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
        values.extend(self.http_snap.session_variables().values().cloned());
        values.retain(|value| !value.is_empty());
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        values
    }

    fn active_http_preview_variables(&self) -> BTreeMap<String, String> {
        let active = self.http_snap.active_environment_id().and_then(|id| {
            self.http_snap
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
        for key in self.http_snap.session_variables().keys() {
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
        self.http_ws_vault_root = None;
        self.http_ws_state = "closed".into();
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
                    Some(format!("{:?}", self.http_snap.active_environment_id()));
                self.http_ws_vault_root = Some(self.root.clone());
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
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
        append_console_entry(
            &level.into(),
            &kind.into(),
            message.into(),
            details.into(),
            status,
            duration_ms,
        );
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
            let level = if failed { "error" } else { "info" }.to_owned();
            let details = format!(
                "status: {}
error: {}",
                response.status.unwrap_or(0),
                response.error.as_deref().unwrap_or("none")
            );
            let status = response.status;
            if let Some(pending_id) = self.http_pending_console_entry.take() {
                // the pending row flips to its final state in place, upstream's
                // pending:false update
                update_console_entry(pending_id, move |entry| {
                    entry.pending = false;
                    entry.level = level;
                    entry.details = details;
                    entry.status = status;
                    entry.duration_ms = Some(duration_ms);
                });
            } else {
                self.append_http_console_entry(
                    if failed { "error" } else { "info" },
                    "network",
                    format!("{} {}", request.method, final_url),
                    details,
                    response.status,
                    Some(duration_ms),
                );
            }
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
        let (rows, cols) = terminal_dimensions();
        let size = portable_pty::PtySize {
            rows,
            cols,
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
                    core::num::NonZeroU16::new(rows).expect("terminal rows"),
                    core::num::NonZeroU16::new(cols).expect("terminal columns"),
                    // xterm.js's default scrollback, matching upstream's terminal
                    1000,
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
            let (rows, cols) = terminal_dimensions();
            let nz = |value: u16| core::num::NonZeroU16::new(value).expect("terminal dimensions");
            if session.parser.screen().size() != (nz(rows), nz(cols)) {
                let size = portable_pty::PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                // xterm semantics: the master propagates TIOCSWINSZ+SIGWINCH so
                // full-screen programs and shell line editing relayout.
                if session._master.resize(size).is_ok() {
                    session.parser.set_size(nz(rows), nz(cols));
                }
            }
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

    fn edit_http_cookie(&mut self, index: usize) {
        let scope = self.root.to_string_lossy().into_owned();
        if let Some(record) = scripta_core::list_http_cookie_records(&scope).get(index) {
            self.http_cookie_edit_index = Some(index);
            let (_, _, domain, _, _, _, _) = cookie_display_fields(record);
            self.populate_http_cookie_editor(&record.cookie, &domain);
            self.http_cookie_error = None;
        }
    }

    /// Upstream editable-table semantics: clicking a cell turns it into an
    /// input, and committing (Enter) writes just that field through the same
    /// parse/serialize/save path the structured editor uses.
    fn commit_http_cookie_cell(&mut self) {
        let Some((index, column)) = self.http_cookie_editing_cell else {
            return;
        };
        let scope = self.root.to_string_lossy().into_owned();
        let records = scripta_core::list_http_cookie_records(&scope);
        let Some(record) = records.get(index) else {
            self.http_cookie_editing_cell = None;
            return;
        };
        let fallback = record
            .url
            .parse::<url::Url>()
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        if let Ok(mut fields) = scripta_core::parse_http_cookie_fields(&record.cookie, &fallback) {
            let value = self.http_cookie_cell_edit.text.trim().to_string();
            match column {
                0 => fields.name = value,
                1 => fields.value = value,
                2 => fields.domain = value,
                3 => fields.path = value,
                _ => {
                    fields.expires = value;
                    fields.max_age.clear();
                }
            }
            if !fields.expires.trim().is_empty() {
                fields.max_age.clear();
            }
            let domain = fields.domain.clone();
            match scripta_core::serialize_http_cookie_fields(&fields) {
                Ok(raw) => {
                    if scripta_core::save_http_cookie_record(&scope, &domain, &raw, Some(index)) {
                        self.status = "Cookie saved".into();
                    } else {
                        self.status = "Cookie save failed".into();
                    }
                }
                Err(_) => self.status = "Invalid cookie fields".into(),
            }
        }
        self.http_cookie_editing_cell = None;
    }

    fn toggle_http_cookie_flag(&mut self, index: usize, secure_flag: bool) {
        let scope = self.root.to_string_lossy().into_owned();
        let records = scripta_core::list_http_cookie_records(&scope);
        let Some(record) = records.get(index) else {
            return;
        };
        let fallback = record
            .url
            .parse::<url::Url>()
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        if let Ok(mut fields) = scripta_core::parse_http_cookie_fields(&record.cookie, &fallback) {
            if secure_flag {
                fields.secure = !fields.secure;
            } else {
                fields.http_only = !fields.http_only;
            }
            let domain = fields.domain.clone();
            if let Ok(raw) = scripta_core::serialize_http_cookie_fields(&fields) {
                if scripta_core::save_http_cookie_record(&scope, &domain, &raw, Some(index)) {
                    self.status = "Cookie saved".into();
                }
            }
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

    fn close_command_palette(&mut self, tx: &mut Tx) {
        tx.blur();
        self.command_palette_query.focused = false;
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
                    Space::Settings => "Preferences",
                };
                Some(CommandPaletteResult {
                    title: format!("Go to {name}"),
                    subtitle: "Spaces".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Snippet(id) => {
                self.vault_snap.snippet(*id).map(|snippet| CommandPaletteResult {
                    title: snippet.name.clone(),
                    subtitle: snippet
                        .fragments
                        .first()
                        .map_or("Snippets".into(), |fragment| fragment.language.clone()),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Note(id) => {
                self.notes_snap.note(*id).map(|note| CommandPaletteResult {
                    title: note.name.clone(),
                    subtitle: "Notes".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::HttpRequest(id) => {
                self.http_snap.request(*id).map(|request| CommandPaletteResult {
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
            CommandPaletteTarget::NewHttpFolder => Some(CommandPaletteResult {
                title: "New HTTP folder".into(),
                subtitle: "Create a folder inside the current HTTP collection or folder".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpRunner => Some(CommandPaletteResult {
                title: "Open HTTP collection runner".into(),
                subtitle: "Prepare requests in the current collection or folder for a run".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpRequestSettings => Some(CommandPaletteResult {
                title: "Current HTTP request settings".into(),
                subtitle: "Open transport overrides for the current request".into(),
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
            CommandPaletteTarget::ImportObsidian => Some(CommandPaletteResult {
                title: "Import Obsidian notes".into(),
                subtitle: "Import a Markdown folder".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewMathSheet => Some(CommandPaletteResult {
                title: "New math sheet".into(),
                subtitle: "Create a math notebook sheet".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortCreated => Some(CommandPaletteResult {
                title: "Sort math sheets by created date".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortUpdated => Some(CommandPaletteResult {
                title: "Sort math sheets by updated date".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortName => Some(CommandPaletteResult {
                title: "Sort math sheets by name".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortAscending => Some(CommandPaletteResult {
                title: "Sort math sheets ascending".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortDescending => Some(CommandPaletteResult {
                title: "Sort math sheets descending".into(),
                subtitle: "Math content sorting".into(),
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
                .vault_snap
                .tags()
                .iter()
                .map(|tag| (Space::Code, tag.id, tag.name.to_lowercase()))
                .chain(
                    self.notes_snap
                        .tags()
                        .iter()
                        .map(|tag| (Space::Notes, tag.id, tag.name.to_lowercase())),
                )
                .collect::<Vec<_>>();
            let mut folder_options = self
                .vault_snap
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
                .chain(self.notes_snap.folders().iter().map(|folder| {
                    (
                        Space::Notes,
                        folder.id,
                        folder.name.to_lowercase(),
                        folder.path.display().to_string().to_lowercase(),
                    )
                }))
                .collect::<Vec<_>>();
            folder_options.extend(self.http_snap.folders().iter().map(|folder| {
                (
                    Space::Http,
                    folder.id,
                    folder.name.to_lowercase(),
                    http_palette_folder_path(self.http_snap.folders(), folder).to_lowercase(),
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
            CommandPaletteTarget::ImportObsidian,
            CommandPaletteTarget::NewMathSheet,
            CommandPaletteTarget::MathSortCreated,
            CommandPaletteTarget::MathSortUpdated,
            CommandPaletteTarget::MathSortName,
            CommandPaletteTarget::MathSortAscending,
            CommandPaletteTarget::MathSortDescending,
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
        // upstream getHttpCommands: folder-scoped commands appear only inside a
        // collection, the runner hides while preparing or in flight, and request
        // settings only for a non-websocket current request
        if self.active_space == Space::Http && self.http_selected_folder.is_some() {
            for target in [CommandPaletteTarget::NewHttpFolder] {
                if let Some(result) = self.command_palette_result_for_target(&target) {
                    push(result, &mut scored);
                }
            }
            if self.http_runner_receiver.is_none() && self.http_runner_prepared_folder.is_none() {
                if let Some(result) =
                    self.command_palette_result_for_target(&CommandPaletteTarget::OpenHttpRunner)
                {
                    push(result, &mut scored);
                }
            }
        }
        if self.active_space == Space::Http
            && let Some(request) = self.http_selected.and_then(|id| self.http_snap.request(id))
            && request.protocol.as_deref() != Some("websocket")
        {
            if let Some(result) = self
                .command_palette_result_for_target(&CommandPaletteTarget::OpenHttpRequestSettings)
            {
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
        for snippet in self.vault_snap.snippets().iter().filter(|snippet| {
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
        for note in self.notes_snap.notes().iter().filter(|note| {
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
        for request in self.http_snap.requests().iter().filter(|request| {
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

        if self.semantic_status == "ready"
            && self.semantic_last_query == display_query
            && !self.semantic_palette_hits.is_empty()
        {
            let top = self
                .semantic_palette_hits
                .first()
                .map(|(_, _, _, _, score, _)| *score)
                .unwrap_or(1.0)
                .max(f32::EPSILON);
            for (rank, (key, kind, id, title, meaning, excerpt)) in
                self.semantic_palette_hits.iter().enumerate()
            {
                // z-score gating already dropped noise hits upstream-style; the
                // percentage is confidence relative to the strongest hit.
                let meaning = *meaning / top;
                let target = match kind.as_str() {
                    "snippet" => CommandPaletteTarget::Snippet(*id),
                    "note" => CommandPaletteTarget::Note(*id),
                    "http" => CommandPaletteTarget::HttpRequest(*id),
                    _ => continue,
                };
                let _ = key;
                scored.push((
                    6 + rank,
                    CommandPaletteResult {
                        title: title.clone(),
                        subtitle: if excerpt.is_empty() {
                            format!("✦ meaning match ({:.0}%)", meaning.min(1.0) * 100.0)
                        } else {
                            format!("✦ {:.0}% · {}", meaning.min(1.0) * 100.0, excerpt)
                        },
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
        self.close_command_palette(tx);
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
                    match self.svc_vault(|v| v.update_snippet(
                        id,
                        SnippetPatch {
                            name: Some(title.clone()),
                            ..SnippetPatch::default()
                        },
                    )) {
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
                match self.create_note_with_backlinks(&title, self.selected_note_folder, None) {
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
                let folder = self.http_selected_folder;
                match self.svc_http(|v| v.create_request(&title, folder)) {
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
                    .service().with_http(|v| v.create_folder("New collection", self.http_selected_folder))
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
                self.settings_return_space = if self.active_space != Space::Settings {
                    self.active_space
                } else {
                    self.settings_return_space
                };
                self.select_space(Space::Settings);
                self.settings_section = 1;
            }
            CommandPaletteTarget::OpenHttpEnvironments => {
                self.select_space(Space::Http);
                if self.http_snap.active_environment_id().is_none()
                    && let Some(environment) = self.http_snap.environments().first()
                {
                    let id = environment.id;
                    if let Err(error) = self.svc_http(|v| v.select_environment(Some(id))) {
                        self.status = format!("Environment select failed: {error}");
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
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
            CommandPaletteTarget::NewHttpFolder => {
                self.select_space(Space::Http);
                let parent = self.http_selected_folder;
                match self.svc_http(|v| v.create_folder("New folder", parent)) {
                    Ok(id) => {
                        self.select_http_folder(Some(id));
                        self.status = "Created folder".into();
                    }
                    Err(error) => {
                        self.status = format!("Create folder failed: {error}");
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
                    }
                }
            }
            CommandPaletteTarget::OpenHttpRunner => {
                self.select_space(Space::Http);
                self.prepare_http_collection();
            }
            CommandPaletteTarget::OpenHttpRequestSettings => {
                self.select_space(Space::Http);
                self.http_editor_tab = HttpEditorTab::Settings;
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
            CommandPaletteTarget::ImportObsidian => {
                self.select_space(Space::Notes);
                self.open_note_import_dialog();
            }
            CommandPaletteTarget::NewMathSheet => {
                self.select_space(Space::Math);
                self.new_math_sheet();
            }
            CommandPaletteTarget::MathSortCreated
            | CommandPaletteTarget::MathSortUpdated
            | CommandPaletteTarget::MathSortName => {
                self.math_sort = match target {
                    CommandPaletteTarget::MathSortCreated => ContentSortField::CreatedAt,
                    CommandPaletteTarget::MathSortUpdated => ContentSortField::UpdatedAt,
                    _ => ContentSortField::Name,
                };
                self.status = "Math sheet sorting updated".into();
                self.persist_ui();
            }
            CommandPaletteTarget::MathSortAscending | CommandPaletteTarget::MathSortDescending => {
                self.math_order = if matches!(target, CommandPaletteTarget::MathSortAscending) {
                    ContentSortOrder::Asc
                } else {
                    ContentSortOrder::Desc
                };
                self.status = "Math sheet sort order updated".into();
                self.persist_ui();
            }
            CommandPaletteTarget::NewDrawing => {
                self.select_space(Space::Drawings);
                self.new_drawing();
            }
            CommandPaletteTarget::Preferences => {
                self.settings_return_space = if self.active_space != Space::Settings {
                    self.active_space
                } else {
                    self.settings_return_space
                };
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
        clear_console_entries();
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

    fn clear_http_websocket_log(&mut self) {
        self.http_ws_messages.clear();
        self.http_ws_dropped = 0;
    }

    fn selected(&self) -> Option<&Snippet> {
        self.selected_snippet.and_then(|id| self.vault_snap.snippet(id))
    }

    /// Upstream's edit-loss guard (massCode #1030): a selection change while
    /// a save is failing would drop the unsaved buffer, so the switch is
    /// blocked until the edit persists.
    fn flush_dirty_guarded(&mut self) -> bool {
        if self.dirty {
            self.save_current();
        }
        !self.dirty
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
        self.refresh_snapshots();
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
            self.json_visualizer_open = false;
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
        match self.svc_vault(|v| v.update_snippet(
            snippet.id,
            SnippetPatch {
                name: Some(name.clone()),
                ..SnippetPatch::default()
            },
        )) {
            Ok(()) => {
                self.status = format!("Renamed to {name}");
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
            }
            Err(error) => {
                self.status = format!("Rename failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                self.name_edit.replace_text(snippet.name);
            }
        }
    }

    /// massCode's editor Format action: prettier-parser mapping with stale
    /// fragment protection, applied into the live editor and flushed.
    fn format_current_fragment(&mut self) {
        if self.active_space != Space::Code {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            self.status = "Select a fragment to format".into();
            return;
        };
        let Some(fragment) = self.vault_snap.snippet(snippet_id).and_then(|snippet| {
            snippet
                .fragments
                .iter()
                .find(|fragment| fragment.id == fragment_id)
        }) else {
            return;
        };
        let language = fragment.language.clone();
        if !scripta_core::is_formattable_language(&language) {
            self.status = format!("Formatting is unavailable for {language}");
            return;
        }
        let before = self.editor.text.clone();
        match scripta_core::format_code(&before, &language) {
            scripta_core::FormatOutcome::Formatted(formatted) => {
                if formatted == before {
                    self.status = "Already formatted".into();
                    return;
                }
                // Stale-update protection mirrors upstream: bail if the user
                // moved to another fragment mid-format.
                if self.selected_snippet != Some(snippet_id)
                    || self.selected_fragment != Some(fragment_id)
                {
                    return;
                }
                self.editor.replace_text_recorded(formatted);
                self.dirty = true;
                self.save_current();
                self.status = "Formatted".into();
            }
            scripta_core::FormatOutcome::Unavailable => {
                self.status = format!("Formatting is unavailable for {language}");
            }
            scripta_core::FormatOutcome::MissingEngine => {
                self.status = "Install prettier for this language (JSON formats natively)".into();
            }
            scripta_core::FormatOutcome::Failed(error) => {
                self.status = format!("Format failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
        if let Some(snippet) = self.vault_snap.snippet(snippet_id)
            && snippet.description.as_deref().unwrap_or_default() != description
        {
            if let Err(error) = self.svc_vault(|v| v.update_snippet(
                snippet_id,
                SnippetPatch {
                    description: if description.trim().is_empty() {
                        Some(None)
                    } else {
                        Some(Some(description.clone()))
                    },
                    ..SnippetPatch::default()
                },
            )) {
                self.save_retry_attempts = self.save_retry_attempts.saturating_add(1);
                self.status = format!("Description save failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        let value = self.editor.text.clone();
        let result = if let Some(fragment_id) = self.selected_fragment {
            self.svc_vault(|v| v.update_fragment(
                snippet_id,
                fragment_id,
                FragmentPatch {
                    value: Some(value),
                    ..FragmentPatch::default()
                },
            ))
        } else {
            self.svc_vault(|v| v.create_fragment(
                    snippet_id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language: "plain_text".into(),
                        value,
                    },
                ))
                .map(|_| ())
        };
        match result {
            Ok(()) => {
                self.dirty = false;
                self.dirty_deadline = None;
                self.save_retry_attempts = 0;
                self.status = "Saved".into();
                if self.selected_fragment.is_none()
                    && let Some(snippet) = self.vault_snap.snippet(snippet_id)
                {
                    self.selected_fragment = snippet.fragments.first().map(|fragment| fragment.id);
                }
                self.refresh_visible();
            }
            Err(error) => {
                self.save_retry_attempts = self.save_retry_attempts.saturating_add(1);
                self.status = format!("Save failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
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
            .vault_snap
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
            .vault_snap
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
                self.vault_snap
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
            match self.svc_vault(|v| v.update_folder(
                folder.id,
                FolderPatch {
                    parent_id: is_moving.then_some(destination_parent),
                    order_index: Some(order_index as u64),
                    ..FolderPatch::default()
                },
            )) {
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
            if let Err(error) = self.svc_vault(|v| v.update_snippet(
                *id,
                SnippetPatch {
                    is_favorites: Some(favorite),
                    ..SnippetPatch::default()
                },
            )) {
                self.status = format!("Favorite failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
                self.svc_vault(|v| v.trash_snippet(*id))
            } else {
                self.svc_vault(|v| v.restore_snippet(*id))
            };
            if let Err(error) = result {
                self.status = format!("Trash operation failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.status = if trash { "Moved to trash" } else { "Restored" }.into();
        self.refresh_visible();
    }

    fn delete_permanently(&mut self, ids: &[Id]) {
        for id in ids {
            if let Err(error) = self.svc_vault(|v| v.delete_snippet_permanently(*id)) {
                self.status = format!("Permanent delete failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
        if !self.flush_dirty_guarded() {
            return;
        }
        let number = self
            .selected()
            .map_or(1, |snippet| snippet.fragments.len() + 1);
        match self.svc_vault(|v| v.create_fragment(
            snippet_id,
            NewFragment {
                label: format!("Fragment {number}"),
                language: "plain_text".into(),
                value: String::new(),
            },
        )) {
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
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this fragment".into();
            return;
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
        self.json_visualizer_open = false;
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
        match self.svc_vault(|v| v.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                label: (!label.is_empty()).then_some(label),
                language: (!language.is_empty()).then_some(language),
                ..FragmentPatch::default()
            },
        )) {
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
        match self.svc_vault(|v| v.duplicate_snippet(snippet_id)) {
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
        match self.svc_vault(|v| v.delete_tag(id)) {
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
            .vault_snap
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
        match self.svc_vault(|v| v.create_folder(&name, parent_id)) {
            Ok(id) => {
                if let Some(parent_id) = parent_id
                    && self
                        .vault_snap
                        .folders()
                        .iter()
                        .any(|folder| folder.id == parent_id)
                {
                    let _ = self.svc_vault(|v| v.update_folder(
                        parent_id,
                        FolderPatch {
                            is_open: Some(1),
                            ..FolderPatch::default()
                        },
                    ));
                }
                self.editing_folder = Some(id);
                self.folder_name_edit.replace_text(name);
                self.select_folder(id);
                self.status = "Folder created".into();
                Some(id)
            }
            Err(error) => {
                self.status = format!("Create folder failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
        match self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                name: Some(name.clone()),
                ..FolderPatch::default()
            },
        )) {
            Ok(()) => {
                self.editing_folder = None;
                self.status = format!("Renamed folder to {name}");
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Rename folder failed: {error}"),
        }
    }

    fn delete_folder(&mut self, id: Id) {
        match self.svc_vault(|v| v.delete_folder(id)) {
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
            .vault_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        let next = u8::from(folder.is_open == 0);
        if let Err(error) = self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                is_open: Some(next),
                ..FolderPatch::default()
            },
        )) {
            self.status = format!("Folder toggle failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    fn set_folder_default_language(&mut self, id: Id, language: &str) {
        match self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                default_language: Some(language.into()),
                ..FolderPatch::default()
            },
        )) {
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
        match self.svc_vault(|v| v.add_tag_to_snippet(snippet_id, tag_id)) {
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
            .vault_snap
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
        match self.svc_vault(|v| v.create_tag(&name)) {
            Ok(tag_id) => match self.svc_vault(|v| v.add_tag_to_snippet(snippet_id, tag_id)) {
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
        match self.svc_vault(|v| v.remove_tag_from_snippet(snippet_id, tag_id)) {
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
        match self.svc_vault(|v| v.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                language: Some(language.into()),
                ..FragmentPatch::default()
            },
        )) {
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
        match self.svc_vault(|v| v.reorder_fragments(snippet.id, &reordered)) {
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
        match self.svc_vault(|v| v.delete_fragment(snippet_id, fragment_id)) {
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
            self.svc_vault(|v| v.restore_snippet(snippet.id))
        } else {
            self.svc_vault(|v| v.trash_snippet(snippet.id))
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
        match self.svc_vault(|v| v.empty_trash()) {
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
                let title = if ids.len() == 1 {
                    let name = self
                        .vault_snap
                        .snippet(ids[0])
                        .map_or_else(|| "snippet".into(), |snippet| snippet.name.clone());
                    format!("Are you sure you want to permanently delete \"{name}\"?")
                } else {
                    format!(
                        "Are you sure you want to permanently delete {} selected snippets?",
                        ids.len()
                    )
                };
                (title, "You cannot undo this action.".into())
            }
            ConfirmAction::EmptyTrash => (
                "Are you sure you want to permanently delete all snippets in Trash?".into(),
                "You cannot undo this action.".into(),
            ),
            ConfirmAction::DeleteFolder(id) => {
                let name = self
                    .vault_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    "All snippets in this folder will be moved to trash.".into(),
                )
            }
            ConfirmAction::DeleteTag(id) => {
                let name = self
                    .vault_snap
                    .tags()
                    .iter()
                    .find(|tag| tag.id == *id)
                    .map_or_else(|| "tag".into(), |tag| tag.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    "This will also cause all snippets to have that tag removed.".into(),
                )
            }
            ConfirmAction::DeleteNotes(ids) => {
                let title = if ids.len() == 1 {
                    let name = self
                        .notes_snap
                        .note(ids[0])
                        .map_or_else(|| "note".into(), |note| note.name.clone());
                    format!("Are you sure you want to permanently delete \"{name}\"?")
                } else {
                    format!(
                        "Are you sure you want to permanently delete {} selected snippets?",
                        ids.len()
                    )
                };
                (title, "You cannot undo this action.".into())
            }
            ConfirmAction::DeleteNoteFolder(id) => {
                let name = self
                    .notes_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    String::new(),
                )
            }
            ConfirmAction::CleanupCompletedTasks => (
                "Clean up completed tasks?".into(),
                "All completed tasks will be moved to trash. You can restore them until you empty the trash.".into(),
            ),
            ConfirmAction::EmptyNoteTrash => (
                "Are you sure you want to permanently delete all snippets in Trash?".into(),
                "You cannot undo this action.".into(),
            ),
            ConfirmAction::DeleteHttpEnvironment(id) => {
                let name = self
                    .http_snap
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
            ConfirmAction::DeleteMathSheet(id) => {
                let name = self
                    .math
                    .sheet(id)
                    .map_or_else(|| "sheet".into(), |sheet| sheet.name.clone());
                (
                    format!("Are you sure you want to permanently delete \"{name}\"?"),
                    "You cannot undo this action.".into(),
                )
            }
            ConfirmAction::OverwriteCommunityTheme {
                name, untracked, ..
            } => {
                // upstream preferences:appearance.community.conflict verbatim
                let body = if *untracked {
                    format!(
                        "A local theme file for \"{name}\" already exists in your themes directory. Overwriting it will replace your local file."
                    )
                } else {
                    format!(
                        "You have local edits in \"{name}\". Continuing will overwrite your changes with the latest version from the registry."
                    )
                };
                ("Overwrite existing theme file?".into(), body)
            }
            ConfirmAction::MoveVault { .. } => (
                "Overwrite selected directory?".into(),
                "The selected directory is not empty. Its contents will be overwritten by the current vault.".into(),
            ),
            ConfirmAction::UninstallCommunityTheme { name, .. } => (
                "Delete modified theme file?".into(),
                format!(
                    "You have local edits in \"{name}\". Deleting it will permanently remove your modified file."
                ),
            ),
            ConfirmAction::DeleteFragment(id) => {
                let name = self
                    .selected()
                    .and_then(|snippet| {
                        snippet.fragments.iter().find(|fragment| fragment.id == *id)
                    })
                    .map_or_else(|| "fragment".into(), |fragment| fragment.label.clone());
                (
                    format!("Are you sure you want to permanently delete \"{name}\"?"),
                    "You cannot undo this action.".into(),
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
            ConfirmAction::DeleteMathSheet(id) => self.delete_math_sheet(id),
            ConfirmAction::OverwriteCommunityTheme {
                id, expected_sha, ..
            } => self.install_community_theme(&id, Some(expected_sha)),
            ConfirmAction::UninstallCommunityTheme {
                id, expected_sha, ..
            } => self.uninstall_community_theme(&id, Some(expected_sha)),
            ConfirmAction::MoveVault { target } => self.perform_vault_move(target),
        }
    }

    fn reveal_current_in_file_manager(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Ok(Some(path)) = self.svc_vault(|v| Ok(v.snippet_absolute_path(snippet_id))) else {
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
        if !self.flush_dirty_guarded() {
            self.status = "Reload postponed: unsaved changes are failing to save".into();
            return;
        }
        match self.svc_vault(|v| v.reload().map(|_| ())) {
            Ok(()) => {
                self.status = "Vault reloaded".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Reload failed: {error}"),
        }
    }
}


/// state through every helper — refreshed whenever preferences load or change.
thread_local! {
    static DATE_FORMAT_PREFS: RefCell<(String, String)> = RefCell::new(("locale".into(), "en_US".into()));
}

fn sync_date_format_prefs(s: &State) {
    let prefs = s.preferences.preferences();
    let stored = prefs.localization_locale.clone();
    let locale = scripta_core::resolve_locale(if stored.is_empty() {
        None
    } else {
        Some(stored.as_str())
    })
    .to_string();
    DATE_FORMAT_PREFS.with(|cache| {
        *cache.borrow_mut() = (prefs.date_format.clone(), locale);
    });
}

fn format_date(ms: u64) -> String {
    DATE_FORMAT_PREFS.with(|cache| {
        let (format, locale) = cache.borrow().clone();
        format_date_with(ms, &format, &locale)
    })
}

/// massCode `useDateFormat`: appearance.dateFormat is one of the five upstream
/// formats; 'locale' formats through the localization locale — en-US-style
/// locales render M/D/YYYY unpadded, everything else DD.MM.YYYY-style padded,
/// matching Intl.DateTimeFormat numeric output for the locales massCode ships.
fn format_date_with(ms: u64, format: &str, locale: &str) -> String {
    let Some(date) = Local.timestamp_millis_opt(ms as i64).single() else {
        return "-".into();
    };
    match format {
        "MM/dd/yyyy" => date.format("%m/%d/%Y").to_string(),
        "dd/MM/yyyy" => date.format("%d/%m/%Y").to_string(),
        "yyyy-MM-dd" => date.format("%Y-%m-%d").to_string(),
        "dd.MM.yyyy" => date.format("%d.%m.%Y").to_string(),
        _ => {
            if locale.starts_with("en_US") || locale.starts_with("en-US") {
                date.format("%-m/%-d/%Y").to_string()
            } else {
                date.format("%d.%m.%Y").to_string()
            }
        }
    }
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
    "Text to ASCII Binary",
    "Line Break Normalizer",
    "Base64 Encoder / Decoder",
    "JSON to YAML",
    "JSON to TOML",
    "JSON to XML",
    "Color Converter",
    "Hash Generator",
    "HMAC Generator",
    "Password Generator",
    "UUID Generator",
    "URL Parser",
    "URL Encoder / Decoder",
    "Slugify",
    "JSON Generator",
    "Lorem Ipsum Generator",
    "JSON Diff",
];

const DEV_TOOL_DESCRIPTIONS: &[&str] = &[
    "Transform text to different cases",
    "Convert text to Unicode and vice versa",
    "Convert text to ASCII binary and vice versa",
    "Remove hard line wraps and normalize pasted terminal text",
    "Encode or decode text to Base64",
    "Convert JSON to YAML and vice versa",
    "Convert JSON to TOML and vice versa",
    "Convert JSON to XML and vice versa",
    "Convert color between different formats",
    "Generate hashes from text",
    "Generate hash-based message authentication code (HMAC) composed of a key and a message",
    "Generate a secure password",
    "Generate a universal unique identifier (UUID)",
    "Parse a URL into its components",
    "Encode or decode URL",
    "Convert text to a URL-friendly slug",
    "Generate placeholder text",
    "Generate random JSON data with various field types",
    "Compare and visualize differences between two JSON documents",
];
fn view(s: &State, cx: &mut Cx<State>) -> El {
    sync_date_format_prefs(s);
    store_window_size(cx.window_size());
    let system_dark = cx.system_dark();
    let theme_pref = s.preferences.preferences().theme.clone();
    MC_IS_DARK.store(
        match theme_pref.as_str() {
            "light" => false,
            "dark" => true,
            _ => system_dark,
        },
        Ordering::Relaxed,
    );
    // massCode system-theme slots: while following the system, the light /
    // dark slot picks which community theme applies for the current mode,
    // reconciled to the built-in palette when the slot no longer names an
    // installed theme of the matching type. Outside system mode the forced
    // community theme applies as before.
    let desired_override: Option<String> = if theme_pref == "auto" {
        let slot = if system_dark {
            s.preferences.preferences().dark_theme.clone()
        } else {
            s.preferences.preferences().light_theme.clone()
        };
        let wanted_type = if system_dark { "dark" } else { "light" };
        if !slot.is_empty()
            && s.community_installed
                .iter()
                .any(|(id, _, theme_type)| *id == slot && theme_type == wanted_type)
        {
            Some(slot)
        } else {
            None
        }
    } else {
        let forced = s.preferences.preferences().community_theme.clone();
        if forced.is_empty() {
            None
        } else {
            Some(forced)
        }
    };
    {
        let applied = APPLIED_COMMUNITY_THEME.lock().unwrap().clone();
        if applied != desired_override {
            apply_community_theme_tracked(desired_override.as_deref());
        }
    }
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

    // upstream: preferences is a full-window route — the space rail hides
    let mut frame_inner = row()
        .key("app")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.app_bg);
    if s.active_space != Space::Settings {
        frame_inner = frame_inner
            .child(space_rail(s))
            .child(divider_vertical("rail-divider"));
    }
    let frame_inner = frame_inner.child(content);

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let mut overlays = Vec::new();
    let (window_width, window_height) = cx.window_size();
    let items = app_menu_items(s);
    let menu_row = native_menu_bar(
        "scripta-menubar",
        &items,
        &s.menubar_state,
        |s: &mut State| &mut s.menubar_state,
        cx,
        &KIT,
        &mut overlays,
    );
    let frame = if let Some(menu_row) = menu_row {
        col()
            .key("app-frame")
            .w_full()
            .h_full()
            .fill(MC.app_bg)
            .child(menu_row)
            .child(frame_inner)
    } else {
        col()
            .key("app-frame")
            .w_full()
            .h_full()
            .fill(MC.app_bg)
            .child(frame_inner)
    };
    if let Some(suggestions) = tag_suggestions_overlay(s) {
        overlays.push(suggestions);
    }
    if let Some(node) = json_node_dialog_overlay(s, window_width, window_height) {
        overlays.push(node);
    }
    if let Some(picker) = language_picker_overlay(s, window_height) {
        overlays.push(picker);
    }
    if let Some(help) = note_inspector_help_overlay(s, window_width, window_height) {
        overlays.push(help);
    }
    if let Some(calendar) = note_due_calendar_overlay(s, window_width, window_height) {
        overlays.push(calendar);
    }
    if let Some(import) = note_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(import) = snippet_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(import) = http_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(ai_panel) = ai_panel_overlay(s, window_width, window_height) {
        overlays.push(ai_panel);
    }
    if let Some(cookies) = http_cookie_dialog_overlay(s, window_width, window_height) {
        overlays.push(cookies);
    }
    if let Some(export) = drawing_export_dialog_overlay(s, window_width, window_height) {
        overlays.push(export);
    }
    if let Some(history) = http_history_dialog_overlay(s, window_width, window_height) {
        overlays.push(history);
    }
    if let Some(palette) = command_palette_overlay(s, window_width, window_height) {
        overlays.push(palette);
    }
    if let Some(picker) = icon_picker_overlay(s, window_width, window_height) {
        overlays.push(picker);
    }
    if let Some(confirmation) = confirmation_overlay(s, window_width, window_height) {
        overlays.push(confirmation);
    }
    if let Some(toasts) = toast_overlay(s, window_width, window_height) {
        overlays.push(toasts);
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
    rune_kit::root(frame, overlays).on_paste_content(|s: &mut State, content, tx: &mut Tx| {
        s.paste_drawing_image(content, tx);
    })
}



fn note_link_modifiers(s: &mut State, mods: rune::Mods, tx: &mut Tx) {
    let primary = mods.cmd;
    if primary == s.note_link_primary_modifier {
        return;
    }
    s.note_link_primary_modifier = primary;
    if primary {
        let can_open = s
            .note_link_hover_target
            .as_ref()
            .is_some_and(|(url, _)| note_link_hover_content(s, url).is_some());
        if can_open {
            s.schedule_note_link_preview_open(tx.clock(), tx);
        }
    } else {
        s.dismiss_note_link_preview(tx);
    }
}


fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if std::env::var_os("SCRIPTA_KEY_DEBUG").is_some() {
        eprintln!("winkey: {:?}", ev.key);
    }
    // Shortcut recording captures every key before any other handling, exactly
    // like upstream's recorder button keydown: Escape cancels, bare modifiers
    // keep recording, valid combos apply.
    if s.picker_shortcut_recording {
        if ev.key == Key::Escape {
            s.picker_shortcut_recording = false;
            s.picker_shortcut_invalid = false;
            return true;
        }
        if matches!(ev.key, Key::Modifier { .. }) {
            return true;
        }
        if let Some(recorded) = format_recorded_shortcut(ev) {
            if let Some(normalized) = scripta_core::normalize_shortcut(&recorded) {
                s.update_preferences(move |preferences| {
                    preferences.global_picker_shortcut = normalized.clone();
                });
                s.picker_shortcut_edit.replace_text(recorded);
                s.picker_shortcut_invalid = false;
                s.picker_shortcut_recording = false;
            } else {
                s.picker_shortcut_invalid = true;
            }
        } else {
            s.picker_shortcut_invalid = true;
        }
        return true;
    }
    // upstream registers ctrl+alt+c on the console owner window to open the
    // detached console
    if ev.mods.cmd
        && ev.mods.alt
        && !ev.mods.shift
        && match &ev.key {
            Key::Command(ch) => ch.eq_ignore_ascii_case(&'c'),
            Key::Text(text) => text.eq_ignore_ascii_case("c"),
            _ => false,
        }
    {
        open_detached_console(s);
        return true;
    }
    if s.command_palette_open {
        let len = s.command_palette_results().len();
        match ev.key {
            Key::Escape => {
                s.close_command_palette(tx);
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
        Key::Command('k') | Key::Command('p') => {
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

// upstream `spaces:http:console:detach`. Shared-window experiment: reopening
// after close fails with a reused key on X11 — testing unique keys per open.
fn open_detached_console(s: &mut State) {
    if let Some(me) = &s.me {
        s.detached_console_open_count += 1;
        let key = format!("detached-console-{}", s.detached_console_open_count);
        let spec = rune::SharedWindowSpec::new(
            key,
            "Console",
            (1000.0, 650.0),
            detached_console::shared_console_view,
        );
        me.open_shared_window(spec);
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
    // Upstream flushes pending snippet and note updates on leave (massCode
    // #1029); deferring until both save paths report clean covers the same
    // transient-failure race.
    if s.dirty {
        s.save_current();
    }
    if s.note_dirty {
        s.save_note_current();
    }
    if s.dirty || s.note_dirty {
        rune::QuitResponse::Defer
    } else {
        rune::QuitResponse::Quit
    }
}

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    for family in rune::text::add_font(include_bytes!("../assets/Virgil-Regular.woff2").to_vec()) {
        eprintln!("scripta: registered drawing font family {family}");
    }
    rune::set_app_id(APP_ID);
    rune::url_schemes(["masscode"]);
    let scripted = std::env::args().any(|arg| {
        arg == "--script" || arg == "--snap" || arg == "--tree" || arg.starts_with("--script=")
    });
    if !scripted && !rune::single_instance(APP_ID) {
        return;
    }
    rune::run_windows(move |_displays| {
        let main_app = rune::App::new(AppSpec::<State> {
            scenes: &[("demo", seed_demo)],
            setup: Some(setup),
            poll: Some(poll),
            on_key: Some(on_key),
            ..AppSpec::new("Scripta", (1180.0, 760.0), State::open, view)
        })
        .on_modifiers(note_link_modifiers)
        .on_popup_menu(|s: &mut State, request, _: &mut Tx| {
            s.popup_menu = Some(request);
        })
        .on_open_url(|s: &mut State, url: &str, tx: &mut Tx| {
            s.navigate_deep_link(url, tx);
        })
        .on_close_request(close_request)
        .on_quit_request(quit_request)
        // upstream's windowBounds+isMaximized persistence: moves/resizes and
        // maximized state record continuously and flush through persist_ui.
        .on_placement(
            |_: &mut State, placement: rune::WindowPlacement, _: &mut Tx| {
                if let Ok(mut slot) = LATEST_PLACEMENT.lock() {
                    *slot = Some(encode_placement(placement));
                }
                false
            },
        );
        let main_handle = main_app.handle();
        let main_app = main_app.init(move || {
            let mut state = State::open();
            state.me = Some(main_handle);
            state
        });
        let main_app = if scripted {
            main_app
        } else {
            let persisted = load_persisted_ui(&default_vault_root());
            if let Some(saved) = persisted.window_placement {
                // rune validates the frame against live displays, upstream's
                // off-screen correction
                main_app.window_placement(decode_placement(saved))
            } else {
                main_app
            }
        };

        let picker_spec = AppSpec::<picker::PickerState> {
            // Multi-window launches apply `--scene` to every window: the picker
            // reloads the vault on each show, so the shared demo scene is a no-op here.
            scenes: &[("demo", |_| {})],
            on_key: Some(picker::picker_on_key),
            poll: Some(picker::picker_poll),
            ..AppSpec::new(
                "Picker",
                (picker::PICKER_WIDTH_F32, picker::PICKER_HEIGHT_F32),
                || unreachable!(),
                picker::picker_view,
            )
        };
        let picker_builder = rune::App::new(picker_spec).windowless();
        let picker_handle = picker_builder.handle();
        let picker_builder = picker_builder
            .init(move || {
                let mut state = picker::PickerState::new();
                state.me = Some(picker_handle);
                state.apply_hotkey_prefs();
                state
            })
            // massCode hides the panel on blur — but blur only exists after
            // focus; a window that never gained focus (focus-follows WM
            // timing, or no WM at all) must not close on its initial
            // unfocused state.
            .on_focus(|s, focused, _tx| {
                if focused {
                    s.ever_focused = true;
                    s.blurred_since = None;
                } else if s.ever_focused {
                    s.blurred_since = Some(app_now_ms());
                }
            });
        let picker_options = rune::WindowOptions::default()
            .visible(false)
            .borderless(true)
            .transparent(std::env::var_os("SCRIPTA_PICKER_OPAQUE").is_none())
            .resizable(false)
            .always_on_top(true);
        let windows: Vec<rune::AnyWindowSpec> = vec![
            rune::WindowSpec::from_app("main", main_app).into(),
            rune::WindowSpec::from_app("picker", picker_builder)
                .options(picker_options)
                .into(),
        ];
        windows
    });
}
