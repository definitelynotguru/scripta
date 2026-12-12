fn tool_schemas() -> Vec<Value> {
    let id_schema = json!({ "type": "integer", "minimum": 1 });
    let name_schema = json!({
        "type": "string", "minLength": 1, "maxLength": 255,
        "description": "Item name, also used as its vault file name. Forbidden: # < > : \" / \\ [ ] ^ | ? * and control characters, a leading or trailing dot, and Windows reserved names (CON, PRN, AUX, NUL, COM1-9, LPT1-9).",
    });
    let tags_schema = json!({
        "type": "array", "maxItems": 50,
        "items": { "type": "string", "minLength": 1, "maxLength": 255 },
        "description": "Tag names, matched case-insensitively; missing tags are created.",
    });
    let folder_id_schema = json!({
        "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }],
        "description": "Folder ID from list_structure; null means Inbox.",
    });
    let revision_schema = json!({ "type": "string", "minLength": 1, "description": "contentRevision from the latest get_item result." });
    let pagination_schema = json!({
        "offset": { "type": "integer", "minimum": 0, "default": 0 },
        "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
    });
    let pagination_props = pagination_schema.as_object().expect("pagination").clone();
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    let create_annotations = json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false });
    let edit_annotations = json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false });
    let mut tools = Vec::new();
    let mut push = |name: &str, description: String, properties: Value, required: Vec<&str>, annotations: Value| {
        let mut schema = json!({ "type": "object", "properties": properties, "additionalProperties": false });
        if !required.is_empty() {
            schema.as_object_mut().expect("schema").insert("required".into(), json!(required));
        }
        tools.push(json!({
            "name": name,
            "description": description,
            "inputSchema": schema,
            "annotations": annotations,
        }));
    };

    let mut search_props = json!({
        "query": { "type": "string", "minLength": 1, "maxLength": 4096 },
        "type": { "type": "string", "enum": ["snippet", "note", "http_request", "all"], "default": "all" },
    });
    for (key, value) in &pagination_props {
        search_props.as_object_mut().expect("props").insert(key.clone(), value.clone());
    }
    push("search", "Search local snippets and notes by name and full text, and HTTP requests by name or URL. Returns metadata only, excluding trash. Results are sorted by updatedAt descending, type ascending, then id ascending.".into(), search_props, vec!["query"], json!({ "readOnlyHint": true, "openWorldHint": false }));

    push("get_item", "Get a complete local note, snippet with all fragments, or saved HTTP request, up to 256 KiB of combined UTF-8 content and 2 MiB of result JSON. IDs are scoped by type. Trash is excluded. Every item includes contentRevision: pass it as expectedRevision to update or trash tools. Oversized results are never truncated.".into(), json!({
        "type": { "type": "string", "enum": ["snippet", "note", "http_request"] },
        "id": id_schema,
    }), vec!["type", "id"], json!({ "readOnlyHint": true, "openWorldHint": false }));

    push("list_structure", "List folders (id, name, parentId) and tags (id, name) of the Code (snippets) or Notes space. Use folder IDs as folderId when creating, updating or moving notes and snippets. Code and Notes have separate folders and tags.".into(), json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
    }), vec!["space"], read_only.clone());

    push("create_snippet", "Create one snippet with one fragment. Omit folderId or pass null for Inbox; get folder IDs from list_structure (code). tags are matched case-insensitively and missing tags are created. Content is preserved exactly, up to 256 KiB in UTF-8. Returns actual name, folderId, tags, createdTags and contentRevision. On PARTIAL_CREATE inspect the returned item ID and do not retry creation.".into(), json!({
        "name": name_schema,
        "content": { "type": "string" },
        "language": { "type": "string", "default": "plain_text" },
        "folderId": folder_id_schema,
        "tags": tags_schema,
    }), vec!["name", "content"], create_annotations.clone());

    push("create_note", "Create one Markdown note. Omit folderId or pass null for Inbox; get folder IDs from list_structure (notes). tags are matched case-insensitively and missing tags are created. Content is preserved exactly, up to 256 KiB in UTF-8. Returns actual name, folderId, tags, createdTags and contentRevision. On PARTIAL_CREATE inspect the returned item ID and do not retry creation. Prefer [[note:ID|Label]] for existing notes: IDs stay stable across renames.".into(), json!({
        "name": name_schema,
        "content": { "type": "string" },
        "folderId": folder_id_schema,
        "tags": tags_schema,
    }), vec!["name", "content"], create_annotations.clone());

    push("update_snippet", "Update an existing snippet. Read get_item first and pass its contentRevision as expectedRevision; a stale revision returns CONFLICT. Patch must be nonempty: omitted fields remain unchanged, tags replace the whole set (missing tags are created), folderId null moves to Inbox. fragment edits one fragment (content, language, label); fragment.contentId is required when the snippet has several fragments. Returns actual name, folderId, tags and new contentRevision. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "id": id_schema,
        "expectedRevision": revision_schema,
        "patch": {
            "type": "object",
            "properties": {
                "name": name_schema,
                "folderId": folder_id_schema,
                "tags": tags_schema,
                "fragment": {
                    "type": "object",
                    "properties": {
                        "contentId": id_schema,
                        "content": { "type": "string" },
                        "language": { "type": "string" },
                        "label": { "type": "string", "maxLength": 255 },
                    },
                    "additionalProperties": false,
                },
            },
            "additionalProperties": false,
        },
    }), vec!["id", "expectedRevision", "patch"], edit_annotations.clone());

    push("update_note", "Update an existing note. Read get_item first and pass its contentRevision as expectedRevision; a stale revision returns CONFLICT. Patch must be nonempty: omitted fields remain unchanged, content replaces the whole Markdown body, tags replace the whole set (missing tags are created), folderId null moves to Inbox. Content must fit 256 KiB UTF-8. Returns actual name, folderId, tags and new contentRevision. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "id": id_schema,
        "expectedRevision": revision_schema,
        "patch": {
            "type": "object",
            "properties": {
                "name": name_schema,
                "folderId": folder_id_schema,
                "tags": tags_schema,
                "content": { "type": "string" },
            },
            "additionalProperties": false,
        },
    }), vec!["id", "expectedRevision", "patch"], edit_annotations.clone());

    push("trash_item", "Move a snippet, note or saved HTTP request to Trash. Read get_item first and pass its contentRevision as expectedRevision; a stale revision returns CONFLICT. Never deletes permanently: the user can restore the item from Trash in massCode. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "type": { "type": "string", "enum": ["snippet", "note", "http_request"] },
        "id": id_schema,
        "expectedRevision": revision_schema,
    }), vec!["type", "id", "expectedRevision"], edit_annotations.clone());

    push("get_note_links", "List wiki links of a note. outgoing: unique links in its content with type, id, label, raw and status (resolved, missing or planned). incoming: notes outside Trash that link to it by title, path or [[note:ID]].".into(), json!({
        "id": id_schema,
    }), vec!["id"], read_only.clone());

    let mut list_items_props = json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
        "folderId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "string", "enum": ["inbox"] }], "description": "Folder ID from list_structure, or \"inbox\"." },
        "tag": { "type": "string", "minLength": 1, "maxLength": 255 },
        "status": { "type": "string", "enum": ["active", "trash"], "default": "active" },
    });
    for (key, value) in &pagination_props {
        list_items_props.as_object_mut().expect("props").insert(key.clone(), value.clone());
    }
    push("list_items", "List snippets (code) or notes (notes) as metadata without content, sorted by id ascending. folderId lists direct items of one folder (an unknown folder returns NOT_FOUND); \"inbox\" lists items without a folder. tag matches a tag name case-insensitively; an unknown tag returns no items. status selects active items or Trash; items in Trash usually have no folder, so filter them by status only.".into(), list_items_props, vec!["space"], read_only.clone());

    push("create_folder", "Create a folder in the Code (snippets) or Notes space. Omit parentId or pass null to create it at the root; get folder IDs from list_structure. Folder names follow the same rules as item names and must be unique among siblings, case-insensitively. Returns the folder id, name and parentId.".into(), json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
        "name": name_schema,
        "parentId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }] },
    }), vec!["space", "name"], create_annotations.clone());

    push("update_folder", "Rename a folder or move it under another parent in the Code or Notes space. Pass name, parentId or both; parentId null moves it to the root. A folder cannot move into itself or its subtree. Returns the actual name and parentId. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
        "id": id_schema,
        "name": name_schema,
        "parentId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }] },
    }), vec!["space", "id"], edit_annotations.clone());

    push("delete_folder", "Delete an empty folder in the Code or Notes space. A folder with subfolders or active items returns FOLDER_NOT_EMPTY with their counts: move or trash them first. Items in Trash do not block deletion and stay in Trash. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
        "id": id_schema,
    }), vec!["space", "id"], edit_annotations.clone());

    push("move_items", "Move up to 100 snippets (code) or notes (notes) into one folder; folderId null moves them to Inbox. Each id gets its own result: ok with the actual name, or an error code such as NOT_FOUND (items in Trash included). Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "space": { "type": "string", "enum": ["code", "notes"] },
        "ids": { "type": "array", "minItems": 1, "maxItems": 100, "items": id_schema },
        "folderId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }] },
    }), vec!["space", "ids", "folderId"], edit_annotations.clone());

    push("restore_item", "Restore a snippet, note or saved HTTP request from Trash to Inbox. Find trashed snippets and notes with list_items and status trash. Find trashed HTTP requests with list_http_requests and status trash. NOT_IN_TRASH means the item is already active. Returns the actual name and a new contentRevision. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "type": { "type": "string", "enum": ["snippet", "note", "http_request"] },
        "id": id_schema,
    }), vec!["type", "id"], edit_annotations.clone());

    push("list_http_collections", "List HTTP collections and nested folders as a tree of id, name, parentId and children. Excludes configuration, secrets, requests and the virtual Inbox group. Use a returned ID as folderId in create_http_request.".into(), json!({}), vec![], read_only.clone());

    let mut list_http_props = json!({
        "folderId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }] },
        "status": { "type": "string", "enum": ["active", "trash"], "default": "active" },
    });
    for (key, value) in &pagination_props {
        list_http_props.as_object_mut().expect("props").insert(key.clone(), value.clone());
    }
    push("list_http_requests", "List saved HTTP request metadata without sending requests. Omit folderId for all HTTP requests; pass null for Inbox, or a collection/folder ID for its direct requests only (not nested folders). Excludes WebSocket requests. status selects active requests (default) or Trash. Sorted by updatedAt descending, then ID ascending. Returns items, hasMore and nextOffset. Use get_item for full content.".into(), list_http_props, vec![], read_only.clone());

    push("create_http_collection", "Create a top-level HTTP collection. Use the returned ID as folderId in create_http_request to add requests to it.".into(), json!({
        "name": { "type": "string", "minLength": 1, "maxLength": 255 },
    }), vec!["name"], create_annotations.clone());

    let entry_schema = json!({
        "type": "object",
        "properties": {
            "key": { "type": "string" },
            "value": { "type": "string" },
            "enabled": { "type": "boolean" },
            "description": { "type": "string" },
        },
        "additionalProperties": false,
    });
    push("create_http_request", "Save an HTTP request without sending it. Provide folderId for a root HTTP collection or nested folder; omit it or pass null to save without a collection (Inbox). Requests in a collection inherit its authorization. Supports text bodies, headers, query parameters and {{variables}}. Body plus description is limited to 256 KiB UTF-8. On PARTIAL_CREATE inspect the returned ID; do not retry creation.".into(), json!({
        "name": { "type": "string", "minLength": 1, "maxLength": 255 },
        "folderId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }], "default": null },
        "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"], "default": "GET" },
        "url": { "type": "string", "minLength": 1 },
        "headers": { "type": "array", "items": entry_schema, "default": [] },
        "query": { "type": "array", "items": entry_schema, "default": [] },
        "bodyType": { "type": "string", "enum": ["none", "json", "graphql", "text", "form-urlencoded"], "default": "none" },
        "body": { "anyOf": [{ "type": "string" }, { "type": "null" }], "default": null },
        "description": { "type": "string", "default": "" },
    }), vec!["name", "url"], create_annotations.clone());

    push("execute_http_request", "Send a saved HTTP request by ID using the active massCode environment, collection configuration, cookies and session variables. Can change remote data and local HTTP session/history. Requires user intent to send this request. Does not upload local files. Response body is capped at 256 KiB; execution at 60 seconds. Never retry automatically after an uncertain outcome.".into(), json!({
        "id": id_schema,
    }), vec!["id"], json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true }));

    push("update_http_request", "Update a saved HTTP request without sending it. Read get_item first and provide its contentRevision as expectedRevision. A stale revision returns CONFLICT. Patch must be nonempty: omitted fields remain unchanged, arrays replace existing arrays, folderId null moves to Inbox. Supports text bodies only; WebSocket requests, runtime edits and local file uploads are not supported. To move a request to Trash, use trash_item. Combined final body and description must fit 256 KiB UTF-8. Returns actual name, folderId and new contentRevision. Requires \"Allow MCP to modify existing items\" in massCode Preferences.".into(), json!({
        "id": id_schema,
        "expectedRevision": revision_schema,
        "patch": {
            "type": "object",
            "properties": {
                "name": { "type": "string", "minLength": 1, "maxLength": 255 },
                "folderId": { "anyOf": [{ "type": "integer", "minimum": 1 }, { "type": "null" }] },
                "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] },
                "url": { "type": "string", "minLength": 1 },
                "headers": { "type": "array", "items": entry_schema },
                "query": { "type": "array", "items": entry_schema },
                "bodyType": { "type": "string", "enum": ["none", "json", "graphql", "text", "form-urlencoded"] },
                "body": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
                "description": { "type": "string" },
            },
            "additionalProperties": false,
        },
    }), vec!["id", "expectedRevision", "patch"], edit_annotations.clone());

    push("preview_http_request", "Preview a saved HTTP request using the active environment without sending it or running scripts. Returns masked pre-script/pre-transport configuration, not an exact wire capture: revision, resolved URL, effective auth type, counts, transport limits and script scopes/trust. No bodies, auth values, cookies, script source or protected/session secrets.".into(), json!({
        "id": id_schema,
    }), vec!["id"], read_only.clone());

    let mut history_list_props = json!({
        "requestId": id_schema,
    });
    for (key, value) in &pagination_props {
        history_list_props.as_object_mut().expect("props").insert(key.clone(), value.clone());
    }
    push("list_http_history", "List saved HTTP execution history metadata, optionally filtered by requestId. Sorted by requestedAt descending, then ID descending. Returns items, hasMore and nextOffset. No response bodies or snapshot file paths. Use get_http_history for a saved redacted snapshot.".into(), history_list_props, vec![], read_only.clone());

    push("get_http_history", "Read an existing saved redacted HTTP history snapshot by history ID. Does not send a request or resolve current secrets. Returns HISTORY_SNAPSHOT_UNAVAILABLE for missing, expired or unavailable snapshots. Result JSON is capped at 2 MiB; larger snapshots must be inspected in massCode.".into(), json!({
        "id": id_schema,
    }), vec!["id"], read_only.clone());

    tools
}
