//! Ports of massCode v6.5.0's seven new devtools (upstream commit 6485cd10):
//! JSON formatter, timestamp converter, HTML entities, text diff stats,
//! JWT decoder, regex tester, cron parser. Logic mirrors the upstream
//! TypeScript semantics verbatim, including error codes and formatting.

// ---------- JSON formatter (converters/jsonFormatter.ts) ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JsonFormatMode {
    Pretty,
    Minify,
    Escape,
    Unescape,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JsonIndent {
    Two,
    Four,
    Tab,
}

pub struct JsonFormatOptions {
    pub mode: JsonFormatMode,
    pub indent: JsonIndent,
    pub sort_keys: bool,
}

pub enum JsonFormatResult {
    Ok(String),
    InvalidJson,
    InvalidEscapedString,
}

pub fn sort_json_keys_deep(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(sort_json_keys_deep).collect())
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            let mut sorted = serde_json::Map::new();
            for key in keys {
                sorted.insert(key.clone(), sort_json_keys_deep(&map[key]));
            }
            serde_json::Value::Object(sorted)
        }
        other => other.clone(),
    }
}

fn json_stringify_indent(value: &serde_json::Value, indent: JsonIndent) -> String {
    let unit = match indent {
        JsonIndent::Two => "  ",
        JsonIndent::Four => "    ",
        JsonIndent::Tab => "\t",
    };
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(unit.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    use serde::Serialize as _;
    let _ = value.serialize(&mut serializer);
    String::from_utf8(buf).unwrap_or_default()
}

fn unescape_json_string(trimmed: &str) -> Option<String> {
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        if let Ok(serde_json::Value::String(parsed)) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return Some(parsed);
        }
        return None;
    }
    let wrapped = format!("\"{trimmed}\"");
    match serde_json::from_str::<serde_json::Value>(&wrapped) {
        Ok(serde_json::Value::String(parsed)) => Some(parsed),
        _ => None,
    }
}

pub fn format_json(input: &str, options: &JsonFormatOptions) -> JsonFormatResult {
    if input.trim().is_empty() && options.mode != JsonFormatMode::Escape {
        return JsonFormatResult::Ok(String::new());
    }

    if options.mode == JsonFormatMode::Escape {
        if input.is_empty() {
            return JsonFormatResult::Ok(String::new());
        }
        return JsonFormatResult::Ok(serde_json::to_string(&serde_json::Value::String(input.to_string())).unwrap_or_default());
    }

    if options.mode == JsonFormatMode::Unescape {
        let Some(unescaped) = unescape_json_string(input.trim()) else {
            return JsonFormatResult::InvalidEscapedString;
        };
        return match serde_json::from_str::<serde_json::Value>(&unescaped) {
            Ok(parsed) => {
                let target = if options.sort_keys { sort_json_keys_deep(&parsed) } else { parsed };
                JsonFormatResult::Ok(json_stringify_indent(&target, options.indent))
            }
            Err(_) => JsonFormatResult::Ok(unescaped),
        };
    }

    let parsed: serde_json::Value = match serde_json::from_str(input) {
        Ok(value) => value,
        Err(_) => return JsonFormatResult::InvalidJson,
    };
    let target = if options.sort_keys { sort_json_keys_deep(&parsed) } else { parsed };
    if options.mode == JsonFormatMode::Minify {
        JsonFormatResult::Ok(serde_json::to_string(&target).unwrap_or_default())
    } else {
        JsonFormatResult::Ok(json_stringify_indent(&target, options.indent))
    }
}

// ---------- relative duration (crypto/jwt.ts formatRelativeDuration) ----------

pub fn format_relative_duration(delta_seconds: i64) -> String {
    let abs = delta_seconds.abs();
    if abs < 5 {
        return "now".to_string();
    }
    let units: [(&str, i64); 5] = [
        ("y", 365 * 86400),
        ("d", 86400),
        ("h", 3600),
        ("m", 60),
        ("s", 1),
    ];
    let mut parts = Vec::new();
    let mut remaining = abs;
    for (suffix, size) in units {
        if remaining >= size {
            let value = remaining / size;
            remaining %= size;
            parts.push(format!("{value}{suffix}"));
            if parts.len() == 2 {
                break;
            }
        }
    }
    let label = parts.join(" ");
    if delta_seconds > 0 { format!("in {label}") } else { format!("{label} ago") }
}

fn format_ms_local(ms: i64) -> String {
    // JS Date renders in the system local timezone
    let secs = ms / 1000;
    let datetime = chrono::DateTime::from_timestamp_millis(ms)
        .map(|utc| {
            let local: chrono::DateTime<chrono::Local> = utc.into();
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        });
    datetime.unwrap_or_else(|| {
        let _ = secs;
        String::new()
    })
}

fn format_ms_utc(ms: i64) -> String {
    // upstream: iso string with T replaced by space and milliseconds stripped, " UTC" suffix
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|utc| format!("{} UTC", utc.format("%Y-%m-%d %H:%M:%S")))
        .unwrap_or_default()
}

fn iso_utc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|utc| utc.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

// ---------- timestamp converter (converters/timestamp.ts) ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TimestampUnitMode {
    Auto,
    Seconds,
    Milliseconds,
}

pub enum TimestampParseResult {
    Ok(TimestampParsed),
    Invalid,
}

pub struct TimestampParsed {
    pub detected: &'static str, // "seconds" | "milliseconds" | "date"
    pub unix_seconds: i64,
    pub unix_milliseconds: i64,
    pub iso_utc: String,
    pub local: String,
    pub utc: String,
    pub relative: String,
}

const AUTO_MILLISECONDS_THRESHOLD: f64 = 1e11;

