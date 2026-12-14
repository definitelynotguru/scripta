//! AI workspace write tools: massCode's `create_workspace_items` and a
//! documented subset of `propose_workspace_changes`, executed against the
//! saved vault with reversible undo capture.
//!
//! Upstream's full schema surface (folders operations, HTTP definitions,
//! environments, tags, runtime patches) is substantially larger; unsupported
//! operations return upstream-shaped errors instead of silently succeeding.

use crate::model::{FragmentPatch, NewFragment, SnippetPatch};
use crate::notes::{NotePatch, NotesVault};
use crate::http::{HttpRequestPatch, HttpVault};
use crate::vault::Vault;
use serde_json::{json, Value};

/// JSON schemas for the workspace write tools, modeled on massCode's
/// `workspaceTools.ts` descriptions (condensed but semantically aligned).
pub fn workspace_write_tools_schema() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "create_workspace_items",
                "description": "Create new saved snippets or notes in the user's vault. Use this for pure creation requests. Read the structure first when placing items into folders; use null folderId for inbox/root. Do not invent IDs. Creation is reversible through the app's task Undo.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "items": {
                            "type": "array",
                            "minItems": 1,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "space": { "type": "string", "enum": ["code", "notes"] },
                                    "name": { "type": "string", "description": "Vault-safe item name: no slash, backslash, colon, quotes or brackets." },
                                    "folderId": { "type": ["integer", "null"], "description": "Existing folder ID; null means inbox/root." },
                                    "content": { "type": "string", "description": "Note Markdown or the snippet's first fragment content." },
                                    "language": { "type": "string", "description": "Snippet fragment language, e.g. typescript, python." },
                                    "label": { "type": "string", "description": "Snippet fragment label; defaults to the item name plus extension." }
                                },
                                "required": ["space", "name"]
                            }
                        }
                    },
                    "required": ["items"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "propose_edit",
                "description": "Propose a full-content replacement for the user's CURRENTLY OPEN live editor draft (the open code fragment or note). The user reviews the proposal in the AI panel and applies or discards it; never claim the edit landed before that. Use this instead of propose_workspace_changes content updates for live editor text.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "summary": { "type": "string", "description": "One-sentence description of the edit for the review row." },
                        "content": { "type": "string", "description": "The complete replacement content for the open editor." }
                    },
                    "required": ["content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "propose_workspace_changes",
                "description": "Apply requested reversible changes to EXISTING saved snippets and notes. Read items first with search_vault/read_vault_item. Supported item actions: update (fields name, description, content, isFavorites, folderId; HTTP also url and method), trash and restore. Folder actions: create (fields name, parentId), update (fields name, parentId) and delete; folder delete removes descendant folders and trashes contained records and CANNOT be undone. HTTP environment actions (kind environments): create/update/delete/activate — variables are a patch, unset removes named non-secret keys, protected keys cannot be written or unset, sensitive-looking key names are rejected, activate uses environmentId (null deactivates), create accepts activate:true; environment deletion is irreversible. For code, content updates the snippet's first fragment. HTTP item updates also accept protocol, headers, query, bodyType, body, formData, auth and runtime patches — runtime shallow-merges preserving omitted fields, transport merges key-by-key, runtime.unsetTransport removes only named transport overrides, scripts conflicts with runtime in one operation, and redacted placeholders are rejected. Reversible effects are collected by task Undo. Permanent deletion, folder operations and HTTP definition edits are not supported here; tell the user instead of guessing.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "summary": { "type": "string", "description": "One-sentence summary of the batch for the user." },
                        "confirmIrreversible": { "type": "boolean", "description": "Set true only after the user explicitly confirmed irreversible deletions in chat." },
                        "operations": {
                            "type": "array",
                            "minItems": 1,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "space": { "type": "string", "enum": ["code", "notes", "http"] },
                                    "kind": { "type": "string", "enum": ["item", "folder", "environments"] },
                                    "action": { "type": "string", "enum": ["create", "update", "trash", "restore", "delete", "activate"] },
                                    "id": { "type": "integer", "description": "Existing saved item ID." },
                                    "fields": {
                                        "type": "object",
                                        "properties": {
                                            "name": { "type": "string" },
                                            "description": { "type": ["string", "null"] },
                                            "content": { "type": "string" },
                                            "isFavorites": { "type": "boolean" },
                                            "url": { "type": "string", "description": "HTTP requests only." },
                                            "method": { "type": "string", "description": "HTTP requests only, e.g. GET, POST." },
                                            "folderId": { "type": ["integer", "null"] },
                                            "variables": { "type": "object", "description": "Environments only: non-secret variables as a patch; unset removes named keys. Protected keys cannot be written.", "additionalProperties": { "type": "string" } },
                                            "unset": { "type": "array", "items": { "type": "string" }, "description": "Environments only: non-secret variable keys to remove." },
                                            "environmentId": { "type": ["integer", "null"], "description": "Environments activate only; null deactivates." },
                                            "activate": { "type": "boolean", "description": "Environment create only: activate the new environment in the same operation." }
                                        }
                                    }
                                },
                                "required": ["space", "kind", "action", "id"]
                            }
                        }
                    },
                    "required": ["summary", "operations"]
                }
            }
        }
    ])
}

