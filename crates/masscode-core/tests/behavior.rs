//! massCode-compatible local-first vault domain and storage engine.


    use std::fs;

    use masscode_core::{
        FragmentPatch, Snippet, SnippetPatch, SnippetQuery, Vault, parse_snippet_markdown,
        serialize_snippet_markdown,
    };

    const SOURCE: &str = r#"---
contents:
  - id: 1
    label: Fetch user
    language: typescript
  - id: 2
    label: SQL
    language: sql
createdAt: 1700000000000
description: Examples
folderId: null
id: 7
isDeleted: 0
isFavorites: 1
name: API snippets
tags:
  - 2
updatedAt: 1700000001000
---

## Fragment: Fetch user
```typescript
export async function fetchUser(id: string) {
  return api(`/users/${id}`)
}
```

## Fragment: SQL
````sql
select '```' as fence_example;
````
"#;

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

        let markdown_path = temp
            .path()
            .join("code/Rust/HTTP client.md");
        assert!(markdown_path.exists(), "snippet should be plain markdown");
        assert!(temp.path().join("code/Rust/.meta.yaml").exists());
        assert!(temp.path().join("code/.masscode/state.json").exists());

        let mut reloaded = Vault::open(temp.path()).unwrap();
        let snippet = reloaded.snippet(snippet_id).expect("snippet survives reload").clone();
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
        let id = vault.create_snippet("Créer index", Some(folder), Some(tag)).unwrap();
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
        assert_eq!(result.iter().map(|s: &Snippet| s.id).collect::<Vec<_>>(), vec![id]);

        assert!(vault.search(&SnippetQuery {
            search: Some("missing".into()),
            ..SnippetQuery::default()
        }).is_empty());
    }

    #[test]
    fn trash_restore_and_external_edits_survive_reload() {
        let temp = tempfile::tempdir().unwrap();
        let mut vault = Vault::open(temp.path()).unwrap();
        let id = vault.create_snippet("External", None, None).unwrap();
        let path = vault.snippet(id).unwrap().path.clone();
        vault.trash_snippet(id).unwrap();
        assert_eq!(vault.snippet(id).unwrap().is_deleted, 1);
        assert!(temp.path().join("code/.masscode/trash").join(path.file_name().unwrap()).exists());

        vault.restore_snippet(id).unwrap();
        assert_eq!(vault.snippet(id).unwrap().is_deleted, 0);

        let file = temp.path().join("code").join(&vault.snippet(id).unwrap().path);
        let source = fs::read_to_string(&file).unwrap().replace("External", "Edited outside");
        fs::write(&file, source).unwrap();
        vault.reload().unwrap();
        assert_eq!(vault.snippet(id).unwrap().name, "Edited outside");
    }
