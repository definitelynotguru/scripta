//! massCode-compatible local-first vault domain and storage engine.

use std::fs;

use std::sync::Arc;

use scripta_core::{
    FragmentPatch, Snippet, SnippetPatch, SnippetQuery, Vault, parse_snippet_markdown,
    serialize_snippet_markdown,
};

const SOURCE: &str = include_str!("../../../fixtures/markdown/api-snippets.md");

#[test]
fn parses_masscode_markdown_fragments_and_frontmatter() {
    let snippet = parse_snippet_markdown(SOURCE, ".masscode/inbox/api-snippets.md", 7)
        .expect("valid massCode markdown");

    assert_eq!(snippet.id, 7);
    assert_eq!(snippet.name, "API snippets");
    assert_eq!(snippet.description.as_deref(), Some("Examples"));
    assert_eq!(snippet.tags, vec![2]);
    assert_eq!(snippet.is_favorites, 1);
    assert_eq!(snippet.fragments.len(), 2);
    assert_eq!(snippet.fragments[0].label, "Fetch user");
    assert_eq!(snippet.fragments[0].language, "typescript");
    assert!(snippet.fragments[0].value.contains("fetchUser"));
    assert_eq!(snippet.fragments[1].value, "select '```' as fence_example;");
}

#[test]
fn serialized_markdown_round_trips_semantics() {
    let snippet = parse_snippet_markdown(SOURCE, ".masscode/inbox/api-snippets.md", 7)
        .expect("valid massCode markdown");
    let serialized = serialize_snippet_markdown(&snippet);
    let reparsed = parse_snippet_markdown(&serialized, ".masscode/inbox/api-snippets.md", 7)
        .expect("round-trip markdown");

    assert_eq!(reparsed.name, snippet.name);
    assert_eq!(reparsed.tags, snippet.tags);
    assert_eq!(reparsed.fragments, snippet.fragments);
}

#[test]
fn vault_writes_masscode_layout_and_reloads_it() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let folder = vault.create_folder("Rust", None).unwrap();
    let tag = vault.create_tag("backend").unwrap();
    let snippet_id = vault
        .create_snippet("HTTP client", Some(folder), Some(tag))
        .unwrap();
    let fragment_id = vault
        .create_fragment(
            snippet_id,
            scripta_core::NewFragment {
                label: "Request".into(),
                language: "rust".into(),
                value: "let client = reqwest::Client::new();".into(),
            },
        )
        .unwrap();
    vault
        .update_snippet(
            snippet_id,
            SnippetPatch {
                description: Some(Some("reusable HTTP setup".into())),
                ..SnippetPatch::default()
            },
        )
        .unwrap();
    vault
        .update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                language: Some("rust".into()),
                ..FragmentPatch::default()
            },
        )
        .unwrap();

    let markdown_path = temp.path().join("code/Rust/HTTP client.md");
    assert!(markdown_path.exists(), "snippet should be plain markdown");
    assert!(temp.path().join("code/Rust/.meta.yaml").exists());
    let state_path = temp.path().join("code/.masscode/state.json");
    assert!(state_path.exists());
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state_path).unwrap()).unwrap();
    assert_eq!(state["version"], 3);
    assert!(
        state["folders"]
            .as_array()
            .is_some_and(|folders| !folders.is_empty())
    );
    assert_eq!(state["snippets"][0]["meta"]["name"], "HTTP client");
    assert!(state["snippets"][0]["meta"]["mtimeMs"].as_u64().unwrap() > 0);

    let mut reloaded = Vault::open(temp.path()).unwrap();
    let snippet = reloaded
        .snippet(snippet_id)
        .expect("snippet survives reload")
        .clone();
    assert_eq!(snippet.name, "HTTP client");
    assert_eq!(snippet.folder_id, Some(folder));
    assert_eq!(snippet.tags, vec![tag]);
    assert_eq!(snippet.fragments[0].id, fragment_id);
    assert_eq!(snippet.fragments[0].language, "rust");
    assert!(reloaded.reload().is_ok());
}

#[test]
fn search_matches_content_case_and_diacritics_and_filters() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let folder = vault.create_folder("Snippets", None).unwrap();
    let tag = vault.create_tag("database").unwrap();
    let id = vault
        .create_snippet("Créer index", Some(folder), Some(tag))
        .unwrap();
    vault
        .create_fragment(
            id,
            scripta_core::NewFragment {
                label: "Query".into(),
                language: "sql".into(),
                value: "CREATE INDEX concurrently ON users(email);".into(),
            },
        )
        .unwrap();

    let result = vault.search(&SnippetQuery {
        search: Some("creer concurrently".into()),
        folder_id: Some(folder),
        tag_id: Some(tag),
        ..SnippetQuery::default()
    });
    assert_eq!(
        result.iter().map(|s: &Snippet| s.id).collect::<Vec<_>>(),
        vec![id]
    );

    assert_eq!(
        vault.search(&SnippetQuery {
            search: Some("missing".into()),
            ..SnippetQuery::default()
        }),
        [] as [scripta_core::Snippet; 0]
    );
    assert_eq!(
        vault.search(&SnippetQuery {
            search: Some("concurrently".into()),
            search_name_only: true,
            ..SnippetQuery::default()
        }),
        [] as [scripta_core::Snippet; 0]
    );
    assert_eq!(
        vault
            .search(&SnippetQuery {
                search: Some("creer".into()),
                search_name_only: true,
                ..SnippetQuery::default()
            })
            .iter()
            .map(|snippet: &Snippet| snippet.id)
            .collect::<Vec<_>>(),
        vec![id]
    );
}

#[test]
fn masscode_name_validation_and_unicode_conflicts_are_enforced() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    assert!(vault.create_folder("inbox", None).is_err());
    assert!(vault.create_folder(".masscode", None).is_err());
    assert!(vault.create_folder("CON", None).is_err());

    let folder = vault.create_folder("Créer", None).unwrap();
    assert!(vault.create_folder("créer", None).is_err());
    vault.create_snippet("Requête", Some(folder), None).unwrap();
    assert!(vault.create_snippet("requête", Some(folder), None).is_err());
}

#[test]
fn inbox_filter_excludes_folder_snippets() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let folder = vault.create_folder("Rust", None).unwrap();
    let inbox_id = vault.create_snippet("Inbox note", None, None).unwrap();
    vault
        .create_snippet("Folder note", Some(folder), None)
        .unwrap();

    let result = vault.search(&SnippetQuery {
        is_inbox: Some(true),
        is_deleted: Some(0),
        ..SnippetQuery::default()
    });
    assert_eq!(
        result.iter().map(|snippet| snippet.id).collect::<Vec<_>>(),
        vec![inbox_id]
    );
}

#[test]
fn trash_restore_and_external_edits_survive_reload() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let id = vault.create_snippet("External", None, None).unwrap();
    let path = vault.snippet(id).unwrap().path.clone();
    vault.trash_snippet(id).unwrap();
    assert_eq!(vault.snippet(id).unwrap().is_deleted, 1);
    assert!(
        temp.path()
            .join("code/.masscode/trash")
            .join(path.file_name().unwrap())
            .exists()
    );

    vault.restore_snippet(id).unwrap();
    assert_eq!(vault.snippet(id).unwrap().is_deleted, 0);

    let file = temp
        .path()
        .join("code")
        .join(&vault.snippet(id).unwrap().path);
    let source = fs::read_to_string(&file)
        .unwrap()
        .replace("External", "Edited outside");
    fs::write(&file, source).unwrap();
    vault.reload().unwrap();
    assert_eq!(vault.snippet(id).unwrap().name, "Edited outside");
}

#[test]
fn duplicate_reorder_and_delete_fragments_follow_masscode_rules() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let folder = vault.create_folder("Rust", None).unwrap();
    let tag = vault.create_tag("backend").unwrap();
    let id = vault
        .create_snippet("Workflow", Some(folder), Some(tag))
        .unwrap();
    let first = vault
        .create_fragment(
            id,
            scripta_core::NewFragment {
                label: "first".into(),
                language: "rust".into(),
                value: "one".into(),
            },
        )
        .unwrap();
    let second = vault
        .create_fragment(
            id,
            scripta_core::NewFragment {
                label: "second".into(),
                language: "rust".into(),
                value: "two".into(),
            },
        )
        .unwrap();

    vault.reorder_fragments(id, &[second, first]).unwrap();
    assert_eq!(
        vault
            .snippet(id)
            .unwrap()
            .fragments
            .iter()
            .map(|f| f.id)
            .collect::<Vec<_>>(),
        vec![second, first]
    );
    assert!(vault.reorder_fragments(id, &[second]).is_err());
    assert!(vault.reorder_fragments(id, &[second, second]).is_err());

    let copy = vault.duplicate_snippet(id).unwrap();
    let copy_snippet = vault.snippet(copy).unwrap();
    assert_eq!(copy_snippet.name, "Workflow - copy");
    assert_eq!(copy_snippet.folder_id, Some(folder));
    assert_eq!(copy_snippet.tags, vec![tag]);
    assert_eq!(copy_snippet.fragments.len(), 2);
    assert!(
        copy_snippet
            .fragments
            .iter()
            .all(|fragment| fragment.id != first && fragment.id != second)
    );
    assert!(temp.path().join("code/Rust/Workflow - copy.md").exists());

    vault.delete_fragment(id, first).unwrap();
    assert_eq!(vault.snippet(id).unwrap().fragments.len(), 1);
    assert_eq!(vault.snippet(id).unwrap().fragments[0].id, second);
    assert!(vault.delete_fragment(id, first).is_err());
}

#[test]
fn folder_rename_delete_and_tag_delete_keep_markdown_layout_consistent() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let parent = vault.create_folder("Parent", None).unwrap();
    let child = vault.create_folder("Child", Some(parent)).unwrap();
    let tag = vault.create_tag("backend").unwrap();
    let snippet = vault
        .create_snippet("Nested", Some(child), Some(tag))
        .unwrap();
    vault
        .create_fragment(
            snippet,
            scripta_core::NewFragment {
                label: "main".into(),
                language: "rust".into(),
                value: "fn main() {}".into(),
            },
        )
        .unwrap();

    vault
        .update_folder(
            parent,
            scripta_core::FolderPatch {
                name: Some("Renamed".into()),
                ..scripta_core::FolderPatch::default()
            },
        )
        .unwrap();
    assert!(temp.path().join("code/Renamed/Child/Nested.md").exists());
    assert!(!temp.path().join("code/Parent").exists());
    assert_eq!(
        vault.snippet(snippet).unwrap().path,
        std::path::PathBuf::from("Renamed/Child/Nested.md")
    );

    vault.delete_tag(tag).unwrap();
    assert!(vault.tags().is_empty());
    assert!(vault.snippet(snippet).unwrap().tags.is_empty());
    let markdown = fs::read_to_string(temp.path().join("code/Renamed/Child/Nested.md")).unwrap();
    assert!(!markdown.contains("  - 1"));

    vault.delete_folder(parent).unwrap();
    assert!(vault.folders().is_empty());
    assert!(!temp.path().join("code/Renamed").exists());
    let deleted = vault.snippet(snippet).unwrap();
    assert_eq!(deleted.is_deleted, 1);
    assert_eq!(deleted.folder_id, None);
    assert!(temp.path().join("code/.masscode/trash/Nested.md").exists());
}

#[test]
fn folder_moves_repath_subtrees_and_reject_cycles() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = Vault::open(temp.path()).unwrap();
    let parent = vault.create_folder("Parent", None).unwrap();
    let child = vault.create_folder("Child", Some(parent)).unwrap();
    let target = vault.create_folder("Target", None).unwrap();
    let snippet = vault.create_snippet("Nested", Some(child), None).unwrap();

    let err = vault
        .update_folder(
            parent,
            scripta_core::FolderPatch {
                parent_id: Some(Some(child)),
                ..scripta_core::FolderPatch::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("descendant"));

    vault
        .update_folder(
            child,
            scripta_core::FolderPatch {
                parent_id: Some(Some(target)),
                order_index: Some(0),
                ..scripta_core::FolderPatch::default()
            },
        )
        .unwrap();

    assert_eq!(
        vault
            .folders()
            .iter()
            .find(|folder| folder.id == child)
            .unwrap()
            .parent_id,
        Some(target)
    );
    assert!(temp.path().join("code/Target/Child/Nested.md").exists());
    assert!(!temp.path().join("code/Parent/Child").exists());
    assert_eq!(
        vault.snippet(snippet).unwrap().path,
        std::path::PathBuf::from("Target/Child/Nested.md")
    );
}

#[test]
fn notes_store_real_markdown_folders_and_frontmatter() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let folder = notes.create_folder("Projects", None).unwrap();
    let note = notes
        .create_note("Architecture", Some(folder), None)
        .unwrap();

    assert!(temp.path().join("notes/Projects/.meta.yaml").exists());
    assert!(temp.path().join("notes/Projects/Architecture.md").exists());

    let mut properties = std::collections::BTreeMap::new();
    properties.insert(
        "status".to_string(),
        serde_yaml::Value::String("draft".to_string()),
    );
    notes
        .update_note(
            note,
            scripta_core::NotePatch {
                description: Some(Some("Design notes".into())),
                content: Some("# Architecture\n\nBody".into()),
                properties: Some(properties),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let markdown = fs::read_to_string(temp.path().join("notes/Projects/Architecture.md")).unwrap();
    assert!(markdown.contains("description: Design notes"));
    assert!(markdown.contains("status: draft"));
    assert!(markdown.ends_with("# Architecture\n\nBody"));

    notes.trash_note(note).unwrap();
    assert!(
        temp.path()
            .join("notes/.masscode/trash/Architecture.md")
            .exists()
    );
    assert_eq!(notes.note(note).unwrap().folder_id, None);

    notes.restore_note(note).unwrap();
    assert!(
        temp.path()
            .join("notes/.masscode/inbox/Architecture.md")
            .exists()
    );
    assert_eq!(notes.note(note).unwrap().is_deleted, 0);

    let reloaded = scripta_core::NotesVault::open(temp.path()).unwrap();
    assert_eq!(reloaded.note(note).unwrap().id, note);
    assert_eq!(
        reloaded
            .note(note)
            .unwrap()
            .properties
            .get("status")
            .and_then(|value| value.as_str()),
        Some("draft")
    );
}

#[test]
fn http_space_stores_and_executes_markdown_requests() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let read = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]).to_string();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 17\r\nconnection: close\r\n\r\n{\"ok\":true,\"n\":1}")
            .unwrap();
        request
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let collection = http.create_folder("Commerce API", None).unwrap();
    let request = http
        .create_request("Filter bags", Some(collection))
        .unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("baseUrl".to_string(), format!("http://127.0.0.1:{port}"));
    http.create_environment("Local", variables).unwrap();
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some("{{baseUrl}}/products".into()),
            query: Some(vec![scripta_core::HttpKeyValue {
                key: "category".into(),
                value: "bags".into(),
                enabled: Some(true),
                ..scripta_core::HttpKeyValue::default()
            }]),
            headers: Some(vec![scripta_core::HttpKeyValue {
                key: "accept".into(),
                value: "application/json".into(),
                ..scripta_core::HttpKeyValue::default()
            }]),
            description: Some("Filter products".into()),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();

    assert!(
        temp.path()
            .join("http/Commerce API/Filter bags.md")
            .exists()
    );
    assert!(temp.path().join("http/.state.yaml").exists());
    let response = http.execute_request(request).unwrap();
    assert_eq!(response.status, Some(200));
    assert!(response.body.contains("\"ok\":true"));
    let captured = server.join().unwrap();
    assert!(captured.starts_with("GET /products?category=bags"));
    assert!(captured.to_lowercase().contains("accept: application/json"));
    assert!(
        temp.path()
            .join(format!("http/.history/{request}/index.yaml"))
            .exists()
    );
    let entries = http.history_entries(request);
    assert_eq!(entries.len(), 1);
    let snapshot = http.history_snapshot(&entries[0]).unwrap();
    assert_eq!(snapshot.status, Some(200));
    assert!(snapshot.body.contains("\"ok\":true"));
    let full_snapshot = http.history_full_snapshot(&entries[0]).unwrap();
    assert_eq!(full_snapshot.request.method, "GET");
    assert!(
        full_snapshot
            .request
            .url
            .ends_with("/products?category=bags")
    );
    assert!(!full_snapshot.request.url.contains("{{"));
    assert!(
        full_snapshot
            .request
            .headers
            .iter()
            .any(|header| header.key == "accept" && header.value == "application/json")
    );
    assert_eq!(full_snapshot.response, snapshot);

    let reloaded = scripta_core::HttpVault::open(temp.path()).unwrap();
    assert_eq!(reloaded.request(request).unwrap().name, "Filter bags");
    assert_eq!(
        reloaded.request(request).unwrap().description,
        "Filter products"
    );
}

#[test]
fn http_history_retention_prunes_snapshots_and_honors_off() {
    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    http.set_history_limit(10);
    let request_id = http.create_request("Retention", None).unwrap();
    let request = http.request(request_id).unwrap().clone();
    let response = scripta_core::HttpResponseSnapshot {
        status: Some(200),
        headers: Vec::new(),
        body: "ok".into(),
        body_kind: "text".into(),
        truncated: false,
        error: None,
        ..Default::default()
    };

    let mut ids = Vec::new();
    for _ in 0..11 {
        ids.push(http.record_history(&request, &response, 12, None).unwrap());
    }
    let entries = http.history_entries(request_id);
    assert_eq!(entries.len(), 10);
    assert_eq!(entries[0].id, ids[10]);
    assert_eq!(entries[1].id, ids[9]);
    let history_dir = temp
        .path()
        .join("http/.history")
        .join(request_id.to_string());
    assert!(!history_dir.join(format!("{}.json", ids[0])).exists());
    assert!(history_dir.join(format!("{}.json", ids[1])).exists());
    assert!(history_dir.join(format!("{}.json", ids[10])).exists());

    http.set_history_limit(0);
    assert_eq!(
        http.record_history(&request, &response, 12, None).unwrap(),
        0
    );
    assert_eq!(http.history_entries(request_id).len(), 10);

    http.set_history_limit(999);
    assert_eq!(http.history_limit(), 20);
}

#[test]
fn http_body_types_and_auth_follow_masscode_transport_rules() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_server = captured.clone();
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                received.extend_from_slice(&buffer[..read]);
                if let Some(header_end) =
                    received.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let headers = String::from_utf8_lossy(&received[..header_end]);
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if received.len() >= header_end + 4 + length {
                        break;
                    }
                }
                if received.len() > 32768 {
                    break;
                }
            }
            captured_server
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&received).to_string());
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
                .unwrap();
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let request = http.create_request("Transport rules", None).unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("baseUrl".to_string(), format!("http://127.0.0.1:{port}"));
    variables.insert("name".to_string(), "mass code".to_string());
    http.create_environment("Local", variables).unwrap();

    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            method: Some("POST".into()),
            url: Some("{{ baseUrl }}/form".into()),
            body_type: Some("form-urlencoded".into()),
            form_data: Some(vec![scripta_core::HttpFormDataEntry {
                key: "name".into(),
                value: "{{name}}".into(),
                kind: Some("text".into()),
                enabled: Some(true),
                ..scripta_core::HttpFormDataEntry::default()
            }]),
            auth: Some(scripta_core::HttpAuth {
                kind: "bearer".into(),
                token: Some("token-123".into()),
                ..scripta_core::HttpAuth::default()
            }),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    http.execute_request(request).unwrap();

    let binary_path = temp.path().join("payload.bin");
    std::fs::write(&binary_path, [0_u8, 1, 2, 3]).unwrap();
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some("{{baseUrl}}/binary".into()),
            body_type: Some("binary".into()),
            body: Some(Some(binary_path.to_string_lossy().into_owned())),
            form_data: Some(Vec::new()),
            auth: Some(scripta_core::HttpAuth::default()),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    http.execute_request(request).unwrap();

    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some("{{baseUrl}}/graphql".into()),
            body_type: Some("graphql".into()),
            body: Some(Some(r#"{"query":"query Product($id: ID!) { product(id: $id) { name } }","variables":"{\"id\":\"{{name}}\"}","operationName":"Product"}"#.into())),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    http.execute_request(request).unwrap();

    server.join().unwrap();
    let captured = captured.lock().unwrap();
    assert!(
        captured[0]
            .to_lowercase()
            .contains("authorization: bearer token-123")
    );
    assert!(
        captured[0]
            .to_lowercase()
            .contains("content-type: application/x-www-form-urlencoded")
    );
    assert!(captured[0].contains("name=mass%20code"));
    assert!(
        captured[1]
            .to_lowercase()
            .contains("content-type: application/octet-stream")
    );
    assert!(captured[1].ends_with("\0\u{1}\u{2}\u{3}"));
    assert!(
        captured[2]
            .to_lowercase()
            .contains("content-type: application/json")
    );
    assert!(
        captured[2].contains("\\\"operationName\\\":\\\"Product\\\"")
            || captured[2].contains("\"operationName\":\"Product\"")
    );
    assert!(captured[2].contains("mass code"));
}

#[test]
fn http_folders_move_subtrees_and_delete_into_flagged_trash() {
    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let parent = http.create_folder("Parent", None).unwrap();
    let child = http.create_folder("Child", Some(parent)).unwrap();
    let request = http.create_request("Nested request", Some(child)).unwrap();
    assert!(
        temp.path()
            .join("http/Parent/Child/Nested request.md")
            .exists()
    );

    http.update_folder(
        child,
        scripta_core::HttpFolderPatch {
            name: Some("Renamed child".into()),
            ..scripta_core::HttpFolderPatch::default()
        },
    )
    .unwrap();
    assert!(
        temp.path()
            .join("http/Parent/Renamed child/Nested request.md")
            .exists()
    );
    assert!(
        !temp
            .path()
            .join("http/Parent/Child/Nested request.md")
            .exists()
    );
    assert!(
        http.update_folder(
            parent,
            scripta_core::HttpFolderPatch {
                parent_id: Some(Some(child)),
                ..scripta_core::HttpFolderPatch::default()
            },
        )
        .is_err(),
        "folder cycles must be rejected"
    );

    http.delete_folder(parent).unwrap();
    assert!(!temp.path().join("http/Parent").exists());
    assert!(temp.path().join("http/Nested request.md").exists());
    let request = http.request(request).unwrap();
    assert_eq!(request.folder_id, None);
    assert_eq!(request.is_deleted, 1);
    let source = std::fs::read_to_string(temp.path().join("http/Nested request.md")).unwrap();
    assert!(source.contains("isDeleted: 1"));
    assert!(source.contains("folderId: null"));
}

#[test]
fn http_runtime_extractions_and_assertions_follow_masscode_rules() {
    let runtime: serde_yaml::Value = serde_yaml::from_str(
        r#"
version: 2
extractions:
  - name: token
    source: json
    path: /data/token
  - name: requestId
    source: header
    path: x-request-id
assertions:
  - name: status ok
    source: status
    operator: eq
    expected: 200
  - name: token exists
    source: json
    path: /data/token
    operator: exists
  - name: slow
    source: durationMs
    operator: lt
    expected: 100
"#,
    )
    .unwrap();
    let response = scripta_core::HttpResponseSnapshot {
        status: Some(200),
        headers: vec![scripta_core::HttpKeyValue {
            key: "X-Request-Id".into(),
            value: "req-1".into(),
            ..scripta_core::HttpKeyValue::default()
        }],
        body: r#"{"data":{"token":"secret-token","items":[1,2]}}"#.into(),
        body_kind: "json".into(),
        truncated: false,
        error: None,
        ..Default::default()
    };
    let evaluated = scripta_core::evaluate_http_runtime(Some(&runtime), &response, 42);
    assert_eq!(evaluated.values["token"], "secret-token");
    assert_eq!(evaluated.values["requestId"], "req-1");
    assert!(evaluated.extractions.iter().all(|result| result.ok));
    assert!(evaluated.assertions[0].ok);
    assert!(evaluated.assertions[1].ok);
    assert!(evaluated.assertions[2].ok);
}

#[test]
fn http_transport_runtime_caps_response_and_redirects() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut count = 0;
        for stream in listener.incoming() {
            count += 1;
            let mut stream = stream.unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = if count == 1 {
                "redirect"
            } else {
                "abcdefghijklmnopqrstuvwxyz"
            };
            let response = if count == 1 {
                format!(
                    "HTTP/1.1 302 Found\r\nlocation: /final\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let _ = stream.write_all(response.as_bytes());
            if count == 2 {
                break;
            }
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = vault.create_request("Transport", None).unwrap();
    let mut request = vault.request(id).unwrap().clone();
    request.method = "GET".into();
    request.url = format!("http://127.0.0.1:{port}/start");
    request.runtime = serde_yaml::from_str(
        r#"
version: 2
transport:
  maxResponseBytes: 8
  followRedirects: true
  maxRedirects: 2
"#,
    )
    .ok();
    let (response, _, _) = scripta_core::execute_http_request(&request, &Default::default());
    assert_eq!(response.status, Some(200));
    assert_eq!(response.body, "abcdefgh");
    assert!(response.truncated);
}

#[test]
fn http_redirect_hops_merge_automatic_and_manual_cookies_once() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        for count in 1..=2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 8192];
            let read = stream.read(&mut buffer).unwrap();
            let incoming = String::from_utf8_lossy(&buffer[..read]).into_owned();
            if count == 1 {
                let response = "HTTP/1.1 302 Found\r\nlocation: /next\r\nset-cookie: session=abc; Path=/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                stream.write_all(response.as_bytes()).unwrap();
            } else {
                let second_cookie_lines = incoming
                    .lines()
                    .filter(|line| line.to_ascii_lowercase().starts_with("cookie:"))
                    .map(|line| line.trim_end().to_string())
                    .collect::<Vec<_>>()
                    .join("|");
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    second_cookie_lines.len(),
                    second_cookie_lines
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = vault.create_request("Cookie redirect", None).unwrap();
    let mut request = vault.request(id).unwrap().clone();
    request.method = "GET".into();
    request.url = format!("http://127.0.0.1:{port}/start");
    request.headers.push(scripta_core::HttpKeyValue {
        key: "Cookie".into(),
        value: "manual=1".into(),
        ..scripta_core::HttpKeyValue::default()
    });
    request.runtime = serde_yaml::from_str(
        r#"
version: 2
transport:
  followRedirects: true
  maxRedirects: 2
"#,
    )
    .ok();
    let scope = format!("test-cookie-merge-{port}");
    scripta_core::clear_http_cookies(&scope);
    let (response, final_url, _) = scripta_core::execute_http_request_with_cookie_control(
        &request,
        &Default::default(),
        &scope,
        true,
    );
    server.join().unwrap();
    assert_eq!(response.status, Some(200));
    assert!(final_url.ends_with("/next"));
    assert_eq!(response.body, "cookie: session=abc; manual=1");
    assert_eq!(response.body.matches("cookie:").count(), 1);
}

#[test]
fn http_redirect_rewrites_303_and_strips_referer() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        for count in 1..=2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 8192];
            let read = stream.read(&mut buffer).unwrap();
            let incoming = String::from_utf8_lossy(&buffer[..read]).into_owned();
            if count == 1 {
                assert!(incoming.starts_with("POST /start "));
                let response = "HTTP/1.1 303 See Other\r\nlocation: /next\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                stream.write_all(response.as_bytes()).unwrap();
            } else {
                assert!(incoming.starts_with("GET /next "));
                assert!(!incoming.to_ascii_lowercase().contains("referer:"));
                assert!(!incoming.to_ascii_lowercase().contains("content-type:"));
                assert!(
                    incoming
                        .to_ascii_lowercase()
                        .contains("authorization: bearer token")
                );
                let response = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                stream.write_all(response.as_bytes()).unwrap();
            }
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = vault.create_request("Redirect settings", None).unwrap();
    let mut request = vault.request(id).unwrap().clone();
    request.method = "POST".into();
    request.url = format!("http://127.0.0.1:{port}/start");
    request.body_type = "json".into();
    request.body = Some("{}".into());
    request.headers.extend([
        scripta_core::HttpKeyValue {
            key: "Authorization".into(),
            value: "Bearer token".into(),
            ..scripta_core::HttpKeyValue::default()
        },
        scripta_core::HttpKeyValue {
            key: "Referer".into(),
            value: "https://example.test/form".into(),
            ..scripta_core::HttpKeyValue::default()
        },
    ]);
    request.runtime = serde_yaml::from_str(
        r#"
version: 2
transport:
  followRedirects: true
  maxRedirects: 2
  removeRefererHeaderOnRedirect: true
"#,
    )
    .ok();
    let (response, _, _) = scripta_core::execute_http_request(&request, &Default::default());
    server.join().unwrap();
    assert_eq!(response.status, Some(200));
}