/// One reversible mutation, captured before application so the app can undo
/// the whole batch the way massCode's task Undo reverses AI writes.
#[derive(Clone, Debug)]
pub enum UndoEntry {
    Snippet {
        before: crate::model::Snippet,
    },
    Note {
        before: crate::notes::Note,
    },
    CreatedSnippet {
        id: crate::model::Id,
    },
    CreatedNote {
        id: crate::model::Id,
    },
    SnippetFolder {
        before: crate::model::Folder,
    },
    NoteFolder {
        before: crate::model::Folder,
    },
    CreatedSnippetFolder {
        id: crate::model::Id,
    },
    CreatedNoteFolder {
        id: crate::model::Id,
    },
    HttpRequest {
        before: crate::http::HttpRequest,
    },
    Environment {
        before: crate::http::HttpEnvironment,
        active_before: Option<crate::model::Id>,
    },
    CreatedEnvironment {
        id: crate::model::Id,
        active_before: Option<crate::model::Id>,
    },
    EnvironmentActivation {
        active_before: Option<crate::model::Id>,
    },
}

#[derive(Clone, Debug)]
pub struct WriteOutcome {
    pub result: Value,
    pub undo: Vec<UndoEntry>,
    pub summary: String,
}

fn error_result(code: &str, hint: &str) -> Value {
    json!({ "error": code, "hint": hint })
}

fn invalid_args(hint: &str) -> WriteOutcome {
    WriteOutcome {
        result: error_result("INVALID_ARGUMENTS", hint),
        undo: Vec::new(),
        summary: String::new(),
    }
}

/// Execute one write tool call against saved storage, capturing undo entries.
pub fn execute_workspace_write(
    vault: &mut Vault,
    notes: &mut NotesVault,
    http: &mut HttpVault,
    name: &str,
    arguments: &str,
) -> WriteOutcome {
    let args: Value = match serde_json::from_str(arguments) {
        Ok(value) => value,
        Err(_) => {
            return WriteOutcome {
                result: error_result(
                    "INVALID_JSON",
                    "Return valid JSON arguments matching the tool schema. Do not wrap them in Markdown.",
                ),
                undo: Vec::new(),
                summary: String::new(),
            }
        }
    };
    match name {
        "create_workspace_items" => create_items(vault, notes, &args),
        "propose_workspace_changes" => propose_changes(vault, notes, http, &args),
        _ => invalid_args("Unknown workspace write tool."),
    }
}

fn create_items(vault: &mut Vault, notes: &mut NotesVault, args: &Value) -> WriteOutcome {
    let Some(items) = args.get("items").and_then(Value::as_array) else {
        return invalid_args("Correct these arguments to match the tool schema.");
    };
    let mut undo = Vec::new();
    let mut created = Vec::new();
    for item in items {
        let space = item.get("space").and_then(Value::as_str).unwrap_or("");
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() {
            return WriteOutcome {
                result: error_result(
                    "INVALID_NAME",
                    "Use a vault-safe item name: no slash, backslash, colon, quotes, brackets or other filesystem-reserved characters.",
                ),
                undo,
                summary: String::new(),
            };
        }
        let folder_id = item
            .get("folderId")
            .and_then(Value::as_i64)
            .map(|value| value as crate::model::Id);
        let content = item
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match space {
            "code" => {
                let id = match vault.create_snippet(name, folder_id, None) {
                    Ok(id) => id,
                    Err(error) => {
                        return WriteOutcome {
                            result: error_result("INVALID_WORKSPACE_OPERATION", &error.to_string()),
                            undo,
                            summary: String::new(),
                        }
                    }
                };
                let language = item
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("plain_text")
                    .to_string();
                let label = item
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{name}.txt"));
                if !content.is_empty() || item.get("language").is_some() {
                    let _ = vault.create_fragment(
                        id,
                        NewFragment {
                            label,
                            language,
                            value: content.clone(),
                        },
                    );
                }
                undo.push(UndoEntry::CreatedSnippet { id });
                created.push(json!({ "space": "code", "id": id, "name": name }));
            }
            "notes" => {
                let id = match notes.create_note(name, folder_id, None) {
                    Ok(id) => id,
                    Err(error) => {
                        return WriteOutcome {
                            result: error_result("INVALID_WORKSPACE_OPERATION", &error.to_string()),
                            undo,
                            summary: String::new(),
                        }
                    }
                };
                if !content.is_empty() {
                    let _ = notes.update_note(
                        id,
                        NotePatch {
                            content: Some(content.clone()),
                            ..Default::default()
                        },
                    );
                }
                undo.push(UndoEntry::CreatedNote { id });
                created.push(json!({ "space": "notes", "id": id, "name": name }));
            }
            _ => return invalid_args("space must be code or notes."),
        }
    }
    WriteOutcome {
        result: json!({ "created": created }),
        undo,
        summary: format!("Created {} item(s)", created.len()),
    }
}

