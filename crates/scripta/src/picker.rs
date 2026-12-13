//! Global snippet picker window, ported from massCode's `globalPicker`
//! subsystem (#1026): a system-wide hotkey raises a small launcher panel,
//! typing filters snippets with usage-aware ranking, and Enter copies (or,
//! where the platform allows, pastes) the active fragment.
//!
//! The picker runs as its own windowless Rune window with an independent
//! read-mostly vault snapshot refreshed every time the panel shows, so no
//! state is shared with the main window.

use std::collections::HashMap;
use std::path::PathBuf;

use rune::{
    Align, AppHandle, Color, Cx, DisplayTarget, El, Key, KeyEvent, OverlayPlacement, ScreenEdge,
    TextEdit, Tx, col, row, text, text_input,
};
use rune::tok::type_;

use scripta_core::{
    GlobalPickerUsageEntry, Snippet, Vault, apply_usage_tie_break, load_usage,
    record_snippet_usage, save_usage, usage_rank_score,
};

use crate::{MC, app_now_ms};

const MAX_RESULTS: usize = 40;
pub const PICKER_WIDTH_F32: f32 = 680.0;
pub const PICKER_HEIGHT_F32: f32 = 440.0;

pub struct PickerState {
    root: PathBuf,
    vault: Option<Vault>,
    pub query: TextEdit,
    results: Vec<PickerHit>,
    picked: usize,
    fragment_index: usize,
    usage: Vec<GlobalPickerUsageEntry>,
    usage_path: PathBuf,
    action_mode: String,
    restore_clipboard: bool,
    pub me: Option<AppHandle<PickerState>>,
    flash_copied: bool,
    flash_at: u64,
    pub ever_focused: bool,
    /// massCode's blur-hide grace: focus loss does not hide the panel until it
    /// has persisted 150ms, riding out transient focus churn while the window
    /// manager settles focus on the newly shown panel.
    pub blurred_since: Option<u64>,
    /// Live hotkey registration: the accelerator and enable toggle apply
    /// without restart — the frame poll watches the preferences file and
    /// re-registers through the runtime shortcut service when they change.
    pub hotkey_id: Option<rune::ShortcutId>,
    pub registered_accel: Option<String>,
    prefs_last_poll_ms: u64,
    prefs_mtime: Option<std::time::SystemTime>,
}

#[derive(Clone)]
struct PickerHit {
    snippet_id: u64,
    score: f64,
}

impl PickerState {
    pub fn new() -> Self {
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
        let preferences = scripta_core::PreferencesStore::open_default()
            .map(|store| store.preferences().clone())
            .unwrap_or_default();
        let usage_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/global-picker-usage.json");
        let mut query = TextEdit::new("");
        query.focused = true;
        Self {
            root,
            vault: None,
            query,
            results: Vec::new(),
            picked: 0,
            fragment_index: 0,
            usage: load_usage(&usage_path),
            usage_path,
            action_mode: preferences.global_picker_action_mode,
            restore_clipboard: preferences.global_picker_restore_clipboard,
            me: None,
            flash_copied: false,
            flash_at: 0,
            ever_focused: false,
            blurred_since: None,
            hotkey_id: None,
            registered_accel: None,
            prefs_last_poll_ms: 0,
            prefs_mtime: None,
        }
    }

    /// Register or re-register the global hotkey from current preferences.
    /// Runs at startup and whenever the preferences file changes, so the
    /// accelerator and the enable toggle apply live — upstream's exact
    /// apply-on-change semantics, modulo the sub-second polling delay.
    pub fn apply_hotkey_prefs(&mut self) {
        let preferences = scripta_core::PreferencesStore::open_default()
            .map(|store| store.preferences().clone())
            .unwrap_or_default();
        let desired = if preferences.global_picker_enabled {
            scripta_core::normalize_shortcut(&preferences.global_picker_shortcut)
                .map(|accel| accel.to_lowercase())
        } else {
            None
        };
        if desired == self.registered_accel {
            return;
        }
        if let (Some(me), Some(id)) = (&self.me, self.hotkey_id) {
            let _ = me.unregister_shortcut(id);
        }
        self.hotkey_id = None;
        self.registered_accel = None;
        if let (Some(me), Some(accel)) = (&self.me, desired.clone())
            && let Ok(shortcut) = accel.parse::<rune::Shortcut>()
            && let Ok(id) = me.register_shortcut(shortcut, |s, tx| s.show_panel(tx))
        {
            self.hotkey_id = Some(id);
            self.registered_accel = Some(accel);
        }
    }

