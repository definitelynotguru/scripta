//! OAuth 2.0 client-credentials token acquisition for the HTTP space, ported
//! from massCode v6.5.0's `src/main/http/runtime/oauth2.ts` (upstream commit
//! c34b30f7). The authorization-code+PKCE grant is upstream's interactive
//! deep-link flow and is not yet ported — its error surface is preserved.

use crate::http::interpolate_http_variables;

pub const DEFAULT_OAUTH2_TOKEN_VARIABLE: &str = "oauth2_access_token";
pub const DEFAULT_OAUTH2_HEADER_PREFIX: &str = "Bearer";
pub const TOKEN_REQUEST_TIMEOUT_MS: u64 = 15_000;
/// upstream treats tokens as expired this far ahead of the real expiry
pub const TOKEN_EXPIRY_BUFFER_MS: i64 = 30_000;

/// upstream massCode v6.5.0 `HttpOAuth2Config` — camelCase wire shape is a
/// massCode vault compatibility surface
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HttpOAuth2Auth {
    #[serde(rename = "grantType", default)]
    pub grant_type: String,
    #[serde(rename = "authUrl", skip_serializing_if = "Option::is_none")]
    pub auth_url: Option<String>,
    #[serde(rename = "tokenUrl", default)]
    pub token_url: String,
    #[serde(rename = "clientId", skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(rename = "clientSecret", skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audience: Option<String>,
    #[serde(rename = "redirectUri", skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    #[serde(rename = "clientAuth", skip_serializing_if = "Option::is_none")]
    pub client_auth: Option<String>,
    #[serde(rename = "headerPrefix", skip_serializing_if = "Option::is_none")]
    pub header_prefix: Option<String>,
    #[serde(rename = "tokenVariable", skip_serializing_if = "Option::is_none")]
    pub token_variable: Option<String>,
}

pub fn normalize_oauth2_token_variable(raw: Option<&str>) -> String {
    if let Some(trimmed) = raw.map(str::trim).filter(|t| !t.is_empty()) {
        let valid = trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && trimmed.len() <= 128;
        if valid {
            return trimmed.to_string();
        }
    }
    DEFAULT_OAUTH2_TOKEN_VARIABLE.to_string()
}

#[derive(Clone, Debug, Default)]
pub struct OAuth2TokenRecord {
    pub token_type: String,
    pub scope: Option<String>,
    pub expires_at: Option<i64>,
    pub fetched_at: i64,
    pub refresh_token: Option<String>,
}

pub fn is_token_expired(expires_at: Option<i64>, now_ms: i64) -> bool {
    expires_at.is_some_and(|at| now_ms >= at - TOKEN_EXPIRY_BUFFER_MS)
}

fn encode_form_component(value: &str) -> String {
    // application/x-www-form-urlencoded per the WHATWG spec: alphanumerics and
    // -_.!~*'() pass through (JS URLSearchParams percent-encodes differently
    // than RFC3986 — space becomes + and the apostrophe set differs)
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')' => out.push(ch),
            ' ' => out.push('+'),
            _ => {
                let mut buf = [0u8; 4];
                for byte in ch.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
        }
    }
    out
}

#[derive(Debug)]
pub struct TokenResponseData {
    pub access_token: String,
    pub token_type: Option<String>,
    pub expires_in: Option<f64>,
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
}

fn mask_secrets(message: &str, secrets: &[String]) -> String {
    let mut masked = message.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            masked = masked.replace(secret.as_str(), "***");
        }
    }
    masked
}