fn propose_changes(vault: &mut Vault, notes: &mut NotesVault, http: &mut HttpVault, args: &Value) -> WriteOutcome {
    let summary = args
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some(operations) = args.get("operations").and_then(Value::as_array) else {
        return invalid_args("Correct these arguments to match the tool schema.");
    };
    let confirm = args.get("confirmIrreversible").and_then(Value::as_bool) == Some(true);
    let irreversible = operations.iter().any(|operation| {
        operation.get("action").and_then(Value::as_str) == Some("delete")
    });
    if irreversible && !confirm {
        return WriteOutcome {
            result: error_result(
                "IRREVERSIBLE_REQUIRES_REVIEW",
                "This batch includes irreversible deletions with no Undo. Ask the user to confirm explicitly in chat, then resend the identical batch with confirmIrreversible:true. Never claim deletion succeeded before that.",
            ),
            undo: Vec::new(),
            summary,
        };
    }
    let mut undo = Vec::new();
    let mut applied = Vec::new();
    for operation in operations {
        let space = operation.get("space").and_then(Value::as_str).unwrap_or("");
        let action = operation.get("action").and_then(Value::as_str).unwrap_or("");
        let id = operation
            .get("id")
            .and_then(Value::as_i64)
            .unwrap_or(0) as crate::model::Id;
        let action_str = operation.get("action").and_then(Value::as_str).unwrap_or("");
        let is_environments = operation.get("kind").and_then(Value::as_str) == Some("environments");
        if id == 0 && action_str != "create" && !is_environments {
            return WriteOutcome {
                result: error_result(
                    "INVALID_TARGET",
                    "Creation requires a name and no ID. Updates require an existing ID.",
                ),
                undo,
                summary,
            };
        }
        let outcome = match (space, action) {
            ("code", "trash") => apply_snippet(vault, id, &mut undo, |vault, id| {
                vault.trash_snippet(id).map_err(|error| error.to_string())
            }),
            ("code", "restore") => apply_snippet(vault, id, &mut undo, |vault, id| {
                vault.restore_snippet(id).map_err(|error| error.to_string())
            }),
            ("code", "update") if operation.get("kind").and_then(Value::as_str) != Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_snippet(vault, id, &mut undo, |vault, id| {
                    update_snippet_fields(vault, id, &fields)
                })
            }
            ("notes", "trash") => apply_note(notes, id, &mut undo, |notes, id| {
                notes.trash_note(id).map_err(|error| error.to_string())
            }),
            ("notes", "restore") => apply_note(notes, id, &mut undo, |notes, id| {
                notes.restore_note(id).map_err(|error| error.to_string())
            }),
            ("notes", "update") if operation.get("kind").and_then(Value::as_str) != Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_note(notes, id, &mut undo, |notes, id| {
                    update_note_fields(notes, id, &fields)
                })
            }
            ("code", "create") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_folder_create_vault(vault, &fields, &mut undo)
            }
            ("notes", "create") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_folder_create_notes(notes, &fields, &mut undo)
            }
            ("code", "update") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_folder_update_vault(vault, id, &fields, &mut undo)
            }
            ("notes", "update") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_folder_update_notes(notes, id, &fields, &mut undo)
            }
            ("code", "delete") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                // upstream: folder delete has no Undo
                vault.delete_folder(id).map_err(|error| error.to_string())
            }
            ("notes", "delete") if operation.get("kind").and_then(Value::as_str) == Some("folder") => {
                notes.delete_folder(id).map_err(|error| error.to_string())
            }
            ("http", "trash") if !matches!(operation.get("kind").and_then(Value::as_str), Some("folder") | Some("environments")) => {
                apply_http(http, id, &mut undo, |http, id| {
                    http.update_request(id, HttpRequestPatch { is_deleted: Some(1), ..Default::default() })
                        .map_err(|error| error.to_string())
                })
            }
            ("http", "restore") if !matches!(operation.get("kind").and_then(Value::as_str), Some("folder") | Some("environments")) => {
                apply_http(http, id, &mut undo, |http, id| {
                    http.update_request(id, HttpRequestPatch { is_deleted: Some(0), ..Default::default() })
                        .map_err(|error| error.to_string())
                })
            }
            ("http", "update") if !matches!(operation.get("kind").and_then(Value::as_str), Some("folder") | Some("environments")) => {
                let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
                apply_http(http, id, &mut undo, |http, id| update_http_fields(http, id, &fields))
            }
            ("http", _) if operation.get("kind").and_then(Value::as_str) == Some("environments") => {
                apply_environment_operation(http, operation, &mut undo)
            }
            _ => Err(format!(
                "Unsupported operation {space}/{action}: item update/trash/restore and folder create/update/delete are implemented for code and notes; HTTP supports item update/trash/restore and environment create/update/delete/activate."
            )),
        };
        match outcome {
            Ok(()) => applied.push(json!({ "space": space, "action": action, "id": id })),
            Err(message) => {
                return WriteOutcome {
                    result: error_result("INVALID_WORKSPACE_OPERATION", &message),
                    undo,
                    summary,
                }
            }
        }
    }
    WriteOutcome {
        result: json!({ "applied": applied }),
        undo,
        summary,
    }
}


