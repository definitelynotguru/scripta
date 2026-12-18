//! Application menu actions: file/edit/view/navigate command handlers, vault fingerprinting for menu state. Extracted from main.rs.

use rune::*;
use scripta_core::*;

use crate::*;

fn menu_new_primary(s: &mut State, tx: &mut Tx) {
    match s.active_space {
        Space::Notes => {
            s.new_note();
            tx.focus("note-title", true);
        }
        Space::Http => s.new_http_request(),
        Space::Drawings => s.new_drawing(),
        Space::Code => {
            s.new_snippet();
            tx.focus("snippet-name", true);
        }
        other => s.status = format!("No primary create action for {other:?}"),
    }
}

fn menu_new_fragment(s: &mut State, _: &mut Tx) {
    if s.active_space == Space::Code && s.selected_snippet.is_some() {
        s.add_fragment();
    }
}

fn menu_new_task(s: &mut State, _: &mut Tx) {
    if s.active_space == Space::Notes {
        s.new_task();
    }
}

fn menu_preferences(s: &mut State, _: &mut Tx) {
    s.settings.return_space = if s.active_space != Space::Settings {
                            s.active_space
                        } else {
                            s.settings.return_space
                        };
                        s.select_space(Space::Settings);
}

fn menu_about(s: &mut State, _: &mut Tx) {
    s.settings.return_space = if s.active_space != Space::Settings {
                            s.active_space
                        } else {
                            s.settings.return_space
                        };
                        s.select_space(Space::Settings);
    s.settings.section = 3;
}

fn menu_quit(_: &mut State, tx: &mut Tx) {
    tx.quit();
}

fn menu_find(s: &mut State, tx: &mut Tx) {
    if matches!(s.active_space, Space::Code | Space::Http) {
        s.open_content_search(tx);
    }
}

fn menu_nav_back(s: &mut State, tx: &mut Tx) {
    s.nav_go(-1, tx);
}

fn menu_nav_forward(s: &mut State, tx: &mut Tx) {
    s.nav_go(1, tx);
}

fn menu_toggle_sidebar(s: &mut State, _: &mut Tx) {
    s.toggle_primary_sidebar();
}

/// upstream main-menu:toggle-secondary-sidebar: flips the active space's
/// inspector/secondary panel (notes inspector, HTTP inspector)
fn menu_toggle_secondary_sidebar(s: &mut State, _: &mut Tx) {
    match s.active_space {
        Space::Notes => s.notes.inspector_open = !s.notes.inspector_open,
        Space::Http => s.http.inspector_open = !s.http.inspector_open,
        _ => {}
    }
}

fn menu_layout_all(s: &mut State, _: &mut Tx) {
    s.set_layout_mode(LayoutMode::AllPanels);
}

fn menu_layout_list_editor(s: &mut State, _: &mut Tx) {
    s.set_layout_mode(LayoutMode::ListEditor);
}

fn menu_layout_editor_only(s: &mut State, _: &mut Tx) {
    s.set_layout_mode(LayoutMode::EditorOnly);
}

fn menu_toggle_compact(s: &mut State, _: &mut Tx) {
    s.toggle_compact_list_mode();
}

fn menu_toggle_hide_completed(s: &mut State, _: &mut Tx) {
    s.notes_hide_completed_tasks_in_folder = !s.notes_hide_completed_tasks_in_folder;
    s.persist_ui();
}

fn menu_copy_snippet(s: &mut State, tx: &mut Tx) {
    if s.active_space == Space::Code && s.selected_snippet.is_some() {
        s.toast(ToastKind::Success, "Copied to clipboard");
        tx.copy(s.editor.text.clone());
        s.status = "Fragment content copied".into();
    } else if s.active_space == Space::Notes && s.selected_note.is_some() {
        s.toast(ToastKind::Success, "Copied to clipboard");
        tx.copy(s.notes.editor.text.clone());
        s.status = "Note content copied".into();
    }
}

fn menu_normalize_line_breaks(s: &mut State, tx: &mut Tx) {
    // Upstream `main-menu:normalize-code-line-breaks` /
    // `main-menu:normalize-note-line-breaks`: terminal normalization in the active
    // editor — whole document when the selection is empty, the selection range
    // otherwise (upstream editorCommands.normalizeLineBreaks).
    if s.active_space == Space::Code && s.selected_fragment.is_some() {
        let before = s.editor.text.clone();
        let normalized = scripta_core::terminal_text::normalize_terminal_text(&before);
        if normalized == before {
            return;
        }
        s.editor.replace_text_recorded(normalized);
        s.dirty = true;
        s.save_current();
        return;
    }
    if s.active_space == Space::Notes
        && s.selected_note.is_some()
        && s.notes.editor_mode.editable()
    {
        let (from, to) = s.notes.editor.range();
        let before = s.notes.editor.text.clone();
        if from != to {
            // selection-aware: normalize only the selected range
            let start = from.min(to);
            let end = from.max(to).min(before.len());
            if !before.is_char_boundary(start) || !before.is_char_boundary(end) {
                return;
            }
            let source = &before[start..end];
            let normalized = scripta_core::terminal_text::normalize_terminal_text(source);
            if normalized == source {
                return;
            }
            let mut next = String::with_capacity(before.len() - source.len() + normalized.len());
            next.push_str(&before[..start]);
            next.push_str(&normalized);
            next.push_str(&before[end..]);
            s.notes.editor.replace_text_recorded(next);
        } else {
            let normalized = scripta_core::terminal_text::normalize_terminal_text(&before);
            if normalized == before {
                return;
            }
            s.notes.editor.replace_text_recorded(normalized);
        }
        s.mark_note_dirty(tx);
    }
}

