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
        let folder_context = if self.http.folder_panel_open {
            self.http.selected_folder
        } else {
            self.http.selected
                .and_then(|id| self.http.snap.request(id))
                .and_then(|request| request.folder_id)
        };
        if let Ok(Some(resolution)) = self.service().with_http(|v| v.resolve_collection(folder_context)) {
            for scope in &resolution.scopes {
                let folder = self.http.snap.folders().iter().find(|folder| folder.id == scope.id);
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
        if let Some(active_id) = self.http.snap.active_environment_id() {
            if let Some(environment) = self.http.snap.environments().iter().find(|env| env.id == active_id) {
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
                .http.snap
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
            self.http.url_edit.text.clone(),
            self.http.body_edit.text.clone(),
            self.http.auth_token_edit.text.clone(),
            self.http.auth_username_edit.text.clone(),
            self.http.auth_password_edit.text.clone(),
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
            .http.snap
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
        let needle = self.http.query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http.library_mode {
            LibraryMode::None => request.is_deleted == 0,
            LibraryMode::Trash => request.is_deleted == 1,
            LibraryMode::Favorites => request.is_deleted == 0 && request.is_favorites == 1,
            LibraryMode::Inbox => request.is_deleted == 0 && request.folder_id.is_none(),
            LibraryMode::All => request.is_deleted == 0,
        };
        let folder_matches = self
            .http.selected_folder
            .is_none_or(|id| request.folder_id == Some(id));
        search_matches && mode_matches && folder_matches
    }

    pub(crate) fn http_request_tree_matches(&self, request: &HttpRequest) -> bool {
        let needle = self.http.query.text.trim().to_lowercase();
        let search_matches = needle.is_empty()
            || request.name.to_lowercase().contains(&needle)
            || request.url.to_lowercase().contains(&needle);
        let mode_matches = match self.http.library_mode {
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
        if self.http.selected.is_none() {
            self.http.selected = self
                .http.snap
                .requests()
                .iter()
                .find(|request| request.is_deleted == 0)
                .map(|request| request.id);
        }
        if let Some(request) = self.selected_http_request().cloned() {
            let script_trusted = self.http_request_scripts_are_trusted(&request);
            self.http.name_edit.replace_text(request.name.clone());
            self.http.url_edit.replace_text(request.url);
            self.http.body_edit
                .replace_text(request.body.clone().unwrap_or_default());
            self.http.description_edit
                .replace_text(request.description.clone());
            self.http.body_type = request.body_type.clone();
            self.load_http_graphql_draft_fields();
            self.http.auth_kind = request.auth.kind.clone();
            self.http.auth_token_edit
                .replace_text(request.auth.token.unwrap_or_default());
            self.http.auth_username_edit
                .replace_text(request.auth.username.unwrap_or_default());
            self.http.auth_password_edit
                .replace_text(request.auth.password.unwrap_or_default());
            self.http.auth_key_edit
                .replace_text(request.auth.key.unwrap_or_default());
            self.http.auth_value_edit
                .replace_text(request.auth.value.unwrap_or_default());
            self.http.auth_location_query = request.auth.location.as_deref() == Some("query");
            let aws = request.auth.aws_sig_v4.clone().unwrap_or_default();
            self.http.auth_aws_access_key_edit.replace_text(aws.access_key_id);
            self.http.auth_aws_secret_key_edit.replace_text(aws.secret_access_key);
            self.http.auth_aws_region_edit.replace_text(aws.region);
            self.http.auth_aws_service_edit.replace_text(aws.service);
            self.http.auth_aws_session_token_edit.replace_text(aws.session_token.unwrap_or_default());
            let oauth2 = request.auth.oauth2.clone().unwrap_or_default();
            self.http.auth_oauth_grant_type_edit.replace_text(
                if oauth2.grant_type.is_empty() { "client_credentials".into() } else { oauth2.grant_type });
            self.http.auth_oauth_redirect_uri_edit.replace_text(oauth2.redirect_uri.unwrap_or_default());
            self.http.auth_oauth_token_url_edit.replace_text(oauth2.token_url);
            self.http.auth_oauth_client_id_edit.replace_text(oauth2.client_id.unwrap_or_default());
            self.http.auth_oauth_client_secret_edit.replace_text(oauth2.client_secret.unwrap_or_default());
            self.http.auth_oauth_scope_edit.replace_text(oauth2.scope.unwrap_or_default());
            self.http.auth_oauth_audience_edit.replace_text(oauth2.audience.unwrap_or_default());
            self.http.auth_oauth_client_auth_edit.replace_text(oauth2.client_auth.unwrap_or_else(|| "body".into()));
            self.http.auth_oauth_header_prefix_edit.replace_text(oauth2.header_prefix.unwrap_or_default());
            self.http.auth_oauth_token_variable_edit.replace_text(oauth2.token_variable.unwrap_or_default());
            let (pre_script, post_script) =
                scripta_core::read_http_runtime_scripts(request.runtime.as_ref());
            self.http.pre_script_edit.replace_text(pre_script);
            self.http.post_script_edit.replace_text(post_script);
            self.http.script_trusted = script_trusted;
            let transport = request
                .runtime
                .as_ref()
                .and_then(|runtime| runtime.get("transport"));
            self.http.transport_timeout_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("timeoutMs"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| value.to_string()),
            );
            self.http.transport_max_response_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("maxResponseBytes"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| {
                        format!("{}", value as f64 / 1024.0 / 1024.0)
                    }),
            );
            self.http.transport_max_redirects_edit.replace_text(
                transport
                    .and_then(|transport| transport.get("maxRedirects"))
                    .and_then(serde_yaml::Value::as_u64)
                    .map_or_else(String::new, |value| value.to_string()),
            );
            self.http.transport_follow_redirects = transport
                .and_then(|transport| transport.get("followRedirects"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.transport_skip_certificate_verification = transport
                .and_then(|transport| transport.get("skipCertificateVerification"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.transport_encode_url = transport
                .and_then(|transport| transport.get("encodeUrl"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.transport_protocol_version = transport
                .and_then(|transport| transport.get("protocolVersion"))
                .and_then(serde_yaml::Value::as_str)
                .map_or(0, |value| if value == "http2" { 2 } else { 1 });
            self.http.transport_follow_original_method = transport
                .and_then(|transport| transport.get("followOriginalHttpMethod"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.transport_follow_authorization_header = transport
                .and_then(|transport| transport.get("followAuthorizationHeader"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.transport_remove_referer_header = transport
                .and_then(|transport| transport.get("removeRefererHeaderOnRedirect"))
                .and_then(serde_yaml::Value::as_bool)
                .map_or(0, |value| if value { 1 } else { 2 });
            self.http.form_key_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http.form_value_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http.form_enabled = request
                .form_data
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            self.http.form_description_edits = request
                .form_data
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
                .collect();
            self.http.form_file = request
                .form_data
                .iter()
                .map(|entry| entry.kind.as_deref() == Some("file"))
                .collect();
            let (extractions, assertions) =
                scripta_core::read_http_runtime_rules(request.runtime.as_ref());
            self.http.extraction_name_edits = extractions
                .iter()
                .map(|rule| TextEdit::new(rule.name.clone()))
                .collect();
            self.http.extraction_source =
                extractions.iter().map(|rule| rule.source.clone()).collect();
            self.http.extraction_path_edits = extractions
                .iter()
                .map(|rule| TextEdit::new(rule.path.clone()))
                .collect();
            self.http.assertion_name_edits = assertions
                .iter()
                .map(|rule| TextEdit::new(rule.name.clone()))
                .collect();
            self.http.assertion_source =
                assertions.iter().map(|rule| rule.source.clone()).collect();
            self.http.assertion_path_edits = assertions
                .iter()
                .map(|rule| TextEdit::new(rule.path.clone().unwrap_or_default()))
                .collect();
            self.http.assertion_operator = assertions
                .iter()
                .map(|rule| rule.operator.clone())
                .collect();
            self.http.assertion_expected_edits = assertions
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
            self.http.param_key_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http.param_value_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http.param_enabled = request
                .query
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            self.http.param_description_edits = request
                .query
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
                .collect();
            self.http.header_key_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.key.clone()))
                .collect();
            self.http.header_value_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.value.clone()))
                .collect();
            self.http.header_enabled = request
                .headers
                .iter()
                .map(|entry| entry.enabled.unwrap_or(true))
                .collect();
            self.http.header_description_edits = request
                .headers
                .iter()
                .map(|entry| TextEdit::new(entry.description.clone().unwrap_or_default()))
                .collect();
            let websocket = request.protocol.as_deref() == Some("websocket");
            if websocket
                && matches!(
                    self.http.editor_tab,
                    HttpEditorTab::Body
                        | HttpEditorTab::Variables
                        | HttpEditorTab::Scripts
                        | HttpEditorTab::Assertions
                        | HttpEditorTab::Settings
                )
            {
                self.http.editor_tab = HttpEditorTab::Message;
            } else if !websocket && self.http.editor_tab == HttpEditorTab::Message {
                self.http.editor_tab = HttpEditorTab::Params;
            }
        } else {
            self.http.url_edit.replace_text("");
            self.http.body_edit.replace_text("");
            self.http.graphql_query_edit.replace_text("");
            self.http.graphql_variables_edit.replace_text("{}");
            self.http.graphql_operation_edit.replace_text("");
            self.http.graphql_raw_invalid = false;
            self.http.description_edit.replace_text("");
            self.http.body_type = "none".into();
            self.http.auth_kind = "none".into();
            self.http.auth_token_edit.replace_text("");
            self.http.auth_username_edit.replace_text("");
            self.http.auth_password_edit.replace_text("");
            self.http.auth_key_edit.replace_text("");
            self.http.auth_value_edit.replace_text("");
            self.http.auth_location_query = false;
            self.http.pre_script_edit.replace_text("");
            self.http.post_script_edit.replace_text("");
            self.http.script_trusted = false;
            self.http.script_results.clear();
            self.http.transport_timeout_edit.replace_text("");
            self.http.transport_max_response_edit.replace_text("");
            self.http.transport_max_redirects_edit.replace_text("");
            self.http.transport_follow_redirects = 0;
            self.http.transport_skip_certificate_verification = 0;
            self.http.transport_encode_url = 0;
            self.http.transport_follow_original_method = 0;
            self.http.transport_follow_authorization_header = 0;
            self.http.transport_remove_referer_header = 0;
            self.http.form_key_edits.clear();
            self.http.form_value_edits.clear();
            self.http.form_enabled.clear();
            self.http.form_file.clear();
            self.http.extraction_name_edits.clear();
            self.http.extraction_source.clear();
            self.http.extraction_path_edits.clear();
            self.http.assertion_name_edits.clear();
            self.http.assertion_source.clear();
            self.http.assertion_path_edits.clear();
            self.http.assertion_operator.clear();
            self.http.assertion_expected_edits.clear();
            self.http.param_key_edits.clear();
            self.http.param_value_edits.clear();
            self.http.header_key_edits.clear();
            self.http.header_value_edits.clear();
            self.http.param_enabled.clear();
            self.http.header_enabled.clear();
            self.http.param_description_edits.clear();
            self.http.header_description_edits.clear();
            self.http.form_description_edits.clear();
        }
        self.http.dirty = false;
        self.http.dirty_deadline = None;
    }

    pub(crate) fn select_http_request(&mut self, id: Id) {
        if self.http.ws_request_id.is_some_and(|active| active != id) {
            self.close_http_websocket();
        }
        if self.http.collection_dirty {
            self.save_http_collection_config();
        }
        if self.http.dirty {
            self.save_http_current();
        }
        self.http.folder_panel_open = false;
        self.http.selected = Some(id);
        self.load_http_editor();
        self.persist_ui();
    }

    pub(crate) fn select_http_folder(&mut self, id: Option<Id>) {
        if self.http.collection_dirty {
            self.save_http_collection_config();
        }
        self.http.selected_folder = id;
        self.http.library_mode = LibraryMode::All;
        self.http.folder_panel_open = id.is_some();
        // upstream useHttpCollection: the editor always reopens on the overview tab
        self.http.collection_tab = 0;
        self.http.runner_prepared_folder = None;
        self.http.runner_prepared.clear();
        self.http.runner_context = None;
        self.http.runner_results.clear();
        self.load_http_collection_editor();
        self.ensure_http_selection();
        self.persist_ui();
    }

    // Upstream `validation()` in http/tree/Live.vue: entry-name validation first,
    // then a case-insensitive sibling conflict across requests and folders.
    pub(crate) fn http_rename_validation(&self) -> Option<String> {
        let (is_folder, id) = self.http.rename_target?;
        let text = self.http.rename_edit.text.trim();
        if let Some(message) = scripta_core::entry_name::validate_entry_name_message(text) {
            return Some(message);
        }
        let parent = if is_folder {
            self.http.snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.parent_id)?
        } else {
            self.http.snap.request(id)?.folder_id
        };
        let lower = text.to_lowercase();
        let conflict = self.http.snap.folders().iter().any(|folder| {
            !(is_folder && folder.id == id)
                && folder.parent_id == parent
                && folder.name.trim().to_lowercase() == lower
        }) || self.http.snap.requests().iter().any(|request| {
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
        if self.http.collection_dirty {
            self.save_http_collection_config();
        }
        self.http.library_mode = mode;
        self.http.selected_folder = None;
        self.http.folder_panel_open = false;
        self.http.runner_prepared_folder = None;
        self.http.runner_prepared.clear();
        self.http.runner_context = None;
        self.http.runner_results.clear();
        self.ensure_http_selection();
    }

    pub(crate) fn load_http_collection_editor(&mut self) {
        // upstream useHttpCollection: the structured collection editor edits a
        // draft of the folder's collection config; scripta reuses the request
        // editing scratch vectors since the two editors never show at once
        let folder = self.http.selected_folder.and_then(|id| {
            self.http.snap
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
        self.http.header_key_edits = keys;
        self.http.header_value_edits = values;
        self.http.header_enabled = enabled;
        self.http.header_description_edits = descriptions;
        let variables = config.as_ref().map_or(&empty, |config| &config.variables);
        let (keys, values, enabled, descriptions) = load_entries(variables);
        self.http.param_key_edits = keys;
        self.http.param_value_edits = values;
        self.http.param_enabled = enabled;
        self.http.param_description_edits = descriptions;
        let auth = config.as_ref().map(|config| config.auth.clone());
        self.http.auth_kind = auth
            .as_ref()
            .map(|auth| auth.kind.clone())
            .unwrap_or_else(|| default_auth.into());
        self.http.auth_token_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.token.clone())
                .unwrap_or_default(),
        );
        self.http.auth_username_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.username.clone())
                .unwrap_or_default(),
        );
        self.http.auth_password_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.password.clone())
                .unwrap_or_default(),
        );
        self.http.auth_key_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.key.clone())
                .unwrap_or_default(),
        );
        self.http.auth_value_edit.replace_text(
            auth.as_ref()
                .and_then(|auth| auth.value.clone())
                .unwrap_or_default(),
        );
        self.http.auth_location_query =
            auth.as_ref().and_then(|auth| auth.location.as_deref()) == Some("query");
        let runtime = config.as_ref().and_then(|config| config.runtime.clone());
        let (pre_script, post_script) = scripta_core::read_http_runtime_scripts(runtime.as_ref());
        self.http.pre_script_edit.replace_text(pre_script);
        self.http.post_script_edit.replace_text(post_script);
        let (extractions, assertions) = scripta_core::read_http_runtime_rules(runtime.as_ref());
        self.http.extraction_name_edits = extractions
            .iter()
            .map(|rule| TextEdit::new(rule.name.clone()))
            .collect();
        self.http.extraction_source = extractions.iter().map(|rule| rule.source.clone()).collect();
        self.http.extraction_path_edits = extractions
            .iter()
            .map(|rule| TextEdit::new(rule.path.clone()))
            .collect();
        self.http.assertion_name_edits = assertions
            .iter()
            .map(|rule| TextEdit::new(rule.name.clone()))
            .collect();
        self.http.assertion_source = assertions.iter().map(|rule| rule.source.clone()).collect();
        self.http.assertion_path_edits = assertions
            .iter()
            .map(|rule| TextEdit::new(rule.path.clone().unwrap_or_default()))
            .collect();
        self.http.assertion_operator = assertions
            .iter()
            .map(|rule| rule.operator.clone())
            .collect();
        self.http.assertion_expected_edits = assertions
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
        self.http.collection_doc_edit.replace_text(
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
        self.http.collection_config_edit.replace_text(source);
        self.http.collection_dirty = false;
        self.http.collection_dirty_deadline = None;
    }

    pub(crate) fn load_http_graphql_draft_fields(&mut self) {
        if self.http.body_type != "graphql" {
            self.http.graphql_raw_invalid = false;
            return;
        }
        let source = self.http.body_edit.text.clone();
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
        self.http.graphql_raw_invalid = !valid;
        self.http.graphql_query_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("query")),
            "",
        ));
        self.http.graphql_variables_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("variables")),
            "{}",
        ));
        self.http.graphql_operation_edit.replace_text(text_field(
            parsed.as_ref().and_then(|value| value.get("operationName")),
            "",
        ));
    }

    pub(crate) fn http_table_entries(&self, kind: HttpTableKind) -> Vec<scripta_core::HttpKeyValue> {
        match kind {
            HttpTableKind::Params => Self::collect_http_entries(
                &self.http.param_key_edits,
                &self.http.param_value_edits,
                &self.http.param_enabled,
                &self.http.param_description_edits,
            ),
            HttpTableKind::Headers => Self::collect_http_entries(
                &self.http.header_key_edits,
                &self.http.header_value_edits,
                &self.http.header_enabled,
                &self.http.header_description_edits,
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
        let folder = self.http.snap.folders().iter().find(|folder| folder.id == id)?;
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
            let Some(folder) = self.http.snap.folders().iter().find(|folder| folder.id == id) else {
                break;
            };
            parts.push(folder.name.clone());
            current = folder.parent_id;
        }
        parts.reverse();
        parts.join(" / ")
    }

    pub(crate) fn cancel_http_collection(&mut self) {
        if let Some(cancel) = &self.http.runner_cancel {
            cancel.store(true, Ordering::Relaxed);
            self.status = "Cancelling collection run…".into();
        } else {
            self.status = "No collection run in flight".into();
        }
    }

    pub(crate) fn load_http_environment_editor(&mut self) {
        self.refresh_snapshots();
        let environment = self.http.snap.active_environment_id().and_then(|id| {
            self.http.snap
                .environments()
                .iter()
                .find(|environment| environment.id == id)
                .cloned()
        });
        if let Some(environment) = environment {
            self.http.env_name_edit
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
            self.http.env_key_edits = entries
                .iter()
                .map(|(key, _, _)| TextEdit::new(key.clone()))
                .collect();
            self.http.env_value_edits = entries
                .iter()
                .map(|(_, value, _)| TextEdit::new(value.clone()))
                .collect();
            self.http.env_secret = entries.iter().map(|(_, _, secret)| *secret).collect();
            self.http.env_secret_edits = entries.iter().map(|_| SecretInput::empty()).collect();
        } else {
            self.http.env_name_edit.replace_text("");
            self.http.env_key_edits.clear();
            self.http.env_value_edits.clear();
            self.http.env_secret.clear();
            self.http.env_secret_edits.clear();
        }
    }

    pub(crate) fn http_secret_entry(&self, key: &str) -> std::result::Result<keyring::Entry, String> {
        let id = self
            .http.snap
            .active_environment_id()
            .ok_or_else(|| "no active environment".to_string())?;
        let environment = self
            .http.snap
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
        self.http.history_dialog_request_tab = request_tab;
        if let Some((_, snapshot)) = &self.http.history_dialog {
            self.http.history_dialog_edit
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
                if self.http.selected_folder == Some(id) {
                    self.http.selected_folder = None;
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
        let id = self.http.selected?;
        let request = self.http.snap.request(id)?.clone();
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
        let Some(id) = self.http.selected else {
            return Err("Select a WebSocket request".into());
        };
        let Some(request) = self.http.snap.request(id).cloned() else {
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
            name: self.http.cookie_name_edit.text.clone(),
            value: self.http.cookie_value_edit.text.clone(),
            domain: self.http.cookie_domain_edit.text.clone(),
            path: self.http.cookie_path_edit.text.clone(),
            expires: self.http.cookie_expires_edit.text.clone(),
            max_age: self.http.cookie_max_age.clone(),
            secure: self.http.cookie_secure,
            http_only: self.http.cookie_http_only,
            host_only: self.http.cookie_host_only,
            extra: self.http.cookie_extra.clone(),
        }
    }

    pub(crate) fn set_http_cookie_raw_mode(&mut self, raw_mode: bool) {
        if self.http.cookie_raw_mode == raw_mode {
            return;
        }
        if raw_mode {
            let fields = self.http_cookie_fields_from_editor();
            match scripta_core::serialize_http_cookie_fields(&fields) {
                Ok(raw) => {
                    self.http.cookie_raw_edit.replace_text(raw);
                    self.http.cookie_raw_mode = true;
                    self.http.cookie_error = None;
                }
                Err(_) => self.http.cookie_error = Some("Invalid structured cookie fields".into()),
            }
        } else {
            let fallback = self.http.cookie_domain_edit.text.clone();
            match scripta_core::parse_http_cookie_fields(&self.http.cookie_raw_edit.text, &fallback)
            {
                Ok(fields) => {
                    let raw = self.http.cookie_raw_edit.text.clone();
                    let domain = fields.domain.clone();
                    self.populate_http_cookie_editor(&raw, &domain);
                    self.http.cookie_error = None;
                }
                Err(_) => self.http.cookie_error = Some("Invalid raw cookie".into()),
            }
        }
    }

    pub(crate) fn delete_http_cookie(&mut self, index: usize) {
        let scope = self.root.to_string_lossy().into_owned();
        if scripta_core::delete_http_cookie_record(&scope, index) {
            if self.http.cookie_edit_index == Some(index) {
                self.http.cookie_edit_index = None;
            }
            self.status = "Cookie deleted".into();
        } else {
            self.http.cookie_error = Some("Cookie was not found".into());
        }
    }

    pub(crate) fn send_http_websocket_message(&mut self) {
        if self.http.ws_state != "open" {
            self.status = "WebSocket is not open".into();
            return;
        }
        let Some(connection) = self.http.ws_connection.as_ref() else {
            self.status = "WebSocket is not connected".into();
            return;
        };
        let draft = self.http.body_edit.text.clone();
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
        if let Some(flag) = self.http.cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // abandon the worker: its late result is discarded through the dropped
        // receiver, so the UI can fire new requests immediately
        self.http.response_receiver = None;
        self.status = "Request cancelled".into();
    }

    pub(crate) fn send_http_request(&mut self) {
        if self.http.dirty {
            self.save_http_current();
        }
        let Some(id) = self.http.selected else {
            return;
        };
        if self.http.response_receiver.is_some() {
            self.status = "Request already in flight".into();
            return;
        }
        let Some(request) = self.http.snap.request(id).cloned() else {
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
        self.http.script_trusted = trusted;
        let subjects = self
            .http_script_subjects(&request)
            .into_iter()
            .map(|(source, _, _, scripts)| (source, scripts))
            .collect::<Vec<_>>();
        let mut variables = collection_variables.clone();
        variables.extend(self.active_http_execution_variables());
        let mut environment = self
            .http.snap
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http.snap.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if let Some(active) = self.http.snap.active_environment_id().and_then(|id| {
            self.http.snap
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
        self.http.cancel = Some(cancel.clone());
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
        self.http.pending_console_entry = (pending_entry != 0).then_some(pending_entry);
        let sse_state = Arc::new(scripta_core::SseStreamState::default());
        self.http.sse = Some(sse_state.clone());
        self.http.sse_switched = false;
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
        self.http.response_receiver = Some(receiver);
        self.http.script_results.clear();
        if self.preferences.preferences().http_auto_switch_to_response {
            self.http.response_tab = HttpResponseTab::Response;
        }
        self.status = "Sending request…".into();
    }


    /// interactive PKCE authorization — upstream's "Get New Access Token".
    /// The browser dance blocks for the user's authorization, so it runs on
    /// a worker thread through the service like introspection does.
    pub(crate) fn perform_oauth2_pkce(&mut self, _tx: &mut Tx) {
        if self.http.dirty {
            self.save_http_current();
        }
        let Some(id) = self.http.selected else {
            return;
        };
        let service = self.service();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = service.with_http(|v| {
                v.perform_oauth2_pkce(id).map_err(|error| scripta_core::CoreError::InvalidInput(Box::leak(error.into_boxed_str())))
            });
            let _ = sender.send(result.map_err(|e| e.to_string()));
        });
        self.http.oauth_pkce_receiver = Some(receiver);
        self.status = "Waiting for browser authorization…".into();
    }

    /// upstream v6.5.0 schema introspection action: runs the extended query
    /// through the vault's execution machinery on a worker thread, falling
    /// back to the legacy query when the server rejects extended fields.
    pub(crate) fn introspect_http_schema(&mut self) {
        if self.http.dirty {
            self.save_http_current();
        }
        let Some(id) = self.http.selected else {
            return;
        };
        if self.http.graphql_introspect_receiver.is_some() {
            self.status = "Introspection already in flight".into();
            return;
        }
        let service = self.service();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = service.with_http(|v| {
                v.introspect_graphql(id).map_err(|error| scripta_core::CoreError::InvalidInput(Box::leak(error.into_boxed_str())))
            });
            let flattened = match result {
                Ok(index) => Ok(index),
                Err(error) => Err(error.to_string()),
            };
            let _ = sender.send((id, flattened));
        });
        self.http.graphql_introspect_receiver = Some(receiver);
        self.http.graphql_schema_error = None;
        self.status = "Introspecting schema…".into();
    }

    /// See [`State::svc_vault`].
    pub(crate) fn svc_http<T>(
        &mut self,
        action: impl FnOnce(&mut scripta_core::HttpVault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_http(action);
        self.refresh_snapshots();
        result
    }

    /// Upstream #1031: pasting a cURL command into the request URL input replaces the
    /// current request draft with the parsed command — method, url, query, headers,
    /// body, and auth all round-trip through the vault so the editor reloads exactly
    /// what upstream's draft mutation produces. Multi-command pastes apply the first
    /// command and report the count, upstream's curlMultipleNotice semantics.
    pub(crate) fn paste_curl_into_request(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if self.active_space != Space::Http || self.http.selected.is_none() {
            return false;
        }
        if !content.has_plain() {
            return false;
        }
        let text = content.text().to_string();
        if !scripta_core::curl_import::looks_like_curl_command(&text) {
            return false;
        }
        let Some(id) = self.http.selected else {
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
                        self.http.dirty = false;
                        self.http.dirty_deadline = None;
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

    pub(crate) fn ensure_planned_http_collection(&mut self) -> scripta_core::Result<Id> {
        if let Some(id) = self
            .http.snap
            .folders()
            .iter()
            .find(|folder| folder.parent_id.is_none() && folder.name == "Inbox")
            .map(|folder| folder.id)
        {
            return Ok(id);
        }
        self.svc_http(|v| v.create_folder("Inbox", None))
    }

    pub(crate) fn selected_http_request(&self) -> Option<&HttpRequest> {
        self.http.selected.and_then(|id| self.http.snap.request(id))
    }

    pub(crate) fn first_http_request(&self) -> Option<Id> {
        self.http.snap
            .requests()
            .iter()
            .find(|request| self.http_request_matches(request))
            .map(|request| request.id)
    }

    pub(crate) fn ensure_http_selection(&mut self) {
        if self.http.selected.is_none_or(|id| {
            self.http.snap
                .request(id)
                .is_none_or(|request| !self.http_request_matches(request))
        }) {
            self.http.selected = self.first_http_request();
            self.load_http_editor();
        }
    }

    pub(crate) fn start_http_rename(&mut self, is_folder: bool, id: Id, tx: &mut Tx) {
        let current_name = if is_folder {
            self.http.snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.name.clone())
        } else {
            self.http.snap.request(id).map(|request| request.name.clone())
        };
        let Some(name) = current_name else {
            return;
        };
        self.http.rename_target = Some((is_folder, id));
        self.http.rename_edit.replace_text(name);
        tx.focus("http-rename-input", true);
    }

    pub(crate) fn submit_http_rename(&mut self) {
        if self.http_rename_validation().is_some() {
            return;
        }
        let Some((is_folder, id)) = self.http.rename_target else {
            return;
        };
        let name = self.http.rename_edit.text.trim().to_string();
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
                self.http.rename_target = None;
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
    pub(crate) fn press_http_row(&mut self, is_folder: bool, id: Id, tx: &mut Tx) {
        let now = tx.clock();
        let key = format!("{}{id}", if is_folder { "f" } else { "r" });
        let dblclick =
            matches!(&self.http.last_row_click, Some((last, at)) if *last == key && now - at < 0.5);
        self.http.last_row_click = Some((key, now));
        if is_folder {
            self.select_http_folder(Some(id));
        } else {
            self.select_http_request(id);
        }
        if dblclick {
            let in_trash = !is_folder
                && self
                    .http.snap
                    .request(id)
                    .is_some_and(|request| request.is_deleted == 1);
            if !in_trash {
                self.start_http_rename(is_folder, id, tx);
            }
        }
    }

    pub(crate) fn mark_http_collection_dirty(&mut self, tx: &mut Tx) {
        self.http.collection_dirty = true;
        let deadline = tx.clock() + 0.5;
        self.http.collection_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    pub(crate) fn save_http_collection_config(&mut self) {
        let Some(id) = self.http.selected_folder else {
            self.http.collection_dirty = false;
            self.http.collection_dirty_deadline = None;
            return;
        };
        let headers = Self::collect_http_entries(
            &self.http.header_key_edits,
            &self.http.header_value_edits,
            &self.http.header_enabled,
            &self.http.header_description_edits,
        );
        let variables = Self::collect_http_entries(
            &self.http.param_key_edits,
            &self.http.param_value_edits,
            &self.http.param_enabled,
            &self.http.param_description_edits,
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
            .http.snap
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
            &self.http.pre_script_edit.text,
            &self.http.post_script_edit.text,
        );
        let runtime =
            scripta_core::write_http_runtime_rules(Some(&runtime), &extractions, &assertions);
        let entries_yaml = |entries: &[scripta_core::HttpKeyValue]| {
            serde_yaml::to_value(entries).unwrap_or_default()
        };
        mapping.insert(
            serde_yaml::Value::String("documentation".into()),
            self.http.collection_doc_edit.text.clone().into(),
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
            kind: self.http.auth_kind.clone(),
            token: (!self.http.auth_token_edit.text.is_empty())
                .then(|| self.http.auth_token_edit.text.clone()),
            username: (!self.http.auth_username_edit.text.is_empty())
                .then(|| self.http.auth_username_edit.text.clone()),
            password: (!self.http.auth_password_edit.text.is_empty())
                .then(|| self.http.auth_password_edit.text.clone()),
            key: (!self.http.auth_key_edit.text.is_empty())
                .then(|| self.http.auth_key_edit.text.clone()),
            value: (!self.http.auth_value_edit.text.is_empty())
                .then(|| self.http.auth_value_edit.text.clone()),
            location: (self.http.auth_kind == "apikey").then(|| {
                if self.http.auth_location_query {
                    "query".into()
                } else {
                    "header".into()
                }
            }),
            aws_sig_v4: (self.http.auth_kind == "awssigv4").then(|| scripta_core::HttpAwsSigV4Auth {
                access_key_id: self.http.auth_aws_access_key_edit.text.clone(),
                secret_access_key: self.http.auth_aws_secret_key_edit.text.clone(),
                region: self.http.auth_aws_region_edit.text.clone(),
                service: self.http.auth_aws_service_edit.text.clone(),
                session_token: (!self.http.auth_aws_session_token_edit.text.is_empty())
                    .then(|| self.http.auth_aws_session_token_edit.text.clone()),
            }),
            oauth2: (self.http.auth_kind == "oauth2").then(|| scripta_core::oauth2::HttpOAuth2Auth {
                grant_type: self.http.auth_oauth_grant_type_edit.text.trim().to_string(),
                redirect_uri: (!self.http.auth_oauth_redirect_uri_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_redirect_uri_edit.text.clone()),
                token_url: self.http.auth_oauth_token_url_edit.text.clone(),
                client_id: (!self.http.auth_oauth_client_id_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_client_id_edit.text.clone()),
                client_secret: (!self.http.auth_oauth_client_secret_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_client_secret_edit.text.clone()),
                scope: (!self.http.auth_oauth_scope_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_scope_edit.text.clone()),
                audience: (!self.http.auth_oauth_audience_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_audience_edit.text.clone()),
                client_auth: (!self.http.auth_oauth_client_auth_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_client_auth_edit.text.clone()),
                header_prefix: (!self.http.auth_oauth_header_prefix_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_header_prefix_edit.text.clone()),
                token_variable: (!self.http.auth_oauth_token_variable_edit.text.is_empty())
                    .then(|| self.http.auth_oauth_token_variable_edit.text.clone()),
                ..scripta_core::oauth2::HttpOAuth2Auth::default()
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
                self.http.collection_dirty = false;
                self.http.collection_dirty_deadline = None;
                self.status = "Collection config saved".into();
            }
            Err(error) => {
                self.status = format!("Collection save failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn mark_http_dirty(&mut self, tx: &mut Tx) {
        // the collection panel reuses the request editing scratch vectors, so
        // commits must route to the collection config while it is open
        if self.http.folder_panel_open && self.http.selected_folder.is_some() {
            self.mark_http_collection_dirty(tx);
            return;
        }
        self.http.dirty = true;
        let deadline = tx.clock() + 0.5;
        self.http.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    pub(crate) fn compose_http_graphql_draft(&self) -> String {
        serde_json::json!({
            "query": self.http.graphql_query_edit.text,
            "variables": self.http.graphql_variables_edit.text,
            "operationName": self.http.graphql_operation_edit.text,
        })
        .to_string()
    }

    pub(crate) fn cycle_http_graphql_operation(&mut self, tx: &mut Tx) {
        let names = scripta_core::graphql_operation_names(&self.http.graphql_query_edit.text)
            .unwrap_or_default();
        if names.is_empty() {
            self.http.graphql_operation_edit.replace_text("");
        } else {
            let current = self.http.graphql_operation_edit.text.clone();
            let index = names
                .iter()
                .position(|name| *name == current)
                .map_or(0, |index| index + 1);
            let next = if index >= names.len() {
                ""
            } else {
                names[index].as_str()
            };
            self.http.graphql_operation_edit.replace_text(next);
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn cycle_http_body_type(&mut self, tx: &mut Tx) {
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
            .position(|kind| *kind == self.http.body_type)
            .unwrap_or(0);
        self.http.body_type = TYPES[(index + 1) % TYPES.len()].into();
        if self.http.body_type == "graphql" {
            self.load_http_graphql_draft_fields();
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn cycle_http_auth_kind(&mut self, tx: &mut Tx) {
        const KINDS: [&str; 7] = ["inherit", "none", "bearer", "basic", "apikey", "awssigv4", "oauth2"];
        let index = KINDS
            .iter()
            .position(|kind| *kind == self.http.auth_kind)
            .unwrap_or(0);
        self.http.auth_kind = KINDS[(index + 1) % KINDS.len()].into();
        self.mark_http_dirty(tx);
    }

    pub(crate) fn toggle_http_auth_location(&mut self, tx: &mut Tx) {
        self.http.auth_location_query = !self.http.auth_location_query;
        self.mark_http_dirty(tx);
    }

    pub(crate) fn collect_http_entries(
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

    pub(crate) fn apply_http_table_entries(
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
                self.http.param_key_edits = keys;
                self.http.param_value_edits = values;
                self.http.param_enabled = enabled;
                self.http.param_description_edits = descriptions;
            }
            HttpTableKind::Headers => {
                self.http.header_key_edits = keys;
                self.http.header_value_edits = values;
                self.http.header_enabled = enabled;
                self.http.header_description_edits = descriptions;
            }
            HttpTableKind::FormData => {
                self.http.form_key_edits = keys;
                self.http.form_value_edits = values;
                self.http.form_enabled = enabled;
                self.http.form_description_edits = descriptions;
                self.http.form_file = entries.iter().map(|_| false).collect();
            }
        }
    }

    pub(crate) fn toggle_http_bulk_edit(&mut self, kind: HttpTableKind, tx: &mut Tx) {
        if self.http.bulk_edit_kind == Some(kind) {
            let previous = self.http_table_entries(kind);
            let parsed = scripta_core::parse_bulk_entries(&self.http.bulk_edit.text, &previous);
            self.apply_http_table_entries(kind, &parsed);
            self.http.bulk_edit_kind = None;
            self.mark_http_dirty(tx);
            return;
        }
        if let Some(open) = self.http.bulk_edit_kind {
            let previous = self.http_table_entries(open);
            let parsed = scripta_core::parse_bulk_entries(&self.http.bulk_edit.text, &previous);
            self.apply_http_table_entries(open, &parsed);
        }
        let entries = self.http_table_entries(kind);
        self.http.bulk_edit
            .replace_text(scripta_core::serialize_bulk_entries(&entries));
        self.http.bulk_edit_kind = Some(kind);
    }

    pub(crate) fn add_http_table_row(&mut self, kind: HttpTableKind, tx: &mut Tx) {
        match kind {
            HttpTableKind::Params => {
                self.http.param_key_edits.push(TextEdit::new(""));
                self.http.param_value_edits.push(TextEdit::new(""));
                self.http.param_enabled.push(true);
                self.http.param_description_edits.push(TextEdit::new(""));
            }
            HttpTableKind::Headers => {
                self.http.header_key_edits.push(TextEdit::new(""));
                self.http.header_value_edits.push(TextEdit::new(""));
                self.http.header_enabled.push(true);
                self.http.header_description_edits.push(TextEdit::new(""));
            }
            HttpTableKind::FormData => {
                self.http.form_key_edits.push(TextEdit::new(""));
                self.http.form_value_edits.push(TextEdit::new(""));
                self.http.form_enabled.push(true);
                self.http.form_file.push(false);
                self.http.form_description_edits.push(TextEdit::new(""));
            }
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn remove_http_table_row(&mut self, kind: HttpTableKind, index: usize, tx: &mut Tx) {
        match kind {
            HttpTableKind::Params => {
                if index < self.http.param_key_edits.len() {
                    self.http.param_key_edits.remove(index);
                    self.http.param_value_edits.remove(index);
                    if index < self.http.param_description_edits.len() {
                        self.http.param_description_edits.remove(index);
                    }
                    self.http.param_enabled.remove(index);
                }
            }
            HttpTableKind::Headers => {
                if index < self.http.header_key_edits.len() {
                    self.http.header_key_edits.remove(index);
                    self.http.header_value_edits.remove(index);
                    self.http.header_enabled.remove(index);
                    if index < self.http.header_description_edits.len() {
                        self.http.header_description_edits.remove(index);
                    }
                }
            }
            HttpTableKind::FormData => {
                if index < self.http.form_key_edits.len() {
                    self.http.form_key_edits.remove(index);
                    self.http.form_value_edits.remove(index);
                    self.http.form_enabled.remove(index);
                    self.http.form_file.remove(index);
                    if index < self.http.form_description_edits.len() {
                        self.http.form_description_edits.remove(index);
                    }
                }
            }
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn toggle_http_table_row(&mut self, kind: HttpTableKind, index: usize, tx: &mut Tx) {
        let enabled = match kind {
            HttpTableKind::Params => &mut self.http.param_enabled,
            HttpTableKind::Headers => &mut self.http.header_enabled,
            HttpTableKind::FormData => &mut self.http.form_enabled,
        };
        if let Some(value) = enabled.get_mut(index) {
            *value = !*value;
            self.mark_http_dirty(tx);
        }
    }

    pub(crate) fn toggle_http_form_file(&mut self, index: usize, tx: &mut Tx) {
        if let Some(value) = self.http.form_file.get_mut(index) {
            *value = !*value;
            self.mark_http_dirty(tx);
        }
    }

    pub(crate) fn collect_http_form_entries(&self) -> Vec<scripta_core::HttpFormDataEntry> {
        self.http.form_key_edits
            .iter()
            .zip(&self.http.form_value_edits)
            .enumerate()
            .filter(|(_, (key, _))| !key.text.trim().is_empty())
            .map(|(index, (key, value))| scripta_core::HttpFormDataEntry {
                key: key.text.trim().to_string(),
                value: value.text.clone(),
                kind: Some(
                    if self.http.form_file.get(index).copied().unwrap_or(false) {
                        "file"
                    } else {
                        "text"
                    }
                    .into(),
                ),
                enabled: Some(self.http.form_enabled.get(index).copied().unwrap_or(true)),
                description: self
                    .http.form_description_edits
                    .get(index)
                    .map(|edit| edit.text.trim().to_string())
                    .filter(|text| !text.is_empty()),
                ..scripta_core::HttpFormDataEntry::default()
            })
            .collect()
    }

    pub(crate) fn toggle_http_script_trust(&mut self) {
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
                self.http.script_trusted = !trusted;
                self.status = if trusted {
                    "Scripts untrusted".into()
                } else {
                    "Request scripts trusted".into()
                };
            }
            Err(error) => self.status = format!("Trust update failed: {error}"),
        }
    }

    pub(crate) fn toggle_http_collection_script_trust(&mut self) {
        let Some(id) = self.http.selected_folder else {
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

    pub(crate) fn toggle_preferred_http_wrap_lines(&mut self) {
        let wrap = !self.preferences.preferences().http_wrap_lines;
        self.update_preferences(move |preferences| {
            preferences.http_wrap_lines = wrap;
        });
    }

    pub(crate) fn toggle_preferred_http_auto_switch(&mut self) {
        let auto = !self.preferences.preferences().http_auto_switch_to_response;
        self.update_preferences(move |preferences| {
            preferences.http_auto_switch_to_response = auto;
        });
    }

    pub(crate) fn apply_http_preferences(&self, request: &mut HttpRequest) {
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

    pub(crate) fn open_http_import_dialog(&mut self) {
        self.http.import_dialog = Some(HttpImportDialogState::default());
        self.status = "Choose HTTP import files".into();
    }

    pub(crate) fn preview_http_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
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
                self.http.import_dialog = Some(HttpImportDialogState { files, preview });
                self.status = "Import preview ready".into();
            }
            Err(error) => self.status = format!("HTTP import failed: {error}"),
        }
    }

    pub(crate) fn import_http_dropped_files(&mut self, paths: &[PathBuf]) {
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

    pub(crate) fn import_http_documents(&mut self, tx: &mut Tx) {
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

    pub(crate) fn import_http_postman(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    pub(crate) fn import_http_openapi(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    pub(crate) fn close_http_import_dialog(&mut self) {
        self.http.import_dialog = None;
    }

    pub(crate) fn apply_http_import_dialog(&mut self) {
        let Some(dialog) = self.http.import_dialog.take() else {
            return;
        };
        match self.svc_http(|v| scripta_core::apply_http_import_files(v, &dialog.files)) {
            Ok(summary) => {
                if let Some(root) = summary.root_folder {
                    self.http.selected_folder = Some(root);
                    self.http.folder_panel_open = true;
                    self.load_http_collection_editor();
                }
                self.http.selected = summary.first_request;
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

    pub(crate) fn visit_http_run_requests(
        &self,
        folder_id: Id,
        visited: &mut std::collections::BTreeSet<Id>,
        output: &mut Vec<HttpRequest>,
    ) -> std::result::Result<(), &'static str> {
        if !visited.insert(folder_id) {
            return Err("collection folders contain a cycle");
        }
        let mut direct = self
            .http.snap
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
            .http.snap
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

    pub(crate) fn collect_http_run_requests(&self, folder_id: Id) -> std::result::Result<Vec<HttpRequest>, &'static str> {
        let mut output = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        self.visit_http_run_requests(folder_id, &mut visited, &mut output)?;
        if output.is_empty() {
            return Err("collection has no runnable requests");
        }
        Ok(output)
    }

    pub(crate) fn prepare_http_collection(&mut self) {
        let Some(folder_id) = self.http.selected_folder else {
            return;
        };
        if self.http.runner_receiver.is_some() {
            self.status = "Collection run already in flight".into();
            return;
        }
        match self.collect_http_run_requests(folder_id) {
            Ok(requests) => {
                let count = requests.len();
                self.http.runner_prepared_folder = Some(folder_id);
                self.http.runner_prepared = requests;
                self.http.runner_context =
                    Some((self.root.clone(), self.http.snap.active_environment_id()));
                self.http.runner_total = count;
                self.http.runner_results.clear();
                self.status = format!("Collection run ready: {count} requests");
            }
            Err(error) => {
                self.http.runner_prepared_folder = None;
                self.http.runner_prepared.clear();
                self.http.runner_results.clear();
                self.status = format!("Cannot prepare collection run: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn reorder_http_runner_step(&mut self, id: Id, target: usize) {
        if self.http.runner_receiver.is_some() || !self.http.runner_results.is_empty() {
            return;
        }
        let Some(index) = self
            .http.runner_prepared
            .iter()
            .position(|request| request.id == id)
        else {
            return;
        };
        let request = self.http.runner_prepared.remove(index);
        let target = target.min(self.http.runner_prepared.len());
        self.http.runner_prepared.insert(target, request);
        self.status = "Collection run order updated".into();
    }

    pub(crate) fn run_http_collection(&mut self) {
        let Some(folder_id) = self.http.selected_folder else {
            return;
        };
        if self.http.runner_receiver.is_some() {
            self.status = "Collection run already in flight".into();
            return;
        }
        if self.http.runner_prepared_folder != Some(folder_id)
            || self.http.runner_prepared.is_empty()
        {
            self.prepare_http_collection();
            return;
        }
        // upstream startHttpRun: a prepared run whose context drifted (vault moved,
        // active environment switched) is refused rather than run stale
        let context_current = self
            .http.runner_context
            .as_ref()
            .is_some_and(|(root, environment)| {
                *root == self.root && *environment == self.http.snap.active_environment_id()
            });
        if !context_current {
            self.status = "Collection run context changed — prepare the run again".into();
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
            self.http.runner_prepared_folder = None;
            self.http.runner_prepared.clear();
            self.http.runner_context = None;
            return;
        }
        let prepared_requests = self.http.runner_prepared.clone();
        let mut environment = self
            .http.snap
            .environments()
            .iter()
            .find(|environment| Some(environment.id) == self.http.snap.active_environment_id())
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        for (key, value) in self
            .http.snap
            .active_environment_id()
            .and_then(|id| {
                self.http.snap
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
        let continue_on_failure = self.http.runner_continue_on_failure;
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
        self.http.runner_receiver = Some(receiver);
        self.http.runner_cancel = Some(cancel);
        self.http.runner_total = count;
        self.http.runner_results.clear();
        self.status = format!("Running {count} collection requests…");
    }

    pub(crate) fn import_http_bruno(&mut self, _: &mut Tx) {
        self.open_http_import_dialog();
    }

    pub(crate) fn read_http_secret(&self, key: &str) -> Option<String> {
        self.http_secret_entry(key)
            .and_then(|entry| entry.get_password().map_err(|error| error.to_string()))
            .ok()
    }

    pub(crate) fn write_http_secret(&self, key: &str, value: &str) -> std::result::Result<(), String> {
        self.http_secret_entry(key)?
            .set_password(value)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn write_http_environment_editor(&mut self) {
        let Some(id) = self.http.snap.active_environment_id() else {
            return;
        };
        let mut variables = BTreeMap::new();
        for index in 0..self.http.env_key_edits.len() {
            let key = self.http.env_key_edits[index].text.trim();
            if key.is_empty() {
                continue;
            }
            if self.http.env_secret.get(index).copied().unwrap_or(false) {
                if let Some(secret) = self.http.env_secret_edits.get(index) {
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
                    self.http.env_value_edits
                        .get(index)
                        .map(|value| value.text.clone())
                        .unwrap_or_default(),
                );
            }
        }
        let name = self.http.env_name_edit.text.trim();
        let name = (!name.is_empty()).then(|| name.to_string());
        if let Err(error) = self.svc_http(|v| v.update_environment(id, name, Some(variables))) {
            self.status = format!("Environment save failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    pub(crate) fn add_http_environment_variable(&mut self) {
        self.http.env_key_edits.push(TextEdit::new(""));
        self.http.env_value_edits.push(TextEdit::new(""));
        self.http.env_secret.push(false);
        self.http.env_secret_edits.push(SecretInput::empty());
    }

    pub(crate) fn remove_http_environment_variable(&mut self, index: usize) {
        let key = self
            .http.env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        let secret = self.http.env_secret.get(index).copied().unwrap_or(false);
        if secret && !key.is_empty() {
            self.delete_http_secret(&key);
        }
        if index < self.http.env_key_edits.len() {
            self.http.env_key_edits.remove(index);
        }
        if index < self.http.env_value_edits.len() {
            self.http.env_value_edits.remove(index);
        }
        if index < self.http.env_secret.len() {
            self.http.env_secret.remove(index);
        }
        if index < self.http.env_secret_edits.len() {
            self.http.env_secret_edits.remove(index);
        }
        self.write_http_environment_editor();
    }

    pub(crate) fn toggle_http_environment_secret(&mut self, index: usize) {
        let Some(id) = self.http.snap.active_environment_id() else {
            return;
        };
        let key = self
            .http.env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        if key.is_empty() {
            self.status = "Enter a variable key before protecting it".into();
            return;
        }
        let secret = self.http.env_secret.get(index).copied().unwrap_or(false);
        if !secret {
            if let Err(error) = keyring::Entry::store_status() {
                self.status = format!("Secret storage unavailable: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
            let value = self
                .http.env_value_edits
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

    pub(crate) fn toggle_http_environment_secret_reveal(&mut self, index: usize) {
        let key = self
            .http.env_key_edits
            .get(index)
            .map(|key| key.text.trim().to_string())
            .unwrap_or_default();
        let revealed = self
            .http.env_secret_edits
            .get(index)
            .is_some_and(SecretInput::is_revealed);
        if revealed {
            if let Some(secret) = self.http.env_secret_edits.get_mut(index) {
                secret.clear_and_hide();
            }
            return;
        }
        match self.read_http_secret(&key) {
            Some(value) => {
                if let Some(secret) = self.http.env_secret_edits.get_mut(index) {
                    secret.replace_str(&value);
                    secret.set_revealed(true);
                }
            }
            None => self.status = "Secret is unavailable or empty".into(),
        }
    }

    pub(crate) fn open_http_history_entry(&mut self, request_id: Id, entry: scripta_core::HttpHistoryRecord) {
        if self.http.selected != Some(request_id) {
            return;
        }
        match self.svc_http(|v| v.history_full_snapshot(&entry)) {
            Ok(snapshot) => {
                self.http.history_dialog_request_tab = false;
                self.http.history_dialog_edit
                    .replace_text(http_history_snapshot_content(false, &snapshot));
                self.http.history_dialog = Some((entry, snapshot));
            }
            Err(error) => self.status = format!("History snapshot failed: {error}"),
        }
    }

    pub(crate) fn collect_http_runtime_rules(
        &self,
    ) -> std::result::Result<
        (
            Vec<scripta_core::HttpRuntimeExtraction>,
            Vec<scripta_core::HttpRuntimeAssertion>,
        ),
        String,
    > {
        let extractions = self
            .http.extraction_name_edits
            .iter()
            .enumerate()
            .map(|(index, name)| scripta_core::HttpRuntimeExtraction {
                name: name.text.trim().to_string(),
                source: self
                    .http.extraction_source
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "json".into()),
                path: self
                    .http.extraction_path_edits
                    .get(index)
                    .map(|path| path.text.trim().to_string())
                    .unwrap_or_default(),
            })
            .collect();
        let mut assertions = Vec::new();
        for (index, name) in self.http.assertion_name_edits.iter().enumerate() {
            let expected_text = self
                .http.assertion_expected_edits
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
                    .http.assertion_source
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "status".into()),
                path: self
                    .http.assertion_path_edits
                    .get(index)
                    .map(|path| path.text.trim().to_string())
                    .filter(|path| !path.is_empty()),
                operator: self
                    .http.assertion_operator
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "eq".into()),
                expected,
            });
        }
        Ok((extractions, assertions))
    }

    pub(crate) fn add_http_extraction(&mut self, tx: &mut Tx) {
        if self.http.extraction_name_edits.len() >= 100 {
            return;
        }
        self.http.extraction_name_edits.push(TextEdit::new(""));
        self.http.extraction_source.push("json".into());
        self.http.extraction_path_edits.push(TextEdit::new(""));
        self.mark_http_dirty(tx);
    }

    pub(crate) fn add_http_assertion(&mut self, tx: &mut Tx) {
        if self.http.assertion_name_edits.len() >= 100 {
            return;
        }
        self.http.assertion_name_edits.push(TextEdit::new(""));
        self.http.assertion_source.push("status".into());
        self.http.assertion_path_edits.push(TextEdit::new(""));
        self.http.assertion_operator.push("eq".into());
        self.http.assertion_expected_edits
            .push(TextEdit::new("200"));
        self.mark_http_dirty(tx);
    }

    pub(crate) fn remove_http_extraction(&mut self, index: usize, tx: &mut Tx) {
        if index < self.http.extraction_name_edits.len() {
            self.http.extraction_name_edits.remove(index);
            self.http.extraction_source.remove(index);
            self.http.extraction_path_edits.remove(index);
            self.mark_http_dirty(tx);
        }
    }

    pub(crate) fn remove_http_assertion(&mut self, index: usize, tx: &mut Tx) {
        if index < self.http.assertion_name_edits.len() {
            self.http.assertion_name_edits.remove(index);
            self.http.assertion_source.remove(index);
            self.http.assertion_path_edits.remove(index);
            self.http.assertion_operator.remove(index);
            self.http.assertion_expected_edits.remove(index);
            self.mark_http_dirty(tx);
        }
    }

    pub(crate) fn cycle_http_runtime_source(&mut self, extraction: bool, index: usize, tx: &mut Tx) {
        const EXTRACTION: [&str; 2] = ["json", "header"];
        const ASSERTION: [&str; 4] = ["status", "json", "header", "durationMs"];
        let values = if extraction {
            &self.http.extraction_source
        } else {
            &self.http.assertion_source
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
            if let Some(value) = self.http.extraction_source.get_mut(index) {
                *value = next.into();
            }
        } else if let Some(value) = self.http.assertion_source.get_mut(index) {
            *value = next.into();
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn cycle_http_assertion_operator(&mut self, index: usize, tx: &mut Tx) {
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
        let Some(current) = self.http.assertion_operator.get(index).cloned() else {
            return;
        };
        let next = OPERATORS
            .iter()
            .position(|choice| *choice == current)
            .map_or(OPERATORS[0], |position| {
                OPERATORS[(position + 1) % OPERATORS.len()]
            });
        if let Some(value) = self.http.assertion_operator.get_mut(index) {
            *value = next.into();
        }
        self.mark_http_dirty(tx);
    }

    pub(crate) fn apply_http_transport_editor(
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
        let timeout = self.http.transport_timeout_edit.text.trim();
        if timeout.is_empty() {
            transport.remove("timeoutMs");
        } else {
            let value = timeout
                .parse::<u64>()
                .map_err(|_| "timeout must be a positive integer".to_string())?;
            transport.insert("timeoutMs".into(), value.into());
        }
        let max_response = self.http.transport_max_response_edit.text.trim();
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
        let max_redirects = self.http.transport_max_redirects_edit.text.trim();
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
        match self.http.transport_follow_redirects {
            1 => transport.insert("followRedirects".into(), true.into()),
            2 => transport.insert("followRedirects".into(), false.into()),
            _ => transport.remove("followRedirects"),
        };
        match self.http.transport_skip_certificate_verification {
            1 => transport.insert("skipCertificateVerification".into(), true.into()),
            2 => transport.insert("skipCertificateVerification".into(), false.into()),
            _ => transport.remove("skipCertificateVerification"),
        };
        match self.http.transport_encode_url {
            1 => transport.insert("encodeUrl".into(), true.into()),
            2 => transport.insert("encodeUrl".into(), false.into()),
            _ => transport.remove("encodeUrl"),
        };
        match self.http.transport_protocol_version {
            1 => transport.insert("protocolVersion".into(), "http1".into()),
            2 => transport.insert("protocolVersion".into(), "http2".into()),
            _ => transport.remove("protocolVersion"),
        };
        match self.http.transport_follow_original_method {
            1 => transport.insert("followOriginalHttpMethod".into(), true.into()),
            2 => transport.insert("followOriginalHttpMethod".into(), false.into()),
            _ => transport.remove("followOriginalHttpMethod"),
        };
        match self.http.transport_follow_authorization_header {
            1 => transport.insert("followAuthorizationHeader".into(), true.into()),
            2 => transport.insert("followAuthorizationHeader".into(), false.into()),
            _ => transport.remove("followAuthorizationHeader"),
        };
        match self.http.transport_remove_referer_header {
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

    pub(crate) fn cycle_http_transport_option(value: &mut u8) {
        *value = (*value + 1) % 3;
    }

    pub(crate) fn save_http_current(&mut self) {
        let Some(id) = self.http.selected else {
            self.http.dirty = false;
            self.http.dirty_deadline = None;
            return;
        };
        let body_type = self.http.body_type.clone();
        let body_text = if body_type == "graphql" && !self.http.graphql_raw_invalid {
            self.compose_http_graphql_draft()
        } else {
            self.http.body_edit.text.clone()
        };
        let query = Self::collect_http_entries(
            &self.http.param_key_edits,
            &self.http.param_value_edits,
            &self.http.param_enabled,
            &self.http.param_description_edits,
        );
        let headers = Self::collect_http_entries(
            &self.http.header_key_edits,
            &self.http.header_value_edits,
            &self.http.header_enabled,
            &self.http.header_description_edits,
        );
        let (extractions, assertions) = match self.collect_http_runtime_rules() {
            Ok(rules) => rules,
            Err(message) => {
                self.status = format!("Runtime not saved: {message}");
                return;
            }
        };
        let current_runtime = self
            .http.snap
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
            &self.http.pre_script_edit.text,
            &self.http.post_script_edit.text,
        );
        let runtime = scripta_core::write_http_runtime_rules(
            Some(&runtime_with_scripts),
            &extractions,
            &assertions,
        );
        let patch_name = self.http.name_edit.text.trim().to_string();
        let patch_url = self.http.url_edit.text.trim().to_string();
        let patch_form = self.collect_http_form_entries();
        let patch_auth_kind = self.http.auth_kind.clone();
        let patch_auth_aws = (self.http.auth_kind == "awssigv4").then(|| scripta_core::HttpAwsSigV4Auth {
            access_key_id: self.http.auth_aws_access_key_edit.text.clone(),
            secret_access_key: self.http.auth_aws_secret_key_edit.text.clone(),
            region: self.http.auth_aws_region_edit.text.clone(),
            service: self.http.auth_aws_service_edit.text.clone(),
            session_token: (!self.http.auth_aws_session_token_edit.text.is_empty())
                .then(|| self.http.auth_aws_session_token_edit.text.clone()),
        });
        let patch_auth_oauth2 = (self.http.auth_kind == "oauth2").then(|| scripta_core::oauth2::HttpOAuth2Auth {
            grant_type: self.http.auth_oauth_grant_type_edit.text.trim().to_string(),
            redirect_uri: (!self.http.auth_oauth_redirect_uri_edit.text.is_empty())
                .then(|| self.http.auth_oauth_redirect_uri_edit.text.clone()),
            token_url: self.http.auth_oauth_token_url_edit.text.clone(),
            client_id: (!self.http.auth_oauth_client_id_edit.text.is_empty())
                .then(|| self.http.auth_oauth_client_id_edit.text.clone()),
            client_secret: (!self.http.auth_oauth_client_secret_edit.text.is_empty())
                .then(|| self.http.auth_oauth_client_secret_edit.text.clone()),
            scope: (!self.http.auth_oauth_scope_edit.text.is_empty())
                .then(|| self.http.auth_oauth_scope_edit.text.clone()),
            audience: (!self.http.auth_oauth_audience_edit.text.is_empty())
                .then(|| self.http.auth_oauth_audience_edit.text.clone()),
            client_auth: (!self.http.auth_oauth_client_auth_edit.text.is_empty())
                .then(|| self.http.auth_oauth_client_auth_edit.text.clone()),
            header_prefix: (!self.http.auth_oauth_header_prefix_edit.text.is_empty())
                .then(|| self.http.auth_oauth_header_prefix_edit.text.clone()),
            token_variable: (!self.http.auth_oauth_token_variable_edit.text.is_empty())
                .then(|| self.http.auth_oauth_token_variable_edit.text.clone()),
            ..scripta_core::oauth2::HttpOAuth2Auth::default()
        });
        let patch_auth_token = (!self.http.auth_token_edit.text.is_empty())
            .then(|| self.http.auth_token_edit.text.clone());
        let patch_auth_username = (!self.http.auth_username_edit.text.is_empty())
            .then(|| self.http.auth_username_edit.text.clone());
        let patch_auth_password = (!self.http.auth_password_edit.text.is_empty())
            .then(|| self.http.auth_password_edit.text.clone());
        let patch_auth_key = (!self.http.auth_key_edit.text.is_empty())
            .then(|| self.http.auth_key_edit.text.clone());
        let patch_auth_value = (!self.http.auth_value_edit.text.is_empty())
            .then(|| self.http.auth_value_edit.text.clone());
        let patch_auth_location = (self.http.auth_kind == "apikey").then(|| {
            if self.http.auth_location_query {
                "query".into()
            } else {
                "header".into()
            }
        });
        let patch_description = self.http.description_edit.text.clone();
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
                aws_sig_v4: patch_auth_aws,
                oauth2: patch_auth_oauth2,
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
                self.http.dirty = false;
                self.http.dirty_deadline = None;
                self.http.script_trusted = self
                    .http.snap
                    .request(id)
                    .is_some_and(|request| self.http_scripts_are_trusted(request));
                self.status = "Request saved".into();
            }
            Err(error) => self.status = format!("Request save failed: {error}"),
        }
    }

    pub(crate) fn toggle_http_folder_open(&mut self, id: Id) {
        let Some(folder) = self
            .http.snap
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

    pub(crate) fn duplicate_http_request(&mut self, id: Id) {
        match self.svc_http(|v| v.duplicate_request(id)) {
            Ok(copy) => {
                self.select_http_request(copy);
                self.status = "Request duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate failed: {error}"),
        }
    }

    pub(crate) fn reveal_http_request_in_file_manager(&mut self, id: Id) {
        let Some(request) = self.http.snap.request(id) else {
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

    pub(crate) fn new_http_request(&mut self) {
        match self
            .service().with_http(|v| v.create_request("New request", self.http.selected_folder))
        {
            Ok(id) => {
                self.select_http_request(id);
                self.status = "Request created".into();
                self.donation_created("http");
            }
            Err(error) => self.status = format!("Create request failed: {error}"),
        }
    }

    pub(crate) fn new_http_request_with_url(&mut self, url: String) {
        match self
            .service().with_http(|v| v.create_request("New request", self.http.selected_folder))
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

    pub(crate) fn new_http_websocket_request(&mut self) {
        match self
            .service().with_http(|v| v.create_request("New WebSocket", self.http.selected_folder))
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

    pub(crate) fn cycle_http_method(&mut self) {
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

    pub(crate) fn toggle_http_favorite(&mut self, id: Id) {
        let Some(request) = self.http.snap.request(id).cloned() else {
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

    pub(crate) fn trash_or_restore_http_request(&mut self, id: Id, trash: bool) {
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

    pub(crate) fn active_http_execution_variables(&self) -> BTreeMap<String, String> {
        let active = self.http.snap.active_environment_id().and_then(|id| {
            self.http.snap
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
        variables.extend(self.http.snap.session_variables().clone());
        variables
    }

    pub(crate) fn active_http_secret_values(&self) -> Vec<String> {
        let mut values = self
            .http.snap
            .active_environment_id()
            .and_then(|id| {
                self.http.snap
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
        values.extend(self.http.snap.session_variables().values().cloned());
        values.retain(|value| !value.is_empty());
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        values
    }

    pub(crate) fn active_http_preview_variables(&self) -> BTreeMap<String, String> {
        let active = self.http.snap.active_environment_id().and_then(|id| {
            self.http.snap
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
        for key in self.http.snap.session_variables().keys() {
            variables.insert(key.clone(), "••••••".into());
        }
        variables
    }

    pub(crate) fn redact_http_text(text: &mut String, secrets: &[String]) {
        for secret in secrets {
            if !secret.is_empty() && text.contains(secret) {
                *text = text.replace(secret, "••••••");
            }
        }
    }

    pub(crate) fn redact_http_request_snapshot(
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

    pub(crate) fn redact_http_response_snapshot(response: &mut HttpResponseSnapshot, secrets: &[String]) {
        for header in &mut response.headers {
            Self::redact_http_text(&mut header.key, secrets);
            Self::redact_http_text(&mut header.value, secrets);
        }
        Self::redact_http_text(&mut response.body, secrets);
    }

    pub(crate) fn close_http_websocket(&mut self) {
        if let Some(connection) = self.http.ws_connection.take() {
            connection.disconnect();
        }
        self.http.ws_request_id = None;
        self.http.ws_environment_key = None;
        self.http.ws_vault_root = None;
        self.http.ws_state = "closed".into();
    }

    pub(crate) fn toggle_http_websocket(&mut self) {
        let Some(id) = self.http.selected else {
            return;
        };
        if self.http.ws_request_id == Some(id)
            && matches!(
                self.http.ws_state.as_str(),
                "connecting" | "open" | "closing"
            )
        {
            self.close_http_websocket();
            self.status = "WebSocket disconnected".into();
            return;
        }
        self.close_http_websocket();
        if self.http.dirty {
            self.save_http_current();
        }
        let Ok((request, variables, _)) = self.http_websocket_materialize() else {
            self.status = "Select a WebSocket request".into();
            return;
        };
        match scripta_core::build_http_websocket_connect_input(&request, &variables) {
            Ok((url, headers)) => {
                self.http.ws_connection = Some(scripta_core::connect_http_websocket_with_headers(
                    url, headers,
                ));
                self.http.ws_request_id = Some(id);
                self.http.ws_environment_key =
                    Some(format!("{:?}", self.http.snap.active_environment_id()));
                self.http.ws_vault_root = Some(self.root.clone());
                self.http.editor_tab = HttpEditorTab::Message;
                self.http.ws_state = "connecting".into();
                self.http.ws_close_code = None;
                self.http.ws_error = None;
                self.http.ws_messages.clear();
                self.http.ws_dropped = 0;
                self.http.response_tab = HttpResponseTab::Response;
                self.status = "Connecting WebSocket…".into();
            }
            Err(error) => {
                self.http.ws_state = "error".into();
                self.http.ws_error = Some(error.clone());
                self.status = format!("WebSocket invalid: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn append_http_console_entry(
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

    pub(crate) fn record_http_console_execution(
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
            if let Some(pending_id) = self.http.pending_console_entry.take() {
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

    pub(crate) fn start_http_terminal(&mut self) {
        if self.http.terminal.is_some() {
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
                self.http.terminal = Some(session);
                self.status = "Terminal started".into();
            }
            Err(error) => self.status = format!("Terminal failed: {error}"),
        }
    }

    pub(crate) fn submit_http_terminal_command(&mut self) {
        self.start_http_terminal();
        let command = self.http.terminal_input.text.clone();
        self.http.terminal_input.replace_text("");
        if command.trim().is_empty() {
            return;
        }
        if let Some(session) = &mut self.http.terminal {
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

    pub(crate) fn interrupt_http_terminal(&mut self) {
        if let Some(session) = &mut self.http.terminal {
            let _ = session.writer.write_all(b"");
            let _ = session.writer.flush();
        }
    }

    pub(crate) fn restart_http_terminal(&mut self) {
        if let Some(session) = &mut self.http.terminal {
            let _ = session.child.kill();
        }
        self.http.terminal = None;
        self.start_http_terminal();
    }

    pub(crate) fn poll_http_terminal(&mut self) -> bool {
        let mut received = false;
        if let Some(session) = &mut self.http.terminal {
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

    pub(crate) fn open_http_cookie_dialog(&mut self) {
        self.http.cookie_dialog_open = true;
        self.http.cookie_query.replace_text("");
        self.http.cookie_edit_index = None;
        self.http.cookie_error = None;
    }

    pub(crate) fn add_http_cookie(&mut self) {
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
            self.http.cookie_edit_index = records.iter().position(|record| record.cookie == raw);
            self.populate_http_cookie_editor(&raw, &domain);
            self.http.cookie_error = None;
            self.status = "Cookie added".into();
        } else {
            self.http.cookie_error = Some("Could not add cookie".into());
        }
    }

    pub(crate) fn populate_http_cookie_editor(&mut self, raw: &str, domain: &str) {
        self.http.cookie_raw_edit.replace_text(raw.to_string());
        self.http.cookie_raw_mode = false;
        if let Ok(fields) = scripta_core::parse_http_cookie_fields(raw, domain) {
            self.http.cookie_name_edit.replace_text(fields.name);
            self.http.cookie_value_edit.replace_text(fields.value);
            self.http.cookie_domain_edit.replace_text(fields.domain);
            self.http.cookie_path_edit.replace_text(fields.path);
            self.http.cookie_expires_edit.replace_text(fields.expires);
            self.http.cookie_max_age = fields.max_age;
            self.http.cookie_secure = fields.secure;
            self.http.cookie_http_only = fields.http_only;
            self.http.cookie_host_only = fields.host_only;
            self.http.cookie_extra = fields.extra;
        } else {
            self.http.cookie_name_edit.replace_text("");
            self.http.cookie_value_edit.replace_text("");
            self.http.cookie_domain_edit
                .replace_text(domain.to_string());
            self.http.cookie_path_edit.replace_text("/");
            self.http.cookie_expires_edit.replace_text("");
            self.http.cookie_max_age.clear();
            self.http.cookie_secure = false;
            self.http.cookie_http_only = false;
            self.http.cookie_host_only = true;
            self.http.cookie_extra.clear();
        }
    }

    pub(crate) fn edit_http_cookie(&mut self, index: usize) {
        let scope = self.root.to_string_lossy().into_owned();
        if let Some(record) = scripta_core::list_http_cookie_records(&scope).get(index) {
            self.http.cookie_edit_index = Some(index);
            let (_, _, domain, _, _, _, _) = cookie_display_fields(record);
            self.populate_http_cookie_editor(&record.cookie, &domain);
            self.http.cookie_error = None;
        }
    }

    /// Upstream editable-table semantics: clicking a cell turns it into an
    /// input, and committing (Enter) writes just that field through the same
    /// parse/serialize/save path the structured editor uses.
    pub(crate) fn commit_http_cookie_cell(&mut self) {
        let Some((index, column)) = self.http.cookie_editing_cell else {
            return;
        };
        let scope = self.root.to_string_lossy().into_owned();
        let records = scripta_core::list_http_cookie_records(&scope);
        let Some(record) = records.get(index) else {
            self.http.cookie_editing_cell = None;
            return;
        };
        let fallback = record
            .url
            .parse::<url::Url>()
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        if let Ok(mut fields) = scripta_core::parse_http_cookie_fields(&record.cookie, &fallback) {
            let value = self.http.cookie_cell_edit.text.trim().to_string();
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
        self.http.cookie_editing_cell = None;
    }

    pub(crate) fn toggle_http_cookie_flag(&mut self, index: usize, secure_flag: bool) {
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

    pub(crate) fn save_http_cookie_edit(&mut self) {
        let Some(index) = self.http.cookie_edit_index else {
            return;
        };
        let scope = self.root.to_string_lossy().into_owned();
        let records = scripta_core::list_http_cookie_records(&scope);
        let Some(record) = records.get(index) else {
            self.http.cookie_error = Some("Cookie no longer exists".into());
            return;
        };
        let original_domain = record
            .url
            .parse::<url::Url>()
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "localhost".into());
        let (raw, domain) = if self.http.cookie_raw_mode {
            let raw = self.http.cookie_raw_edit.text.clone();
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
                    self.http.cookie_error = Some("Invalid cookie fields".into());
                    return;
                }
            }
        };
        if scripta_core::save_http_cookie_record(&scope, &domain, &raw, Some(index)) {
            self.http.cookie_edit_index = None;
            self.http.cookie_error = None;
            self.status = "Cookie saved".into();
        } else {
            self.http.cookie_error = Some("Invalid cookie string".into());
        }
    }

    pub(crate) fn clear_http_cookie_dialog(&mut self) {
        let scope = self.root.to_string_lossy().into_owned();
        if scripta_core::clear_http_cookies(&scope) {
            self.http.cookie_edit_index = None;
            self.status = "Cookies cleared".into();
        }
    }

    pub(crate) fn clear_http_console(&mut self) {
        clear_console_entries();
        self.http.console_selected = None;
        self.status = "HTTP console cleared".into();
    }

    pub(crate) fn toggle_http_devtools(&mut self, tab: u8) {
        if self.http.devtools_open && self.http.devtools_tab == tab {
            self.http.devtools_open = false;
        } else {
            self.http.devtools_open = true;
            self.http.devtools_tab = tab;
            if tab == 1 {
                self.start_http_terminal();
            }
        }
    }

    pub(crate) fn clear_http_websocket_log(&mut self) {
        self.http.ws_messages.clear();
        self.http.ws_dropped = 0;
    }
}

/// upstream codemirror-graphql completion: recompute candidates at the caret
/// after edits or caret moves; the session closes when the context yields
/// nothing (caret outside a selection set, unresolvable path, no matches)
pub(crate) fn refresh_graphql_completion(s: &mut State) {
    let (text, focus) = {
        let edit = &s.http.graphql_query_edit;
        (edit.text.clone(), edit.focus.min(edit.text.len()))
    };
    let candidates = s
        .http
        .graphql_schema
        .as_ref()
        .and_then(|schema| scripta_core::graphql_completion::complete(schema, &text, focus));
    match candidates {
        Some((candidates, word_start)) if !candidates.is_empty() => {
            let len = candidates.len();
            let session = s.http.graphql_completion.get_or_insert(
                crate::http_ui_state::GraphqlCompletionState {
                    candidates: Vec::new(),
                    selected: 0,
                    word_start,
                },
            );
            session.candidates = candidates;
            session.word_start = word_start;
            if session.selected >= len {
                session.selected = 0;
            }
        }
        _ => s.http.graphql_completion = None,
    }
}

/// accept the active candidate: replace the partial word with the field name
pub(crate) fn accept_graphql_completion(s: &mut State, tx: &mut Tx) {
    let Some(session) = s.http.graphql_completion.take() else {
        return;
    };
    let Some(candidate) = session.candidates.get(session.selected) else {
        return;
    };
    let name = candidate.name.clone();
    let edit = &mut s.http.graphql_query_edit;
    let focus = edit.focus.min(edit.text.len());
    if session.word_start <= focus {
        edit.set_selection(session.word_start, focus);
        edit.insert(&name);
    }
    s.mark_http_dirty(tx);
}

/// key routing while the completion popup is open: navigation, accept,
/// dismiss — returns true when the key was consumed, mirroring upstream's
/// completion keymap (Down/Up/Enter/Tab/Escape)
pub(crate) fn graphql_completion_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(session) = &mut s.http.graphql_completion else {
        return false;
    };
    let len = session.candidates.len();
    if len == 0 {
        return false;
    }
    match ev.key {
        Key::Down => {
            session.selected = (session.selected + 1) % len;
            true
        }
        Key::Up => {
            session.selected = if session.selected == 0 { len - 1 } else { session.selected - 1 };
            true
        }
        Key::Enter | Key::Tab => {
            accept_graphql_completion(s, tx);
            true
        }
        Key::Escape => {
            s.http.graphql_completion = None;
            true
        }
        _ => false,
    }
}
