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


    /// upstream useHttpVariableInspection layers: folder chain root→leaf with
    /// collection/folder scopes, then the active environment (secret values
    /// masked), then the session layer with all values masked
    pub(crate) fn http_variable_layers(&self) -> Vec<scripta_core::http_variable_inspection::VariableLayer> {
        use scripta_core::http_variable_inspection::{VariableLayer, VariableScope};
        let mut layers = Vec::new();
        let folder_context = if self.http_folder_panel_open {
            self.http_selected_folder
        } else {
            self.http_selected
                .and_then(|id| self.http_snap.request(id))
                .and_then(|request| request.folder_id)
        };
        if let Ok(Some(resolution)) = self.service().with_http(|v| v.resolve_collection(folder_context)) {
            for scope in &resolution.scopes {
                let folder = self.http_snap.folders().iter().find(|folder| folder.id == scope.id);
                let Some(folder) = folder else { continue };
                let values = scope
                    .config
                    .as_ref()
                    .map(|config| {
                        config
                            .variables
                            .iter()
                            .filter(|row| row.enabled != Some(false) && !row.key.trim().is_empty())
                            .map(|row| (row.key.clone(), row.value.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                layers.push(VariableLayer {
                    scope: if folder.parent_id.is_none() {
                        VariableScope::Collection
                    } else {
                        VariableScope::Folder
                    },
                    label: folder.name.clone(),
                    folder_id: Some(folder.id),
                    values,
                });
            }
        }
        if let Some(active_id) = self.http_snap.active_environment_id() {
            if let Some(environment) = self.http_snap.environments().iter().find(|env| env.id == active_id) {
                let values = environment
                    .variables
                    .iter()
                    .map(|(key, value)| {
                        let value = if environment.secret_keys.contains(key) {
                            "••••••".to_string()
                        } else {
                            value.clone()
                        };
                        (key.clone(), value)
                    })
                    .collect();
                layers.push(VariableLayer {
                    scope: VariableScope::Environment,
                    label: environment.name.clone(),
                    folder_id: None,
                    values,
                });
            }
        }
        layers.push(VariableLayer {
            scope: VariableScope::Session,
            label: "Session".into(),
            folder_id: None,
            // upstream masks every session value in the inspector
            values: self
                .http_snap
                .session_variables()
                .keys()
                .map(|key| (key.clone(), "••••••".to_string()))
                .collect(),
        });
        layers
    }

    /// upstream useHttpVariableInspection used: `{{variable}}` references across
    /// the draft url/body, enabled header/query values, text form values and
    /// auth credential fields
    pub(crate) fn http_used_variables(&self) -> Vec<String> {
        let mut inputs: Vec<String> = vec![
            self.http_url_edit.text.clone(),
            self.http_body_edit.text.clone(),
            self.http_auth_token_edit.text.clone(),
            self.http_auth_username_edit.text.clone(),
            self.http_auth_password_edit.text.clone(),
        ];
        for kind in [HttpTableKind::Params, HttpTableKind::Headers, HttpTableKind::FormData] {
            for entry in self.http_table_entries(kind) {
                if entry.enabled != Some(false) {
                    inputs.push(entry.value.clone());
                }
            }
        }
        let refs: Vec<&str> = inputs.iter().map(String::as_str).collect();
        scripta_core::http_variable_inspection::referenced_variables(&refs)
    }

    pub(crate) fn set_http_folder_icon(&mut self, id: Id, icon: Option<String>) {
        let previous = self
            .http_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .and_then(|folder| folder.icon.clone());
        if let Some(previous) = previous.as_deref()
            && scripta_core::folder_icons::is_custom_value(previous)
            && icon.as_deref() != Some(previous)
        {
            scripta_core::folder_icons::remove_custom_folder_icon(&self.svc_http(|v| Ok(v.folder_dir(id))).unwrap_or_default());
        }
        match self.svc_http(|v| v.update_folder(
            id,
            scripta_core::HttpFolderPatch {
                icon: Some(icon),
                ..scripta_core::HttpFolderPatch::default()
            },
        )) {
            Ok(()) => self.status = "Collection icon updated".into(),
            Err(error) => self.status = format!("Collection icon update failed: {error}"),
        }
    }

    pub(crate) fn choose_http_folder_icon_image(&mut self, id: Id, tx: &mut Tx) {
        tx.pick_files(
            FileDialogOptions {
                title: "Choose collection icon image".into(),
                filters: vec![(
                    "Images".into(),
                    vec!["png".into(), "jpg".into(), "jpeg".into()],
                )],
                ..FileDialogOptions::default()
            },
            move |s: &mut State, result, _: &mut Tx| {
                let file = match result {
                    Ok(Some(mut files)) if !files.is_empty() => files.remove(0),
                    Ok(_) => return,
                    Err(error) => {
                        s.status = format!("Icon dialog failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let bytes = match file.read_bytes() {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        s.status = format!("Icon read failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                match scripta_core::folder_icons::write_custom_folder_icon(
                    &s.svc_http(|v| Ok(v.folder_dir(id))).unwrap_or_default(),
                    &bytes,
                ) {
                    Ok(value) => s.set_http_folder_icon(id, Some(value)),
                    Err(error) => s.status = format!("Collection icon write failed: {error}"),
                }
            },
        );
    }

    pub(crate) fn http_request_matches(&self, request: &HttpRequest) -> bool {
        let needle = self.http_query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http_library_mode {
            LibraryMode::None => request.is_deleted == 0,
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

    pub(crate) fn http_request_tree_matches(&self, request: &HttpRequest) -> bool {
        let needle = self.http_query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http_library_mode {
            LibraryMode::None => request.is_deleted == 0,
            LibraryMode::Trash => request.is_deleted == 1,
            LibraryMode::Favorites => request.is_deleted == 0 && request.is_favorites == 1,
            LibraryMode::Inbox => request.is_deleted == 0,
            LibraryMode::All => request.is_deleted == 0,
        };
        search_matches && mode_matches
    }

    pub(crate) fn load_http_editor(&mut self) {
        self.refresh_snapshots();
        if self.http_selected.is_none() {
            self.http_selected = self
                .http_snap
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
            self.http_transport_protocol_version = transport
                .and_then(|transport| transport.get("protocolVersion"))
                .and_then(serde_yaml::Value::as_str)
                .map_or(0, |value| if value == "http2" { 2 } else { 1 });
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
            self.http_form_description_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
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
            self.http_param_description_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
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
            self.http_header_description_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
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
            self.http_param_description_edits.clear();
            self.http_header_description_edits.clear();
            self.http_form_description_edits.clear();
        }
        self.http_dirty = false;
        self.http_dirty_deadline = None;
    }

    pub(crate) fn select_http_request(&mut self, id: Id) {
        if self.http_ws_request_id.is_some_and(|active| active != id) {
            self.close_http_websocket();
        }
        if self.http_collection_dirty {
            self.save_http_collection_config();
        }
        if self.http_dirty {
            self.save_http_current();
        }
        self.http_folder_panel_open = false;
        self.http_selected = Some(id);
        self.load_http_editor();
        self.persist_ui();
    }

    pub(crate) fn select_http_folder(&mut self, id: Option<Id>) {
        if self.http_collection_dirty {
            self.save_http_collection_config();
        }
        self.http_selected_folder = id;
        self.http_library_mode = LibraryMode::All;
        self.http_folder_panel_open = id.is_some();
        // upstream useHttpCollection: the editor always reopens on the overview tab
        self.http_collection_tab = 0;
        self.http_runner_prepared_folder = None;
        self.http_runner_prepared.clear();
        self.http_runner_context = None;
        self.http_runner_results.clear();
        self.load_http_collection_editor();
        self.ensure_http_selection();
        self.persist_ui();
    }

    // Upstream `validation()` in http/tree/Live.vue: entry-name validation first,
    // then a case-insensitive sibling conflict across requests and folders.
    pub(crate) fn http_rename_validation(&self) -> Option<String> {
        let (is_folder, id) = self.http_rename_target?;
        let text = self.http_rename_edit.text.trim();
        if let Some(message) = scripta_core::entry_name::validate_entry_name_message(text) {
            return Some(message);
        }
        let parent = if is_folder {
            self.http_snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.parent_id)?
        } else {
            self.http_snap.request(id)?.folder_id
        };
        let lower = text.to_lowercase();
        let conflict = self.http_snap.folders().iter().any(|folder| {
            !(is_folder && folder.id == id)
                && folder.parent_id == parent
                && folder.name.trim().to_lowercase() == lower
        }) || self.http_snap.requests().iter().any(|request| {
            !(!is_folder && request.id == id)
                && request.is_deleted == 0
                && request.folder_id == parent
                && request.name.trim().to_lowercase() == lower
        });
        if conflict {
            return Some(scripta_core::entry_name::entry_name_conflict_message(
                if is_folder { "folder" } else { "request" },
            ));
        }
        None
    }

    pub(crate) fn select_http_library(&mut self, mode: LibraryMode) {
        if self.http_collection_dirty {
            self.save_http_collection_config();
        }
        self.http_library_mode = mode;
        self.http_selected_folder = None;
        self.http_folder_panel_open = false;
        self.http_runner_prepared_folder = None;
        self.http_runner_prepared.clear();
        self.http_runner_context = None;
        self.http_runner_results.clear();
        self.ensure_http_selection();
    }

    pub(crate) fn load_http_collection_editor(&mut self) {
        // upstream useHttpCollection: the structured collection editor edits a
        // draft of the folder's collection config; scripta reuses the request
        // editing scratch vectors since the two editors never show at once
        let folder = self.http_selected_folder.and_then(|id| {
            self.http_snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .cloned()
        });
        let config = folder
            .as_ref()
            .and_then(|folder| folder.collection_config.clone())
            .and_then(|value| {
                serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(value).ok()
            });
        let parent = folder.as_ref().and_then(|folder| folder.parent_id);
        // upstream: a fresh collection auth defaults to inherit inside a parent
        // folder and none at the root
        let default_auth = if parent.is_some() { "inherit" } else { "none" };
        let load_entries = |entries: &[scripta_core::HttpKeyValue]| {
            (
                entries
                    .iter()
                    .map(|entry| TextEdit::new(entry.key.clone()))
                    .collect::<Vec<_>>(),
                entries
                    .iter()
                    .map(|entry| TextEdit::new(entry.value.clone()))
                    .collect::<Vec<_>>(),
                entries
                    .iter()
                    .map(|entry| entry.enabled.unwrap_or(true))
                    .collect::<Vec<_>>(),
                entries
                    .iter()
                    .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
                    .collect::<Vec<_>>(),
            )
        };
        let empty: Vec<scripta_core::HttpKeyValue> = Vec::new();
        let headers = config.as_ref().map_or(&empty, |config| &config.headers);
        let (keys, values, enabled, descriptions) = load_entries(headers);
        self.http_header_key_edits = keys;
        self.http_header_value_edits = values;
        self.http_header_enabled = enabled;
        self.http_header_description_edits = descriptions;
        let variables = config.as_ref().map_or(&empty, |config| &config.variables);
        let (keys, values, enabled, descriptions) = load_entries(variables);
        self.http_param_key_edits = keys;
        self.http_param_value_edits = values;
        self.http_param_enabled = enabled;
        self.http_param_description_edits = descriptions;
        let auth = config.as_ref().map(|config| config.auth.clone());
        self.http_auth_kind = auth
            .as_ref()
            .map(|auth| auth.kind.clone())
            .unwrap_or_else(|| default_auth.into());
        self.http_auth_token_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.token.clone())
                .unwrap_or_default(),
        );
        self.http_auth_username_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.username.clone())
                .unwrap_or_default(),
        );
        self.http_auth_password_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.password.clone())
                .unwrap_or_default(),
        );
        self.http_auth_key_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.key.clone())
                .unwrap_or_default(),
        );
        self.http_auth_value_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.value.clone())
                .unwrap_or_default(),
        );
        self.http_auth_location_query =
            auth.as_ref().and_then(|auth| auth.location.as_deref()) == Some("query");
        let runtime = config.as_ref().and_then(|config| config.runtime.clone());
        let (pre_script, post_script) = scripta_core::read_http_runtime_scripts(runtime.as_ref());
        self.http_pre_script_edit.replace_text(pre_script);
        self.http_post_script_edit.replace_text(post_script);
        let (extractions, assertions) = scripta_core::read_http_runtime_rules(runtime.as_ref());
        self.http_extraction_name_edits = extractions
            .iter()
            .map(|rule| TextEdit::new(rule.name.clone()))
            .collect();
        self.http_extraction_source = extractions.iter().map(|rule| rule.source.clone()).collect();
        self.http_extraction_path_edits = extractions
            .iter()
            .map(|rule| TextEdit::new(rule.path.clone()))
            .collect();
        self.http_assertion_name_edits = assertions
            .iter()
            .map(|rule| TextEdit::new(rule.name.clone()))
            .collect();
        self.http_assertion_source = assertions.iter().map(|rule| rule.source.clone()).collect();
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
                        .map(|expected| expected.to_string())
                        .unwrap_or_default(),
                )
            })
            .collect();
        self.http_collection_doc_edit.replace_text(
            config
                .as_ref()
                .map(|config| config.documentation.clone())
                .unwrap_or_default(),
        );
        // keep the legacy yaml buffer roughly in sync for any latent readers
        let source = folder
            .as_ref()
            .and_then(|folder| folder.collection_config.as_ref())
            .and_then(|config| serde_yaml::to_string(config).ok())
            .unwrap_or_default();
        self.http_collection_config_edit.replace_text(source);
        self.http_collection_dirty = false;
        self.http_collection_dirty_deadline = None;
    }

    pub(crate) fn load_http_graphql_draft_fields(&mut self) {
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

    pub(crate) fn http_table_entries(&self, kind: HttpTableKind) -> Vec<scripta_core::HttpKeyValue> {
        match kind {
            HttpTableKind::Params => Self::collect_http_entries(
                &self.http_param_key_edits,
                &self.http_param_value_edits,
                &self.http_param_enabled,
                &self.http_param_description_edits,
            ),
            HttpTableKind::Headers => Self::collect_http_entries(
                &self.http_header_key_edits,
                &self.http_header_value_edits,
                &self.http_header_enabled,
                &self.http_header_description_edits,
            ),
            HttpTableKind::FormData => self
                .collect_http_form_entries()
                .iter()
                .map(|entry| scripta_core::HttpKeyValue {
                    key: entry.key.clone(),
                    value: entry.value.clone(),
                    enabled: entry.enabled,
                    description: entry.description.clone(),
                })
                .collect(),
        }
    }

    pub(crate) fn http_script_trust_file() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/http-script-trust.json")
    }

    pub(crate) fn http_script_key(&self, subject: &str, id: Id, created_at: u64) -> String {
        let root = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        Self::sha256_text(&format!(
            "masscode-script-trust:{}:{subject}:{id}:{created_at}",
            root.display()
        ))
    }

    pub(crate) fn http_script_grant(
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

    pub(crate) fn http_script_subjects(
        &self,
        request: &HttpRequest,
    ) -> Vec<(String, Id, u64, (String, String))> {
        let mut subjects = Vec::new();
        if let Ok(Some(collection)) = self.service().with_http(|v| v.resolve_collection(request.folder_id)) {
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

    pub(crate) fn http_request_scripts_are_trusted(&self, request: &HttpRequest) -> bool {
        let grants = std::fs::read_to_string(Self::http_script_trust_file())
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        let scripts = scripta_core::read_http_runtime_scripts(request.runtime.as_ref());
        self.http_script_grant(&grants, "request", request.id, request.created_at, &scripts)
    }

    pub(crate) fn http_scripts_are_trusted(&self, request: &HttpRequest) -> bool {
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

    pub(crate) fn http_collection_scripts(&self, id: Id) -> Option<(u64, (String, String))> {
        let folder = self.http_snap.folders().iter().find(|folder| folder.id == id)?;
        let config = folder.collection_config.as_ref()?;
        Some((
            folder.created_at,
            scripta_core::read_http_runtime_scripts(config.get("runtime")),
        ))
    }

    pub(crate) fn http_collection_scripts_are_trusted(&self, id: Id) -> bool {
        let Some((created_at, scripts)) = self.http_collection_scripts(id) else {
            return false;
        };
        let grants = std::fs::read_to_string(Self::http_script_trust_file())
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
            .unwrap_or_default();
        self.http_script_grant(&grants, "collection", id, created_at, &scripts)
    }

    pub(crate) fn http_folder_path(&self, folder_id: Option<Id>) -> String {
        let mut parts = Vec::new();
        let mut current = folder_id;
        for _ in 0..64 {
            let Some(id) = current else { break };
            let Some(folder) = self.http_snap.folders().iter().find(|folder| folder.id == id) else {
                break;
            };
            parts.push(folder.name.clone());
            current = folder.parent_id;
        }
        parts.reverse();
        parts.join(" / ")
    }

    pub(crate) fn cancel_http_collection(&mut self) {
        if let Some(cancel) = &self.http_runner_cancel {
            cancel.store(true, Ordering::Relaxed);
            self.status = "Cancelling collection run…".into();
        } else {
            self.status = "No collection run in flight".into();
        }
    }

    pub(crate) fn load_http_environment_editor(&mut self) {
        self.refresh_snapshots();
        let environment = self.http_snap.active_environment_id().and_then(|id| {
            self.http_snap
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

    pub(crate) fn http_secret_entry(&self, key: &str) -> std::result::Result<keyring::Entry, String> {
        let id = self
            .http_snap
            .active_environment_id()
            .ok_or_else(|| "no active environment".to_string())?;
        let environment = self
            .http_snap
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

    pub(crate) fn delete_http_secret(&self, key: &str) {
        if let Ok(entry) = self.http_secret_entry(key) {
            let _ = entry.delete_credential();
        }
    }

    pub(crate) fn select_http_history_dialog_tab(&mut self, request_tab: bool) {
        self.http_history_dialog_request_tab = request_tab;
        if let Some((_, snapshot)) = &self.http_history_dialog {
            self.http_history_dialog_edit
                .replace_text(http_history_snapshot_content(request_tab, snapshot));
        }
    }

    pub(crate) fn delete_http_environment(&mut self, id: Id) {
        match self.svc_http(|v| v.delete_environment(id)) {
            Ok(()) => {
                self.load_http_environment_editor();
                self.status = "Environment deleted".into();
            }
            Err(error) => self.status = format!("Environment delete failed: {error}"),
        }
    }

    pub(crate) fn create_http_environment(&mut self) {
        match self
            .service().with_http(|v| v.create_environment("New environment", BTreeMap::new()))
        {
            Ok(id) => {
                let _ = self.svc_http(|v| v.select_environment(Some(id)));
                self.load_http_environment_editor();
                self.status = "Environment created".into();
            }
            Err(error) => self.status = format!("Environment create failed: {error}"),
        }
    }

    pub(crate) fn delete_http_folder(&mut self, id: Id) {
        match self.svc_http(|v| v.delete_folder(id)) {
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

    pub(crate) fn move_http_request_to_folder(&mut self, id: Id, folder_id: Option<Id>) {
        if let Err(error) = self.svc_http(|v| v.update_request(
            id,
            scripta_core::HttpRequestPatch {
                folder_id: Some(folder_id),
                ..scripta_core::HttpRequestPatch::default()
            },
        )) {
            self.status = format!("Move request failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    pub(crate) fn http_preview_source(&self) -> Option<(HttpRequest, BTreeMap<String, String>)> {
        let id = self.http_selected?;
        let request = self.http_snap.request(id)?.clone();
        let collection = self.service().with_http(|v| v.resolve_collection(request.folder_id)).ok()?;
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

    pub(crate) fn http_websocket_materialize(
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
        let Some(request) = self.http_snap.request(id).cloned() else {
            return Err("Select a WebSocket request".into());
        };
        let collection = self
            .service().with_http(|v| v.resolve_collection(request.folder_id))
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

    pub(crate) fn http_cookie_fields_from_editor(&self) -> scripta_core::HttpCookieFields {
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

    pub(crate) fn set_http_cookie_raw_mode(&mut self, raw_mode: bool) {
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

    pub(crate) fn delete_http_cookie(&mut self, index: usize) {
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

    pub(crate) fn send_http_websocket_message(&mut self) {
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

    pub(crate) fn cancel_http_request(&mut self) {
        if let Some(flag) = self.http_cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // abandon the worker: its late result is discarded through the dropped
        // receiver, so the UI can fire new requests immediately
        self.http_response_receiver = None;
        self.status = "Request cancelled".into();
    }

    pub(crate) fn send_http_request(&mut self) {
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
        let Some(request) = self.http_snap.request(id).cloned() else {
            return;
        };
        let collection = match self.svc_http(|v| v.resolve_collection(request.folder_id)) {
            Ok(collection) => collection,
            Err(error) => {
                self.status = format!("Collection resolution failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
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
            .http_snap
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http_snap.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if let Some(active) = self.http_snap.active_environment_id().and_then(|id| {
            self.http_snap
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
        let cancel = Arc::new(AtomicBool::new(false));
        self.http_cancel = Some(cancel.clone());
        // upstream increments the sent counter as the execution starts
        self.donation_sent();
        // upstream's network capture: the console entry appears the moment the
        // wire request starts (pending), then updates in place on completion
        let pending_entry = append_console_entry_pending(
            "log",
            "network",
            format!("{} {}", effective_request.method, effective_request.url),
            String::new(),
            None,
            None,
            true,
        );
        self.http_pending_console_entry = (pending_entry != 0).then_some(pending_entry);
        let sse_state = Arc::new(scripta_core::SseStreamState::default());
        self.http_sse = Some(sse_state.clone());
        self.http_sse_switched = false;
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
                cancel: Some(cancel),
                post_response_order,
                sse: Some(sse_state),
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
}