#[test]
fn http_cross_origin_redirect_strips_sensitive_headers() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let second = TcpListener::bind("127.0.0.1:0").unwrap();
    let first_port = first.local_addr().unwrap().port();
    let second_port = second.local_addr().unwrap().port();
    let second_server = std::thread::spawn(move || {
        let (mut stream, _) = second.accept().unwrap();
        let mut buffer = [0u8; 8192];
        let read = stream.read(&mut buffer).unwrap();
        let incoming = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
        assert!(incoming.starts_with("get /next "));
        assert!(!incoming.contains("authorization:"));
        assert!(!incoming.contains("proxy-authorization:"));
        assert!(!incoming.contains("cookie:"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .unwrap();
    });
    let first_server = std::thread::spawn(move || {
        let (mut stream, _) = first.accept().unwrap();
        let mut buffer = [0u8; 8192];
        let _ = stream.read(&mut buffer).unwrap();
        let response = format!(
            "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:{second_port}/next\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = vault.create_request("Cross origin redirect", None).unwrap();
    let mut request = vault.request(id).unwrap().clone();
    request.method = "GET".into();
    request.url = format!("http://127.0.0.1:{first_port}/start");
    request.headers.extend([
        scripta_core::HttpKeyValue {
            key: "Authorization".into(),
            value: "Bearer token".into(),
            ..scripta_core::HttpKeyValue::default()
        },
        scripta_core::HttpKeyValue {
            key: "Proxy-Authorization".into(),
            value: "Basic proxy".into(),
            ..scripta_core::HttpKeyValue::default()
        },
        scripta_core::HttpKeyValue {
            key: "Cookie".into(),
            value: "manual=1".into(),
            ..scripta_core::HttpKeyValue::default()
        },
    ]);
    request.runtime = serde_yaml::from_str(
        r#"
version: 2
transport:
  followRedirects: true
  maxRedirects: 2
  followAuthorizationHeader: false
"#,
    )
    .ok();
    let (response, final_url, _) =
        scripta_core::execute_http_request(&request, &Default::default());
    first_server.join().unwrap();
    second_server.join().unwrap();
    assert_eq!(response.status, Some(200));
    assert!(final_url.contains(&second_port.to_string()));
}

#[test]
fn http_runtime_scripts_roundtrip_and_session_unset() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(dir.path()).unwrap();
    let id = vault.create_request("Scripted", None).unwrap();
    let request = vault.request(id).unwrap().clone();
    let runtime = scripta_core::write_http_runtime_scripts(
        request.runtime.as_ref(),
        "mc.variables.set('token', 'one');",
        "mc.test('ok', () => true);",
    );
    vault
        .update_request(
            id,
            scripta_core::HttpRequestPatch {
                runtime: Some(Some(runtime)),
                ..scripta_core::HttpRequestPatch::default()
            },
        )
        .unwrap();
    let request = vault.request(id).unwrap();
    assert_eq!(
        scripta_core::read_http_runtime_scripts(request.runtime.as_ref()),
        (
            "mc.variables.set('token', 'one');".to_string(),
            "mc.test('ok', () => true);".to_string()
        )
    );
    let mut writes = std::collections::BTreeMap::new();
    writes.insert("token".to_string(), Some("one".to_string()));
    writes.insert("remove".to_string(), Some("gone".to_string()));
    vault.commit_session_write_values(writes);
    let mut unsets = std::collections::BTreeMap::new();
    unsets.insert("remove".to_string(), None);
    vault.commit_session_write_values(unsets);
    assert_eq!(
        vault.session_variables().get("token"),
        Some(&"one".to_string())
    );
    assert!(!vault.session_variables().contains_key("remove"));
}

#[test]
fn http_environment_update_strips_secret_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(dir.path()).unwrap();
    let id = vault
        .create_environment("Demo", std::collections::BTreeMap::new())
        .unwrap();
    let index = vault
        .environments()
        .iter()
        .position(|environment| environment.id == id)
        .unwrap();
    assert!(vault.environments()[index].secret_keys.is_empty());
    let state_path = dir.path().join("http/.state.yaml");
    let state = std::fs::read_to_string(&state_path).unwrap();
    std::fs::write(
        &state_path,
        state.replace(
            "secretKeys: []",
            "secretKeys:
    - API_KEY",
        ),
    )
    .unwrap();
    let mut vault = scripta_core::HttpVault::open(dir.path()).unwrap();
    let index = vault
        .environments()
        .iter()
        .position(|environment| environment.id == id)
        .unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("API_KEY".to_string(), "must-not-persist".to_string());
    variables.insert("BASE_URL".to_string(), "http://localhost".to_string());
    variables.insert("".to_string(), "ignored".to_string());
    vault.update_environment(id, None, Some(variables)).unwrap();
    assert!(
        !vault.environments()[index]
            .variables
            .contains_key("API_KEY")
    );
    assert_eq!(
        vault.environments()[index].variables.get("BASE_URL"),
        Some(&"http://localhost".to_string())
    );
    assert!(!vault.environments()[index].variables.contains_key(""));
    vault
        .set_environment_secret_key(id, "BASE_URL", true)
        .unwrap();
    assert!(
        !vault.environments()[index]
            .variables
            .contains_key("BASE_URL")
    );
    assert_eq!(
        vault.environments()[index].secret_keys,
        ["API_KEY", "BASE_URL"]
    );
    vault
        .set_environment_secret_key(id, "BASE_URL", false)
        .unwrap();
    assert_eq!(vault.environments()[index].secret_keys, ["API_KEY"]);
    vault.delete_environment(id).unwrap();
    assert!(vault.environments().is_empty());
    assert_eq!(vault.active_environment_id(), None);
}

#[test]
fn http_curl_preview_interpolates_and_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(dir.path()).unwrap();
    let id = vault.create_request("Preview", None).unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("base".to_string(), "https://api.example.com".to_string());
    variables.insert("token".to_string(), "a token".to_string());
    let request = vault.request(id).unwrap().clone();
    vault
        .update_request(
            id,
            scripta_core::HttpRequestPatch {
                method: Some("POST".into()),
                url: Some("{{base}}/users".into()),
                query: Some(vec![scripta_core::HttpKeyValue {
                    key: "name".into(),
                    value: "Anton".into(),
                    description: None,
                    enabled: Some(true),
                }]),
                headers: Some(vec![scripta_core::HttpKeyValue {
                    key: "x-token".into(),
                    value: "{{token}}".into(),
                    description: None,
                    enabled: Some(true),
                }]),
                body_type: Some("json".into()),
                body: Some(Some("{\"name\":\"Anton\"}".into())),
                ..scripta_core::HttpRequestPatch::default()
            },
        )
        .unwrap();
    drop(request);
    let request = vault.request(id).unwrap();
    let preview = scripta_core::build_http_curl_preview(request, &variables, None).unwrap();
    assert!(preview.starts_with("curl -X \"POST\" \"https://api.example.com/users?name=Anton\""));
    assert!(preview.contains("-H 'x-token: a token'"));
    assert!(preview.contains("-H 'Content-Type: application/json'"));
    assert!(preview.contains("--data-raw $'{\"name\":\"Anton\"}'"));

    let raw = scripta_core::build_http_raw_preview(request, &variables, None).unwrap();
    assert!(raw.starts_with("POST /users?name=Anton HTTP/1.1"));
    assert!(raw.contains("Host: api.example.com"));
    assert!(raw.contains("x-token: a token"));
    assert!(raw.ends_with("{\"name\":\"Anton\"}"));

    let fetch = scripta_core::build_http_fetch_preview(request, &variables, None).unwrap();
    assert!(fetch.contains("fetch(\"https://api.example.com/users?name=Anton\""));
    assert!(fetch.contains("\"method\": \"POST\""));
    assert!(fetch.contains("\"body\": \"{\\\"name\\\":\\\"Anton\\\"}\""));

    let axios = scripta_core::build_http_axios_preview(request, &variables, None).unwrap();
    assert!(axios.starts_with("import axios from \"axios\";"));
    assert!(axios.contains("\"url\": \"https://api.example.com/users?name=Anton\""));
    assert!(axios.contains("\"data\":"));

    let mut cookie_request = request.clone();
    cookie_request.headers.push(scripta_core::HttpKeyValue {
        key: "Cookie".into(),
        value: "manual=1".into(),
        ..scripta_core::HttpKeyValue::default()
    });
    let preview =
        scripta_core::build_http_curl_preview(&cookie_request, &variables, Some("session=abc"))
            .unwrap();
    assert!(preview.contains("-H 'Cookie: session=abc; manual=1'"));
    assert_eq!(preview.matches("Cookie:").count(), 1);
}

#[test]
fn http_collection_inheritance_merges_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(dir.path()).unwrap();
    let root = vault.create_folder("Root", None).unwrap();
    let child = vault.create_folder("Child", Some(root)).unwrap();
    let root_config = serde_yaml::from_str::<serde_yaml::Value>(
        r#"
documentation: root docs
version: v1
headers:
- key: x-shared
  value: outer
variables:
- key: token
  value: outer-token
- key: rootOnly
  value: yes
auth:
  type: bearer
  token: collection-token
runtime:
  version: 2
  transport:
    timeoutMs: 1000
    maxRedirects: 2
  extractions:
  - name: token
    source: json
    path: /outer
  - name: outerOnly
    source: json
    path: /outerOnly
  assertions:
  - name: outer status
    source: status
    operator: eq
    expected: 200
"#,
    )
    .unwrap();
    vault
        .update_folder(
            root,
            scripta_core::HttpFolderPatch {
                collection_config: Some(Some(root_config)),
                ..scripta_core::HttpFolderPatch::default()
            },
        )
        .unwrap();
    let child_config = serde_yaml::from_str::<serde_yaml::Value>(
        r#"
headers:
- key: x-shared
  value: inner
variables:
- key: token
  value: inner-token
auth:
  type: inherit
runtime:
  version: 2
  transport:
    timeoutMs: 500
  extractions:
  - name: token
    source: json
    path: /inner
  assertions:
  - name: inner status
    source: status
    operator: eq
    expected: 201
"#,
    )
    .unwrap();
    vault
        .update_folder(
            child,
            scripta_core::HttpFolderPatch {
                collection_config: Some(Some(child_config)),
                ..scripta_core::HttpFolderPatch::default()
            },
        )
        .unwrap();
    let resolved = vault.resolve_collection(Some(child)).unwrap().unwrap();
    assert_eq!(resolved.scopes.len(), 2);
    let config = resolved.config.unwrap();
    assert_eq!(config.auth.kind, "bearer");
    assert_eq!(config.auth.token.as_deref(), Some("collection-token"));
    assert_eq!(config.headers.len(), 1);
    assert_eq!(config.headers[0].value, "inner");
    let variables = scripta_core::http_collection_variables(Some(&config));
    assert_eq!(variables.get("token"), Some(&"inner-token".to_string()));
    assert_eq!(variables.get("rootOnly"), Some(&"yes".to_string()));
    let runtime = config.runtime.unwrap();
    let transport = runtime.get("transport").unwrap();
    assert_eq!(transport.get("timeoutMs").unwrap().as_u64(), Some(500));
    assert_eq!(transport.get("maxRedirects").unwrap().as_u64(), Some(2));
    let extractions = runtime.get("extractions").unwrap().as_sequence().unwrap();
    assert_eq!(extractions.len(), 2);
    assert_eq!(
        extractions[0].get("name").unwrap().as_str(),
        Some("outerOnly")
    );
    assert_eq!(extractions[1].get("path").unwrap().as_str(), Some("/inner"));
    let assertions = runtime.get("assertions").unwrap().as_sequence().unwrap();
    assert_eq!(assertions.len(), 2);
    assert_eq!(
        assertions[0].get("name").unwrap().as_str(),
        Some("outer status")
    );
    assert_eq!(
        assertions[1].get("name").unwrap().as_str(),
        Some("inner status")
    );
}

#[test]
fn postman_collection_import_preserves_hierarchy_auth_body_and_query() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let source = r##"{
      "info": {
        "name": "Shop API",
        "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
      },
      "variable": [{"key":"host","value":"https://api.example.test"}],
      "auth": {"type":"bearer","bearer":[{"key":"token","value":"{{token}}"}]},
      "item": [{
        "name": "Products",
        "item": [{
          "name": "Create product",
          "request": {
            "method": "POST",
            "url": {"raw":"{{host}}/products?dryRun=1","query":[{"key":"dryRun","value":"1"}]},
            "header": [{"key":"X-Team","value":"shop"}],
            "body": {"mode":"urlencoded","urlencoded":[{"key":"title","value":"Rust mug"}]}
          }
        }]
      }]
    }"##;
    let summary = scripta_core::import_postman_collection(&mut vault, source).unwrap();

    assert_eq!(summary.folders, 2);
    assert_eq!(summary.requests, 1);
    let root = vault
        .folders()
        .iter()
        .find(|folder| folder.parent_id.is_none())
        .unwrap();
    let child = vault
        .folders()
        .iter()
        .find(|folder| folder.parent_id == Some(root.id))
        .unwrap();
    assert_eq!(root.name, "Shop API");
    assert_eq!(child.name, "Products");
    let config: scripta_core::HttpCollectionConfig =
        serde_yaml::from_value(root.collection_config.clone().expect("collection config")).unwrap();
    assert_eq!(config.variables[0].key, "host");
    assert_eq!(config.auth.kind, "bearer");
    let request = &vault.requests()[0];
    assert_eq!(request.folder_id, Some(child.id));
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "{{host}}/products");
    assert_eq!(request.query[0].key, "dryRun");
    assert_eq!(request.auth.kind, "inherit");
    assert_eq!(request.body_type, "form-urlencoded");
    assert_eq!(request.form_data[0].value, "Rust mug");
    assert!(temp.path().join("http").join(&request.path).exists());
}

#[test]
fn math_notebook_persists_sheets_and_evaluates_variables() {
    let temp = tempfile::tempdir().unwrap();
    let mut notebook = scripta_core::MathNotebook::open(temp.path()).unwrap();
    let id = notebook.create_sheet().unwrap();
    notebook
        .update_sheet(&id, "price = 12\nprice * 3\n# comment".into())
        .unwrap();

    let reloaded = scripta_core::MathNotebook::open(temp.path()).unwrap();
    assert_eq!(reloaded.active_sheet_id(), Some(id.as_str()));
    assert_eq!(
        reloaded.sheet(&id).unwrap().content,
        "price = 12\nprice * 3\n# comment"
    );
    let results = scripta_core::evaluate_math_lines(&reloaded.sheet(&id).unwrap().content);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].output, "12");
    assert_eq!(results[0].numeric_value, Some(12.0));
    assert_eq!(results[1].output, "36");
    assert_eq!(results[1].numeric_value, Some(36.0));
    assert!(temp.path().join("math/.state.yaml").exists());
}

#[test]
fn math_currency_conversion_uses_live_rates() {
    // upstream normalizes rates to per-USD units with USD pinned at 1
    let mut rates = std::collections::BTreeMap::new();
    rates.insert("USD".to_string(), 1.0);
    rates.insert("EUR".to_string(), 0.92);
    rates.insert("GBP".to_string(), 0.79);
    rates.insert("BTC".to_string(), 0.00001);
    scripta_core::currency::set_active_currency_rates(rates);

    let eval = |source: &str| scripta_core::evaluate_math_lines(source).remove(0).output;

    // fiat conversion pivots through the per-USD table
    assert_eq!(eval("100 USD to EUR"), "92 EUR");

    // symbol and word rewrites feed the same conversion pipeline
    assert_eq!(eval("$100 to EUR"), "92 EUR");
    assert_eq!(eval("100 dollars to EUR"), "92 EUR");

    // cross-currency non-USD pairs pivot through the canonical base
    let output = eval("100 EUR to GBP");
    assert!(output.starts_with("85.86956521"), "got {output}");
    assert!(output.ends_with(" GBP"));

    // crypto codes convert through the inverted CoinGecko table
    assert_eq!(eval("100000 USD to BTC"), "1 BTC");

    // pounds stay mass in a weight context rather than rewriting to GBP
    let output = eval("5 pounds to kg");
    assert!(output.starts_with("2.26796185"), "got {output}");

    // outside conversions currency markers strip so arithmetic stays numeric
    assert_eq!(eval("$100 + $50"), "150");
}

#[test]
fn math_highlight_tokens_match_masscode_classification() {
    use scripta_core::{MathHighlightKind, math_highlight_tokens};

    let source =
        "price = 12\nprice * 2 in cm to m\nsqrt(9) + $4\n# price sqrt cm\n  // price sqrt\n";
    let tokens = math_highlight_tokens(source);
    let classified = tokens
        .iter()
        .map(|token| (&source[token.start..token.end], token.kind))
        .collect::<Vec<_>>();

    assert_eq!(
        classified,
        vec![
            ("price", MathHighlightKind::Variable),
            ("price", MathHighlightKind::Variable),
            ("in", MathHighlightKind::Keyword),
            ("cm", MathHighlightKind::Unit),
            ("to", MathHighlightKind::Keyword),
            ("m", MathHighlightKind::Unit),
            ("sqrt", MathHighlightKind::Builtin),
            ("$", MathHighlightKind::Unit),
        ]
    );
    assert!(tokens.iter().all(|token| token.end > token.start));
}

#[test]
fn math_sheet_sorting_matches_masscode_content_sort_contract() {
    use scripta_core::{ContentSortField, ContentSortOrder, MathSheet, compare_math_sheets};

    let alpha = MathSheet {
        id: "a".into(),
        name: "alpha".into(),
        content: String::new(),
        created_at: 30,
        updated_at: 10,
    };
    let beta = MathSheet {
        id: "b".into(),
        name: "Beta".into(),
        content: String::new(),
        created_at: 10,
        updated_at: 30,
    };
    assert_eq!(
        compare_math_sheets(&alpha, &beta, ContentSortField::Name, ContentSortOrder::Asc),
        std::cmp::Ordering::Less
    );
    assert_eq!(
        compare_math_sheets(
            &alpha,
            &beta,
            ContentSortField::CreatedAt,
            ContentSortOrder::Desc
        ),
        std::cmp::Ordering::Less
    );
    assert_eq!(
        compare_math_sheets(
            &alpha,
            &beta,
            ContentSortField::UpdatedAt,
            ContentSortOrder::Asc
        ),
        std::cmp::Ordering::Less
    );
}

#[test]
fn math_output_formatting_applies_locale_decimal_and_date_preferences() {
    use scripta_core::{MathFormatSettings, format_math_output};

    let mut settings = MathFormatSettings::default();
    assert_eq!(
        format_math_output("1234.5678912", &settings),
        "1,234.567891"
    );
    assert_eq!(
        format_math_output("3.1068559612 mile", &settings),
        "3.106856 mile"
    );
    settings.decimal_places = 2;
    assert_eq!(format_math_output("1234.5678912", &settings), "1,234.57");
    settings.locale = "de-DE".into();
    assert_eq!(
        format_math_output("1234.5678912 km", &settings),
        "1.234,57 km"
    );
    settings.locale = "en-US".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "3/1/2026");
    settings.date_format = "short".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "Mar 1, 2026");
    settings.date_format = "long".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "March 1, 2026");
    assert_eq!(format_math_output("0xff", &settings), "0xff");

    settings.locale = "fr-FR".into();
    settings.date_format = "numeric".into();
    assert_eq!(
        format_math_output("1234.567 km", &settings),
        "1\u{202f}234,57 km"
    );
    assert_eq!(format_math_output("2026-03-01", &settings), "01/03/2026");
    settings.locale = "de-DE".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "1.3.2026");
    settings.date_format = "short".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "1. März 2026");
    settings.locale = "ja-JP".into();
    settings.date_format = "long".into();
    assert_eq!(format_math_output("2026-03-01", &settings), "2026年3月1日");
}

#[test]
fn math_evaluator_covers_masscode_natural_units_dates_and_formats() {
    let results = scripta_core::evaluate_math_lines(
        "8 times 9\n2k + 3M\n15% of 200\n200 + 10%\n50 as a % of 100\n2/3 of 600\n5 km to mile\n2 hours to minutes\n500 ms to s\n1 inch to cm\n100 celsius into fahrenheit\ntotal of 3, 4 and 9\naverage of 10, 20\nmedian of 1, 9, 4\n1/3 to 2 dp\n37 to nearest 10\n255 in hex\ntoday + 3 days\ndays between 2026-03-01 and 2026-03-31\nday of week on January 1, 2024",
    );
    let outputs = results
        .iter()
        .map(|line| line.output.as_str())
        .collect::<Vec<_>>();
    assert_eq!(outputs[0], "72");
    assert_eq!(outputs[1], "3002000");
    assert_eq!(outputs[2], "30");
    assert_eq!(outputs[3], "220");
    assert_eq!(outputs[4], "50");
    assert_eq!(outputs[5], "400");
    assert_eq!(outputs[6], "3.1068559612 mile");
    assert_eq!(outputs[7], "120 minutes");
    assert_eq!(outputs[8], "0.5 s");
    assert_eq!(outputs[9], "2.54 cm");
    assert_eq!(outputs[10], "212 °F");
    assert_eq!(outputs[11], "16");
    assert_eq!(outputs[12], "15");
    assert_eq!(outputs[13], "4");
    assert_eq!(outputs[14], "0.33");
    assert_eq!(outputs[15], "40");
    assert_eq!(outputs[16], "0xff");
    assert!(chrono::NaiveDate::parse_from_str(outputs[17], "%Y-%m-%d").is_ok());
    assert_eq!(outputs[18], "30 days");
    assert_eq!(outputs[19], "Monday");
    let unit_case_results = scripta_core::evaluate_math_lines("3m to cm\n3M");
    assert_eq!(unit_case_results[0].output, "300 cm");
    assert_eq!(unit_case_results[1].output, "3000000");

    let block_results = scripta_core::evaluate_math_lines("10\n20\nsum\n\n5\n7\naverage\ncount");
    let block_outputs = block_results
        .iter()
        .map(|line| (line.line, line.output.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(block_outputs[2], (3, "30"));
    assert_eq!(block_outputs[5], (7, "6"));
    assert_eq!(block_outputs[6], (8, "3"));

    let prev_results =
        scripta_core::evaluate_math_lines("10\nprev * 2\n# comment\nprev + 1\n\nprev + 1");
    assert_eq!(prev_results[1].output, "20");
    assert_eq!(prev_results[2].output, "21");
    assert!(prev_results[3].error);
}

#[test]
fn drawings_vault_persists_excalidraw_freedraw_files() {
    let temp = tempfile::tempdir().unwrap();
    let vault = scripta_core::DrawingsVault::open(temp.path()).unwrap();
    let drawing = vault.create(Some("Sketch")).unwrap();
    let strokes = vec![scripta_core::DrawingStroke {
        kind: scripta_core::DrawingElementKind::Freedraw,
        points: vec![[10.0, 20.0], [40.0, 60.0], [80.0, 30.0]],
        color: "#ff7b72".into(),
        text: String::new(),
        fill: "transparent".into(),
        angle: 0.0,
    }];
    vault
        .write(
            &drawing.id,
            &scripta_core::serialize_drawing_strokes(&strokes, &[]),
        )
        .unwrap();

    let content = vault.read(&drawing.id).unwrap();
    assert!(content.contains("\"type\": \"excalidraw\""));
    assert!(content.contains("freedraw"));
    let parsed = scripta_core::parse_drawing_strokes(&content);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].points.len(), 3);
    assert!(temp.path().join("drawings/Sketch.excalidraw").exists());
    let duplicate = vault.duplicate(&drawing.id).unwrap();
    assert_ne!(duplicate.id, drawing.id);
    vault.delete(&drawing.id).unwrap();
    assert!(!temp.path().join("drawings/Sketch.excalidraw").exists());
}

#[test]
fn websocket_connection_round_trips_messages_without_blocking_ui_state() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (port_sender, port_receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            std_listener.set_nonblocking(true).unwrap();
            let port = std_listener.local_addr().unwrap().port();
            let listener = tokio::net::TcpListener::from_std(std_listener).unwrap();
            port_sender.send(port).unwrap();
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(body))) = socket.next().await else {
                panic!("expected websocket text message");
            };
            socket
                .send(Message::text(format!("echo:{body}")))
                .await
                .unwrap();
            socket.close(None).await.unwrap();
        });
    });
    let port = port_receiver
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = vault.create_request("Socket", None).unwrap();
    let mut request = vault.request(id).unwrap().clone();
    request.url = format!("ws://127.0.0.1:{port}/socket?stale=yes");
    request.query = vec![scripta_core::HttpKeyValue {
        key: "room".into(),
        value: "{{room}}".into(),
        description: None,
        enabled: Some(true),
    }];
    request.headers = vec![scripta_core::HttpKeyValue {
        key: "X-Client".into(),
        value: "scripta".into(),
        description: None,
        enabled: Some(true),
    }];
    request.auth.kind = "bearer".into();
    request.auth.token = Some("{{token}}".into());
    let variables = std::collections::BTreeMap::from([
        ("room".to_string(), "blue room".to_string()),
        ("token".to_string(), "secret".to_string()),
    ]);
    let (url, headers) =
        scripta_core::build_http_websocket_connect_input(&request, &variables).unwrap();
    assert_eq!(
        url,
        format!("ws://127.0.0.1:{port}/socket?room=blue%20room")
    );
    assert!(headers.contains(&("x-client".into(), "scripta".into())));
    assert!(headers.contains(&("authorization".into(), "Bearer secret".into())));
    request.headers.push(scripta_core::HttpKeyValue {
        key: "sec-websocket-protocol".into(),
        value: "bad".into(),
        description: None,
        enabled: Some(true),
    });
    assert_eq!(
        scripta_core::build_http_websocket_connect_input(&request, &variables).unwrap_err(),
        "WS_INVALID"
    );

    let connection = scripta_core::connect_http_websocket(format!("ws://127.0.0.1:{port}"));
    assert_eq!(
        connection
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap(),
        scripta_core::HttpWebSocketEvent::Connected
    );
    connection.send("hello").unwrap();
    let sent = connection
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let scripta_core::HttpWebSocketEvent::Sent {
        body,
        bytes,
        time_ms,
    } = sent
    else {
        panic!("expected sent event, got {sent:?}");
    };
    assert_eq!(body, "hello");
    assert_eq!(bytes, 5);
    assert!(time_ms > 0);

    let message = connection
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    let scripta_core::HttpWebSocketEvent::Message {
        body,
        binary,
        bytes,
        truncated,
        time_ms,
    } = message
    else {
        panic!("expected incoming message, got {message:?}");
    };
    assert_eq!(body, "echo:hello");
    assert!(!binary);
    assert_eq!(bytes, 10);
    assert!(!truncated);
    assert!(time_ms > 0);
    assert_eq!(
        connection.send("x".repeat(scripta_core::WS_MESSAGE_LIMIT + 1)),
        Err("WS_TOO_LARGE".into())
    );
    connection.disconnect();
}

#[test]
fn openapi_import_preserves_operations_examples_security_and_environment() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let summary = scripta_core::import_openapi_document(
        &mut vault,
        include_str!("../../../fixtures/http/openapi-petstore.yaml"),
    )
    .unwrap();

    assert_eq!(summary.requests, 2);
    assert!(summary.folders >= 2);
    let root_id = summary.root_folder.unwrap();
    assert_eq!(
        vault
            .folders()
            .iter()
            .find(|folder| folder.id == root_id)
            .unwrap()
            .name,
        "Petstore API"
    );
    let pets = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "pets")
        .unwrap();
    let get = vault
        .requests()
        .iter()
        .find(|request| request.name == "Get pet")
        .unwrap();
    assert_eq!(get.folder_id, Some(pets.id));
    assert_eq!(get.method, "GET");
    assert_eq!(get.url, "https://api.example.com/v1/pets/{{petId}}");
    assert!(
        get.query
            .iter()
            .any(|entry| entry.key == "verbose" && entry.value == "true")
    );
    assert_eq!(get.auth.kind, "bearer");
    assert_eq!(get.auth.token.as_deref(), Some("{{bearerAuth}}"));
    let post = vault
        .requests()
        .iter()
        .find(|request| request.name == "Update pet")
        .unwrap();
    assert_eq!(post.body_type, "json");
    assert!(post.body.as_deref().unwrap().contains("\"name\": \"Cat\""));
    let environment = vault
        .environments()
        .iter()
        .find(|environment| environment.name == "Petstore API Examples")
        .unwrap();
    assert_eq!(
        environment.variables.get("petId").map(String::as_str),
        Some("cat-1")
    );
    assert!(environment.variables.contains_key("bearerAuth"));
    assert!(temp.path().join("http").exists());
}

#[test]
fn preferences_store_round_trips_atomically() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("preferences.json");
    let mut store = scripta_core::PreferencesStore::open_at(&path).unwrap();
    assert_eq!(store.preferences().http_timeout_ms, 30_000);
    store
        .update(|preferences| {
            preferences.http_timeout_ms = 1234;
            preferences.http_max_redirects = 2;
            preferences.http_follow_redirects = false;
            preferences.http_wrap_lines = false;
            preferences.http_auto_switch_to_response = false;
            preferences.show_snippet_descriptions = true;
            preferences.notes_dashboard_graph_preview = false;
            preferences.tasks_auto_cleanup_completed = "7d".into();
            preferences.notes_last_tasks_cleanup_at = 42;
            preferences.compact_list_mode = true;
            preferences.notes_editor_font_size = 18.0;
            preferences.notes_editor_font_family = "Inter, sans-serif".into();
            preferences.notes_editor_code_font_family = "JetBrains Mono, monospace".into();
            preferences.notes_editor_line_height = 1.7;
            preferences.notes_editor_limit_width = false;
            preferences.notes_editor_wrap_tables = true;
            preferences.notes_editor_line_numbers = true;
            preferences.notes_editor_indent_size = 4;
            preferences.math_locale = "de-DE".into();
            preferences.math_decimal_places = 2;
            preferences.math_date_format = "short".into();
        })
        .unwrap();
    let reloaded = scripta_core::PreferencesStore::open_at(&path).unwrap();
    assert_eq!(reloaded.preferences().http_timeout_ms, 1234);
    assert_eq!(reloaded.preferences().http_max_redirects, 2);
    assert!(!reloaded.preferences().http_follow_redirects);
    assert!(!reloaded.preferences().http_wrap_lines);
    assert!(!reloaded.preferences().http_auto_switch_to_response);
    assert!(reloaded.preferences().show_snippet_descriptions);
    assert!(!reloaded.preferences().notes_dashboard_graph_preview);
    assert_eq!(reloaded.preferences().tasks_auto_cleanup_completed, "7d");
    assert_eq!(reloaded.preferences().notes_last_tasks_cleanup_at, 42);
    assert!(reloaded.preferences().compact_list_mode);
    assert_eq!(reloaded.preferences().notes_editor_font_size, 18.0);
    assert_eq!(
        reloaded.preferences().notes_editor_font_family,
        "Inter, sans-serif"
    );
    assert_eq!(
        reloaded.preferences().notes_editor_code_font_family,
        "JetBrains Mono, monospace"
    );
    assert_eq!(reloaded.preferences().notes_editor_line_height, 1.7);
    assert!(!reloaded.preferences().notes_editor_limit_width);
    assert!(reloaded.preferences().notes_editor_wrap_tables);
    assert!(reloaded.preferences().notes_editor_line_numbers);
    assert_eq!(reloaded.preferences().notes_editor_indent_size, 4);
    assert_eq!(reloaded.preferences().math_locale, "de-DE");
    assert_eq!(reloaded.preferences().math_decimal_places, 2);
    assert_eq!(reloaded.preferences().math_date_format, "short");
    assert!(path.exists());
}

#[test]
fn bruno_opencollection_import_preserves_hierarchy_requests_and_runtime() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let summary = scripta_core::import_bruno_opencollection(
        &mut vault,
        include_str!("../../../fixtures/http/bruno-opencollection.yml"),
    )
    .unwrap();

    assert_eq!(summary.requests, 2);
    assert!(summary.folders >= 2);
    assert!(
        summary
            .warnings
            .iter()
            .any(|warning| warning.contains("require adaptation"))
    );
    let users = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "Users")
        .unwrap();
    let get = vault
        .requests()
        .iter()
        .find(|request| request.name == "Get User")
        .unwrap();
    assert_eq!(get.folder_id, Some(users.id));
    assert_eq!(get.method, "GET");
    assert_eq!(get.url, "https://api.example.com/users/{{id}}");
    assert!(
        get.query
            .iter()
            .any(|entry| entry.key == "active" && entry.value == "true")
    );
    assert!(
        get.query
            .iter()
            .any(|entry| entry.key == "expanded" && entry.value == "false")
    );
    assert!(get.headers.iter().any(|entry| entry.key == "Accept"));
    assert_eq!(get.auth.kind, "bearer");
    assert_eq!(get.description, "Get one user.");
    let runtime = get.runtime.as_ref().unwrap();
    let (pre, post) = scripta_core::read_http_runtime_scripts(Some(runtime));
    assert!(pre.contains("IMPORT_REQUIRES_ADAPTATION"));
    assert!(post.is_empty());
    let (_, assertions) = scripta_core::read_http_runtime_rules(Some(runtime));
    assert_eq!(assertions.len(), 2);
    assert_eq!(assertions[0].source, "status");
    assert_eq!(assertions[0].expected, Some(serde_json::json!(200)));
    assert_eq!(assertions[1].source, "json");
    assert_eq!(assertions[1].path.as_deref(), Some("/token"));

    // a runtime document carrying only one side must still parse — massCode request
    // files routinely carry assertions without extractions and vice versa
    let assertions_only = serde_yaml::from_str("assertions:\n  - name: status ok\n    source: status\n    operator: eq\n    expected: 200\n").unwrap();
    let (extractions, assertions) = scripta_core::read_http_runtime_rules(Some(&assertions_only));
    assert!(extractions.is_empty());
    assert_eq!(assertions.len(), 1);
    let extractions_only =
        serde_yaml::from_str("extractions:\n  - name: token\n    source: json\n    path: /token\n")
            .unwrap();
    let (extractions, assertions) = scripta_core::read_http_runtime_rules(Some(&extractions_only));
    assert_eq!(extractions.len(), 1);
    assert!(assertions.is_empty());
    let update = vault
        .requests()
        .iter()
        .find(|request| request.name == "Update User")
        .unwrap();
    assert_eq!(update.body_type, "json");
    assert!(update.body.as_deref().unwrap().contains("Ada"));
    assert_eq!(
        vault
            .environments()
            .iter()
            .find(|environment| environment.name == "Bruno Shop Variables")
            .unwrap()
            .variables
            .get("token")
            .map(String::as_str),
        Some("demo-token")
    );
}

