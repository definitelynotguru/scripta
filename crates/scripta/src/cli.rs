//! `scripta http run` — standalone CLI/CI collection runner, ported from
//! massCode v6.5.0's @masscode/cli (upstream b330d9cb). Read-only execution:
//! the vault is never written. Sequential execution in desktop folder-runner
//! order, collection inheritance, secret masking, upstream exit codes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use scripta_core::{
    apply_http_collection, evaluate_http_runtime, execute_http_request_with_cookie_control,
    http_collection_variables, merge_http_collection_runtime, HttpVault,
};

pub struct CliOptions {
    pub collection: String,
    pub vault: PathBuf,
    pub environment: Option<String>,
    pub secrets: Vec<(String, String)>,
    pub continue_on_failure: bool,
    pub insecure: bool,
    pub timeout_ms: u64,
    pub json: bool,
}

/// upstream exit codes: 0 all passed, 1 failures, 2 invalid usage/preflight
pub fn run_http_cli(args: &[String]) -> i32 {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}");
            return 2;
        }
    };
    match run_collection(&options) {
        Ok(report) => {
            if options.json {
                println!("{}", serde_json::to_string_pretty(&report.json).unwrap_or_default());
            } else {
                for line in &report.lines {
                    println!("{line}");
                }
            }
            if report.failed == 0 { 0 } else { 1 }
        }
        Err(message) => {
            eprintln!("error: {message}");
            2
        }
    }
}

fn parse_args(args: &[String]) -> Result<CliOptions, String> {
    // args arrive after the `http run` head: <collection> --vault <path> …
    let mut collection = None;
    let mut vault = None;
    let mut environment = None;
    let mut secrets = Vec::new();
    let mut continue_on_failure = false;
    let mut insecure = false;
    let mut timeout_ms = 30_000u64;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--vault" => {
                index += 1;
                vault = args.get(index).map(PathBuf::from);
            }
            "--env" => {
                index += 1;
                environment = args.get(index).cloned();
            }
            "--secret" => {
                index += 1;
                let binding = args.get(index).cloned().unwrap_or_default();
                let Some((name, env_var)) = binding.split_once('=') else {
                    return Err(format!("--secret expects NAME=ENV_VAR, got {binding}"));
                };
                let value = std::env::var(env_var)
                    .map_err(|_| format!("secret environment variable {env_var} is not set"))?;
                secrets.push((name.to_string(), value));
            }
            "--continue-on-failure" => continue_on_failure = true,
            "--insecure" => insecure = true,
            "--timeout" => {
                index += 1;
                timeout_ms = args
                    .get(index)
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| (1..=300_000).contains(value))
                    .ok_or_else(|| "--timeout expects 1..300000 milliseconds".to_string())?;
            }
            "--json" => json = true,
            other if !other.starts_with("--") && collection.is_none() => {
                collection = Some(other.to_string());
            }
            other => return Err(format!("unknown argument {other}")),
        }
        index += 1;
    }
    let collection = collection.ok_or_else(|| "missing collection name".to_string())?;
    let vault = vault.ok_or_else(|| "missing --vault <path>".to_string())?;
    if !vault.is_dir() {
        return Err(format!("vault {} is not a directory", vault.display()));
    }
    Ok(CliOptions {
        collection,
        vault,
        environment,
        secrets,
        continue_on_failure,
        insecure,
        timeout_ms,
        json,
    })
}

struct StepOutcome {
    name: String,
    folder_path: String,
    passed: bool,
    detail: String,
    status: Option<u16>,
    duration_ms: u64,
}

struct RunReport {
    lines: Vec<String>,
    json: serde_json::Value,
    failed: usize,
}