/// massCode's environment write semantics: variables are a patch, `unset`
/// removes named non-secret keys, protected keys can never be written or
/// unset through the AI, sensitive-looking key names are rejected outright,
/// and deletion is irreversible because it also drops protected credentials.
fn apply_environment_operation(
    http: &mut HttpVault,
    operation: &Value,
    undo: &mut Vec<UndoEntry>,
) -> Result<(), String> {
    use std::collections::BTreeMap;
    let action = operation.get("action").and_then(Value::as_str).unwrap_or("");
    let fields = operation.get("fields").cloned().unwrap_or_else(|| json!({}));
    let id = operation.get("id").and_then(Value::as_i64).unwrap_or(0) as crate::model::Id;
    if !["create", "update", "delete", "activate"].contains(&action) {
        return Err("INVALID_OPERATION: environments support create, update, delete and activate.".into());
    }
    let allowed: &[&str] = match action {
        "create" => &["name", "variables", "activate"],
        "update" => &["name", "variables", "unset"],
        "activate" => &["environmentId"],
        _ => &[],
    };
    let unknown = fields
        .as_object()
        .map(|object| object.keys().any(|key| !allowed.contains(&key.as_str())))
        .unwrap_or(false);
    if unknown {
        return Err(format!(
            "INVALID_OPERATION: action {action} only accepts fields {}.",
            allowed.join(", ")
        ));
    }
    let sensitive = regexless_sensitive_key;
    let parse_variables = |value: Option<&Value>| -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        if let Some(object) = value.and_then(Value::as_object) {
            for (key, entry) in object {
                if let Some(text) = entry.as_str() {
                    out.insert(key.clone(), text.to_string());
                }
            }
        }
        out
    };
    let variables = parse_variables(fields.get("variables"));
    let unset: Vec<String> = fields
        .get("unset")
        .and_then(Value::as_array)
        .map(|array| array.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let environment = if action == "activate" {
        let target = fields.get("environmentId").and_then(Value::as_i64).map(|value| value as crate::model::Id);
        target.and_then(|target| http.environments().iter().find(|environment| environment.id == target).cloned())
    } else {
        http.environments().iter().find(|environment| environment.id == id).cloned()
    };
    if action != "create" && action != "activate" && environment.is_none() {
        return Err("TARGET_UNAVAILABLE: read a live local target before proposing changes.".into());
    }
    if let Some(environment) = &environment {
        let protected: std::collections::HashSet<&str> = environment
            .secret_keys
            .iter()
            .map(String::as_str)
            .collect();
        for key in variables.keys().chain(unset.iter()) {
            if protected.contains(key.as_str()) {
                return Err(format!(
                    "PROTECTED_VARIABLE: {key} is protected. Protected keys cannot be written, revealed or unprotected through the AI; use the app's environment editor."
                ));
            }
        }
    }
    for key in variables.keys() {
        if sensitive(key) {
            return Err(format!(
                "PROTECTED_VARIABLE: {key} looks sensitive (authorization, cookie, password, secret, token, api key or credential). Store it as a protected key in the app's environment editor instead."
            ));
        }
    }
    let active_before = http.active_environment_id();
    match action {
        "create" => {
            let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() || id != 0 {
                return Err("TARGET_UNAVAILABLE: creation requires a name and no ID.".into());
            }
            let new_id = http
                .create_environment(name, variables)
                .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
            if fields.get("activate").and_then(Value::as_bool) == Some(true) {
                http.select_environment(Some(new_id))
                    .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
            }
            undo.push(UndoEntry::CreatedEnvironment { id: new_id, active_before });
            Ok(())
        }
        "update" => {
            let before = environment.clone().expect("validated above");
            let mut merged = before.variables.clone();
            for (key, value) in variables {
                merged.insert(key, value);
            }
            for key in &unset {
                merged.remove(key);
            }
            let name = fields
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| before.name.clone());
            http.update_environment(before.id, Some(name), Some(merged))
                .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
            undo.push(UndoEntry::Environment { before, active_before });
            Ok(())
        }
        "delete" => {
            // upstream: irreversible, removes protected credentials too; the
            // batch-level confirmIrreversible gate has already run
            http.delete_environment(id)
                .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
            Ok(())
        }
        "activate" => {
            let target = fields.get("environmentId");
            if target.is_none() {
                return Err("TARGET_UNAVAILABLE: activate requires fields.environmentId (null deactivates).".into());
            }
            let target = if target.unwrap().is_null() {
                None
            } else {
                let target_id = target.unwrap().as_i64().unwrap_or(0) as crate::model::Id;
                if environment.is_none() {
                    return Err("TARGET_UNAVAILABLE: read a live local target before proposing changes.".into());
                }
                Some(target_id)
            };
            http.select_environment(target)
                .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
            undo.push(UndoEntry::EnvironmentActivation { active_before });
            Ok(())
        }
        _ => unreachable!(),
    }
}

/// Upstream's `redactAiHttp` verbatim: HTTP state serialized for the AI keeps
/// placeholders and structure, but sensitive-keyed values, file bodies, binary
/// bodies and auth material are replaced with `[REDACTED]`, and auth objects
/// reduce to their type alone.
pub fn redact_ai_http_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => {
            let pair_sensitive = items.len() == 2
                && items
                    .first()
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(regexless_sensitive_key);
            if pair_sensitive {
                items[1] = serde_json::Value::String("[REDACTED]".into());
            } else {
                for item in items {
                    redact_ai_http_json(item);
                }
            }
        }
        serde_json::Value::Object(record) => {
            let entry_sensitive = record
                .get("key")
                .or_else(|| record.get("name"))
                .and_then(serde_json::Value::as_str)
                .is_some_and(regexless_sensitive_key);
            let file_value = record.get("type").and_then(serde_json::Value::as_str) == Some("file");
            let binary_body =
                record.get("bodyType").and_then(serde_json::Value::as_str) == Some("binary");
            let expected_sensitive = record
                .get("path")
                .or_else(|| record.get("name"))
                .and_then(serde_json::Value::as_str)
                .is_some_and(regexless_sensitive_key);
            let keys: Vec<String> = record.keys().cloned().collect();
            for key in keys {
                let redact = regexless_sensitive_key(&key)
                    || (entry_sensitive && key == "value")
                    || (file_value && key == "value")
                    || (binary_body && key == "body")
                    || (key == "expected" && expected_sensitive);
                if redact {
                    let child = record.get_mut(&key).expect("key present");
                    if key == "expected" {
                        match child {
                            serde_json::Value::Array(items) => {
                                for item in items.iter_mut() {
                                    if item.is_string() {
                                        *item = serde_json::Value::String("[REDACTED]".into());
                                    }
                                }
                            }
                            serde_json::Value::String(_) => {
                                *child = serde_json::Value::String("[REDACTED]".into());
                            }
                            _ => {}
                        }
                    } else {
                        *child = serde_json::Value::String("[REDACTED]".into());
                    }
                } else if key == "auth" {
                    if let Some(child) = record.get_mut(&key) {
                        if let Some(auth_type) = child
                            .get("type")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                        {
                            *child = serde_json::json!({ "type": auth_type });
                        }
                    }
                } else if let Some(child) = record.get_mut(&key) {
                    redact_ai_http_json(child);
                }
            }
        }
        _ => {}
    }
}

