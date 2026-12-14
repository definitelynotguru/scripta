//! Application preferences stored outside the user's Markdown vault.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppPreferences {
    /// Upstream `storage.vaultPath`: empty means the platform default
    /// (`~/.local/share/scripta/markdown-vault`).
    #[serde(default)]
    pub vault_path: String,
    pub http_timeout_ms: u64,
    pub http_max_redirects: u32,
    pub http_follow_redirects: bool,
    pub http_skip_certificate_verification: bool,
    pub http_encode_url: bool,
    pub http_preview_format: String,
    pub http_wrap_lines: bool,
    pub http_auto_switch_to_response: bool,
    pub http_history_limit: u32,
    pub show_snippet_descriptions: bool,
    pub editor_font_size: f32,
    pub editor_font_family: String,
    pub editor_tab_size: u32,
    pub editor_wrap: bool,
    pub editor_match_brackets: bool,
    pub editor_highlight_line: bool,
    pub notes_dashboard_stats: bool,
    pub notes_dashboard_graph_preview: bool,
    pub notes_dashboard_activity_heatmap: bool,
    pub notes_dashboard_recent: bool,
    pub notes_dashboard_top_linked: bool,
    pub tasks_auto_cleanup_completed: String,
    pub notes_last_tasks_cleanup_at: u64,
    pub compact_list_mode: bool,
    pub notes_editor_font_size: f32,
    pub notes_editor_font_family: String,
    pub notes_editor_code_font_family: String,
    pub notes_editor_line_height: f32,
    pub notes_editor_limit_width: bool,
    pub notes_editor_wrap_tables: bool,
    pub notes_editor_line_numbers: bool,
    pub notes_editor_indent_size: u32,
    pub api_port: u32,
    pub api_integrations_enabled: bool,
    pub api_mcp_enabled: bool,
    pub api_mcp_allow_edits: bool,
    pub theme: String,
    pub updates_auto_check: bool,
    /// massCode `notifications.lastNotifiedUpdateVersion`: automatic checks report
    /// each available version once, manual checks always report.
    #[serde(default)]
    pub last_notified_update_version: String,
    pub semantic_search_enabled: bool,
    /// massCode `appearance.dateFormat`: one of locale/dd.MM.yyyy/MM/dd/yyyy/dd/MM/yyyy/yyyy-MM-dd.
    pub date_format: String,
    /// massCode `appearance.communityTheme`; empty means the built-in palette.
    pub community_theme: String,
    /// massCode `appearance.lightTheme`: community theme id applied in the
    /// light slot while the theme follows the system; empty means built-in.
    pub light_theme: String,
    /// massCode `appearance.darkTheme`; empty means built-in.
    pub dark_theme: String,
    /// massCode `localization.locale`; empty means follow the system language.
    pub localization_locale: String,
    pub api_integrations_token_hash: Option<String>,
    pub api_integrations_token_preview: Option<String>,
    pub math_locale: String,
    pub math_decimal_places: u32,
    pub math_date_format: String,
    /// massCode `globalPicker.enabled`: register the system-wide hotkey.
    pub global_picker_enabled: bool,
    /// massCode `globalPicker.shortcut` (default Alt+Shift+Space).
    pub global_picker_shortcut: String,
    /// massCode `globalPicker.actionMode`: copy or paste.
    pub global_picker_action_mode: String,
    /// massCode `globalPicker.restoreClipboard`: restore the prior clipboard
    /// contents after a paste execution.
    pub global_picker_restore_clipboard: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            vault_path: String::new(),
            http_timeout_ms: 30_000,
            http_max_redirects: 5,
            http_follow_redirects: true,
            http_skip_certificate_verification: false,
            http_encode_url: true,
            http_preview_format: "http".into(),
            http_wrap_lines: true,
            http_auto_switch_to_response: true,
            http_history_limit: 20,
            show_snippet_descriptions: false,
            editor_font_size: 14.0,
            editor_font_family: "SF Mono, Consolas, Menlo, Ubuntu Mono, monospace".into(),
            editor_tab_size: 4,
            editor_wrap: false,
            editor_match_brackets: true,
            editor_highlight_line: false,
            notes_dashboard_stats: true,
            notes_dashboard_graph_preview: true,
            notes_dashboard_activity_heatmap: true,
            notes_dashboard_recent: true,
            notes_dashboard_top_linked: true,
            tasks_auto_cleanup_completed: "never".into(),
            notes_last_tasks_cleanup_at: 0,
            compact_list_mode: false,
            notes_editor_font_size: 14.0,
            notes_editor_font_family: "system-ui, -apple-system, sans-serif".into(),
            notes_editor_code_font_family: "SF Mono, Consolas, Menlo, Ubuntu Mono, monospace"
                .into(),
            notes_editor_line_height: 1.54,
            notes_editor_limit_width: true,
            notes_editor_wrap_tables: false,
            notes_editor_line_numbers: false,
            notes_editor_indent_size: 2,
            api_port: 4321,
            api_integrations_enabled: false,
            api_mcp_enabled: false,
            api_mcp_allow_edits: false,
            theme: "auto".into(),
            date_format: "locale".into(),
            updates_auto_check: true,
            last_notified_update_version: String::new(),
            semantic_search_enabled: false,
            community_theme: String::new(),
            light_theme: String::new(),
            dark_theme: String::new(),
            localization_locale: String::new(),
            api_integrations_token_hash: None,
            api_integrations_token_preview: None,
            math_locale: "en-US".into(),
            math_decimal_places: 6,
            math_date_format: "numeric".into(),
            global_picker_enabled: false,
            global_picker_shortcut: crate::DEFAULT_GLOBAL_PICKER_SHORTCUT.into(),
            global_picker_action_mode: "copy".into(),
            global_picker_restore_clipboard: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PreferencesStore {
    path: PathBuf,
    preferences: AppPreferences,
}

impl PreferencesStore {
    /// Open a preferences store at an explicit path.
    ///
    /// # Errors
    /// Returns an error when an existing file cannot be read or parsed.
    pub fn open_at(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let preferences = match fs::read_to_string(&path) {
            Ok(source) => serde_json::from_str(&source)
                .map_err(|error| CoreError::Parse(format!("invalid preferences: {error}")))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppPreferences::default(),
            Err(error) => return Err(CoreError::io(&path, error)),
        };
        Ok(Self { path, preferences })
    }

    /// Open the platform-user preferences store used by the desktop app.
    ///
    /// # Errors
    /// Returns an error when an existing file cannot be read or parsed.
    pub fn open_default() -> Result<Self> {
        let path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/preferences.json");
        Self::open_at(path)
    }

    pub fn preferences(&self) -> &AppPreferences {
        &self.preferences
    }

    /// Mutate and atomically persist preferences.
    ///
    /// # Errors
    /// Returns serialization or filesystem errors.
    pub fn update(&mut self, mutate: impl FnOnce(&mut AppPreferences)) -> Result<()> {
        mutate(&mut self.preferences);
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        let json = serde_json::to_string_pretty(&self.preferences)
            .map_err(|error| CoreError::Serialize(error.to_string()))?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, json).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &self.path).map_err(|error| CoreError::io(&self.path, error))?;
        Ok(())
    }
}