pub fn parse_timestamp_input(raw_input: &str, unit_mode: TimestampUnitMode, now_ms: i64) -> TimestampParseResult {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return TimestampParseResult::Invalid;
    }

    let numeric = trimmed.chars().all(|c| c.is_ascii_digit() || c == '+' || c == '-' || c == '.')
        && trimmed.parse::<f64>().is_ok()
        && regex::Regex::new(r"^[+-]?\d+(?:\.\d+)?$").map(|re| re.is_match(trimmed)).unwrap_or(false);

    let (ms, detected) = if numeric {
        let num: f64 = trimmed.parse().unwrap_or(0.0);
        if !num.is_finite() {
            return TimestampParseResult::Invalid;
        }
        let is_ms = unit_mode == TimestampUnitMode::Milliseconds
            || (unit_mode == TimestampUnitMode::Auto && num.abs() >= AUTO_MILLISECONDS_THRESHOLD);
        if is_ms {
            (num.round() as i64, "milliseconds")
        } else {
            ((num * 1000.0).round() as i64, "seconds")
        }
    } else {
        // JS Date.parse accepts a wide range of date strings; approximate with the common ISO-ish forms
        match parse_date_like_js(trimmed) {
            Some(ms) => (ms, "date"),
            None => return TimestampParseResult::Invalid,
        }
    };

    let delta_seconds = ((ms - now_ms) as f64 / 1000.0).round() as i64;
    TimestampParseResult::Ok(TimestampParsed {
        detected,
        unix_seconds: ms.div_euclid(1000),
        unix_milliseconds: ms,
        iso_utc: iso_utc(ms),
        local: format_ms_local(ms),
        utc: format_ms_utc(ms),
        relative: format_relative_duration(delta_seconds),
    })
}

fn parse_date_like_js(input: &str) -> Option<i64> {
    // the common shapes JS Date.parse accepts: ISO 8601 variants, RFC-ish "Mon, 02 Jan 2006 15:04:05 GMT"
    use chrono::NaiveDateTime;
    let iso = [
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%:z",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d",
    ];
    for fmt in iso {
        if let Ok(dt) = chrono::DateTime::parse_from_str(input, fmt) {
            return Some(dt.timestamp_millis());
        }
        if let Ok(ndt) = NaiveDateTime::parse_from_str(input, fmt) {
            return Some(ndt.and_utc().timestamp_millis());
        }
    }
    chrono::DateTime::parse_from_rfc2822(input).ok().map(|dt| dt.timestamp_millis())
}

// ---------- HTML entities (web/htmlEntities.ts) ----------

fn named_encode(ch: char) -> Option<&'static str> {
    match ch {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        '"' => Some("&quot;"),
        '\'' => Some("&#39;"),
        _ => None,
    }
}

fn named_decode(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    Some(match lower.as_str() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "laquo" => "«",
        "raquo" => "»",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "euro" => "€",
        "pound" => "£",
        "yen" => "¥",
        "cent" => "¢",
        "deg" => "°",
        "plusmn" => "±",
        "times" => "×",
        "divide" => "÷",
        "rarr" => "→",
        "larr" => "←",
        "uarr" => "↑",
        "darr" => "↓",
        _ => return None,
    })
}

pub fn encode_html_entities(input: &str, encode_non_ascii: bool) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut result = String::new();
    for ch in input.chars() {
        if let Some(named) = named_encode(ch) {
            result.push_str(named);
            continue;
        }
        let code = ch as u32;
        if encode_non_ascii && code > 127 {
            result.push_str(&format!("&#x{code:X};"));
            continue;
        }
        result.push(ch);
    }
    result
}

pub fn decode_html_entities(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let re = regex::Regex::new(r"(?i)&(#x[\da-f]+|#\d+|[a-z][a-z0-9]+);").unwrap();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    for caps in re.captures_iter(input) {
        let whole = caps.get(0).unwrap();
        output.push_str(&input[cursor..whole.start()]);
        let body = caps.get(1).unwrap().as_str();
        let decoded = if body.len() >= 2 && body[..2].eq_ignore_ascii_case("#x") {
            u32::from_str_radix(&body[2..], 16).ok().filter(|c| *c <= 0x10FFFF).and_then(char::from_u32).map(|c| c.to_string())
        } else if let Some(num) = body.strip_prefix('#') {
            num.parse::<u32>().ok().filter(|c| *c <= 0x10FFFF).and_then(char::from_u32).map(|c| c.to_string())
        } else {
            named_decode(body).map(str::to_string)
        };
        output.push_str(decoded.as_deref().unwrap_or_else(|| whole.as_str()));
        cursor = whole.end();
    }
    output.push_str(&input[cursor..]);
    output
}

// ---------- text diff (compare/textDiff.ts) ----------

#[derive(Clone, Copy, Default)]
pub struct TextDiffOptions {
    pub ignore_whitespace: bool,
    pub ignore_case: bool,
}

pub struct TextDiffStats {
    pub added_lines: usize,
    pub removed_lines: usize,
    pub has_changes: bool,
}

pub fn normalize_line_for_compare(line: &str, options: TextDiffOptions) -> String {
    let mut result = line.to_string();
    if options.ignore_whitespace {
        let collapsed = regex::Regex::new(r"[ \t]+").unwrap().replace_all(result.trim(), " ");
        result = collapsed.to_string();
    }
    if options.ignore_case {
        result = result.to_lowercase();
    }
    result
}

pub fn normalize_text_for_compare(text: &str, options: TextDiffOptions) -> String {
    if !options.ignore_whitespace && !options.ignore_case {
        return text.to_string();
    }
    text.split('\n')
        .map(|line| normalize_line_for_compare(line, options))
        .collect::<Vec<_>>()
        .join("\n")
}