/// upstream visitFolder: a folder's own requests first (createdAt asc, id
/// tiebreak), then child folders by (orderIndex, createdAt, id), depth-first
fn collect_steps(
    vault: &HttpVault,
    collection_folder: &scripta_core::HttpFolder,
) -> Result<Vec<(scripta_core::HttpRequest, String, Option<serde_yaml::Value>)>, String> {
    let mut steps = Vec::new();
    fn visit(
        vault: &HttpVault,
        folder: &scripta_core::HttpFolder,
        display_path: &str,
        steps: &mut Vec<(scripta_core::HttpRequest, String, Option<serde_yaml::Value>)>,
    ) {
        let mut requests: Vec<_> = vault
            .requests()
            .iter()
            .filter(|request| request.folder_id == Some(folder.id))
            .collect();
        requests.sort_by_key(|request| (request.created_at, request.id));
        for request in requests {
            steps.push((request.clone(), display_path.to_string(), folder.collection_config.clone()));
        }
        let mut children: Vec<_> = vault
            .folders()
            .iter()
            .filter(|child| child.parent_id == Some(folder.id))
            .collect();
        children.sort_by_key(|child| (child.order_index, child.created_at, child.id));
        for child in children {
            let path = format!("{display_path} / {}", child.name);
            visit(vault, child, &path, steps);
        }
    }
    visit(vault, collection_folder, &collection_folder.name, &mut steps);
    if steps.is_empty() {
        return Err(format!(
            "Collection \"{}\" contains no runnable HTTP requests",
            collection_folder.name
        ));
    }
    Ok(steps)
}

fn mask(text: &str, secrets: &[String]) -> String {
    let mut masked = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            masked = masked.replace(secret.as_str(), "***");
        }
    }
    masked
}

