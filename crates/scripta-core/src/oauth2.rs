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

    #[test]
    fn pkce_pair_shape() {
        let (verifier, challenge) = generate_pkce_pair();
        // 32 bytes base64url-no-pad = 43 chars, charset restricted
        assert_eq!(verifier.len(), 43);
        assert_eq!(challenge.len(), 43);
        assert!(verifier.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_ne!(verifier, challenge);
        // challenge is the sha256 of the verifier, upstream's exact construction
        use sha2::Digest as _;
        let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
    }

    #[test]
    fn authorization_url_assembly() {
        let config = HttpOAuth2Auth {
            grant_type: "authorization_code_pkce".into(),
            auth_url: Some("https://auth.example.com/authorize?prompt=consent".into()),
            client_id: Some("my-app".into()),
            scope: Some("read write".into()),
            ..HttpOAuth2Auth::default()
        };
        let url = build_authorization_url(&config, "http://127.0.0.1:9000/", "state123", "challenge456").unwrap();
        assert!(url.starts_with("https://auth.example.com/authorize?"));
        assert!(url.contains("prompt=consent"), "existing params preserved: {url}");
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=my-app"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A9000%2F"));
        assert!(url.contains("state=state123"));
        assert!(url.contains("code_challenge=challenge456"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("scope=read+write"), "form-encoding: space becomes +: {url}");
    }

    #[test]
    fn authorization_url_requires_valid_parts() {
        let missing_auth = HttpOAuth2Auth::default();
        assert_eq!(
            build_authorization_url(&missing_auth, "http://x/", "s", "c").unwrap_err(),
            "HTTP_OAUTH2_INVALID_AUTH_URL"
        );
        let missing_client = HttpOAuth2Auth {
            auth_url: Some("https://a.example.com/authorize".into()),
            ..HttpOAuth2Auth::default()
        };
        assert_eq!(
            build_authorization_url(&missing_client, "http://x/", "s", "c").unwrap_err(),
            "HTTP_OAUTH2_CLIENT_ID_REQUIRED"
        );
    }

    #[test]
    fn loopback_roundtrip_extracts_code_and_validates_state() {
        use std::io::Write as _;
        let loopback = LoopbackCallback::start("").unwrap();
        let redirect = loopback.redirect_uri.clone();
        let port: u16 = redirect
            .trim_start_matches("http://127.0.0.1:")
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let waiter = std::thread::spawn(move || loopback.wait_for_callback("expected-state", std::time::Duration::from_secs(5)));
        // the browser's role: GET the callback with matching state + code
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        stream
            .write_all(b"GET /?code=authcode-1&state=expected-state HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .unwrap();
        let code = waiter.join().unwrap().unwrap();
        assert_eq!(code, "authcode-1");
    }

    #[test]
    fn loopback_rejects_state_mismatch() {
        use std::io::Write as _;
        let loopback = LoopbackCallback::start("").unwrap();
        let redirect = loopback.redirect_uri.clone();
        let port: u16 = redirect
            .trim_start_matches("http://127.0.0.1:")
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let waiter = std::thread::spawn(move || loopback.wait_for_callback("expected-state", std::time::Duration::from_secs(5)));
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        stream
            .write_all(b"GET /?code=x&state=wrong-state HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .unwrap();
        assert!(waiter.join().unwrap().is_err());
    }

    #[test]
    fn pkce_full_dance_end_to_end() {
        use std::io::{Read as _, Write as _};
        // token endpoint: validates the exchange then issues a token
        let token_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let token_port = token_listener.local_addr().unwrap().port();
        let token_server = std::thread::spawn(move || {
            let (mut stream, _) = token_listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_millis(800))).unwrap();
            let mut buffer = [0_u8; 8192];
            let mut captured = Vec::new();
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
            let body = "{\"access_token\":\"pkce-token\",\"token_type\":\"Bearer\",\"expires_in\":3600,\"refresh_token\":\"refresh-1\"}";
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body,
            );
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&captured).to_string()
        });

        let config = HttpOAuth2Auth {
            grant_type: "authorization_code_pkce".into(),
            auth_url: Some(format!("http://auth.example.com/authorize")),
            token_url: format!("http://127.0.0.1:{token_port}/token"),
            client_id: Some("pkce-client".into()),
            scope: Some("read".into()),
            ..HttpOAuth2Auth::default()
        };

        // the "browser": parse the auth url, then drive the loopback callback
        // exactly as a real authorization server redirect would
        let browser = |url: &str| {
            let (_, query) = url.split_once('?').unwrap();
            let params: std::collections::BTreeMap<String, String> = query
                .split('&')
                .filter_map(|pair| {
                    let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                    Some((key.to_string(), value.to_string()))
                })
                .collect();
            assert_eq!(params.get("response_type").map(String::as_str), Some("code"));
            assert_eq!(params.get("code_challenge_method").map(String::as_str), Some("S256"));
            let redirect = params.get("redirect_uri").unwrap().replace("%3A", ":").replace("%2F", "/");
            let state = params.get("state").unwrap().clone();
            let port: u16 = redirect
                .trim_start_matches("http://127.0.0.1:")
                .split('/')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            stream
                .write_all(format!("GET /?code=pkce-code-1&state={state} HTTP/1.1\r\nhost: localhost\r\n\r\n").as_bytes())
                .unwrap();
        };

        let token = perform_pkce_authorization(&config, &[], browser, std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(token.access_token, "pkce-token");
        assert_eq!(token.refresh_token.as_deref(), Some("refresh-1"));

        let exchange = token_server.join().unwrap();
        assert!(exchange.contains("grant_type=authorization_code"), "exchange grant: {exchange}");
        assert!(exchange.contains("code=pkce-code-1"), "code echoed: {exchange}");
        assert!(exchange.contains("code_verifier="), "verifier present: {exchange}");
        assert!(exchange.contains("redirect_uri="), "redirect echoed: {exchange}");
    }

    #[test]
    fn deep_link_callback_routes_by_state() {
        let state = generate_oauth_state();
        let state2 = state.clone();
        let waiter = std::thread::spawn(move || {
            wait_for_deep_link_callback(&state2, std::time::Duration::from_secs(3))
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!deliver_deep_link_callback("code=x&state=someone-else"));
        assert!(deliver_deep_link_callback(&format!("code=deep-code-1&state={state}")));
        assert_eq!(waiter.join().unwrap().unwrap(), "deep-code-1");
        assert!(!deliver_deep_link_callback(&format!("code=z&state={state}")));
    }

    #[test]
    fn deep_link_error_surfaces() {
        let state = generate_oauth_state();
        let state2 = state.clone();
        let waiter = std::thread::spawn(move || {
            wait_for_deep_link_callback(&state2, std::time::Duration::from_secs(3))
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(deliver_deep_link_callback(&format!("error=access_denied&state={state}")));
        let error = waiter.join().unwrap().unwrap_err();
        assert!(error.contains("access_denied"), "error surfaced: {error}");
    }
}



// ---------- deep-link callback registry (upstream waitForDeepLinkCallback) ----------

static PENDING_DEEP_LINKS: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<String, std::sync::mpsc::Sender<std::result::Result<String, String>>>>> = std::sync::OnceLock::new();

fn pending_deep_links() -> &'static std::sync::Mutex<std::collections::BTreeMap<String, std::sync::mpsc::Sender<std::result::Result<String, String>>>> {
    PENDING_DEEP_LINKS.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeMap::new()))
}