fn menu_format(s: &mut State, _: &mut Tx) {
    s.format_current_fragment();
}

fn menu_send_request(s: &mut State, _: &mut Tx) {
    if s.active_space == Space::Http {
        s.send_http_request();
    }
}

fn menu_open_ai(s: &mut State, _: &mut Tx) {
    s.toggle_ai_panel();
}

fn menu_preview_mindmap(s: &mut State, _: &mut Tx) {
    s.notes.mindmap_open = !s.notes.mindmap_open;
}

fn menu_presentation_mode(s: &mut State, _: &mut Tx) {
    s.notes.presentation_open = !s.notes.presentation_open;
}

fn menu_editor_raw(s: &mut State, _: &mut Tx) {
    s.set_note_editor_mode(NotesEditorMode::Raw);
}

fn menu_editor_live(s: &mut State, _: &mut Tx) {
    s.set_note_editor_mode(NotesEditorMode::LivePreview);
}

fn menu_editor_preview(s: &mut State, _: &mut Tx) {
    s.set_note_editor_mode(NotesEditorMode::Preview);
}

fn menu_toggle_code_preview(s: &mut State, _: &mut Tx) {
    if s.active_space == Space::Code {
        s.code_preview.open = !s.code_preview.open;
    }
}

fn menu_toggle_json_visualizer(s: &mut State, _: &mut Tx) {
    if s.active_space == Space::Code {
        s.json.visualizer_open = !s.json.visualizer_open;
    }
}

fn menu_font_increase(s: &mut State, _: &mut Tx) {
    s.update_preferences(|preferences| {
        preferences.editor_font_size = (preferences.editor_font_size + 1.0).min(32.0);
    });
}

fn menu_font_decrease(s: &mut State, _: &mut Tx) {
    s.update_preferences(|preferences| {
        preferences.editor_font_size = (preferences.editor_font_size - 1.0).max(8.0);
    });
}

fn menu_font_reset(s: &mut State, _: &mut Tx) {
    s.update_preferences(|preferences| {
        preferences.editor_font_size = 13.0;
    });
}

/// Upstream keeps an independent `{sort, order}` pair per content space
/// (`<space>.contentSort` in store.app); the View-menu radios always act on
/// the active space's pair.
fn space_sort(s: &State, space: Space) -> (ContentSortField, ContentSortOrder) {
    match space {
        Space::Notes => (s.notes.sort, s.notes.order),
        Space::Math => (s.math_state.sort, s.math_state.order),
        Space::Http => (s.http.sort, s.http.order),
        Space::Drawings => (s.drawing.sort, s.drawing.order),
        _ => (s.sort, s.order),
    }
}

fn menu_set_sort(s: &mut State, field: ContentSortField) {
    match s.active_space {
        Space::Notes => {
            s.notes.sort = field;
            s.refresh_note_visible();
        }
        Space::Math => s.math_state.sort = field,
        Space::Http => s.http.sort = field,
        Space::Drawings => s.drawing.sort = field,
        _ => {
            s.sort = field;
            s.refresh_visible();
        }
    }
    s.persist_ui();
}

fn menu_set_order(s: &mut State, order: ContentSortOrder) {
    match s.active_space {
        Space::Notes => {
            s.notes.order = order;
            s.refresh_note_visible();
        }
        Space::Math => s.math_state.order = order,
        Space::Http => s.http.order = order,
        Space::Drawings => s.drawing.order = order,
        _ => {
            s.order = order;
            s.refresh_visible();
        }
    }
    s.persist_ui();
}

fn menu_sort_modified(s: &mut State, _: &mut Tx) {
    menu_set_sort(s, ContentSortField::UpdatedAt);
}

fn menu_sort_created(s: &mut State, _: &mut Tx) {
    menu_set_sort(s, ContentSortField::CreatedAt);
}

fn menu_sort_name(s: &mut State, _: &mut Tx) {
    menu_set_sort(s, ContentSortField::Name);
}

fn menu_order_asc(s: &mut State, _: &mut Tx) {
    menu_set_order(s, ContentSortOrder::Asc);
}

fn menu_order_desc(s: &mut State, _: &mut Tx) {
    menu_set_order(s, ContentSortOrder::Desc);
}

fn menu_minimize(_: &mut State, tx: &mut Tx) {
    tx.minimize();
}