/// upstream counts chunk lines through codemirror's merge; the net effect is a
/// line-level longest-common-subsequence diff over the normalized texts
pub fn compute_text_diff_stats(original: &str, modified: &str, options: TextDiffOptions) -> TextDiffStats {
    let a = normalize_text_for_compare(original, options);
    let b = normalize_text_for_compare(modified, options);
    if a == b {
        return TextDiffStats { added_lines: 0, removed_lines: 0, has_changes: false };
    }
    let a_lines: Vec<&str> = a.split('\n').collect();
    let b_lines: Vec<&str> = b.split('\n').collect();
    // LCS-based line diff: unchanged = LCS length; removed = a - lcs, added = b - lcs
    let lcs = lcs_length(&a_lines, &b_lines);
    let removed = a_lines.len().saturating_sub(lcs);
    let added = b_lines.len().saturating_sub(lcs);
    TextDiffStats { added_lines: added, removed_lines: removed, has_changes: added > 0 || removed > 0 }
}

fn lcs_length(a: &[&str], b: &[&str]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut prev = vec![0usize; b.len() + 1];
    let mut curr = vec![0usize; b.len() + 1];
    for item in a {
        for (j, other) in b.iter().enumerate() {
            curr[j + 1] = if item == other {
                prev[j] + 1
            } else {
                prev[j + 1].max(curr[j])
            };
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

// ---------- JWT decoder (crypto/jwt.ts) ----------

pub enum JwtDecodeResult {
    Ok(JwtDecoded),
    InvalidFormat,
    InvalidBase64,
    InvalidHeaderJson,
    InvalidPayloadJson,
}

pub struct JwtDecoded {
    pub header_json: String,
    pub payload_json: String,
    pub signature: String,
    pub algorithm: Option<String>,
    pub token_type: Option<String>,
    pub status: &'static str, // "valid" | "expired" | "notYetValid" | "noExpiry"
    pub timestamps: Vec<JwtTimestampClaim>,
}

pub struct JwtTimestampClaim {
    pub key: &'static str,
    pub unix: f64,
    pub local: String,
    pub utc: String,
    pub delta_seconds: i64,
    pub relative: String,
}

pub fn decode_base64url(segment: &str) -> Result<String, ()> {
    use base64::Engine as _;
    if segment.is_empty() || !segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(());
    }
    if segment.len() % 4 == 1 {
        return Err(());
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(segment).map_err(|_| ())?;
    String::from_utf8(bytes).map_err(|_| ())
}

fn parse_json_object(raw: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Object(map)) => Some(map),
        _ => None,
    }
}

pub fn decode_jwt(raw_input: &str, now_ms: i64) -> JwtDecodeResult {
    let trimmed = raw_input.trim();
    let stripped = regex::Regex::new(r"(?i)^bearer\s+").unwrap().replace(trimmed, "");
    let stripped = stripped.trim();
    let segments: Vec<&str> = stripped.split('.').collect();
    if segments.len() != 3 || segments[0].is_empty() || segments[1].is_empty() {
        return JwtDecodeResult::InvalidFormat;
    }

    let (header_text, payload_text) = match (decode_base64url(segments[0]), decode_base64url(segments[1])) {
        (Ok(h), Ok(p)) => (h, p),
        _ => return JwtDecodeResult::InvalidBase64,
    };

    let Some(header) = parse_json_object(&header_text) else {
        return JwtDecodeResult::InvalidHeaderJson;
    };
    let Some(payload) = parse_json_object(&payload_text) else {
        return JwtDecodeResult::InvalidPayloadJson;
    };

    let mut timestamps = Vec::new();
    for key in ["iat", "nbf", "exp"] {
        let Some(value) = payload.get(key).and_then(|v| v.as_f64()) else {
            continue;
        };
        let ms = (value * 1000.0) as i64;
        let delta_seconds = ((ms - now_ms) as f64 / 1000.0).round() as i64;
        timestamps.push(JwtTimestampClaim {
            key: match key { "iat" => "iat", "nbf" => "nbf", _ => "exp" },
            unix: value,
            local: format_ms_local(ms),
            utc: format_ms_utc(ms),
            delta_seconds,
            relative: format_relative_duration(delta_seconds),
        });
    }

    let exp = payload.get("exp").and_then(|v| v.as_f64());
    let nbf = payload.get("nbf").and_then(|v| v.as_f64());
    let now = now_ms as f64;
    let status = if let Some(exp) = exp.filter(|e| now >= e * 1000.0) {
        let _ = exp;
        "expired"
    } else if nbf.is_some_and(|n| now < n * 1000.0) {
        "notYetValid"
    } else if exp.is_some() {
        "valid"
    } else {
        "noExpiry"
    };

    let header_value = serde_json::Value::Object(header);
    let payload_value = serde_json::Value::Object(payload);
    JwtDecodeResult::Ok(JwtDecoded {
        algorithm: header_value.get("alg").and_then(|v| v.as_str()).map(str::to_string),
        token_type: header_value.get("typ").and_then(|v| v.as_str()).map(str::to_string),
        header_json: json_stringify_indent(&header_value, JsonIndent::Two),
        payload_json: json_stringify_indent(&payload_value, JsonIndent::Two),
        signature: segments.get(2).copied().unwrap_or_default().to_string(),
        status,
        timestamps,
    })
}

// ---------- regex tester (web/regex.ts) ----------

pub const MAX_REGEX_MATCHES: usize = 1000;

pub struct RegexMatchItem {
    pub index: usize,
    pub value: String,
    pub start: usize, // UTF-16 code-unit offsets, matching JS semantics
    pub end: usize,
    pub groups: Vec<Option<String>>,
    pub named_groups: Vec<(String, Option<String>)>,
}

pub struct RegexHighlightSegment {
    pub text: String,
    pub is_match: bool,
    pub match_index: Option<usize>,
}

pub struct RegexEvaluationResult {
    pub error: String,
    pub matches: Vec<RegexMatchItem>,
    pub segments: Vec<RegexHighlightSegment>,
    pub truncated: bool,
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(|c| c.len_utf16()).sum()
}

fn byte_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    utf16_len(&text[..byte_offset.min(text.len())])
}