/// the OS scheme handler's half: a masscode://oauth/callback delivery,
/// routed to the pending authorization by its state parameter
pub fn deliver_deep_link_callback(query: &str) -> bool {
    let params: std::collections::BTreeMap<String, String> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((key.to_string(), value.replace('+', " ")))
        })
        .collect();
    let Some(state) = params.get("state") else {
        return false;
    };
    let sender = pending_deep_links()
        .lock()
        .map(|mut pending| pending.remove(state))
        .unwrap_or(None);
    let Some(sender) = sender else {
        return false;
    };
    let result = if let Some(error) = params.get("error") {
        Err(format!("HTTP_OAUTH2_AUTHORIZATION: {error}"))
    } else if let Some(code) = params.get("code") {
        Ok(code.clone())
    } else {
        Err("HTTP_OAUTH2_AUTHORIZATION_FAILED".to_string())
    };
    let _ = sender.send(result);
    true
}

/// register a pending authorization and wait for its callback, upstream's
/// waitForDeepLinkCallback semantics with an explicit timeout
pub fn wait_for_deep_link_callback(state: &str, timeout: std::time::Duration) -> std::result::Result<String, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    pending_deep_links()
        .lock()
        .expect("deep-link registry")
        .insert(state.to_string(), sender);
    let result = receiver.recv_timeout(timeout);
    if result.is_err() {
        pending_deep_links()
            .lock()
            .expect("deep-link registry")
            .remove(state);
    }
    match result {
        Ok(outcome) => outcome,
        Err(_) => Err("HTTP_OAUTH2_TIMEOUT".to_string()),
    }
}