fn run_collection(options: &CliOptions) -> Result<RunReport, String> {
    // upstream read-only guarantee: refuse vaults without an existing HTTP
    // space rather than letting open() create one
    if !options.vault.join("http/.state.yaml").is_file() {
        return Err(format!(
            "vault {} has no HTTP collection state",
            options.vault.display()
        ));
    }
    let mut vault = HttpVault::open(&options.vault).map_err(|error| format!("vault open failed: {error}"))?;
    let collection = vault
        .folders()
        .iter()
        .find(|folder| folder.parent_id.is_none() && folder.name == options.collection)
        .cloned()
        .ok_or_else(|| format!("collection \"{}\" not found", options.collection))?;
    let steps = collect_steps(&vault, &collection)?;

    // environment resolution by name, upstream's --env semantics
    let mut variables: BTreeMap<String, String> = BTreeMap::new();
    if let Some(env_name) = &options.environment {
        let environment = vault
            .environments()
            .iter()
            .find(|env| &env.name == env_name)
            .ok_or_else(|| format!("environment \"{env_name}\" not found"))?;
        variables.extend(environment.variables.clone());
    }

    let mut secret_values: Vec<String> = Vec::new();
    for (name, value) in &options.secrets {
        if !value.is_empty() {
            secret_values.push(value.clone());
        }
        variables.insert(name.clone(), value.clone());
    }
    // client secrets embedded in auth configs are masked too, upstream parity
    for (request, _, _) in &steps {
        if let Some(aws) = &request.auth.aws_sig_v4 {
            if !aws.secret_access_key.is_empty() && !aws.secret_access_key.contains("{{") {
                secret_values.push(aws.secret_access_key.clone());
            }
        }
    }

    // preflight: upstream rejects scripts, oauth2, binary/file bodies with exit 2
    for (request, _, collection_config) in &steps {
        let mut effective = request.clone();
        let config_value = collection_config
            .as_ref()
            .and_then(|value| serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(value.clone()).ok());
        apply_http_collection(&mut effective, config_value.as_ref());
        if effective.auth.kind == "oauth2" {
            return Err(format!(
                "Request \"{}\" uses OAuth 2.0 auth, which is not supported in CLI v1",
                request.name
            ));
        }
        if effective.body_type == "binary" {
            return Err(format!(
                "Request \"{}\" uses binary file body, which is not supported in CLI v1",
                request.name
            ));
        }
        if effective.body_type == "multipart"
            && effective
                .form_data
                .iter()
                .any(|entry| entry.enabled.unwrap_or(true) && entry.kind.as_deref() == Some("file"))
        {
            return Err(format!(
                "Request \"{}\" uses multipart file uploads, which are not supported in CLI v1",
                request.name
            ));
        }
        let has_scripts = request
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.get("scripts"))
            .is_some_and(|scripts| {
                scripts
                    .get("preRequest")
                    .and_then(|value| value.as_str())
                    .is_some_and(|text| !text.trim().is_empty())
                    || scripts
                        .get("postResponse")
                        .and_then(|value| value.as_str())
                        .is_some_and(|text| !text.trim().is_empty())
            });
        if has_scripts {
            return Err(format!(
                "Request \"{}\" contains JavaScript scripts, which are not supported in CLI v1",
                request.name
            ));
        }
    }

    let cookie_scope = options.vault.to_string_lossy().into_owned();
    let mut outcomes: Vec<StepOutcome> = Vec::new();
    let mut lines = Vec::new();
    let mut failed = 0usize;

    for (request, folder_path, collection_config) in &steps {
        let mut effective = request.clone();
        let config_value = collection_config
            .as_ref()
            .and_then(|value| serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(value.clone()).ok());
        apply_http_collection(&mut effective, config_value.as_ref());
        effective.runtime = merge_http_collection_runtime(
            effective.runtime.as_ref(),
            collection_config.as_ref(),
        );
        let collection_vars = collection_config
            .as_ref()
            .and_then(|value| serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(value.clone()).ok())
            .map(|config| http_collection_variables(Some(&config)))
            .unwrap_or_default();
        let mut step_variables = collection_vars;
        step_variables.extend(variables.clone());
        // per-request timeout overlay, upstream --timeout
        if options.timeout_ms != 30_000 {
            let mut runtime = effective
                .runtime
                .clone()
                .unwrap_or_else(|| serde_yaml::Value::Mapping(Default::default()));
            if let serde_yaml::Value::Mapping(mapping) = &mut runtime {
                let transport = mapping
                    .entry(serde_yaml::Value::String("transport".into()))
                    .or_insert_with(|| serde_yaml::Value::Mapping(Default::default()));
                if let serde_yaml::Value::Mapping(transport) = transport {
                    transport.insert(
                        serde_yaml::Value::String("timeoutMs".into()),
                        serde_yaml::Value::Number(options.timeout_ms.into()),
                    );
                }
            }
            effective.runtime = Some(runtime);
        }

        let (response, _final_url, duration_ms) = execute_http_request_with_cookie_control(
            &effective,
            &step_variables,
            &cookie_scope,
            true,
        );
        let evaluation = evaluate_http_runtime(effective.runtime.as_ref(), &response, duration_ms);
        for (name, value) in evaluation.values {
            variables.insert(name, value);
        }
        let assertions_failed = evaluation.assertions.iter().any(|result| !result.ok);
        let extractions_failed = evaluation.extractions.iter().any(|result| !result.ok);
        let transport_failed = response.error.is_some();
        // upstream runner.md: a network error, HTTP status of 400 or higher,
        // failed assertion, or failed extraction marks the step as failed
        let status_failed = response.status.is_some_and(|status| status >= 400);
        let passed = !assertions_failed && !extractions_failed && !transport_failed && !status_failed;
        let detail = if let Some(error) = &response.error {
            mask(error, &secret_values)
        } else if assertions_failed {
            let failed_names: Vec<String> = evaluation
                .assertions
                .iter()
                .filter(|result| !result.ok)
                .map(|result| mask(&result.name, &secret_values))
                .collect();
            format!("assertions failed: {}", failed_names.join(", "))
        } else {
            format!("{} in {duration_ms}ms", response.status.map(|s| s.to_string()).unwrap_or_else(|| "?".into()))
        };
        if !passed {
            failed += 1;
        }
        let mark = if passed { "✓" } else { "✗" };
        lines.push(format!("{mark} {} ({}) — {detail}", request.name, folder_path));
        outcomes.push(StepOutcome {
            name: request.name.clone(),
            folder_path: folder_path.clone(),
            passed,
            detail,
            status: response.status,
            duration_ms,
        });
        if !passed && !options.continue_on_failure {
            lines.push("stopping: first failure (use --continue-on-failure to run all)".into());
            break;
        }
    }

    let json = serde_json::json!({
        "collection": options.collection,
        "total": outcomes.len(),
        "failed": failed,
        "steps": outcomes.iter().map(|outcome| serde_json::json!({
            "name": outcome.name,
            "folderPath": outcome.folder_path,
            "passed": outcome.passed,
            "status": outcome.status,
            "durationMs": outcome.duration_ms,
            "detail": outcome.detail,
        })).collect::<Vec<_>>(),
    });
    Ok(RunReport { lines, json, failed })
}