    fn reload_vault(&mut self) {
        self.vault = Vault::open(&self.root).ok();
    }

    /// massCode's empty-query ordering: usage score first, then `updatedAt`.
    /// Non-empty queries score substring matches with the usage tie-break
    /// applied to the strong prefix, mirroring upstream's palette flow.
    fn refresh_results(&mut self) {
        let now = app_now_ms();
        let query = self.query.text.trim().to_string();
        let usage_by_id: HashMap<u64, GlobalPickerUsageEntry> = self
            .usage
            .iter()
            .map(|entry| (entry.snippet_id, entry.clone()))
            .collect();
        let mut hits: Vec<PickerHit> = Vec::new();
        if let Some(vault) = &self.vault {
            if query.is_empty() {
                let mut rows = vault
                    .snippets()
                    .iter()
                    .filter(|snippet| snippet.is_deleted == 0)
                    .map(|snippet| {
                        let score = usage_rank_score(usage_by_id.get(&snippet.id), now, "");
                        (snippet, score)
                    })
                    .collect::<Vec<_>>();
                rows.sort_by(|a, b| {
                    b.1.total_cmp(&a.1).then(b.0.updated_at.cmp(&a.0.updated_at))
                });
                hits = rows
                    .into_iter()
                    .take(MAX_RESULTS)
                    .map(|(snippet, score)| PickerHit {
                        snippet_id: snippet.id,
                        score,
                    })
                    .collect();
            } else {
                let needle = query.to_lowercase();
                let mut scored = vault
                    .snippets()
                    .iter()
                    .filter(|snippet| snippet.is_deleted == 0)
                    .filter_map(|snippet| {
                        Some(PickerHit {
                            snippet_id: snippet.id,
                            score: match_score(snippet, &needle)?,
                        })
                    })
                    .collect::<Vec<_>>();
                scored.sort_by(|a, b| b.score.total_cmp(&a.score));
                scored.truncate(MAX_RESULTS);
                let strong = scored.len();
                hits = apply_usage_tie_break(
                    &scored,
                    strong,
                    |hit| hit.snippet_id,
                    |hit| hit.score,
                    &usage_by_id,
                    &query,
                    now,
                );
            }
        }
        self.results = hits;
        self.picked = self.picked.min(self.results.len().saturating_sub(1));
    }

    /// Upstream preselects the fragment matching the usage entry's
    /// `lastContentId` when a snippet gains selection, falling back to the
    /// first fragment.
    fn last_used_fragment_index(&self, snippet: &Snippet) -> usize {
        let Some(entry) = self.usage.iter().find(|entry| entry.snippet_id == snippet.id) else {
            return 0;
        };
        let Some(content_id) = entry.last_content_id else {
            return 0;
        };
        snippet
            .fragments
            .iter()
            .position(|fragment| fragment.id == content_id)
            .unwrap_or(0)
    }

    fn reset_fragment_to_last_used(&mut self) {
        self.fragment_index = self
            .picked_snippet()
            .map(|snippet| self.last_used_fragment_index(snippet))
            .unwrap_or(0);
    }

    fn picked_snippet(&self) -> Option<&Snippet> {
        let hit = self.results.get(self.picked)?;
        self.vault.as_ref()?.snippet(hit.snippet_id)
    }

    fn execute(&mut self, tx: &mut Tx) {
        let now = app_now_ms();
        let Some(snippet) = self.picked_snippet().cloned() else {
            return;
        };
        if snippet.fragments.is_empty() {
            return;
        }
        let fragment_index = self.fragment_index.min(snippet.fragments.len() - 1);
        let fragment = &snippet.fragments[fragment_index];
        let content = fragment.value.clone();
        let content_id = fragment.id;
        // Upstream paste mode puts the fragment on the clipboard only as a
        // vehicle for pasting, then optionally restores the previous clipboard
        // — net effect with restoreClipboard on is an unchanged clipboard.
        // Scripta pastes by typing through xdotool rather than the clipboard,
        // so with restore enabled the copy is skipped entirely; with it off
        // the fragment stays on the clipboard exactly like upstream.
        let paste = self.action_mode == "paste" && xdotool_available();
        if !(paste && self.restore_clipboard) {
            tx.copy(content.clone());
        }
        record_snippet_usage(
            &mut self.usage,
            snippet.id,
            content_id,
            Some(&self.query.text),
            now,
        );
        let _ = save_usage(&self.usage_path, &self.usage);
        self.flash_copied = true;
        self.flash_at = now;
        // upstream COPY_FEEDBACK_MS is 140ms of in-panel feedback before the
        // panel hides; paste mode types into the previously focused window
        // where xdotool is available (X11), otherwise copy is the fallback.
        if let Some(me) = &self.me {
            me.hide();
        }
        if paste {
            std::thread::spawn(move || {
                // give the focus a moment to return to the previous window
                std::thread::sleep(std::time::Duration::from_millis(120));
                xdotool_type(&content);
            });
        }
        self.query.clear();
        self.fragment_index = 0;
        self.picked = 0;
    }

