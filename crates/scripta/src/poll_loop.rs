//! Frame polling: background-task completion, file-watcher processing, async streaming, terminal key encoding. Extracted from main.rs.

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;

pub(crate) fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    s.nav_record();
    s.refresh_snapshots();
    if std::env::var_os("SCRIPTA_DEBUG_VIEWPORT").is_some() {
        eprintln!("poll tick {clock}");
    }
    if !s.window_size_restored {
        s.window_size_restored = true;
        if let Some((width, height)) = s.restore_window_size
            && width >= 400.0
            && height >= 300.0
            && width <= 7680.0
            && height <= 4320.0
        {
            tx.resize_window_instant((width, height));
        }
    }
    tx.wake_at(clock + 1.0);
    let current_placement = LATEST_PLACEMENT.lock().ok().and_then(|slot| *slot);
    if current_placement != s.last_flushed_placement {
        s.last_flushed_placement = current_placement;
        // placement-only changes persist within a second rather than waiting
        // for the next user action, upstream's close-time save made continuous
        s.persist_ui();
    }
    // upstream's 500ms-debounced drawings.viewport persistence: pan/zoom changes
    // on the active drawing start the debounce, flushed in upstream semantics
    // (scrollX/scrollY scene offsets) so vault-adjacent state interchanges cleanly
    let current_view = (s.drawing.zoom, s.drawing.pan);
    if std::env::var_os("SCRIPTA_DEBUG_VIEWPORT").is_some() && s.drawing.zoom != 1.0 {
        eprintln!(
            "view check zoom={} flushed={} selected={:?}",
            s.drawing.zoom, s.drawing.last_flushed_view.0, s.drawing.selected
        );
    }
    if current_view != s.drawing.last_flushed_view {
        s.drawing.last_flushed_view = current_view;
        if s.drawing.selected.is_some() {
            if std::env::var_os("SCRIPTA_DEBUG_VIEWPORT").is_some() {
                eprintln!(
                    "viewport change detected at {clock} zoom={}",
                    s.drawing.zoom
                );
            }
            s.drawing.viewport_dirty_deadline = Some(clock + 0.5);
            tx.wake_at(clock + 0.55);
        }
    }
    if let Some(deadline) = s.drawing.viewport_dirty_deadline
        && clock >= deadline
    {
        if std::env::var_os("SCRIPTA_DEBUG_VIEWPORT").is_some() {
            eprintln!(
                "viewport flush at {clock} zoom={} selected={:?}",
                s.drawing.zoom, s.drawing.selected
            );
        }
        s.flush_drawing_viewport();
    }
    s.toasts.retain(|toast| toast.expires_at_ms > app_now_ms());
    if clock >= s.watch_next_check {
        s.watch_next_check = clock + 1.0;
        if !s.dirty && !s.notes.dirty {
            let fingerprint = vault_fingerprint(&s.root);
            if s.watch_fingerprint != 0 && fingerprint != s.watch_fingerprint {
                let mut reloaded = false;
                if s.svc_vault(|v| v.reload().map(|_| ())).is_ok() {
                    s.refresh_visible();
                    reloaded = true;
                }
                if s.svc_notes(|v| v.reload()).is_ok() {
                    s.refresh_note_visible();
                    reloaded = true;
                }
                if s.svc_http(|v| v.reload()).is_ok() {
                    reloaded = true;
                }
                if reloaded {
                    s.semantic_reindex();
                }
                s.watch_fingerprint = if reloaded {
                    s.status = "Vault reloaded after external changes".into();
                    vault_fingerprint(&s.root)
                } else {
                    fingerprint
                };
            } else if s.watch_fingerprint == 0 {
                s.watch_fingerprint = fingerprint;
            }
        }
    }
    if clock >= s.cloud.next_check {
        s.cloud.next_check = clock + 1.0;
        let materialized = s.svc_vault(|v| Ok(v.tick_cloud_downloads())).unwrap_or_default();
        if !materialized.is_empty() {
            // hydration produces no filesystem events on some providers, so
            // completion itself drives the rescan, exactly like upstream's
            // self-heal pass
            if s.svc_vault(|v| v.reload().map(|_| ())).is_ok() {
                s.refresh_visible();
                s.semantic_reindex();
                s.status = format!("{} cloud file(s) downloaded", materialized.len());
            }
        }
        let status = s.svc_vault(|v| Ok(v.cloud_status())).unwrap_or_default();
        let busy = status.downloading + status.queued;
        if busy != s.cloud.last_busy {
            s.cloud.last_busy = busy;
        }
    }
    if s.preferences.preferences().updates_auto_check && clock >= s.updates.next_check {
        s.updates.next_check = clock + UPDATE_CHECK_INTERVAL;
        start_update_check(s, false);
    }
    let mut update_changed = false;
    if let Some(receiver) = &s.updates.receiver {
        match receiver.try_recv() {
            Ok(result) => {
                let manual = s.updates.manual;
                match &result {
                    UpdateCheckResult::Available { version, .. } => {
                        // upstream notifications.lastNotifiedUpdateVersion: automatic
                        // checks surface each version once, manual checks always surface
                        let already_notified =
                            s.preferences.preferences().last_notified_update_version == *version;
                        if manual || !already_notified {
                            s.status = format!("Scripta {version} is available — see Settings → About");
                        }
                        if !manual && !already_notified {
                            let version = version.clone();
                            s.update_preferences(|preferences| {
                                preferences.last_notified_update_version = version;
                            });
                        }
                    }
                    UpdateCheckResult::UpToDate if manual => {
                        s.status = format!("You're up to date (v{})", env!("CARGO_PKG_VERSION"));
                    }
                    UpdateCheckResult::Failed if manual => {
                        s.status = "Update check failed — no network or GitHub unreachable".into();
                    }
                    _ => {}
                }
                s.updates.manual = false;
                s.updates.result = Some(result);
                s.updates.receiver = None;
                update_changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.updates.receiver = None;
                update_changed = true;
            }
        }
    }
    let mut update_download_events = Vec::new();
    let mut update_download_disconnected = false;
    if let Some(receiver) = &s.updates.download_receiver {
        loop {
            match receiver.try_recv() {
                Ok(event) => update_download_events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    update_download_disconnected = true;
                    break;
                }
            }
        }
    }
    if update_download_disconnected || !update_download_events.is_empty() {
        if !update_download_events.is_empty() {
            s.updates.download_receiver = None;
        }
        if update_download_disconnected {
            s.updates.download_receiver = None;
        }
    }
    for event in update_download_events {
        s.updates.download_status = match event {
            Ok(path) => format!("saved: {path}"),
            Err(error) => format!("error: {error}"),
        };
    }
    let mut semantic_changed = false;
    if let Some(receiver) = &s.semantic.event_receiver {
        loop {
            match receiver.try_recv() {
                Ok(event) => {
                    semantic_changed = true;
                    match event {
                        SemanticEvent::Loading => {
                            s.semantic.status = "loading".into();
                        }
                        SemanticEvent::Indexing { done, total } => {
                            s.semantic.status = "indexing".into();
                            s.semantic.progress_done = done;
                            s.semantic.progress_total = total;
                        }
                        SemanticEvent::Ready { count } => {
                            s.semantic.status = "ready".into();
                            s.semantic.indexed = count;
                        }
                        SemanticEvent::Results { id, hits } => {
                            if id == s.semantic.query_seq {
                                s.semantic.palette_hits = hits;
                            }
                        }
                        SemanticEvent::Error(error) => {
                            s.semantic.status = format!("error: {error}");
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    s.semantic.event_receiver = None;
                    break;
                }
            }
        }
    }
    let mut community_events = Vec::new();
    let mut community_disconnected = false;
    if let Some(receiver) = &s.community.receiver {
        loop {
            match receiver.try_recv() {
                Ok(event) => community_events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    community_disconnected = true;
                    break;
                }
            }
        }
    }
    if community_disconnected {
        s.community.receiver = None;
    }
    for event in community_events {
        match event {
            CommunityEvent::Registry(Ok(entries)) => {
                s.community.registry = entries;
                s.community.registry_status = "ready".into();
            }
            CommunityEvent::Registry(Err(error)) => {
                s.community.registry_status = format!("error: {error}");
            }
            CommunityEvent::Installed {
                id,
                name,
                outcome,
            } => match outcome {
                Ok(scripta_core::community_themes::InstallOutcome::Installed(_)) => {
                    s.refresh_installed_themes();
                    s.set_community_theme(&id);
                }
                Ok(scripta_core::community_themes::InstallOutcome::Conflict {
                    reason,
                    local_sha256,
                }) => {
                    if let Some(expected_sha) = local_sha256 {
                        s.confirm_action = Some(ConfirmAction::OverwriteCommunityTheme {
                            id: id.clone(),
                            name: name.clone(),
                            untracked: reason
                                == scripta_core::community_themes::ConflictReason::UntrackedFile,
                            expected_sha,
                        });
                    } else {
                        s.community.error =
                            format!("Theme file for \"{name}\" vanished before overwriting");
                    }
                }
                Err(error) => {
                    s.community.error = error;
                }
            },
        }
    }
    if s.palette.open && s.semantic.status == "ready" {
        let query = s.palette.query.text.trim().to_string();
        if query.len() >= 3 && query != s.semantic.last_query {
            s.semantic.last_query = query.clone();
            s.semantic.query_seq += 1;
            if let Some(sender) = &s.semantic.sender {
                let _ = sender.send(SemanticJob::Query {
                    id: s.semantic.query_seq,
                    text: query,
                });
            }
            semantic_changed = true;
        } else if query.len() < 3 && !s.semantic.palette_hits.is_empty() {
            s.semantic.palette_hits = Vec::new();
            s.semantic.last_query.clear();
            semantic_changed = true;
        }
    }
    if semantic_changed {
        return true;
    }
    let mut ai_changed = false;
    if let Some(receiver) = &s.ai.models_receiver {
        match receiver.try_recv() {
            Ok(Ok(models)) => {
                s.ai.status = if models.is_empty() {
                    "No models reported by the provider".into()
                } else {
                    format!("{} models available — pick one below", models.len())
                };
                s.ai.models = models;
                s.ai.models_receiver = None;
                ai_changed = true;
            }
            Ok(Err(error)) => {
                s.ai.status = format!("Model fetch failed: {error}");
                s.ai.models_receiver = None;
                ai_changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.ai.models_receiver = None;
            }
        }
    }
    loop {
        let request = match s.ai.write_receiver.try_recv() {
            Ok(request) => request,
            Err(_) => break,
        };
        if request.name == "propose_edit" {
            let args: serde_json::Value =
                serde_json::from_str(&request.arguments).unwrap_or_else(|_| serde_json::json!({}));
            let content = args
                .get("content")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let summary = args
                .get("summary")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Proposed edit")
                .to_string();
            let target = match s.active_space {
                Space::Code => s
                    .selected_snippet
                    .and_then(|id| s.vault_snap.snippet(id))
                    .map(|snippet| (snippet.name.clone(), s.editor.text.clone())),
                Space::Notes => s
                    .selected_note_obj()
                    .map(|note| (note.name.clone(), s.notes.editor.text.clone())),
                _ => None,
            };
            let result = if content.is_empty() {
                serde_json::json!({ "error": "INVALID_ARGUMENTS", "hint": "content is required." })
            } else if let Some((target_name, before)) = target {
                s.ai.pending_edit = Some(AiPendingEdit {
                    target: target_name,
                    before,
                    content,
                    summary,
                });
                serde_json::json!({ "status": "pending_review", "hint": "The user is reviewing the proposal. Do not claim it was applied." })
            } else {
                serde_json::json!({ "error": "TARGET_UNAVAILABLE", "hint": "No live editor draft is open. Read a saved target and use propose_workspace_changes instead." })
            };
            let _ = request.respond.send(result);
            ai_changed = true;
            continue;
        }
        let outcome = s
            .service()
            .with_all(|vault, notes, http| {
                Ok(scripta_core::execute_workspace_write(
                    vault,
                    notes,
                    http,
                    &request.name,
                    &request.arguments,
                ))
            })
            .unwrap_or_else(|error| scripta_core::WriteOutcome {
                result: serde_json::json!({ "error": "SERVICE_UNAVAILABLE", "hint": error.to_string() }),
                undo: Vec::new(),
                summary: String::new(),
            });
        if !outcome.undo.is_empty() {
            s.ai.undo_stack.push(outcome.undo);
            s.ai.status = format!("Applied AI workspace changes — Undo is in the AI panel header");
        }
        let _ = request.respond.send(outcome.result);
        s.refresh_after_vault_mutation();
        ai_changed = true;
    }
    if let Some(receiver) = &s.ai.stream_receiver {
        loop {
            match receiver.try_recv() {
                Ok(AiStreamEvent::Delta(delta)) => {
                    if let Some(last) = s.ai.conversation.messages.last_mut() {
                        last.content.push_str(&delta);
                    }
                    s.ai.status = "Streaming…".into();
                    ai_changed = true;
                }
                Ok(AiStreamEvent::ToolActivity(activity)) => {
                    s.ai.status = activity;
                    ai_changed = true;
                }
                Ok(AiStreamEvent::Done(additions)) => {
                    s.ai.streaming = false;
                    s.ai.stream_receiver = None;
                    s.ai.status = String::new();
                    // tool exchanges belong in history before the final
                    // assistant bubble so follow-up turns keep tool context
                    if !additions.is_empty() && s.ai.conversation.messages.len() >= 1 {
                        let position = s.ai.conversation.messages.len() - 1;
                        for (offset, addition) in additions.into_iter().enumerate() {
                            s.ai.conversation
                                .messages
                                .insert(position + offset, addition);
                        }
                    }
                    s.ai.conversation.save();
                    ai_changed = true;
                    break;
                }
                Ok(AiStreamEvent::Error(error)) => {
                    s.ai.streaming = false;
                    s.ai.stream_receiver = None;
                    s.ai.status = format!("Error: {error}");
                    if let Some(last) = s.ai.conversation.messages.last_mut()
                        && last.content.is_empty()
                    {
                        last.content = format!("*(request failed: {error})*");
                    }
                    s.ai.conversation.save();
                    ai_changed = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    s.ai.streaming = false;
                    s.ai.stream_receiver = None;
                    break;
                }
            }
        }
    }
    if s.ai.streaming {
        tx.wake_at(clock + 0.05);
    }
    if ai_changed {
        return true;
    }
    let sponsor_index = ((clock / 15.0) as usize) % SPONSOR_PROMPTS.len();
    if sponsor_index != s.sponsor_index {
        s.sponsor_index = sponsor_index;
        update_changed = true;
    }
    if update_changed {
        return true;
    }
    if let Some(deadline) = s.notes.link_hover_open_deadline
        && clock >= deadline
    {
        s.notes.link_hover_open_deadline = None;
        if s.notes.link_primary_modifier
            && let Some(target) = s.notes.link_hover_target.clone()
        {
            s.notes.link_hover = Some(target);
            return true;
        }
    }
    if let Some(deadline) = s.notes.link_hover_close_deadline
        && clock >= deadline
    {
        s.notes.link_hover_close_deadline = None;
        if s.notes.link_hover_target.is_none() && !s.notes.link_hover_popup {
            s.notes.link_hover = None;
            return true;
        }
    }
    if s.http.devtools_open && s.http.devtools_tab == 1 {
        tx.wake_at(clock + 0.1);
        if s.poll_http_terminal() {
            return true;
        }
    }
    if tasks_auto_cleanup_interval_ms(&s.preferences.preferences().tasks_auto_cleanup_completed)
        .is_some()
    {
        if s.next_task_cleanup_check == 0.0 {
            s.next_task_cleanup_check = clock;
        }
        if clock >= s.next_task_cleanup_check {
            s.next_task_cleanup_check = clock + 3600.0;
            tx.wake_at(s.next_task_cleanup_check);
            if s.run_tasks_auto_cleanup_if_due() {
                return true;
            }
        } else {
            tx.wake_at(s.next_task_cleanup_check);
        }
    } else {
        s.next_task_cleanup_check = 0.0;
    }
    if s.palette.open && s.palette.focus_pending {
        s.palette.focus_pending = false;
        tx.focus("command-palette-search", true);
        return true;
    }
    if s.tags.close_deadline
        .is_some_and(|deadline| clock >= deadline)
    {
        s.tags.close_deadline = None;
        s.tags.suggestions_open = false;
        return true;
    }
    if s.notes.tag_close_deadline
        .is_some_and(|deadline| clock >= deadline)
    {
        s.notes.tag_close_deadline = None;
        s.notes.tag_suggestions_open = false;
        s.notes.tag_suggestion_index = -1;
        return true;
    }
    if s.search_deadline.is_some_and(|deadline| clock >= deadline) {
        s.search_deadline = None;
        s.refresh_visible();
        return true;
    }
    if let Some((folder_id, deadline)) = s.folder_expand_deadline
        && clock >= deadline
    {
        s.folder_expand_deadline = None;
        if s.vault_snap
            .folders()
            .iter()
            .any(|folder| folder.id == folder_id && folder.is_open == 0)
        {
            s.toggle_folder_open(folder_id);
        }
        return true;
    }
    if let Some(deadline) = s.notes.search_deadline
        && clock >= deadline
    {
        s.notes.search_deadline = None;
        s.refresh_note_visible();
        return true;
    }
    if let Some(deadline) = s.http.search_deadline
        && clock >= deadline
    {
        s.http.search_deadline = None;
        s.ensure_http_selection();
        return true;
    }
    let current_http_environment_key = format!("{:?}", s.http.snap.active_environment_id());
    if s.http.ws_connection.is_some()
        && (s.http.ws_environment_key.as_deref() != Some(current_http_environment_key.as_str())
            || s.http.ws_vault_root.as_ref() != Some(&s.root))
    {
        s.close_http_websocket();
        s.http.ws_error = Some("contextChanged".into());
        s.status = "WebSocket closed: environment changed".into();
    }
    let mut websocket_events = Vec::new();
    if let Some(connection) = s.http.ws_connection.as_ref() {
        loop {
            match connection.try_recv() {
                Ok(event) => websocket_events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    websocket_events.push(scripta_core::HttpWebSocketEvent::Closed {
                        code: None,
                        reason: "connection worker stopped".into(),
                    });
                    break;
                }
            }
        }
    }
    if !websocket_events.is_empty() {
        for event in websocket_events {
            match event {
                scripta_core::HttpWebSocketEvent::Connected => {
                    s.http.ws_state = "open".into();
                    s.http.ws_error = None;
                    s.status = "WebSocket connected".into();
                }
                scripta_core::HttpWebSocketEvent::Sent {
                    body,
                    bytes,
                    time_ms,
                } => {
                    s.http.ws_messages.push(HttpWsMessageView {
                        outgoing: true,
                        body,
                        binary: false,
                        bytes,
                        truncated: false,
                        time_ms,
                    });
                }
                scripta_core::HttpWebSocketEvent::Message {
                    body,
                    binary,
                    bytes,
                    truncated,
                    time_ms,
                } => {
                    s.http.ws_messages.push(HttpWsMessageView {
                        outgoing: false,
                        body,
                        binary,
                        bytes,
                        truncated,
                        time_ms,
                    });
                }
                scripta_core::HttpWebSocketEvent::Closed { code, reason } => {
                    s.http.ws_state = "closed".into();
                    s.http.ws_close_code = code;
                    s.status = match code {
                        Some(code) if reason.is_empty() => format!("WebSocket closed ({code})"),
                        Some(code) => format!("WebSocket closed ({code}): {reason}"),
                        None if reason.is_empty() => "WebSocket closed".into(),
                        None => format!("WebSocket closed: {reason}"),
                    };
                }
                scripta_core::HttpWebSocketEvent::HandshakeError { status } => {
                    s.http.ws_state = "error".into();
                    s.http.ws_error = Some(format!("handshake ({status})"));
                    s.status = format!("WebSocket handshake failed ({status})");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                }
                scripta_core::HttpWebSocketEvent::Error(error) => {
                    s.http.ws_state = "error".into();
                    s.http.ws_error = Some(error.clone());
                    s.status = format!("WebSocket error: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                }
            }
        }
        if s.http.ws_messages.len() > 100 {
            let excess = s.http.ws_messages.len() - 100;
            s.http.ws_messages.drain(0..excess);
            s.http.ws_dropped += excess;
        }
        return true;
    }
    // upstream #1032: the response panel switches to the Events tab when an SSE
    // stream's first events arrive, and the UI repaints promptly while streaming
    if let Some(sse) = &s.http.sse {
        let streaming = sse.status.load(std::sync::atomic::Ordering::Relaxed) > 0
            && !sse.done.load(std::sync::atomic::Ordering::Relaxed);
        let has_events = sse.total_events.load(std::sync::atomic::Ordering::Relaxed) > 0;
        if has_events
            && !s.http.sse_switched
            && matches!(
                s.http.response_tab,
                HttpResponseTab::Preview | HttpResponseTab::Response
            )
        {
            s.http.sse_switched = true;
            s.http.response_tab = HttpResponseTab::Events;
        }
        if streaming {
            tx.wake_at(clock + 0.2);
        }
    }
    let pkce_done = s
        .http
        .oauth_pkce_receiver
        .as_ref()
        .and_then(|receiver| receiver.try_recv().ok());
    if let Some(result) = pkce_done {
        s.http.oauth_pkce_receiver = None;
        match result {
            Ok(_) => {
                s.status = "Access token active in session".into();
                s.refresh_snapshots();
            }
            Err(error) => {
                s.status = format!("Authorization failed: {error}");
                let toast_message = s.status.clone();
                s.toast(ToastKind::Error, toast_message);
            }
        }
    }
    let introspected = s
        .http
        .graphql_introspect_receiver
        .as_ref()
        .and_then(|receiver| receiver.try_recv().ok());
    if let Some((_id, result)) = introspected {
        s.http.graphql_introspect_receiver = None;
        match result {
            Ok(index) => {
                let type_count = index.types.len();
                s.http.graphql_schema = Some(index);
                s.http.graphql_schema_error = None;
                s.http.graphql_schema_open = true;
                s.status = format!("Schema introspected: {type_count} types");
            }
            Err(error) => {
                s.http.graphql_schema_error = Some(error.clone());
                s.status = format!("Introspection failed: {error}");
            }
        }
    }
    let received = s
        .http.response_receiver
        .as_ref()
        .and_then(|receiver| receiver.try_recv().ok());
    if let Some((id, request, (response, final_url, duration_ms), evaluation, script_runs)) =
        received
    {
        s.http.response_receiver = None;
        s.http.cancel = None;
        let secret_values = s.active_http_secret_values();
        let mut history_request = request.clone();
        let mut history_url = final_url.clone();
        State::redact_http_request_snapshot(&mut history_request, &mut history_url, &secret_values);
        history_request.url = history_url;
        let mut history_response = response.clone();
        State::redact_http_response_snapshot(&mut history_response, &secret_values);
        let error = response.error.clone();
        if let Err(history_error) = s.svc_http(|v| v.record_history(
            &history_request,
            &history_response,
            duration_ms,
            error.clone(),
        )) {
            s.status = format!("History write failed: {history_error}");
            let toast_message = s.status.clone();
            s.toast(ToastKind::Error, toast_message);
        } else if let Some(message) = error {
            s.status = format!("Request failed: {message}");
            let toast_message = s.status.clone();
            s.toast(ToastKind::Error, toast_message);
        } else {
            s.status = format!("HTTP {}", response.status.unwrap_or(0));
        }
        if http_script_runs_succeeded(&script_runs) {
            let extracted = evaluation.values.clone();
            s.svc_http(|v| Ok(v.commit_session_values(extracted)));
            let mut writes = BTreeMap::new();
            for (_, execution) in &script_runs {
                writes.extend(execution.variables.clone());
            }
            s.svc_http(|v| Ok(v.commit_session_write_values(writes)));
        }
        s.record_http_console_execution(&request, &response, &final_url, duration_ms, &script_runs);
        s.http.script_results = script_runs;
        if s.http.selected == Some(id) {
            // upstream #1032: SSE streams stay on the Events tab at completion —
            // the auto-switch-to-response preference applies to plain responses only
            if s.preferences.preferences().http_auto_switch_to_response
                && response.body_kind != "sse"
            {
                s.http.response_tab = HttpResponseTab::Response;
            }
            s.http.response_size_bytes = Some(response.body.len() as u64);
            s.http.response_duration_ms = Some(duration_ms);
            let response_body = formatted_http_response_body(&response);
            let response_lines = 1 + response_body.bytes().filter(|byte| *byte == b'\n').count();
            s.http.response_body_edit.replace_text(response_body);
            s.http.response_body_edit
                .set_blocks(vec![Block::Code; response_lines]);
            s.http.response = Some(response);
            s.http.runtime_evaluation = Some(evaluation);
        }
        return true;
    }
    // upstream runner.ts: the run aborts when the captured context (vault path,
    // active environment) drifts mid-run — checked here on the frame heartbeat
    if s.http.runner_receiver.is_some()
        && let Some((root, environment)) = &s.http.runner_context
    {
        let context_current =
            *root == s.root && *environment == s.http.snap.active_environment_id();
        if !context_current && let Some(cancel) = &s.http.runner_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    let mut runner_results = Vec::new();
    let mut runner_finished = false;
    if let Some(receiver) = s.http.runner_receiver.as_ref() {
        loop {
            match receiver.try_recv() {
                Ok(result) => runner_results.push(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    runner_finished = true;
                    break;
                }
            }
        }
    }
    if !runner_results.is_empty() || runner_finished {
        let secret_values = s.active_http_secret_values();
        for result in runner_results {
            let mut history_request = result.request.clone();
            let mut history_url = result.final_url.clone();
            State::redact_http_request_snapshot(
                &mut history_request,
                &mut history_url,
                &secret_values,
            );
            history_request.url = history_url;
            let mut history_response = result.response.clone();
            State::redact_http_response_snapshot(&mut history_response, &secret_values);
            if let Err(error) = s.svc_http(|v| v.record_history(
                &history_request,
                &history_response,
                result.duration_ms,
                result.response.error.clone(),
            )) {
                s.status = format!("Runner history write failed: {error}");
                let toast_message = s.status.clone();
                s.toast(ToastKind::Error, toast_message);
            }
            s.record_http_console_execution(
                &result.request,
                &result.response,
                &result.final_url,
                result.duration_ms,
                &result.script_runs,
            );
            if http_script_runs_succeeded(&result.script_runs) {
                s.svc_http(|v| Ok(v.commit_session_values(result.evaluation.values.clone())));
                let mut writes = BTreeMap::new();
                for (_, execution) in &result.script_runs {
                    writes.extend(execution.variables.clone());
                }
                s.svc_http(|v| Ok(v.commit_session_write_values(writes)));
            }
            s.http.runner_results.push(result);
        }
        if runner_finished {
            s.http.runner_receiver = None;
            let cancelled = s
                .http.runner_cancel
                .take()
                .is_some_and(|cancel| cancel.load(Ordering::Relaxed));
            let count = s.http.runner_results.len();
            let total = s.http.runner_total;
            let failures = s
                .http.runner_results
                .iter()
                .filter(|result| http_runner_result_failed(result))
                .count();
            s.status = if cancelled {
                format!("Collection run cancelled: {count}/{total} requests completed")
            } else if failures == 0 {
                format!("Collection run complete: {count}/{count} requests passed")
            } else {
                format!("Collection run complete: {failures}/{count} requests failed")
            };
        } else {
            s.status = format!(
                "Running collection: {}/{} requests",
                s.http.runner_results.len(),
                s.http.runner_total
            );
        }
        return true;
    }

    if s.http.collection_dirty
        && s.http.collection_dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_http_collection_config();
        return true;
    }
    if s.http.dirty
        && s.http.dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_http_current();
        return true;
    }
    if s.drawing.dirty
        && s.drawing.dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_drawing_current();
        return true;
    }
    if s.math_state.dirty
        && s.math_state.dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_math_current();
        return true;
    }
    if s.notes.dirty
        && s.notes.dirty_deadline
            .is_some_and(|deadline| clock >= deadline)
    {
        s.save_note_current();
        return true;
    }
    if s.dirty && s.dirty_deadline.is_none() && s.save_retry_attempts > 0 {
        let exponent = s.save_retry_attempts.saturating_sub(1).min(5);
        let delay = 2.0 * 2.0_f32.powi(exponent as i32) as f64;
        let deadline = clock + delay.min(60.0);
        s.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
        return false;
    }
    if s.dirty && s.dirty_deadline.is_some_and(|deadline| clock >= deadline) {
        s.save_current();
        return true;
    }
    false
}

