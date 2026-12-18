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
mod misc_actions;
mod palette_actions;
mod devtools_actions;
mod math_actions;
mod settings_actions;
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
