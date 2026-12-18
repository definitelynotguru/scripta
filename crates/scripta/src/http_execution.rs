//! HTTP request execution engine: collection inheritance, transport caps,
//! script trust verification, pre/post script execution, extraction commits,
//! and redacted history recording. Extracted from main.rs as the first
//! vertical decomposition unit — these are free functions over vault state,
//! not interactive UI behavior, so the boundary is behavioral rather than
//! cosmetic.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use scripta_core::{evaluate_http_runtime, execute_http_request_with_cookie_control, HttpRequest, HttpResponseSnapshot, HttpRuntimeEvaluation, Id};

use crate::http_scripts;
use crate::State;

pub(crate) type HttpJobResult = (
    Id,
    HttpRequest,
    (HttpResponseSnapshot, String, u64),
    HttpRuntimeEvaluation,
    Vec<(String, http_scripts::HttpScriptExecution)>,
);

pub(crate) struct HttpRunnerResult {
    pub(crate) id: Id,
    pub(crate) request: HttpRequest,
    pub(crate) response: HttpResponseSnapshot,
    pub(crate) final_url: String,
    pub(crate) duration_ms: u64,
    pub(crate) evaluation: HttpRuntimeEvaluation,
    pub(crate) script_runs: Vec<(String, http_scripts::HttpScriptExecution)>,
}

pub(crate) fn http_runner_result_failed(result: &HttpRunnerResult) -> bool {
    result.response.error.is_some()
        || result.response.status.is_none_or(|status| status >= 400)
        || (result.request.body_type == "graphql"
            && scripta_core::graphql_response_state(
                &result.response.body,
                result.response.truncated,
            ) != "success")
        || result.script_runs.iter().any(|(_, execution)| {
            execution.error.is_some() || execution.tests.iter().any(|test| !test.ok)
        })
        || result
            .evaluation
            .assertions
            .iter()
            .chain(result.evaluation.extractions.iter())
            .any(|check| !check.ok)
}

pub(crate) fn http_script_runs_succeeded(script_runs: &[(String, http_scripts::HttpScriptExecution)]) -> bool {
    script_runs.iter().all(|(_, execution)| {
        execution.error.is_none() && execution.tests.iter().all(|test| test.ok)
    })
}

pub(crate) struct HttpExecutionInput {
    pub(crate) request: HttpRequest,
    pub(crate) cookie_scope: String,
    pub(crate) cookies_enabled: bool,
    pub(crate) variables: BTreeMap<String, String>,
    pub(crate) environment: BTreeMap<String, String>,
    pub(crate) collection_variables: BTreeMap<String, String>,
    pub(crate) subjects: Vec<(String, (String, String))>,
    pub(crate) trusted: bool,
    pub(crate) cancel: Option<Arc<AtomicBool>>,
    pub(crate) post_response_order: String,
    pub(crate) sse: Option<Arc<scripta_core::SseStreamState>>,
}

