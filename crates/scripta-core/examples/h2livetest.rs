// live verification of forced-h2 execution through the real request pipeline
fn request_for(url: &str, protocol_version: &str) -> scripta_core::HttpRequest {
    let runtime = serde_yaml::from_str::<serde_yaml::Value>(
        &format!("transport:\n  protocolVersion: {protocol_version}\n"),
    )
    .unwrap();
    scripta_core::HttpRequest {
        id: 1,
        name: "h2 probe".into(),
        folder_id: None,
        protocol: None,
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        query: Vec::new(),
        body_type: "none".into(),
        body: None,
        form_data: Vec::new(),
        auth: scripta_core::HttpAuth::default(),
        runtime: Some(runtime),
        description: String::new(),
        path: std::path::PathBuf::new(),
        is_favorites: 0,
        is_deleted: 0,
        created_at: 0,
        updated_at: 0,
    }
}

fn main() {
    let variables = std::collections::BTreeMap::new();
    let request = request_for("https://www.cloudflare.com/cdn-cgi/trace", "http2");
    let (snapshot, _url, ms) = scripta_core::execute_http_request(&request, &variables);
    println!(
        "status: {:?}, {} bytes, {} ms, error: {:?}",
        snapshot.status,
        snapshot.body.len(),
        ms,
        snapshot.error
    );
    assert_eq!(snapshot.status, Some(200), "cloudflare trace must answer 200 over h2");
    assert!(snapshot.error.is_none());
    println!("PIPELINE-H2-PASS");

    let plain = request_for("http://example.com/", "http2");
    let (snapshot, _, _) = scripta_core::execute_http_request(&plain, &variables);
    println!("plain-http error: {:?}", snapshot.error);
    assert!(
        snapshot.error.as_deref().unwrap_or_default().contains("HTTP2_HTTPS_REQUIRED"),
        "plain http must fail HTTP2_HTTPS_REQUIRED, got {:?}",
        snapshot.error
    );
    println!("PIPELINE-H2-ERROR-PASS");
}
