//! Upstream-faithful contract tests for the cURL import parser, mirroring
//! massCode's `src/main/http/import/__tests__/curl.test.ts` case for case.

use scripta_core::curl_import::{
    derive_collection_name, looks_like_curl_command, parse_curl_command_list,
};

fn parse(input: &str) -> scripta_core::curl_import::CurlParseResult {
    parse_curl_command_list(input, "cURL").expect("parse should succeed")
}

fn kv(key: &str, value: &str) -> scripta_core::HttpKeyValue {
    scripta_core::HttpKeyValue {
        key: key.into(),
        value: value.into(),
        ..scripta_core::HttpKeyValue::default()
    }
}

fn form(key: &str, kind: &str, value: &str) -> scripta_core::HttpFormDataEntry {
    scripta_core::HttpFormDataEntry {
        key: key.into(),
        value: value.into(),
        kind: Some(kind.into()),
        ..scripta_core::HttpFormDataEntry::default()
    }
}

#[test]
fn looks_like_curl_matches_upstream_cases() {
    assert!(looks_like_curl_command("curl https://api.example.com"));
    assert!(looks_like_curl_command("  $ curl -X POST https://api.example.com"));
    assert!(looks_like_curl_command("## Title\ncurl \\\n  https://api.example.com"));
    assert!(looks_like_curl_command("curl.exe \"https://api.example.com\""));
    assert!(!looks_like_curl_command("curl"));
    assert!(!looks_like_curl_command("https://example.com/curl"));
    assert!(!looks_like_curl_command("fetch(\"https://api.example.com\")"));
}

#[test]
fn chrome_devtools_bash_curl_with_ansi_c_body() {
    let command = "curl 'https://api.example.com/v1/orders?expand=items&tag=a%20b' \\\n  -H 'accept: application/json' \\\n  -H 'authorization: Bearer dev-token' \\\n  -b 'session=abc123; theme=dark' \\\n  --data-raw $'{\\n  \"amount\": 42,\\n  \"note\": \"it\\'s ok\"\\n}' \\\n  --compressed";
    let result = parse(command);
    assert_eq!(result.requests.len(), 1);
    let request = &result.requests[0];
    assert_eq!(derive_collection_name(&result.requests), "cURL (api.example.com)");
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "https://api.example.com/v1/orders");
    assert_eq!(request.body_type, "json");
    assert_eq!(
        request.body.as_deref(),
        Some("{\n  \"amount\": 42,\n  \"note\": \"it's ok\"\n}")
    );
    assert_eq!(
        request.headers,
        vec![
            kv("accept", "application/json"),
            kv("authorization", "Bearer dev-token"),
            kv("Cookie", "session=abc123; theme=dark"),
        ]
    );
    assert_eq!(
        request.query,
        vec![kv("expand", "items"), kv("tag", "a b")]
    );
    assert_eq!(request.auth.kind, "none");
    assert!(result.warnings.is_empty(), "warnings: {:?}", result.warnings);
}

#[test]
fn windows_cmd_curl_escaping() {
    let command = "curl ^\"https://api.example.com/login^\" ^\r\n  -H ^\"content-type: application/json^\" ^\r\n  --data-raw ^\"{^\\^\"user^\\^\":^\\^\"anton^\\^\"}^\"";
    let result = parse(command);
    assert!(result.warnings.is_empty(), "warnings: {:?}", result.warnings);
    let request = &result.requests[0];
    assert_eq!(request.body.as_deref(), Some("{\"user\":\"anton\"}"));
    assert_eq!(request.body_type, "json");
    assert_eq!(request.headers, vec![kv("content-type", "application/json")]);
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "https://api.example.com/login");
}

#[test]
fn basic_auth_bearer_and_authorization_conflict() {
    let basic = parse("curl -u \"alice:p:a:s:s\" https://api.example.com/me");
    let auth = &basic.requests[0].auth;
    assert_eq!(auth.kind, "basic");
    assert_eq!(auth.username.as_deref(), Some("alice"));
    assert_eq!(auth.password.as_deref(), Some("p:a:s:s"));

    let conflict = parse("curl -u alice:secret -H \"Authorization: Bearer explicit\" https://api.example.com/me");
    assert_eq!(conflict.requests[0].auth.kind, "none");
    assert!(
        conflict
            .warnings
            .iter()
            .any(|w| w.message == "Authorization header kept; imported auth helper skipped")
    );

    let bearer = parse("curl --oauth2-bearer tok_123 https://api.example.com/me");
    let auth = &bearer.requests[0].auth;
    assert_eq!(auth.kind, "bearer");
    assert_eq!(auth.token.as_deref(), Some("tok_123"));
}