/// MCP `execute_http_request` pipeline mirroring the interactive send path:
/// collection inheritance + runtime merge, transport caps, environment secrets,
/// trusted-script execution with destination protection, session commits,
/// redacted history recording. Scripts never gain trust through MCP — upstream's
/// exact "does not grant script trust" semantics: grants must pre-exist.
pub(crate) fn mcp_execute_http_scripted(
    root: &std::path::Path,
    http: &mut scripta_core::HttpVault,
    mut request: HttpRequest,
    timeout_cap_ms: u64,
    response_cap_bytes: u64,
) -> (
    HttpResponseSnapshot,
    Vec<(String, http_scripts::HttpScriptExecution)>,
) {
    let collection = http.resolve_collection(request.folder_id).ok().flatten();
    let config = collection
        .as_ref()
        .and_then(|collection| collection.config.clone());
    scripta_core::apply_http_collection(&mut request, config.as_ref());
    request.runtime = scripta_core::merge_http_collection_runtime(
        request.runtime.as_ref(),
        config.as_ref().and_then(|config| config.runtime.as_ref()),
    );
    // MCP transport caps overlay, never persisted
    let mut runtime = request
        .runtime
        .clone()
        .filter(|value| value.is_mapping())
        .unwrap_or_else(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    if let serde_yaml::Value::Mapping(map) = &mut runtime {
        let mut transport = map
            .get(serde_yaml::Value::String("transport".into()))
            .cloned()
            .filter(|value| value.is_mapping())
            .unwrap_or_else(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
        if let serde_yaml::Value::Mapping(transport_map) = &mut transport {
            let existing = transport_map
                .get(serde_yaml::Value::String("timeoutMs".into()))
                .and_then(|value| value.as_u64())
                .unwrap_or(30_000);
            transport_map.insert(
                serde_yaml::Value::String("timeoutMs".into()),
                serde_yaml::Value::Number(existing.min(timeout_cap_ms).into()),
            );
            transport_map.insert(
                serde_yaml::Value::String("maxResponseBytes".into()),
                serde_yaml::Value::Number(response_cap_bytes.into()),
            );
        }
        map.insert(serde_yaml::Value::String("transport".into()), transport);
    }
    request.runtime = Some(runtime);

    // environment variables plus keyring-resolved secrets
    let mut environment = http
        .environments()
        .iter()
        .find(|environment| Some(environment.id) == http.active_environment_id())
        .map(|environment| environment.variables.clone())
        .unwrap_or_default();
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if let Some(active) = http
        .environments()
        .iter()
        .find(|environment| Some(environment.id) == http.active_environment_id())
    {
        let service = format!(
            "scripta-http-secrets-{}",
            State::sha256_text(&canonical_root.display().to_string())
        );
        let storage = active
            .secret_storage_id
            .clone()
            .unwrap_or_else(|| active.id.to_string());
        for key in &active.secret_keys {
            if let Ok(entry) = keyring::Entry::new(&service, &format!("{storage}/{key}")) {
                if let Ok(value) = entry.get_password() {
                    environment.insert(key.clone(), value);
                }
            }
        }
    }
    let collection_variables = scripta_core::http_collection_variables(config.as_ref());
    let mut variables = collection_variables.clone();
    variables.extend(environment.clone());

    let mut subjects = Vec::new();
    if let Some(collection) = &collection {
        for scope in &collection.scopes {
            if let Some(config) = &scope.config {
                subjects.push((
                    "collection".to_string(),
                    scope.id,
                    scope.created_at,
                    scripta_core::read_http_runtime_scripts(config.runtime.as_ref()),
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

    let grants = std::fs::read_to_string(
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/http-script-trust.json"),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
    .unwrap_or_default();
    let trusted = subjects.iter().all(|(subject, id, created_at, scripts)| {
        if scripts.0.trim().is_empty() && scripts.1.trim().is_empty() {
            return true;
        }
        let digest =
            State::sha256_text(&serde_json::to_string(scripts).unwrap_or_else(|_| "[]".into()));
        let key = State::sha256_text(&format!(
            "masscode-script-trust:{}:{subject}:{id}:{created_at}",
            canonical_root.display()
        ));
        grants.get(&key) == Some(&digest)
    });

    let cookie_scope = root.to_string_lossy().into_owned();
    let cookies_enabled =
        scripta_core::http_cookies_enabled(&cookie_scope, &request.id.to_string());
    let post_response_order = config
        .as_ref()
        .and_then(|config| config.post_response_order.clone())
        .unwrap_or_else(|| "child-first".into());
    let input = HttpExecutionInput {
        request: request.clone(),
        cookie_scope,
        cookies_enabled,
        variables,
        environment,
        collection_variables,
        subjects: subjects
            .into_iter()
            .map(|(source, _, _, scripts)| (source, scripts))
            .collect(),
        trusted,
        cancel: None,
        post_response_order,
        sse: None,
    };
    let ((response, final_url, duration_ms), evaluation, script_runs, _) = execute_http_job(input);

    // history with upstream's redaction, then session commits when scripts succeeded
    let secret_values = http
        .environments()
        .iter()
        .find(|environment| Some(environment.id) == http.active_environment_id())
        .map(|environment| {
            let service = format!(
                "scripta-http-secrets-{}",
                State::sha256_text(&canonical_root.display().to_string())
            );
            let storage = environment
                .secret_storage_id
                .clone()
                .unwrap_or_else(|| environment.id.to_string());
            environment
                .secret_keys
                .iter()
                .filter_map(|key| {
                    keyring::Entry::new(&service, &format!("{storage}/{key}"))
                        .ok()
                        .and_then(|entry| entry.get_password().ok())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut history_request = request.clone();
    let mut history_url = final_url.clone();
    State::redact_http_request_snapshot(&mut history_request, &mut history_url, &secret_values);
    history_request.url = history_url;
    let mut history_response = response.clone();
    State::redact_http_response_snapshot(&mut history_response, &secret_values);
    let error = response.error.clone();
    let _ = http.record_history(&history_request, &history_response, duration_ms, error);
    if http_script_runs_succeeded(&script_runs) {
        http.commit_session_values(evaluation.values.clone());
        let mut writes = BTreeMap::new();
        for (_, execution) in &script_runs {
            writes.extend(execution.variables.clone());
        }
        http.commit_session_write_values(writes);
    }
    (response, script_runs)
}

pub(crate) fn execute_http_job(
    input: HttpExecutionInput,
) -> (
    (HttpResponseSnapshot, String, u64),
    HttpRuntimeEvaluation,
    Vec<(String, http_scripts::HttpScriptExecution)>,
    BTreeMap<String, String>,
) {
    let cancel_flag = input.cancel.clone();
    let request = input.request;
    let mut script_runs = Vec::new();
    let mut variables = input.variables;
    let script_input = |response: serde_json::Value, variables: &BTreeMap<String, String>| {
        serde_json::json!({
            "request": {
                "method": request.method,
                "url": request.url,
                "body": request.body,
                "headers": request.headers.iter().map(|entry| serde_json::json!({"key": entry.key, "value": entry.value})).collect::<Vec<_>>(),
            },
            "response": response,
            "environment": input.environment,
            "collectionVariables": input.collection_variables,
            "variables": variables,
        })
    };
    let apply_variables =
        |variables: &mut BTreeMap<String, String>,
         execution: &http_scripts::HttpScriptExecution| {
            for (name, value) in &execution.variables {
                if let Some(value) = value {
                    variables.insert(name.clone(), value.clone());
                } else {
                    variables.remove(name);
                }
            }
        };
    let origin_of = |variables: &BTreeMap<String, String>| {
        url::Url::parse(&scripta_core::interpolate_http_variables(
            &request.url,
            variables,
        ))
        .ok()
        .map(|url| url.origin().ascii_serialization())
    };
    let original_origin = origin_of(&variables);
    let mut script_failed = false;
    for (source, (pre_script, _)) in &input.subjects {
        if pre_script.trim().is_empty() {
            continue;
        }
        let label = format!("{source} preRequest");
        if !input.trusted {
            script_runs.push((
                label,
                http_scripts::HttpScriptExecution {
                    error: Some("untrusted".into()),
                    ..http_scripts::HttpScriptExecution::default()
                },
            ));
            script_failed = true;
            break;
        }
        let execution = http_scripts::execute_http_script(
            pre_script,
            &script_input(serde_json::Value::Null, &variables),
        );
        let succeeded = execution.error.is_none() && execution.tests.iter().all(|test| test.ok);
        if execution.error.is_none() {
            apply_variables(&mut variables, &execution);
        }
        if !succeeded {
            script_failed = true;
        }
        script_runs.push((label, execution));
        if script_failed {
            break;
        }
    }
    if !script_failed && original_origin.is_some() && origin_of(&variables) != original_origin {
        script_runs.push((
            "preRequest destination protection".to_string(),
            http_scripts::HttpScriptExecution {
                error: Some("destination".into()),
                ..http_scripts::HttpScriptExecution::default()
            },
        ));
        script_failed = true;
    }
    let cancelled = || {
        cancel_flag
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
    };
    let result = if script_failed {
        (
            HttpResponseSnapshot {
                status: None,
                headers: Vec::new(),
                body: "HTTP script failed".into(),
                body_kind: "text".into(),
                truncated: false,
                error: Some("HTTP_SCRIPT_FAILED".into()),
                ..Default::default()
            },
            String::new(),
            0,
        )
    } else if cancelled() {
        // massCode's AbortController semantics: the user-facing outcome is
        // a cancelled request, not a partial response
        (
            HttpResponseSnapshot {
                status: None,
                headers: Vec::new(),
                body: String::new(),
                body_kind: "text".into(),
                truncated: false,
                error: Some("CANCELLED".into()),
                ..Default::default()
            },
            String::new(),
            0,
        )
    } else if let Some(sse) = &input.sse {
        // interactive execution: text/event-stream responses stream events live
        // into the shared state and stay open past the request timeout
        scripta_core::execute_http_request_streaming(
            &request,
            &variables,
            input.cookies_enabled.then_some(input.cookie_scope.as_str()),
            sse,
        )
    } else {
        execute_http_request_with_cookie_control(
            &request,
            &variables,
            &input.cookie_scope,
            input.cookies_enabled,
        )
    };
    let skip_post = cancelled();
    let evaluation = evaluate_http_runtime(request.runtime.as_ref(), &result.0, result.2);
    if !script_failed && !skip_post {
        for (name, value) in &evaluation.values {
            variables.insert(name.clone(), value.clone());
        }
        let mut post_subjects = input.subjects.iter().collect::<Vec<_>>();
        if input.post_response_order != "parent-first" {
            post_subjects.reverse();
        }
        for (source, (_, post_script)) in post_subjects {
            if post_script.trim().is_empty() {
                continue;
            }
            let label = format!("{source} postResponse");
            if !input.trusted {
                script_runs.push((
                    label,
                    http_scripts::HttpScriptExecution {
                        error: Some("untrusted".into()),
                        ..http_scripts::HttpScriptExecution::default()
                    },
                ));
                continue;
            }
            let response_json = serde_json::json!({
                "status": result.0.status,
                "headers": result.0.headers.iter().map(|entry| serde_json::json!({"key": entry.key, "value": entry.value})).collect::<Vec<_>>(),
                "body": result.0.body,
                "bodyKind": result.0.body_kind,
                "truncated": result.0.truncated,
                "durationMs": result.2,
            });
            let execution = http_scripts::execute_http_script(
                post_script,
                &script_input(response_json, &variables),
            );
            if execution.error.is_none() {
                apply_variables(&mut variables, &execution);
            }
            script_runs.push((label, execution));
        }
    }
    (result, evaluation, script_runs, variables)
}