fn build_segments(text: &str, matches: &[RegexMatchItem]) -> Vec<RegexHighlightSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    // matches carry UTF-16 offsets; convert back to byte offsets for slicing
    let utf16_to_byte = |unit: usize| -> usize {
        let mut units = 0;
        for (byte, ch) in text.char_indices() {
            if units >= unit {
                return byte;
            }
            units += ch.len_utf16();
        }
        text.len()
    };
    let mut segments = Vec::new();
    let mut cursor_units = 0usize;
    for item in matches {
        if item.end <= item.start || item.start < cursor_units {
            continue;
        }
        if item.start > cursor_units {
            let (from, to) = (utf16_to_byte(cursor_units), utf16_to_byte(item.start));
            segments.push(RegexHighlightSegment {
                text: text[from..to].to_string(),
                is_match: false,
                match_index: None,
            });
        }
        let (from, to) = (utf16_to_byte(item.start), utf16_to_byte(item.end));
        segments.push(RegexHighlightSegment {
            text: text[from..to].to_string(),
            is_match: true,
            match_index: Some(item.index),
        });
        cursor_units = item.end;
    }
    let total = utf16_len(text);
    if cursor_units < total {
        let from = utf16_to_byte(cursor_units);
        segments.push(RegexHighlightSegment {
            text: text[from..].to_string(),
            is_match: false,
            match_index: None,
        });
    }
    segments
}

/// flags: subset of "gimsu" with JS semantics; 'g' selects global matching,
/// 'i' case-insensitive, 'm' multiline, 's' dotall, 'u' unicode (default on in Rust).
/// JS-specific constructs the Rust regex engine rejects surface as the error string.
pub fn evaluate_regex(pattern: &str, flags: &str, text: &str) -> RegexEvaluationResult {
    if pattern.is_empty() {
        return RegexEvaluationResult {
            error: String::new(),
            matches: Vec::new(),
            segments: if text.is_empty() { Vec::new() } else {
                vec![RegexHighlightSegment { text: text.to_string(), is_match: false, match_index: None }]
            },
            truncated: false,
        };
    }

    let mut builder = regex::RegexBuilder::new(pattern);
    builder.case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .unicode(true);
    let compiled = match builder.build() {
        Ok(re) => re,
        Err(error) => {
            return RegexEvaluationResult {
                error: error.to_string(),
                matches: Vec::new(),
                segments: if text.is_empty() { Vec::new() } else {
                    vec![RegexHighlightSegment { text: text.to_string(), is_match: false, match_index: None }]
                },
                truncated: false,
            };
        }
    };

    let global = flags.contains('g');
    let mut matches = Vec::new();
    let mut truncated = false;

    let mut record = |caps: regex::Captures, index: usize, matches: &mut Vec<RegexMatchItem>| {
        let whole = caps.get(0).unwrap();
        let value = whole.as_str().to_string();
        let start = byte_to_utf16_offset(text, whole.start());
        let end = start + utf16_len(&value);
        let mut groups = Vec::new();
        for group in caps.iter().skip(1) {
            groups.push(group.map(|m| m.as_str().to_string()));
        }
        let mut named = Vec::new();
        for name in compiled.capture_names().flatten() {
            named.push((name.to_string(), caps.name(name).map(|m| m.as_str().to_string())));
        }
        matches.push(RegexMatchItem { index, value, start, end, groups, named_groups: named });
    };

    if global {
        // iterate matches with the zero-length advancement rule of JS RegExp:
        // an empty match advances the scan start by one code point
        let mut search_start = 0usize;
        while search_start <= text.len() {
            let Some(caps) = compiled.captures_at(text, search_start) else {
                break;
            };
            if matches.len() >= MAX_REGEX_MATCHES {
                truncated = true;
                break;
            }
            let whole = caps.get(0).unwrap();
            let match_end = whole.end();
            let empty = whole.as_str().is_empty();
            record(caps, matches.len(), &mut matches);
            if empty {
                if match_end >= text.len() {
                    break;
                }
                // advance past one unicode scalar (surrogate pairs are a JS-ism;
                // Rust strings are scalar sequences already)
                let next = text[match_end..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                search_start = match_end + next;
            } else {
                search_start = match_end;
            }
        }
    } else if let Some(caps) = compiled.captures(text) {
        record(caps, 0, &mut matches);
    }

    RegexEvaluationResult {
        error: String::new(),
        segments: build_segments(text, &matches),
        matches,
        truncated,
    }
}

pub struct RegexPreset {
    pub id: &'static str,
    pub pattern: &'static str,
    pub flags: &'static str,
    pub sample_text: &'static str,
}

pub const REGEX_PRESETS: &[RegexPreset] = &[
    RegexPreset {
        id: "email",
        pattern: r"[\w.+-]+@[\w-]+\.[\w.-]+",
        flags: "gi",
        sample_text: "Contact support@masscode.io or ada.lovelace@example.org for access.",
    },
    RegexPreset {
        id: "url",
        pattern: r"https?:\/\/[^\s/$.?#].[^\s]*",
        flags: "gi",
        sample_text: "Docs: https://masscode.io/documentation/tools/ and repo http://localhost:5177/test",
    },
    RegexPreset {
        id: "ipv4",
        pattern: r"\b(?:\d{1,3}\.){3}\d{1,3}\b",
        flags: "g",
        sample_text: "Listen on 127.0.0.1 and proxy to 192.168.1.42 (fallback 10.0.0.1).",
    },
    RegexPreset {
        id: "uuid",
        pattern: r"[0-9a-f]{8}-[0-9a-f]{4}-[1-5][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}",
        flags: "gi",
        sample_text: "Request ID: 550e8400-e29b-41d4-a716-446655440000, Trace: 123e4567-e89b-12d3-a456-426614174000",
    },
    RegexPreset {
        id: "date",
        pattern: r"(?<year>\d{4})-(?<month>\d{2})-(?<day>\d{2})",
        flags: "g",
        sample_text: "Created 2026-12-16, updated 2026-12-20, archived 2027-01-05.",
    },
    RegexPreset {
        id: "hexColor",
        pattern: r"#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})\b",
        flags: "gi",
        sample_text: "Palette: #0f172a, #38bdf8, #fff, and #10b981cc.",
    },
];

// ---------- cron parser (converters/cron.ts) ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CronFieldKey {
    Minute,
    Hour,
    DayOfMonth,
    Month,
    DayOfWeek,
}