#[test]
fn get_flag_moves_data_into_query() {
    let get = parse("curl -G 'https://api.example.com/search?page=1' --data-urlencode 'q=hello world' -d 'sort=asc'");
    let request = &get.requests[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.body, None);
    assert_eq!(request.body_type, "none");
    assert_eq!(
        request.query,
        vec![
            kv("page", "1"),
            kv("q", "hello world"),
            kv("sort", "asc")
        ]
    );
    assert_eq!(request.url, "https://api.example.com/search");

    let post_form = parse("curl -X POST https://auth.example.com/token --data-urlencode 'grant_type=client_credentials' --data-urlencode 'scope=read write'");
    let request = &post_form.requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body, None);
    assert_eq!(request.body_type, "form-urlencoded");
    assert_eq!(
        request.form_data,
        vec![
            form("grant_type", "text", "client_credentials"),
            form("scope", "text", "read write"),
        ]
    );
}

#[test]
fn data_form_and_binary_bodies() {
    let urlencoded = parse("curl -H 'Content-Type: application/x-www-form-urlencoded' -d 'a=hello+world' -d 'b=a%26b' https://api.example.com/form");
    let request = &urlencoded.requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body_type, "form-urlencoded");
    assert_eq!(
        request.form_data,
        vec![form("a", "text", "hello world"), form("b", "text", "a&b")]
    );

    let multipart = parse("curl -F 'file=@\"/tmp/my file.txt\";type=text/plain' -F 'title=hello' --form-string 'literal=@not-file' https://api.example.com/upload");
    let request = &multipart.requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body_type, "multipart");
    assert_eq!(
        request.form_data,
        vec![
            form("file", "file", "/tmp/my file.txt"),
            form("title", "text", "hello"),
            form("literal", "text", "@not-file"),
        ]
    );
    assert!(
        multipart
            .warnings
            .iter()
            .any(|w| w.message == "Multipart attributes on field \"file\" were omitted")
    );

    let binary = parse("curl --data-binary @/tmp/payload.bin https://api.example.com/bin");
    let request = &binary.requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body_type, "binary");
    assert_eq!(request.body.as_deref(), Some("/tmp/payload.bin"));
    assert!(!binary.warnings.is_empty());
}

#[test]
fn combined_short_flags_titles_and_multiple_commands() {
    let text = "## Health check\n$ curl -sLI https://api.example.com/health\n\n## Create item\ncurl -XPOST --url=https://other.example.com/items -A 'massCode/1.0' -e 'https://ref.test' -H 'X-Empty;' -d 'plain text'\n";
    let result = parse(text);
    assert_eq!(result.requests.len(), 2);
    assert_eq!(derive_collection_name(&result.requests), "cURL Import");
    let first = &result.requests[0];
    assert_eq!(first.method, "HEAD");
    assert_eq!(first.name, "Health check");
    assert_eq!(first.url, "https://api.example.com/health");
    let second = &result.requests[1];
    assert_eq!(second.method, "POST");
    assert_eq!(second.name, "Create item");
    assert_eq!(second.url, "https://other.example.com/items");
    assert_eq!(second.body.as_deref(), Some("plain text"));
    assert_eq!(second.body_type, "text");
    assert_eq!(
        second.headers,
        vec![
            kv("User-Agent", "massCode/1.0"),
            kv("Referer", "https://ref.test"),
            kv("X-Empty", ""),
        ]
    );
}

#[test]
fn error_keys_match_upstream() {
    assert_eq!(
        parse_curl_command_list("   ", "cURL").unwrap_err(),
        "spaces.http.import.curlErrors.empty"
    );
    assert_eq!(
        parse_curl_command_list("wget https://example.com", "cURL").unwrap_err(),
        "spaces.http.import.curlErrors.notCurl"
    );
    assert_eq!(
        parse_curl_command_list("curl \"https://example.com", "cURL").unwrap_err(),
        "spaces.http.import.curlErrors.unterminatedQuote"
    );
    assert_eq!(
        parse_curl_command_list("curl -X POST -H \"A: B\"", "cURL").unwrap_err(),
        "spaces.http.import.curlErrors.missingUrl"
    );
    assert_eq!(
        parse_curl_command_list("curl -X TRACE https://example.com", "cURL").unwrap_err(),
        "spaces.http.import.curlErrors.unsupportedMethod"
    );
    let oversized = format!("curl https://example.com -d '{}'", "a".repeat(2 * 1024 * 1024));
    assert_eq!(
        parse_curl_command_list(&oversized, "cURL").unwrap_err(),
        "spaces.http.import.runtimeWarnings.fileLimit"
    );
}

