//! Feature actions extracted from the monolithic impl State block in main.rs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;
use crate::note_links::*;
use crate::notes_detail_ui::*;
use crate::note_editor_ui::*;
use crate::http_ui::*;
use crate::drawings_ui::*;
use crate::settings_ui::*;
use crate::devtools_ui::*;
use crate::overlays_ui::*;
use crate::snippet_list_ui::*;
use crate::editor_render::*;
use crate::editor_chrome::*;
use crate::syntax_highlight::*;
use crate::menu_actions::*;
use crate::poll_loop::*;
use crate::tool_logic::*;
use crate::ai_panel_ui::*;

impl State {


    pub(crate) fn toggle_primary_sidebar(&mut self) {
        let next = if self.active_layout_mode() == LayoutMode::AllPanels {
            LayoutMode::ListEditor
        } else {
            LayoutMode::AllPanels
        };
        self.set_layout_mode(next);
    }

    pub(crate) fn update_preferences(&mut self, mutate: impl FnOnce(&mut scripta_core::AppPreferences)) {
        if let Err(error) = self.preferences.update(mutate) {
            self.status = format!("Preferences save failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
        let history_limit = self.preferences.preferences().http_history_limit;
        self.svc_http(|v| Ok(v.set_history_limit(history_limit)));
    }

    pub(crate) fn sync_api_integration_config(&self) {
        let preferences = self.preferences.preferences();
        *self.api_integration.lock().expect("API integration config") = api::ApiIntegrationConfig {
            enabled: preferences.api_integrations_enabled,
            token_hash: preferences.api_integrations_token_hash.clone(),
        };
    }

    pub(crate) fn sync_mcp_config(&self) {
        let preferences = self.preferences.preferences();
        *self.mcp_config.lock().expect("MCP config") = mcp::McpConfig {
            enabled: preferences.api_mcp_enabled,
            allow_edits: preferences.api_mcp_allow_edits,
        };
    }

    pub(crate) fn toggle_api_mcp(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_mcp_enabled = !preferences.api_mcp_enabled;
        });
        self.sync_mcp_config();
    }