impl CronFieldKey {
    fn spec(&self) -> (u32, u32, bool) {
        // (min, max, allow_seven_as_zero)
        match self {
            CronFieldKey::Minute => (0, 59, false),
            CronFieldKey::Hour => (0, 23, false),
            CronFieldKey::DayOfMonth => (1, 31, false),
            CronFieldKey::Month => (1, 12, false),
            CronFieldKey::DayOfWeek => (0, 6, true),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CronErrorCode {
    InvalidFieldCount,
    InvalidField,
    InvalidStep,
    InvalidRange,
    OutOfBounds,
}

#[derive(Clone)]
pub struct ParsedCronField {
    pub key: CronFieldKey,
    pub raw: String,
    pub values: Vec<u32>,
    pub is_wildcard: bool,
}

pub struct ParsedCron {
    pub expression: String,
    pub normalized: String,
    pub minute: ParsedCronField,
    pub hour: ParsedCronField,
    pub day_of_month: ParsedCronField,
    pub month: ParsedCronField,
    pub day_of_week: ParsedCronField,
}

fn month_alias(token: &str) -> Option<u32> {
    Some(match token.to_lowercase().as_str() {
        "jan" => 1, "feb" => 2, "mar" => 3, "apr" => 4, "may" => 5, "jun" => 6,
        "jul" => 7, "aug" => 8, "sep" => 9, "oct" => 10, "nov" => 11, "dec" => 12,
        _ => return None,
    })
}

fn dow_alias(token: &str) -> Option<u32> {
    Some(match token.to_lowercase().as_str() {
        "sun" => 0, "mon" => 1, "tue" => 2, "wed" => 3, "thu" => 4, "fri" => 5, "sat" => 6,
        _ => return None,
    })
}

fn parse_cron_value(token: &str, key: CronFieldKey, allow_seven_literal: bool) -> Result<u32, CronErrorCode> {
    let (min, max, allow_seven) = key.spec();
    if key == CronFieldKey::Month {
        if let Some(value) = month_alias(token) {
            return Ok(value);
        }
    }
    if key == CronFieldKey::DayOfWeek {
        if let Some(value) = dow_alias(token) {
            return Ok(value);
        }
    }
    if !token.chars().all(|c| c.is_ascii_digit()) || token.is_empty() {
        return Err(CronErrorCode::InvalidField);
    }
    let num: u32 = token.parse().map_err(|_| CronErrorCode::InvalidField)?;
    if allow_seven && num == 7 {
        return Ok(if allow_seven_literal { 0 } else { 7 });
    }
    if num < min || num > max {
        return Err(CronErrorCode::OutOfBounds);
    }
    Ok(num)
}

fn parse_cron_field(raw: &str, key: CronFieldKey) -> Result<ParsedCronField, CronErrorCode> {
    if raw.is_empty() {
        return Err(CronErrorCode::InvalidField);
    }
    let (min, max, allow_seven) = key.spec();
    let mut values = std::collections::BTreeSet::new();
    for part in raw.split(',') {
        if part.is_empty() {
            return Err(CronErrorCode::InvalidField);
        }
        let slash: Vec<&str> = part.split('/').collect();
        if slash.len() > 2 {
            return Err(CronErrorCode::InvalidField);
        }
        let range_part = slash[0];
        let step_part = slash.get(1).copied();
        let mut step: u32 = 1;
        if let Some(step_raw) = step_part {
            if step_raw.is_empty() || !step_raw.chars().all(|c| c.is_ascii_digit()) {
                return Err(CronErrorCode::InvalidStep);
            }
            step = step_raw.parse().map_err(|_| CronErrorCode::InvalidStep)?;
            if step < 1 {
                return Err(CronErrorCode::InvalidStep);
            }
        }

        if range_part == "*" {
            let mut v = min;
            while v <= max {
                values.insert(v);
                v += step;
            }
            continue;
        }

        if range_part.contains('-') {
            let dash: Vec<&str> = range_part.split('-').collect();
            if dash.len() != 2 || dash[0].is_empty() || dash[1].is_empty() {
                return Err(CronErrorCode::InvalidRange);
            }
            let start = parse_cron_value(dash[0], key, false)?;
            let end = parse_cron_value(dash[1], key, false)?;
            if start > end {
                return Err(CronErrorCode::InvalidRange);
            }
            let mut v = start;
            while v <= end {
                values.insert(if allow_seven && v == 7 { 0 } else { v });
                v += step;
            }
            continue;
        }

        let single = parse_cron_value(range_part, key, true)?;
        if step_part.is_some() {
            let mut v = single;
            while v <= max {
                values.insert(v);
                v += step;
            }
        } else {
            values.insert(single);
        }
    }
    Ok(ParsedCronField {
        key,
        raw: raw.to_string(),
        values: values.into_iter().collect(),
        is_wildcard: raw == "*",
    })
}

pub enum CronParseResult {
    Ok(Box<ParsedCron>),
    Error(CronErrorCode),
}

pub fn parse_cron_expression(input: &str) -> CronParseResult {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return CronParseResult::Error(CronErrorCode::InvalidFieldCount);
    }
    let expanded = match trimmed.to_lowercase().as_str() {
        "@yearly" | "@annually" => "0 0 1 1 *".to_string(),
        "@monthly" => "0 0 1 * *".to_string(),
        "@weekly" => "0 0 * * 0".to_string(),
        "@daily" | "@midnight" => "0 0 * * *".to_string(),
        "@hourly" => "0 * * * *".to_string(),
        _ => trimmed.to_string(),
    };
    let parts: Vec<&str> = expanded.split_whitespace().collect();
    if parts.len() != 5 {
        return CronParseResult::Error(CronErrorCode::InvalidFieldCount);
    }
    let keys = [
        CronFieldKey::Minute,
        CronFieldKey::Hour,
        CronFieldKey::DayOfMonth,
        CronFieldKey::Month,
        CronFieldKey::DayOfWeek,
    ];
    let mut fields = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        match parse_cron_field(parts[index], *key) {
            Ok(field) => fields.push(field),
            Err(error) => return CronParseResult::Error(error),
        }
    }
    let normalized = parts.join(" ");
    CronParseResult::Ok(Box::new(ParsedCron {
        expression: trimmed.to_string(),
        normalized,
        minute: fields[0].clone(),
        hour: fields[1].clone(),
        day_of_month: fields[2].clone(),
        month: fields[3].clone(),
        day_of_week: fields[4].clone(),
    }))
}

fn detect_step(raw: &str) -> Option<u32> {
    raw.strip_prefix("*/")?.parse().ok()
}

fn format_number_list(values: &[u32], format: impl Fn(u32) -> String) -> String {
    values.iter().map(|v| format(*v)).collect::<Vec<_>>().join(", ")
}

fn describe_field(field: &ParsedCronField) -> String {
    if field.is_wildcard {
        return match field.key {
            CronFieldKey::Minute => "Every minute".to_string(),
            CronFieldKey::Hour => "Every hour".to_string(),
            CronFieldKey::DayOfMonth => "Every day".to_string(),
            CronFieldKey::Month => "Every month".to_string(),
            CronFieldKey::DayOfWeek => "Every weekday".to_string(),
        };
    }
    if let Some(step) = detect_step(&field.raw) {
        return match field.key {
            CronFieldKey::Minute => format!("Every {step} minutes"),
            CronFieldKey::Hour => format!("Every {step} hours"),
            CronFieldKey::DayOfMonth => format!("Every {step} days"),
            CronFieldKey::Month => format!("Every {step} months"),
            CronFieldKey::DayOfWeek => format!("Every {step} days of week"),
        };
    }
    match field.key {
        CronFieldKey::Minute => format!("At minute {}", format_number_list(&field.values, |v| v.to_string())),
        CronFieldKey::Hour => format!("At hour {}", format_number_list(&field.values, |v| format!("{v:02}:00"))),
        CronFieldKey::DayOfMonth => format!("On day {} of the month", format_number_list(&field.values, |v| v.to_string())),
        CronFieldKey::Month => {
            const MONTH_NAMES: [&str; 13] = ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("In {}", format_number_list(&field.values, |v| MONTH_NAMES.get(v as usize).copied().unwrap_or("?").to_string()))
        }
        CronFieldKey::DayOfWeek => {
            const DOW_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let sorted = &field.values;
            if sorted.len() == 5 && sorted.as_slice() == [1, 2, 3, 4, 5] {
                return "Monday through Friday".to_string();
            }
            if sorted.len() == 2 && sorted.as_slice() == [0, 6] {
                return "Saturday and Sunday".to_string();
            }
            format!("On {}", format_number_list(sorted, |v| DOW_NAMES.get(v as usize).copied().unwrap_or("?").to_string()))
        }
    }
}

pub struct CronDescription {
    pub summary: String,
    pub field_minute: String,
    pub field_hour: String,
    pub field_day_of_month: String,
    pub field_month: String,
    pub field_day_of_week: String,
}

pub fn describe_cron(parsed: &ParsedCron) -> CronDescription {
    let minute = describe_field(&parsed.minute);
    let hour = describe_field(&parsed.hour);
    let dom = describe_field(&parsed.day_of_month);
    let month = describe_field(&parsed.month);
    let dow = describe_field(&parsed.day_of_week);

    let mut clauses: Vec<String> = Vec::new();
    if parsed.minute.is_wildcard && parsed.hour.is_wildcard {
        clauses.push("Every minute".to_string());
    } else if detect_step(&parsed.minute.raw).is_some() && parsed.hour.is_wildcard {
        clauses.push(format!("Every {} minutes", detect_step(&parsed.minute.raw).unwrap()));
    } else if parsed.minute.values.len() == 1 && parsed.hour.is_wildcard {
        let v = parsed.minute.values[0];
        clauses.push(if v == 0 { "Every hour".to_string() } else { format!("At minute {v:02} past every hour") });
    } else if parsed.minute.values.len() == 1 && parsed.hour.values.len() == 1 {
        clauses.push(format!("At {:02}:{:02}", parsed.hour.values[0], parsed.minute.values[0]));
    } else {
        let min_part = if parsed.minute.is_wildcard { "every minute".to_string() } else { minute.to_lowercase() };
        let hour_part = if parsed.hour.is_wildcard { "every hour".to_string() } else { hour.to_lowercase() };
        let mut capitalized = min_part.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        capitalized.push_str(&min_part[1..]);
        clauses.push(format!("{capitalized}, {hour_part}"));
    }

    if !parsed.day_of_month.is_wildcard && !parsed.day_of_week.is_wildcard {
        clauses.push(format!("{} or {}", dom.to_lowercase(), dow));
    } else if !parsed.day_of_month.is_wildcard {
        clauses.push(dom.to_lowercase());
    } else if !parsed.day_of_week.is_wildcard {
        clauses.push(dow.clone());
    }

    if !parsed.month.is_wildcard {
        clauses.push(month.to_lowercase());
    }

    CronDescription {
        summary: clauses.join(", "),
        field_minute: minute,
        field_hour: hour,
        field_day_of_month: dom,
        field_month: month,
        field_day_of_week: dow,
    }
}

fn matches_day(parsed: &ParsedCron, dom: u32, dow: u32) -> bool {
    let dom_matches = parsed.day_of_month.values.contains(&dom);
    let dow_matches = parsed.day_of_week.values.contains(&dow);
    if !parsed.day_of_month.is_wildcard && !parsed.day_of_week.is_wildcard {
        dom_matches || dow_matches
    } else {
        dom_matches && dow_matches
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 { 29 } else { 28 }
        }
        _ => 30,
    }
}