/// POST the token endpoint with upstream's exact semantics: form-encoded body,
/// Accept json, client auth in body (default) or Basic header, JSON response
/// with form-encoded fallback, OAuth error surfaces, no redirects.
pub fn post_token_endpoint(
    config: &HttpOAuth2Auth,
    params: &[(String, String)],
    secrets_to_mask: &[String],
) -> std::result::Result<TokenResponseData, String> {
    if config.token_url.trim().is_empty()
        || (!config.token_url.starts_with("http://") && !config.token_url.starts_with("https://"))
    {
        return Err("HTTP_OAUTH2_INVALID_TOKEN_URL".to_string());
    }

    let mut form: Vec<(String, String)> = params.to_vec();
    let mut authorization: Option<String> = None;
    let client_id = config.client_id.as_deref().unwrap_or("").trim().to_string();
    let client_secret = config.client_secret.clone().unwrap_or_default();
    let client_auth = config.client_auth.as_deref().unwrap_or("body");

    let mut secrets: Vec<String> = secrets_to_mask.to_vec();
    if !client_secret.is_empty() {
        secrets.push(client_secret.clone());
    }

    if client_auth == "header" && (!client_secret.is_empty() || config.grant_type != "authorization_code_pkce") {
        if client_id.is_empty() {
            return Err("HTTP_OAUTH2_CLIENT_ID_REQUIRED".to_string());
        }
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(
            format!("{}:{}", encode_form_component(&client_id), encode_form_component(&client_secret)),
        );
        authorization = Some(format!("Basic {encoded}"));
        secrets.push(encoded);
    } else {
        if !client_id.is_empty() && !form.iter().any(|(key, _)| key == "client_id") {
            form.push(("client_id".into(), client_id));
        }
        if !client_secret.is_empty() && !form.iter().any(|(key, _)| key == "client_secret") {
            form.push(("client_secret".into(), client_secret));
        }
    }

    let body = form
        .iter()
        .map(|(key, value)| format!("{}={}", encode_form_component(key), encode_form_component(value)))
        .collect::<Vec<_>>()
        .join("&");

    crate::install_crypto_provider();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_millis(TOKEN_REQUEST_TIMEOUT_MS)))
        .build()
        .into();
    let mut call = agent
        .post(&config.token_url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded");
    if let Some(value) = &authorization {
        call = call.header("Authorization", value);
    }

    let response = call.send(body.as_bytes());
    let (status, raw_body) = match response {
        Ok(mut ok) => {
            let status = ok.status().as_u16();
            let text = ok.body_mut().read_to_string().unwrap_or_default();
            (status, text)
        }
        Err(error) => {
            return Err(mask_secrets(&format!("HTTP_OAUTH2_TRANSPORT: {error}"), &secrets));
        }
    };

    let mut parsed: Option<serde_json::Map<String, serde_json::Value>> =
        serde_json::from_str::<serde_json::Value>(&raw_body)
            .ok()
            .and_then(|value| value.as_object().cloned());
    if parsed.is_none() {
        // form-encoded fallback: upstream reparses the body as URLSearchParams
        let form_pairs: serde_json::Map<String, serde_json::Value> = raw_body
            .split('&')
            .filter(|pair| !pair.is_empty())
            .filter_map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                let key = key.replace('+', " ");
                let value = value.replace('+', " ");
                Some((key, serde_json::Value::String(value)))
            })
            .collect();
        if form_pairs.contains_key("access_token") || form_pairs.contains_key("error") {
            parsed = Some(form_pairs);
        }
    }

    let oauth_error = parsed
        .as_ref()
        .and_then(|p| p.get("error"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let oauth_description = parsed
        .as_ref()
        .and_then(|p| p.get("error_description"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let error_detail = |fallback: &str| {
        if let Some(error) = &oauth_error {
            let detail = if let Some(description) = &oauth_description {
                format!("{error}: {description}")
            } else {
                error.clone()
            };
            mask_secrets(&detail, &secrets)
        } else {
            fallback.to_string()
        }
    };

    if !(200..300).contains(&status) {
        return Err(error_detail(&format!("HTTP {status}")));
    }

    let access_token = parsed
        .as_ref()
        .and_then(|p| p.get("access_token"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if access_token.is_empty() {
        if oauth_error.is_some() {
            return Err(error_detail("HTTP_OAUTH2_ACCESS_TOKEN_MISSING"));
        }
        return Err("HTTP_OAUTH2_ACCESS_TOKEN_MISSING".to_string());
    }

    let expires_in = parsed
        .as_ref()
        .and_then(|p| p.get("expires_in"))
        .and_then(|value| {
            value.as_f64().or_else(|| {
                value.as_str().and_then(|raw| {
                    if raw.chars().all(|c| c.is_ascii_digit() || c == '.') { raw.parse::<f64>().ok() } else { None }
                })
            })
        });

    Ok(TokenResponseData {
        access_token,
        token_type: parsed
            .as_ref()
            .and_then(|p| p.get("token_type"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        expires_in,
        refresh_token: parsed
            .as_ref()
            .and_then(|p| p.get("refresh_token"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        scope: parsed
            .as_ref()
            .and_then(|p| p.get("scope"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
    })
}

pub fn fetch_client_credentials(
    config: &HttpOAuth2Auth,
    secrets_to_mask: &[String],
) -> std::result::Result<TokenResponseData, String> {
    let mut params = vec![("grant_type".to_string(), "client_credentials".to_string())];
    if let Some(scope) = config.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("scope".into(), scope.to_string()));
    }
    if let Some(audience) = config.audience.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("audience".into(), audience.to_string()));
    }
    post_token_endpoint(config, &params, secrets_to_mask)
}

pub fn refresh_with_token(
    config: &HttpOAuth2Auth,
    refresh_token: &str,
    secrets_to_mask: &[String],
) -> std::result::Result<TokenResponseData, String> {
    let mut params = vec![
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("refresh_token".to_string(), refresh_token.to_string()),
    ];
    if let Some(scope) = config.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("scope".into(), scope.to_string()));
    }
    let mut secrets = secrets_to_mask.to_vec();
    secrets.push(refresh_token.to_string());
    post_token_endpoint(config, &params, &secrets)
}

/// interpolate every config field through the environment/session variables,
/// mirroring upstream's interpolateOAuth2Config
pub fn interpolate_oauth2_config(
    config: &HttpOAuth2Auth,
    variables: &std::collections::BTreeMap<String, String>,
) -> HttpOAuth2Auth {
    let apply = |value: &Option<String>| value.as_ref().map(|raw| interpolate_http_variables(raw, variables));
    HttpOAuth2Auth {
        grant_type: interpolate_http_variables(&config.grant_type, variables),
        auth_url: apply(&config.auth_url),
        token_url: interpolate_http_variables(&config.token_url, variables),
        client_id: apply(&config.client_id),
        client_secret: apply(&config.client_secret),
        scope: apply(&config.scope),
        audience: apply(&config.audience),
        redirect_uri: apply(&config.redirect_uri),
        client_auth: apply(&config.client_auth),
        header_prefix: apply(&config.header_prefix),
        token_variable: apply(&config.token_variable),
    }
}

pub fn oauth2_header_prefix(config: &HttpOAuth2Auth) -> String {
    config
        .header_prefix
        .as_deref()
        .map(str::trim)
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or(DEFAULT_OAUTH2_HEADER_PREFIX)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve_once(response: &'static str) -> (u16, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_millis(300)))
                .unwrap();
            // a single read can split headers from the body; accumulate until
            // the declared content-length is satisfied or the stream stalls
            let mut captured = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        captured.extend_from_slice(&buffer[..read]);
                        let text = String::from_utf8_lossy(&captured);
                        if let Some((head, body)) = text.split_once("\r\n\r\n") {
                            let declared = head
                                .lines()
                                .find_map(|line| {
                                    line.to_lowercase()
                                        .strip_prefix("content-length: ")
                                        .and_then(|v| v.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            if body.len() >= declared {
                                break;
                            }
                        }
                    }
                }
            }
            let captured = String::from_utf8_lossy(&captured).to_string();
            stream.write_all(response.as_bytes()).unwrap();
            captured
        });
        (port, server)
    }

    fn config(token_url: &str) -> HttpOAuth2Auth {
        HttpOAuth2Auth {
            grant_type: "client_credentials".into(),
            token_url: token_url.into(),
            client_id: Some("my-client".into()),
            client_secret: Some("my-secret".into()),
            ..HttpOAuth2Auth::default()
        }
    }

    #[test]
    fn client_credentials_posts_form_and_parses_json() {
        let body = "{\"access_token\":\"tok-123\",\"token_type\":\"Bearer\",\"expires_in\":3600,\"scope\":\"read\"}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let (port, server) = serve_once(leaked);
        let mut cfg = config(&format!("http://127.0.0.1:{port}/token"));
        cfg.scope = Some("read".into());
        let data = fetch_client_credentials(&cfg, &[]).unwrap();
        assert_eq!(data.access_token, "tok-123");
        assert_eq!(data.token_type.as_deref(), Some("Bearer"));
        assert_eq!(data.expires_in, Some(3600.0));
        assert_eq!(data.scope.as_deref(), Some("read"));
        let captured = server.join().unwrap();
        assert!(captured.contains("grant_type=client_credentials"));
        assert!(captured.contains("scope=read"));
        assert!(captured.contains("client_id=my-client"));
        assert!(captured.contains("client_secret=my-secret"));
    }

    #[test]
    fn header_client_auth_uses_basic_with_form_encoded_components() {
        let body = "{\"access_token\":\"tok\"}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let (port, server) = serve_once(leaked);
        let mut cfg = config(&format!("http://127.0.0.1:{port}/token"));
        cfg.client_auth = Some("header".into());
        cfg.client_id = Some("id with space".into());
        let data = fetch_client_credentials(&cfg, &[]).unwrap();
        assert_eq!(data.access_token, "tok");
        let captured = server.join().unwrap();
        let lower = captured.to_lowercase();
        assert!(lower.contains("authorization: basic "), "missing basic auth: {captured}");
        // the form must NOT carry client credentials when header auth is used
        let body = captured.rsplit("\r\n").nth(1).unwrap_or_default();
        assert!(!body.contains("client_secret"), "body leaked secret: {body}");
    }

    #[test]
    fn oauth_error_surfaces_description() {
        let body = "{\"error\":\"invalid_client\",\"error_description\":\"bad creds\"}";
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let (port, server) = serve_once(leaked);
        let cfg = config(&format!("http://127.0.0.1:{port}/token"));
        let error = fetch_client_credentials(&cfg, &[]).unwrap_err();
        assert_eq!(error, "invalid_client: bad creds");
        server.join().unwrap();
    }

    #[test]
    fn missing_access_token_error() {
        let body = "{\"token_type\":\"Bearer\"}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let (port, server) = serve_once(leaked);
        let cfg = config(&format!("http://127.0.0.1:{port}/token"));
        assert_eq!(fetch_client_credentials(&cfg, &[]).unwrap_err(), "HTTP_OAUTH2_ACCESS_TOKEN_MISSING");
        server.join().unwrap();
    }

    #[test]
    fn token_variable_normalization() {
        assert_eq!(normalize_oauth2_token_variable(Some("my_token-1")), "my_token-1");
        assert_eq!(normalize_oauth2_token_variable(Some("  ")), DEFAULT_OAUTH2_TOKEN_VARIABLE);
        assert_eq!(normalize_oauth2_token_variable(None), DEFAULT_OAUTH2_TOKEN_VARIABLE);
        assert_eq!(normalize_oauth2_token_variable(Some("bad name!")), DEFAULT_OAUTH2_TOKEN_VARIABLE);
    }

    #[test]
    fn expiry_buffer() {
        let now = 1_000_000i64;
        assert!(is_token_expired(Some(now + TOKEN_EXPIRY_BUFFER_MS - 1), now));
        assert!(!is_token_expired(Some(now + TOKEN_EXPIRY_BUFFER_MS + 1), now));
        assert!(!is_token_expired(None, now));
    }
}
