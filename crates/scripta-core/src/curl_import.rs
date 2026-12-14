//! cURL command import, a faithful port of massCode's `src/main/http/import/curl.ts`
//! and `normalize.ts` (upstream #1031): bash/CMD tokenization, ANSI-C quoting, the
//! full flag surface with upstream's exact warning texts, body-type inference, and
//! auth conflict resolution.

use crate::http::{HttpAuth, HttpFormDataEntry, HttpKeyValue};

pub const CURL_IMPORT_FILE_LIMIT: usize = 2 * 1024 * 1024;
pub const CURL_IMPORT_COUNT_LIMIT: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurlImportWarning {
    pub source: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurlImportRequest {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<HttpKeyValue>,
    pub query: Vec<HttpKeyValue>,
    pub body_type: String,
    pub body: Option<String>,
    pub form_data: Vec<HttpFormDataEntry>,
    pub auth: HttpAuth,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurlParseResult {
    pub requests: Vec<CurlImportRequest>,
    pub warnings: Vec<CurlImportWarning>,
}

const CURL_EXTENSIONS: [&str; 3] = [".curl", ".sh", ".txt"];

const SILENT_BOOLEAN_FLAGS: &[&str] = &[
    "--compressed",
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-i",
    "--include",
    "-v",
    "--verbose",
    "-L",
    "--location",
    "--location-trusted",
    "--http1.0",
    "--http1.1",
    "--http2",
    "--http2-prior-knowledge",
    "--http3",
    "-N",
    "--no-buffer",
    "-f",
    "--fail",
    "--fail-with-body",
    "-4",
    "--ipv4",
    "-6",
    "--ipv6",
    "--raw",
    "--tr-encoding",
    "--anyauth",
    "--basic",
    "--create-dirs",
    "--globoff",
    "-g",
    "-q",
];

const WARNED_BOOLEAN_FLAGS: &[&str] = &["-k", "--insecure", "--digest", "--ntlm", "--negotiate"];

const WARNED_VALUED_FLAGS: &[&str] = &[
    "-x",
    "--proxy",
    "-U",
    "--proxy-user",
    "-E",
    "--cert",
    "--key",
    "--cacert",
    "-T",
    "--upload-file",
    "-o",
    "--output",
    "-c",
    "--cookie-jar",
    "-m",
    "--max-time",
    "--connect-timeout",
    "--connect-to",
    "--resolve",
    "--interface",
    "--retry",
    "--retry-delay",
    "--retry-max-time",
    "--max-redirs",
    "-w",
    "--write-out",
    "-D",
    "--dump-header",
    "--unix-socket",
    "--abstract-unix-socket",
    "--proxy-header",
    "--noproxy",
    "--doh-url",
    "--limit-rate",
    "--keepalive-time",
    "--pinnedpubkey",
    "--proto",
    "--tls-max",
    "--dns-servers",
    "-r",
    "--range",
    "-z",
    "--time-cond",
];

const SHORT_VALUED_FLAGS: &[char] = &[
    'X', 'H', 'd', 'u', 'F', 'A', 'e', 'b', 'x', 'U', 'E', 'T', 'o', 'c', 'm', 'r', 'w', 'z', 'D',
];

/// Upstream `looksLikeCurlCommand` in `shared/httpCurl.ts`: the input starts a cURL
/// command, allowing a leading shell prompt or comment lines.
#[must_use]
pub fn looks_like_curl_command(input: &str) -> bool {
    // upstream shared/httpCurl.ts: first non-comment line must match /^curl(?:\.exe)?\s+\S/i
    let normalized_input = input.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized_input.lines() {
        let mut trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('$') {
            trimmed = rest.trim_start();
        }
        let lower = trimmed.to_lowercase();
        let binary_len = if lower.starts_with("curl.exe") {
            Some("curl.exe".len())
        } else if lower.starts_with("curl") {
            Some("curl".len())
        } else {
            None
        };
        let Some(len) = binary_len else {
            return false;
        };
        let rest = &trimmed[len..];
        let mut chars = rest.chars();
        return chars.next().is_some_and(char::is_whitespace)
            && rest.trim_start().chars().next().is_some_and(|c| !c.is_whitespace());
    }
    false
}

fn is_curl_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    CURL_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

fn is_cmd_curl(input: &str) -> bool {
    if input.contains("^\r\n") || input.contains("^\n") {
        return true;
    }
    // curl ... ^" quoting anywhere on a line starting with curl
    for line in input.lines() {
        let trimmed = line.trim_start().trim_start_matches('$').trim_start();
        if (trimmed.starts_with("curl ") || trimmed.starts_with("curl.exe "))
            && trimmed.contains("^\"")
        {
            return true;
        }
    }
    false
}

fn normalize_cmd_curl(input: &str) -> String {
    const CARET_TOKEN: &str = "\u{0}CURL_CARET\u{0}";
    let input = input.replace("\r\n", "\n").replace('\r', "\n");
    let input = input.replace("^^", CARET_TOKEN);
    let input = input.replace("^\n", "");
    let input = input.replace("^\\^\"", "\\\"");
    let input = input.replace("\\^\"", "\\\"");
    let input = input.replace("^\"", "\"");
    // ^X escaping for cmd special chars
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '^'
            && let Some(&next) = chars.peek()
            && matches!(next, '&' | '|' | '<' | '>' | '%' | '(' | ')' | '{' | '}' | '!')
        {
            output.push(next);
            chars.next();
            continue;
        }
        output.push(ch);
    }
    output.replace(CARET_TOKEN, "^")
}

fn decode_ansi_c_escape(source: &[char], index: usize) -> (String, usize) {
    let Some(&ch) = source.get(index) else {
        return ("\\".into(), index);
    };
    let simple = match ch {
        '\'' => Some('\''),
        '"' => Some('"'),
        '\\' => Some('\\'),
        'a' => Some('\x07'),
        'b' => Some('\x08'),
        'e' | 'E' => Some('\x1B'),
        'f' => Some('\x0C'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\x0B'),
        _ => None,
    };
    if let Some(value) = simple {
        return (value.to_string(), index + 1);
    }
    if ch == 'x' {
        let hex: String = source
            .iter()
            .skip(index + 1)
            .take(2)
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if !hex.is_empty()
            && let Ok(value) = u32::from_str_radix(&hex, 16)
            && let Some(c) = char::from_u32(value)
        {
            return (c.to_string(), index + 1 + hex.len());
        }
    }
    if ch == 'u' || ch == 'U' {
        let max_len = if ch == 'u' { 4 } else { 8 };
        let hex: String = source
            .iter()
            .skip(index + 1)
            .take(max_len)
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if !hex.is_empty()
            && let Ok(value) = u32::from_str_radix(&hex, 16)
            && value <= 0x10FFFF
            && let Some(c) = char::from_u32(value)
        {
            return (c.to_string(), index + 1 + hex.len());
        }
    }
    if ('0'..='7').contains(&ch) {
        let oct: String = source
            .iter()
            .skip(index)
            .take(3)
            .take_while(|c| matches!(c, '0'..='7'))
            .collect();
        if let Ok(value) = u32::from_str_radix(&oct, 8) {
            let byte = (value & 0xFF) as u8;
            return (
                String::from_utf8_lossy(&[byte]).into_owned(),
                index + oct.len(),
            );
        }
    }
    (format!("\\{ch}"), index + 1)
}

struct TokenizedCommand {
    title_hint: Option<String>,
    tokens: Vec<String>,
}

fn tokenize_curl_input(raw_input: &str) -> Result<Vec<TokenizedCommand>, String> {
    let normalized = if is_cmd_curl(raw_input) {
        normalize_cmd_curl(raw_input)
    } else {
        raw_input.to_string()
    };
    let input = normalized.replace("\r\n", "\n").replace('\r', "\n");
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let at = |i: usize| -> Option<char> { chars.get(i).copied() };
    let slice = |start: usize, end: usize| -> String { chars[start..end.min(len)].iter().collect() };

    let mut commands: Vec<TokenizedCommand> = Vec::new();
    let mut current_tokens: Vec<String> = Vec::new();
    let mut pending_title: Option<String> = None;
    let mut current_title: Option<String> = None;
    let mut i = 0;

    macro_rules! flush_command {
        () => {
            if !current_tokens.is_empty() {
                if current_tokens[0] == "$" && current_tokens.len() > 1 {
                    current_tokens.remove(0);
                }
                commands.push(TokenizedCommand {
                    title_hint: current_title.take(),
                    tokens: std::mem::take(&mut current_tokens),
                });
            }
        };
    }

    while i < len {
        let ch = chars[i];

        if ch == ' ' || ch == '\t' {
            i += 1;
            continue;
        }
        if ch == '\n' {
            flush_command!();
            i += 1;
            continue;
        }
        if ch == ';' {
            flush_command!();
            pending_title = None;
            i += 1;
            continue;
        }
        if ch == '&' && at(i + 1) == Some('&') {
            flush_command!();
            pending_title = None;
            i += 2;
            continue;
        }
        if ch == '|' {
            flush_command!();
            pending_title = None;
            i += if at(i + 1) == Some('|') { 2 } else { 1 };
            continue;
        }
        if ch == '>' {
            flush_command!();
            pending_title = None;
            i += if at(i + 1) == Some('>') { 2 } else { 1 };
            continue;
        }
        if ch.is_ascii_digit() && at(i + 1) == Some('>') {
            flush_command!();
            pending_title = None;
            i += if at(i + 2) == Some('>') { 3 } else { 2 };
            if at(i) == Some('&') && at(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                i += 2;
            }
            continue;
        }
        if ch == '\\' && at(i + 1) == Some('\n') {
            i += 2;
            continue;
        }
        if ch == '#' {
            let line_end = chars[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(len, |pos| i + pos);
            let raw_comment = slice(i, line_end);
            i = line_end;
            if !raw_comment.starts_with("#!") {
                let cleaned = raw_comment
                    .trim_start_matches('#')
                    .trim_start()
                    .trim()
                    .to_string();
                if !cleaned.is_empty() {
                    pending_title = Some(cleaned);
                }
            }
            continue;
        }

        let mut token = String::new();
        let mut has_token = false;

        while i < len {
            let c = chars[i];
            if c == ' ' || c == '\t' || c == '\n' || c == ';' {
                break;
            }
            if c == '&' && at(i + 1) == Some('&') {
                break;
            }
            if c == '|' {
                break;
            }
            if c == '>' && token.rfind('<') <= token.rfind('>') {
                break;
            }

            if c == '\\' {
                if at(i + 1) == Some('\n') {
                    i += 2;
                    continue;
                }
                has_token = true;
                if i + 1 < len {
                    token.push(chars[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }

            if c == '\'' {
                has_token = true;
                i += 1;
                let close = chars[i..]
                    .iter()
                    .position(|&x| x == '\'')
                    .map(|pos| i + pos);
                let Some(close_index) = close else {
                    return Err("spaces.http.import.curlErrors.unterminatedQuote".into());
                };
                token.push_str(&slice(i, close_index));
                i = close_index + 1;
                continue;
            }

            if c == '$' && at(i + 1) == Some('\'') {
                has_token = true;
                i += 2;
                let mut closed = false;
                while i < len {
                    let inner = chars[i];
                    if inner == '\'' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if inner == '\\' {
                        let (value, next_index) = decode_ansi_c_escape(&chars, i + 1);
                        token.push_str(&value);
                        i = next_index;
                    } else {
                        token.push(inner);
                        i += 1;
                    }
                }
                if !closed {
                    return Err("spaces.http.import.curlErrors.unterminatedQuote".into());
                }
                continue;
            }

            if c == '"' {
                has_token = true;
                i += 1;
                let mut closed = false;
                while i < len {
                    let inner = chars[i];
                    if inner == '"' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if inner == '\\' {
                        match at(i + 1) {
                            Some('\n') => i += 2,
                            Some(next @ ('"' | '\\' | '$' | '`')) => {
                                token.push(next);
                                i += 2;
                            }
                            Some(next) => {
                                token.push('\\');
                                token.push(next);
                                i += 2;
                            }
                            None => i += 1,
                        }
                    } else {
                        token.push(inner);
                        i += 1;
                    }
                }
                if !closed {
                    return Err("spaces.http.import.curlErrors.unterminatedQuote".into());
                }
                continue;
            }

            has_token = true;
            token.push(c);
            i += 1;
        }

        if has_token {
            if current_tokens.is_empty()
                && let Some(title) = pending_title.take()
            {
                current_title = Some(title);
            }
            current_tokens.push(token);
        }
    }

    flush_command!();
    Ok(commands)
}

fn is_curl_binary_token(token: &str) -> bool {
    let base = token
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    base == "curl" || base == "curl.exe"
}

fn decode_form_part(value: &str) -> String {
    percent_decode_form(value)
}

fn percent_decode_form(input: &str) -> String {
    // decodeURIComponent with `+` as space; invalid sequences pass through verbatim
    let input = input.replace('+', " ");
    let bytes = input.as_bytes();
    let mut output: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut valid = true;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 < bytes.len()
                && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
                && let Ok(value) = u8::from_str_radix(hex, 16)
            {
                output.push(value);
                index += 3;
                continue;
            }
            valid = false;
            break;
        }
        output.push(bytes[index]);
        index += 1;
    }
    if !valid {
        return input;
    }
    match String::from_utf8(output) {
        Ok(decoded) => decoded,
        Err(_) => input,
    }
}

fn parse_form_key_value(raw: &str, decode_values: bool) -> Vec<(String, String)> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split('&')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            let (key, value) = match segment.find('=') {
                Some(eq) => (&segment[..eq], &segment[eq + 1..]),
                None => (segment, ""),
            };
            if decode_values {
                (decode_form_part(key), decode_form_part(value))
            } else {
                (key.to_string(), value.to_string())
            }
        })
        .collect()
}

fn parse_urlencode_entry(
    raw: &str,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> Option<(String, String)> {
    let eq_index = raw.find('=');
    let at_index = raw.find('@');
    if let Some(at) = at_index
        && (eq_index.is_none() || at < eq_index.unwrap_or(usize::MAX))
    {
        add_warning(
            warnings,
            source,
            "File input in --data-urlencode is not supported and was skipped",
        );
        return None;
    }
    match eq_index {
        None => Some((raw.to_string(), String::new())),
        Some(eq) => Some((raw[..eq].to_string(), raw[eq + 1..].to_string())),
    }
}

fn parse_header_string(
    raw: &str,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> Option<HttpKeyValue> {
    if let Some(colon) = raw.find(':')
        && colon > 0
    {
        return Some(HttpKeyValue {
            key: raw[..colon].trim().to_string(),
            value: raw[colon + 1..].trim_start().to_string(),
            ..HttpKeyValue::default()
        });
    }
    let trimmed = raw.trim();
    if trimmed.ends_with(';') && trimmed.len() > 1 {
        return Some(HttpKeyValue {
            key: trimmed[..trimmed.len() - 1].trim().to_string(),
            value: String::new(),
            ..HttpKeyValue::default()
        });
    }
    add_warning(warnings, source, &format!("Invalid header \"{raw}\" skipped"));
    None
}

struct FormArgument {
    allow_file_prefix: bool,
    value: String,
}

fn parse_multipart_field(
    entry: &FormArgument,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> Option<HttpFormDataEntry> {
    let eq_index = entry.value.find('=')?;
    if eq_index == 0 {
        add_warning(
            warnings,
            source,
            &format!("Invalid form field \"{}\" skipped", entry.value),
        );
        return None;
    }
    let key = entry.value[..eq_index].trim().to_string();
    let raw_value = &entry.value[eq_index + 1..];

    if entry.allow_file_prefix && raw_value.starts_with('@') {
        let rest = &raw_value[1..];
        let mut file_path = rest.to_string();
        let mut has_attributes = false;

        if rest.starts_with('"') {
            let chars: Vec<char> = rest.chars().collect();
            let mut parsed_path = String::new();
            let mut closed = false;
            let mut idx = 1;
            while idx < chars.len() {
                let ch = chars[idx];
                if ch == '"' {
                    closed = true;
                    idx += 1;
                    break;
                }
                if ch == '\\' && idx + 1 < chars.len() {
                    parsed_path.push(chars[idx + 1]);
                    idx += 2;
                } else {
                    parsed_path.push(ch);
                    idx += 1;
                }
            }
            if closed {
                file_path = parsed_path;
                let remainder: String = chars[idx..].iter().collect();
                has_attributes = remainder.trim().starts_with(';');
            }
        } else if let Some(semi) = rest.find(';') {
            file_path = rest[..semi].to_string();
            has_attributes = true;
        }

        if has_attributes {
            add_warning(
                warnings,
                source,
                &format!("Multipart attributes on field \"{key}\" were omitted"),
            );
        }
        return Some(HttpFormDataEntry {
            key,
            value: file_path,
            kind: Some("file".into()),
            ..HttpFormDataEntry::default()
        });
    }

    if entry.allow_file_prefix && raw_value.starts_with('<') {
        add_warning(
            warnings,
            source,
            &format!("File content field \"{key}=<...\" kept as text; reselect file if needed"),
        );
    }
    Some(HttpFormDataEntry {
        key,
        value: raw_value.to_string(),
        kind: Some("text".into()),
        ..HttpFormDataEntry::default()
    })
}

fn looks_like_form_urlencoded_payload(body: &str) -> bool {
    if body.is_empty() || body.contains('\n') || body.contains('\r') {
        return false;
    }
    let trimmed = body.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('<') {
        return false;
    }
    let segments: Vec<&str> = body.split('&').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return false;
    }
    segments.iter().all(|segment| {
        match segment.find('=') {
            Some(eq) if eq > 0 => !segment[..eq].chars().any(char::is_whitespace),
            _ => false,
        }
    })
}

fn looks_like_json_payload(body: &str) -> bool {
    let trimmed = body.trim();
    let wrapped = (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'));
    wrapped && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
}

struct DataArgument {
    is_file_candidate: bool,
    is_json: bool,
    kind: DataKind,
    value: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DataKind {
    Raw,
    Urlencode,
}

fn encode_uri_component(input: &str) -> String {
    input
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*'
            | b'\'' | b'(' | b')' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn resolve_body_from_data(
    data_args: &[DataArgument],
    headers: &[HttpKeyValue],
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> (String, Option<String>, Vec<HttpFormDataEntry>) {
    if data_args.is_empty() {
        return ("none".into(), None, Vec::new());
    }

    if data_args.len() == 1
        && data_args[0].is_file_candidate
        && data_args[0].value.starts_with('@')
        && data_args[0].value.len() > 1
    {
        add_warning(
            warnings,
            source,
            "Local file body path imported as binary; verify path before sending",
        );
        return (
            "binary".into(),
            Some(data_args[0].value[1..].to_string()),
            Vec::new(),
        );
    }

    if data_args.len() > 1
        && data_args
            .iter()
            .any(|item| item.is_file_candidate && item.value.starts_with('@') && item.value.len() > 1)
    {
        add_warning(
            warnings,
            source,
            "Local file body path in multi-part data was kept as literal text",
        );
    }

    let content_type_header = headers
        .iter()
        .find(|h| h.enabled != Some(false) && h.key.eq_ignore_ascii_case("content-type"))
        .map(|h| {
            h.value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_lowercase()
        });

    let build_form_entries = |warnings: &mut Vec<CurlImportWarning>| -> Vec<HttpFormDataEntry> {
        let mut entries = Vec::new();
        for item in data_args {
            if item.kind == DataKind::Urlencode {
                let Some((key, value)) = parse_urlencode_entry(&item.value, source, warnings)
                else {
                    continue;
                };
                if key.trim().is_empty() {
                    add_warning(warnings, source, "Skipped entry with empty key");
                    continue;
                }
                entries.push(HttpFormDataEntry {
                    key,
                    value,
                    kind: Some("text".into()),
                    ..HttpFormDataEntry::default()
                });
            } else {
                for (key, value) in parse_form_key_value(&item.value, true) {
                    if key.trim().is_empty() {
                        add_warning(warnings, source, "Skipped entry with empty key");
                        continue;
                    }
                    entries.push(HttpFormDataEntry {
                        key,
                        value,
                        kind: Some("text".into()),
                        ..HttpFormDataEntry::default()
                    });
                }
            }
        }
        entries
    };

    let build_joined_body = |warnings: &mut Vec<CurlImportWarning>| -> String {
        data_args
            .iter()
            .map(|item| {
                if item.kind == DataKind::Urlencode {
                    match parse_urlencode_entry(&item.value, source, warnings) {
                        Some((key, value)) => {
                            if key.is_empty() {
                                encode_uri_component(&value)
                            } else {
                                format!(
                                    "{}={}",
                                    encode_uri_component(&key),
                                    encode_uri_component(&value)
                                )
                            }
                        }
                        None => String::new(),
                    }
                } else {
                    item.value.clone()
                }
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("&")
    };

    if data_args.iter().any(|item| item.is_json) {
        return ("json".into(), Some(build_joined_body(warnings)), Vec::new());
    }

    if let Some(content_type) = content_type_header {
        if content_type == "application/json" || content_type.ends_with("+json") {
            return ("json".into(), Some(build_joined_body(warnings)), Vec::new());
        }
        if content_type == "application/x-www-form-urlencoded" {
            return (
                "form-urlencoded".into(),
                None,
                build_form_entries(warnings),
            );
        }
        if content_type.starts_with("text/")
            || content_type.contains("xml")
            || content_type.contains("javascript")
            || content_type.contains("yaml")
        {
            return ("text".into(), Some(build_joined_body(warnings)), Vec::new());
        }
    }

    if data_args.iter().all(|item| item.kind == DataKind::Urlencode) {
        return (
            "form-urlencoded".into(),
            None,
            build_form_entries(warnings),
        );
    }

    let joined = build_joined_body(warnings);
    if looks_like_json_payload(&joined) {
        return ("json".into(), Some(joined), Vec::new());
    }
    if looks_like_form_urlencoded_payload(&joined) {
        return (
            "form-urlencoded".into(),
            None,
            build_form_entries(warnings),
        );
    }
    ("text".into(), Some(joined), Vec::new())
}

fn normalize_import_name(value: &str, fallback: &str) -> String {
    const INVALID: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let mut name: String = value
        .trim()
        .chars()
        .map(|ch| if INVALID.contains(&ch) || (ch as u32) <= 0x1F { '-' } else { ch })
        .collect();
    name = name
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string();
    if name.is_empty() || name == "." || name == ".." {
        name = fallback.to_string();
    }
    let lower = name.to_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    if matches!(
        stem,
        "con" | "prn" | "aux" | "nul" | "com1" | "com2" | "com3" | "com4" | "com5" | "com6"
            | "com7" | "com8" | "com9" | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6"
            | "lpt7" | "lpt8" | "lpt9"
    ) {
        name = format!("{name} item");
    }
    name
}

fn normalize_http_method(
    value: &str,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> Option<String> {
    let method = value.to_uppercase();
    if matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        return Some(method);
    }
    add_warning(
        warnings,
        source,
        &format!("Unsupported HTTP method \"{method}\" skipped"),
    );
    None
}

fn split_url_and_query(raw_url: &str) -> (String, Vec<HttpKeyValue>) {
    let without_fragment = match raw_url.find('#') {
        Some(hash) => &raw_url[..hash],
        None => raw_url,
    };
    let Some(query_index) = without_fragment.find('?') else {
        return (without_fragment.to_string(), Vec::new());
    };
    let url = without_fragment[..query_index].to_string();
    let query = without_fragment[query_index + 1..]
        .split('&')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let (key, value) = match entry.find('=') {
                Some(eq) => (&entry[..eq], &entry[eq + 1..]),
                None => (entry, ""),
            };
            HttpKeyValue {
                key: percent_decode_form(key),
                value: percent_decode_form(value),
                ..HttpKeyValue::default()
            }
        })
        .collect();
    (url, query)
}

fn normalize_entries(
    entries: Vec<HttpKeyValue>,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> Vec<HttpKeyValue> {
    let mut result = Vec::new();
    for mut entry in entries {
        entry.key = entry.key.trim().to_string();
        if entry.key.is_empty() {
            if !entry.value.is_empty() {
                add_warning(warnings, source, "Skipped entry with empty key");
            }
            continue;
        }
        result.push(entry);
    }
    result
}

fn resolve_auth_conflict(
    headers: &[HttpKeyValue],
    auth: HttpAuth,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> HttpAuth {
    if auth.kind == "none" || auth.kind == "apikey" {
        return auth;
    }
    let has_authorization = headers
        .iter()
        .any(|h| h.enabled != Some(false) && h.key.eq_ignore_ascii_case("authorization"));
    if !has_authorization {
        return auth;
    }
    add_warning(
        warnings,
        source,
        "Authorization header kept; imported auth helper skipped",
    );
    HttpAuth::default()
}

pub fn add_warning(warnings: &mut Vec<CurlImportWarning>, source: &str, message: &str) {
    if warnings.len() >= 200 {
        if !warnings
            .iter()
            .any(|w| w.message == "Additional warnings omitted")
        {
            warnings.push(CurlImportWarning {
                source: source.into(),
                message: "Additional warnings omitted".into(),
            });
        }
        return;
    }
    warnings.push(CurlImportWarning {
        source: source.into(),
        message: message.into(),
    });
}

fn url_host_path(url: &str) -> Option<(String, String)> {
    let input = if url.contains("://") {
        url.to_string()
    } else {
        format!("http://{url}")
    };
    let after_scheme = input.split("://").nth(1)?;
    let host_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let host = &after_scheme[..host_end];
    if host.is_empty() {
        return None;
    }
    let path = if host_end < after_scheme.len() && after_scheme[host_end..].starts_with('/') {
        let rest = &after_scheme[host_end..];
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        rest[..end].trim_matches('/').to_string()
    } else {
        String::new()
    };
    Some((host.to_string(), path))
}

fn derive_request_name(method: &str, url: &str, title_hint: Option<&str>) -> String {
    if let Some(title) = title_hint {
        return normalize_import_name(title, "Imported request");
    }
    match url_host_path(url) {
        Some((host, path)) => {
            let suffix = if path.is_empty() {
                host
            } else {
                format!("{host} {path}")
            };
            normalize_import_name(&format!("{method} {suffix}"), &format!("{method} request"))
        }
        None => normalize_import_name(&format!("{method} {url}"), &format!("{method} request")),
    }
}

#[must_use]
pub fn derive_collection_name(requests: &[CurlImportRequest]) -> String {
    let mut hosts = std::collections::BTreeSet::new();
    for request in requests {
        if let Some((host, _)) = url_host_path(&request.url) {
            hosts.insert(host);
        }
    }
    if hosts.len() == 1 {
        let host = hosts.iter().next().unwrap_or(&String::new()).clone();
        return normalize_import_name(&format!("cURL ({host})"), "cURL Import");
    }
    "cURL Import".into()
}

struct ParseOutcome {
    error_key: Option<&'static str>,
    request: Option<CurlImportRequest>,
}

fn parse_single_curl_command(
    cmd: &TokenizedCommand,
    source: &str,
    warnings: &mut Vec<CurlImportWarning>,
) -> ParseOutcome {
    let tokens = &cmd.tokens;
    if tokens.is_empty() || !is_curl_binary_token(&tokens[0]) {
        return ParseOutcome {
            error_key: Some("spaces.http.import.curlErrors.notCurl"),
            request: None,
        };
    }

    let mut explicit_method: Option<String> = None;
    let mut use_get = false;
    let mut use_head = false;
    let mut raw_url: Option<String> = None;
    let mut auth = HttpAuth::default();
    let mut headers: Vec<(HttpKeyValue, bool)> = Vec::new(); // (header, is_default)
    let mut data_args: Vec<DataArgument> = Vec::new();
    let mut form_args: Vec<FormArgument> = Vec::new();
    let mut positional_only = false;

    macro_rules! set_default_header {
        ($key:expr, $value:expr, $replace:expr) => {{
            let key = $key;
            let lower = key.to_lowercase();
            let existing = headers
                .iter()
                .position(|(h, is_default)| *is_default && h.key.to_lowercase() == lower);
            if let Some(index) = existing {
                if $replace {
                    headers[index] = (
                        HttpKeyValue {
                            key: key.into(),
                            value: $value.clone(),
                            ..HttpKeyValue::default()
                        },
                        true,
                    );
                }
            } else {
                headers.push((
                    HttpKeyValue {
                        key: key.into(),
                        value: $value.clone(),
                        ..HttpKeyValue::default()
                    },
                    true,
                ));
            }
        }};
    }

    // consumes a flag value: inline (--flag=value) or the next token; returns
    // (value, extra_tokens_consumed)
    macro_rules! consume_arg {
        ($inline:expr, $index:expr, $flag:expr) => {{
            if let Some(inline) = $inline {
                (Some(inline.to_string()), 0usize)
            } else if $index + 1 < tokens.len() {
                (Some(tokens[$index + 1].clone()), 1usize)
            } else {
                add_warning(warnings, source, &format!("Flag \"{}\" missing value", $flag));
                (None, 0usize)
            }
        }};
    }

    macro_rules! handle_flag_with_value {
        ($flag:expr, $inline:expr, $index:expr) => {{
            let (value, consumed) = consume_arg!($inline, $index, $flag);
            if let Some(value) = value {
                match $flag {
                    "-X" | "--request" => explicit_method = Some(value),
                    "--url" => {
                        if raw_url.is_none() {
                            raw_url = Some(value);
                        } else {
                            add_warning(
                                warnings,
                                source,
                                &format!("Additional URL \"{value}\" ignored"),
                            );
                        }
                    }
                    "-H" | "--header" => {
                        if let Some(parsed) = parse_header_string(&value, source, warnings) {
                            headers.push((parsed, false));
                        }
                    }
                    "-A" | "--user-agent" => set_default_header!("User-Agent", value, true),
                    "-e" | "--referer" => set_default_header!("Referer", value, true),
                    "-b" | "--cookie" => {
                        if value.contains('=') {
                            headers.push((
                                HttpKeyValue {
                                    key: "Cookie".into(),
                                    value,
                                    ..HttpKeyValue::default()
                                },
                                false,
                            ));
                        } else {
                            add_warning(
                                warnings,
                                source,
                                &format!(
                                    "Cookie file \"{value}\" skipped; pass inline key=value cookies instead"
                                ),
                            );
                        }
                    }
                    "-u" | "--user" => {
                        auth = match value.find(':') {
                            None => HttpAuth {
                                kind: "basic".into(),
                                username: Some(value),
                                password: Some(String::new()),
                                ..HttpAuth::default()
                            },
                            Some(colon) => HttpAuth {
                                kind: "basic".into(),
                                username: Some(value[..colon].to_string()),
                                password: Some(value[colon + 1..].to_string()),
                                ..HttpAuth::default()
                            },
                        };
                    }
                    "--oauth2-bearer" => {
                        auth = HttpAuth {
                            kind: "bearer".into(),
                            token: Some(value),
                            ..HttpAuth::default()
                        };
                    }
                    "-d" | "--data" | "--data-ascii" | "--data-binary" => {
                        data_args.push(DataArgument {
                            is_file_candidate: true,
                            is_json: false,
                            kind: DataKind::Raw,
                            value,
                        });
                    }
                    "--data-raw" => {
                        data_args.push(DataArgument {
                            is_file_candidate: false,
                            is_json: false,
                            kind: DataKind::Raw,
                            value,
                        });
                    }
                    "--data-urlencode" => {
                        data_args.push(DataArgument {
                            is_file_candidate: false,
                            is_json: false,
                            kind: DataKind::Urlencode,
                            value,
                        });
                    }
                    "--json" => {
                        data_args.push(DataArgument {
                            is_file_candidate: true,
                            is_json: true,
                            kind: DataKind::Raw,
                            value,
                        });
                        set_default_header!("Accept", "application/json".to_string(), false);
                    }
                    "-F" | "--form" => {
                        form_args.push(FormArgument {
                            allow_file_prefix: true,
                            value,
                        });
                    }
                    "--form-string" => {
                        form_args.push(FormArgument {
                            allow_file_prefix: false,
                            value,
                        });
                    }
                    flag if WARNED_VALUED_FLAGS.contains(&flag) => {
                        add_warning(
                            warnings,
                            source,
                            &format!("Flag \"{flag}\" is not supported and was skipped"),
                        );
                    }
                    _ => {}
                }
            }
            consumed
        }};
    }

    let mut i = 1;
    while i < tokens.len() {
        let token = tokens[i].clone();

        if positional_only {
            if raw_url.is_none() {
                raw_url = Some(token);
            } else {
                add_warning(warnings, source, &format!("Additional URL \"{token}\" ignored"));
            }
            i += 1;
            continue;
        }

        if token == "--" {
            positional_only = true;
            i += 1;
            continue;
        }

        if !token.starts_with('-') || token == "-" {
            if raw_url.is_none() {
                raw_url = Some(token);
            } else {
                add_warning(warnings, source, &format!("Additional URL \"{token}\" ignored"));
            }
            i += 1;
            continue;
        }

        if token.starts_with("--") {
            let eq_index = token.find('=');
            let flag = match eq_index {
                Some(eq) => token[..eq].to_string(),
                None => token.clone(),
            };
            let inline_value = eq_index.map(|eq| token[eq + 1..].to_string());

            if flag == "--get" {
                use_get = true;
            } else if flag == "--head" {
                use_head = true;
            } else if SILENT_BOOLEAN_FLAGS.contains(&flag.as_str()) {
                // ignored benign curl flag
            } else if WARNED_BOOLEAN_FLAGS.contains(&flag.as_str()) {
                add_warning(
                    warnings,
                    source,
                    &format!("Flag \"{flag}\" is not supported and was skipped"),
                );
            } else if matches!(
                flag.as_str(),
                "--request"
                    | "--url"
                    | "--header"
                    | "--user-agent"
                    | "--referer"
                    | "--cookie"
                    | "--user"
                    | "--oauth2-bearer"
                    | "--data"
                    | "--data-ascii"
                    | "--data-raw"
                    | "--data-binary"
                    | "--data-urlencode"
                    | "--json"
                    | "--form"
                    | "--form-string"
            ) || WARNED_VALUED_FLAGS.contains(&flag.as_str())
            {
                i += handle_flag_with_value!(flag.as_str(), inline_value.as_deref(), i);
            } else {
                add_warning(warnings, source, &format!("Unsupported flag \"{flag}\" ignored"));
            }
            i += 1;
            continue;
        }

        // short flags: -XPOST, -X POST, or combined booleans like -sSL
        let token_chars: Vec<char> = token.chars().collect();
        let mut char_index = 1;
        while char_index < token_chars.len() {
            let ch = token_chars[char_index];
            let flag = format!("-{ch}");

            if SHORT_VALUED_FLAGS.contains(&ch) {
                let inline_value: Option<String> = if char_index + 1 < token_chars.len() {
                    Some(token_chars[char_index + 1..].iter().collect())
                } else {
                    None
                };
                i += handle_flag_with_value!(flag.as_str(), inline_value.as_deref(), i);
                break;
            }

            if ch == 'G' {
                use_get = true;
            } else if ch == 'I' {
                use_head = true;
            } else if SILENT_BOOLEAN_FLAGS.contains(&flag.as_str()) {
                // ignored benign short flag
            } else if WARNED_BOOLEAN_FLAGS.contains(&flag.as_str()) {
                add_warning(
                    warnings,
                    source,
                    &format!("Flag \"{flag}\" is not supported and was skipped"),
                );
            } else {
                add_warning(warnings, source, &format!("Unsupported flag \"{flag}\" ignored"));
            }
            char_index += 1;
        }
        i += 1;
    }

    let Some(raw_url) = raw_url else {
        return ParseOutcome {
            error_key: Some("spaces.http.import.curlErrors.missingUrl"),
            request: None,
        };
    };

    let has_body_input = !data_args.is_empty() || !form_args.is_empty();
    let resolved_method_raw = if let Some(method) = &explicit_method {
        method.clone()
    } else if use_head {
        "HEAD".into()
    } else if use_get {
        "GET".into()
    } else if has_body_input {
        "POST".into()
    } else {
        "GET".into()
    };

    let Some(method) = normalize_http_method(&resolved_method_raw, source, warnings) else {
        return ParseOutcome {
            error_key: Some("spaces.http.import.curlErrors.unsupportedMethod"),
            request: None,
        };
    };

    // default headers drop when an explicit header of the same key exists
    let explicit_keys: std::collections::BTreeSet<String> = headers
        .iter()
        .filter(|(_, is_default)| !*is_default)
        .map(|(h, _)| h.key.to_lowercase())
        .collect();
    let resolved_headers: Vec<HttpKeyValue> = headers
        .into_iter()
        .filter(|(h, is_default)| !*is_default || !explicit_keys.contains(&h.key.to_lowercase()))
        .map(|(h, _)| h)
        .collect();
    let normalized_headers = normalize_entries(resolved_headers, source, warnings);
    let resolved_auth = resolve_auth_conflict(&normalized_headers, auth, source, warnings);
    let (url, mut query_entries) = split_url_and_query(&raw_url);

    let mut body_type = "none".to_string();
    let mut body: Option<String> = None;
    let mut form_data: Vec<HttpFormDataEntry> = Vec::new();

    if use_get && !data_args.is_empty() {
        for item in &data_args {
            if item.kind == DataKind::Urlencode {
                if let Some((key, value)) = parse_urlencode_entry(&item.value, source, warnings) {
                    query_entries.push(HttpKeyValue {
                        key,
                        value,
                        ..HttpKeyValue::default()
                    });
                }
            } else {
                for (key, value) in parse_form_key_value(&item.value, true) {
                    query_entries.push(HttpKeyValue {
                        key,
                        value,
                        ..HttpKeyValue::default()
                    });
                }
            }
        }
        if !form_args.is_empty() {
            add_warning(warnings, source, "Multipart form fields skipped with --get");
        }
    } else if !form_args.is_empty() {
        if !data_args.is_empty() {
            add_warning(
                warnings,
                source,
                "Both -d/--data and -F/--form provided; multipart form kept",
            );
        }
        form_data = form_args
            .iter()
            .filter_map(|entry| parse_multipart_field(entry, source, warnings))
            .collect();
        body_type = "multipart".into();
    } else if !data_args.is_empty() {
        let (resolved_type, resolved_body, resolved_form) =
            resolve_body_from_data(&data_args, &normalized_headers, source, warnings);
        body_type = resolved_type;
        body = resolved_body;
        form_data = resolved_form;
    }

    ParseOutcome {
        error_key: None,
        request: Some(CurlImportRequest {
            name: derive_request_name(&method, &url, cmd.title_hint.as_deref()),
            method,
            url,
            headers: normalized_headers,
            query: normalize_entries(query_entries, source, warnings),
            body_type,
            body,
            form_data,
            auth: resolved_auth,
        }),
    }
}

/// Upstream `parseCurlCommandList`: tokenize, filter to cURL statements, parse each.
///
/// # Errors
/// Returns upstream's exact error keys for empty/non-curl/unparseable input.
pub fn parse_curl_command_list(input: &str, source: &str) -> Result<CurlParseResult, String> {
    if input.len() > CURL_IMPORT_FILE_LIMIT {
        return Err("spaces.http.import.runtimeWarnings.fileLimit".into());
    }
    if input.trim().is_empty() {
        return Err("spaces.http.import.curlErrors.empty".into());
    }
    let commands = tokenize_curl_input(input)?;
    if commands.is_empty() {
        return Err("spaces.http.import.curlErrors.empty".into());
    }
    let curl_commands: Vec<&TokenizedCommand> = commands
        .iter()
        .filter(|cmd| !cmd.tokens.is_empty() && is_curl_binary_token(&cmd.tokens[0]))
        .collect();
    if curl_commands.is_empty() {
        return Err("spaces.http.import.curlErrors.notCurl".into());
    }

    let mut warnings = Vec::new();
    let mut requests = Vec::new();
    let mut first_error_key: Option<&'static str> = None;

    if commands.len() != curl_commands.len() {
        add_warning(&mut warnings, source, "Non-cURL statements in input were skipped");
    }

    for cmd in &curl_commands {
        if requests.len() >= CURL_IMPORT_COUNT_LIMIT {
            return Err("spaces.http.import.runtimeWarnings.fileLimit".into());
        }
        let outcome = parse_single_curl_command(cmd, source, &mut warnings);
        if let Some(request) = outcome.request {
            requests.push(request);
        } else if let Some(error_key) = outcome.error_key {
            if first_error_key.is_none() {
                first_error_key = Some(error_key);
            }
            if curl_commands.len() > 1
                && error_key != "spaces.http.import.curlErrors.unsupportedMethod"
            {
                add_warning(&mut warnings, source, error_key);
            }
        }
    }

    if requests.is_empty() {
        return Err(first_error_key
            .unwrap_or("spaces.http.import.curlErrors.missingUrl")
            .into());
    }
    Ok(CurlParseResult { requests, warnings })
}