fn menu_help_documentation(_: &mut State, _: &mut Tx) {
    let _ = std::process::Command::new("xdg-open")
        .arg("https://masscode.io/documentation")
        .spawn();
}

fn menu_help_github(_: &mut State, _: &mut Tx) {
    let _ = std::process::Command::new("xdg-open")
        .arg("https://github.com/definitelynotguru/scripta")
        .spawn();
}

fn menu_help_report(_: &mut State, _: &mut Tx) {
    let _ = std::process::Command::new("xdg-open")
        .arg("https://github.com/definitelynotguru/scripta/issues")
        .spawn();
}

fn menu_check_for_updates(s: &mut State, _: &mut Tx) {
    start_update_check(s, true);
}

pub(crate) fn open_external(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn menu_donate_open_collective(_: &mut State, _: &mut Tx) {
    open_external("https://opencollective.com/masscode?ref=masscode-app");
}

fn menu_donate_gumroad(_: &mut State, _: &mut Tx) {
    open_external("https://antonreshetov.gumroad.com/l/masscode?ref=masscode-app");
}

fn menu_donate_paypal(_: &mut State, _: &mut Tx) {
    open_external("https://www.paypal.com/paypalme/antongithub?ref=masscode-app");
}

fn shortcut(accel: &str) -> Option<rune::Shortcut> {
    accel.parse::<rune::Shortcut>().ok()
}

fn menu_entry(
    title: &str,
    action: fn(&mut State, &mut Tx),
    menu: &str,
    accel: Option<&str>,
    checked: Option<bool>,
) -> MenuItem<State> {
    let mut item = MenuItem::new(title, action)
        .id(format!(
            "{}-{}",
            menu.to_lowercase(),
            title.to_lowercase().replace(' ', "-")
        ))
        .menu(menu);
    if let Some(accel) = accel
        && let Some(parsed) = shortcut(accel)
    {
        item = item.key_equivalent(parsed);
    }
    if let Some(checked) = checked {
        item = item.checked(checked);
    }
    item
}

/// app-menu entries keep MenuLocation::App (no .menu() call) so the slot-0 app menu
/// collects them under the App::app_menu_title, per the upstream menubar contract
fn app_menu_entry(
    title: &str,
    action: fn(&mut State, &mut Tx),
    accel: Option<&str>,
) -> MenuItem<State> {
    let mut item = MenuItem::new(title, action).id(format!(
        "scripta-app-{}",
        title.to_lowercase().replace(' ', "-")
    ));
    if let Some(accel) = accel
        && let Some(parsed) = shortcut(accel)
    {
        item = item.key_equivalent(parsed);
    }
    item
}

pub(crate) const SPONSOR_PROMPTS: [&str; 12] = [
    "Zero sponsors. Infinite snippets",
    "Free. Forever. Fueled by you",
    "No sponsors. No regrets",
    "Ad-free since 2019",
    "404: Sponsor Not Found",
    "Love it? Fuel it",
    "A coffee keeps v6 coming",
    "No tracking. No ads. No catch",
    "100% indie. 0% bullshit",
    "snippets > sponsors",
    "git blame -> one guy",
    "// TODO: find sponsor",
];

pub(crate) const SPONSOR_URL: &str = "https://opencollective.com/masscode?ref=masscode-app";
pub(crate) const UPDATE_CHECK_INTERVAL: f64 = 3.0 * 60.0 * 60.0;

/// massCode's MergeView-style unified diff for the AI edit review: added
/// rows tinted green with a `+` gutter, removed rows tinted red with `−`,
/// long unchanged runs collapsed into a count row with two lines of context.
pub(crate) fn ai_edit_diff_view(pending: &AiPendingEdit) -> El {
    let rows = scripta_core::diff_lines(&pending.before, &pending.content);
    let (visible, collapses) = scripta_core::collapse_context(&rows, 2);
    let collapse_at: std::collections::HashMap<usize, usize> = collapses.into_iter().collect();
    let mut list = col()
        .key("ai-edit-diff")
        .w_full()
        .max_h(140.0)
        .scroll(ScrollSpec::default())
        .fill(MC.editor)
        .radius(4.0);
    let mut index = 0;
    while index < visible.len() {
        if let Some(hidden) = collapse_at.get(&index) {
            list = list.child(
                row()
                    .key(format!("ai-diff-collapse-{index}"))
                    .w_full()
                    .h(18.0)
                    .px(8.0)
                    .center_y()
                    .fill(MC.hover)
                    .child(
                        text(format!("{hidden} unchanged lines"))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }
        if index >= visible.len() {
            break;
        }
        let (marker, tint, row_text) = match &visible[index] {
            scripta_core::DiffLine::Added(line) => {
                ("+", Some(MC.success.alpha(0.16)), line.clone())
            }
            scripta_core::DiffLine::Removed(line) => {
                ("\u{2212}", Some(MC.danger.alpha(0.16)), line.clone())
            }
            scripta_core::DiffLine::Context(line) => (" ", None, line.clone()),
        };
        let mut line_row = row()
            .key(format!("ai-diff-row-{index}"))
            .w_full()
            .h(15.0)
            .px(8.0)
            .center_y()
            .gap(6.0);
        if let Some(tint) = tint {
            line_row = line_row.fill(tint);
        }
        list = list.child(
            line_row
                .child(text(marker).font(type_::LABEL).color(MC.faint).w(12.0))
                .child(text(row_text).font(type_::LABEL).color(MC.text)),
        );
        index += 1;
    }
    col()
        .key("ai-edit-diff-scroll")
        .w_full()
        .max_h(220.0)
        .scroll(ScrollSpec::default())
        .fill(MC.editor)
        .border(1.0, MC.border)
        .radius(4.0)
        .py(2.0)
        .child(list)
}

pub(crate) struct AiPendingEdit {
    pub(crate) target: String,
    pub(crate) before: String,
    pub(crate) content: String,
    pub(crate) summary: String,
}

pub(crate) struct AiWriteRequest {
    pub(crate) name: String,
    pub(crate) arguments: String,
    pub(crate) respond: std::sync::mpsc::Sender<serde_json::Value>,
}

pub(crate) enum AiStreamEvent {
    Delta(String),
    ToolActivity(String),
    // the tool-exchange messages the loop produced, inserted into history so
    // later turns keep the tool context, plus the final assistant text
    Done(Vec<scripta_core::AiMessage>),
    Error(String),
}

pub(crate) enum SemanticJob {
    Reindex(Vec<scripta_core::CorpusEntry>),
    Query {
        id: u64,
        text: String,
    },
    /// Request/response query for the AI vault tools: ranked hits go straight
    /// back to the asking worker instead of the palette event stream.
    QueryBlocking {
        text: String,
        reply: std::sync::mpsc::Sender<Vec<(String, String, u64, String, f32, String)>>,
    },
}

pub(crate) enum CommunityEvent {
    Registry(std::result::Result<Vec<scripta_core::community_themes::CommunityThemeEntry>, String>),
    Installed {
        id: String,
        name: String,
        outcome: std::result::Result<scripta_core::community_themes::InstallOutcome, String>,
    },
}

pub(crate) enum SemanticEvent {
    Loading,
    Indexing {
        done: usize,
        total: usize,
    },
    Ready {
        count: usize,
    },
    Results {
        id: u64,
        hits: Vec<(String, String, u64, String, f32, String)>,
    },
    Error(String),
}

fn semantic_cache_root() -> PathBuf {
    std::env::var_os("SCRIPTA_SEMANTIC_CACHE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".cache/scripta/semantic"))
        })
        .unwrap_or_else(|| PathBuf::from(".cache/scripta/semantic"))
}

pub(crate) fn spawn_semantic_worker() -> (
    std::sync::mpsc::Sender<SemanticJob>,
    std::sync::mpsc::Receiver<SemanticEvent>,
) {
    let (job_sender, job_receiver) = std::sync::mpsc::channel::<SemanticJob>();
    let (event_sender, event_receiver) = std::sync::mpsc::channel::<SemanticEvent>();
    std::thread::spawn(move || {
        let _ = event_sender.send(SemanticEvent::Loading);
        let cache = semantic_cache_root();
        let mut embedder = match scripta_core::FastEmbedder::load(&cache.join("models")) {
            Ok(embedder) => embedder,
            Err(error) => {
                let _ = event_sender.send(SemanticEvent::Error(error));
                return;
            }
        };
        let mut index = match scripta_core::SemanticIndex::open(cache.join("index.json")) {
            Ok(index) => index,
            Err(error) => {
                let _ = event_sender.send(SemanticEvent::Error(error.to_string()));
                return;
            }
        };
        while let Ok(job) = job_receiver.recv() {
            match job {
                SemanticJob::Reindex(entries) => {
                    let progress_sender = event_sender.clone();
                    let result = index.sync(&entries, &mut embedder, |done, total| {
                        let _ = progress_sender.send(SemanticEvent::Indexing { done, total });
                    });
                    match result {
                        Ok(()) => {
                            let _ = event_sender.send(SemanticEvent::Ready { count: index.len() });
                        }
                        Err(error) => {
                            let _ = event_sender.send(SemanticEvent::Error(error));
                        }
                    }
                }
                SemanticJob::Query { id, text } => {
                    if index.is_empty() {
                        continue;
                    }
                    if let Ok(vector) = scripta_core::Embedder::embed_query(&mut embedder, &text) {
                        let hits = index.rank_hybrid(&vector, &text, 12);
                        let _ = event_sender.send(SemanticEvent::Results { id, hits });
                    }
                }
                SemanticJob::QueryBlocking { text, reply } => {
                    if index.is_empty() {
                        let _ = reply.send(Vec::new());
                        continue;
                    }
                    let hits = scripta_core::Embedder::embed_query(&mut embedder, &text)
                        .map(|vector| index.rank_hybrid(&vector, &text, 12))
                        .unwrap_or_default();
                    let _ = reply.send(hits);
                }
            }
        }
    });
    (job_sender, event_receiver)
}

#[derive(Clone, Debug)]
pub(crate) enum UpdateCheckResult {
    UpToDate,
    Available {
        version: String,
        url: String,
        download_url: Option<String>,
    },
    Failed,
}

fn compare_versions(latest: &str, current: &str) -> bool {
    fn parts(value: &str) -> Vec<u64> {
        value
            .trim_start_matches('v')
            .split('.')
            .map(|part| {
                part.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    }
    parts(latest) > parts(current)
}

fn check_latest_release() -> UpdateCheckResult {
    let result =
        ureq::get("https://api.github.com/repos/definitelynotguru/scripta/releases/latest")
            .header("User-Agent", "scripta-update-check")
            .call();
    let mut response = match result {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return UpdateCheckResult::UpToDate,
        Err(_) => return UpdateCheckResult::Failed,
    };
    let Ok(body) = response.body_mut().read_to_string() else {
        return UpdateCheckResult::Failed;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
        return UpdateCheckResult::Failed;
    };
    let Some(version) = json.get("tag_name").and_then(|v| v.as_str()) else {
        return UpdateCheckResult::Failed;
    };
    let url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/definitelynotguru/scripta/releases")
        .to_string();
    if compare_versions(version, env!("CARGO_PKG_VERSION")) {
        let download_url = json
            .get("assets")
            .and_then(|assets| assets.as_array())
            .and_then(|assets| {
                assets.iter().find_map(|asset| {
                    let name = asset.get("name").and_then(|v| v.as_str())?;
                    (name.ends_with(".AppImage") || name.ends_with(".deb"))
                        .then(|| asset.get("browser_download_url").and_then(|v| v.as_str()))
                        .flatten()
                        .map(str::to_string)
                })
            });
        UpdateCheckResult::Available {
            version: version.trim_start_matches('v').to_string(),
            url,
            download_url,
        }
    } else {
        UpdateCheckResult::UpToDate
    }
}

/// Raw ed25519 public key of the scripta release signing keypair. The
/// private half lives outside the repository with the release maintainer;
/// rotating it means updating this constant and shipping a new release.
const RELEASE_PUBLIC_KEY_HEX: &str =
    "7abcc4bc5079a7accb595c44ca18223e86dd6de3cd1cb0fd21293f008f28eb78";

fn verify_release_manifest(manifest: &[u8], signature_b64: &str) -> std::result::Result<(), String> {
    use base64::Engine;
    use ed25519_dalek::Verifier;
    let key_bytes = hex::decode(RELEASE_PUBLIC_KEY_HEX)
        .map_err(|error| format!("embedded release key is invalid: {error}"))?;
    let key_array: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| "embedded release key has the wrong length".to_string())?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key_array)
        .map_err(|error| format!("embedded release key is invalid: {error}"))?;
    let signature_bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_b64)
        .map_err(|error| format!("manifest signature is not valid base64: {error}"))?;
    let signature_array: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| "manifest signature has the wrong length".to_string())?;
    let signature = ed25519_dalek::Signature::from_bytes(&signature_array);
    key.verify(manifest, &signature)
        .map_err(|_| {
            "release manifest signature verification failed: refusing unauthenticated update"
                .to_string()
        })
}

