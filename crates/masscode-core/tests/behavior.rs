//! massCode-compatible local-first vault domain and storage engine.

use std::fs;

use masscode_core::{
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
            masscode_core::NewFragment {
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
            masscode_core::NewFragment {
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
        [] as [masscode_core::Snippet; 0]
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
            masscode_core::NewFragment {
                label: "first".into(),
                language: "rust".into(),
                value: "one".into(),
            },
        )
        .unwrap();
    let second = vault
        .create_fragment(
            id,
            masscode_core::NewFragment {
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
            masscode_core::NewFragment {
                label: "main".into(),
                language: "rust".into(),
                value: "fn main() {}".into(),
            },
        )
        .unwrap();

    vault
        .update_folder(
            parent,
            masscode_core::FolderPatch {
                name: Some("Renamed".into()),
                ..masscode_core::FolderPatch::default()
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
            masscode_core::FolderPatch {
                parent_id: Some(Some(child)),
                ..masscode_core::FolderPatch::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("descendant"));

    vault
        .update_folder(
            child,
            masscode_core::FolderPatch {
                parent_id: Some(Some(target)),
                order_index: Some(0),
                ..masscode_core::FolderPatch::default()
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
    let mut notes = masscode_core::NotesVault::open(temp.path()).unwrap();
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
            masscode_core::NotePatch {
                description: Some(Some("Design notes".into())),
                content: Some("# Architecture\n\nBody".into()),
                properties: Some(properties),
                ..masscode_core::NotePatch::default()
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

    let reloaded = masscode_core::NotesVault::open(temp.path()).unwrap();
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
    let mut http = masscode_core::HttpVault::open(temp.path()).unwrap();
    let collection = http.create_folder("Commerce API", None).unwrap();
    let request = http
        .create_request("Filter bags", Some(collection))
        .unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("baseUrl".to_string(), format!("http://127.0.0.1:{port}"));
    http.create_environment("Local", variables).unwrap();
    http.update_request(
        request,
        masscode_core::HttpRequestPatch {
            url: Some("{{baseUrl}}/products".into()),
            query: Some(vec![masscode_core::HttpKeyValue {
                key: "category".into(),
                value: "bags".into(),
                enabled: Some(true),
                ..masscode_core::HttpKeyValue::default()
            }]),
            headers: Some(vec![masscode_core::HttpKeyValue {
                key: "accept".into(),
                value: "application/json".into(),
                ..masscode_core::HttpKeyValue::default()
            }]),
            description: Some("Filter products".into()),
            ..masscode_core::HttpRequestPatch::default()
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

    let reloaded = masscode_core::HttpVault::open(temp.path()).unwrap();
    assert_eq!(reloaded.request(request).unwrap().name, "Filter bags");
    assert_eq!(
        reloaded.request(request).unwrap().description,
        "Filter products"
    );
}