    pub(crate) fn toggle_api_mcp_edits(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_mcp_allow_edits = !preferences.api_mcp_allow_edits;
        });
        self.sync_mcp_config();
    }

    pub(crate) fn set_theme(&mut self, theme: &'static str, tx: &mut Tx) {
        self.update_preferences(move |preferences| {
            preferences.theme = theme.into();
        });
        tx.set_color_scheme(match theme {
            "light" => rune::ColorScheme::Light,
            "dark" => rune::ColorScheme::Dark,
            _ => rune::ColorScheme::System,
        });
    }

    pub(crate) fn save_api_settings(&mut self) {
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

    pub(crate) fn toggle_api_integrations(&mut self) {
        self.update_preferences(|preferences| {
            preferences.api_integrations_enabled = !preferences.api_integrations_enabled;
        });
        self.sync_api_integration_config();
    }

    pub(crate) fn generate_api_token(&mut self) {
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

    pub(crate) fn revoke_api_token(&mut self) {
        self.generated_api_token.clear();
        self.update_preferences(|preferences| {
            preferences.api_integrations_enabled = false;
            preferences.api_integrations_token_hash = None;
            preferences.api_integrations_token_preview = None;
        });
        self.sync_api_integration_config();
        self.status = "API integration token revoked".into();
    }

    pub(crate) fn save_editor_settings(&mut self) {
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

    pub(crate) fn toggle_editor_wrap(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_wrap = !preferences.editor_wrap;
        });
    }

    pub(crate) fn toggle_editor_match_brackets(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_match_brackets = !preferences.editor_match_brackets;
        });
    }

    pub(crate) fn toggle_editor_highlight_line(&mut self) {
        self.update_preferences(|preferences| {
            preferences.editor_highlight_line = !preferences.editor_highlight_line;
        });
    }

    pub(crate) fn license_active(&self) -> bool {
        self.license_store
            .as_ref()
            .is_some_and(|store| store.is_active())
    }

    pub(crate) fn license_activate(&mut self) {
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

    pub(crate) fn toggle_ai_panel(&mut self) {
        self.ai.panel_open = !self.ai.panel_open;
        if self.ai.panel_open && self.ai.conversation.messages.is_empty() {
            self.ai.conversation = scripta_core::AiConversation::load();
        }
    }

    pub(crate) fn refresh_installed_themes(&mut self) {
        let Some(dir) = scripta_config_dir().map(|dir| dir.join("themes")) else {
            return;
        };
        self.community.installed = scripta_core::community_themes::CommunityThemes::open(dir)
            .map(|themes| {
                themes
                    .installed()
                    .into_iter()
                    .map(|meta| (meta.id, meta.name, meta.theme_type))
                    .collect()
            })
            .unwrap_or_default();
    }

    pub(crate) fn set_community_theme(&mut self, id: &str) {
        let owned = id.to_string();
        // Upstream: while the theme follows the system, applying a community
        // theme assigns the slot matching the theme's own type rather than a
        // global override.
        if self.preferences.preferences().theme == "auto" {
            let theme_type = self
                .community.installed
                .iter()
                .find(|(installed_id, _, _)| *installed_id == owned)
                .map(|(_, _, theme_type)| theme_type.clone())
                .or_else(|| {
                    self.community.registry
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

    pub(crate) fn browse_community_themes(&mut self) {
        if self.community.receiver.is_some() {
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
        self.community.receiver = Some(receiver);
        self.community.registry_status = "loading".into();
    }

    pub(crate) fn install_community_theme(&mut self, id: &str, expected_sha: Option<String>) {
        let Some(entry) = self
            .community.registry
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
        self.community.receiver = Some(receiver);
    }

    pub(crate) fn uninstall_community_theme(&mut self, id: &str, expected_sha: Option<String>) {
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
                    .community.registry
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

    pub(crate) fn toggle_semantic_search(&mut self) {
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

    pub(crate) fn toggle_compact_list_mode(&mut self) {
        self.update_preferences(|preferences| {
            preferences.compact_list_mode = !preferences.compact_list_mode;
        });
    }

    pub(crate) fn toggle_preferred_descriptions(&mut self) {
        self.show_description = !self.show_description;
        let visible = self.show_description;
        self.update_preferences(move |preferences| {
            preferences.show_snippet_descriptions = visible;
        });
    }

    pub(crate) fn save_settings_numbers(&mut self) {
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

    pub(crate) fn toggle_preferred_follow_redirects(&mut self) {
        let follow = !self.preferences.preferences().http_follow_redirects;
        self.update_preferences(move |preferences| {
            preferences.http_follow_redirects = follow;
        });
    }

    pub(crate) fn toggle_preferred_skip_certificate_verification(&mut self) {
        let skip = !self
            .preferences
            .preferences()
            .http_skip_certificate_verification;
        self.update_preferences(move |preferences| {
            preferences.http_skip_certificate_verification = skip;
        });
    }

    pub(crate) fn toggle_preferred_encode_url(&mut self) {
        let encode = !self.preferences.preferences().http_encode_url;
        self.update_preferences(move |preferences| {
            preferences.http_encode_url = encode;
        });
    }

    pub(crate) fn save_math_current(&mut self) {
        let Some(id) = self.math.active_sheet_id().map(str::to_string) else {
            self.math_state.dirty = false;
            self.math_state.dirty_deadline = None;
            return;
        };
        match self.math.update_sheet(&id, self.math_state.editor.text.clone()) {
            Ok(()) => {
                self.math_state.dirty = false;
                self.math_state.dirty_deadline = None;
            }
            Err(error) => self.status = format!("Math save failed: {error}"),
        }
    }

    pub(crate) fn save_command_palette_history(&mut self) {
        let path = command_palette_history_path(&self.root);
        if let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            self.status = "Command palette history save failed".into();
            return;
        }
        let history = CommandPaletteHistory {
            recent: self.palette.recent.clone(),
            usage: self.palette.usage.clone(),
        };
        if serde_json::to_vec_pretty(&history)
            .ok()
            .and_then(|bytes| std::fs::write(&path, bytes).ok())
            .is_none()
        {
            self.status = "Command palette history save failed".into();
        }
    }

    pub(crate) fn save_dirty_before_metadata(&mut self) -> bool {
        if self.dirty {
            self.save_current();
        }
        !self.dirty
    }

    pub(crate) fn save_current(&mut self) {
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

    pub(crate) fn toggle_folder_open(&mut self, id: Id) {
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

    pub(crate) fn toggle_trash(&mut self) {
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
}