/// key names massCode treats as sensitive when redacting HTTP state for the AI
fn regexless_sensitive_key(key: &str) -> bool {
    let key = key.to_lowercase();
    ["authorization", "cookie", "password", "passwd", "secret", "token", "credential"]
        .iter()
        .any(|needle| key.contains(needle))
        || key.contains("api-key")
        || key.contains("api_key")
        || key.contains("apikey")
}

fn apply_snippet(
    vault: &mut Vault,
    id: crate::model::Id,
    undo: &mut Vec<UndoEntry>,
    apply: impl FnOnce(&mut Vault, crate::model::Id) -> Result<(), String>,
) -> Result<(), String> {
    let Some(before) = vault.snippet(id).cloned() else {
        return Err("TARGET_UNAVAILABLE: read a live local target before proposing changes.".into());
    };
    apply(vault, id)?;
    undo.push(UndoEntry::Snippet { before });
    Ok(())
}

fn apply_note(
    notes: &mut NotesVault,
    id: crate::model::Id,
    undo: &mut Vec<UndoEntry>,
    apply: impl FnOnce(&mut NotesVault, crate::model::Id) -> Result<(), String>,
) -> Result<(), String> {
    let Some(before) = notes.note(id).cloned() else {
        return Err("TARGET_UNAVAILABLE: read a live local target before proposing changes.".into());
    };
    apply(notes, id)?;
    undo.push(UndoEntry::Note { before });
    Ok(())
}


fn apply_folder_create_vault(vault: &mut Vault, fields: &Value, undo: &mut Vec<UndoEntry>) -> Result<(), String> {
    let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() {
        return Err("INVALID_NAME: use a vault-safe folder name.".into());
    }
    let parent = fields
        .get("parentId")
        .and_then(Value::as_i64)
        .map(|value| value as crate::model::Id);
    let id = vault
        .create_folder(name, parent)
        .map_err(|error| error.to_string())?;
    undo.push(UndoEntry::CreatedSnippetFolder { id });
    Ok(())
}

fn apply_folder_create_notes(notes: &mut NotesVault, fields: &Value, undo: &mut Vec<UndoEntry>) -> Result<(), String> {
    let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() {
        return Err("INVALID_NAME: use a vault-safe folder name.".into());
    }
    let parent = fields
        .get("parentId")
        .and_then(Value::as_i64)
        .map(|value| value as crate::model::Id);
    let id = notes
        .create_folder(name, parent)
        .map_err(|error| error.to_string())?;
    undo.push(UndoEntry::CreatedNoteFolder { id });
    Ok(())
}

fn apply_folder_update_vault(vault: &mut Vault, id: crate::model::Id, fields: &Value, undo: &mut Vec<UndoEntry>) -> Result<(), String> {
    let Some(before) = vault.folders().iter().find(|folder| folder.id == id).cloned() else {
        return Err("FOLDER_NOT_FOUND: read the structure and use an existing destination ID.".into());
    };
    let mut patch = crate::model::FolderPatch::default();
    if let Some(name) = fields.get("name").and_then(Value::as_str) {
        patch.name = Some(name.to_string());
    }
    if fields.get("parentId").is_some() {
        patch.parent_id = Some(
            fields
                .get("parentId")
                .and_then(Value::as_i64)
                .map(|value| value as crate::model::Id),
        );
    }
    vault
        .update_folder(id, patch)
        .map_err(|error| error.to_string())?;
    undo.push(UndoEntry::SnippetFolder { before });
    Ok(())
}

fn apply_folder_update_notes(notes: &mut NotesVault, id: crate::model::Id, fields: &Value, undo: &mut Vec<UndoEntry>) -> Result<(), String> {
    let Some(before) = notes.folders().iter().find(|folder| folder.id == id).cloned() else {
        return Err("FOLDER_NOT_FOUND: read the structure and use an existing destination ID.".into());
    };
    let mut patch = crate::model::FolderPatch::default();
    if let Some(name) = fields.get("name").and_then(Value::as_str) {
        patch.name = Some(name.to_string());
    }
    if fields.get("parentId").is_some() {
        patch.parent_id = Some(
            fields
                .get("parentId")
                .and_then(Value::as_i64)
                .map(|value| value as crate::model::Id),
        );
    }
    notes
        .update_folder(id, patch)
        .map_err(|error| error.to_string())?;
    undo.push(UndoEntry::NoteFolder { before });
    Ok(())
}


fn apply_http(
    http: &mut HttpVault,
    id: crate::model::Id,
    undo: &mut Vec<UndoEntry>,
    apply: impl FnOnce(&mut HttpVault, crate::model::Id) -> Result<(), String>,
) -> Result<(), String> {
    let Some(before) = http.requests().iter().find(|request| request.id == id).cloned() else {
        return Err("TARGET_UNAVAILABLE: read a live local target before proposing changes.".into());
    };
    apply(http, id)?;
    undo.push(UndoEntry::HttpRequest { before });
    Ok(())
}

