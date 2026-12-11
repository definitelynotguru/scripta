//! massCode-compatible JavaScript request scripts backed by Rune's pure-Rust
//! PsychoScript VM. User code runs without filesystem, network, or host-function
//! access; the small `mc` API is itself JavaScript data/proxyless code.

use std::collections::BTreeMap;
use std::time::Duration;

use rune_psychoscript::{Script, ScriptOptions, Sources};
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpScriptTest {
    pub name: String,
    pub ok: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpScriptExecution {
    pub variables: BTreeMap<String, Option<String>>,
    pub tests: Vec<HttpScriptTest>,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ScriptOutput {
    #[serde(default)]
    variables: BTreeMap<String, Option<String>>,
    #[serde(default)]
    tests: Vec<HttpScriptTestSerde>,
}

#[derive(Debug, Deserialize)]
struct HttpScriptTestSerde {
    name: String,
    ok: bool,
}

const BOOTSTRAP: &str = r#"
const input = __MC_INPUT__;
const variables = Object.assign(Object.create(null), input.variables || {});
const writes = Object.create(null);
const tests = [];
let failedLimit = false;
function checkName(name) {
  if (typeof name !== 'string' || !/^(?!__proto__$|constructor$|prototype$)[\w.-]{1,128}$/.test(name)) throw Error();
}
function freezeDeep(value) {
  if (value && typeof value === 'object') {
    for (const key of Object.keys(value)) freezeDeep(value[key]);
    Object.freeze(value);
  }
  return value;
}
let responseJson;
let responseJsonParsed = false;
const response = input.response === null ? null : {
  status: input.response.status,
  headers: freezeDeep((input.response.headers || []).map((entry) => ({ key: entry.key, value: entry.value }))),
  body: input.response.body,
  bodyKind: input.response.bodyKind,
  truncated: input.response.truncated,
  durationMs: input.response.durationMs,
  json() {
    if (!input.response || input.response.truncated || input.response.bodyKind === 'binary' || typeof input.response.body !== 'string') throw Error();
    if (!responseJsonParsed) {
      responseJson = JSON.parse(input.response.body);
      responseJsonParsed = true;
    }
    return responseJson;
  },
};
const mc = {
  request: freezeDeep(input.request || {}),
  response: freezeDeep(response),
  environment: { get(name) { checkName(name); return (input.environment || {})[name]; } },
  collectionVariables: { get(name) { checkName(name); return (input.collectionVariables || {})[name]; } },
  variables: {
    get(name) { checkName(name); return variables[name]; },
    set(name, value) {
      checkName(name);
      if (typeof value !== 'string' || value.length > 16384 || Object.keys(writes).length >= 100) { failedLimit = true; throw Error(); }
      writes[name] = variables[name] = value;
    },
    unset(name) {
      checkName(name);
      if (Object.keys(writes).length >= 100) { failedLimit = true; throw Error(); }
      delete variables[name]; writes[name] = null;
    },
  },
  test(name, callback) {
    if (typeof name !== 'string' || name.length > 128 || tests.length >= 100 || typeof callback !== 'function') { failedLimit = true; throw Error(); }
    const index = tests.length;
    tests[index] = { name, ok: false };
    try { const result = callback(); tests[index].ok = !(result && typeof result.then === 'function'); } catch {}
  },
  assert(condition) { if (!condition) throw Error(); },
};
Object.freeze(mc.variables);
Object.freeze(mc.environment);
Object.freeze(mc.collectionVariables);
Object.freeze(mc);
"#;

const FINALIZE: &str = r#"
function output() {
  if (failedLimit) throw Error('script output limit');
  return { variables: writes, tests };
}
module.exports = {
  render() { return null; },
  output,
};
"#;

/// Execute one massCode script phase. This is intentionally synchronous and is
/// meant to be called on the HTTP worker thread; PsychoScript enforces CPU-time
/// and heap budgets inside the VM.
pub fn execute_http_script(code: &str, input: &serde_json::Value) -> HttpScriptExecution {
    if code.trim().is_empty() {
        return HttpScriptExecution::default();
    }
    if code.len() > 65_536 {
        return HttpScriptExecution {
            error: Some("limit".into()),
            ..HttpScriptExecution::default()
        };
    }
    let input_json = serde_json::to_string(input).unwrap_or_else(|_| "{}".into());
    if input_json.len() > 2 * 1024 * 1024 {
        return HttpScriptExecution {
            error: Some("limit".into()),
            ..HttpScriptExecution::default()
        };
    }
    let source = format!(
        "{}\n{}\n{}\n{}",
        BOOTSTRAP.replacen("__MC_INPUT__", &input_json, 1),
        code,
        "\n",
        FINALIZE
    );
    let script = Script::with_options(
        "masscode-http-script",
        Sources::single(source),
        ScriptOptions::new()
            .with_ui(false)
            .time_limit(Duration::from_millis(500))
            .memory_limit(16 * 1024 * 1024),
    );
    let logs = script
        .log()
        .into_iter()
        .map(|line| format!("{:?}: {}", line.level, line.message))
        .collect::<Vec<_>>();
    if let Some(error) = script.error() {
        return HttpScriptExecution {
            logs,
            error: Some(if error.message.contains("time") {
                "timeout".into()
            } else {
                "exception".into()
            }),
            ..HttpScriptExecution::default()
        };
    }
    match script.query("output", []) {
        Ok(data) => match data.decode::<ScriptOutput>() {
            Ok(output) => HttpScriptExecution {
                variables: output.variables,
                tests: output
                    .tests
                    .into_iter()
                    .map(|test| HttpScriptTest {
                        name: test.name,
                        ok: test.ok,
                    })
                    .collect(),
                logs,
                error: None,
            },
            Err(_) => HttpScriptExecution {
                logs,
                error: Some("limit".into()),
                ..HttpScriptExecution::default()
            },
        },
        Err(error) => HttpScriptExecution {
            logs,
            error: Some(if error.message.contains("time") {
                "timeout".into()
            } else {
                "exception".into()
            }),
            ..HttpScriptExecution::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::execute_http_script;

    #[test]
    fn masscode_script_api_sets_variables_and_tests() {
        let output = execute_http_script(
            r#"
mc.variables.set('token', mc.environment.get('token') + '-v2');
mc.test('status ok', () => mc.response.status === 200);
console.log('script ran');
"#,
            &serde_json::json!({
                "request": {"method":"GET","url":"https://example.test"},
                "response": {"status":200,"headers":[],"body":"{}","bodyKind":"json","truncated":false,"durationMs":4},
                "environment": {"token":"base"},
                "collectionVariables": {},
                "variables": {},
            }),
        );
        assert_eq!(output.error, None);
        assert_eq!(
            output.variables.get("token"),
            Some(&Some("base-v2".to_string()))
        );
        assert_eq!(output.tests[0].name, "status ok");
        assert!(output.tests[0].ok);
    }
}