/// Upstream's shortcut recorder semantics (preferences/GlobalPicker.vue):
/// modifiers in Command/Control/Alt/Shift order plus a non-modifier main key
/// in Electron accelerator spelling; bare modifiers and modifierless combos
/// are rejected.
pub(crate) fn format_recorded_shortcut(ev: &KeyEvent) -> Option<String> {
    let main = match &ev.key {
        Key::Text(text) => {
            let ch = text.chars().next()?;
            if ch == ' ' {
                "Space".to_string()
            } else if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase().to_string()
            } else {
                ch.to_string()
            }
        }
        Key::Enter => "Return".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Up => "Up".to_string(),
        Key::Down => "Down".to_string(),
        Key::Left => "Left".to_string(),
        Key::Right => "Right".to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::PageUp => "PageUp".to_string(),
        Key::PageDown => "PageDown".to_string(),
        Key::Function(n) => format!("F{n}"),
        _ => return None,
    };
    let mut modifiers = Vec::new();
    if ev.mods.cmd && cfg!(target_os = "macos") {
        modifiers.push("Command");
    } else if ev.mods.cmd {
        modifiers.push("Control");
    }
    if ev.mods.alt {
        modifiers.push("Alt");
    }
    if ev.mods.shift {
        modifiers.push("Shift");
    }
    if modifiers.is_empty() {
        return None;
    }
    modifiers.push(&main);
    Some(
        modifiers
            .iter()
            .map(|part| part.to_string())
            .collect::<Vec<_>>()
            .join("+"),
    )
}