fn update_http_fields(http: &mut HttpVault, id: crate::model::Id, fields: &Value) -> Result<(), String> {
    // upstream: the AI must never echo redacted secrets back into writes
    if fields.to_string().contains("[REDACTED]") {
        return Err("REDACTED_VALUE: the input contains a redacted secret placeholder. Never write redacted values back; omit the field or ask the user.".into());
    }
    let mut patch = HttpRequestPatch::default();
    if let Some(name) = fields.get("name").and_then(Value::as_str) {
        patch.name = Some(name.to_string());
    }
    if let Some(url) = fields.get("url").and_then(Value::as_str) {
        patch.url = Some(url.to_string());
    }
    if let Some(method) = fields.get("method").and_then(Value::as_str) {
        patch.method = Some(method.to_uppercase());
    }
    if let Some(protocol) = fields.get("protocol").and_then(Value::as_str) {
        patch.protocol = Some(Some(protocol.to_string()));
    }
    if let Some(favorite) = fields.get("isFavorites").and_then(Value::as_bool) {
        patch.is_favorites = Some(u8::from(favorite));
    }
    if let Some(description) = fields.get("description").and_then(Value::as_str) {
        patch.description = Some(description.to_string());
    }
    if fields.get("folderId").is_some() {
        patch.folder_id = Some(
            fields
                .get("folderId")
                .and_then(Value::as_i64)
                .map(|value| value as crate::model::Id),
        );
    }
    if let Some(body_type) = fields.get("bodyType").and_then(Value::as_str) {
        patch.body_type = Some(body_type.to_string());
    }
    if fields.get("body").is_some() {
        patch.body = Some(
            fields
                .get("body")
                .and_then(Value::as_str)
                .map(str::to_string),
        );
    }
    if let Some(headers) = fields.get("headers") {
        patch.headers = Some(
            serde_json::from_value(headers.clone())
                .map_err(|error| format!("INVALID_OPERATION: headers must be key/value entries: {error}"))?,
        );
    }
    if let Some(query) = fields.get("query") {
        patch.query = Some(
            serde_json::from_value(query.clone())
                .map_err(|error| format!("INVALID_OPERATION: query must be key/value entries: {error}"))?,
        );
    }
    if let Some(form_data) = fields.get("formData") {
        patch.form_data = Some(
            serde_json::from_value(form_data.clone())
                .map_err(|error| format!("INVALID_OPERATION: formData must be structured entries: {error}"))?,
        );
    }
    if let Some(auth) = fields.get("auth") {
        patch.auth = Some(
            serde_json::from_value(auth.clone())
                .map_err(|error| format!("INVALID_OPERATION: auth must match the massCode auth shape: {error}"))?,
        );
    }
    // upstream: scripts and runtime conflict because both write the runtime
    let runtime_patch = fields.get("runtime");
    let scripts = fields.get("scripts");
    if runtime_patch.is_some() && scripts.is_some() {
        return Err("CONFLICTING_RUNTIME: do not combine scripts with runtime in one operation; runtime.scripts already carries them.".into());
    }
    // runtime-only operations legitimately carry no scalar patch fields
    if patch != HttpRequestPatch::default() {
        http.update_request(id, patch).map_err(|error| error.to_string())?;
    }
    if runtime_patch.is_some() || scripts.is_some() {
        apply_runtime_patch(http, id, runtime_patch, scripts)?;
    }
    Ok(())
}