// ---------- authorization-code + PKCE (upstream fetchAuthorizationCodePkce) ----------

use base64::Engine as _;

fn random_bytes(count: usize) -> Vec<u8> {
    // uuid v4 is CS-PRNG-backed; chaining gives arbitrary-length randomness
    // without a new dependency
    let mut bytes = Vec::with_capacity(count);
    while bytes.len() < count {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    bytes.truncate(count);
    bytes
}

/// upstream `generatePkcePair`: 32 random bytes base64url, sha256 base64url
pub fn generate_pkce_pair() -> (String, String) {
    use sha2::Digest as _;
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(32));
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// upstream `generateOAuthState`: 24 random bytes base64url
pub fn generate_oauth_state() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(24))
}

/// assemble the authorization URL exactly like upstream: query params set on
/// the validated auth URL (existing params preserved, these overwritten)
pub fn build_authorization_url(
    config: &HttpOAuth2Auth,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> std::result::Result<String, String> {
    let auth_url = config.auth_url.as_deref().unwrap_or("").trim();
    if auth_url.is_empty() || (!auth_url.starts_with("http://") && !auth_url.starts_with("https://")) {
        return Err("HTTP_OAUTH2_INVALID_AUTH_URL".to_string());
    }
    let client_id = config.client_id.as_deref().unwrap_or("").trim();
    if client_id.is_empty() {
        return Err("HTTP_OAUTH2_CLIENT_ID_REQUIRED".to_string());
    }
    let (base, existing_query) = match auth_url.split_once('?') {
        Some((base, query)) => (base, query),
        None => (auth_url, ""),
    };
    let mut params: Vec<(String, String)> = existing_query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((key.to_string(), value.to_string()))
        })
        .collect();
    let set = |params: &mut Vec<(String, String)>, key: &str, value: &str| {
        params.retain(|(existing, _)| existing != key);
        params.push((key.to_string(), value.to_string()));
    };
    set(&mut params, "response_type", "code");
    set(&mut params, "client_id", client_id);
    set(&mut params, "redirect_uri", redirect_uri);
    set(&mut params, "state", state);
    set(&mut params, "code_challenge", code_challenge);
    set(&mut params, "code_challenge_method", "S256");
    if let Some(scope) = config.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        set(&mut params, "scope", scope);
    }
    if let Some(audience) = config.audience.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        set(&mut params, "audience", audience);
    }
    let query = params
        .iter()
        .map(|(key, value)| format!("{}={}", encode_form_component(key), encode_form_component(value)))
        .collect::<Vec<_>>()
        .join("&");
    Ok(format!("{base}?{query}"))
}