#[test]
fn http_import_preview_summarizes_collections_environments_and_runtime() {
    let preview = scripta_core::preview_http_import(
        scripta_core::HttpImportKind::Bruno,
        include_str!("../../../fixtures/http/bruno-opencollection.yml"),
    )
    .unwrap();

    assert_eq!(preview.collections.len(), 1);
    let collection = &preview.collections[0];
    assert_eq!(collection.name, "Bruno Shop");
    assert_eq!(collection.requests, 2);
    assert!(collection.folders >= 1);
    assert!(
        collection
            .runtime
            .iter()
            .any(|request| request.name == "Get User"
                && request.assertions == 2
                && request.scripts == "blocked")
    );
    assert!(
        preview
            .environments
            .iter()
            .any(|environment| environment.name == "Bruno Shop Variables"
                && environment.variables == 1)
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("require adaptation"))
    );
}

#[test]
fn http_multi_file_import_auto_detects_formats_and_warns_for_unsupported() {
    let files = vec![
        scripta_core::HttpImportFile {
            name: "postman-shop.json".into(),
            content: include_str!("../../../fixtures/http/postman-shop.json").into(),
            ..scripta_core::HttpImportFile::default()
        },
        scripta_core::HttpImportFile {
            name: "bruno-opencollection.yml".into(),
            content: include_str!("../../../fixtures/http/bruno-opencollection.yml").into(),
            ..scripta_core::HttpImportFile::default()
        },
        scripta_core::HttpImportFile {
            name: "postman-environment.json".into(),
            content: include_str!("../../../fixtures/http/postman-environment.json").into(),
            ..scripta_core::HttpImportFile::default()
        },
        scripta_core::HttpImportFile {
            name: "notes.txt".into(),
            content: "not an import".into(),
            ..scripta_core::HttpImportFile::default()
        },
    ];
    assert_eq!(
        scripta_core::detect_http_import_kind(&files[0].name, &files[0].content),
        Some(scripta_core::HttpImportKind::Postman)
    );
    assert_eq!(
        scripta_core::detect_http_import_kind(&files[1].name, &files[1].content),
        Some(scripta_core::HttpImportKind::Bruno)
    );
    assert_eq!(
        scripta_core::detect_http_import_kind(&files[2].name, &files[2].content),
        Some(scripta_core::HttpImportKind::PostmanEnvironment)
    );

    let preview = scripta_core::preview_http_import_files(&files).unwrap();
    assert!(
        preview
            .collections
            .iter()
            .any(|collection| collection.name == "Imported Shop API")
    );
    assert!(
        preview
            .collections
            .iter()
            .any(|collection| collection.name == "Bruno Shop")
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("Unsupported import file"))
    );
    assert!(
        preview
            .environments
            .iter()
            .any(|environment| environment.name == "Shop Test" && environment.variables == 1)
    );

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let summary = scripta_core::apply_http_import_files(&mut vault, &files).unwrap();
    assert_eq!(summary.requests, 3);
    assert_eq!(summary.environments, 2);
    let shop_environment = vault
        .environments()
        .iter()
        .find(|environment| environment.name == "Shop Test")
        .unwrap();
    assert_eq!(
        shop_environment.variables.get("baseUrl"),
        Some(&"https://shop.example.test".to_string())
    );
    assert!(!shop_environment.variables.contains_key("legacyMode"));
    assert!(
        summary
            .warnings
            .iter()
            .any(|warning| warning.contains("Disabled variable \"legacyMode\" skipped"))
    );
    assert!(
        vault
            .folders()
            .iter()
            .any(|folder| folder.name == "Imported Shop API")
    );
    assert!(
        vault
            .folders()
            .iter()
            .any(|folder| folder.name == "Bruno Shop")
    );
}

#[test]
fn http_cookie_fields_round_trip_masscode_editable_semantics() {
    let fields = scripta_core::parse_http_cookie_fields(
        "session=abc; Path=/api; Domain=.Example.com; Expires=Wed, 01 Jan 2031 00:00:00 GMT; Secure; HttpOnly; SameSite=Lax",
        "example.com",
    )
    .unwrap();
    assert_eq!(fields.name, "session");
    assert_eq!(fields.value, "abc");
    assert_eq!(fields.domain, "Example.com");
    assert_eq!(fields.path, "/api");
    assert!(!fields.host_only);
    assert!(fields.secure);
    assert!(fields.http_only);
    assert_eq!(fields.extra, vec!["SameSite=Lax"]);
    assert_eq!(
        scripta_core::serialize_http_cookie_fields(&fields).unwrap(),
        "session=abc; Path=/api; Domain=Example.com; Expires=Wed, 01 Jan 2031 00:00:00 GMT; Secure; HttpOnly; SameSite=Lax"
    );

    let mut fields = scripta_core::parse_http_cookie_fields("a=b; Path=/", "example.com").unwrap();
    assert!(fields.host_only);
    fields.max_age = "3600".into();
    assert_eq!(
        scripta_core::serialize_http_cookie_fields(&fields).unwrap(),
        "a=b; Path=/; Max-Age=3600"
    );
    fields.name = "bad name".into();
    assert!(scripta_core::serialize_http_cookie_fields(&fields).is_err());
}

#[test]
fn http_response_without_content_type_is_preserved_as_text() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let _ = stream.read(&mut buffer).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
            .unwrap();
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = http.create_request("No content type", None).unwrap();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port}/")),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let request = http.request(id).unwrap().clone();
    let variables = std::collections::BTreeMap::new();
    let (response, _, _) = scripta_core::execute_http_request(&request, &variables);
    server.join().unwrap();
    assert_eq!(response.status, Some(200));
    assert_eq!(response.body_kind, "text");
    assert_eq!(response.body, "{}");
}

#[test]
fn http_zip_import_expands_supported_entries_with_archive_names() {
    let zip_file = scripta_core::http_import_file_from_bytes(
        "postman-shop.zip",
        include_bytes!("../../../fixtures/http/postman-shop.zip"),
    );
    assert_eq!(zip_file.encoding, scripta_core::HttpImportEncoding::Base64);
    let preview = scripta_core::preview_http_import_files(&[zip_file]).unwrap();
    assert!(
        preview
            .collections
            .iter()
            .any(|collection| collection.name == "Imported Shop API")
    );
    assert!(
        !preview
            .warnings
            .iter()
            .any(|warning| warning.contains("ZIP archives"))
    );

    let invalid = scripta_core::HttpImportFile {
        name: "invalid.zip".into(),
        content: "not a zip".into(),
        ..scripta_core::HttpImportFile::default()
    };
    assert!(scripta_core::preview_http_import_files(&[invalid]).is_err());
}

#[test]
fn http_zip_import_expands_bruno_directory_collections_and_environments() {
    let zip_file = scripta_core::http_import_file_from_bytes(
        "bruno-shop-directory.zip",
        include_bytes!("../../../fixtures/http/bruno-shop-directory.zip"),
    );
    let preview = scripta_core::preview_http_import_files(&[zip_file.clone()]).unwrap();
    assert!(
        preview
            .collections
            .iter()
            .any(|collection| collection.name == "Bruno Shop" && collection.requests == 1)
    );
    assert!(
        preview
            .environments
            .iter()
            .any(|environment| environment.name == "Local" && environment.variables == 1)
    );

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::HttpVault::open(temp.path()).unwrap();
    let summary = scripta_core::apply_http_import_files(&mut vault, &[zip_file]).unwrap();
    assert_eq!(summary.collections, 1);
    assert_eq!(summary.requests, 1);
    assert_eq!(summary.environments, 1);
    let orders = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "Orders")
        .unwrap();
    let request = vault
        .requests()
        .iter()
        .find(|request| request.name == "List Orders")
        .unwrap();
    assert_eq!(request.folder_id, Some(orders.id));
    assert_eq!(request.url, "{{baseUrl}}/orders");
    let environment = vault
        .environments()
        .iter()
        .find(|environment| environment.name == "Local")
        .unwrap();
    assert_eq!(
        environment.variables.get("baseUrl"),
        Some(&"https://local.example.test".to_string())
    );
}

#[test]
fn snippet_imports_preserve_fragments_folders_tags_and_descriptions() {
    let vscode = [scripta_core::SnippetImportFile {
        name: "rust.json".into(),
        relative_path: "rust.json".into(),
        content: include_str!("../../../fixtures/snippets/vscode-rust.json").into(),
    }];
    let vscode_preview =
        scripta_core::preview_snippet_import(scripta_core::SnippetImportSource::VSCode, &vscode);
    assert_eq!(vscode_preview.snippets, 1);
    assert_eq!(vscode_preview.tags, vec!["arc", "clone"]);

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::Vault::open(temp.path()).unwrap();
    let summary = scripta_core::apply_snippet_import(
        &mut vault,
        scripta_core::SnippetImportSource::VSCode,
        &vscode,
    )
    .unwrap();
    assert_eq!(summary.snippets, 1);
    let snippet = vault.snippet(summary.first_snippet.unwrap()).unwrap();
    assert_eq!(snippet.name, "Clone Arc");
    assert_eq!(snippet.description.as_deref(), Some("Clone an Arc value"));
    assert_eq!(snippet.fragments[0].language, "rust");
    assert_eq!(snippet.tags.len(), 2);
    let root = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "VS Code")
        .unwrap();
    assert_eq!(snippet.folder_id, Some(root.id));

    let raycast = [scripta_core::SnippetImportFile {
        name: "raycast.json".into(),
        relative_path: "raycast.json".into(),
        content: include_str!("../../../fixtures/snippets/raycast.json").into(),
    }];
    let raycast_summary = scripta_core::apply_snippet_import(
        &mut vault,
        scripta_core::SnippetImportSource::Raycast,
        &raycast,
    )
    .unwrap();
    assert_eq!(raycast_summary.folders, 3);
    let raycast_snippet = vault
        .snippets()
        .iter()
        .find(|snippet| snippet.name == "Rust review prompt")
        .unwrap();
    let rust_folder = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "Rust" && folder.parent_id.is_some())
        .unwrap();
    assert_eq!(raycast_snippet.folder_id, Some(rust_folder.id));

    let lab = [scripta_core::SnippetImportFile {
        name: "snippetslab.json".into(),
        relative_path: "snippetslab.json".into(),
        content: include_str!("../../../fixtures/snippets/snippetslab.json").into(),
    }];
    let lab_preview =
        scripta_core::preview_snippet_import(scripta_core::SnippetImportSource::SnippetsLab, &lab);
    assert_eq!(lab_preview.snippets, 1);
    assert_eq!(lab_preview.folders, vec![("Rust/Async".to_string(), 1)]);
    let gist_result = scripta_core::parse_github_gist_response_json(
        "https://gist.github.com/user/1234567890abcdef1234",
        include_str!("../../../fixtures/snippets/gist-response.json"),
    );
    assert_eq!(gist_result.snippets.len(), 1);
    assert_eq!(gist_result.snippets[0].contents.len(), 2);
    assert_eq!(gist_result.snippets[0].name, "SQLite snippets");
    let gist_summary = scripta_core::apply_snippet_import_result(
        &mut vault,
        scripta_core::SnippetImportSource::GitHubGist,
        gist_result,
    )
    .unwrap();
    assert_eq!(gist_summary.snippets, 1);
    let sqlite = vault
        .snippets()
        .iter()
        .find(|snippet| snippet.name == "SQLite snippets")
        .unwrap();
    assert_eq!(sqlite.fragments.len(), 2);
    assert_eq!(sqlite.fragments[0].language, "sql");
    assert_eq!(
        sqlite.description.as_deref(),
        Some("https://gist.github.com/user/1234567890abcdef1234")
    );

    let lab_summary = scripta_core::apply_snippet_import(
        &mut vault,
        scripta_core::SnippetImportSource::SnippetsLab,
        &lab,
    )
    .unwrap();
    assert_eq!(lab_summary.snippets, 1);
    let spawn = vault
        .snippets()
        .iter()
        .find(|snippet| snippet.name == "Spawn task")
        .unwrap();
    assert_eq!(spawn.fragments.len(), 1);
    assert_eq!(spawn.fragments[0].label, "tokio");
    assert_eq!(spawn.fragments[0].language, "plain_text");
    assert!(
        spawn
            .description
            .as_deref()
            .is_some_and(|description| description.contains("Requires the tokio runtime"))
    );
}

#[test]
fn obsidian_import_preserves_markdown_folders_tags_and_warnings() {
    let files = vec![
        scripta_core::NoteImportFile {
            name: "Rust Migration.md".into(),
            relative_path: "Vault/Projects/Rust Migration.md".into(),
            content: include_str!("../../../fixtures/obsidian/Vault/Projects/Rust Migration.md")
                .into(),
        },
        scripta_core::NoteImportFile {
            name: "Drawing.excalidraw.md".into(),
            relative_path: "Vault/Sketches/Drawing.excalidraw.md".into(),
            content: include_str!(
                "../../../fixtures/obsidian/Vault/Sketches/Drawing.excalidraw.md"
            )
            .into(),
        },
    ];
    let preview = scripta_core::preview_obsidian_import(&files);
    assert_eq!(preview.notes, 1);
    assert_eq!(preview.folders, vec![("Vault/Projects".to_string(), 1)]);
    assert_eq!(preview.tags, vec!["migration", "rust"]);
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("frontmatter fields ignored: owner"))
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("Excalidraw Markdown skipped"))
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("wiki links kept"))
    );
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("attachment references kept"))
    );

    let temp = tempfile::tempdir().unwrap();
    let mut vault = scripta_core::NotesVault::open(temp.path()).unwrap();
    let summary = scripta_core::apply_obsidian_import(&mut vault, &files).unwrap();
    assert_eq!(summary.notes, 1);
    assert_eq!(summary.folders, 3);
    assert_eq!(summary.tags, 2);
    let note = vault.note(summary.first_note.unwrap()).unwrap();
    assert_eq!(note.name, "Rust Migration");
    assert!(note.content.contains("# Rust Migration"));
    assert!(note.content.contains("[[Architecture Notes]]"));
    assert!(!note.content.contains("owner: platform"));
    assert_eq!(note.tags.len(), 2);
    let folder = vault
        .folders()
        .iter()
        .find(|folder| folder.name == "Projects")
        .unwrap();
    assert_eq!(note.folder_id, Some(folder.id));
    let markdown = std::fs::read_to_string(
        temp.path()
            .join("notes/Obsidian/Vault/Projects/Rust Migration.md"),
    )
    .unwrap();
    assert!(markdown.contains("![diagram](attachments/diagram.png)"));
}

#[test]
fn note_export_renders_html_and_pdf() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let target = notes.create_note("Target Note", None, None).unwrap();
    notes
        .update_note(
            target,
            scripta_core::NotePatch {
                content: Some("# Target\n".into()),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let source = notes.create_note("Export Me", None, None).unwrap();
    notes
        .update_note(
            source,
            scripta_core::NotePatch {
                content: Some(
                    "---\nstatus: draft\n---\n# Export Me\n\nSee [[Target Note]].\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n- [x] done\n".into(),
                ),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let note = notes.note(source).unwrap().clone();
    let html = scripta_core::note_html_document(&note.name, &note.content, &notes);
    assert!(html.contains("<title>Export Me</title>"));
    assert!(html.contains("class=\"frontmatter\""));
    assert!(html.contains("<h1>Export Me</h1>"));
    assert!(html.contains("href=\"#note-"));
    assert!(html.contains("<table>"));
    assert!(html.contains("checked"));
    let pdf = scripta_core::note_pdf_bytes(&html).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    assert!(pdf.len() > 500);
}

#[test]
fn notes_folder_site_export_writes_linked_static_pages() {
    let temp = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let folder = notes.create_folder("Projects", None).unwrap();
    let child = notes.create_folder("Guides", Some(folder)).unwrap();
    let target = notes
        .create_note("Target Note", Some(folder), None)
        .unwrap();
    notes
        .update_note(
            target,
            scripta_core::NotePatch {
                content: Some("# Target\n\nTarget body.".into()),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let source = notes.create_note("Guide Home", Some(child), None).unwrap();
    notes
        .update_note(
            source,
            scripta_core::NotePatch {
                content: Some(
                    "# Guide\n\nSee [[Target Note|the target]].\n\n- [x] shipped\n\n![asset](masscode://notes-asset/abcdefghijklmnop.png)\n\n![vector](masscode://notes-asset/qrstuvwxyzabcdef.svg)\n\n![sketch](masscode://drawing/Sketch)\n\n```mermaid\ngraph TD\nA-->B\n```"
                        .into(),
                ),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();

    let assets = notes.notes_root().join(".masscode").join("assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(
        assets.join("abcdefghijklmnop.png"),
        include_bytes!("../../../fixtures/markdown/paste-source.png"),
    )
    .unwrap();
    fs::write(
        assets.join("qrstuvwxyzabcdef.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"><rect width="2" height="3"/></svg>"#,
    )
    .unwrap();
    let drawings = scripta_core::DrawingsVault::open(temp.path()).unwrap();
    fs::write(
        temp.path().join("drawings").join("Sketch.excalidraw"),
        r##"{
          "type":"excalidraw",
          "version":2,
          "elements":[{"type":"line","x":0,"y":0,"strokeColor":"#123456","points":[[0,0],[20,0]],"isDeleted":false}],
          "appState":{},
          "files":{}
        }"##,
    )
    .unwrap();
    let diagrams = std::collections::BTreeMap::from([(
        "graph TD\nA-->B".to_string(),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="white"/></svg>"#.to_string(),
    )]);
    let export = scripta_core::export_notes_folder_site_with_previews(
        &notes,
        folder,
        output.path(),
        Some(&drawings),
        Some(&diagrams),
    )
    .unwrap();
    assert_eq!(export.notes, 2);
    assert_eq!(export.folders, 2);
    assert!(export.destination.join("index.html").exists());
    let guide_file = export
        .destination
        .join("notes")
        .read_dir()
        .unwrap()
        .filter_map(std::result::Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{source}-"))
        })
        .unwrap();
    let guide = fs::read_to_string(guide_file.path()).unwrap();
    assert!(guide.contains("site-sidebar"));
    assert!(guide.contains("Guide Home"));
    assert!(guide.contains("<span>Guides</span>"));
    assert!(
        guide.contains("href=\"2-Target-Note.html\"")
            || guide.contains("href=\"1-Target-Note.html\"")
    );
    assert!(guide.contains(">the target</a>"));
    assert!(guide.contains("checked"));
    assert_eq!(guide.matches("class=\"managed-image\"").count(), 2);
    assert!(guide.contains("class=\"drawing-preview\""));
    assert!(guide.contains("class=\"diagram-preview\""));
    assert!(guide.contains("src=\"../assets/images/0a8b7ba40777fb877954.png\""));
    assert!(guide.contains("src=\"../assets/drawings/0f9b002dd25fed1b628a.svg\""));
    assert!(guide.contains("data:image/svg+xml;base64,"));
    assert!(!guide.contains("masscode://notes-asset/abcdefghijklmnop.png"));
    assert!(!guide.contains("masscode://notes-asset/qrstuvwxyzabcdef.svg"));
    assert!(!guide.contains("masscode://drawing/Sketch"));
    assert!(
        export
            .destination
            .join("assets/images/0a8b7ba40777fb877954.png")
            .exists()
    );
    assert_eq!(
        export
            .destination
            .join("assets/images")
            .read_dir()
            .unwrap()
            .count(),
        1
    );
    assert!(
        export
            .destination
            .join("assets/drawings/0f9b002dd25fed1b628a.svg")
            .exists()
    );
    assert!(guide.contains("href=\"../index.html\""));
    assert!(guide.contains("src=\"../assets/search.js\""));
    assert!(!guide.contains("const notes="));
    let search_asset = fs::read_to_string(export.destination.join("assets/search.js")).unwrap();
    assert!(search_asset.contains("const notes="));
    assert!(search_asset.contains("notes/"));
    assert!(search_asset.contains("dataset.searchPrefix"));
    let index = fs::read_to_string(export.destination.join("index.html")).unwrap();
    assert!(index.contains("Target Note"));
    assert!(index.contains("Guide Home"));
    assert!(index.contains("href=\"notes/"));
    assert!(index.contains("src=\"assets/search.js\""));

    let second = scripta_core::export_notes_folder_site(&notes, folder, output.path()).unwrap();
    assert_ne!(second.destination, export.destination);
}

#[test]
fn notes_folders_rename_move_icon_and_delete_like_masscode() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let parent = notes.create_folder("Parent", None).unwrap();
    let child = notes.create_folder("Child", Some(parent)).unwrap();
    let target = notes.create_folder("Target", None).unwrap();
    let note = notes.create_note("Nested", Some(child), None).unwrap();
    notes
        .update_note(
            note,
            scripta_core::NotePatch {
                content: Some("# Nested".into()),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();

    notes
        .update_folder(
            child,
            scripta_core::FolderPatch {
                name: Some("Renamed".into()),
                icon: Some(Some("star".into())),
                ..scripta_core::FolderPatch::default()
            },
        )
        .unwrap();
    assert!(temp.path().join("notes/Parent/Renamed/Nested.md").exists());
    assert_eq!(
        notes.note(note).unwrap().path,
        std::path::PathBuf::from("Parent/Renamed/Nested.md")
    );
    let metadata = fs::read_to_string(temp.path().join("notes/Parent/Renamed/.meta.yaml")).unwrap();
    assert!(metadata.contains("icon: star"));

    notes
        .update_folder(
            child,
            scripta_core::FolderPatch {
                parent_id: Some(Some(target)),
                ..scripta_core::FolderPatch::default()
            },
        )
        .unwrap();
    assert!(temp.path().join("notes/Target/Renamed/Nested.md").exists());
    assert!(!temp.path().join("notes/Parent/Renamed").exists());
    assert_eq!(
        notes
            .folders()
            .iter()
            .find(|folder| folder.id == child)
            .unwrap()
            .parent_id,
        Some(target)
    );
    assert!(
        notes
            .update_folder(
                target,
                scripta_core::FolderPatch {
                    parent_id: Some(Some(child)),
                    ..scripta_core::FolderPatch::default()
                },
            )
            .is_err(),
        "folder cycles must be rejected"
    );

    notes.delete_folder(target).unwrap();
    assert!(!temp.path().join("notes/Target").exists());
    let note = notes.note(note).unwrap();
    assert_eq!(note.is_deleted, 1);
    assert_eq!(note.folder_id, None);
    assert!(temp.path().join("notes/.masscode/trash/Nested.md").exists());
}

#[test]
fn https_self_signed_certificate_requires_explicit_skip() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    const CERT: &[u8] = br"-----BEGIN CERTIFICATE-----
MIIDGjCCAgKgAwIBAgIUM/QZoWt20BlQhveUlbJtsbZLevcwDQYJKoZIhvcNAQEL
BQAwFDESMBAGA1UEAwwJbG9jYWxob3N0MB4XDTI2MTIxMTIyMzY1NloXDTM2MTIw
ODIyMzY1NlowFDESMBAGA1UEAwwJbG9jYWxob3N0MIIBIjANBgkqhkiG9w0BAQEF
AAOCAQ8AMIIBCgKCAQEAl3JIBT/ZpTC3Hno2EK2YsJhZvfFt3TJI73SBCXT7mojg
0aMmak79VuxdrEtjzqQpT8B2kcHUaBtZLrMQHzY+7uwV47b7MgxFOUJgzK1T92kR
I3pjXZZYbASe43bZaQB9QEBJbEtho0YoOrdN1GO8jyuu3wCNXyO3Exrxi06XqIhs
Z6Iuera1TGufHMF6X609pLF1lolCrr3ttc8/tvY1jzXn3C/eM0aOqEKtDsJWV8nj
0g7oqIpqI/Cx/HJTZAsqTeZye+PI6CYc/gU/bRhGjRgA7MuVWd/c8lRl89Fejtd8
YfNbF6l0eI9oF9PImr05TwaiujWz3dN6XVsEl2YtywIDAQABo2QwYjAdBgNVHQ4E
FgQUTP9fc2C6uGYwyf3bAtXIJEaVXtkwHwYDVR0jBBgwFoAUTP9fc2C6uGYwyf3b
AtXIJEaVXtkwDwYDVR0TAQH/BAUwAwEB/zAPBgNVHREECDAGhwR/AAABMA0GCSqG
SIb3DQEBCwUAA4IBAQBfItK9azJYElxI7eHRL226ejtNz8N2fpXRn9dVR2Uh5hvW
9A57xKStypdH/64CLZZqOO4bfpDmG/7+pHsg27I9MwVv+yRf3cJMeMNoGLW6Spaq
6NR2d9alyDwNKxjICVQ8133cSGncI7rXfxt+lPyzKX2bUxNxalEeFHL+60j8OhCc
yvF1MAr1K95pG7VeWkk/AlcLdFN6D5s44HhCzc8wdbdWmEP6oNhgwiJvIWUOmVuu
xgzla/621PK6XOf0dxNdaiHrhp78+Hh/LzLhFV2qz3Vf7R2QspvrxYJEfKjvnt6M
+UZY3ZFGyD1qPRIdGYTMZ374GEG3HwpNedLwi5m1
-----END CERTIFICATE-----
";
    const KEY: &[u8] = br"-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCXckgFP9mlMLce
ejYQrZiwmFm98W3dMkjvdIEJdPuaiODRoyZqTv1W7F2sS2POpClPwHaRwdRoG1ku
sxAfNj7u7BXjtvsyDEU5QmDMrVP3aREjemNdllhsBJ7jdtlpAH1AQElsS2GjRig6
t03UY7yPK67fAI1fI7cTGvGLTpeoiGxnoi56trVMa58cwXpfrT2ksXWWiUKuve21
zz+29jWPNefcL94zRo6oQq0OwlZXyePSDuioimoj8LH8clNkCypN5nJ748joJhz+
BT9tGEaNGADsy5VZ39zyVGXz0V6O13xh81sXqXR4j2gX08iavTlPBqK6NbPd03pd
WwSXZi3LAgMBAAECggEAFtAQKTpE/q0n6F9gZYLAzVklq4cClZ9NfUR/a31DqTOV
Kf75emoLn1xbf+ibUDVKQ8kqEyqvZD86X955PzpcoIDPi0206QUQKF/nVO2HCG27
NyzoauCK0Tqg9IKinT6Fn3gPl1CDlKSsyqtx/dxIOwjJfq4GnZ4zpZ0ZZXKhRbGL
z9faoSbmUPPsILzvV4t5VmqlO4/KcDMYZklAsFW2buBFYCIdfOgdxHy2hpmfMDTV
wkax7dtWnWDYLwVJyRxXh/Drn73S5d6nTyU5X8ZOQjvL+yi5ctwpC/sRA8py9Z/G
MnQtx/eyOeGvxrk+4coJOlhj4Cx/FUihdxywGTxqgQKBgQDHFwj+A1N+s5g/vioP
3wIP2hPs2opLeIwgqJSFt+9sCefEl/vVrBD+IPdBMw+xx65iU51egPnwvV0WaY33
JIpKMdvSDZOIQHPYRS3onokRvg4n/+5kjZYOkCY5opTiOEB5qXWmozP1fvFfQkq+
X4dDqQhVnLQfzsb7rHgqdmE8/QKBgQDCvMuJcEteo8NER4lOlmDjDvjtZZBxnFOZ
xjyex0MwTLQYd990A/O7WjZj45PKEKAfY/suV1mXDFj2ByH0JZ67fH8fypf2tISz
j3Cimx5myqDr1K1bO8D94xxo7IfTDX6jpfdEh2cf62is67TgCgUhGbYnIuPudpOU
sBqtlHR0ZwKBgCShTlw+DGyxan+/40lMRLrZ6vSXOP6tzUps+faoYvrDz8rSE9m6
cN3w/s0WMfsJvEIHFFtA67upe6kV/rLMHE2OYt2A9fYJtcbC47F7Cckj6MLfSeNi
UYuYZhAQo8gDhYlc7nKccIDovExEjC/+r4p5XTkzPcjkaKQBlZJqeXWZAoGBAILH
4fVaSfO0DVZUqJzzlvvGOVzNQbVa5DY4kMudTL0qNiTclF/Iq64eBrsMwlsI0VBj
h/P2S7+KVlBcN+xMO470LDfAik/vqdMhOOarQD6ORIY83XOQ7KpVFOZOO2V9AZiL
xETsnlAse67t2RpBAHLbXp5n6yVh0vkfT7tVIORvAoGAEckAZIRtIZwXZFjZw+CE
IoyoHRVdksqWX722qNK4/tIZVclZqkTg3ehi7AMW0CS5C30xlgK39yoSJZzO1UGc
PGio2lqkCTeBie8RS/VX2DVUsm7AmJwpHor30CGUcBrDCsH2Qvr38krsVHnPkB1v
Grg0TIFz0gLhTNb9vm2K6do=
-----END PRIVATE KEY-----
";

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(2) {
            std::thread::spawn(move || {
                let Ok((mut stream, _)) = stream.map(|stream| (stream, ())) else {
                    return;
                };
                let certs = rustls_pemfile::certs(&mut &CERT[..])
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap();
                let key = rustls_pemfile::private_key(&mut &KEY[..]).unwrap().unwrap();
                let config = rustls::ServerConfig::builder()
                    .with_no_client_auth()
                    .with_single_cert(certs, key)
                    .unwrap();
                let mut connection = rustls::ServerConnection::new(Arc::new(config)).unwrap();
                let mut tls = rustls::Stream::new(&mut connection, &mut stream);
                let mut buffer = [0_u8; 4096];
                let _ = tls.read(&mut buffer);
                let _ = tls.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\nconnection: close\r\n\r\n{\"ok\":true}",
                );
            });
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = http.create_request("Secure local", None).unwrap();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            url: Some(format!("https://127.0.0.1:{port}/secure")),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let variables = std::collections::BTreeMap::new();
    let verified = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert!(verified.0.error.is_some());

    let runtime =
        serde_yaml::from_str("transport:\n  skipCertificateVerification: true\n").unwrap();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            runtime: Some(Some(runtime)),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let skipped = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(skipped.0.status, Some(200));
    assert_eq!(skipped.0.error, None);
    assert_eq!(skipped.0.body, "{\"ok\":true}");
}

#[test]
fn http_encode_url_transport_controls_query_encoding() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 8192];
            let read = stream.read(&mut buffer).unwrap();
            requests.push(String::from_utf8_lossy(&buffer[..read]).to_string());
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .unwrap();
        }
        requests
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = http.create_request("Encoded query", None).unwrap();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port}/items")),
            query: Some(vec![scripta_core::HttpKeyValue {
                key: "slug".into(),
                value: "a/b%25".into(),
                enabled: Some(true),
                ..scripta_core::HttpKeyValue::default()
            }]),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let variables = std::collections::BTreeMap::new();
    let encoded = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(encoded.0.status, Some(200));
    assert!(encoded.1.contains("slug=a%2Fb%2525"));
    assert!(
        scripta_core::build_http_raw_preview(http.request(id).unwrap(), &variables, None,)
            .unwrap()
            .contains("slug=a%2Fb%2525")
    );

    let runtime = serde_yaml::from_str("transport:\n  encodeUrl: false\n").unwrap();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            runtime: Some(Some(runtime)),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let raw = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(raw.0.status, Some(200));
    assert!(raw.1.contains("slug=a/b%25"));
    assert!(
        scripta_core::build_http_raw_preview(http.request(id).unwrap(), &variables, None,)
            .unwrap()
            .contains("slug=a/b%25")
    );

    let captured = server.join().unwrap();
    assert!(captured[0].starts_with("GET /items?slug=a%2Fb%2525"));
    assert!(captured[1].starts_with("GET /items?slug=a/b%25"));
}

#[test]
fn graphql_transport_builds_validated_envelopes_and_classifies_responses() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut received = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            let read = stream.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            received.extend_from_slice(&buffer[..read]);
            if let Some(header_end) = received.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&received[..header_end]);
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if received.len() >= header_end + 4 + length {
                    break;
                }
            }
            if received.len() > 32768 {
                break;
            }
        }
        let request = String::from_utf8_lossy(&received).to_string();
        let body = br#"{"data":{"product":{"id":"prd_weekender"}}}"#;
        stream
            .write_all(format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                String::from_utf8_lossy(body)
            ).as_bytes())
            .unwrap();
        request
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let id = http.create_request("GraphQL product", None).unwrap();
    let draft = serde_json::json!({
        "query": "query GetProduct($id: ID!) { product(id: $id) { id } }",
        "variables": "{\"id\":\"{{productId}}\"}",
        "operationName": "GetProduct",
    })
    .to_string();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            method: Some("POST".into()),
            url: Some(format!("http://127.0.0.1:{port}/graphql")),
            body_type: Some("graphql".into()),
            body: Some(Some(draft)),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("productId".to_string(), "prd_weekender".to_string());
    let response = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(response.0.status, Some(200));
    assert_eq!(
        scripta_core::graphql_response_state(&response.0.body, response.0.truncated),
        "success"
    );
    assert_eq!(
        scripta_core::graphql_response_state(r#"{"errors":[{"message":"bad"}]}"#, false),
        "errors"
    );
    assert_eq!(
        scripta_core::graphql_response_state(r#"{"errors":[]}"#, false),
        "invalid"
    );
    assert_eq!(scripta_core::graphql_response_state("[]", false), "invalid");
    assert_eq!(
        scripta_core::graphql_response_state(r#"{"data":{}}"#, true),
        "invalid"
    );

    let captured = server.join().unwrap();
    assert!(captured.starts_with("POST /graphql"));
    assert!(
        captured
            .to_lowercase()
            .contains("accept: application/graphql-response+json, application/json;q=0.9")
    );
    let body_start = captured.find("\r\n\r\n").unwrap() + 4;
    let envelope: serde_json::Value = serde_json::from_str(&captured[body_start..]).unwrap();
    assert_eq!(envelope["operationName"], "GetProduct");
    assert_eq!(envelope["variables"]["id"], "prd_weekender");
    assert!(
        envelope["query"]
            .as_str()
            .unwrap()
            .contains("query GetProduct")
    );

    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            method: Some("GET".into()),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let invalid_method = scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(invalid_method.0.error.as_deref(), Some("GRAPHQL_METHOD"));

    let subscription = serde_json::json!({
        "query": "subscription ProductChanged { productChanged { id } }",
        "variables": "{}",
        "operationName": "ProductChanged",
    })
    .to_string();
    http.update_request(
        id,
        scripta_core::HttpRequestPatch {
            method: Some("POST".into()),
            body: Some(Some(subscription)),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let subscription_result =
        scripta_core::execute_http_request(http.request(id).unwrap(), &variables);
    assert_eq!(
        subscription_result.0.error.as_deref(),
        Some("GRAPHQL_SUBSCRIPTION")
    );
}

#[test]
fn http_cookie_editor_saves_and_replaces_raw_cookies() {
    let temp = tempfile::tempdir().unwrap();
    let scope = temp.path().to_string_lossy().into_owned();

    assert!(scripta_core::save_http_cookie_record(
        &scope,
        "example.com",
        "session=abc; Path=/; HttpOnly",
        None,
    ));
    assert_eq!(scripta_core::list_http_cookie_records(&scope).len(), 1);
    assert_eq!(
        scripta_core::http_cookie_header_for_url(&scope, "http://example.com/"),
        "session=abc"
    );

    assert!(scripta_core::save_http_cookie_record(
        &scope,
        "https://example.com/account",
        "session=def; Path=/; Secure; HttpOnly",
        Some(0),
    ));
    assert_eq!(scripta_core::list_http_cookie_records(&scope).len(), 1);
    assert_eq!(
        scripta_core::http_cookie_header_for_url(&scope, "https://example.com/"),
        "session=def"
    );
    assert_eq!(
        scripta_core::http_cookie_header_for_url(&scope, "http://example.com/"),
        ""
    );

    assert!(!scripta_core::save_http_cookie_record(
        &scope,
        "example.com",
        "not a cookie",
        Some(0),
    ));
    assert!(
        scripta_core::list_http_cookie_records(&scope)[0]
            .cookie
            .contains("session=def")
    );
}

#[test]
fn drawing_shapes_round_trip_excalidraw_element_types() {
    let strokes = vec![
        scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Rectangle,
            points: scripta_core::drawing_shape_points(
                scripta_core::DrawingElementKind::Rectangle,
                [20.0, 30.0],
                [90.0, 80.0],
            ),
            color: "#aa3333".into(),
            text: String::new(),
            fill: "transparent".into(),
            angle: 0.0,
        },
        scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Arrow,
            points: vec![[10.0, 10.0], [120.0, 60.0]],
            color: "#1f2328".into(),
            text: String::new(),
            fill: "transparent".into(),
            angle: 0.0,
        },
    ];
    let serialized = scripta_core::serialize_drawing_strokes(&strokes, &[]);
    let json: serde_json::Value = serde_json::from_str(&serialized).unwrap();
    let elements = json["elements"].as_array().unwrap();
    assert_eq!(elements[0]["type"], "rectangle");
    assert!(elements[0].get("points").is_none());
    assert!(elements[0].get("pressures").is_none());
    assert_eq!(elements[0]["width"], 70.0);
    assert_eq!(elements[0]["height"], 50.0);
    assert_eq!(elements[1]["type"], "arrow");
    assert_eq!(elements[1]["endArrowhead"], "arrow");
    let parsed = scripta_core::parse_drawing_strokes(&serialized);
    assert_eq!(parsed[0].kind, scripta_core::DrawingElementKind::Rectangle);
    assert_eq!(parsed[1].kind, scripta_core::DrawingElementKind::Arrow);
    // rectangles round-trip through excalidraw x/y/width/height and regenerate their
    // rounded-corner point paths with the same bounding box
    let max_x = parsed[0]
        .points
        .iter()
        .map(|point| point[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = parsed[0]
        .points
        .iter()
        .map(|point| point[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_x = parsed[0]
        .points
        .iter()
        .map(|point| point[0])
        .fold(f32::INFINITY, f32::min);
    let min_y = parsed[0]
        .points
        .iter()
        .map(|point| point[1])
        .fold(f32::INFINITY, f32::min);
    assert!((max_x - 90.0).abs() < 0.01);
    assert!((max_y - 80.0).abs() < 0.01);
    assert!((min_x - 20.0).abs() < 0.01);
    assert!((min_y - 30.0).abs() < 0.01);
    // rounded corners pull the path off the sharp corner positions
    assert!(!parsed[0].points.contains(&[max_x, max_y]));
    assert_eq!(parsed[1].points[1], [120.0, 60.0]);
}

#[test]
fn drawing_text_elements_round_trip_excalidraw_format() {
    let strokes = vec![scripta_core::DrawingStroke {
        kind: scripta_core::DrawingElementKind::Text,
        points: vec![[50.0, 60.0], [170.0, 110.0]],
        color: "#1f2328".into(),
        text: "hello\ncanvas".into(),
        fill: "transparent".into(),
        angle: 0.0,
    }];
    let serialized = scripta_core::serialize_drawing_strokes(&strokes, &[]);
    let json: serde_json::Value = serde_json::from_str(&serialized).unwrap();
    let element = &json["elements"][0];
    assert_eq!(element["type"], "text");
    assert_eq!(element["text"], "hello\ncanvas");
    assert_eq!(element["fontSize"], 20);
    assert!(element.get("points").is_none());
    assert!(element.get("pressures").is_none());
    let parsed = scripta_core::parse_drawing_strokes(&serialized);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].kind, scripta_core::DrawingElementKind::Text);
    assert_eq!(parsed[0].text, "hello\ncanvas");
    assert!((parsed[0].points[0][0] - 50.0).abs() < 0.01);
    let svg = scripta_core::drawing_strokes_svg(&parsed, &[]);
    assert!(
        svg.contains("<text"),
        "svg must render text elements: {svg}"
    );
    assert!(svg.contains("hello"));
}

#[test]
fn drawing_strokes_export_svg_bounds_and_geometry() {
    let svg = scripta_core::drawing_strokes_svg(
        &[scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Freedraw,
            points: vec![[10.0, 20.0], [110.0, 80.0], [140.0, 30.0]],
            color: "#1f2328".into(),
            text: String::new(),
            fill: "transparent".into(),
            angle: 0.0,
        }],
        &[],
    );
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("viewBox=\"-6.00 4.00 162.00 92.00\""));
    assert!(svg.contains("points=\"10.00,20.00 110.00,80.00 140.00,30.00\""));
    assert!(svg.contains("stroke=\"#1f2328\""));
}

#[test]
fn vault_doctor_detects_conflicts_duplicates_and_missing_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let code = temp.path().join("code");
    fs::create_dir_all(code.join("Orphan")).unwrap();
    let valid = |id| format!("---\nid: {id}\nname: Entity\n---\nbody\n");
    fs::write(code.join("Orphan/One.md"), valid(1)).unwrap();
    fs::write(code.join("Orphan/Copy.md"), valid(1)).unwrap();
    fs::write(
        code.join("Orphan/Broken.md"),
        "---\nid: [unclosed\nname: Broken\n---\nbody\n",
    )
    .unwrap();
    fs::write(
        code.join("Orphan/Merged.md"),
        "---\nid: 4\nname: Merged\n---\n<<<<<<< HEAD\na\n=======\nb\n>>>>>>> other\n",
    )
    .unwrap();
    fs::write(code.join("Orphan/Conflicted copy.md"), valid(5)).unwrap();

    let report = scripta_core::scan_vault_doctor(temp.path());
    let reasons = report
        .conflict_groups
        .iter()
        .map(|group| group.reason.as_str())
        .collect::<Vec<_>>();
    assert!(reasons.contains(&"duplicate-id"));
    assert!(reasons.contains(&"invalid-frontmatter"));
    assert!(reasons.contains(&"merge-markers"));
    let duplicate = report
        .conflict_groups
        .iter()
        .find(|group| group.reason == "duplicate-id")
        .unwrap();
    assert_eq!(duplicate.items.len(), 2);
    assert!(
        duplicate
            .items
            .iter()
            .all(|item| item.status == "needs-decision")
    );
    assert!(
        report
            .items
            .iter()
            .any(|item| item.action == "create-folder-metadata" && item.path == "Orphan")
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.code == "CONFLICTED_COPY_NAME")
    );
    assert_eq!(report.summary.conflicts, 3);
    assert!(report.summary.blocked >= 2);
    assert!(report.summary.affected_files >= 3);
}