/// massCode's mergeRuntime semantics: the patch shallow-merges into the
/// current runtime top-level, `transport` merges key-by-key, `unsetTransport`
/// removes only named transport overrides, and setting a transport key that
/// is simultaneously unset is a conflict.
fn apply_runtime_patch(
    http: &mut HttpVault,
    id: crate::model::Id,
    runtime_patch: Option<&Value>,
    scripts: Option<&Value>,
) -> Result<(), String> {
    let current = http
        .request(id)
        .and_then(|request| request.runtime.clone())
        .unwrap_or(serde_yaml::Value::Null);
    let mut merged = serde_yaml::Mapping::new();
    if let serde_yaml::Value::Mapping(map) = &current {
        merged = map.clone();
    }
    let patch_json = match (runtime_patch, scripts) {
        (Some(patch), _) => patch.clone(),
        (None, Some(scripts)) => json!({ "scripts": scripts, "version": 2 }),
        _ => json!({}),
    };
    let patch_yaml = serde_yaml::to_value(&patch_json).map_err(|error| error.to_string())?;
    let serde_yaml::Value::Mapping(patch_map) = patch_yaml else {
        return Err("INVALID_OPERATION: runtime must be an object patch.".into());
    };
    let yaml_key = |key: &str| serde_yaml::Value::String(key.to_string());
    // transport merge: key-by-key with unsetTransport removals
    let unset_transport: Vec<String> = patch_map
        .get(&yaml_key("unsetTransport"))
        .and_then(|value| value.as_sequence())
        .map(|sequence| sequence.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let patch_transport = patch_map.get(&yaml_key("transport")).and_then(|value| value.as_mapping());
    if let Some(patch_transport) = patch_transport {
        for key in &unset_transport {
            if patch_transport.contains_key(&yaml_key(key)) {
                return Err("CONFLICTING_RUNTIME: do not set and unset the same transport override in one patch.".into());
            }
        }
    }
    for (key, value) in patch_map.iter() {
        let key_str = key.as_str().unwrap_or("");
        if key_str == "unsetTransport" {
            continue;
        }
        if key_str == "transport" {
            let mut transport = serde_yaml::Mapping::new();
            if let Some(existing) = merged.get(&yaml_key("transport")).and_then(|value| value.as_mapping()) {
                transport = existing.clone();
            }
            if let Some(patch_transport) = value.as_mapping() {
                for (transport_key, transport_value) in patch_transport {
                    transport.insert(transport_key.clone(), transport_value.clone());
                }
            }
            for key in &unset_transport {
                transport.remove(&yaml_key(key));
            }
            merged.insert(yaml_key("transport"), serde_yaml::Value::Mapping(transport));
            continue;
        }
        merged.insert(key.clone(), value.clone());
    }
    if !unset_transport.is_empty() && !merged.contains_key(&yaml_key("transport")) {
        // unsetTransport without any patch transport still removes inherited keys
        let mut transport = serde_yaml::Mapping::new();
        if let Some(existing) = merged.get(&yaml_key("transport")).and_then(|value| value.as_mapping()) {
            transport = existing.clone();
        }
        for key in &unset_transport {
            transport.remove(&yaml_key(key));
        }
        merged.insert(yaml_key("transport"), serde_yaml::Value::Mapping(transport));
    }
    if scripts.is_some() && !merged.contains_key(&yaml_key("version")) {
        merged.insert(yaml_key("version"), serde_yaml::Value::Number(2.into()));
    }
    let runtime = serde_yaml::Value::Mapping(merged);
    http.update_request(
        id,
        HttpRequestPatch {
            runtime: Some(Some(runtime)),
            ..Default::default()
        },
    )
    .map_err(|error| format!("WRITE_NOT_VERIFIED: {error}"))?;
    Ok(())
}

/// massCode `tagNames` verbatim: the `tags` write field is a full replacement
/// set — associations missing from the wanted names are removed, missing tag
/// records are created, and wanted names not yet associated are added.
fn apply_snippet_tags(vault: &mut Vault, id: crate::model::Id, names: &[String]) -> Result<(), String> {
    let wanted: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
    let current: Vec<(crate::model::Id, String)> = vault
        .snippet(id)
        .map(|snippet| {
            snippet
                .tags
                .iter()
                .filter_map(|tag_id| {
                    vault
                        .tags()
                        .iter()
                        .find(|tag| tag.id == *tag_id)
                        .map(|tag| (tag.id, tag.name.clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    for (tag_id, name) in &current {
        if !wanted.contains(name.as_str()) {
            vault
                .remove_tag_from_snippet(id, *tag_id)
                .map_err(|error| error.to_string())?;
        }
    }
    for name in &wanted {
        if current.iter().any(|(_, existing)| existing == name) {
            continue;
        }
        let tag_id = match vault.tags().iter().find(|tag| tag.name == *name) {
            Some(tag) => tag.id,
            None => vault.create_tag(name).map_err(|error| error.to_string())?,
        };
        vault
            .add_tag_to_snippet(id, tag_id)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn apply_note_tags(notes: &mut NotesVault, id: crate::model::Id, names: &[String]) -> Result<(), String> {
    let wanted: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut ids = Vec::new();
    for name in &wanted {
        let tag_id = match notes.tags().iter().find(|tag| tag.name == *name) {
            Some(tag) => tag.id,
            None => notes.create_tag(name).map_err(|error| error.to_string())?,
        };
        ids.push(tag_id);
    }
    notes
        .update_note(
            id,
            NotePatch {
                tags: Some(ids),
                ..Default::default()
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn tag_names(fields: &Value) -> Option<Vec<String>> {
    fields.get("tags").and_then(Value::as_array).map(|tags| {
        tags.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
}

fn update_snippet_fields(vault: &mut Vault, id: crate::model::Id, fields: &Value) -> Result<(), String> {
    let mut patch = SnippetPatch::default();
    if let Some(name) = fields.get("name").and_then(Value::as_str) {
        patch.name = Some(name.to_string());
    }
    if let Some(description) = fields.get("description") {
        patch.description = Some(if description.is_null() {
            None
        } else {
            description.as_str().map(str::to_string)
        });
    }
    if let Some(favorite) = fields.get("isFavorites").and_then(Value::as_bool) {
        patch.is_favorites = Some(u8::from(favorite));
    }
    if fields.get("folderId").is_some() {
        let folder = fields
            .get("folderId")
            .and_then(Value::as_i64)
            .map(|value| value as crate::model::Id);
        patch.folder_id = Some(folder);
    }
    if patch != SnippetPatch::default() {
        vault
            .update_snippet(id, patch)
            .map_err(|error| error.to_string())?;
    }
    if let Some(content) = fields.get("content").and_then(Value::as_str) {
        let fragment_id = vault
            .snippet(id)
            .and_then(|snippet| snippet.fragments.first().map(|fragment| fragment.id));
        if let Some(fragment_id) = fragment_id {
            vault
                .update_fragment(
                    id,
                    fragment_id,
                    FragmentPatch {
                        value: Some(content.to_string()),
                        ..Default::default()
                    },
                )
                .map_err(|error| error.to_string())?;
        } else {
            let name = vault.snippet(id).map(|snippet| snippet.name.clone()).unwrap_or_default();
            vault
                .create_fragment(
                    id,
                    NewFragment {
                        label: format!("{name}.txt"),
                        language: "plain_text".into(),
                        value: content.to_string(),
                    },
                )
                .map_err(|error| error.to_string())?;
        }
    }
    if let Some(names) = tag_names(fields) {
        apply_snippet_tags(vault, id, &names)?;
    }
    Ok(())
}

fn update_note_fields(notes: &mut NotesVault, id: crate::model::Id, fields: &Value) -> Result<(), String> {
    let mut patch = NotePatch::default();
    if let Some(name) = fields.get("name").and_then(Value::as_str) {
        patch.name = Some(name.to_string());
    }
    if let Some(description) = fields.get("description") {
        patch.description = Some(if description.is_null() {
            None
        } else {
            description.as_str().map(str::to_string)
        });
    }
    if let Some(content) = fields.get("content").and_then(Value::as_str) {
        patch.content = Some(content.to_string());
    }
    if let Some(favorite) = fields.get("isFavorites").and_then(Value::as_bool) {
        patch.is_favorites = Some(u8::from(favorite));
    }
    if fields.get("folderId").is_some() {
        let folder = fields
            .get("folderId")
            .and_then(Value::as_i64)
            .map(|value| value as crate::model::Id);
        patch.folder_id = Some(folder);
    }
    if patch != NotePatch::default() {
        notes
            .update_note(id, patch)
            .map_err(|error| error.to_string())?;
    }
    if let Some(names) = tag_names(fields) {
        apply_note_tags(notes, id, &names)?;
    }
    Ok(())
}

/// Apply a captured undo batch in reverse order, mirroring massCode's task
/// Undo restoring pre-write state for reversible operations.
pub fn apply_undo(vault: &mut Vault, notes: &mut NotesVault, http: &mut HttpVault, entries: &[UndoEntry]) -> usize {
    let mut restored = 0;
    for entry in entries.iter().rev() {
        let ok = match entry {
            UndoEntry::Environment { before, active_before } => {
                let mut variables = std::collections::BTreeMap::new();
                variables.extend(before.variables.clone());
                let restored = http
                    .update_environment(before.id, Some(before.name.clone()), Some(variables))
                    .is_ok();
                let selection = http.select_environment(*active_before).is_ok();
                restored && selection
            }
            UndoEntry::CreatedEnvironment { id, active_before } => {
                let removed = http.delete_environment(*id).is_ok();
                let _ = http.select_environment(*active_before);
                removed
            }
            UndoEntry::EnvironmentActivation { active_before } => {
                http.select_environment(*active_before).is_ok()
            }
            UndoEntry::CreatedSnippet { id } => vault.trash_snippet(*id).is_ok(),
            UndoEntry::CreatedNote { id } => notes.trash_note(*id).is_ok(),
            UndoEntry::HttpRequest { before } => restore_http(http, before).is_ok(),
            UndoEntry::Snippet { before } => restore_snippet(vault, before).is_ok(),
            UndoEntry::Note { before } => restore_note(notes, before).is_ok(),
            UndoEntry::CreatedSnippetFolder { id } => vault.delete_folder(*id).is_ok(),
            UndoEntry::CreatedNoteFolder { id } => notes.delete_folder(*id).is_ok(),
            UndoEntry::SnippetFolder { before } => vault
                .update_folder(
                    before.id,
                    crate::model::FolderPatch {
                        name: Some(before.name.clone()),
                        parent_id: Some(before.parent_id),
                        ..Default::default()
                    },
                )
                .is_ok(),
            UndoEntry::NoteFolder { before } => notes
                .update_folder(
                    before.id,
                    crate::model::FolderPatch {
                        name: Some(before.name.clone()),
                        parent_id: Some(before.parent_id),
                        ..Default::default()
                    },
                )
                .is_ok(),
        };
        if ok {
            restored += 1;
        }
    }
    restored
}

fn restore_http(http: &mut HttpVault, before: &crate::http::HttpRequest) -> Result<(), String> {
    http.update_request(
        before.id,
        HttpRequestPatch {
            name: Some(before.name.clone()),
            folder_id: Some(before.folder_id),
            method: Some(before.method.clone()),
            url: Some(before.url.clone()),
            description: Some(before.description.clone()),
            is_favorites: Some(before.is_favorites),
            is_deleted: Some(before.is_deleted),
            protocol: Some(before.protocol.clone()),
            headers: Some(before.headers.clone()),
            query: Some(before.query.clone()),
            body_type: Some(before.body_type.clone()),
            body: Some(before.body.clone()),
            form_data: Some(before.form_data.clone()),
            auth: Some(before.auth.clone()),
            runtime: Some(before.runtime.clone()),
        },
    )
    .map_err(|error| error.to_string())
}

fn restore_snippet(vault: &mut Vault, before: &crate::model::Snippet) -> Result<(), String> {
    vault
        .update_snippet(
            before.id,
            SnippetPatch {
                name: Some(before.name.clone()),
                folder_id: Some(before.folder_id),
                description: Some(before.description.clone()),
                is_deleted: Some(before.is_deleted),
                is_favorites: Some(before.is_favorites),
            },
        )
        .map_err(|error| error.to_string())?;
    // tag associations are not part of the scalar patch: reconcile them back
    // to the captured state exactly
    let wanted: std::collections::HashSet<crate::model::Id> = before.tags.iter().copied().collect();
    let current: Vec<crate::model::Id> = vault
        .snippet(before.id)
        .map(|snippet| snippet.tags.clone())
        .unwrap_or_default();
    for tag_id in &current {
        if !wanted.contains(tag_id) {
            let _ = vault.remove_tag_from_snippet(before.id, *tag_id);
        }
    }
    for tag_id in &wanted {
        if !current.contains(tag_id) {
            let _ = vault.add_tag_to_snippet(before.id, *tag_id);
        }
    }
    if let Some(current) = vault.snippet(before.id) {
        let pairs: Vec<(crate::model::Id, crate::model::Id)> = before
            .fragments
            .iter()
            .zip(current.fragments.iter())
            .map(|(old, new)| (old.id, new.id))
            .collect();
        for (old_id, new_id) in pairs {
            if let Some(old_fragment) = before.fragments.iter().find(|fragment| fragment.id == old_id) {
                let _ = vault.update_fragment(
                    before.id,
                    new_id,
                    FragmentPatch {
                        label: Some(old_fragment.label.clone()),
                        language: Some(old_fragment.language.clone()),
                        value: Some(old_fragment.value.clone()),
                    },
                );
            }
        }
    }
    Ok(())
}

fn restore_note(notes: &mut NotesVault, before: &crate::notes::Note) -> Result<(), String> {
    notes
        .update_note(
            before.id,
            NotePatch {
                name: Some(before.name.clone()),
                description: Some(before.description.clone()),
                folder_id: Some(before.folder_id),
                tags: Some(before.tags.clone()),
                is_favorites: Some(before.is_favorites),
                is_deleted: Some(before.is_deleted),
                content: Some(before.content.clone()),
                properties: None,
            },
        )
        .map_err(|error| error.to_string())
}