pub(crate) fn start_update_download(s: &mut State, url: &str) {
    if s.updates.download_receiver.is_some() {
        return;
    }
    let url = url.to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let outcome = (|| {
            let name = url
                .rsplit('/')
                .next()
                .unwrap_or("scripta-update")
                .to_string();
            let mut response = ureq::get(&url)
                .header("User-Agent", "scripta-update-download")
                .call()
                .map_err(|error| format!("download failed: {error}"))?;
            // stream the body to a staged file while hashing it, so a large
            // release never sits entirely in memory and an interrupted write
            // can never be mistaken for a complete one
            let dir = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join("Downloads"))
                .filter(|dir| dir.exists())
                .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
            let staged = dir.join(format!(".{name}.partial"));
            let staged_display = staged.display().to_string();
            let mut hasher = sha2::Sha256::new();
            let stream_result = (|| -> std::result::Result<u64, String> {
                use sha2::Digest;
                use std::io::{Read, Write};
                let mut file = std::fs::File::create(&staged)
                    .map_err(|error| format!("staging failed: {error}"))?;
                let mut reader = response.body_mut().as_reader();
                let mut buffer = [0u8; 65536];
                let mut total = 0u64;
                loop {
                    let read = reader
                        .read(&mut buffer)
                        .map_err(|error| format!("read failed: {error}"))?;
                    if read == 0 {
                        break;
                    }
                    file.write_all(&buffer[..read])
                        .map_err(|error| format!("write failed: {error}"))?;
                    hasher.update(&buffer[..read]);
                    total += read as u64;
                }
                file.sync_all()
                    .map_err(|error| format!("sync failed: {error}"))?;
                Ok(total)
            })();
            if let Err(error) = stream_result {
                let _ = std::fs::remove_file(&staged);
                return Err(format!("{error} (staged partial download at {staged_display} was removed)"));
            }
            use sha2::Digest;
            // supply-chain verification: the release publishes SHA256SUMS.txt
            // beside its assets; an update that cannot be verified against it
            // is rejected rather than written to disk.
            let checksums_url = format!(
                "{}/SHA256SUMS.txt",
                url.rsplit_once('/').map(|(base, _)| base).unwrap_or("")
            );
            let checksums = ureq::get(&checksums_url)
                .header("User-Agent", "scripta-update-download")
                .call()
                .map_err(|error| format!("checksum download failed: {error}"))?
                .body_mut()
                .read_to_string()
                .map_err(|error| format!("checksum read failed: {error}"))?;
            // publisher authentication: the manifest must carry a valid
            // ed25519 signature from the release key whose public half is
            // embedded below. A checksum file fetched from the same release
            // as the binary proves integrity only; the signature proves the
            // manifest was produced by the holder of the release key.
            let signature_url = format!("{checksums_url}.sig");
            let signature_b64 = ureq::get(&signature_url)
                .header("User-Agent", "scripta-update-download")
                .call()
                .map_err(|error| format!("manifest signature download failed: {error}"))?
                .body_mut()
                .read_to_string()
                .map_err(|error| format!("manifest signature read failed: {error}"))?;
            verify_release_manifest(checksums.as_bytes(), signature_b64.trim())?;
            let expected = checksums
                .lines()
                .find_map(|line| {
                    let mut parts = line.split_whitespace();
                    match (parts.next(), parts.next()) {
                        (Some(hex), Some(file)) if file.trim_start_matches('*') == name => {
                            Some(hex.to_string())
                        }
                        _ => None,
                    }
                })
                .ok_or_else(|| format!("no checksum published for {name}"))?;
            let actual = hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if actual != expected {
                let _ = std::fs::remove_file(&staged);
                return Err(format!(
                    "checksum mismatch for {name}: the download failed verification"
                ));
            }
            // atomic install: the verified file is renamed over the final
            // path in one filesystem operation, so observers never see a
            // partially written update
            let path = dir.join(&name);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
            }
            std::fs::rename(&staged, &path).map_err(|error| format!("install failed: {error}"))?;
            Ok(path.display().to_string())
        })();
        let _ = sender.send(outcome);
    });
    s.updates.download_receiver = Some(receiver);
    s.updates.download_status = "downloading".into();
}

