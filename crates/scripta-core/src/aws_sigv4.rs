//! AWS Signature Version 4 signing, ported verbatim from massCode v6.5.0's
//! `src/main/http/runtime/awsSigV4.ts` (upstream commit 59cf7609), including
//! the official AWS get-vanilla test vectors.

use sha2::Digest as _;

#[derive(Clone, Default)]
pub struct AwsSigV4Config {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub region: String,
    pub service: String,
    pub session_token: Option<String>,
}

pub fn encode_rfc3986(value: &str) -> String {
    // JS encodeURIComponent leaves [A-Za-z0-9-_.!~*'()]; RFC3986 encoding then
    // additionally percent-encodes !'()* per the upstream replace
    let mut out = String::new();
    for byte in value.bytes() {
        let ch = byte as char;
        if byte.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            // multi-byte UTF-8 sequences are percent-encoded byte-wise
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn safe_decode_uri_component(value: &str) -> String {
    percent_decode_once(value)
}

fn percent_decode_once(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(hex) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(hex);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out.clone()).unwrap_or_else(|_| value.to_string())
}

fn is_s3_service(service: &str) -> bool {
    matches!(
        service.trim().to_lowercase().as_str(),
        "s3" | "s3-outposts" | "s3-object-lambda" | "s3express"
    )
}

pub fn build_canonical_uri(pathname: &str, service: &str) -> String {
    if pathname.is_empty() {
        return "/".to_string();
    }
    let s3 = is_s3_service(service);
    let normalized = if s3 {
        pathname.to_string()
    } else {
        let re = regex::Regex::new(r"/+").unwrap();
        re.replace_all(pathname, "/").to_string()
    };
    let encoded = normalized
        .split('/')
        .map(|segment| {
            let decoded;
            let input = if s3 {
                decoded = safe_decode_uri_component(segment);
                decoded.as_str()
            } else {
                segment
            };
            encode_rfc3986(input)
        })
        .collect::<Vec<_>>()
        .join("/");
    if encoded.starts_with('/') { encoded } else { format!("/{encoded}") }
}

pub fn build_canonical_query_string(query: &str) -> String {
    // query without the leading '?', parsed as application/x-www-form-urlencoded pairs
    let mut pairs: Vec<(String, String)> = Vec::new();
    if !query.is_empty() {
        for pair in query.split('&') {
            let (key, value) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            // URLSearchParams decodes then re-encodes; '+' is a space in form encoding
            let decode = |raw: &str| {
                let plus_as_space = raw.replace('+', " ");
                percent_decode_once(&plus_as_space)
            };
            pairs.push((encode_rfc3986(&decode(key)), encode_rfc3986(&decode(value))));
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", sha2::Sha256::digest(data))
}

fn hmac_sha256(key: &[u8], data: &str) -> Vec<u8> {
    use hmac::{Hmac, Mac as _};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn format_amz_date(epoch_ms: i64) -> String {
    // upstream: iso string with colons, dashes and millis stripped
    chrono::DateTime::from_timestamp_millis(epoch_ms)
        .map(|dt| dt.format("%Y%m%dT%H%M%SZ").to_string())
        .unwrap_or_default()
}

const UNSIGNABLE_HEADERS: &[&str] = &[
    "authorization",
    "cache-control",
    "connection",
    "cookie",
    "expect",
    "from",
    "keep-alive",
    "max-forwards",
    "pragma",
    "range",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
    "via",
    "x-amzn-trace-id",
];

/// returns the signed header set: upstream returns a full replacement map with
/// X-Amz-Date / X-Amz-Content-Sha256 / X-Amz-Security-Token / Authorization set
/// and stale authorization/date headers dropped
pub fn sign_aws_sigv4(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    config: &AwsSigV4Config,
    now_ms: i64,
    include_content_sha256: bool,
) -> Result<Vec<(String, String)>, &'static str> {
    let access_key_id = config.access_key_id.trim();
    let secret_access_key = &config.secret_access_key;
    let region = config.region.trim();
    let service = config.service.trim();
    let session_token = config.session_token.as_deref().unwrap_or("").trim();

    if access_key_id.is_empty() || secret_access_key.is_empty() || region.is_empty() || service.is_empty() {
        return Err("HTTP_AWS_SIGV4_CONFIG_REQUIRED");
    }

    let parsed = url::Url::parse(url).map_err(|_| "HTTP_AWS_SIGV4_CONFIG_REQUIRED")?;
    let amz_date = format_amz_date(now_ms);
    let date_stamp = amz_date[..8].to_string();

    let mut existing_content_sha256: Option<String> = None;
    let mut result: Vec<(String, String)> = Vec::new();
    for (key, value) in headers {
        let lower = key.to_lowercase();
        if lower == "authorization" || lower == "x-amz-date" {
            continue;
        }
        if !session_token.is_empty() && lower == "x-amz-security-token" {
            continue;
        }
        if lower == "x-amz-content-sha256" {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                existing_content_sha256 = Some(trimmed.to_string());
                result.push(("X-Amz-Content-Sha256".into(), trimmed.to_string()));
            }
            continue;
        }
        result.push((key.clone(), value.clone()));
    }

    let payload_hash = existing_content_sha256.clone().unwrap_or_else(|| sha256_hex(body));

    result.push(("X-Amz-Date".into(), amz_date.clone()));
    if include_content_sha256 && existing_content_sha256.is_none() {
        result.push(("X-Amz-Content-Sha256".into(), payload_hash.clone()));
    }
    if !session_token.is_empty() {
        result.push(("X-Amz-Security-Token".into(), session_token.to_string()));
    }

    // canonical header map: lowercase keys, trimmed+collapsed values, comma-merged duplicates
    let mut header_map: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for (key, value) in &result {
        let lower = key.to_lowercase();
        if UNSIGNABLE_HEADERS.contains(&lower.as_str()) {
            continue;
        }
        let collapsed = regex::Regex::new(r"\s+").unwrap().replace_all(value.trim(), " ").to_string();
        header_map
            .entry(lower.clone())
            .and_modify(|existing| {
                existing.push(',');
                existing.push_str(&collapsed);
            })
            .or_insert(collapsed);
    }
    if !header_map.contains_key("host") {
        header_map.insert("host".into(), parsed.host_str().unwrap_or_default().to_string()
            + &parsed.port().map(|p| format!(":{p}")).unwrap_or_default());
    }

    let sorted_keys: Vec<&String> = header_map.keys().collect();
    let canonical_headers: String = sorted_keys.iter().map(|key| format!("{}:{}\n", key, header_map[*key])).collect();
    let signed_headers: String = sorted_keys.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(";");

    let canonical_uri = build_canonical_uri(parsed.path(), service);
    let canonical_query = build_canonical_query_string(parsed.query().unwrap_or_default());
    let canonical_request = [
        method.to_uppercase(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers.clone(),
        payload_hash,
    ]
    .join("\n");

    let credential_scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = [
        "AWS4-HMAC-SHA256".to_string(),
        amz_date,
        credential_scope.clone(),
        sha256_hex(canonical_request.as_bytes()),
    ]
    .join("\n");

    let k_date = hmac_sha256(format!("AWS4{secret_access_key}").as_bytes(), &date_stamp);
    let k_region = hmac_sha256(&k_date, region);
    let k_service = hmac_sha256(&k_region, service);
    let k_signing = hmac_sha256(&k_service, "aws4_request");
    let signature = hex_encode(&hmac_sha256(&k_signing, &string_to_sign));

    result.push((
        "Authorization".into(),
        format!(
            "AWS4-HMAC-SHA256 Credential={access_key_id}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
        ),
    ));
    Ok(result)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn official_config() -> AwsSigV4Config {
        AwsSigV4Config {
            access_key_id: "AKIDEXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".into(),
            region: "us-east-1".into(),
            service: "service".into(),
            session_token: None,
        }
    }

    fn vector_now() -> i64 {
        chrono::DateTime::parse_from_rfc3339("2015-08-30T12:36:00.000Z").unwrap().timestamp_millis()
    }

    #[test]
    fn official_get_vanilla_vector() {
        let signed = sign_aws_sigv4(
            "GET",
            "https://example.amazonaws.com/",
            &[],
            b"",
            &official_config(),
            vector_now(),
            false,
        )
        .unwrap();
        let auth = signed.iter().find(|(k, _)| k == "Authorization").unwrap();
        assert_eq!(
            auth.1,
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
        assert!(signed.iter().any(|(k, v)| k == "X-Amz-Date" && v == "20150830T123600Z"));
        assert!(!signed.iter().any(|(k, _)| k == "X-Amz-Content-Sha256"));
    }

    #[test]
    fn official_query_order_key_case_vector() {
        let signed = sign_aws_sigv4(
            "GET",
            "https://example.amazonaws.com/?Param2=value2&Param1=value1",
            &[],
            b"",
            &official_config(),
            vector_now(),
            false,
        )
        .unwrap();
        let auth = signed.iter().find(|(k, _)| k == "Authorization").unwrap();
        assert_eq!(
            auth.1,
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500"
        );
    }

    #[test]
    fn rfc3986_and_canonical_uri_shapes() {
        assert_eq!(encode_rfc3986("a!'()*b"), "a%21%27%28%29%2Ab");
        assert_eq!(build_canonical_uri("/bucket//path%20name/file", "s3"), "/bucket//path%20name/file");
        assert_eq!(build_canonical_uri("/bucket//path%20name/file", "s3express"), "/bucket//path%20name/file");
        assert_eq!(build_canonical_uri("/v1//users/john%20doe", "execute-api"), "/v1/users/john%2520doe");
        assert_eq!(build_canonical_query_string("a=a&a=z&b=2&empty="), "a=a&a=z&b=2&empty=");
    }

    #[test]
    fn post_body_content_sha256_and_stale_header_drops() {
        let headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Authorization".to_string(), "stale-auth".to_string()),
            ("X-Amz-Date".to_string(), "stale-date".to_string()),
        ];
        let mut config = official_config();
        config.service = "execute-api".into();
        let signed = sign_aws_sigv4(
            "POST",
            "https://api.example.com/v1/items",
            &headers,
            br#"{"hello":"world"}"#,
            &config,
            vector_now(),
            true,
        )
        .unwrap();
        assert!(!signed.iter().any(|(_, v)| v == "stale-auth"));
        assert!(!signed.iter().any(|(_, v)| v == "stale-date"));
        let sha = signed.iter().find(|(k, _)| k == "X-Amz-Content-Sha256").unwrap();
        assert_eq!(sha.1, format!("{:x}", sha2::Sha256::digest(br#"{"hello":"world"}"#)));
        assert!(signed.iter().any(|(k, _)| k == "Authorization"));
    }

    #[test]
    fn session_token_included_and_config_required() {
        let mut config = official_config();
        config.session_token = Some("token-value".into());
        let signed = sign_aws_sigv4("GET", "https://example.amazonaws.com/", &[], b"", &config, vector_now(), false).unwrap();
        assert!(signed.iter().any(|(k, v)| k == "X-Amz-Security-Token" && v == "token-value"));

        let empty = AwsSigV4Config::default();
        assert!(sign_aws_sigv4("GET", "https://example.amazonaws.com/", &[], b"", &empty, vector_now(), false).is_err());
    }
}