pub fn exchange_authorization_code(
    config: &HttpOAuth2Auth,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
    secrets_to_mask: &[String],
) -> std::result::Result<TokenResponseData, String> {
    let params = vec![
        ("grant_type".to_string(), "authorization_code".to_string()),
        ("code".to_string(), code.to_string()),
        ("redirect_uri".to_string(), redirect_uri.to_string()),
        ("code_verifier".to_string(), code_verifier.to_string()),
    ];
    let mut secrets = secrets_to_mask.to_vec();
    secrets.push(code_verifier.to_string());
    secrets.push(code.to_string());
    post_token_endpoint(config, &params, &secrets)
}

/// upstream's loopback callback page, verbatim markup
pub fn render_callback_page(title: &str, message: &str, is_error: bool) -> String {
    let accent = if is_error { "#dc2626" } else { "#16a34a" };
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>{}</title>
  <style>
    body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; margin: 0; min-height: 100vh; display: grid; place-items: center; background: #0f1115; color: #e5e7eb; }}
    .card {{ max-width: 440px; padding: 28px 32px; border-radius: 12px; background: #181b20; border: 1px solid #2b303a; box-shadow: 0 12px 32px rgba(0,0,0,0.35); }}
    h1 {{ margin: 0 0 8px; font-size: 18px; color: {accent}; }}
    p {{ margin: 0; font-size: 14px; line-height: 1.5; color: #b6bec9; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>{}</h1>
    <p>{}</p>
  </div>
</body>
</html>"#,
        escape(title),
        escape(title),
        escape(message),
    )
}

/// upstream `startLoopbackCallbackServer`: bind 127.0.0.1 on an ephemeral
/// port (or the configured redirect's port), wait for exactly one callback
/// GET, validate state, answer with the callback page
pub struct LoopbackCallback {
    pub redirect_uri: String,
    listener: std::net::TcpListener,
}

impl LoopbackCallback {
    pub fn start(configured_redirect: &str) -> std::result::Result<Self, String> {
        // a configured http(s) redirect pins host/port; empty means fully
        // automatic loopback, matching upstream
        let (host, port, path) = if configured_redirect.trim().is_empty() {
            ("127.0.0.1".to_string(), 0u16, "/".to_string())
        } else {
            let trimmed = configured_redirect.trim();
            if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                return Err("HTTP_OAUTH2_INVALID_REDIRECT_URI".to_string());
            }
            let without_scheme = trimmed.split("://").nth(1).unwrap_or_default();
            let hostport = without_scheme.split('/').next().unwrap_or_default();
            let path = format!("/{}", without_scheme.splitn(2, '/').nth(1).unwrap_or_default());
            let (host, port) = match hostport.split_once(':') {
                Some((host, port)) => (host.to_string(), port.parse::<u16>().map_err(|_| "HTTP_OAUTH2_INVALID_REDIRECT_URI".to_string())?),
                None => (hostport.to_string(), if trimmed.starts_with("https") { 443 } else { 80 }),
            };
            if host != "127.0.0.1" && host != "localhost" {
                return Err("HTTP_OAUTH2_INVALID_REDIRECT_URI".to_string());
            }
            (host, port, path)
        };
        let listener = std::net::TcpListener::bind(format!("{host}:{port}"))
            .map_err(|_| "HTTP_OAUTH2_REDIRECT_URI_IN_USE".to_string())?;
        let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let redirect_uri = format!("http://{host}:{bound_port}{path}");
        Ok(Self { redirect_uri, listener })
    }

    /// block until the browser delivers the callback; validates state and
    /// extracts the code, serving the callback page either way
    pub fn wait_for_callback(self, expected_state: &str, timeout: std::time::Duration) -> std::result::Result<String, String> {
        use std::io::{Read, Write as _};
        let _ = self.listener.set_nonblocking(true);
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.checked_duration_since(std::time::Instant::now());
            let Some(_remaining) = remaining else {
                return Err("HTTP_OAUTH2_TIMEOUT".to_string());
            };
            let accept = self.listener.accept();
            let Ok((mut stream, _)) = accept else {
                if std::time::Instant::now() >= deadline {
                    return Err("HTTP_OAUTH2_TIMEOUT".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
                continue;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut buffer = [0_u8; 8192];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
            let query = path.split_once('?').map(|(_, q)| q).unwrap_or_default();
            let params: std::collections::BTreeMap<String, String> = query
                .split('&')
                .filter(|pair| !pair.is_empty())
                .filter_map(|pair| {
                    let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                    Some((key.to_string(), value.replace('+', " ")))
                })
                .collect();
            let (title, message, is_error): (&str, String, bool) = if let Some(error) = params.get("error") {
                ("Authorization failed", format!("The authorization server returned an error: {error}"), true)
            } else if params.get("state").map(String::as_str) != Some(expected_state) {
                ("Authorization failed", "State mismatch — the callback did not come from this authorization session.".to_string(), true)
            } else if params.get("code").is_none() {
                ("Authorization failed", "The callback carried no authorization code.".to_string(), true)
            } else {
                ("Authorization complete", "You can return to Scripta now.".to_string(), false)
            };
            let page = render_callback_page(title, &message, is_error);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                page.len(),
                page,
            );
            let _ = stream.write_all(response.as_bytes());
            if is_error {
                if params.get("error").is_some() {
                    return Err(format!("HTTP_OAUTH2_AUTHORIZATION: {}", params.get("error").cloned().unwrap_or_default()));
                }
                return Err("HTTP_OAUTH2_AUTHORIZATION_FAILED".to_string());
            }
            return Ok(params.get("code").cloned().unwrap_or_default());
        }
    }
}

/// the interactive PKCE dance, upstream's fetchAuthorizationCodePkce minus
/// the deep-link path (scripta registers no custom URL scheme — loopback is
/// the honest path, documented divergence). `open_external` is injectable so
/// tests drive the browser step themselves.
pub fn perform_pkce_authorization(
    config: &HttpOAuth2Auth,
    secrets_to_mask: &[String],
    open_external: impl FnOnce(&str),
    callback_timeout: std::time::Duration,
) -> std::result::Result<TokenResponseData, String> {
    if config.token_url.trim().is_empty() {
        return Err("HTTP_OAUTH2_INVALID_TOKEN_URL".to_string());
    }
    if config.client_id.as_deref().unwrap_or("").trim().is_empty() {
        return Err("HTTP_OAUTH2_CLIENT_ID_REQUIRED".to_string());
    }
    let (code_verifier, code_challenge) = generate_pkce_pair();
    let state = generate_oauth_state();
    let configured_redirect = config.redirect_uri.as_deref().unwrap_or("").trim().to_string();
    // upstream: a masscode:// redirect uses the OS scheme handler instead of
    // the loopback server — scripta registers the same scheme
    if configured_redirect.starts_with("masscode://") {
        let valid = configured_redirect.strip_prefix("masscode://")
            .is_some_and(|rest| rest == "oauth/callback");
        if !valid {
            return Err("HTTP_OAUTH2_INVALID_REDIRECT_URI".to_string());
        }
        let redirect_uri = configured_redirect.clone();
        let auth_url = build_authorization_url(config, &redirect_uri, &state, &code_challenge)?;
        open_external(&auth_url);
        let code = wait_for_deep_link_callback(&state, callback_timeout)?;
        return exchange_authorization_code(config, &code, &redirect_uri, &code_verifier, secrets_to_mask);
    }
    let loopback = LoopbackCallback::start(&configured_redirect)?;
    let auth_url = build_authorization_url(config, &loopback.redirect_uri, &state, &code_challenge)?;
    let redirect_uri = loopback.redirect_uri.clone();
    open_external(&auth_url);
    let code = loopback.wait_for_callback(&state, callback_timeout)?;
    exchange_authorization_code(config, &code, &redirect_uri, &code_verifier, secrets_to_mask)
}

/// browser open through the OS handler; linux-first like the rest of scripta
pub fn open_external_url(url: &str) {
    for opener in ["xdg-open", "open"] {
        if std::process::Command::new(opener).arg(url).spawn().is_ok() {
            return;
        }
    }

}