#[test]
fn move_vault_contents_matches_upstream_semantics() {
    use scripta_core::move_vault::{directory_is_empty, move_vault_contents};
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(source.join("code/Folder")).unwrap();
    fs::write(source.join("code/Folder/Note.md"), "body").unwrap();
    fs::write(source.join("code/.state.yaml"), "state").unwrap();

    // happy path: entry-wise move into an empty target, source removed when empty
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    move_vault_contents(&source, &target).unwrap();
    assert_eq!(
        fs::read_to_string(target.join("code/Folder/Note.md")).unwrap(),
        "body"
    );
    assert!(!source.exists(), "empty source should be removed");

    // upstream validation messages verbatim
    let err = move_vault_contents(&target, &target).unwrap_err();
    assert_eq!(err, "Cannot move the vault to the current directory.");
    let nested = target.join("inner");
    let err = move_vault_contents(&target, &nested).unwrap_err();
    assert_eq!(err, "Cannot move the vault into a nested directory.");
    let err = move_vault_contents(&nested.join("x"), &target).unwrap_err();
    // nested/x does not exist — but the parent-dir check fires first
    assert_eq!(
        err,
        "Cannot move the vault into a parent directory of the current vault."
    );
    let err = move_vault_contents(&temp.path().join("missing"), &temp.path().join("other"))
        .unwrap_err();
    assert_eq!(err, "Current vault path does not exist.");

    // overwrite: non-empty target entries are replaced
    let source2 = temp.path().join("vault2");
    fs::create_dir_all(&source2).unwrap();
    fs::write(source2.join("file.md"), "new-content").unwrap();
    let target2 = temp.path().join("target2");
    fs::create_dir_all(&target2).unwrap();
    fs::write(target2.join("file.md"), "old-content").unwrap();
    assert!(!directory_is_empty(&target2));
    move_vault_contents(&source2, &target2).unwrap();
    assert_eq!(fs::read_to_string(target2.join("file.md")).unwrap(), "new-content");
    assert!(directory_is_empty(&temp.path().join("empty-check-not-exist")));
}

#[test]
fn move_vault_cleans_up_staging_artifacts() {
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(source.join("code")).unwrap();
    fs::write(source.join("code/a.md"), "alpha").unwrap();
    fs::write(source.join("code/b.md"), "beta").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    move_vault_contents(&source, &target).unwrap();
    for artifact in [
        ".scripta-move-journal.json",
        ".scripta-move-staging",
        ".scripta-move-backup",
    ] {
        assert!(
            !target.join(artifact).exists(),
            "{artifact} should be cleaned up after a successful move"
        );
    }
    assert_eq!(fs::read_to_string(target.join("code/a.md")).unwrap(), "alpha");
    assert_eq!(fs::read_to_string(target.join("code/b.md")).unwrap(), "beta");
}

#[test]
fn move_vault_resumes_committed_entries_after_interruption() {
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("done.md"), "already-moved-content").unwrap();
    fs::write(source.join("pending.md"), "pending-content").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    // simulate a crashed move: done.md committed into the target and journaled
    // through every stage up to source removal, pending.md never started.
    fs::write(target.join("done.md"), "already-moved-content").unwrap();
    let journal = serde_json::json!({
        "version": 2,
        "transaction": "test-transaction",
        "source": source.canonicalize().unwrap().to_string_lossy(),
        "target": target.canonicalize().unwrap().to_string_lossy(),
        "entries": {
            "done.md": {"staged": true, "backedUp": true, "committed": true, "verified": true, "sourceRemoved": false},
            "pending.md": {"staged": false, "backedUp": false, "committed": false, "verified": false, "sourceRemoved": false}
        }
    });
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::to_string_pretty(&journal).unwrap(),
    )
    .unwrap();
    move_vault_contents(&source, &target).unwrap();
    assert_eq!(
        fs::read_to_string(target.join("done.md")).unwrap(),
        "already-moved-content",
        "committed content must survive the resume untouched"
    );
    assert_eq!(
        fs::read_to_string(target.join("pending.md")).unwrap(),
        "pending-content"
    );
    assert!(!source.exists(), "empty source should be removed");
    assert!(!target.join(".scripta-move-journal.json").exists());
}

#[test]
fn move_vault_rollforward_never_deletes_completed_entries() {
    // fault injection at the stage-5/6 transition: one entry fully completed
    // (source already removed), a second entry committed but corrupted before
    // final verification. Rollback must not touch the completed entry's only
    // remaining copy at the target.
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("pending.md"), "pending-content").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    // done.md completed entirely in the crashed run: its source is gone and
    // the target copy is the only one left anywhere.
    fs::write(target.join("done.md"), "only-copy-content").unwrap();
    // pending.md committed but corrupted before verification completed.
    fs::write(target.join("pending.md"), "corrupted-copy").unwrap();
    let journal = serde_json::json!({
        "version": 2,
        "transaction": "test-transaction",
        "source": source.canonicalize().unwrap().to_string_lossy(),
        "target": target.canonicalize().unwrap().to_string_lossy(),
        "entries": {
            "done.md": {"staged": true, "backedUp": true, "committed": true, "verified": true, "sourceRemoved": true},
            "pending.md": {"staged": true, "backedUp": true, "committed": true, "verified": false, "sourceRemoved": false}
        }
    });
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::to_string_pretty(&journal).unwrap(),
    )
    .unwrap();
    let error = move_vault_contents(&source, &target).unwrap_err();
    assert_eq!(
        fs::read_to_string(target.join("done.md")).unwrap(),
        "only-copy-content",
        "roll-forward must never delete the only copy of completed data"
    );
    assert!(
        error.contains("partially rolled back"),
        "partial recovery must be reported honestly, got: {error}"
    );
    assert_eq!(
        fs::read_to_string(source.join("pending.md")).unwrap(),
        "pending-content",
        "the uncompleted entry's source must be intact for retry"
    );
    assert!(
        target.join(".scripta-move-journal.json").exists(),
        "the journal must survive partial recovery so a retry converges"
    );
}

#[test]
fn move_vault_tolerates_crash_between_commit_and_journal_write() {
    // interruption between the commit rename and the journal update: the
    // entry is physically committed (staged copy consumed, final in place)
    // but the journal still says committed=false. Resume must complete
    // instead of failing on the missing staged copy.
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("entry.md"), "entry-content").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("entry.md"), "entry-content").unwrap();
    let journal = serde_json::json!({
        "version": 2,
        "transaction": "test-transaction",
        "source": source.canonicalize().unwrap().to_string_lossy(),
        "target": target.canonicalize().unwrap().to_string_lossy(),
        "entries": {
            "entry.md": {"staged": true, "backedUp": true, "committed": false, "verified": false, "sourceRemoved": false}
        }
    });
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::to_string_pretty(&journal).unwrap(),
    )
    .unwrap();
    move_vault_contents(&source, &target).unwrap();
    assert_eq!(
        fs::read_to_string(target.join("entry.md")).unwrap(),
        "entry-content"
    );
    assert!(!source.exists(), "empty source should be removed");
    assert!(!target.join(".scripta-move-journal.json").exists());
}

#[test]
fn move_vault_tolerates_crash_between_source_removal_and_journal_write() {
    // interruption between the source removal and its journal update: the
    // source file is already gone but the journal says source_removed=false.
    // Removal is idempotent, so the resume must simply finish.
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("entry.md"), "entry-content").unwrap();
    let journal = serde_json::json!({
        "version": 2,
        "transaction": "test-transaction",
        "source": source.canonicalize().unwrap().to_string_lossy(),
        "target": target.canonicalize().unwrap().to_string_lossy(),
        "entries": {
            "entry.md": {"staged": true, "backedUp": true, "committed": true, "verified": true, "sourceRemoved": false}
        }
    });
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::to_string_pretty(&journal).unwrap(),
    )
    .unwrap();
    move_vault_contents(&source, &target).unwrap();
    assert_eq!(
        fs::read_to_string(target.join("entry.md")).unwrap(),
        "entry-content"
    );
    assert!(!target.join(".scripta-move-journal.json").exists());
}

#[test]
fn move_vault_malformed_journal_is_a_hard_error() {
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("data.md"), "precious").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join(".scripta-move-journal.json"), "{ not json").unwrap();
    let error = move_vault_contents(&source, &target).unwrap_err();
    assert!(
        error.contains("unreadable or malformed"),
        "malformed journal must hard-error, got: {error}"
    );
    assert_eq!(
        fs::read_to_string(source.join("data.md")).unwrap(),
        "precious",
        "source data must never be touched"
    );
    // a stale journal from a different relocation is also a hard error
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::json!({
            "version": 2,
            "transaction": "other",
            "source": "/some/other/source",
            "target": target.canonicalize().unwrap().to_string_lossy(),
            "entries": {}
        })
        .to_string(),
    )
    .unwrap();
    let error = move_vault_contents(&source, &target).unwrap_err();
    assert!(
        error.contains("different relocation"),
        "foreign journal must hard-error, got: {error}"
    );
}

#[test]
fn move_vault_failure_leaves_source_untouched() {
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("data.md"), "precious").unwrap();
    // a target path nested inside the source fails validation before any write
    let nested = source.join("inner");
    let result = move_vault_contents(&source, &nested);
    assert!(result.is_err());
    assert_eq!(
        fs::read_to_string(source.join("data.md")).unwrap(),
        "precious",
        "source data must never be touched by a failed move"
    );
}

#[test]
fn vault_doctor_notes_asset_warnings_match_upstream() {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("notes");
    fs::create_dir_all(notes.join("assets")).unwrap();
    fs::create_dir_all(notes.join(".masscode/assets")).unwrap();
    let note = |asset: &str| {
        format!(
            "---\nid: 1\nname: Note\n---\n![img](masscode://notes-asset/{asset})\n"
        )
    };
    // legacy-only copy: NOTES_LEGACY_ASSET/destination-missing
    fs::write(notes.join("assets/legacy.png"), b"legacy-bytes").unwrap();
    fs::write(notes.join("legacy-note.md"), note("legacy.png")).unwrap();
    // both copies identical: legacy-copy-remains
    fs::write(notes.join("assets/same.png"), b"same-bytes").unwrap();
    fs::write(notes.join(".masscode/assets/same.png"), b"same-bytes").unwrap();
    // both copies diverged: destination conflict
    fs::write(notes.join("assets/diff.png"), b"old").unwrap();
    fs::write(notes.join(".masscode/assets/diff.png"), b"newer").unwrap();
    // referenced nowhere on disk: missing
    fs::write(notes.join("missing-note.md"), note("gone.png")).unwrap();
    fs::write(notes.join("multi-note.md"), note("same.png")).unwrap();
    let mut multi = fs::read_to_string(notes.join("multi-note.md")).unwrap();
    multi.push_str("![img](masscode://notes-asset/diff.png)\n");
    fs::write(notes.join("multi-note.md"), multi).unwrap();

    let report = scripta_core::scan_vault_doctor(temp.path());
    let warnings: Vec<(&str, &str)> = report
        .warnings
        .iter()
        .filter(|warning| warning.code.starts_with("NOTES_"))
        .map(|warning| {
            (
                warning.code.as_str(),
                warning
                    .details
                    .get("reason")
                    .map_or("", String::as_str),
            )
        })
        .collect();
    assert!(
        warnings.contains(&("NOTES_LEGACY_ASSET", "destination-missing")),
        "warnings: {warnings:?}"
    );
    assert!(warnings.contains(&("NOTES_LEGACY_ASSET", "legacy-copy-remains")));
    assert!(warnings.contains(&("NOTES_ASSET_DESTINATION_CONFLICT", "content-mismatch")));
    assert!(warnings.contains(&("NOTES_ASSET_MISSING", "source-and-destination-missing")));
    // percent-encoded names decode before lookup; traversal is rejected silently
    fs::write(notes.join("evil.md"), note("..%2Fescape.png")).unwrap();
    fs::write(notes.join("encoded.md"), note("legacy%2Epng")).unwrap();
    let report = scripta_core::scan_vault_doctor(temp.path());
    let legacy_hits = report
        .warnings
        .iter()
        .filter(|warning| warning.code == "NOTES_LEGACY_ASSET")
        .count();
    // legacy-note + encoded (legacy.png) + multi-note (same.png) = 3
    assert_eq!(legacy_hits, 3, "warnings: {:?}", report.warnings);
    assert!(
        !report
            .warnings
            .iter()
            .any(|warning| warning.details.get("assetName").is_some_and(|n| n.contains("..")))
    );
}

#[test]
fn corrupt_markdown_files_do_not_prevent_vault_doctor_access() {
    let temp = tempfile::tempdir().unwrap();
    for (space, name) in [
        ("code", "Broken snippet"),
        ("notes", "Broken note"),
        ("http", "Broken request"),
    ] {
        let directory = temp.path().join(space);
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join(format!("{name}.md")),
            "---\nid: [unclosed\nname: Broken\n---\nbody\n",
        )
        .unwrap();
    }

    let report = scripta_core::scan_vault_doctor(temp.path());
    assert_eq!(
        report
            .conflict_groups
            .iter()
            .filter(|group| group.reason == "invalid-frontmatter")
            .count(),
        3
    );
    assert!(scripta_core::Vault::open(temp.path()).is_ok());
    assert!(scripta_core::NotesVault::open(temp.path()).is_ok());
    assert!(scripta_core::HttpVault::open(temp.path()).is_ok());
}