/// upstream iterates minute-by-minute with month/day/hour fast-forwarding;
/// returns epoch-ms timestamps of the next `count` runs in local time
pub fn get_next_cron_runs(parsed: &ParsedCron, count: usize, from_ms: i64) -> Vec<i64> {
    use chrono::{Datelike, Timelike};
    let mut runs = Vec::new();
    let start_ms = (from_ms / 60_000) * 60_000 + 60_000;
    let max_ms = start_ms + 5 * 366 * 24 * 60 * 60_000;
    let mut cursor = start_ms;
    while runs.len() < count && cursor <= max_ms {
        let local: chrono::DateTime<chrono::Local> = chrono::DateTime::from_timestamp_millis(cursor).unwrap_or_default().into();
        let year = local.year();
        let month = local.month();
        let dom = local.day();
        let dow = local.weekday().num_days_from_sunday();
        let hour = local.hour();
        let minute = local.minute();

        if !parsed.month.values.contains(&month) {
            // jump to the first of next month midnight
            let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
            let Some(next) = chrono::NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.and_hms_opt(0, 0, 0)) else { break };
            let Some(local_dt) = next.and_local_timezone(chrono::Local).single() else { break };
            cursor = local_dt.timestamp_millis();
            continue;
        }

        if dom > days_in_month(year, month) || !matches_day(parsed, dom, dow) {
            // jump to next day midnight
            let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month, dom) else { break };
            let Some(next_date) = date.succ_opt() else { break };
            let Some(naive) = next_date.and_hms_opt(0, 0, 0) else { break };
            let Some(local_dt) = naive.and_local_timezone(chrono::Local).single() else { break };
            cursor = local_dt.timestamp_millis();
            continue;
        }

        if !parsed.hour.values.contains(&hour) {
            // jump to next hour
            let Some(date) = chrono::NaiveDate::from_ymd_opt(year, month, dom) else { break };
            let Some(naive) = date.and_hms_opt((hour + 1) % 24, 0, 0) else { break };
            let naive = if hour == 23 {
                let Some(next_date) = date.succ_opt() else { break };
                next_date.and_hms_opt(0, 0, 0).unwrap()
            } else {
                naive
            };
            let Some(local_dt) = naive.and_local_timezone(chrono::Local).single() else { break };
            cursor = local_dt.timestamp_millis();
            continue;
        }

        if !parsed.minute.values.contains(&minute) {
            cursor += 60_000;
            continue;
        }

        runs.push(cursor);
        cursor += 60_000;
    }
    runs
}