    pub fn show_panel(&mut self, tx: &mut Tx) {
        self.ever_focused = false;
        self.blurred_since = None;
        // Behavioral settings live-apply: action mode and clipboard restore
        // are re-read on every invocation. The accelerator and enable toggle
        // stay restart-bound because hotkey registration happens once at
        // process start.
        if let Ok(store) = scripta_core::PreferencesStore::open_default() {
            let preferences = store.preferences();
            self.action_mode = preferences.global_picker_action_mode.clone();
            self.restore_clipboard = preferences.global_picker_restore_clipboard;
        }
        self.query.focused = true;
        // The panel window is not drawing yet when the shortcut fires: the
        // focus request must wait for the first build that shows the input.
        tx.focus_when_shown("picker-query", false);
        self.reload_vault();
        self.flash_copied = false;
        self.refresh_results();
        self.reset_fragment_to_last_used();
        if let Some(me) = &self.me {
            // Upstream places the panel on the display under the cursor
            // (`screen.getDisplayNearestPoint`), centered horizontally at 20%
            // of the display's height.
            let margin = rune::displays()
                .first()
                .map(|display| display.size.1 as f32 / display.scale as f32 * 0.2)
                .unwrap_or(150.0);
            me.place(
                DisplayTarget::UnderPointer,
                OverlayPlacement::Edge {
                    edge: ScreenEdge::Top,
                    margin,
                    align: Align::Center,
                    inset: 0.0,
                },
            );
            me.open();
        }
    }
}

/// Substring scoring approximating upstream's palette ordering: name matches
/// beat description, which beats fragment labels, which beats content.
fn match_score(snippet: &Snippet, needle: &str) -> Option<f64> {
    let name = snippet.name.to_lowercase();
    if name.contains(needle) {
        return Some(2.0 - (name.len() as f64 / 1000.0).min(1.0));
    }
    if let Some(description) = &snippet.description
        && description.to_lowercase().contains(needle)
    {
        return Some(1.5);
    }
    for fragment in &snippet.fragments {
        if fragment.label.to_lowercase().contains(needle) {
            return Some(1.2);
        }
    }
    for fragment in &snippet.fragments {
        if fragment.value.to_lowercase().contains(needle) {
            return Some(0.8);
        }
    }
    None
}

pub fn xdotool_available() -> bool {
    std::process::Command::new("which")
        .arg("xdotool")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn xdotool_type(content: &str) {
    let _ = std::process::Command::new("xdotool")
        .arg("type")
        .arg("--delay")
        .arg("12")
        .arg("--")
        .arg(content)
        .status();
}

pub fn picker_on_key(s: &mut PickerState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Escape => {
            s.query.clear();
            tx.close_window();
            true
        }
        Key::Down if !s.results.is_empty() => {
            s.picked = (s.picked + 1).min(s.results.len() - 1);
            s.reset_fragment_to_last_used();
            true
        }
        Key::Up if !s.results.is_empty() => {
            s.picked = s.picked.saturating_sub(1);
            s.reset_fragment_to_last_used();
            true
        }
        Key::Tab => {
            if let Some(snippet) = s.picked_snippet()
                && snippet.fragments.len() > 1
            {
                s.fragment_index = (s.fragment_index + 1) % snippet.fragments.len();
            }
            true
        }
        Key::Enter => {
            s.execute(tx);
            true
        }
        _ => false,
    }
}