pub(crate) fn start_update_check(s: &mut State, manual: bool) {
    if s.updates.receiver.is_some() {
        return;
    }
    s.updates.manual = manual;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(check_latest_release());
    });
    s.updates.receiver = Some(receiver);
    if manual {
        s.status = "Checking for updates…".into();
    }
}

/// Translate a massCode catalog key in the active locale: the stored
/// `localization.locale` preference, falling back to the system language,
/// then per-key to en_US inside the catalogs themselves.
fn ai_prompt_history_path() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(".config/scripta/ai-prompt-history.json")
}

pub(crate) fn load_ai_prompt_history() -> Vec<String> {
    std::fs::read_to_string(ai_prompt_history_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub(crate) fn save_ai_prompt_history(entries: &[String]) {
    let path = ai_prompt_history_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(entries) {
        // prompt history is user-private; write through a temporary file with
        // hardened permissions, then rename.
        let temporary = path.with_extension("json.tmp");
        if std::fs::write(&temporary, json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&temporary, &path);
        }
    }
}

pub(crate) fn tr(s: &State, key: &str) -> String {
    let stored = s.preferences.preferences().localization_locale.clone();
    let resolved = if stored.is_empty() {
        scripta_core::resolve_locale(scripta_core::system_locale().as_deref())
    } else {
        scripta_core::resolve_locale(Some(&stored))
    };
    scripta_core::translate(resolved, key)
}

pub(crate) fn app_menu_items(s: &State) -> Vec<MenuItem<State>> {
    let primary = match s.active_space {
        Space::Code => tr(s, "ui.action.new.snippet"),
        Space::Notes => tr(s, "ui.action.new.note"),
        Space::Http => tr(s, "ui.commandPalette.actions.newHttpRequest"),
        Space::Drawings => tr(s, "ui.action.new.note"),
        _ => tr(s, "menu.file.new"),
    };
    let layout = s.active_layout_mode();
    let in_notes = s.active_space == Space::Notes;
    let m_file = tr(s, "menu.file.label");
    let m_edit = tr(s, "menu.edit.label");
    let m_view = tr(s, "menu.view.label");
    let m_editor = tr(s, "menu.editor.label");
    let m_history = tr(s, "menu.history.label");
    let m_window = tr(s, "menu.window.label");
    let m_help = tr(s, "menu.help.label");
    vec![
        app_menu_entry(&tr(s, "menu.app.about"), menu_about, None),
        app_menu_entry(
            &tr(s, "menu.app.preferences"),
            menu_preferences,
            Some("mod+comma"),
        ),
        app_menu_entry(
            &tr(s, "menu.app.update"),
            menu_check_for_updates,
            None,
        ),
        MenuItem::separator(),
        app_menu_entry(
            &tr(s, "menu.app.quit"),
            menu_quit,
            Some("mod+q"),
        ),
        menu_entry(&primary, menu_new_primary, &m_file, Some("mod+n"), None),
        menu_entry(
            &tr(s, "ui.action.new.fragment"),
            menu_new_fragment,
            &m_file,
            None,
            None,
        )
        .enabled(s.active_space == Space::Code && s.selected_snippet.is_some()),
        menu_entry(
            &tr(s, "ui.action.new.task"),
            menu_new_task,
            &m_file,
            None,
            None,
        )
        .enabled(in_notes),
        menu_entry(
            &tr(s, "menu.edit.find"),
            menu_find,
            &m_edit,
            Some("mod+f"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.history.back"),
            menu_nav_back,
            &m_history,
            Some("mod+["),
            None,
        )
        .enabled(s.nav_can_back()),
        menu_entry(
            &tr(s, "menu.history.forward"),
            menu_nav_forward,
            &m_history,
            Some("mod+]"),
            None,
        )
        .enabled(s.nav_can_forward()),
        menu_entry(
            &tr(s, "menu.view.primarySidebar"),
            menu_toggle_sidebar,
            &m_view,
            Some("mod+b"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.view.secondarySidebar"),
            menu_toggle_secondary_sidebar,
            &m_view,
            Some("alt+mod+b"),
            Some(match s.active_space {
                Space::Notes => s.notes.inspector_open,
                Space::Http => s.http.inspector_open,
                _ => false,
            }),
        ),
        menu_entry(
            &tr(s, "menu.view.layout.allPanels"),
            menu_layout_all,
            &m_view,
            None,
            Some(layout == LayoutMode::AllPanels),
        ),
        menu_entry(
            &tr(s, "menu.view.layout.listEditor"),
            menu_layout_list_editor,
            &m_view,
            None,
            Some(layout == LayoutMode::ListEditor),
        ),
        menu_entry(
            &tr(s, "menu.view.layout.editorOnly"),
            menu_layout_editor_only,
            &m_view,
            None,
            Some(layout == LayoutMode::EditorOnly),
        ),
        MenuItem::submenu(
            tr(s, "menu.view.sortBy.label"),
            vec![
                menu_entry(
                    &tr(s, "menu.view.sortBy.dateModified"),
                    menu_sort_modified,
                    &m_view,
                    None,
                    Some(space_sort(s, s.active_space).0 == ContentSortField::UpdatedAt),
                ),
                menu_entry(
                    &tr(s, "menu.view.sortBy.dateCreated"),
                    menu_sort_created,
                    &m_view,
                    None,
                    Some(space_sort(s, s.active_space).0 == ContentSortField::CreatedAt),
                ),
                menu_entry(
                    &tr(s, "menu.view.sortBy.name"),
                    menu_sort_name,
                    &m_view,
                    None,
                    Some(space_sort(s, s.active_space).0 == ContentSortField::Name),
                ),
                MenuItem::separator().menu(&m_view),
                menu_entry(
                    &tr(s, "menu.view.sortOrder.ascending"),
                    menu_order_asc,
                    &m_view,
                    None,
                    Some(space_sort(s, s.active_space).1 == ContentSortOrder::Asc),
                ),
                menu_entry(
                    &tr(s, "menu.view.sortOrder.descending"),
                    menu_order_desc,
                    &m_view,
                    None,
                    Some(space_sort(s, s.active_space).1 == ContentSortOrder::Desc),
                ),
            ],
        )
        .menu(&m_view),
        MenuItem::separator().menu(&m_view),
        menu_entry(
            &tr(s, "menu.view.compactMode"),
            menu_toggle_compact,
            &m_view,
            None,
            Some(s.preferences.preferences().compact_list_mode),
        ),
        menu_entry(
            &tr(s, "menu.view.hideCompletedTasks"),
            menu_toggle_hide_completed,
            &m_view,
            None,
            Some(s.notes_hide_completed_tasks_in_folder),
        ),
        // upstream menu: open AI chat — ui:ai.title, CommandOrControl+L
        menu_entry(
            &tr(s, "ui.ai.title"),
            menu_open_ai,
            &m_editor,
            Some("mod+l"),
            None,
        )
        .enabled(s.active_space == Space::Code || s.active_space == Space::Notes),
        menu_entry(
            &tr(s, "menu.editor.copySnippet"),
            menu_copy_snippet,
            &m_editor,
            Some("mod+shift+c"),
            None,
        )
        .enabled(
            (s.active_space == Space::Code && s.selected_snippet.is_some())
                || (s.active_space == Space::Notes && s.selected_note.is_some()),
        ),
        menu_entry(
            &tr(s, "menu.editor.format"),
            menu_format,
            &m_editor,
            Some("mod+shift+f"),
            None,
        )
        .enabled(s.active_space == Space::Code && s.selected_fragment.is_some()),
        menu_entry(
            &tr(s, "menu.editor.normalizeTerminalOutput"),
            menu_normalize_line_breaks,
            &m_editor,
            None,
            None,
        )
        .enabled(
            (s.active_space == Space::Code && s.selected_fragment.is_some())
                || (s.active_space == Space::Notes
                    && s.selected_note.is_some()
                    && s.notes.editor_mode.editable()),
        ),
        menu_entry(
            &tr(s, "menu.editor.sendRequest"),
            menu_send_request,
            &m_editor,
            Some("mod+enter"),
            None,
        )
        .enabled(s.active_space == Space::Http),
        MenuItem::separator().menu(&m_editor),
        menu_entry(
            &tr(s, "menu.editor.modeRaw"),
            menu_editor_raw,
            &m_editor,
            None,
            Some(in_notes && s.notes.editor_mode == NotesEditorMode::Raw),
        )
        .enabled(in_notes),
        menu_entry(
            &tr(s, "menu.editor.modeLivePreview"),
            menu_editor_live,
            &m_editor,
            None,
            Some(in_notes && s.notes.editor_mode == NotesEditorMode::LivePreview),
        )
        .enabled(in_notes),
        menu_entry(
            &tr(s, "menu.editor.modePreview"),
            menu_editor_preview,
            &m_editor,
            None,
            Some(in_notes && s.notes.editor_mode == NotesEditorMode::Preview),
        )
        .enabled(in_notes),
        MenuItem::separator().menu(&m_editor),
        // upstream menu:markdown.previewMindmap / presentationMode — checkboxes
        // enabled while a notes markdown note can render either view
        menu_entry(
            &tr(s, "menu.markdown.previewMindmap"),
            menu_preview_mindmap,
            &m_editor,
            Some("mod+shift+i"),
            Some(in_notes && s.notes.mindmap_open),
        )
        .enabled(in_notes && s.selected_note.is_some()),
        menu_entry(
            &tr(s, "menu.markdown.presentationMode"),
            menu_presentation_mode,
            &m_editor,
            Some("mod+shift+p"),
            Some(in_notes && s.notes.presentation_open),
        )
        .enabled(in_notes && s.selected_note.is_some()),
        MenuItem::separator().menu(&m_editor),
        menu_entry(
            &tr(s, "menu.editor.previewCode"),
            menu_toggle_code_preview,
            &m_editor,
            None,
            Some(s.code_preview.open),
        )
        .enabled(s.active_space == Space::Code),
        menu_entry(
            &tr(s, "menu.editor.previewJson"),
            menu_toggle_json_visualizer,
            &m_editor,
            Some("alt+mod+j"),
            Some(s.json.visualizer_open),
        )
        .enabled(s.active_space == Space::Code),
        MenuItem::separator().menu(&m_editor),
        menu_entry(
            &tr(s, "menu.editor.fontSizeIncrease"),
            menu_font_increase,
            &m_editor,
            Some("mod+equal"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.editor.fontSizeDecrease"),
            menu_font_decrease,
            &m_editor,
            Some("mod+minus"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.editor.fontSizeReset"),
            menu_font_reset,
            &m_editor,
            Some("mod+0"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.window.minimize"),
            menu_minimize,
            &m_window,
            Some("mod+m"),
            None,
        ),
        menu_entry(
            &tr(s, "menu.help.documentation"),
            menu_help_documentation,
            &m_help,
            None,
            None,
        ),
        menu_entry(
            &tr(s, "menu.help.viewInGitHub"),
            menu_help_github,
            &m_help,
            None,
            None,
        ),
        menu_entry(
            &tr(s, "menu.help.reportIssue"),
            menu_help_report,
            &m_help,
            None,
            None,
        ),
        MenuItem::separator().menu(&m_help),
        menu_entry(
            &tr(s, "menu.help.donate.openCollective"),
            menu_donate_open_collective,
            &m_help,
            None,
            None,
        ),
        menu_entry(
            &tr(s, "menu.help.donate.gumroad"),
            menu_donate_gumroad,
            &m_help,
            None,
            None,
        ),
        menu_entry(
            &tr(s, "menu.help.donate.payPal"),
            menu_donate_paypal,
            &m_help,
            None,
            None,
        ),
    ]
}

pub(crate) fn vault_fingerprint(root: &std::path::Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut entries = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                // .masscode is the vault content store itself; other hidden
                // directories are not vault data
                if !name.starts_with('.') || name == ".masscode" {
                    stack.push(path);
                }
                continue;
            }
            let relevant = matches!(name.as_ref(), "meta.yaml" | ".meta.yaml")
                || name.ends_with(".md")
                || name.ends_with(".yaml")
                || name.ends_with(".json")
                || name.ends_with(".excalidraw");
            if !relevant {
                continue;
            }
            if name.starts_with('.') && name != ".meta.yaml" {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_millis() as u64);
                entries.push((path, mtime, meta.len()));
            }
        }
    }
    entries.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (path, mtime, len) in entries {
        path.hash(&mut hasher);
        mtime.hash(&mut hasher);
        len.hash(&mut hasher);
    }
    hasher.finish()
}

pub(crate) fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16)
        {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