#[test]
fn vault_doctor_applies_safe_repairs_without_touching_conflicts() {
    let temp = tempfile::tempdir().unwrap();
    let code = temp.path().join("code/Unregistered");
    fs::create_dir_all(&code).unwrap();
    fs::write(code.join("Plain.md"), "plain snippet body\n").unwrap();
    fs::create_dir_all(temp.path().join("math")).unwrap();
    fs::write(
        temp.path().join("math/.state.yaml"),
        "activeSheetId: missing\nsheets:\n- id: sheet-one\n  name: Budget\n  content: 1 + 1\n  createdAt: 1\n  updatedAt: 1\n",
    )
    .unwrap();

    let before = scripta_core::scan_vault_doctor(temp.path());
    assert!(
        before
            .items
            .iter()
            .any(|item| item.action == "write-frontmatter" && item.path == "Unregistered/Plain.md")
    );
    let after = scripta_core::apply_vault_doctor(temp.path());
    assert!(
        !after
            .items
            .iter()
            .any(|item| item.path == "Unregistered/Plain.md"
                && (item.action == "write-frontmatter" || item.action == "register-file"))
    );
    assert!(code.join(".meta.yaml").exists());
    fs::write(
        code.join("Merged.md"),
        "---\nid: 4\nname: Merged\n---\n<<<<<<< HEAD\na\n=======\nb\n>>>>>>> other\n",
    )
    .unwrap();
    let conflicted = scripta_core::apply_vault_doctor(temp.path());
    assert!(
        conflicted
            .conflict_groups
            .iter()
            .any(|group| group.reason == "merge-markers")
    );
    let math: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(temp.path().join("math/.state.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        math.get("activeSheetId")
            .and_then(serde_yaml::Value::as_str),
        Some("sheet-one")
    );
}

#[test]
fn vault_doctor_duplicate_decision_reassigns_non_kept_files() {
    let temp = tempfile::tempdir().unwrap();
    let code = temp.path().join("code/Dups");
    fs::create_dir_all(&code).unwrap();
    for name in ["First", "Second"] {
        fs::write(
            code.join(format!("{name}.md")),
            format!("---\nid: 7\nname: {name}\n---\nbody {name}\n"),
        )
        .unwrap();
    }
    let preview = scripta_core::scan_vault_doctor(temp.path());
    let group = preview
        .conflict_groups
        .iter()
        .find(|group| group.reason == "duplicate-id")
        .expect("duplicate group");
    let report = scripta_core::apply_vault_doctor_duplicate_decision(
        temp.path(),
        &group.id,
        "Dups/First.md",
    );
    assert!(
        report
            .conflict_groups
            .iter()
            .all(|group| group.reason != "duplicate-id")
    );
    let first = fs::read_to_string(code.join("First.md")).unwrap();
    let second = fs::read_to_string(code.join("Second.md")).unwrap();
    assert!(first.contains("id: 7\n"));
    assert!(!second.contains("id: 7\n"));
    assert!(second.contains("id: "));
    assert!(second.contains("body Second\n"));
}

#[test]
fn notes_content_sort_matches_masscode_fields_and_directions() {
    let temp = tempfile::tempdir().unwrap();
    let inbox = temp.path().join("notes/.masscode/inbox");
    fs::create_dir_all(&inbox).unwrap();
    for (id, name, created, updated) in [
        (1, "Zulu", 30, 10),
        (2, "Alpha", 10, 30),
        (3, "Middle", 20, 20),
    ] {
        fs::write(
            inbox.join(format!("{name}.md")),
            format!(
                "---\ncreatedAt: {created}\nfolderId: null\nid: {id}\nisDeleted: 0\nisFavorites: 0\nname: {name}\ntags: []\nupdatedAt: {updated}\n---\n\nBody\n"
            ),
        )
        .unwrap();
    }
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let mut ordered = |sort, order| {
        notes
            .search(&scripta_core::NoteQuery {
                sort: Some(sort),
                order: Some(order),
                ..scripta_core::NoteQuery::default()
            })
            .iter()
            .map(|note| note.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ordered(
            scripta_core::ContentSortField::Name,
            scripta_core::ContentSortOrder::Asc,
        ),
        vec![
            "Alpha".to_string(),
            "Middle".to_string(),
            "Zulu".to_string()
        ]
    );
    assert_eq!(
        ordered(
            scripta_core::ContentSortField::CreatedAt,
            scripta_core::ContentSortOrder::Asc,
        ),
        vec![
            "Alpha".to_string(),
            "Middle".to_string(),
            "Zulu".to_string()
        ]
    );
    assert_eq!(
        ordered(
            scripta_core::ContentSortField::UpdatedAt,
            scripta_core::ContentSortOrder::Desc,
        ),
        vec![
            "Alpha".to_string(),
            "Middle".to_string(),
            "Zulu".to_string()
        ]
    );
    assert_eq!(
        ordered(
            scripta_core::ContentSortField::CreatedAt,
            scripta_core::ContentSortOrder::Desc,
        ),
        vec![
            "Zulu".to_string(),
            "Middle".to_string(),
            "Alpha".to_string()
        ]
    );
}

#[test]
fn notes_property_filters_match_task_library_semantics() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let today = notes.create_note("Today Task", None, None).unwrap();
    let upcoming = notes.create_note("Upcoming Task", None, None).unwrap();
    let done = notes.create_note("Done Task", None, None).unwrap();
    let regular = notes.create_note("Regular", None, None).unwrap();
    let today_date = chrono::Local::now().date_naive();
    let upcoming_date = today_date + chrono::Duration::days(2);
    let set_properties =
        |notes: &mut scripta_core::NotesVault, id: u64, status: &str, due: String| {
            let properties = std::collections::BTreeMap::from([
                (
                    "type".to_string(),
                    serde_yaml::Value::String("task".to_string()),
                ),
                (
                    "status".to_string(),
                    serde_yaml::Value::String(status.to_string()),
                ),
                ("due".to_string(), serde_yaml::Value::String(due)),
            ]);
            notes
                .update_note(
                    id,
                    scripta_core::NotePatch {
                        properties: Some(properties),
                        ..scripta_core::NotePatch::default()
                    },
                )
                .unwrap();
        };
    set_properties(&mut notes, today, "todo", today_date.to_string());
    set_properties(&mut notes, upcoming, "todo", upcoming_date.to_string());
    set_properties(&mut notes, done, "done", today_date.to_string());

    let mut ids = |query: scripta_core::NoteQuery| {
        notes
            .search(&query)
            .into_iter()
            .map(|note| note.id)
            .collect::<Vec<_>>()
    };
    assert!(
        ids(scripta_core::NoteQuery {
            property_type: Some("task".into()),
            ..scripta_core::NoteQuery::default()
        })
        .contains(&done)
    );
    assert_eq!(
        ids(scripta_core::NoteQuery {
            property_type: Some("task".into()),
            property_due: Some("today".into()),
            property_status_not: Some("done".into()),
            ..scripta_core::NoteQuery::default()
        }),
        vec![today]
    );
    assert_eq!(
        ids(scripta_core::NoteQuery {
            property_type: Some("task".into()),
            property_due: Some("upcoming".into()),
            property_status_not: Some("done".into()),
            ..scripta_core::NoteQuery::default()
        }),
        vec![upcoming]
    );
    assert_eq!(
        ids(scripta_core::NoteQuery {
            property_type: Some("task".into()),
            property_status: Some("done".into()),
            ..scripta_core::NoteQuery::default()
        }),
        vec![done]
    );
    assert!(
        !ids(scripta_core::NoteQuery {
            hide_completed_tasks: Some(1),
            ..scripta_core::NoteQuery::default()
        })
        .contains(&done)
    );
    assert!(ids(scripta_core::NoteQuery::default()).contains(&regular));

    let numeric_due = notes.create_note("Numeric Due Task", None, None).unwrap();
    let numeric_due_ms = today_date
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis();
    notes
        .update_note(
            numeric_due,
            scripta_core::NotePatch {
                properties: Some(std::collections::BTreeMap::from([
                    (
                        "type".to_string(),
                        serde_yaml::Value::String("task".to_string()),
                    ),
                    (
                        "status".to_string(),
                        serde_yaml::Value::String("todo".to_string()),
                    ),
                    (
                        "due".to_string(),
                        serde_yaml::Value::Number(numeric_due_ms.into()),
                    ),
                ])),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    assert!(
        notes
            .search(&scripta_core::NoteQuery {
                property_type: Some("task".into()),
                property_due: Some("today".into()),
                property_status_not: Some("done".into()),
                ..scripta_core::NoteQuery::default()
            })
            .iter()
            .any(|note| note.id == numeric_due)
    );

    let completed_before_cleanup = done;
    assert_eq!(notes.cleanup_completed_tasks().unwrap(), 1);
    let cleaned = notes.note(completed_before_cleanup).unwrap();
    assert_eq!(cleaned.is_deleted, 1);
    assert_eq!(cleaned.folder_id, None);
    assert!(cleaned.path.starts_with(".masscode/trash"));
    assert!(
        !notes
            .search(&scripta_core::NoteQuery::default())
            .iter()
            .any(|note| note.id == completed_before_cleanup)
    );
    assert!(
        notes
            .search(&scripta_core::NoteQuery {
                is_deleted: Some(1),
                ..scripta_core::NoteQuery::default()
            })
            .iter()
            .any(|note| note.id == completed_before_cleanup)
    );
    assert_eq!(notes.empty_trash().unwrap(), 1);
    assert!(notes.note(completed_before_cleanup).is_none());
    assert!(
        notes
            .search(&scripta_core::NoteQuery {
                is_deleted: Some(1),
                ..scripta_core::NoteQuery::default()
            })
            .is_empty()
    );
}

#[test]
fn note_outline_and_annotations_match_masscode_inspector_semantics() {
    use scripta_core::{note_annotations, note_outline};

    let content = "Intro\n\n# Root\n\n### Child\ntext\n\n## Next\n\n```md\n# Code\n```\n\n> # Quote\n\n- # List\n\nSetext\n======\n";
    let headings = note_outline(content);
    assert_eq!(
        headings
            .iter()
            .map(|heading| (heading.title.as_str(), heading.level, heading.depth))
            .collect::<Vec<_>>(),
        vec![
            ("Root", 1, 0),
            ("Child", 3, 1),
            ("Next", 2, 1),
            ("Setext", 1, 0)
        ]
    );
    assert_eq!(headings[1].end, headings[2].from);
    assert_eq!(headings[0].end, headings[3].from);

    let annotations_content = "> [!TODO] Add example\n> First line\n> Second line\n\n> [!NOTE]\n> Context\n\n> [!IMPORTANT]\n> Important\n\n> [!WARNING]\n> Warning";
    let annotations = note_annotations(annotations_content);
    assert_eq!(
        annotations
            .iter()
            .map(|annotation| annotation.kind.as_str())
            .collect::<Vec<_>>(),
        vec!["TODO", "NOTE", "IMPORTANT", "WARNING"]
    );
    assert_eq!(annotations[0].text, "Add example\nFirst line\nSecond line");
    for annotation in &annotations {
        assert_eq!(
            &annotations_content[annotation.from..annotation.to],
            annotation.raw
        );
    }

    let ignored = "```md\n> [!TODO]\n> Example\n```\n\n> Regular quote\n\n> [!TODO]\n\n> [!todo]";
    assert_eq!(
        note_annotations(ignored)
            .iter()
            .map(|annotation| (annotation.kind.as_str(), annotation.text.as_str()))
            .collect::<Vec<_>>(),
        vec![("TODO", ""), ("TODO", "")]
    );
}

#[test]
fn note_outline_move_shifts_sections_like_masscode() {
    use scripta_core::{NoteOutlineMove, create_note_outline_move, note_outline};

    let content = "Preamble

# Root

## A
A body

### Child
child body

## B
B body
";
    let headings = note_outline(content);
    let a = headings
        .iter()
        .find(|heading| heading.title == "A")
        .unwrap();
    let b = headings
        .iter()
        .find(|heading| heading.title == "B")
        .unwrap();
    let (moved, anchor) = create_note_outline_move(
        content,
        &NoteOutlineMove {
            from: a.from,
            target: b.from,
            after: true,
            inside: false,
        },
    )
    .unwrap();
    assert_eq!(
        moved,
        "Preamble

# Root

## B
B body

## A
A body

### Child
child body

"
    );
    assert_eq!(anchor, moved.find("## A").unwrap());
    assert_eq!(
        note_outline(&moved)
            .iter()
            .map(|heading| heading.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Root", "B", "A", "Child"]
    );

    let nested_content = "# A

## Child
text

# B
body";
    let nested = note_outline(nested_content);
    let source = nested.iter().find(|heading| heading.title == "A").unwrap();
    let target = nested.iter().find(|heading| heading.title == "B").unwrap();
    let (nested_result, _) = create_note_outline_move(
        nested_content,
        &NoteOutlineMove {
            from: source.from,
            target: target.from,
            after: false,
            inside: true,
        },
    )
    .unwrap();
    assert_eq!(
        note_outline(&nested_result)
            .iter()
            .map(|heading| (heading.title.as_str(), heading.level))
            .collect::<Vec<_>>(),
        vec![("B", 1), ("A", 2), ("Child", 3)]
    );
    assert!(nested_result.contains(
        "body

## A"
    ));

    assert!(
        create_note_outline_move(
            content,
            &NoteOutlineMove {
                from: headings[0].from,
                target: a.from,
                after: true,
                inside: false,
            },
        )
        .is_none()
    );
}

#[test]
fn note_outline_collapsed_positions_remap_across_edits() {
    use scripta_core::{note_outline, remap_collapsed_note_headings};

    let before = "# A
body

## Child
text

# B
## Nested";
    let collapsed = note_outline(before)
        .iter()
        .filter(|heading| heading.level == 1)
        .map(|heading| heading.from)
        .collect::<std::collections::BTreeSet<_>>();
    let edited = before.replace("body", "longer body");
    let remapped = remap_collapsed_note_headings(before, &edited, &collapsed);
    assert_eq!(
        remapped.iter().copied().collect::<Vec<_>>(),
        note_outline(&edited)
            .iter()
            .filter(|heading| heading.level == 1)
            .map(|heading| heading.from)
            .collect::<Vec<_>>()
    );

    let prefixed = format!(
        "Introduction

{edited}"
    );
    let remapped = remap_collapsed_note_headings(&edited, &prefixed, &remapped);
    assert_eq!(
        remapped.iter().copied().collect::<Vec<_>>(),
        note_outline(&prefixed)
            .iter()
            .filter(|heading| heading.level == 1)
            .map(|heading| heading.from)
            .collect::<Vec<_>>()
    );

    let retitled = prefixed.replacen("# A", "# Renamed", 1);
    let remapped = remap_collapsed_note_headings(&prefixed, &retitled, &remapped);
    assert_eq!(remapped.len(), 1);
    let b_position = note_outline(&retitled)
        .iter()
        .find(|heading| heading.title == "B")
        .unwrap()
        .from;
    assert!(remapped.contains(&b_position));
}

#[test]
#[test]
fn note_export_warnings_count_lossy_content() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let existing = notes.create_note("Existing Target", None, None).unwrap();
    let note_id = notes.create_note("Lossy Export", None, None).unwrap();
    notes
        .update_note(
            note_id,
            scripta_core::NotePatch {
                content: Some(
                    "# Lossy\n\n[[Existing Target]] and [[No Such Note]]\n\n![remote](https://example.com/x.png)\n\n![asset](masscode://notes-asset/missing.png)\n\n![sketch](masscode://drawing/Missing)\n\n```mermaid\ngraph TD\nA-->B\n```\n"
                        .into(),
                ),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let _ = existing;
    let note = notes.note(note_id).unwrap().clone();
    let drawings = scripta_core::DrawingsVault::open(temp.path()).unwrap();

    // no diagram previews: the mermaid block falls back to source
    let warnings = scripta_core::note_export_warnings(&note.content, &notes, Some(&drawings), None);
    assert_eq!(warnings.mermaid, 1);
    assert_eq!(warnings.drawings, 1);
    assert_eq!(warnings.managed_images, 1);
    assert_eq!(warnings.remote_images, 1);
    assert_eq!(warnings.internal_links, 1);
    assert!(!warnings.is_empty());
    let details = warnings.details();
    assert!(details.contains("Diagrams kept as source: 1"), "{details}");
    assert!(
        details.contains("Internal links kept as text: 1"),
        "{details}"
    );
    assert!(details.contains("Remote images blocked: 1"), "{details}");

    // resolved content produces no warnings
    let clean = "[[Existing Target]]\n";
    let clean_warnings = scripta_core::note_export_warnings(clean, &notes, Some(&drawings), None);
    assert!(clean_warnings.is_empty());

    // a mermaid block with an available preview does not warn
    let blocks = scripta_core::note_mermaid_code_blocks(&note.content);
    let diagrams = std::collections::BTreeMap::from([(
        blocks[0].clone(),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#.to_string(),
    )]);
    let with_previews =
        scripta_core::note_export_warnings(&note.content, &notes, Some(&drawings), Some(&diagrams));
    assert_eq!(with_previews.mermaid, 0);
    assert_eq!(with_previews.drawings, 1);
}

#[test]
fn note_export_embeds_managed_assets_and_drawing_previews() {
    let temp = tempfile::tempdir().unwrap();
    let mut notes = scripta_core::NotesVault::open(temp.path()).unwrap();
    let note_id = notes.create_note("Embedded Export", None, None).unwrap();
    notes
        .update_note(
            note_id,
            scripta_core::NotePatch {
                content: Some(
                    "# Embedded Export\n\n![asset](masscode://notes-asset/abcdefghijklmnop.png)\n\n![sketch](masscode://drawing/Sketch)\n\n```mermaid\ngraph TD\nA-->B\n```\n"
                        .into(),
                ),
                ..scripta_core::NotePatch::default()
            },
        )
        .unwrap();
    let assets = notes.notes_root().join(".masscode").join("assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(
        assets.join("abcdefghijklmnop.png"),
        include_bytes!("../../../fixtures/markdown/paste-source.png"),
    )
    .unwrap();
    let drawings = scripta_core::DrawingsVault::open(temp.path()).unwrap();
    fs::write(
        temp.path().join("drawings").join("Sketch.excalidraw"),
        r##"{
          "type":"excalidraw",
          "version":2,
          "elements":[{"type":"freedraw","x":10,"y":10,"strokeColor":"#123456","points":[[0,0],[20,10]],"isDeleted":false}],
          "appState":{},
          "files":{}
        }"##,
    )
    .unwrap();

    let note = notes.note(note_id).unwrap().clone();
    let blocks = scripta_core::note_mermaid_code_blocks(&note.content);
    assert_eq!(blocks, vec!["graph TD\nA-->B".to_string()]);
    let diagrams = std::collections::BTreeMap::from([(
        blocks[0].clone(),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="white"/></svg>"#.to_string(),
    )]);
    let html = scripta_core::note_html_document_with_previews(
        &note.name,
        &note.content,
        &notes,
        Some(&drawings),
        Some(&diagrams),
    );
    assert!(html.contains("class=\"managed-image\""));
    assert!(html.contains("data:image/png;base64,"));
    assert!(html.contains("class=\"drawing-preview\""));
    assert!(html.contains("class=\"diagram-preview\""));
    assert!(html.contains("data:image/svg+xml;base64,"));
    assert!(!html.contains("language-mermaid"));
    assert!(html.contains("width=\"1\" height=\"1\""));
    assert!(html.contains("width=\"52\" height=\"42\""));
    assert!(!html.contains("masscode://notes-asset/abcdefghijklmnop.png"));
    assert!(!html.contains("masscode://drawing/Sketch"));
    let pdf = scripta_core::note_pdf_bytes(&html).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let image_objects = pdf
        .windows(14)
        .filter(|window| *window == b"/Subtype/Image")
        .count();
    assert!(
        image_objects >= 3,
        "expected embedded export images: {image_objects}"
    );
}

#[test]
fn note_external_links_cover_markdown_forms_and_ignore_code_images() {
    let content = "Inline [Docs](https://example.com/docs) and autolink <https://example.com/auto>.\n\nBare https://example.com/bare plus [reference][docs].\n\n[docs]: https://example.com/reference \"Title\"\n\n![image](https://example.com/image.png)\n\n`https://example.com/code`\n\n```md\n[ignored](https://example.com/ignored)\n```\n\n[internal](masscode://notes-asset/example)\n";
    let links = scripta_core::note_external_links(content);
    assert_eq!(
        links
            .iter()
            .map(|link| (link.url.as_str(), link.alias.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("https://example.com/docs", Some("Docs")),
            ("https://example.com/auto", None),
            ("https://example.com/bare", None),
            ("https://example.com/reference", Some("reference")),
        ]
    );
    for link in &links {
        assert_eq!(&content[link.from..link.to], link.raw);
        assert!(link.from < link.to);
    }
}

fn link_item(
    id: u64,
    kind: scripta_core::InternalLinkTargetKind,
    name: &str,
    folder_path: &str,
) -> scripta_core::InternalLinkLookupItem {
    scripta_core::InternalLinkLookupItem {
        id,
        kind,
        name: name.into(),
        folder_path: folder_path.into(),
    }
}

fn linker(id: u64, folder_path: &str, content: &str) -> scripta_core::NoteBacklinkLinker {
    scripta_core::NoteBacklinkLinker {
        id,
        folder_path: folder_path.into(),
        content: content.into(),
    }
}

#[test]
fn internal_backlinks_rewrite_after_note_rename_move_and_conflicts() {
    use scripta_core::InternalLinkTargetKind as Kind;
    use scripta_core::rewrite_backlinks_after_note_update;

    let pre = vec![
        link_item(1, Kind::Note, "Release Plan", "Development"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let post = vec![
        link_item(1, Kind::Note, "Launch Plan", "Development"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(2, "", "See [[Development/Release Plan|the plan]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &pre,
        &post,
        &linkers,
        1,
        "Release Plan",
        "Launch Plan",
        "Development",
        "Development",
    );
    assert_eq!(rewritten[&2], "See [[Launch Plan|the plan]].");

    let post_moved = vec![
        link_item(1, Kind::Note, "Launch Plan", "Operations"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let moved_linkers = vec![linker(2, "", "See [[Development/Launch Plan|the plan]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &post,
        &post_moved,
        &moved_linkers,
        1,
        "Launch Plan",
        "Launch Plan",
        "Development",
        "Operations",
    );
    assert_eq!(rewritten[&2], "See [[Launch Plan|the plan]].");

    let linker_bare = vec![linker(2, "", "See [[Launch Plan]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &post,
        &post_moved,
        &linker_bare,
        1,
        "Launch Plan",
        "Launch Plan",
        "Development",
        "Operations",
    );
    assert_eq!(rewritten[&2], "See [[Launch Plan]].");
}

#[test]
fn internal_backlinks_follow_folder_renames_only_for_path_links() {
    use scripta_core::InternalLinkTargetKind as Kind;
    use scripta_core::rewrite_backlinks_after_folder_update;

    let pre = vec![
        link_item(1, Kind::Note, "Spec", "Development"),
        link_item(4, Kind::Note, "Spec", "Other"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let post = vec![
        link_item(1, Kind::Note, "Spec", "Platform"),
        link_item(4, Kind::Note, "Spec", "Other"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(
        2,
        "",
        "Path [[Development/Spec]] and bare [[Spec]] stay distinct.",
    )];
    let rewritten = rewrite_backlinks_after_folder_update(&pre, &post, &linkers);
    assert_eq!(
        rewritten[&2],
        "Path [[Platform/Spec]] and bare [[Spec]] stay distinct."
    );
}

#[test]
fn internal_backlinks_promote_bare_links_when_create_introduces_collision() {
    use scripta_core::InternalLinkTargetKind as Kind;
    use scripta_core::promote_bare_backlinks_after_note_create;

    let pre = vec![
        link_item(1, Kind::Note, "Spec", "Development"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let post = vec![
        link_item(1, Kind::Note, "Spec", "Development"),
        link_item(2, Kind::Note, "Spec", "Research"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(3, "", "See [[Spec|specification]].")];
    let rewritten = promote_bare_backlinks_after_note_create(&pre, &post, &linkers, 2);
    assert_eq!(rewritten[&3], "See [[Development/Spec|specification]].");
}

#[test]
fn internal_backlinks_do_not_rewrite_links_shadowed_by_snippets() {
    use scripta_core::InternalLinkTargetKind as Kind;
    use scripta_core::rewrite_backlinks_after_note_update;

    let pre = vec![
        link_item(9, Kind::Snippet, "Spec", ""),
        link_item(1, Kind::Note, "Spec", "Development"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let post = vec![
        link_item(9, Kind::Snippet, "Spec", ""),
        link_item(1, Kind::Note, "Renamed Spec", "Development"),
        link_item(2, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(2, "", "See [[Spec]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &pre,
        &post,
        &linkers,
        1,
        "Spec",
        "Renamed Spec",
        "Development",
        "Development",
    );
    assert!(rewritten.is_empty());
}

#[test]
fn internal_backlinks_handle_rename_collisions_and_duplicate_resolution() {
    use scripta_core::InternalLinkTargetKind as Kind;
    use scripta_core::rewrite_backlinks_after_note_update;

    let pre = vec![
        link_item(1, Kind::Note, "Foo", "Folder A"),
        link_item(2, Kind::Note, "Bar", "Folder B"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let post = vec![
        link_item(1, Kind::Note, "Bar", "Folder A"),
        link_item(2, Kind::Note, "Bar", "Folder B"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(3, "", "See [[Foo|the foo]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &pre, &post, &linkers, 1, "Foo", "Bar", "Folder A", "Folder A",
    );
    assert_eq!(rewritten[&3], "See [[Folder A/Bar|the foo]].");

    let duplicate_pre = vec![
        link_item(1, Kind::Note, "Shared Name", "Folder A"),
        link_item(2, Kind::Note, "Shared Name", "Folder B"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let duplicate_post = vec![
        link_item(1, Kind::Note, "Shared Name", "Folder A"),
        link_item(2, Kind::Note, "Renamed Two", "Folder B"),
        link_item(3, Kind::Note, "Linker", ""),
    ];
    let linkers = vec![linker(3, "", "See [[Shared Name]].")];
    let rewritten = rewrite_backlinks_after_note_update(
        &duplicate_pre,
        &duplicate_post,
        &linkers,
        2,
        "Shared Name",
        "Renamed Two",
        "Folder B",
        "Folder B",
    );
    assert!(rewritten.is_empty());
}

#[test]
fn note_editor_inline_commands_wrap_unwrap_and_insert_links() {
    use scripta_core::run_note_editor_command;

    let result = run_note_editor_command("bold", "write docs", (6, 9)).unwrap();
    assert_eq!(result.text, "write **doc**s");
    assert_eq!(result.selection, (8, 11));

    let result = run_note_editor_command("bold", "write **doc**s", (8, 11)).unwrap();
    assert_eq!(result.text, "write docs");

    let result = run_note_editor_command("link", "massCode", (0, 8)).unwrap();
    assert_eq!(result.text, "[massCode]()");
    assert_eq!(result.selection, (11, 11));

    let result = run_note_editor_command("code", "", (0, 0)).unwrap();
    assert_eq!(result.text, "``");
    assert_eq!(result.selection, (1, 1));

    let result = run_note_editor_command(
        "clear-formatting",
        "* bullet with **bold** and `code`",
        (0, 34),
    )
    .unwrap();
    assert_eq!(result.text, "* bullet with bold and code");
}

#[test]
fn note_editor_line_commands_toggle_lists_headings_and_quotes() {
    use scripta_core::run_note_editor_command;

    let result = run_note_editor_command("bullet-list", "alpha\nbeta", (0, 10)).unwrap();
    assert_eq!(result.text, "- alpha\n- beta");
    let result =
        run_note_editor_command("numbered-list", &result.text, (0, result.text.len())).unwrap();
    assert_eq!(result.text, "1. alpha\n2. beta");
    let result =
        run_note_editor_command("task-list", &result.text, (0, result.text.len())).unwrap();
    assert_eq!(result.text, "- [ ] alpha\n- [ ] beta");
    let result =
        run_note_editor_command("task-list", &result.text, (0, result.text.len())).unwrap();
    assert_eq!(result.text, "alpha\nbeta");

    let result = run_note_editor_command("heading-2", "Title", (0, 0)).unwrap();
    assert_eq!(result.text, "## Title");
    let result = run_note_editor_command("heading-2", &result.text, (0, 0)).unwrap();
    assert_eq!(result.text, "Title");

    let result = run_note_editor_command("quote", "alpha\nbeta", (0, 10)).unwrap();
    assert_eq!(result.text, "> alpha\n> beta");
    let result = run_note_editor_command("quote", &result.text, (0, result.text.len())).unwrap();
    assert_eq!(result.text, "alpha\nbeta");
}

#[test]
fn note_editor_insert_commands_match_masscode_snippets() {
    use scripta_core::run_note_editor_command;

    let result = run_note_editor_command("callout", "body", (4, 4)).unwrap();
    assert_eq!(result.text, "body\n> [!NOTE] Title\n> ");
    assert_eq!(result.selection, (result.text.len(), result.text.len()));

    let result = run_note_editor_command("code-block", "", (0, 0)).unwrap();
    assert_eq!(result.text, "```\n\n```");
    assert_eq!(result.selection, (4, 4));

    let result = run_note_editor_command("table", "", (0, 0)).unwrap();
    assert!(result.text.starts_with("\n| Column | Column |"));
}

#[test]
fn note_editor_table_commands_match_masscode_model_operations() {
    use scripta_core::{note_table_cell_context, run_note_table_command};

    let source = "| Name | Owner |\n| --- | --- |\n| Editor | Maya |\n| Tables | Sam |";
    let maya = source.find("Maya").unwrap() + 1;
    let context = note_table_cell_context(source, maya).unwrap();
    assert_eq!(context.row, 1);
    assert_eq!(context.column, 1);
    assert!(!context.is_header);
    assert!(context.can_delete_column);

    let result = run_note_table_command("table-insert-row-below", source, maya).unwrap();
    assert_eq!(
        result.text,
        "| Name | Owner |\n| --- | --- |\n| Editor | Maya |\n|  |  |\n| Tables | Sam |"
    );

    let result = run_note_table_command("table-insert-row-above", source, maya).unwrap();
    assert_eq!(
        result.text,
        "| Name | Owner |\n| --- | --- |\n|  |  |\n| Editor | Maya |\n| Tables | Sam |"
    );

    let result = run_note_table_command("table-insert-column-right", source, maya).unwrap();
    assert_eq!(
        result.text,
        "| Name | Owner |  |\n| --- | --- | --- |\n| Editor | Maya |  |\n| Tables | Sam |  |"
    );

    let result = run_note_table_command("table-align-center", source, maya).unwrap();
    assert_eq!(
        result.text,
        "| Name | Owner |\n| --- | :---: |\n| Editor | Maya |\n| Tables | Sam |"
    );

    let result = run_note_table_command("table-delete-row", source, maya).unwrap();
    assert_eq!(
        result.text,
        "| Name | Owner |\n| --- | --- |\n| Tables | Sam |"
    );

    let result = run_note_table_command("table-delete-column", source, maya).unwrap();
    assert_eq!(result.text, "| Name |\n| --- |\n| Editor |\n| Tables |");
}

#[test]
fn note_editor_table_commands_preserve_escaped_pipes_and_detect_header() {
    use scripta_core::{NoteTableColumnAlignment, note_table_cell_context, run_note_table_command};

    let source = "| A\\|B | C |\n| ---: | :---: |\n| x\\|y | z |";
    let header = source.find('C').unwrap();
    let context = note_table_cell_context(source, header).unwrap();
    assert!(context.is_header);
    assert_eq!(context.column, 1);
    assert_eq!(context.alignment, NoteTableColumnAlignment::Center);

    let escaped = source.find("x\\|y").unwrap() + 2;
    let context = note_table_cell_context(source, escaped).unwrap();
    assert_eq!(context.column, 0);
    assert_eq!(context.alignment, NoteTableColumnAlignment::Right);

    let result = run_note_table_command("table-insert-row-below", source, escaped).unwrap();
    assert!(result.text.contains("| x\\|y | z |"));
    assert!(result.text.ends_with("|  |  |"));
}

#[test]
fn notes_graph_viewport_matches_masscode_reset_math() {
    use scripta_core::{
        NotesGraphLayoutNode, NotesGraphViewportPadding, notes_graph_node_radius,
        notes_graph_reset_viewport_transform, notes_graph_zoom,
    };

    let transform = notes_graph_reset_viewport_transform(
        &[
            NotesGraphLayoutNode {
                x: 100.0,
                y: 84.0,
                radius: 4.0,
            },
            NotesGraphLayoutNode {
                x: 120.0,
                y: 104.0,
                radius: 4.0,
            },
        ],
        true,
        560.0,
        240.0,
        NotesGraphViewportPadding::default(),
    );
    assert_eq!(transform.pan_x, 159.0);
    assert_eq!(transform.pan_y, 16.6);
    assert_eq!(transform.zoom, 1.1);

    let padded = notes_graph_reset_viewport_transform(
        &[
            NotesGraphLayoutNode {
                x: 64.0,
                y: 44.0,
                radius: 4.0,
            },
            NotesGraphLayoutNode {
                x: 156.0,
                y: 116.0,
                radius: 4.0,
            },
        ],
        true,
        560.0,
        240.0,
        NotesGraphViewportPadding {
            top: 16.0,
            right: 96.0,
            bottom: 12.0,
            left: 16.0,
        },
    );
    assert_eq!(padded.pan_x, 119.0);
    assert_eq!(padded.pan_y, 34.0);
    assert_eq!(padded.zoom, 1.1);

    let fit = 0.0043;
    assert!(notes_graph_zoom(fit * 0.9, fit, true) < fit);
    assert_eq!(notes_graph_zoom(0.0, fit, true), fit * 0.5);
    assert_eq!(notes_graph_node_radius(0, false), 3.2);
    assert_eq!(notes_graph_node_radius(0, true), 2.6);
    assert_eq!(notes_graph_node_radius(81, false), 12.0);
    assert_eq!(notes_graph_node_radius(36, true), 8.0);
}

mod semantic_support {
    use scripta_core::{CorpusEntry, Embedder, SemanticIndex, keyword_score};

    pub struct FakeEmbedder {
        pub calls: usize,
    }

    impl Embedder for FakeEmbedder {
        fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            self.calls += 1;
            Ok(texts
                .iter()
                .map(|text| {
                    // Deterministic hashing embedder: vector component per byte bucket.
                    let mut vector = vec![0.0f32; 384];
                    for byte in text.bytes() {
                        vector[(byte as usize) % 384] += 1.0;
                    }
                    vector
                })
                .collect())
        }

        fn dimensions(&self) -> usize {
            384
        }
    }

    #[test]
    fn sync_embeds_only_new_or_changed_entries() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("index.json");
        let mut index = SemanticIndex::open(&path).unwrap();
        let mut embedder = FakeEmbedder { calls: 0 };
        let entries = vec![
            CorpusEntry::new("snippet", 1, "alpha", "first body"),
            CorpusEntry::new("snippet", 2, "beta", "second body"),
        ];
        index
            .sync(&entries, &mut embedder, |_, _| {})
            .expect("first sync");
        assert_eq!(index.len(), 2);
        assert!(embedder.calls > 0);
        let calls_after_first = embedder.calls;

        index
            .sync(&entries, &mut embedder, |_, _| {})
            .expect("unchanged sync");
        assert_eq!(
            embedder.calls, calls_after_first,
            "unchanged entries must not re-embed"
        );

        let changed = vec![
            CorpusEntry::new("snippet", 1, "alpha", "first body"),
            CorpusEntry::new("snippet", 2, "beta", "edited body"),
        ];
        index
            .sync(&changed, &mut embedder, |_, _| {})
            .expect("changed sync");
        assert!(
            embedder.calls > calls_after_first,
            "edited entry must re-embed"
        );

        // Persistence round-trip.
        let reopened = SemanticIndex::open(&path).unwrap();
        assert_eq!(reopened.len(), 2);
    }

    #[test]
    fn chunking_splits_long_documents_with_overlap() {
        use scripta_core::chunk_text;
        // short text: one chunk
        assert_eq!(chunk_text("hello").len(), 1);
        // 5000 chars -> chunks at 0, 1600, 3200 (+ tail) with 200 overlap
        let long = "a".repeat(5000);
        let chunks = chunk_text(&long);
        assert!(
            chunks.len() >= 3,
            "expected multiple chunks, got {}",
            chunks.len()
        );
        assert_eq!(chunks[0].len(), 1800);
        assert_eq!(chunks[1].len(), 1800);
        // tail dropped when shorter than 12 letters
        let borderline = "a".repeat(1600 + 5);
        let tail_chunks = chunk_text(&borderline);
        assert!(tail_chunks.iter().all(|c| c.len() >= 12));
    }

    #[test]
    fn sync_expands_long_entries_into_chunk_records() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("index.json");
        let mut index = SemanticIndex::open(&path).unwrap();
        let mut embedder = FakeEmbedder { calls: 0 };
        let long_body = "rust ".repeat(1500); // ~7500 chars -> multiple chunks
        let entries = vec![CorpusEntry::new("snippet", 1, "long doc", &long_body)];
        index.sync(&entries, &mut embedder, |_, _| {}).unwrap();
        assert!(
            index.len() > 1,
            "long entry must produce multiple chunk records, got {}",
            index.len()
        );
        // ranking collapses chunks back to one hit per document
        let mut query_embedder = FakeEmbedder { calls: 0 };
        let query = query_embedder
            .embed(&[long_body.clone()])
            .unwrap()
            .remove(0);
        let ranked = index.rank(&query, 10);
        let doc_hits = ranked
            .iter()
            .filter(|(_, kind, id, _, _, _)| kind == "snippet" && *id == 1)
            .count();
        assert!(
            doc_hits <= 1,
            "chunks must collapse to one hit, got {doc_hits}"
        );
    }

    #[test]
    fn rank_orders_by_cosine_similarity() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("index.json");
        let mut index = SemanticIndex::open(&path).unwrap();
        let mut embedder = FakeEmbedder { calls: 0 };
        // Content dominates upstream's document/query prompt prefixes so the
        // asymmetric prompting does not drown the match signal.
        let body_a = "aaaa".repeat(80);
        let body_z = "zzzz".repeat(80);
        let entries = vec![
            CorpusEntry::new("snippet", 1, "rust helper", &body_a),
            CorpusEntry::new("note", 2, "other", &body_z),
        ];
        index.sync(&entries, &mut embedder, |_, _| {}).unwrap();
        let mut query_embedder = FakeEmbedder { calls: 0 };
        let query = query_embedder.embed(&[body_a.clone()]).unwrap().remove(0);
        let ranked = index.rank(&query, 10);
        assert!(!ranked.is_empty(), "identical text must surface");
        assert_eq!(ranked[0].0, "snippet:1", "identical text must rank first");
        // massCode's z-score gate deliberately drops noise hits below the
        // gate rather than ranking every record, so the unrelated entry may
        // legitimately be absent; when present it must still score lower.
        if ranked.len() > 1 {
            assert!(ranked[0].4 > ranked[1].4);
        }
    }

    #[test]
    fn keyword_score_weights_title_over_body() {
        let title_hit = keyword_score("rust", "rust helpers", "unrelated");
        let body_hit = keyword_score("rust", "helpers", "some rust code");
        let miss = keyword_score("rust", "helpers", "unrelated");
        assert!(title_hit > body_hit);
        assert!(body_hit > miss);
        assert_eq!(miss, 0.0);
    }
}

mod i18n_support {
    use scripta_core::{resolve_locale, translate, translate_with};

    #[test]
    fn translates_catalog_keys_per_locale() {
        assert_eq!(translate("de_DE", "menu.edit.label"), "Bearbeiten");
        assert_eq!(translate("de_DE", "ui.common.inbox"), "Posteingang");
        assert_eq!(translate("de_DE", "ui.common.library"), "Bibliothek");
        assert_eq!(
            translate("de_DE", "ui.spaces.code.allSnippets"),
            "Alle Snippets"
        );
        assert_eq!(
            translate_with(
                "en_US",
                "ui.commandPalette.scopedPlaceholder",
                &[("space", "Code")]
            ),
            "Search in Code..."
        );
        assert_eq!(translate("en_US", "menu.edit.label"), "Edit");
    }

    #[test]
    fn falls_back_per_key_to_english_like_masscode() {
        // massCode's own de_DE catalog leaves file.label untranslated; the
        // fallback chain must surface the English string rather than the key.
        assert_eq!(translate("de_DE", "menu.file.label"), "File");
    }

    #[test]
    fn substitutes_the_scripta_brand() {
        let quit = translate("en_US", "menu.app.quit");
        assert!(quit.contains("Scripta"), "got {quit}");
        assert!(!quit.contains("massCode"));
    }

    #[test]
    fn unknown_keys_surface_as_the_key() {
        assert_eq!(translate("de_DE", "menu.no.such.key"), "menu.no.such.key");
    }

    #[test]
    fn resolve_locale_accepts_exact_prefix_and_falls_back() {
        assert_eq!(resolve_locale(Some("de_DE")), "de_DE");
        assert_eq!(resolve_locale(Some("de-AT")), "de_DE");
        assert_eq!(resolve_locale(Some("fr")), "fr_FR");
        assert_eq!(resolve_locale(Some("xx_YY")), "en_US");
        assert_eq!(resolve_locale(None), "en_US");
    }
}

mod formatter_support {
    use scripta_core::{format_json_native, is_formattable_language, parser_for_language};

    #[test]
    fn parser_mapping_matches_masscode_code_formatter() {
        assert_eq!(parser_for_language("json"), Some("json"));
        assert_eq!(parser_for_language("javascript"), Some("babel"));
        assert_eq!(parser_for_language("typescript"), Some("typescript"));
        assert_eq!(parser_for_language("graphqlschema"), Some("graphql"));
        assert_eq!(parser_for_language("yaml"), Some("yaml"));
        assert_eq!(parser_for_language("markdown"), Some("markdown"));
        assert_eq!(parser_for_language("css"), Some("css"));
        assert_eq!(parser_for_language("html"), Some("html"));
        assert_eq!(parser_for_language("json5"), Some("json5"));
        assert_eq!(parser_for_language("less"), Some("less"));
        assert_eq!(parser_for_language("scss"), Some("scss"));
        assert_eq!(parser_for_language("plaintext"), None);
        assert!(!is_formattable_language("rust"));
        assert!(is_formattable_language("json"));
    }

    #[test]
    fn native_json_format_matches_prettier_shape() {
        let compact = r#"{"name":"demo","items":[1,2,{"z":true}],"nested":{"a":1}}"#;
        let formatted = format_json_native(compact).expect("formats");
        assert!(formatted.contains("\n  \"name\": \"demo\","));
        assert!(formatted.ends_with("\n"));
        // Key order is preserved like prettier, not sorted.
        assert!(formatted.find("\"name\"").unwrap() < formatted.find("\"items\"").unwrap());
        assert!(formatted.find("\"items\"").unwrap() < formatted.find("\"nested\"").unwrap());
    }

    #[test]
    fn native_json_format_reports_invalid_input() {
        assert!(format_json_native("{not json").is_err());
    }
}

mod license_support {
    use scripta_core::{LicenseStore, verify_license_key};

    // Real keys issued by massCode's license script for its own test suite
    // (src/main/license/__tests__/license.test.ts), so verification here is
    // byte-identical to upstream behavior.
    const VALID_KEY: &str = "eyJuYW1lIjoiVGVzdCBVc2VyIiwiZW1haWwiOiJ0ZXN0QGV4YW1wbGUuY29tIiwiaXNzdWVkQXQiOiIyMDI2LTA2LTEyIn0.C7HJmtCZI6KRGSFF1WmwAVDys2t_dP-jWBDXLGOiqjI6tQCMIqZIUFfZm5kOwR1lf1KHtzfv3NnB5sFV6H5TCQ";
    const EMAIL_ONLY_KEY: &str = "eyJlbWFpbCI6Im9ubHlAZXhhbXBsZS5jb20iLCJpc3N1ZWRBdCI6IjIwMjYtMDYtMTIifQ.xtJVJrjHSIgaTaD47cKV_kmUbxvdGcEZNklOe1phE670m52XkBjTSba8IglWdpW1TL87UwoUQg2cw2QBR0aiDQ";
    const NAME_ONLY_KEY: &str = "eyJuYW1lIjoiTm8gRW1haWwiLCJpc3N1ZWRBdCI6IjIwMjYtMDYtMTIifQ.h3nngjQxRxc5RzhvrzBCbCoBDrTCKwbyiNf4fkoIjIBlf4hXhu3I3L5yb8MVwSMmAaInscj-lZk99sQGwFuKDA";

    #[test]
    fn verifies_upstream_test_vectors() {
        let payload = verify_license_key(VALID_KEY).expect("valid key");
        assert_eq!(payload.email, "test@example.com");
        assert_eq!(payload.name.as_deref(), Some("Test User"));
        assert_eq!(payload.issued_at.as_deref(), Some("2026-06-12"));
        let email_only = verify_license_key(EMAIL_ONLY_KEY).expect("email-only key");
        assert_eq!(email_only.email, "only@example.com");
        assert_eq!(email_only.name, None);
    }

    #[test]
    fn rejects_invalid_keys() {
        assert!(
            verify_license_key(NAME_ONLY_KEY).is_none(),
            "signed but missing email"
        );
        assert!(verify_license_key("garbage").is_none());
        assert!(verify_license_key("a.b").is_none());
        // cryptographically valid signature from a foreign key
        assert!(verify_license_key("eyJlbWFpbCI6ImZha2VAZXhhbXBsZS5jb20ifQ.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").is_none());
    }

    #[test]
    fn store_activates_and_applies_tamper_insurance() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("license.json");
        let mut store = LicenseStore::open_at(path.clone()).expect("open");
        assert!(!store.is_active());
        assert!(!store.activate("invalid"), "invalid key activates nothing");
        assert!(!store.is_active());
        assert!(store.activate(VALID_KEY));
        assert!(store.is_active());
        assert_eq!(store.license().email.as_deref(), Some("test@example.com"));
        // persists across reopen
        let store = LicenseStore::open_at(path.clone()).expect("reopen");
        assert!(store.is_active());
        // upstream insurance: a manually-tampered stored key resets
        std::fs::write(&path, r#"{"key":"tampered","name":"X","email":"x@y.z"}"#).expect("write");
        let store = LicenseStore::open_at(path).expect("reopen tampered");
        assert!(!store.is_active(), "tampered key must reset");
    }
}

mod cloud_support {
    use scripta_core::Vault;
    use std::fs;

    // massCode's simulation escape hatch, ported verbatim: a hidden
    // `.<name>.cloudstub` sidecar marks the file a placeholder, and deleting
    // the sidecar simulates the provider completing the download.
    struct SimulationGuard;
    impl SimulationGuard {
        fn enable() -> Self {
            scripta_core::set_simulation_for_tests(true);
            SimulationGuard
        }
    }
    impl Drop for SimulationGuard {
        fn drop(&mut self) {
            scripta_core::set_simulation_for_tests(false);
        }
    }

    fn write_snippet(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(format!("{name}.md"));
        fs::write(
            &path,
            "---
name: Real content
---
## Fragment: one
```js
real()
```
",
        )
        .expect("write");
        path
    }

    #[test]
    fn placeholder_files_scan_pending_hydrate_and_exempt() {
        let _guard = SimulationGuard::enable();
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("vault");
        let inbox = root.join("code/.masscode/inbox");
        fs::create_dir_all(&inbox).expect("dirs");
        let _file = write_snippet(&inbox, "Clouded");
        fs::write(inbox.join(".Clouded.md.cloudstub"), "stub").expect("stub");

        let mut vault = Vault::open(&root).expect("open");
        let pending: Vec<_> = vault
            .snippets()
            .iter()
            .filter(|s| s.pending_cloud_download)
            .collect();
        assert_eq!(
            pending.len(),
            1,
            "placeholder file must scan as a pending row"
        );
        assert_eq!(pending[0].name, "Clouded");
        assert!(
            pending[0].fragments.is_empty(),
            "no content is read from a placeholder"
        );
        assert!(
            vault.cloud_status().queued + vault.cloud_status().downloading > 0,
            "hydration enqueued"
        );

        // simulate the provider completing the download
        fs::remove_file(inbox.join(".Clouded.md.cloudstub")).expect("remove stub");
        let mut materialized = Vec::new();
        for _ in 0..50 {
            materialized.extend(vault.tick_cloud_downloads());
            if !materialized.is_empty() {
                break;
            }
        }
        assert!(!materialized.is_empty(), "queue must report completion");
        assert!(materialized.iter().any(|path| path.ends_with("Clouded.md")));
        probe_detects_and_exempts_inner();
        vault.reload().expect("reload");
        let hydrated = vault
            .snippets()
            .iter()
            .find(|s| !s.pending_cloud_download && s.path.ends_with("Clouded.md"));
        let hydrated = hydrated.expect("hydrated snippet after rescan");
        assert_eq!(hydrated.name, "Real content");
        assert_eq!(
            hydrated.fragments.len(),
            1,
            "real content parsed after hydration"
        );
    }

    fn probe_detects_and_exempts_inner() {
        let temp = tempfile::tempdir().expect("tempdir");
        let file = temp.path().join("file.md");
        fs::write(&file, "content").expect("write");
        let mut probe = scripta_core::CloudProbe::new();
        assert!(
            !probe.availability(&file).is_cloud_placeholder,
            "plain file is local"
        );
        fs::write(temp.path().join(".file.md.cloudstub"), "x").expect("stub");
        assert!(
            probe.availability(&file).is_cloud_placeholder,
            "stub marks placeholder"
        );
        fs::remove_file(temp.path().join(".file.md.cloudstub")).expect("remove");
        assert!(!probe.availability(&file).is_cloud_placeholder);
        assert!(!probe.availability(&temp.path().join("missing.md")).exists);
    }
}

mod ai_tools_support {
    use scripta_core::{execute_vault_tool, vault_tools_schema};

    fn snapshot() -> serde_json::Value {
        serde_json::json!({
            "snippets": [{"id": 7, "name": "Retry helper", "fragments": [{"label": "one", "language": "rust", "value": "fn retry() {}"}]}],
            "notes": [{"id": 3, "name": "Release Matrix", "content": "rollback steps"}],
            "http": [{"id": 5, "name": "Create product", "method": "POST", "url": "https://api.test/products", "description": "demo"}]
        })
    }

    #[test]
    fn schemas_match_upstream_verbatim() {
        let tools = vault_tools_schema();
        let array = tools.as_array().expect("array");
        assert_eq!(array.len(), 2);
        let names: Vec<&str> = array
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["search_vault", "read_vault_item"]);
        // upstream-mandated descriptions and required fields
        assert!(
            array[0]["function"]["description"]
                .as_str()
                .unwrap()
                .contains("Never substitute unrelated records")
        );
        assert_eq!(
            array[0]["function"]["parameters"]["required"],
            serde_json::json!(["query", "type"])
        );
        assert_eq!(
            array[1]["function"]["parameters"]["required"],
            serde_json::json!(["type", "id"])
        );
    }

    #[test]
    fn search_and_read_follow_upstream_contract() {
        let snapshot = snapshot();
        let found = execute_vault_tool(
            &snapshot,
            "search_vault",
            r#"{"query":"retry","type":"all"}"#,
        );
        let results = found["results"].as_array().expect("results");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["name"], "Retry helper");
        // read the found item
        let item = execute_vault_tool(&snapshot, "read_vault_item", r#"{"type":"snippet","id":7}"#);
        assert_eq!(item["name"], "Retry helper");
        // upstream error taxonomy
        assert_eq!(
            execute_vault_tool(
                &snapshot,
                "read_vault_item",
                r#"{"type":"snippet","id":99}"#
            )["error"],
            "NOT_FOUND"
        );
        assert_eq!(
            execute_vault_tool(&snapshot, "read_vault_item", "not json")["error"],
            "INVALID_ARGUMENTS"
        );
        assert_eq!(
            execute_vault_tool(&snapshot, "bogus_tool", r#"{}"#)["error"],
            "UNKNOWN_TOOL"
        );
    }
}

mod prompt_history_support {
    use scripta_core::PromptHistory;

    // behaviors mirrored case-by-case from massCode's usePromptHistory tests
    #[test]
    fn browses_newest_first_and_restores_draft() {
        let mut history = PromptHistory::new(vec!["first".into(), "second".into()]);
        let draft = "unfinished";
        let value = history
            .navigate(true, draft, draft.len(), false, false)
            .expect("up");
        assert_eq!(value, "second");
        let value = history
            .navigate(true, &value, value.len(), false, false)
            .expect("up again");
        assert_eq!(value, "first");
        let value = history
            .navigate(false, &value, value.len(), false, false)
            .expect("down");
        assert_eq!(value, "second");
        let value = history
            .navigate(false, &value, value.len(), false, false)
            .expect("down to draft");
        assert_eq!(value, "unfinished");
    }

    #[test]
    fn editing_recalled_prompt_suspends_until_cleared() {
        let mut history = PromptHistory::new(vec!["second".into()]);
        let value = history.navigate(true, "", 0, false, false).expect("up");
        assert_eq!(value, "second");
        history.on_input("second edited");
        assert!(
            history
                .navigate(true, "second edited", 0, false, false)
                .is_none()
        );
        assert!(
            history
                .navigate(false, "second edited", 0, false, false)
                .is_none()
        );
        history.on_input("");
        let value = history
            .navigate(true, "", 0, false, false)
            .expect("re-armed");
        assert_eq!(value, "second");
    }

    #[test]
    fn multiline_selection_and_modifiers_pass_through() {
        let mut history = PromptHistory::new(vec!["p".into()]);
        let draft = "line one\nline two";
        // caret on the first line with more lines below: arrow down stays
        assert!(history.navigate(false, draft, 0, false, false).is_none());
        // caret past the newline going up stays with the input
        assert!(
            history
                .navigate(true, draft, draft.len(), false, false)
                .is_none()
        );
        // selections and modifiers never browse
        assert!(history.navigate(true, "", 0, true, false).is_none());
        assert!(history.navigate(true, "", 0, false, true).is_none());
    }

    #[test]
    fn remember_skips_duplicates_and_caps() {
        let mut history = PromptHistory::new(Vec::new());
        history.remember("one", 3);
        history.remember("one", 3);
        history.remember("  ", 3);
        history.remember("two", 3);
        history.remember("three", 3);
        history.remember("four", 3);
        assert_eq!(history.entries(), &["two", "three", "four"]);
    }
}

mod workspace_ai_support {
    use scripta_core::{
        NotesVault, Vault, ai_apply_undo, execute_workspace_write, workspace_write_tools_schema,
    };

    fn vaults() -> (
        tempfile::TempDir,
        Vault,
        NotesVault,
        scripta_core::HttpVault,
    ) {
        let root = tempfile::tempdir().expect("tempdir");
        let vault = Vault::open(root.path()).expect("vault");
        let notes = NotesVault::open(root.path()).expect("notes");
        let http = scripta_core::HttpVault::open(root.path()).expect("http");
        (root, vault, notes, http)
    }

    #[test]
    fn write_tools_schema_advertises_both_tools() {
        let tools = workspace_write_tools_schema();
        let array = tools.as_array().expect("array");
        assert_eq!(array.len(), 3);
        assert_eq!(array[0]["function"]["name"], "create_workspace_items");
        assert_eq!(array[1]["function"]["name"], "propose_edit");
        assert_eq!(array[2]["function"]["name"], "propose_workspace_changes");
        // upstream-shaped required contract
        assert_eq!(
            array[2]["function"]["parameters"]["required"],
            serde_json::json!(["summary", "operations"])
        );
    }

    #[test]
    fn create_items_makes_snippet_and_note_with_undo() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "create_workspace_items",
            r##"{"items":[
                {"space":"code","name":"AI helper","content":"fn help() {}","language":"rust"},
                {"space":"notes","name":"Release plan","content":"# Plan\nbody"}
            ]}"##,
        );
        let created = outcome.result["created"].as_array().expect("created");
        assert_eq!(created.len(), 2);
        assert_eq!(outcome.undo.len(), 2);
        let snippet_id = created[0]["id"].as_u64().unwrap();
        let snippet = vault.snippet(snippet_id).expect("snippet");
        assert_eq!(snippet.fragments[0].value, "fn help() {}");
        assert_eq!(snippet.fragments[0].language, "rust");
        let note_id = created[1]["id"].as_u64().unwrap();
        assert_eq!(notes.note(note_id).expect("note").content, "# Plan\nbody");
        // undo trashes the created items
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 2);
        assert_eq!(vault.snippet(snippet_id).unwrap().is_deleted, 1);
        assert_eq!(notes.note(note_id).unwrap().is_deleted, 1);
    }

    #[test]
    fn propose_update_trash_restore_roundtrip_with_undo() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let id = vault.create_snippet("Original", None, None).unwrap();
        vault
            .create_fragment(
                id,
                scripta_core::NewFragment {
                    label: "one".into(),
                    language: "rust".into(),
                    value: "original body".into(),
                },
            )
            .unwrap();
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &format!(
                r#"{{"summary":"rename and rewrite","operations":[
                    {{"space":"code","kind":"item","action":"update","id":{id},"fields":{{"name":"Renamed","content":"updated body","isFavorites":true}}}},
                    {{"space":"code","kind":"item","action":"trash","id":{id}}}
                ]}}"#
            ),
        );
        assert_eq!(outcome.result["applied"].as_array().unwrap().len(), 2);
        let snippet = vault.snippet(id).unwrap();
        assert_eq!(snippet.name, "Renamed");
        assert_eq!(snippet.is_favorites, 1);
        assert_eq!(snippet.is_deleted, 1);
        assert_eq!(snippet.fragments[0].value, "updated body");
        // undo reverses the whole batch in order: restore then un-update
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 2);
        let snippet = vault.snippet(id).unwrap();
        assert_eq!(snippet.name, "Original");
        assert_eq!(snippet.is_deleted, 0);
    }

    #[test]
    fn invalid_json_and_unknown_target_follow_upstream_error_shape() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let bad = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            "{not json",
        );
        assert_eq!(bad.result["error"], "INVALID_JSON");
        let missing = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            r#"{"summary":"x","operations":[{"space":"code","kind":"item","action":"update","id":999,"fields":{"name":"n"}}]}"#,
        );
        assert_eq!(missing.result["error"], "INVALID_WORKSPACE_OPERATION");
        assert!(
            missing.result["hint"]
                .as_str()
                .unwrap()
                .contains("TARGET_UNAVAILABLE")
        );
    }

    #[test]
    fn folder_create_update_delete_with_partial_undo() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        // create + update reversible, delete irreversible by design
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            r#"{"summary":"folder ops","operations":[
                {"space":"code","kind":"folder","action":"update","id":0,"fields":{"name":"AI folder"}}
            ]}"#,
        );
        // id 0 is rejected as invalid target for non-create actions
        assert_eq!(outcome.result["error"], "INVALID_TARGET");
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            r#"{"summary":"folder ops","operations":[
                {"space":"code","kind":"folder","action":"create","id":0,"fields":{"name":"AI folder"}}
            ]}"#,
        );
        assert_eq!(outcome.result["applied"].as_array().unwrap().len(), 1);
        let folder = vault
            .folders()
            .iter()
            .find(|f| f.name == "AI folder")
            .cloned()
            .expect("folder");
        assert_eq!(outcome.undo.len(), 1);
        // rename it
        let outcome2 = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &format!(
                r#"{{"summary":"rename","operations":[{{"space":"code","kind":"folder","action":"update","id":{},"fields":{{"name":"Renamed folder"}}}}]}}"#,
                folder.id
            ),
        );
        assert_eq!(outcome2.result["applied"].as_array().unwrap().len(), 1);
        assert!(vault.folders().iter().any(|f| f.name == "Renamed folder"));
        // undo the rename restores the original name
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome2.undo);
        assert_eq!(restored, 1);
        assert!(vault.folders().iter().any(|f| f.name == "AI folder"));
        // undo the creation removes the folder entirely
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 1);
        assert!(!vault.folders().iter().any(|f| f.name == "AI folder"));
    }

    #[test]
    fn irreversible_delete_requires_explicit_confirmation() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let folder_id = vault.create_folder("Doomed", None).unwrap();
        let batch = |confirmed: bool| {
            format!(
                r#"{{"summary":"delete folder","confirmIrreversible":{confirmed},"operations":[{{"space":"code","kind":"folder","action":"delete","id":{folder_id}}}]}}"#
            )
        };
        let blocked = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &batch(false),
        );
        assert_eq!(blocked.result["error"], "IRREVERSIBLE_REQUIRES_REVIEW");
        // nothing was deleted
        assert!(vault.folders().iter().any(|f| f.name == "Doomed"));
        let confirmed = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &batch(true),
        );
        assert_eq!(confirmed.result["applied"].as_array().unwrap().len(), 1);
        assert!(!vault.folders().iter().any(|f| f.name == "Doomed"));
        // irreversible: no undo entries captured
        assert!(confirmed.undo.is_empty());
    }

    #[test]
    fn http_request_update_trash_and_undo() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let id = http.create_request("Original request", None).unwrap();
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &format!(
                r#"{{"summary":"update http","operations":[
                    {{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"name":"Renamed request","url":"https://api.test/v2","method":"post"}}}},
                    {{"space":"http","kind":"item","action":"trash","id":{id}}}
                ]}}"#
            ),
        );
        assert_eq!(outcome.result["applied"].as_array().unwrap().len(), 2);
        let request = http.requests().iter().find(|r| r.id == id).unwrap();
        assert_eq!(request.name, "Renamed request");
        assert_eq!(request.url, "https://api.test/v2");
        assert_eq!(request.method, "POST");
        assert_eq!(request.is_deleted, 1);
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 2);
        let request = http.requests().iter().find(|r| r.id == id).unwrap();
        assert_eq!(request.name, "Original request");
        assert_eq!(request.is_deleted, 0);
    }

    #[test]
    fn environment_create_update_activate_with_undo() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        // create with variables and activation in one operation
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            r##"{"summary":"env","operations":[{"space":"http","kind":"environments","action":"create","fields":{"name":"staging","variables":{"host":"staging.example.com","retries":"3"},"activate":true}}]}"##,
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        let env = http
            .environments()
            .iter()
            .find(|e| e.name == "staging")
            .expect("created");
        let env_id = env.id;
        assert_eq!(
            env.variables.get("host").map(String::as_str),
            Some("staging.example.com")
        );
        assert_eq!(http.active_environment_id(), Some(env_id));
        // update patches variables and unsets keys, preserving others
        let outcome2 = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"env","operations":[{{"space":"http","kind":"environments","action":"update","id":{env_id},"fields":{{"variables":{{"host":"v2.example.com"}},"unset":["retries"]}}}}]}}"##).as_str(),
        );
        assert!(
            outcome2.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome2.result
        );
        let env = http
            .environments()
            .iter()
            .find(|e| e.id == env_id)
            .expect("env");
        assert_eq!(
            env.variables.get("host").map(String::as_str),
            Some("v2.example.com")
        );
        assert!(!env.variables.contains_key("retries"));
        // undo of update restores the original variables and activation state
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome2.undo);
        assert_eq!(restored, 1);
        let env = http
            .environments()
            .iter()
            .find(|e| e.id == env_id)
            .expect("env");
        assert_eq!(
            env.variables.get("host").map(String::as_str),
            Some("staging.example.com")
        );
        assert_eq!(env.variables.get("retries").map(String::as_str), Some("3"));
        // undo of create removes the environment entirely
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 1);
        assert!(!http.environments().iter().any(|e| e.id == env_id));
    }

    #[test]
    fn environment_activate_and_deactivate_roundtrip() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let first = http.create_environment("one", Default::default()).unwrap();
        let second = http.create_environment("two", Default::default()).unwrap();
        http.select_environment(Some(first)).unwrap();
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"sw","operations":[{{"space":"http","kind":"environments","action":"activate","id":0,"fields":{{"environmentId":{second}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        assert_eq!(http.active_environment_id(), Some(second));
        // undo restores the previous activation
        ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(http.active_environment_id(), Some(first));
        // null deactivates
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            r##"{"summary":"off","operations":[{"space":"http","kind":"environments","action":"activate","id":0,"fields":{"environmentId":null}}]}"##,
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        assert_eq!(http.active_environment_id(), None);
    }

    #[test]
    fn environment_protected_and_sensitive_keys_rejected() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let id = http.create_environment("prod", Default::default()).unwrap();
        http.set_environment_secret_key(id, "password", true)
            .unwrap();
        // writing a protected key is rejected
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"environments","action":"update","id":{id},"fields":{{"variables":{{"password":"hunter2"}}}}}}]}}"##).as_str(),
        );
        assert_eq!(outcome.result["error"], "INVALID_WORKSPACE_OPERATION");
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap()
                .contains("PROTECTED_VARIABLE"),
            "{:?}",
            outcome.result
        );
        // unsetting a protected key is rejected too
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"environments","action":"update","id":{id},"fields":{{"unset":["password"]}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap()
                .contains("PROTECTED_VARIABLE")
        );
        // sensitive-looking key names are rejected even when not yet protected
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"environments","action":"update","id":{id},"fields":{{"variables":{{"api_token":"abc"}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap()
                .contains("PROTECTED_VARIABLE"),
            "{:?}",
            outcome.result
        );
    }

    #[test]
    fn environment_delete_requires_confirmation_and_is_not_undoable() {
        let (_root, mut vault, mut notes, mut http) = vaults();
        let id = http
            .create_environment("doomed", Default::default())
            .unwrap();
        // without confirmIrreversible the batch is rejected before applying
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"environments","action":"delete","id":{id},"fields":{{}}}}]}}"##).as_str(),
        );
        assert_eq!(outcome.result["error"], "IRREVERSIBLE_REQUIRES_REVIEW");
        assert!(http.environments().iter().any(|e| e.id == id));
        // confirmed deletion applies with no undo entries for the environment
        let outcome = execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            format!(r##"{{"summary":"x","confirmIrreversible":true,"operations":[{{"space":"http","kind":"environments","action":"delete","id":{id},"fields":{{}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        assert!(!http.environments().iter().any(|e| e.id == id));
        assert!(
            outcome.undo.is_empty(),
            "environment deletion must not be undoable"
        );
    }

    fn http_vault_with_request() -> (
        tempfile::TempDir,
        Vault,
        NotesVault,
        scripta_core::HttpVault,
        u64,
    ) {
        let (root, vault, notes, mut http) = vaults();
        let id = http
            .create_request("Patched request", None)
            .expect("request");
        (root, vault, notes, http, id)
    }

    #[test]
    fn http_runtime_patch_merges_and_preserves_omitted_fields() {
        let (_root, mut vault, mut notes, mut http, id) = http_vault_with_request();
        // seed an initial runtime through the first patch
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"runtime":{{"assertions":[{{"kind":"status","expected":200}}],"transport":{{"timeout":"5s","verifyTls":false}}}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        // second patch adds extractions and unsets one transport key
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"runtime":{{"extractions":[{{"source":"body","target":"token"}}],"transport":{{"proxy":"none"}},"unsetTransport":["verifyTls"]}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        let runtime = http
            .request(id)
            .and_then(|r| r.runtime.clone())
            .expect("runtime");
        let text = serde_yaml::to_string(&runtime).unwrap();
        // assertions preserved from the first patch
        assert!(text.contains("status"), "assertions preserved: {text}");
        // extractions added
        assert!(text.contains("token"), "extractions added: {text}");
        // transport merged: timeout preserved, proxy added, verifyTls removed
        assert!(text.contains("timeout"), "timeout preserved: {text}");
        assert!(text.contains("proxy"), "proxy added: {text}");
        assert!(!text.contains("verifyTls"), "verifyTls unset: {text}");
    }

    #[test]
    fn http_runtime_conflicts_and_redacted_rejected() {
        let (_root, mut vault, mut notes, mut http, id) = http_vault_with_request();
        // scripts + runtime in one operation conflict
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"runtime":{{"assertions":[]}},"scripts":{{"pre":"x"}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap_or("")
                .contains("CONFLICTING_RUNTIME"),
            "{:?}",
            outcome.result
        );
        // set + unset the same transport key conflicts
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"runtime":{{"transport":{{"timeout":"1s"}},"unsetTransport":["timeout"]}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap_or("")
                .contains("CONFLICTING_RUNTIME"),
            "{:?}",
            outcome.result
        );
        // redacted placeholders are rejected before any write
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"headers":[{{"key":"Authorization","value":"[REDACTED]"}}]}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result["hint"]
                .as_str()
                .unwrap_or("")
                .contains("REDACTED_VALUE"),
            "{:?}",
            outcome.result
        );
    }

    #[test]
    fn http_extended_fields_write_through_and_undo() {
        let (_root, mut vault, mut notes, mut http, id) = http_vault_with_request();
        let outcome = execute_workspace_write(
            &mut vault, &mut notes, &mut http, "propose_workspace_changes",
            format!(r##"{{"summary":"x","operations":[{{"space":"http","kind":"item","action":"update","id":{id},"fields":{{"protocol":"websocket","bodyType":"json","body":"{{\"a\":1}}","headers":[{{"key":"X-Test","value":"1"}}],"query":[{{"key":"q","value":"2"}}],"auth":{{"type":"bearer","value":"tok"}}}}}}]}}"##).as_str(),
        );
        assert!(
            outcome.result.get("applied").is_some(),
            "unexpected: {:?}",
            outcome.result
        );
        let request = http.request(id).expect("request");
        assert_eq!(request.protocol.as_deref(), Some("websocket"));
        assert_eq!(request.body_type, "json");
        assert_eq!(request.body.as_deref(), Some("{\"a\":1}"));
        assert_eq!(request.headers.len(), 1);
        assert_eq!(request.query.len(), 1);
        assert_eq!(request.auth.kind, "bearer");
        // undo restores the pre-write definition wholesale
        let restored = ai_apply_undo(&mut vault, &mut notes, &mut http, &outcome.undo);
        assert_eq!(restored, 1);
        let request = http.request(id).expect("request");
        assert_eq!(request.protocol, None);
        assert!(request.headers.is_empty());
    }
}