pub fn picker_view(s: &PickerState, _cx: &mut rune::Cx<PickerState>) -> El {
    let mut list = col().key("picker-results").w_full().grow(1.0).gap(1.0);
    if s.results.is_empty() {
        list = list.child(
            row().key("picker-empty").h(40.0).center().child(
                text(if s.query.text.trim().is_empty() {
                    "No snippets yet"
                } else {
                    "No matching snippets"
                })
                .font(type_::BODY)
                .color(MC.faint),
            ),
        );
    }
    for (index, hit) in s.results.iter().take(10).enumerate() {
        let Some(vault) = &s.vault else { break };
        let Some(snippet) = vault.snippet(hit.snippet_id) else {
            continue;
        };
        let active = index == s.picked;
        let frequent = s.usage.iter().any(|entry| entry.snippet_id == hit.snippet_id);
        let fragment_meta = snippet
            .fragments
            .first()
            .map(|fragment| fragment.language.clone())
            .unwrap_or_default();
        list = list.child(
            row()
                .key(format!("picker-result-{}", hit.snippet_id))
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .radius(5.0)
                .fill(if active { MC.selected } else { Color::TRANSPARENT })
                .child(
                    text(snippet.name.clone())
                        .font(type_::BODY)
                        .color(if active { MC.text_strong } else { MC.text })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(if frequent { "frequent" } else { "" })
                        .font(type_::LABEL)
                        .color(MC.accent),
                )
                .child(text(fragment_meta).font(type_::LABEL).color(MC.faint)),
        );
    }

    let fragment_line = s
        .picked_snippet()
        .and_then(|snippet| {
            if snippet.fragments.is_empty() {
                return None;
            }
            let index = s.fragment_index.min(snippet.fragments.len() - 1);
            let fragment = &snippet.fragments[index];
            Some(if snippet.fragments.len() > 1 {
                format!("{} · fragment {}/{}", fragment.label, index + 1, snippet.fragments.len())
            } else {
                fragment.label.clone()
            })
        })
        .unwrap_or_default();

    col()
        .key("picker-root")
        .w(PICKER_WIDTH_F32)
        .h(PICKER_HEIGHT_F32)
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .radius(9.0)
        .child(
            text_input(&s.query, type_::BODY)
                .key("picker-query")
                .label("Snippet search")
                .placeholder("Search snippets…", MC.faint)
                .single_line()
                .color(MC.text)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .w_full()
                .h(34.0)
                .px(9.0)
                .fill(MC.editor)
                .radius(6.0)
                .on_edit(|s: &mut PickerState| &mut s.query)
                .on_input_change(|s: &mut PickerState, _: &mut Tx| {
                    s.picked = 0;
                    s.refresh_results();
                    s.reset_fragment_to_last_used();
                })
                .on_submit(|s: &mut PickerState, tx: &mut Tx| s.execute(tx)),
        )
        .child(list)
        .child(
            row()
                .key("picker-footer")
                .w_full()
                .h(18.0)
                .center_y()
                .gap(8.0)
                .child(text(fragment_line).font(type_::LABEL).color(MC.muted).grow(1.0).truncate())
                .child(
                    text(if s.flash_copied { "Copied" } else { "↑↓ select · Tab fragment · ↵ copy · esc close" })
                        .font(type_::LABEL)
                        .color(if s.flash_copied { MC.success } else { MC.faint }),
                ),
        )
        .into()
}

/// massCode's 150ms blur grace, enforced from the frame poll: a focus loss
/// only closes the panel once it has persisted past the grace window.
pub fn picker_poll(s: &mut PickerState, _clock: f64, tx: &mut Tx) -> bool {
    // Hidden windows only poll when woken, so the preferences watch re-arms
    // its own one-second wake on every pass — that keeps hotkey live-apply
    // working while the panel has never been shown.
    tx.wake_after_key(rune::WakeKey::new(1), std::time::Duration::from_millis(1000));
    if let Some(since) = s.blurred_since
        && app_now_ms().saturating_sub(since) >= 150
    {
        s.blurred_since = None;
        tx.close_window();
    }
    let now = app_now_ms();
    if now.saturating_sub(s.prefs_last_poll_ms) >= 1000 {
        s.prefs_last_poll_ms = now;
        let prefs_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/preferences.json");
        let mtime = std::fs::metadata(&prefs_path)
            .and_then(|meta| meta.modified())
            .ok();
        if mtime != s.prefs_mtime {
            s.prefs_mtime = mtime;
            s.apply_hotkey_prefs();
        }
    }
    false
}