#[test]
fn pipes_redirects_placeholders_and_flag_ordering() {
    let piped = parse("curl https://api.example.com/users | jq .");
    assert_eq!(piped.requests[0].url, "https://api.example.com/users");

    let tight = parse("curl https://api.example.com/users|jq");
    assert_eq!(tight.requests[0].url, "https://api.example.com/users");

    let redirected = parse("curl https://api.example.com/users > out.json");
    assert_eq!(redirected.requests[0].url, "https://api.example.com/users");

    let fd = parse("curl -s https://api.example.com/users 2>/dev/null && curl https://api.example.com/items");
    assert_eq!(fd.requests.len(), 2);
    assert_eq!(fd.requests[0].url, "https://api.example.com/users");
    assert_eq!(fd.requests[1].url, "https://api.example.com/items");

    let placeholder = parse("curl https://api.example.com/users/<id>");
    assert_eq!(placeholder.requests[0].url, "https://api.example.com/users/<id>");

    let ordered = parse("curl --json '{\"a\":1}' -H 'Accept: text/plain' -A 'bot' -H 'User-Agent: custom' -e 'https://ref1' -H 'Referer: https://ref2' https://api.example.com");
    assert_eq!(
        ordered.requests[0].headers,
        vec![
            kv("Accept", "text/plain"),
            kv("User-Agent", "custom"),
            kv("Referer", "https://ref2"),
        ]
    );

    let cmd = parse("curl -H ^\"Accept: application/json^\" https://api.example.com/cmd");
    assert_eq!(cmd.requests[0].headers, vec![kv("Accept", "application/json")]);
    assert_eq!(cmd.requests[0].url, "https://api.example.com/cmd");

    let json_file = parse("curl --json @/tmp/payload.json https://api.example.com/json");
    assert_eq!(json_file.requests[0].body_type, "binary");
    assert_eq!(json_file.requests[0].body.as_deref(), Some("/tmp/payload.json"));
    assert!(
        json_file
            .warnings
            .iter()
            .any(|w| w.message == "Local file body path imported as binary; verify path before sending")
    );

    let unix = parse("curl --unix-socket /var/run/docker.sock https://localhost/containers/json");
    assert_eq!(unix.requests[0].url, "https://localhost/containers/json");
    assert!(
        unix.warnings
            .iter()
            .any(|w| w.message == "Flag \"--unix-socket\" is not supported and was skipped")
    );

    let empty_key = parse("curl -X POST https://api.example.com/form --data-urlencode '=value' --data-urlencode 'ok=1'");
    assert_eq!(empty_key.requests[0].body_type, "form-urlencoded");
    assert_eq!(empty_key.requests[0].form_data, vec![form("ok", "text", "1")]);
    assert!(
        empty_key
            .warnings
            .iter()
            .any(|w| w.message == "Skipped entry with empty key")
    );
}

#[test]
fn file_import_detection_and_vault_persist() {
    use scripta_core::{HttpImportEncoding, HttpImportFile, detect_http_import_kind, HttpImportKind};
    // .curl files with curl content detect as Curl imports
    let kind = detect_http_import_kind("ping.curl", "curl https://api.example.com/ping");
    assert_eq!(kind, Some(HttpImportKind::Curl));
    // non-curl content in .txt does not
    assert_eq!(detect_http_import_kind("notes.txt", "hello world"), None);

    // end-to-end through the preview pipeline: the commands become one collection
    let files = vec![HttpImportFile {
        name: "ping.curl".into(),
        content: "curl -X DELETE 'https://api.example.com/items/12?force=true'".into(),
        encoding: HttpImportEncoding::Text,
    }];
    let preview = scripta_core::preview_http_import_files(&files).expect("preview");
    assert_eq!(preview.collections.len(), 1);
    let collection = &preview.collections[0];
    assert_eq!(collection.name, "cURL (api.example.com)");
    assert_eq!(collection.requests, 1);
}