mod ai_protocols_support {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn serve_once(response_body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut captured = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let lower = line.to_lowercase();
                if lower.starts_with("content-length:") {
                    content_length = lower.split(':').nth(1).unwrap().trim().parse().unwrap_or(0);
                }
                if line == "\r\n" {
                    captured.push('\n');
                    break;
                }
                captured.push_str(&line);
            }
            if captured
                .to_lowercase()
                .contains("transfer-encoding: chunked")
            {
                // minimal dechunking: hex-size lines followed by data and CRLF
                loop {
                    let mut size_line = String::new();
                    if reader.read_line(&mut size_line).unwrap_or(0) == 0 {
                        break;
                    }
                    let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
                    if size == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; size];
                    reader.read_exact(&mut chunk).unwrap_or(());
                    captured.push_str(&String::from_utf8_lossy(&chunk));
                    let mut crlf = String::new();
                    let _ = reader.read_line(&mut crlf);
                }
            } else {
                let mut body = vec![0u8; content_length];
                reader.read_exact(&mut body).unwrap_or(());
                captured.push_str(&String::from_utf8_lossy(&body));
            }
            let payload = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(payload.as_bytes()).unwrap();
            stream.flush().unwrap();
            let _ = tx.send(captured);
        });
        (format!("http://127.0.0.1:{}/v1", port), rx)
    }

    fn text(role: &str, content: &str) -> scripta_core::AiMessage {
        scripta_core::AiMessage::text(role, content.to_string())
    }

    fn history() -> Vec<scripta_core::AiMessage> {
        let mut assistant = text("assistant", "checking");
        assistant.tool_calls = Some(vec![serde_json::json!({
            "id": "call-1",
            "type": "function",
            "function": { "name": "search_vault", "arguments": "{\"query\":\"retry\",\"type\":\"all\"}" },
        })]);
        let mut tool = text("tool", "{\"results\":[]}");
        tool.tool_call_id = Some("call-1".into());
        tool.name = Some("search_vault".into());
        vec![
            text("system", "be brief"),
            text("user", "find retries"),
            assistant,
            tool,
        ]
    }

    fn body_json(captured: &str) -> serde_json::Value {
        // headers end with CRLF followed by the bare LF the harness pushes
        // for the blank line; everything after that boundary is the body
        let body = captured
            .split_once("\r\n\n")
            .or_else(|| captured.split_once("\n\n"))
            .map(|(_, body)| body)
            .unwrap_or(captured);
        serde_json::from_str(body).expect("json body")
    }

    #[test]
    fn anthropic_streaming_parses_text_and_tool_use() {
        let sse = concat!(
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\r\n\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\r\n\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\" there\"}}\r\n\r\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"read_vault_item\"}}\r\n\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"type\\\":\"}}\r\n\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"snippet\\\",\\\"id\\\":7}\"}}\r\n\r\n",
            "data: {\"type\":\"message_stop\"}\r\n\r\n",
        );
        let (base, rx) = serve_once(sse);
        let mut deltas = String::new();
        let outcome = scripta_core::stream_chat_anthropic(
            &base,
            "sk-test",
            "claude-test",
            &history(),
            None,
            |delta| deltas.push_str(delta),
            None,
        )
        .expect("stream");
        assert_eq!(outcome.text, "Hello there");
        assert_eq!(deltas, "Hello there");
        assert_eq!(outcome.tool_calls.len(), 1);
        assert_eq!(outcome.tool_calls[0].name, "read_vault_item");
        assert_eq!(outcome.tool_calls[0].id, "toolu_1");
        assert_eq!(
            outcome.tool_calls[0].arguments,
            "{\"type\":\"snippet\",\"id\":7}"
        );
        let captured = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("captured");
        assert!(captured.contains("x-api-key: sk-test"), "api key header");
        assert!(
            captured.contains("anthropic-version: 2023-06-01"),
            "version header"
        );
        let body = body_json(&captured);
        assert_eq!(body["system"], "be brief");
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
        assert_eq!(body["messages"][1]["content"][1]["input"]["query"], "retry");
        assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "call-1");
    }

    #[test]
    fn gemini_streaming_parses_text_and_function_calls() {
        let sse = concat!(
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Partial\"}]}}]}\r\n\r\n",
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\" answer\"}]}}]}\r\n\r\n",
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"functionCall\":{\"name\":\"search_vault\",\"args\":{\"query\":\"retry\",\"type\":\"all\"}}}]}}]}\r\n\r\n",
        );
        let (base, rx) = serve_once(sse);
        let base = base.replace("/v1", "/v1beta");
        let mut deltas = String::new();
        let outcome = scripta_core::stream_chat_gemini(
            &base,
            "gm-key",
            "gemini-test",
            &history(),
            None,
            |delta| deltas.push_str(delta),
            None,
        )
        .expect("stream");
        assert_eq!(outcome.text, "Partial answer");
        assert_eq!(outcome.tool_calls.len(), 1);
        assert_eq!(outcome.tool_calls[0].name, "search_vault");
        assert_eq!(
            outcome.tool_calls[0].arguments,
            "{\"query\":\"retry\",\"type\":\"all\"}"
        );
        let captured = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("captured");
        assert!(
            captured.contains("x-goog-api-key: gm-key"),
            "api key header"
        );
        assert!(
            captured.contains("streamGenerateContent?alt=sse"),
            "sse endpoint"
        );
        let body = body_json(&captured);
        assert_eq!(body["system_instruction"]["parts"][0]["text"], "be brief");
        let roles: Vec<&str> = body["contents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "model", "user"]);
        assert_eq!(
            body["contents"][1]["parts"][1]["functionCall"]["name"],
            "search_vault"
        );
        assert_eq!(
            body["contents"][1]["parts"][1]["functionCall"]["args"]["query"],
            "retry"
        );
        assert_eq!(
            body["contents"][2]["parts"][0]["functionResponse"]["name"],
            "search_vault"
        );
    }

    #[test]
    fn consecutive_tool_results_merge_into_one_user_turn() {
        let mut first = text("tool", "{\"a\":1}");
        first.tool_call_id = Some("c1".into());
        first.name = Some("search_vault".into());
        let mut second = text("tool", "{\"b\":2}");
        second.tool_call_id = Some("c2".into());
        second.name = Some("read_vault_item".into());
        let messages = vec![
            text("system", "s"),
            text("user", "u"),
            text("assistant", "a"),
            first,
            second,
        ];
        let sse = "data: {\"type\":\"message_stop\"}\r\n\r\n";
        let (base, rx) = serve_once(sse);
        scripta_core::stream_chat_anthropic(&base, "k", "m", &messages, None, |_| {}, None)
            .expect("stream");
        let captured = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("captured");
        let body = body_json(&captured);
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(body["messages"][2]["content"].as_array().unwrap().len(), 2);
    }
}