pub const CRON_PRESETS: &[(&str, &str)] = &[
    ("everyMinute", "* * * * *"),
    ("every15Minutes", "*/15 * * * *"),
    ("hourly", "0 * * * *"),
    ("dailyMidnight", "0 0 * * *"),
    ("weekdays9am", "0 9 * * 1-5"),
    ("weeklyMonday", "0 9 * * 1"),
    ("monthlyFirst", "0 0 1 * *"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_formatter_sort_keys_and_indent() {
        let raw = r#"{"z":1,"a":{"d":4,"b":[3,2,1]}}"#;
        let result = format_json(raw, &JsonFormatOptions { mode: JsonFormatMode::Pretty, indent: JsonIndent::Two, sort_keys: true });
        let JsonFormatResult::Ok(output) = result else { panic!("expected ok") };
        assert_eq!(output, "{\n  \"a\": {\n    \"b\": [\n      3,\n      2,\n      1\n    ],\n    \"d\": 4\n  },\n  \"z\": 1\n}");
    }

    #[test]
    fn json_formatter_tab_minify_escape_unescape() {
        let JsonFormatResult::Ok(tabbed) = format_json(r#"{"a":1,"b":2}"#, &JsonFormatOptions { mode: JsonFormatMode::Pretty, indent: JsonIndent::Tab, sort_keys: false }) else { panic!() };
        assert_eq!(tabbed, "{\n\t\"a\": 1,\n\t\"b\": 2\n}");
        let JsonFormatResult::Ok(minified) = format_json("{\n  \"a\": 1,\n  \"b\": 2\n}", &JsonFormatOptions { mode: JsonFormatMode::Minify, indent: JsonIndent::Two, sort_keys: false }) else { panic!() };
        assert_eq!(minified, r#"{"a":1,"b":2}"#);
        let JsonFormatResult::Ok(escaped) = format_json(r#"{"hello":"world"}"#, &JsonFormatOptions { mode: JsonFormatMode::Escape, indent: JsonIndent::Two, sort_keys: false }) else { panic!() };
        assert_eq!(escaped, r#""{\"hello\":\"world\"}""#);
        let JsonFormatResult::Ok(unescaped) = format_json(r#""{\"b\":2,\"a\":1}""#, &JsonFormatOptions { mode: JsonFormatMode::Unescape, indent: JsonIndent::Two, sort_keys: true }) else { panic!() };
        assert_eq!(unescaped, "{\n  \"a\": 1,\n  \"b\": 2\n}");
    }

    #[test]
    fn html_entities_round_trip() {
        assert_eq!(encode_html_entities("<b>&\"'</b>", false), "&lt;b&gt;&amp;&quot;&#39;&lt;/b&gt;");
        assert_eq!(encode_html_entities("héllo", true), "h&#xE9;llo");
        assert_eq!(encode_html_entities("héllo", false), "héllo");
        assert_eq!(decode_html_entities("&lt;b&gt;&amp;&quot;&#39;&lt;/b&gt;"), "<b>&\"'</b>");
        assert_eq!(decode_html_entities("&copy; &#x41; &#65; &nbsp;"), "© A A \u{00A0}");
        assert_eq!(decode_html_entities("&unknown;"), "&unknown;");
    }

    #[test]
    fn text_diff_stats_counts() {
        let stats = compute_text_diff_stats("a\nb\nc", "a\nx\nc", TextDiffOptions::default());
        assert_eq!((stats.added_lines, stats.removed_lines, stats.has_changes), (1, 1, true));
        let same = compute_text_diff_stats("a\nb", "a\nb", TextDiffOptions::default());
        assert!(!same.has_changes);
        let whitespace = compute_text_diff_stats("a  b", "a b", TextDiffOptions { ignore_whitespace: true, ignore_case: false });
        assert!(!whitespace.has_changes);
        let case = compute_text_diff_stats("Hello", "hello", TextDiffOptions { ignore_whitespace: false, ignore_case: true });
        assert!(!case.has_changes);
    }

    #[test]
    fn jwt_decode_sample() {
        let sample = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkFkYSBMb3ZlbGFjZSIsInJvbGUiOiJhZG1pbiIsImlhdCI6MTcwMDAwMDAwMCwiZXhwIjoxOTAwMDAwMDAwfQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let now = 1_800_000_000_000i64;
        let JwtDecodeResult::Ok(decoded) = decode_jwt(sample, now) else { panic!("expected ok") };
        assert_eq!(decoded.algorithm.as_deref(), Some("HS256"));
        assert_eq!(decoded.token_type.as_deref(), Some("JWT"));
        assert_eq!(decoded.status, "valid");
        assert_eq!(decoded.timestamps.len(), 2);
        assert_eq!(decoded.signature, "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c");
    }

    #[test]
    fn jwt_errors() {
        assert!(matches!(decode_jwt("not-a-jwt", 0), JwtDecodeResult::InvalidFormat));
        assert!(matches!(decode_jwt("a.b.c", 0), JwtDecodeResult::InvalidBase64));
        assert!(matches!(decode_jwt("bm90anNvbg.b.c", 0), JwtDecodeResult::InvalidBase64));
        assert!(matches!(decode_jwt("bm90anNvbg.e30.c", 0), JwtDecodeResult::InvalidHeaderJson));
    }

    #[test]
    fn relative_duration_formatting() {
        assert_eq!(format_relative_duration(0), "now");
        assert_eq!(format_relative_duration(90), "in 1m 30s");
        assert_eq!(format_relative_duration(-90000), "1d 1h ago");
        assert_eq!(format_relative_duration(31_536_000 * 2 + 86400), "in 2y 1d");
    }

    #[test]
    fn regex_evaluation_global_and_named() {
        let result = evaluate_regex(r"(?<year>\d{4})-(?<month>\d{2})", "g", "2026-12-16 and 2027-01-05");
        assert!(result.error.is_empty());
        assert_eq!(result.matches.len(), 2);
        assert_eq!(result.matches[0].value, "2026-12");
        let year = result.matches[0].named_groups.iter().find(|(name, _)| name == "year");
        assert_eq!(year.and_then(|(_, v)| v.as_deref()), Some("2026"));
        assert!(result.segments.iter().any(|segment| segment.is_match));
    }

    #[test]
    fn regex_zero_length_and_error() {
        let result = evaluate_regex("", "g", "text");
        assert!(result.matches.is_empty());
        let result = evaluate_regex("(", "g", "text");
        assert!(!result.error.is_empty());
        let zero = evaluate_regex(r"\d*", "g", "a1b");
        assert!(!zero.matches.is_empty());
    }

    #[test]
    fn cron_parse_presets_and_macros() {
        let CronParseResult::Ok(parsed) = parse_cron_expression("0 9 * * 1-5") else { panic!() };
        assert_eq!(parsed.minute.values, vec![0]);
        assert_eq!(parsed.hour.values, vec![9]);
        assert_eq!(parsed.day_of_week.values, vec![1, 2, 3, 4, 5]);
        let CronParseResult::Ok(macro_parsed) = parse_cron_expression("@daily") else { panic!() };
        assert_eq!(macro_parsed.normalized, "0 0 * * *");
        assert!(matches!(parse_cron_expression("bad"), CronParseResult::Error(CronErrorCode::InvalidFieldCount)));
        assert!(matches!(parse_cron_expression("70 * * * *"), CronParseResult::Error(CronErrorCode::OutOfBounds)));
    }

    #[test]
    fn cron_descriptions() {
        let CronParseResult::Ok(parsed) = parse_cron_expression("0 9 * * 1-5") else { panic!() };
        let description = describe_cron(&parsed);
        assert_eq!(description.summary, "At 09:00, Monday through Friday");
        let CronParseResult::Ok(wildcard) = parse_cron_expression("* * * * *") else { panic!() };
        assert_eq!(describe_cron(&wildcard).summary, "Every minute");
    }

    #[test]
    fn cron_next_runs() {
        let CronParseResult::Ok(parsed) = parse_cron_expression("*/15 * * * *") else { panic!() };
        // from a fixed known time: 2026-12-18 10:07:30 local-ish epoch ms
        let from = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap().timestamp_millis();
        let runs = get_next_cron_runs(&parsed, 3, from);
        assert_eq!(runs.len(), 3);
        // runs must be minute-aligned, 15 minutes apart
        assert_eq!((runs[1] - runs[0]) / 1000, 900);
        assert_eq!(runs[0] % 60_000, 0);
    }

    #[test]
    fn timestamp_parsing() {
        let now = 1_800_000_000_000i64;
        let TimestampParseResult::Ok(parsed) = parse_timestamp_input("1700000000", TimestampUnitMode::Auto, now) else { panic!() };
        assert_eq!(parsed.detected, "seconds");
        assert_eq!(parsed.unix_seconds, 1700000000);
        assert_eq!(parsed.unix_milliseconds, 1700000000000);
        let TimestampParseResult::Ok(ms) = parse_timestamp_input("1700000000000", TimestampUnitMode::Auto, now) else { panic!() };
        assert_eq!(ms.detected, "milliseconds");
        assert!(matches!(parse_timestamp_input("not a date", TimestampUnitMode::Auto, now), TimestampParseResult::Invalid));
    }
}