/// xterm.js-style key-to-byte translation for direct terminal input
/// (upstream drives its PTY through xterm's own key handler).
/// Terminal grid dimensions derived from the live window size: the dock spans
/// the editor column (window minus the space rail and the two resizable
/// sidebar columns) and mono advance is approximately 0.6em.
pub(crate) fn terminal_dimensions() -> (u16, u16) {
    let (width, _height) = load_window_size();
    let chrome = 56.0 + 200.0 + 260.0 + 46.0;
    let cols = (((width - chrome) / 7.2) as u16).clamp(40, 240);
    (24, cols)
}

pub(crate) fn terminal_key_bytes(ev: &KeyEvent) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = match &ev.key {
        Key::Text(text) => {
            if ev.mods.cmd {
                // ctrl+printable: control byte (Linux/Windows cmd == ctrl)
                let ch = text.chars().next()?.to_ascii_lowercase();
                if ch.is_ascii_lowercase() {
                    vec![(ch as u8) - b'a' + 1]
                } else {
                    return None;
                }
            } else {
                text.as_bytes().to_vec()
            }
        }
        Key::Command(ch) => {
            let ch = ch.to_ascii_lowercase();
            if ch.is_ascii_lowercase() {
                vec![(ch as u8) - b'a' + 1]
            } else {
                return None;
            }
        }
        Key::Enter => b"\r".to_vec(),
        Key::Backspace => vec![0x7f],
        Key::Tab => b"\t".to_vec(),
        Key::Escape => vec![0x1b],
        Key::Delete => b"\x1b[3~".to_vec(),
        Key::Up => b"\x1b[A".to_vec(),
        Key::Down => b"\x1b[B".to_vec(),
        Key::Right => b"\x1b[C".to_vec(),
        Key::Left => b"\x1b[D".to_vec(),
        Key::Home => b"\x1b[H".to_vec(),
        Key::End => b"\x1b[F".to_vec(),
        Key::PageUp => b"\x1b[5~".to_vec(),
        Key::PageDown => b"\x1b[6~".to_vec(),
        _ => return None,
    };
    Some(bytes)
}