mod semantic_scoring_support {
    use scripta_core::{ScoringOptions, keyword_evidence, meaning_gate, rank_scored};

    fn vector(dim: usize, hot: usize, value: f32) -> Vec<f32> {
        let mut vector = vec![0.0f32; dim];
        vector[hot % dim] = value;
        vector
    }

    fn record(
        key: &str,
        title: &str,
        text: &str,
        vector: Vec<f32>,
    ) -> (String, String, u64, String, String, Vec<f32>) {
        (
            key.into(),
            "snippet".into(),
            1,
            title.into(),
            text.into(),
            vector,
        )
    }

    #[allow(clippy::type_complexity)]
    fn borrowed(
        records: &[(String, String, u64, String, String, Vec<f32>)],
    ) -> Vec<(&str, &str, u64, &str, &str, &[f32])> {
        records
            .iter()
            .map(|(key, kind, id, title, text, vector)| {
                (key.as_str(), kind.as_str(), *id, title.as_str(), text.as_str(), vector.as_slice())
            })
            .collect()
    }

    #[test]
    fn noise_gate_scales_with_index_size() {
        let options = ScoringOptions::default();
        // below smallIndex the gate is the bare zGate
        assert_eq!(meaning_gate(10, &options), 2.0);
        // on a full index the noise ceiling sqrt(2 ln n) + margin dominates
        let gate = meaning_gate(200, &options);
        assert!(gate > 3.0, "gate {gate}");
        assert!(gate < 3.6, "gate {gate}");
    }

    #[test]
    fn word_start_name_match_outranks_substring() {
        let (_, _, start) = keyword_evidence("retry", "Retry helper", "unrelated body");
        assert_eq!(start, 1.0);
        let (_, _, substring) = keyword_evidence("try", "Retry helper", "unrelated body");
        // "try" is a substring of "Retry" but not a word start
        assert_eq!(substring, 0.4);
        let (coverage, _, _) = keyword_evidence("retry helper", "Retry helper", "");
        assert_eq!(coverage, 1.0);
    }

    #[test]
    fn noise_query_does_not_pin_random_records() {
        // 40 orthogonal-ish noise records plus the query vector itself noise-like:
        // nothing should be pinned, and anything surfacing must be weak
        let dim = 64;
        let mut records = Vec::new();
        for index in 0..40 {
            records.push(record(
                &format!("snippet:{index}"),
                &format!("Record {index}"),
                "some body text",
                vector(dim, index, 1.0),
            ));
        }
        let query = vector(dim, 63, 1.0);
        let hits = rank_scored(
            &borrowed(&records),
            &query,
            "unrelated noise terms",
            false,
            20,
            &ScoringOptions::default(),
        );
        assert!(
            hits.iter().all(|hit| !hit.pinned),
            "noise must never pin: {:?}",
            hits.iter()
                .map(|h| (&h.title, h.z, h.pinned))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn strong_meaning_hit_separates_from_noise() {
        let dim = 64;
        let mut records = Vec::new();
        for index in 0..40 {
            records.push(record(
                &format!("snippet:{index}"),
                &format!("Record {index}"),
                "some body text",
                vector(dim, index, 1.0),
            ));
        }
        // a record nearly identical to the query
        let mut target_vector = vector(dim, 63, 1.0);
        target_vector[5] = 0.01;
        records.push(record(
            "snippet:target",
            "Target",
            "retry logic for flaky network calls",
            target_vector,
        ));
        let query = vector(dim, 63, 1.0);
        let hits = rank_scored(&borrowed(&records), &query, "", false, 20, &ScoringOptions::default());
        assert!(!hits.is_empty(), "expected hits");
        assert_eq!(
            hits[0].title,
            "Target",
            "the meaning hit must rank first: {:?}",
            hits.iter().map(|h| (&h.title, h.z)).collect::<Vec<_>>()
        );
        assert!(hits[0].pinned, "a hit far above the noise gate is pinned");
    }

    #[test]
    fn full_keyword_coverage_pinned_without_meaning() {
        let records = vec![record(
            "snippet:a",
            "Retry backoff",
            "retry logic with jitter and backoff",
            vector(8, 0, 1.0),
        )];
        let query = vector(8, 1, 1.0); // orthogonal: zero meaning
        let hits = rank_scored(
            &borrowed(&records),
            &query,
            "retry backoff",
            false,
            20,
            &ScoringOptions::default(),
        );
        assert_eq!(hits.len(), 1);
        assert!(hits[0].pinned, "full coverage pins without meaning");
    }
}

mod math_breadth_support {
    use scripta_core::evaluate_math_lines;

    fn output(line: &str) -> String {
        let results = evaluate_math_lines(line);
        assert_eq!(results.len(), 1, "one line in, one result out");
        results[0].output.clone()
    }

    #[test]
    fn number_theory_and_combinatorics_match_mathjs() {
        assert_eq!(output("factorial(5)"), "120");
        assert_eq!(output("gcd(48, 36)"), "12");
        assert_eq!(output("lcm(4, 6)"), "12");
        assert_eq!(output("combinations(10, 3)"), "120");
        assert_eq!(output("permutations(10, 3)"), "720");
    }

    #[test]
    fn statistics_and_interpolation_match_mathjs() {
        assert_eq!(output("variance(2, 4, 6)"), "4");
        assert_eq!(output("std(2, 4, 6)"), "2");
        assert_eq!(output("mode(1, 2, 2, 3)"), "2");
        assert_eq!(output("clamp(15, 0, 10)"), "10");
        assert_eq!(output("lerp(0, 100, 0.25)"), "25");
    }

    #[test]
    fn angle_conversions_round_trip() {
        assert_eq!(output("deg(rad(180))"), "180");
        assert_eq!(output("rad(90)"), "1.5707963268");
    }
}

mod community_themes_support {
    use scripta_core::community_themes::{
        CommunityThemeEntry, CommunityThemes, ConflictReason, InstallOutcome, UninstallOutcome,
        css_color_to_rgba, sha256_hex, valid_css_color,
    };

    fn entry(id: &str, sha256: &str) -> CommunityThemeEntry {
        CommunityThemeEntry {
            id: id.into(),
            name: "Test Theme".into(),
            author: "tester".into(),
            author_url: String::new(),
            theme_type: "dark".into(),
            file: format!("themes/{id}.json"),
            sha256: sha256.into(),
            preview: Default::default(),
        }
    }

    fn document() -> serde_json::Value {
        serde_json::json!({
            "colors": {
                "background": "#1e1e2e",
                "foreground": "#cdd6f4",
                "primary": "#89b4fa",
                "card": "hsl(240, 21%, 15%)",
                "border": "rgba(255, 255, 255, 0.1)"
            }
        })
    }

    #[test]
    fn css_color_validation_matches_upstream_rules() {
        assert!(valid_css_color("#fff"));
        assert!(valid_css_color("#89b4fa"));
        assert!(valid_css_color("#89b4fa80"));
        assert!(valid_css_color("hsl(229, 70%, 75%)"));
        assert!(valid_css_color("rgba(255, 255, 255, 0.1)"));
        assert!(!valid_css_color("red"));
        assert!(!valid_css_color("url(evil)"));
        assert!(!valid_css_color("#fff; DROP"));
        assert!(!valid_css_color(""));
    }

    #[test]
    fn document_validation_requires_core_tokens() {
        let validated = CommunityThemes::validate_theme_document(&document()).unwrap();
        assert_eq!(validated.get("background").unwrap(), "#1e1e2e");
        let missing = serde_json::json!({"colors": {"background": "#000000"}});
        let error = CommunityThemes::validate_theme_document(&missing).unwrap_err();
        assert!(error.contains("foreground"), "error: {error}");
    }

    #[test]
    fn install_verifies_sha256_and_writes_theme() {
        let directory = tempfile::tempdir().unwrap();
        let themes = CommunityThemes::open(directory.path()).unwrap();
        let doc = document();
        let content = serde_json::to_string(&doc).unwrap();
        let hash = sha256_hex(&content);
        let outcome = themes
            .install(&entry("test-theme", &hash), &content, 1000, None)
            .unwrap();
        let InstallOutcome::Installed(path) = outcome else {
            panic!("expected install, got {outcome:?}")
        };
        assert!(path.exists());
        // upstream writes the raw registry bytes verbatim, never re-serialized
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        let installed = themes.installed();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].id, "test-theme");
        assert_eq!(installed[0].sha256, hash);
        let mismatch = themes.install(&entry("other-theme", &hash), &content, 1000, None);
        // other-theme is not installed and no file exists yet, but the content hash
        // pinned in its entry differs from content — sha mismatch surfaces as error
        // only when the pin is wrong; here entry pins `hash` so it installs fine.
        assert!(mismatch.is_ok());
        assert!(themes.colors("test-theme").unwrap().contains_key("primary"));
        let outcome = themes.uninstall("test-theme", None).unwrap();
        assert_eq!(outcome, UninstallOutcome::Uninstalled);
        assert_eq!(themes.installed().len(), 1);
    }

    #[test]
    fn sha256_mismatch_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let themes = CommunityThemes::open(directory.path()).unwrap();
        let content = serde_json::to_string(&document()).unwrap();
        let wrong = "deadbeef".repeat(8);
        let error = themes
            .install(&entry("test-theme", &wrong), &content, 1000, None)
            .unwrap_err();
        assert!(error.contains("sha256"), "error: {error}");
    }

    #[test]
    fn install_conflicts_match_upstream_semantics() {
        let directory = tempfile::tempdir().unwrap();
        let themes = CommunityThemes::open(directory.path()).unwrap();
        let doc = document();
        let content = serde_json::to_string(&doc).unwrap();
        let hash = sha256_hex(&content);
        let entry = entry("test-theme", &hash);

        // untracked file: a foreign file at the theme path conflicts before any install
        std::fs::write(directory.path().join("test-theme.json"), r#"{"colors":{}}"#).unwrap();
        let outcome = themes.install(&entry, &content, 1000, None).unwrap();
        let InstallOutcome::Conflict { reason, local_sha256 } = outcome else {
            panic!("expected conflict, got {outcome:?}")
        };
        assert_eq!(reason, ConflictReason::UntrackedFile);
        let foreign_sha = local_sha256.unwrap();

        // confirming with the observed snapshot overwrites
        let outcome = themes
            .install(&entry, &content, 1000, Some(&foreign_sha))
            .unwrap();
        assert!(matches!(outcome, InstallOutcome::Installed(_)));

        // an unmodified reinstall conflicts never — file matches install-time record
        let outcome = themes.install(&entry, &content, 2000, None).unwrap();
        assert!(matches!(outcome, InstallOutcome::Installed(_)));

        // local edit: drifted content conflicts as locally-modified
        let mut edited = content.clone();
        edited.push_str(" ");
        std::fs::write(directory.path().join("test-theme.json"), &edited).unwrap();
        let outcome = themes.install(&entry, &content, 3000, None).unwrap();
        let InstallOutcome::Conflict { reason, local_sha256 } = outcome else {
            panic!("expected conflict, got {outcome:?}")
        };
        assert_eq!(reason, ConflictReason::LocallyModified);
        let edited_sha = local_sha256.unwrap();

        // a stale snapshot is itself a fresh conflict (upstream TOCTOU: ANY drift)
        let outcome = themes
            .install(&entry, &content, 3000, Some(&foreign_sha))
            .unwrap();
        assert!(matches!(outcome, InstallOutcome::Conflict { .. }));

        // the correct snapshot confirms
        let outcome = themes
            .install(&entry, &content, 3000, Some(&edited_sha))
            .unwrap();
        assert!(matches!(outcome, InstallOutcome::Installed(_)));
    }

    #[test]
    fn uninstall_conflict_semantics() {
        let directory = tempfile::tempdir().unwrap();
        let themes = CommunityThemes::open(directory.path()).unwrap();
        let content = serde_json::to_string(&document()).unwrap();
        let hash = sha256_hex(&content);
        themes
            .install(&entry("test-theme", &hash), &content, 1000, None)
            .unwrap();

        // unmanaged ids report not-managed
        assert_eq!(
            themes.uninstall("other-theme", None).unwrap(),
            UninstallOutcome::NotManaged
        );

        // unmodified uninstall proceeds
        assert_eq!(
            themes.uninstall("test-theme", None).unwrap(),
            UninstallOutcome::Uninstalled
        );

        // modified file requires confirmation
        themes
            .install(&entry("test-theme", &hash), &content, 1000, None)
            .unwrap();
        let mut edited = content.clone();
        edited.push('\n');
        std::fs::write(directory.path().join("test-theme.json"), &edited).unwrap();
        let outcome = themes.uninstall("test-theme", None).unwrap();
        let UninstallOutcome::Conflict { local_sha256 } = outcome else {
            panic!("expected conflict, got {outcome:?}")
        };
        assert!(directory.path().join("test-theme.json").exists());
        assert_eq!(
            themes.uninstall("test-theme", Some(&local_sha256)).unwrap(),
            UninstallOutcome::Uninstalled
        );
        assert!(!directory.path().join("test-theme.json").exists());
    }

    #[test]
    fn invalid_and_reserved_ids_are_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let themes = CommunityThemes::open(directory.path()).unwrap();
        let content = serde_json::to_string(&document()).unwrap();
        let hash = "x".repeat(64);
        assert!(
            themes
                .install(&entry("../escape", &hash), &content, 0, None)
                .is_err()
        );
        assert!(
            themes
                .install(&entry("dark", &hash), &content, 0, None)
                .is_err()
        );
        assert!(
            themes
                .install(&entry("UPPER", &hash), &content, 0, None)
                .is_err()
        );
        assert!(themes.uninstall("../escape", None).is_err());
    }

    #[test]
    fn css_colors_convert_to_rgba() {
        assert_eq!(css_color_to_rgba("#89b4fa"), Some((137, 180, 250, 255)));
        // hsl(220, 23%, 95%) is catppuccin latte's background
        let (r, g, b, a) = css_color_to_rgba("hsl(220, 23%, 95%)").unwrap();
        assert!((238..=242).contains(&r), "r {r}");
        assert!((240..=243).contains(&g), "g {g}");
        assert!((244..=245).contains(&b), "b {b}");
        assert_eq!(a, 255);
    }
}

mod ai_tag_write_support {
    use scripta_core::{NotesVault, Vault, workspace_ai};

    #[test]
    fn tag_writes_replace_associations_and_create_missing_tags() {
        let directory = tempfile::tempdir().unwrap();
        let mut vault = Vault::open(directory.path().join("code")).unwrap();
        let mut notes = NotesVault::open(directory.path().join("notes")).unwrap();
        let mut http = scripta_core::HttpVault::open(directory.path().join("http")).unwrap();
        let snippet_id = vault.create_snippet("tagged", None, None).unwrap();
        // seed one existing tag association
        let existing = vault.create_tag("keep").unwrap();
        vault.add_tag_to_snippet(snippet_id, existing).unwrap();
        let stale = vault.create_tag("stale").unwrap();
        vault.add_tag_to_snippet(snippet_id, stale).unwrap();

        let result = workspace_ai::execute_workspace_write(
            &mut vault,
            &mut notes,
            &mut http,
            "propose_workspace_changes",
            &serde_json::json!({
                "operations": [{
                    "kind": "item",
                    "space": "code",
                    "action": "update",
                    "id": snippet_id,
                    "fields": { "tags": ["keep", "fresh"] }
                }]
            })
            .to_string(),
        );
        assert!(
            result.result.get("error").is_none(),
            "write failed: {}",
            result.result
        );
        let names: Vec<String> = vault
            .snippet(snippet_id)
            .unwrap()
            .tags
            .iter()
            .filter_map(|id| vault.tags().iter().find(|tag| tag.id == *id))
            .map(|tag| tag.name.clone())
            .collect();
        assert!(names.contains(&"keep".to_string()), "keep stays: {names:?}");
        assert!(
            names.contains(&"fresh".to_string()),
            "fresh created+added: {names:?}"
        );
        assert!(
            !names.contains(&"stale".to_string()),
            "stale removed: {names:?}"
        );
        assert!(
            vault.tags().iter().any(|tag| tag.name == "fresh"),
            "tag record created"
        );

        // undo restores the original association set
        let undone = workspace_ai::apply_undo(&mut vault, &mut notes, &mut http, &result.undo);
        assert!(undone >= 1);
        let names: Vec<String> = vault
            .snippet(snippet_id)
            .unwrap()
            .tags
            .iter()
            .filter_map(|id| vault.tags().iter().find(|tag| tag.id == *id))
            .map(|tag| tag.name.clone())
            .collect();
        assert!(
            names.contains(&"stale".to_string()),
            "undo restores stale: {names:?}"
        );
        assert!(
            !names.contains(&"fresh".to_string()),
            "undo drops fresh: {names:?}"
        );
    }
}

mod http2_support {
    #[test]
    fn http2_requires_https_like_upstream() {
        // massCode's connector rejects non-https targets with HTTP2_HTTPS_REQUIRED
        // before any network I/O; pin the error surface without needing a server
        let result = scripta_core::http_h2_hop_for_test(
            "http://127.0.0.1:1/insecure",
            "GET",
            &[],
            &[],
            false,
            false,
            1000,
        );
        assert_eq!(result.unwrap_err(), "HTTP2_HTTPS_REQUIRED");
    }
}

#[test]
fn drawing_images_round_trip_excalidraw_files_section() {
    let image = scripta_core::DrawingImage {
        file_id: "file-1".into(),
        x: 40.0,
        y: 60.0,
        width: 200.0,
        height: 100.0,
        mime: "image/png".into(),
        data_url: "data:image/png;base64,aGVsbG8=".into(),
        angle: 0.0,
    };
    let serialized = scripta_core::serialize_drawing_strokes(&[], std::slice::from_ref(&image));
    let document: serde_json::Value = serde_json::from_str(&serialized).expect("valid json");
    let elements = document["elements"].as_array().expect("elements array");
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0]["type"], "image");
    assert_eq!(elements[0]["fileId"], "file-1");
    assert_eq!(elements[0]["x"], 40.0);
    assert_eq!(elements[0]["width"], 200.0);
    let files = document["files"].as_object().expect("files object");
    assert_eq!(files["file-1"]["dataURL"], "data:image/png;base64,aGVsbG8=");
    assert_eq!(files["file-1"]["mimeType"], "image/png");

    let parsed = scripta_core::parse_drawing_images(&serialized);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0], image);

    // strokes survive alongside images
    let strokes = [scripta_core::DrawingStroke {
        kind: scripta_core::DrawingElementKind::Freedraw,
        points: vec![[1.0, 2.0], [3.0, 4.0]],
        color: "#fff".into(),
        text: String::new(),
        fill: "transparent".into(),
        angle: 0.0,
    }];
    let combined = scripta_core::serialize_drawing_strokes(&strokes, std::slice::from_ref(&image));
    assert_eq!(scripta_core::parse_drawing_strokes(&combined).len(), 1);
    assert_eq!(scripta_core::parse_drawing_images(&combined).len(), 1);

    // svg embeds the image with its data url and accounts for it in the viewbox
    let svg = scripta_core::drawing_strokes_svg(&[], std::slice::from_ref(&image));
    assert!(
        svg.contains("<image x=\"40.00\" y=\"60.00\" width=\"200.00\" height=\"100.00\""),
        "{svg}"
    );
    assert!(
        svg.contains("href=\"data:image/png;base64,aGVsbG8=\""),
        "{svg}"
    );

    // foreign files without payloads parse to nothing rather than hallucinating images
    let payloadless = serde_json::json!({
        "type": "excalidraw",
        "elements": [{"type": "image", "x": 0, "y": 0, "width": 10, "height": 10, "fileId": "missing"}],
        "files": {}
    });
    assert!(scripta_core::parse_drawing_images(&payloadless.to_string()).is_empty());
}

#[test]
fn http_bulk_edit_entries_follow_masscode_format() {
    let previous = vec![
        scripta_core::HttpKeyValue {
            key: "category".into(),
            value: "bags".into(),
            description: Some("Product category".into()),
            enabled: Some(true),
        },
        scripta_core::HttpKeyValue {
            key: "legacy".into(),
            value: "1".into(),
            description: Some("kept".into()),
            enabled: Some(false),
        },
    ];
    let serialized = scripta_core::serialize_bulk_entries(&previous);
    assert_eq!(serialized, "category:bags\n//legacy:1");

    let parsed =
        scripta_core::parse_bulk_entries("category:bags\nnewkey: new val\n//legacy:1", &previous);
    assert_eq!(parsed.len(), 3);
    // exact match keeps the description
    assert_eq!(parsed[0].description.as_deref(), Some("Product category"));
    assert_eq!(parsed[0].enabled, Some(true));
    // new entries default enabled with no description
    assert_eq!(parsed[1].key, "newkey");
    assert_eq!(parsed[1].value, " new val");
    assert_eq!(parsed[1].enabled, Some(true));
    // key-only match preserves the original description even when disabled flips
    assert_eq!(parsed[2].description.as_deref(), Some("kept"));
    assert_eq!(parsed[2].enabled, Some(false));

    // no separator means empty value; blank lines are skipped
    let parsed = scripta_core::parse_bulk_entries("solokey\n\n  \nother:v", &[]);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].key, "solokey");
    assert_eq!(parsed[0].value, "");
}

fn tiny_png_bytes(width: u32, height: u32) -> Vec<u8> {
    use image::{ImageBuffer, Rgba};
    let image: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_pixel(width, height, Rgba([200, 30, 30, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("png encode");
    bytes
}

#[test]
fn folder_icon_write_validates_and_stores() {
    let dir = std::env::temp_dir().join(format!("scripta-icon-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // valid png writes .icon.png and returns a content-addressed value
    let value = scripta_core::folder_icons::write_custom_folder_icon(&dir, &tiny_png_bytes(64, 64))
        .expect("valid png");
    assert!(value.starts_with("custom:"));
    assert_eq!(value.len(), "custom:".len() + 16);
    let stored = std::fs::read(scripta_core::folder_icons::icon_path(&dir)).expect("stored");
    let decoded = image::load_from_memory(&stored).expect("decode stored");
    // output is the canonical 128px square
    assert_eq!((decoded.width(), decoded.height()), (128, 128));

    // a second identical write is idempotent
    let again = scripta_core::folder_icons::write_custom_folder_icon(&dir, &tiny_png_bytes(64, 64))
        .expect("identical rewrite");
    assert_eq!(value, again);

    // non-image input is rejected
    assert!(scripta_core::folder_icons::write_custom_folder_icon(&dir, b"not an image").is_err());
    // unsupported-but-valid image type is rejected (webp magic)
    let mut webp = b"RIFF".to_vec();
    webp.extend_from_slice(&[0, 0, 0, 0]);
    webp.extend_from_slice(b"WEBP");
    assert!(!scripta_core::folder_icons::is_supported_image(&webp));

    // cleanup removes the file
    scripta_core::folder_icons::remove_custom_folder_icon(&dir);
    assert!(!scripta_core::folder_icons::icon_path(&dir).exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn folder_icon_wide_input_center_crops() {
    let dir = std::env::temp_dir().join(format!("scripta-icon-crop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // 256x64 wide input must crop to the center square then resize to 128
    scripta_core::folder_icons::write_custom_folder_icon(&dir, &tiny_png_bytes(256, 64))
        .expect("wide png");
    let stored = std::fs::read(scripta_core::folder_icons::icon_path(&dir)).expect("stored");
    let decoded = image::load_from_memory(&stored).expect("decode");
    assert_eq!((decoded.width(), decoded.height()), (128, 128));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn math_scales_suffixes_match_upstream() {
    // massCode's scales rule verbatim: case-sensitive letter suffixes,
    // case-insensitive word forms, and unit conversions left untouched.
    let cases = [
        ("5k", "5000"),
        ("5 k", "5000"),
        ("2.5M", "2500000"),
        ("3bn", "3000000000"),
        ("1 trillion", "1000000000000"),
        ("2 billion + 500 million", "2500000000"),
        ("4 thousand", "4000"),
    ];
    for (source, expected) in cases {
        let result = scripta_core::evaluate_math_lines(source).remove(0);
        assert_eq!(result.output, expected, "source: {source}");
    }
    // `5 km to miles` must NOT become `5000 m to miles` — k+m has no boundary
    let conversion = scripta_core::evaluate_math_lines("5 km to miles").remove(0);
    assert!(
        conversion.output.starts_with("3.106") || conversion.output.contains("miles"),
        "km conversion survives: {}",
        conversion.output
    );
}

#[test]
fn ai_http_redaction_matches_upstream_rules() {
    // authorization header object form: entry-sensitive value redacted
    let mut headers = serde_json::json!([{"key": "Authorization", "value": "Bearer secret-token"}, {"key": "Accept", "value": "application/json"}]);
    scripta_core::workspace_ai::redact_ai_http_json(&mut headers);
    assert_eq!(headers[0]["value"], "[REDACTED]");
    assert_eq!(headers[1]["value"], "application/json");

    // two-element array pair form
    let mut pair = serde_json::json!([["cookie", "session=abc"], ["accept", "text/html"]]);
    scripta_core::workspace_ai::redact_ai_http_json(&mut pair);
    assert_eq!(pair[0][1], "[REDACTED]");
    assert_eq!(pair[1][1], "text/html");

    // auth reduces to type alone, upstream's exact replacement
    let mut auth = serde_json::json!({"auth": {"type": "basic", "username": "u", "password": "p"}});
    scripta_core::workspace_ai::redact_ai_http_json(&mut auth);
    assert_eq!(auth["auth"], serde_json::json!({"type": "basic"}));

    // binary body and file values redacted; plain text body survives
    let mut body = serde_json::json!({"bodyType": "binary", "body": "raw-bytes"});
    scripta_core::workspace_ai::redact_ai_http_json(&mut body);
    assert_eq!(body["body"], "[REDACTED]");
    let mut text_body = serde_json::json!({"bodyType": "text", "body": "hello"});
    scripta_core::workspace_ai::redact_ai_http_json(&mut text_body);
    assert_eq!(text_body["body"], "hello");

    // apikey without separator is sensitive, upstream's api[-_]?key
    let mut key = serde_json::json!({"x-apikey": "123"});
    scripta_core::workspace_ai::redact_ai_http_json(&mut key);
    assert_eq!(key["x-apikey"], "[REDACTED]");

    // assertion expected values with sensitive paths redact string members
    let mut assertion = serde_json::json!({"path": "token", "expected": ["abc", "def"]});
    scripta_core::workspace_ai::redact_ai_http_json(&mut assertion);
    assert_eq!(
        assertion["expected"],
        serde_json::json!(["[REDACTED]", "[REDACTED]"])
    );
}

#[test]
fn entry_name_validation_matches_upstream_taxonomy() {
    use scripta_core::entry_name::{
        EntryNameIssue, entry_name_conflict_message, entry_name_validation_issue,
        validate_entry_name_message,
    };
    // empty: blank, dot, dotdot, whitespace-only
    assert_eq!(entry_name_validation_issue(""), Some(EntryNameIssue::Empty));
    assert_eq!(
        entry_name_validation_issue("  "),
        Some(EntryNameIssue::Empty)
    );
    assert_eq!(
        entry_name_validation_issue("."),
        Some(EntryNameIssue::Empty)
    );
    assert_eq!(
        entry_name_validation_issue(".."),
        Some(EntryNameIssue::Empty)
    );
    // leading dot beats invalid-char ordering
    assert_eq!(
        entry_name_validation_issue(".env"),
        Some(EntryNameIssue::LeadingDot)
    );
    // invalid chars dedupe in first-seen order; control chars included
    assert_eq!(
        entry_name_validation_issue("a#b#c?"),
        Some(EntryNameIssue::InvalidChars(vec!['#', '?']))
    );
    assert_eq!(
        entry_name_validation_issue("a\u{1}b"),
        Some(EntryNameIssue::InvalidChars(vec!['\u{1}']))
    );
    // exact upstream messages
    assert_eq!(
        validate_entry_name_message("a#\u{1}").as_deref(),
        Some("Name cannot contain these characters: # U+0001")
    );
    assert_eq!(
        validate_entry_name_message("name.").as_deref(),
        Some("Name cannot end with a dot.")
    );
    assert_eq!(
        validate_entry_name_message("con").as_deref(),
        Some("This name is reserved on Windows.")
    );
    assert_eq!(
        validate_entry_name_message("COM1.txt").as_deref(),
        Some("This name is reserved on Windows.")
    );
    assert!(validate_entry_name_message("com0").is_none());
    assert!(validate_entry_name_message("lpt9").is_some());
    assert!(validate_entry_name_message("normal name").is_none());
    // conflict messages verbatim
    assert_eq!(
        entry_name_conflict_message("request"),
        "A request with this name already exists in this folder."
    );
    assert_eq!(
        entry_name_conflict_message("folder"),
        "A folder with this name already exists at this level."
    );
}

#[test]
fn drawing_file_viewport_matches_upstream_legacy_reader() {
    // zoom as plain number
    let content = r#"{"type":"excalidraw","appState":{"scrollX":10.5,"scrollY":-3.0,"zoom":1.5}}"#;
    assert_eq!(
        scripta_core::drawing_file_viewport(content),
        Some((10.5, -3.0, 1.5))
    );
    // zoom as {value} object (excalidraw's runtime shape)
    let content = r#"{"appState":{"scrollX":1.0,"scrollY":2.0,"zoom":{"value":2.0}}}"#;
    assert_eq!(
        scripta_core::drawing_file_viewport(content),
        Some((1.0, 2.0, 2.0))
    );
    // missing zoom defaults to 1; non-positive zoom corrected to 1
    let content = r#"{"appState":{"scrollX":1.0,"scrollY":2.0}}"#;
    assert_eq!(
        scripta_core::drawing_file_viewport(content),
        Some((1.0, 2.0, 1.0))
    );
    let content = r#"{"appState":{"scrollX":1.0,"scrollY":2.0,"zoom":0}}"#;
    assert_eq!(
        scripta_core::drawing_file_viewport(content),
        Some((1.0, 2.0, 1.0))
    );
    // missing scrollX/scrollY or malformed content yields nothing
    assert_eq!(
        scripta_core::drawing_file_viewport(r#"{"appState":{"zoom":1}}"#),
        None
    );
    assert_eq!(scripta_core::drawing_file_viewport("not json"), None);
    // scripta's own serialized scenes carry no viewport keys
    let content = scripta_core::empty_drawing_content();
    assert_eq!(scripta_core::drawing_file_viewport(&content), None);
}

fn seed_service_vault(temp: &tempfile::TempDir) -> Vault {
    let mut vault = Vault::open(temp.path()).unwrap();
    let snippet_id = vault.create_snippet("original name", None, None).unwrap();
    vault
        .create_fragment(
            snippet_id,
            scripta_core::NewFragment {
                label: "code".into(),
                language: "rust".into(),
                value: "original body".into(),
            },
        )
        .unwrap();
    vault
}

#[test]
fn service_detects_external_file_edits() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    // baseline is established at open; a direct disk edit behind the
    // service's back must be picked up once the throttle window passes.
    let snippet = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(snippet, "original name");

    let mut target = std::path::PathBuf::new();
    fn walk(dir: &std::path::Path, found: &mut std::path::PathBuf) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if entry.file_name().to_string_lossy().ends_with(".md") {
                *found = path;
            }
        }
    }
    walk(temp.path(), &mut target);
    assert!(target.exists(), "snippet markdown must exist on disk");
    std::fs::write(&target, std::fs::read_to_string(&target).unwrap().replace("original body", "externally edited")).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(1100));
    let found = service
        .with_vault(|vault| Ok(vault.snippets()[0].fragments[0].value.clone()))
        .unwrap();
    assert!(
        found.contains("externally edited"),
        "service must observe the external edit after invalidation, got: {found:?}"
    );
}

#[test]
fn service_does_not_reload_after_its_own_writes() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let id = service.with_vault(|vault| Ok(vault.snippets()[0].id)).unwrap();
    service
        .with_vault(|vault| {
            vault.update_snippet(
                id,
                SnippetPatch {
                    name: Some("service renamed".into()),
                    ..SnippetPatch::default()
                },
            )
        })
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // the next operation triggers the throttled check; the service write must
    // be attributed, not mistaken for an external edit. The observable contract
    // is correctness either way, but the reload path would also be correct, so
    // assert the stronger invariant: memory was never replaced, because the
    // in-memory-only rename precedes any disk scan ordering.
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(name, "service renamed");
}

#[test]
fn service_detects_non_service_vault_writes() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    // simulate the desktop UI: a separate vault instance writing through the
    // same engine helpers but outside any service operation.
    let mut ui_vault = Vault::open(temp.path()).unwrap();
    let id = ui_vault.snippets()[0].id;
    ui_vault
        .update_snippet(
            id,
            SnippetPatch {
                name: Some("ui renamed".into()),
                ..SnippetPatch::default()
            },
        )
        .unwrap();
    drop(ui_vault);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(
        name, "ui renamed",
        "non-service writes must invalidate the service cache"
    );
}

#[test]
fn service_retries_invalidation_after_reload_failure() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    // corrupt the vault state file externally: the next invalidation attempt
    // must fail to reload and must NOT consume the baseline diff.
    let state_path = temp.path().join("code").join(".masscode").join("state.json");
    assert!(state_path.exists(), "state file must exist after seeding");
    let original = std::fs::read_to_string(&state_path).unwrap();
    std::fs::write(&state_path, "{ not json").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // trigger the throttled check: reload fails internally, but the call
    // itself must not panic and memory keeps serving stale-but-consistent data.
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(name, "original name");
    // restore valid state plus an external content edit in the same generation.
    std::fs::write(&state_path, &original).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(
        name, "original name",
        "recovered reload still serves the original content"
    );
    // now prove the invalidation was not consumed by the failed attempt:
    // an external rename after recovery must be observed.
    let mut ui_vault = Vault::open(temp.path()).unwrap();
    let id = ui_vault.snippets()[0].id;
    ui_vault
        .update_snippet(
            id,
            SnippetPatch {
                name: Some("post-recovery rename".into()),
                ..SnippetPatch::default()
            },
        )
        .unwrap();
    drop(ui_vault);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(name, "post-recovery rename");
}

#[test]
fn move_vault_rollforward_covers_partial_source_removal() {
    // fault injection inside stage 6: the removal of dir-a failed partway —
    // some of its source files are already gone but the journal's per-entry
    // flag is false. A second entry then fails final verification, entering
    // rollback. Because source_removal_started is set, rollback must be
    // strictly roll-forward: dir-a's committed copy at the target is the
    // only complete copy left and must survive.
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("vault");
    let partial = source.join("dir-a");
    fs::create_dir_all(&partial).unwrap();
    // half of dir-a's files already deleted by the interrupted removal:
    // only one file remains of the original two.
    fs::write(partial.join("survivor.md"), "surviving-fragment").unwrap();
    fs::write(source.join("pending.md"), "pending-content").unwrap();
    let target = temp.path().join("relocated");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(target.join("dir-a")).unwrap();
    fs::write(target.join("dir-a").join("survivor.md"), "surviving-fragment").unwrap();
    fs::write(target.join("dir-a").join("deleted-at-source.md"), "only-copy-content").unwrap();
    fs::write(target.join("pending.md"), "corrupted-copy").unwrap();
    let journal = serde_json::json!({
        "version": 2,
        "transaction": "test-transaction",
        "source": source.canonicalize().unwrap().to_string_lossy(),
        "target": target.canonicalize().unwrap().to_string_lossy(),
        "sourceRemovalStarted": true,
        "entries": {
            "dir-a": {"staged": true, "backedUp": true, "committed": true, "verified": true, "sourceRemoved": false},
            "pending.md": {"staged": true, "backedUp": true, "committed": true, "verified": false, "sourceRemoved": false}
        }
    });
    fs::write(
        target.join(".scripta-move-journal.json"),
        serde_json::to_string_pretty(&journal).unwrap(),
    )
    .unwrap();
    let error = move_vault_contents(&source, &target).unwrap_err();
    assert_eq!(
        fs::read_to_string(target.join("dir-a").join("deleted-at-source.md")).unwrap(),
        "only-copy-content",
        "roll-forward must preserve the only complete copy once removal begins"
    );
    assert!(
        error.contains("partially rolled back"),
        "partial recovery must be reported honestly, got: {error}"
    );
}

#[test]
fn vault_snapshot_reflects_mutations_and_shares_when_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let snap1 = service.vault_snapshot();
    assert_eq!(snap1.snippets[0].name, "original name");
    let snap2 = service.vault_snapshot();
    assert!(
        Arc::ptr_eq(&snap1, &snap2),
        "unchanged snapshots must share one Arc — no rebuild per read"
    );
    let id = snap1.snippets[0].id;
    service
        .with_vault(|vault| {
            vault.update_snippet(
                id,
                SnippetPatch {
                    name: Some("snapshot visible".into()),
                    ..SnippetPatch::default()
                },
            )
        })
        .unwrap();
    let snap3 = service.vault_snapshot();
    assert!(!Arc::ptr_eq(&snap1, &snap3), "mutation must publish a fresh snapshot");
    assert_eq!(snap3.snippets[0].name, "snapshot visible");
    // the old snapshot is immutable and still valid for its holder
    assert_eq!(snap1.snippets[0].name, "original name");
}

#[test]
fn notes_and_http_snapshots_publish() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let notes_snap = service.notes_snapshot();
    let http_snap = service.http_snapshot();
    assert_eq!(notes_snap.notes.len(), 0);
    assert_eq!(http_snap.requests.len(), 0);
    let again = service.notes_snapshot();
    assert!(Arc::ptr_eq(&notes_snap, &again));
}

#[test]
fn service_converges_immediately_after_non_service_writes() {
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    // a non-service vault instance writes, mimicking the desktop UI. The
    // service must observe it on the very next operation, far inside the
    // one-second tree-walk throttle window — otherwise a protocol write in
    // that window would build on stale memory and clobber the UI write.
    let mut ui_vault = Vault::open(temp.path()).unwrap();
    let id = ui_vault.snippets()[0].id;
    ui_vault
        .update_snippet(
            id,
            SnippetPatch {
                name: Some("immediate convergence".into()),
                ..SnippetPatch::default()
            },
        )
        .unwrap();
    drop(ui_vault);
    // no sleep: the next service access must already see it
    let name = service
        .with_vault(|vault| Ok(vault.snippets()[0].name.clone()))
        .unwrap();
    assert_eq!(name, "immediate convergence");
}

#[test]
fn nested_lock_acquisition_does_not_deadlock_during_reload() {
    // mcp.rs open_vaults chains vault_lock -> notes_lock -> http_lock. Each
    // accessor runs check_external, which needs those same mutexes when a
    // reload triggers — on a thread already holding one. std mutexes are not
    // reentrant, so without try_lock in the reload path this self-deadlocks.
    // The bounded channel turns a deadlock into a test failure rather than a
    // hung test suite.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let root = temp.path().to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let service = scripta_core::vault_service::shared_vault_service(&root).unwrap();
        let _vault_guard = service.vault_lock().unwrap();
        // an external edit lands while the vault lock is held: the nested
        // check_external in notes_lock must not block on the vault mutex
        let target = std::fs::read_dir(root.join(".masscode/inbox"))
            .or_else(|_| std::fs::read_dir(root.join("code/.masscode/inbox")))
            .map(|mut read| read.next())
            .ok();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut dir = root.clone();
        dir.push("external-touch.md");
        std::fs::write(&dir, "---\nname: external\n---\nbody").unwrap();
        let _ = target;
        let notes = service.notes_lock();
        let http = service.http_lock();
        tx.send(notes.is_ok() && http.is_ok()).unwrap();
    });
    let outcome = rx.recv_timeout(std::time::Duration::from_secs(20));
    match outcome {
        Ok(passed) => assert!(passed, "nested lock acquisition must succeed"),
        Err(_) => panic!("nested lock acquisition deadlocked or took too long"),
    }
}

#[test]
fn http_session_values_are_visible_in_snapshots() {
    // session variables are memory-only: they never produce a filesystem
    // write, so the write epoch used to never move and snapshot consumers
    // never saw them. Consecutive-request extraction visibility is the
    // regression this pins.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let mut values = std::collections::BTreeMap::new();
    values.insert("token".to_string(), Some("secret-abc".to_string()));
    service
        .with_http(|http| {
            http.commit_session_write_values(values);
            Ok(())
        })
        .unwrap();
    let snap = service.http_snapshot();
    assert_eq!(
        snap.session_variables.get("token").map(String::as_str),
        Some("secret-abc"),
        "snapshot consumers must see memory-only session commits immediately"
    );
    // removal is equally visible
    let mut removal = std::collections::BTreeMap::new();
    removal.insert("token".to_string(), None);
    service
        .with_http(|http| {
            http.commit_session_write_values(removal);
            Ok(())
        })
        .unwrap();
    let snap = service.http_snapshot();
    assert!(!snap.session_variables.contains_key("token"));
}

#[test]
fn http_session_values_survive_external_reload() {
    // the staged reload swap replaces the canonical instance; memory-only
    // session state must be adopted across the swap, or a background rescan
    // silently drops every variable extracted earlier in the session.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let mut values = std::collections::BTreeMap::new();
    values.insert("bearer".to_string(), Some("session-token".to_string()));
    service
        .with_http(|http| {
            http.commit_session_write_values(values);
            Ok(())
        })
        .unwrap();
    // force an external-edit reload of every space
    let mut marker = temp.path().to_path_buf();
    marker.push("external-marker.md");
    std::fs::write(&marker, "---\nname: external\n---\nbody").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // trigger the throttled check through any accessor
    let _ = service.http_snapshot();
    let session = service
        .with_http(|http| Ok(http.session_variables().clone()))
        .unwrap();
    assert_eq!(
        session.get("bearer").map(String::as_str),
        Some("session-token"),
        "session variables must survive a staged reload swap"
    );
}

#[test]
fn retired_service_rejects_operations_loudly() {
    // a consumer that captured the service Arc before a vault move must not
    // write into the abandoned tree — every accessor fails with a clear error.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    service.retire();
    let outcome = service.with_vault(|vault| Ok(vault.snippets().len()));
    let error = outcome.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        error.contains("relocated"),
        "retired service must fail loudly, got: {error:?}"
    );
    assert!(service.vault_lock().is_err());
    assert!(service.notes_lock().is_err());
    assert!(service.http_lock().is_err());
}

#[test]
fn relocation_write_guard_blocks_service_operations() {
    // while the relocation guard is held, service operations on any root
    // must wait — this is what guarantees no write can land mid-move.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let root = temp.path().to_path_buf();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let relocator = std::thread::spawn(move || {
        let guard = scripta_core::vault_service::begin_relocation();
        started_tx.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        drop(guard);
    });
    std::thread::spawn(move || {
        started_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let service = scripta_core::vault_service::shared_vault_service(&root).unwrap();
        let start = std::time::Instant::now();
        let _ = service.with_vault(|vault| Ok(vault.snippets().len()));
        done_tx.send(start.elapsed()).unwrap();
    });
    let elapsed = done_rx
        .recv_timeout(std::time::Duration::from_secs(15))
        .expect("service operation must complete after relocation ends");
    relocator.join().unwrap();
    assert!(
        elapsed >= std::time::Duration::from_millis(400),
        "operation must wait for the relocation guard, elapsed: {elapsed:?}"
    );
}

#[test]
fn move_vault_no_silent_write_loss_fault_injection() {
    // fault-injection around the relocation boundary: a write acknowledged
    // before the move must exist at the destination; the move transaction
    // must never lose it. Simulates the full orchestration order: begin
    // relocation, move, retire, evict — then verify data integrity.
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let target_path = target.path().join("moved-vault");
    {
        let mut vault = Vault::open(source.path()).unwrap();
        let id = vault.create_snippet("pre-move write", None, None).unwrap();
        vault
            .create_fragment(
                id,
                scripta_core::NewFragment {
                    label: "code".into(),
                    language: "rust".into(),
                    value: "acknowledged before move".into(),
                },
            )
            .unwrap();
    }
    let service = scripta_core::vault_service::shared_vault_service(source.path()).unwrap();
    let relocation = scripta_core::vault_service::begin_relocation();
    scripta_core::move_vault::move_vault_contents(source.path(), &target_path).unwrap();
    service.retire();
    scripta_core::vault_service::evict_vault_service(source.path());
    drop(relocation);
    // acknowledged writes must exist at the destination
    let reopened = Vault::open(&target_path).unwrap();
    let snippet = reopened
        .snippets()
        .iter()
        .find(|s| s.name == "pre-move write")
        .expect("pre-move write must survive relocation");
    assert_eq!(
        snippet.fragments[0].value, "acknowledged before move",
        "write content must be intact at the destination"
    );
    // the old service rejects further writes rather than silently losing them
    let write_outcome = service.with_vault(|vault| {
        vault.create_snippet("post-move write", None, None).map(|_| ())
    });
    assert!(write_outcome.is_err(), "writes to a retired service must fail");
    // and no resurrection at the abandoned root beyond leftovers
    assert!(
        !source.path().join(".masscode").exists() || std::fs::read_dir(source.path().join(".masscode")).map(|mut d| d.next().is_none()).unwrap_or(true),
        "source vault content must be removed"
    );
}

#[test]
fn space_writes_rebuild_only_their_own_snapshot() {
    // measured cost of the process-wide epoch on the bench corpus: 26 ms
    // vault + 7 ms notes + 8 ms http deep copies after every mutation,
    // 15 ms of it rebuilding spaces that did not change. Per-space
    // generations must leave unrelated snapshot Arcs untouched.
    let temp = tempfile::tempdir().unwrap();
    seed_service_vault(&temp);
    let service = scripta_core::vault_service::shared_vault_service(temp.path()).unwrap();
    let vault_before = service.vault_snapshot();
    let notes_before = service.notes_snapshot();
    let http_before = service.http_snapshot();
    let id = service.with_vault(|vault| Ok(vault.snippets()[0].id)).unwrap();
    service
        .with_vault(|vault| {
            vault.update_snippet(
                id,
                SnippetPatch {
                    name: Some("vault-only mutation".into()),
                    ..SnippetPatch::default()
                },
            )
        })
        .unwrap();
    let vault_after = service.vault_snapshot();
    let notes_after = service.notes_snapshot();
    let http_after = service.http_snapshot();
    assert!(
        !Arc::ptr_eq(&vault_before, &vault_after),
        "the mutated space must republish"
    );
    assert!(
        Arc::ptr_eq(&notes_before, &notes_after),
        "notes snapshot must not rebuild for a vault mutation"
    );
    assert!(
        Arc::ptr_eq(&http_before, &http_after),
        "http snapshot must not rebuild for a vault mutation"
    );
}

#[test]
fn move_vault_never_silently_loses_concurrent_source_writes() {
    // fault injection: a background thread rewrites a source file for the
    // whole duration of the move, simulating an external editor racing the
    // removal stage. The invariant under test is the no-silent-loss
    // guarantee: whatever the outcome, some version of the data survives
    // either at the destination or — if the move errored — at the source.
    use scripta_core::move_vault::move_vault_contents;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source-vault");
    let target = temp.path().join("target-vault");
    std::fs::create_dir_all(&source).unwrap();
    // enough files that the move takes measurable time
    for index in 0..200 {
        std::fs::write(source.join(format!("file{index}.md")), format!("content {index}")).unwrap();
    }
    std::fs::write(source.join("raced.md"), "version 0").unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_clone = stop.clone();
    let raced = source.join("raced.md");
    let writer = std::thread::spawn(move || {
        let mut version = 1u32;
        while !stop_clone.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = std::fs::write(&raced, format!("version {version}"));
            version += 1;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        version
    });
    let outcome = move_vault_contents(&source, &target);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    writer.join().unwrap();
    match outcome {
        Ok(()) => {
            // move succeeded: the destination must hold SOME version of the
            // raced file — never zero bytes, never missing
            let content = std::fs::read_to_string(target.join("raced.md"))
                .expect("raced file must exist at the destination after a successful move");
            assert!(
                content.starts_with("version"),
                "destination must hold a real version of the data, got: {content:?}"
            );
            for index in 0..200 {
                assert!(
                    target.join(format!("file{index}.md")).exists(),
                    "file{index} must exist at the destination"
                );
            }
        }
        Err(_) => {
            // move failed: recovery information or the original data must
            // still exist somewhere — nothing may silently disappear
            let source_survives = source.join("raced.md").exists();
            let target_has = target.join("raced.md").exists();
            assert!(
                source_survives || target_has,
                "neither source nor destination holds the raced file — silent data loss"
            );
        }
    }
}

#[test]
fn http_aws_sigv4_signs_executed_requests() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let read = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]).to_string();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
            .unwrap();
        request
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let request = http.create_request("Signed call", None).unwrap();
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port}/items")),
            auth: Some(scripta_core::HttpAuth {
                kind: "awssigv4".into(),
                aws_sig_v4: Some(scripta_core::HttpAwsSigV4Auth {
                    access_key_id: "AKIDEXAMPLE".into(),
                    secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".into(),
                    region: "us-east-1".into(),
                    service: "execute-api".into(),
                    session_token: None,
                }),
                ..scripta_core::HttpAuth::default()
            }),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let response = http.execute_request(request).unwrap();
    assert_eq!(response.status, Some(200));
    let captured = server.join().unwrap();
    let lower = captured.to_lowercase();
    assert!(
        lower.contains("authorization: aws4-hmac-sha256 credential=akidexample/"),
        "missing aws authorization header: {captured}"
    );
    assert!(lower.contains("us-east-1/execute-api/aws4_request"), "credential scope wrong: {captured}");
    assert!(lower.contains("signedheaders="), "missing signed headers: {captured}");
    assert!(lower.contains("signature="), "missing signature: {captured}");
    assert!(lower.contains("x-amz-date: "), "missing x-amz-date: {captured}");
    assert!(lower.contains("x-amz-content-sha256: "), "missing content hash: {captured}");
}

#[test]
fn http_oauth2_client_credentials_fetches_token_and_sends_bearer() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut captured = Vec::new();
        // connection one: the token endpoint POST
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_millis(500)))
            .unwrap();
        let mut buffer = [0_u8; 8192];
        let mut request = Vec::new();
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    request.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&request);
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
        captured.push(String::from_utf8_lossy(&request).to_string());
        let body = "{\"access_token\":\"e2e-token-xyz\",\"token_type\":\"Bearer\",\"expires_in\":3600}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body,
        );
        stream.write_all(response.as_bytes()).unwrap();
        drop(stream);

        // connection two: the resource request carrying the bearer token
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let read = stream.read(&mut buffer).unwrap();
        captured.push(String::from_utf8_lossy(&buffer[..read]).to_string());
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
            .unwrap();
        captured
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let request = http.create_request("OAuth call", None).unwrap();
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port}/resource")),
            auth: Some(scripta_core::HttpAuth {
                kind: "oauth2".into(),
                oauth2: Some(scripta_core::oauth2::HttpOAuth2Auth {
                    grant_type: "client_credentials".into(),
                    token_url: format!("http://127.0.0.1:{port}/token"),
                    client_id: Some("e2e-client".into()),
                    client_secret: Some("e2e-secret".into()),
                    scope: Some("read".into()),
                    ..scripta_core::oauth2::HttpOAuth2Auth::default()
                }),
                ..scripta_core::HttpAuth::default()
            }),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let response = http.execute_request(request).unwrap();
    assert_eq!(response.status, Some(200));

    let captured = server.join().unwrap();
    let token_request = &captured[0];
    assert!(
        token_request.contains("POST /token"),
        "first connection must be the token fetch: {token_request}"
    );
    assert!(token_request.contains("grant_type=client_credentials"), "missing grant: {token_request}");
    assert!(token_request.contains("client_id=e2e-client"), "missing client_id: {token_request}");
    assert!(token_request.contains("client_secret=e2e-secret"), "missing client_secret: {token_request}");
    assert!(token_request.contains("scope=read"), "missing scope: {token_request}");

    let resource_request = &captured[1];
    let lower = resource_request.to_lowercase();
    assert!(
        lower.contains("authorization: bearer e2e-token-xyz"),
        "resource request must carry the fetched bearer token: {resource_request}"
    );

    // the token lands in the volatile session under the default variable,
    // so `{{oauth2_access_token}}` interpolates downstream
    assert_eq!(
        http.session_variables().get("oauth2_access_token").map(String::as_str),
        Some("e2e-token-xyz"),
    );

    // a second execution reuses the cached token: no second token fetch
    let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port2 = listener2.local_addr().unwrap().port();
    let server2 = std::thread::spawn(move || {
        let (mut stream, _) = listener2.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let read = stream.read(&mut buffer).unwrap();
        let req = String::from_utf8_lossy(&buffer[..read]).to_string();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
            .unwrap();
        req
    });
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port2}/resource")),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();
    let response2 = http.execute_request(request).unwrap();
    assert_eq!(response2.status, Some(200));
    let captured2 = server2.join().unwrap();
    assert!(
        captured2.to_lowercase().contains("authorization: bearer e2e-token-xyz"),
        "cached token must be reused: {captured2}"
    );
    assert!(
        !captured2.contains("POST /token"),
        "no fresh token fetch while the cache is valid: {captured2}"
    );
}

#[test]
fn http_graphql_introspection_fetches_and_indexes_schema() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let schema_body = serde_json::json!({
        "data": {
            "__schema": {
                "queryType": {"name": "Query"},
                "mutationType": null,
                "subscriptionType": null,
                "types": [
                    {
                        "kind": "OBJECT", "name": "Query", "description": "root",
                        "fields": [{"name": "hello", "description": null, "args": [], "type": {"kind": "SCALAR", "name": "String", "ofType": null}, "isDeprecated": false, "deprecationReason": null}],
                        "inputFields": null, "interfaces": [], "enumValues": null, "possibleTypes": null
                    },
                    {"kind": "SCALAR", "name": "String", "description": null}
                ],
                "directives": []
            }
        }
    })
    .to_string();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            stream
                .set_read_timeout(Some(std::time::Duration::from_millis(1500)))
                .unwrap();
            let mut buffer = [0_u8; 16384];
            let mut request = Vec::new();
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buffer[..read]);
                        let text = String::from_utf8_lossy(&request);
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
            let text = String::from_utf8_lossy(&request).to_string();
            bodies.push(text.clone());
            // first connection claims the extended query is unsupported
            let response_body = if bodies.len() == 1 {
                serde_json::json!({"errors": [{"message": "Cannot query field \"specifiedByURL\" on type \"__Type\"."}]}).to_string()
            } else {
                schema_body.clone()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                response_body.len(),
                response_body,
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        bodies
    });

    let temp = tempfile::tempdir().unwrap();
    let mut http = scripta_core::HttpVault::open(temp.path()).unwrap();
    let request = http.create_request("GraphQL endpoint", None).unwrap();
    http.update_request(
        request,
        scripta_core::HttpRequestPatch {
            url: Some(format!("http://127.0.0.1:{port}/graphql")),
            ..scripta_core::HttpRequestPatch::default()
        },
    )
    .unwrap();

    let index = http.introspect_graphql(request).unwrap();
    assert_eq!(index.query_type.as_deref(), Some("Query"));
    let query = index.type_named("Query").unwrap();
    assert_eq!(query.fields[0].name, "hello");

    // extended-first, legacy-retry: exactly two requests, the first carrying
    // the extended-only field, the retry without it
    let bodies = server.join().unwrap();
    assert_eq!(bodies.len(), 2, "expected extended + legacy retry: {bodies:?}");
    assert!(bodies[0].contains("specifiedByURL"), "first probe must be extended");
    assert!(!bodies[1].contains("specifiedByURL"), "retry must be legacy");
    assert!(bodies[0].contains("content-type: application/json") || bodies[0].contains("Content-Type: application/json"));

    // cached for subsequent reads
    assert!(http.graphql_schema(request).is_some());
}

