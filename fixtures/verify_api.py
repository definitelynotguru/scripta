#!/usr/bin/env python3
"""End-to-end verification for Scripta's loopback integration API."""

import hashlib
import http.client
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/scripta").resolve()
PORT = 4321


def request(method, path, body=None, token=None, host=None):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=4)
    headers = {}
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
    payload = None
    if body is not None:
        payload = json.dumps(body)
        headers["Content-Type"] = "application/json"
    if host is not None:
        headers["Host"] = host
    connection.request(method, path, payload, headers)
    response = connection.getresponse()
    data = response.read()
    connection.close()
    try:
        parsed = json.loads(data)
    except json.JSONDecodeError:
        parsed = data.decode("utf-8", "replace")
    headers = {key.lower(): value for key, value in response.getheaders()}
    return response.status, parsed, headers


def expect(condition, message):
    if not condition:
        raise AssertionError(message)


def main():
    with tempfile.TemporaryDirectory(prefix="scripta-api-verify-") as temporary:
        temporary = Path(temporary)
        home = temporary / "home"
        vault = temporary / "vault"
        preferences = home / ".config" / "scripta" / "preferences.json"
        preferences.parent.mkdir(parents=True)
        preferences.write_text(json.dumps({
            "apiPort": PORT,
            "apiIntegrationsEnabled": True,
            "apiIntegrationsTokenHash": hashlib.sha256(b"test-integration").hexdigest(),
            "apiIntegrationsTokenPreview": "mc_te...test",
            "apiMcpEnabled": True,
            "apiMcpAllowEdits": True,
        }))
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "MASSCODE_VAULT": str(vault),
            "SCRIPTA_API_TOKEN": "test-session",
        })
        command = [str(BINARY), "--scene", "demo", "--realtime", "--fps", "10"]
        if os.environ.get("DISPLAY") is None or os.environ.get("SCRIPTA_API_VERIFY_XVFB") == "1":
            command = ["xvfb-run", "-a", *command]
        process = subprocess.Popen(
            command,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        try:
            deadline = time.time() + 30
            while time.time() < deadline:
                try:
                    status, counts, _ = request("GET", "/snippets/counts", token="test-session")
                    list_status, snippets, _ = request("GET", "/snippets", token="test-integration")
                    if (
                        status == 200
                        and list_status == 200
                        and counts.get("total", 0) >= 16
                        and snippets
                        and all(item.get("contents") for item in snippets)
                    ):
                        break
                except OSError:
                    time.sleep(0.1)
            else:
                raise AssertionError("API server did not start")

            status, body, _ = request("GET", "/snippets")
            expect(status == 401 and body["message"] == "Unauthorized request", "unauthenticated snippets request")
            status, body, _ = request("GET", "/snippets", token="bad", host="evil.test")
            expect(status == 403, "foreign Host rejection")
            status, snippets, _ = request("GET", "/snippets?isDeleted=0", token="test-integration")
            expect(status == 200 and snippets and "value" not in snippets[0]["contents"][0], "integration token snippet list")
            snippet_id = snippets[0]["id"]
            status, snippet, _ = request("GET", f"/snippets/{snippet_id}", token="test-integration")
            expect(status == 200 and "value" in snippet["contents"][0], "integration token snippet detail")
            status, _, _ = request("POST", "/snippets", {"name": "Rejected"}, token="test-integration")
            expect(status == 401, "integration token write rejection")

            status, created_folder, _ = request("POST", "/folders", {"name": "API Folder"}, token="test-session")
            expect(status == 200, "folder creation")
            folder_id = created_folder["id"]
            status, body, _ = request("PATCH", f"/folders/{folder_id}", {"defaultLanguage": "rust", "icon": "🦀"}, token="test-session")
            expect(status == 200 and body["message"] == "Folder updated", "folder update")
            status, tree, _ = request("GET", "/folders/tree", token="test-session")
            expect(status == 200 and any(item["id"] == folder_id for item in tree), "folder tree")
            status, created_tag, _ = request("POST", "/tags", {"name": "apitag"}, token="test-session")
            expect(status == 200, "tag creation")
            tag_id = created_tag["id"]

            status, created, _ = request("POST", "/snippets", {"name": "Order API"}, token="test-session")
            snippet_id = created["id"]
            status, body, _ = request("POST", f"/snippets/{snippet_id}/tags/{tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag added to snippet", "snippet tag assignment")
            status, snippet, _ = request("GET", f"/snippets/{snippet_id}", token="test-session")
            expect(status == 200 and snippet["tags"] == [{"id": tag_id, "name": "apitag"}], "snippet tag response")
            status, body, _ = request("DELETE", f"/snippets/{snippet_id}/tags/{tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag removed from snippet", "snippet tag removal")
            status, body, _ = request("DELETE", f"/tags/{tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag deleted", "tag deletion")

            ids = []
            for label in ("one", "two"):
                status, content, _ = request("POST", f"/snippets/{snippet_id}/contents", {"label": label, "language": "plain_text", "value": label}, token="test-session")
                expect(status == 200, "snippet content creation")
                ids.append(content["id"])
            status, body, _ = request("PATCH", f"/snippets/{snippet_id}/contents/order", {"contentIds": list(reversed(ids))}, token="test-session")
            expect(status == 200 and body["message"] == "Snippet contents reordered", "content reorder response")
            status, snippet, _ = request("GET", f"/snippets/{snippet_id}", token="test-session")
            expect([content["label"] for content in snippet["contents"]] == ["two", "one"], "content reorder persistence")
            status, matches, _ = request("GET", "/snippets?search=one", token="test-session")
            expect(status == 200 and any(item["id"] == snippet_id for item in matches), "content search")
            status, matches, _ = request("GET", "/snippets?search=one&searchNameOnly=1", token="test-session")
            expect(status == 200 and all(item["id"] != snippet_id for item in matches), "name-only search")
            status, body, _ = request("DELETE", f"/snippets/{snippet_id}/contents/{ids[0]}", token="test-session")
            expect(status == 200 and body["message"] == "Snippet content deleted", "snippet content deletion")
            status, before_trash_counts, _ = request("GET", "/snippets/counts", token="test-session")
            status, body, _ = request("PATCH", f"/snippets/{snippet_id}", {"isDeleted": 1}, token="test-session")
            expect(status == 200, "snippet trash update")
            status, counts, _ = request("GET", "/snippets/counts", token="test-session")
            expect(
                status == 200
                and counts["total"] == before_trash_counts["total"]
                and counts["trash"] == before_trash_counts["trash"] + 1,
                "snippet counts include trash",
            )
            expect((vault / "code" / ".masscode" / "trash" / "Order API.md").exists(), "snippet trash physical file move")
            status, body, _ = request("DELETE", "/snippets/trash", token="test-session")
            expect(status == 200 and "1 snippet(s) deleted" in body["message"], "empty trash")

            status, created, _ = request("POST", "/snippets", {"name": "Permanent API"}, token="test-session")
            permanent_id = created["id"]
            status, body, _ = request("DELETE", f"/snippets/{permanent_id}", token="test-session")
            expect(status == 200 and body["message"] == "Snippet deleted", "snippet deletion")
            status, _, _ = request("GET", f"/snippets/{permanent_id}", token="test-session")
            expect(status == 404, "deleted snippet absence")

            status, _, _ = request("GET", "/notes", token="test-integration")
            expect(status == 401, "integration token notes rejection")
            status, notes, _ = request("GET", "/notes", token="test-session")
            expect(status == 200 and notes and "content" not in notes[0], "notes list shape")
            status, counts, _ = request("GET", "/notes/counts", token="test-session")
            expect(status == 200 and isinstance(counts.get("total"), int) and isinstance(counts.get("trash"), int), "notes counts")

            status, note_folder, _ = request("POST", "/note-folders", {"name": "API Notes"}, token="test-session")
            expect(status == 200, "note folder creation")
            note_folder_id = note_folder["id"]
            status, body, _ = request("PATCH", f"/note-folders/{note_folder_id}", {"icon": "📝", "isOpen": 1}, token="test-session")
            expect(status == 200 and body["message"] == "Folder updated", "note folder update")
            status, tree, _ = request("GET", "/note-folders/tree", token="test-session")
            expect(status == 200 and any(item["id"] == note_folder_id for item in tree), "note folder tree")

            status, note_tag, _ = request("POST", "/note-tags", {"name": "api-note"}, token="test-session")
            expect(status == 200, "note tag creation")
            note_tag_id = note_tag["id"]
            status, body, _ = request("PATCH", f"/note-tags/{note_tag_id}", {"name": "api-note-renamed"}, token="test-session")
            expect(status == 200 and body["message"] == "Tag updated", "note tag rename")

            status, note, _ = request(
                "POST",
                "/notes",
                {
                    "name": "API Note",
                    "folderId": note_folder_id,
                    "properties": {"type": "task", "status": "todo", "name": "system-key-should-not-stick"},
                },
                token="test-session",
            )
            expect(status == 200, "note creation")
            note_id = note["id"]
            status, detail, _ = request("GET", f"/notes/{note_id}", token="test-session")
            expect(
                status == 200
                and detail["content"] == ""
                and detail["properties"].get("type") == "task"
                and detail["properties"].get("status") == "todo"
                and "name" not in detail["properties"],
                "note detail and filtered create properties",
            )
            status, body, _ = request("PATCH", f"/notes/{note_id}/content", {"content": "uniqueapi note body"}, token="test-session")
            expect(status == 200 and body["message"] == "Note content updated", "note content update")
            status, matches, _ = request("GET", "/notes?search=uniqueapi", token="test-session")
            expect(status == 200 and any(item["id"] == note_id for item in matches), "note content search")
            status, matches, _ = request("GET", "/notes?search=uniqueapi&searchNameOnly=1", token="test-session")
            expect(status == 200 and all(item["id"] != note_id for item in matches), "note name-only search")
            status, body, _ = request(
                "PATCH",
                f"/notes/{note_id}/properties",
                {"properties": {"status": "doing", "priority": "high"}, "unset": ["type", "id"]},
                token="test-session",
            )
            expect(status == 200 and body["message"] == "Note properties updated", "note properties update")
            status, detail, _ = request("GET", f"/notes/{note_id}", token="test-session")
            expect(
                detail["properties"].get("status") == "doing"
                and detail["properties"].get("priority") == "high"
                and "type" not in detail["properties"],
                "note properties persistence",
            )

            status, body, _ = request("POST", f"/notes/{note_id}/tags/{note_tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag added to note", "note tag assignment")
            status, detail, _ = request("GET", f"/notes/{note_id}", token="test-session")
            expect(detail["tags"] == [{"id": note_tag_id, "name": "api-note-renamed"}], "note tag response")
            status, body, _ = request("DELETE", f"/notes/{note_id}/tags/{note_tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag removed from note", "note tag removal")

            status, before_trash_counts, _ = request("GET", "/notes/counts", token="test-session")
            status, body, _ = request("PATCH", f"/notes/{note_id}", {"isDeleted": 1}, token="test-session")
            expect(status == 200 and body["message"] == "Note updated", "note trash update")
            expect((vault / "notes" / ".masscode" / "trash" / "API Note.md").exists(), "note trash physical file move")
            status, counts, _ = request("GET", "/notes/counts", token="test-session")
            expect(
                counts["total"] == before_trash_counts["total"] - 1
                and counts["trash"] == before_trash_counts["trash"] + 1,
                "notes counts exclude trash from total",
            )

            status, done_task, _ = request(
                "POST",
                "/notes",
                {"name": "API Done Task", "properties": {"type": "task", "status": "done"}},
                token="test-session",
            )
            expect(status == 200, "completed task creation")
            done_task_id = done_task["id"]
            status, cleanup, _ = request("POST", "/notes/tasks/cleanup", {}, token="test-session")
            expect(status == 200 and cleanup.get("count", 0) >= 1, "notes task cleanup")
            status, detail, _ = request("GET", f"/notes/{done_task_id}", token="test-session")
            expect(status == 200 and detail["isDeleted"] == 1, "notes task cleanup trashed task")
            status, body, _ = request("DELETE", "/notes/trash", token="test-session")
            expect(status == 200 and "note(s) deleted" in body["message"], "notes empty trash")

            status, permanent_note, _ = request("POST", "/notes", {"name": "Permanent Note"}, token="test-session")
            permanent_note_id = permanent_note["id"]
            status, body, _ = request("DELETE", f"/notes/{permanent_note_id}", token="test-session")
            expect(status == 200 and body["message"] == "Note deleted", "note deletion")
            status, _, _ = request("GET", f"/notes/{permanent_note_id}", token="test-session")
            expect(status == 404, "deleted note absence")
            status, body, _ = request("DELETE", f"/note-tags/{note_tag_id}", token="test-session")
            expect(status == 200 and body["message"] == "Tag deleted", "note tag deletion")

            status, body, _ = request("POST", "/captures", {"target": "code", "text": "x"}, token="test-session")
            expect(status == 401 and body["message"] == "Unauthorized integration request", "capture session-token rejection")
            status, body, headers = request("OPTIONS", "/captures")
            expect(status == 204 and headers.get("access-control-allow-origin") == "*", "capture CORS preflight")
            captures = [
                ({"target": "code", "folderId": folder_id, "text": "console.log(1)", "language": "javascript", "suggestedName": "Captured: Example", "sourceUrl": "https://example.com/a", "sourceTitle": "Example"}, "code"),
                ({"target": "notes", "text": "hello", "sourceUrl": "https://example.com/note", "sourceTitle": "Captured note source"}, "notes"),
                ({"target": "http", "method": "POST", "url": "https://api.example.com/widgets"}, "http"),
            ]
            for payload, target in captures:
                status, body, headers = request("POST", "/captures", payload, token="test-integration")
                expect(status == 200 and body["target"] == target and isinstance(body["id"], int), f"{target} capture")
                expect(headers.get("access-control-allow-origin") == "*", f"{target} capture CORS")

            expect((vault / "code" / "API Folder" / "Captured Example.md").exists(), "code capture Markdown file")
            note_files = list((vault / "notes").rglob("Captured note source.md"))
            expect(note_files and "> Source: Captured note source" in note_files[0].read_text(), "notes capture Markdown content")
            request_files = list((vault / "http").rglob("POST widgets.md"))
            expect(request_files and "url: https://api.example.com/widgets" in request_files[0].read_text(), "HTTP capture Markdown content")

            status, requests_list, _ = request("GET", "/http-requests", token="test-session")
            expect(status == 200 and isinstance(requests_list, list), "http request list")
            expect(not any("body" in item for item in requests_list), "http list omits bodies")

            status, created_hf, _ = request("POST", "/http-folders", {"name": "API Collection", "icon": "🚀"}, token="test-session")
            expect(status == 200, "http folder creation")
            hf_id = created_hf["id"]
            status, hf_tree, _ = request("GET", "/http-folders/tree", token="test-session")
            expect(status == 200 and any(item["id"] == hf_id and item["icon"] == "🚀" for item in hf_tree), "http folder tree")
            status, body, _ = request("PATCH", f"/http-folders/{hf_id}", {"collectionConfig": {"documentation": "docs", "version": "1", "headers": [], "variables": [], "auth": {"type": "none"}}}, token="test-session")
            expect(status == 200 and body["message"] == "Folder updated", "http folder config update")
            status, hf_list, _ = request("GET", "/http-folders", token="test-session")
            folder_entry = next((item for item in hf_list if item["id"] == hf_id), {})
            expect(folder_entry.get("collectionConfigState") == "ready" and folder_entry.get("collectionConfig", {}).get("version") == "1", "http folder config roundtrip")

            status, created_req, _ = request("POST", "/http-requests", {"name": "API Widgets", "folderId": hf_id, "method": "POST", "url": "https://api.example.com/widgets"}, token="test-session")
            expect(status == 200, "http request creation")
            req_id = created_req["id"]
            status, detail, _ = request("GET", f"/http-requests/{req_id}", token="test-session")
            expect(status == 200 and detail["method"] == "POST" and detail["body"] is None, "http request detail")
            expect(detail["runtimeState"] == "ready" and detail["runtimeRevision"] == "missing", "http runtime missing revision")
            expect(isinstance(detail["contentRevision"], str) and len(detail["contentRevision"]) == 64, "http content revision")
            expect(detail["filePath"].endswith(".md"), "http request filePath")

            status, body, _ = request("PATCH", f"/http-requests/{req_id}", {"url": "https://api.example.com/v2/widgets", "headers": [{"key": "X-Test", "value": "1"}]}, token="test-session")
            expect(status == 200 and body["message"] == "Request updated" and len(body["contentRevision"]) == 64, "http request update")
            updated_revision = body["contentRevision"]
            status, body, _ = request("PATCH", f"/http-requests/{req_id}", {"url": "https://stale.example.com", "expectedRevision": detail["contentRevision"]}, token="test-session")
            expect(status == 409, "http stale content revision conflict")
            status, body, _ = request("PATCH", f"/http-requests/{req_id}", {"url": "https://api.example.com/v3/widgets", "expectedRevision": updated_revision}, token="test-session")
            expect(status == 200, "http expected revision update")
            status, body, _ = request("PATCH", f"/http-requests/{req_id}", {}, token="test-session")
            expect(status == 400 and "at least one field" in body["message"], "http empty update rejection")

            runtime = {"version": 1, "extractions": [{"name": "token", "source": "json", "path": "/token"}], "assertions": [{"name": "ok", "source": "status", "operator": "eq", "expected": 200}]}
            status, body, _ = request("PUT", f"/http-requests/{req_id}/runtime", {"runtime": runtime, "expectedRevision": "missing"}, token="test-session")
            expect(status == 200 and len(body["runtimeRevision"]) == 64, "http runtime save")
            saved_runtime_revision = body["runtimeRevision"]
            status, detail2, _ = request("GET", f"/http-requests/{req_id}", token="test-session")
            expect(detail2["runtime"]["extractions"][0]["name"] == "token" and detail2["runtimeRevision"] == saved_runtime_revision, "http runtime roundtrip")
            status, body, _ = request("PUT", f"/http-requests/{req_id}/runtime", {"runtime": runtime, "expectedRevision": "missing"}, token="test-session")
            expect(status == 409, "http runtime revision conflict")
            status, body, _ = request("PUT", f"/http-requests/{req_id}/runtime", {"runtime": {"version": 1}, "expectedRevision": saved_runtime_revision}, token="test-session")
            expect(status == 400 and body["message"] == "Invalid runtime rules", "http invalid runtime rejection")

            status, body, _ = request("PATCH", f"/http-requests/{req_id}", {"isDeleted": 1}, token="test-session")
            expect(status == 200, "http request trash flag")
            status, active_list, _ = request("GET", "/http-requests", token="test-session")
            expect(not any(item["id"] == req_id for item in active_list), "http default list excludes trash")
            status, trash_list, _ = request("GET", "/http-requests?isDeleted=1", token="test-session")
            expect(any(item["id"] == req_id for item in trash_list), "http trash list")

            status, created_env, _ = request("POST", "/http-environments", {"name": "API Env", "variables": {"host": "api.example.com"}}, token="test-session")
            expect(status == 200, "http environment creation")
            env_id = created_env["id"]
            status, envs, _ = request("GET", "/http-environments", token="test-session")
            env_entry = next((item for item in envs["items"] if item["id"] == env_id), {})
            expect(env_entry.get("variables", {}).get("host") == "api.example.com" and env_entry.get("secretKeys") == [], "http environment roundtrip")
            status, body, _ = request("PATCH", f"/http-environments/{env_id}", {"name": "API Env Renamed"}, token="test-session")
            expect(status == 200 and body["message"] == "Environment updated", "http environment update")
            status, body, _ = request("POST", "/http-environments/active", {"id": None}, token="test-session")
            expect(status == 200, "http environment deactivate")
            status, envs2, _ = request("GET", "/http-environments", token="test-session")
            expect(envs2["activeId"] is None, "http active environment cleared")
            status, body, _ = request("POST", "/http-environments/active", {"id": env_id}, token="test-session")
            expect(status == 200, "http environment activate")
            status, body, _ = request("POST", "/http-environments/active", {"id": 999999}, token="test-session")
            expect(status == 404, "http missing environment activation rejection")

            status, hist, _ = request("GET", "/http-history", token="test-session")
            expect(status == 200 and isinstance(hist, list), "http history list")
            status, body, _ = request("DELETE", "/http-history", token="test-session")
            expect(status == 200 and body["message"] == "History cleared", "http history clear")

            status, body, _ = request("DELETE", "/http-requests/trash", token="test-session")
            expect(status == 200 and "request(s) deleted" in body["message"], "http empty trash")
            status, body, _ = request("DELETE", "/http-requests/trash", token="test-session")
            expect(status == 404 and body["message"] == "No HTTP requests in trash", "http empty trash absence")
            status, _, _ = request("GET", f"/http-requests/{req_id}", token="test-session")
            expect(status == 404, "http trashed request permanently deleted")

            status, created_req2, _ = request("POST", "/http-requests", {"name": "Ephemeral"}, token="test-session")
            ephemeral_id = created_req2["id"]
            status, body, _ = request("DELETE", f"/http-requests/{ephemeral_id}", token="test-session")
            expect(status == 200 and body["message"] == "Request deleted", "http request deletion")
            status, _, _ = request("GET", f"/http-requests/{ephemeral_id}", token="test-session")
            expect(status == 404, "http deleted request absence")

            status, body, _ = request("DELETE", f"/http-environments/{env_id}", token="test-session")
            expect(status == 200 and body["message"] == "Environment deleted", "http environment deletion")
            status, body, _ = request("DELETE", f"/http-folders/{hf_id}", token="test-session")
            expect(status == 200 and body["message"] == "Folder deleted", "http folder deletion")

            status, linked_note, _ = request("POST", "/notes", {"name": "Linked Target"}, token="test-session")
            linked_target_id = linked_note["id"]
            status, source_note, _ = request("POST", "/notes", {"name": "Link Source"}, token="test-session")
            source_note_id = source_note["id"]
            status, body, _ = request("PATCH", f"/notes/{source_note_id}/content", {"content": "See [[Linked Target]] and [[Missing Note]] words"}, token="test-session")
            expect(status == 200, "note content for graph")

            status, graph, _ = request("GET", "/notes/graph", token="test-session")
            expect(status == 200 and any(edge["source"] == source_note_id and edge["target"] == linked_target_id for edge in graph["edges"]), "notes graph edge")
            target_node = next((node for node in graph["nodes"] if node["id"] == linked_target_id), {})
            expect(target_node.get("incomingLinksCount") == 1 and "tagIds" in target_node, "notes graph node")

            status, dashboard, _ = request("GET", "/notes/dashboard", token="test-session")
            expect(status == 200 and dashboard["stats"]["notesCount"] >= 2 and dashboard["stats"]["wordsCount"] >= 7, "notes dashboard stats")
            expect(dashboard["activity"]["notesUpdatedToday"] >= 1, "notes dashboard activity")
            expect(any(item["id"] == linked_target_id for item in dashboard["topLinked"]), "notes dashboard top linked")
            expect(any(node["id"] == linked_target_id for node in dashboard["graphPreview"]["nodes"]), "notes dashboard graph preview")

            status, resolved, _ = request("POST", "/internal-links/resolve", {"titles": ["Linked Target", "Missing Note"]}, token="test-session")
            expect(status == 200 and len(resolved) == 2, "internal-links resolve count")
            first = next(item for item in resolved if item["title"] == "Linked Target")
            expect(first["resolved"]["type"] == "note" and first["resolved"]["id"] == linked_target_id and "contentExcerpt" in first["resolved"], "internal-links resolve note")
            missing = next(item for item in resolved if item["title"] == "Missing Note")
            expect(missing["resolved"] is None, "internal-links resolve missing")
            status, resolved_http, _ = request("POST", "/internal-links/resolve", {"titles": ["API Widgets"]}, token="test-session")
            expect(status == 200 and resolved_http[0]["resolved"] is None, "internal-links resolve excludes deleted http request")
            status, created_req3, _ = request("POST", "/http-requests", {"name": "Resolvable Request", "url": "https://resolvable.example.com"}, token="test-session")
            resolvable_id = created_req3["id"]
            status, resolved_http2, _ = request("POST", "/internal-links/resolve", {"titles": ["Resolvable Request"]}, token="test-session")
            expect(resolved_http2[0]["resolved"]["type"] == "http-request" and resolved_http2[0]["resolved"]["request"]["method"] == "GET", "internal-links resolve http request")
            request("DELETE", f"/http-requests/{resolvable_id}", token="test-session")
            for cleanup_id in (source_note_id, linked_target_id):
                request("DELETE", f"/notes/{cleanup_id}", token="test-session")

            postman = json.dumps({
                "info": {"name": "Imported API", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
                "item": [{"name": "Get widgets", "request": {"method": "GET", "url": "https://api.example.com/widgets"}}],
            })
            import_files = [{"name": "collection.json", "content": postman}]
            status, preview, _ = request("POST", "/http-import/preview", {"files": import_files}, token="test-session")
            expect(status == 200 and preview["collections"] and preview["collections"][0]["name"] == "Imported API", "http import preview collection")
            expect(preview["collections"][0]["requests"] == 1 and preview["collections"][0]["index"] == 0, "http import preview counts")
            status, applied, _ = request("POST", "/http-import/apply", {"files": import_files}, token="test-session")
            expect(status == 200 and applied["requests"] == 1 and applied["collections"] == 1, "http import apply counts")
            expect(applied["createdCollectionNames"] == ["Imported API"], "http import created names")
            status, folders_after, _ = request("GET", "/http-folders", token="test-session")
            expect(any(item["name"] == "Imported API" for item in folders_after), "http import folder persisted")
            status, applied_none, _ = request("POST", "/http-import/apply", {"files": import_files, "selectedCollectionIndexes": []}, token="test-session")
            expect(status == 200 and applied_none["collections"] == 0 and applied_none["requests"] == 0, "http import empty selection")
            status, applied_dupe, _ = request("POST", "/http-import/apply", {"files": import_files}, token="test-session")
            expect(status == 200 and applied_dupe["createdCollectionNames"] == ["Imported API 2"], "http import unique naming")
            status, preview_files, _ = request("POST", "/http-import/preview", {"files": [{"name": "bad.json", "content": "not json"}]}, token="test-session")
            expect(status in (200, 400), "http import invalid handled")
            for folder in list(folders_after):
                if folder["name"].startswith("Imported API"):
                    request("DELETE", f"/http-folders/{folder['id']}", token="test-session")
            status, folders_clean, _ = request("GET", "/http-folders", token="test-session")
            for folder in folders_clean:
                if folder["name"].startswith("Imported API"):
                    request("DELETE", f"/http-folders/{folder['id']}", token="test-session")

            vscode = json.dumps({"Clone Arc": {"prefix": "cl", "body": ["fn clone() {}"], "description": "test"}})
            status, snippet_preview, _ = request("POST", "/imports/preview", {"source": "vscode-snippets", "files": [{"name": "rust.code-snippets", "content": vscode}]}, token="test-session")
            expect(status == 200 and snippet_preview["snippets"] == 1 and snippet_preview["source"] == "vscode-snippets", "snippet import preview")
            status, snippet_applied, _ = request("POST", "/imports/apply", {"source": "vscode-snippets", "files": [{"name": "rust.code-snippets", "content": vscode}]}, token="test-session")
            expect(status == 200 and snippet_applied["snippets"] == 1 and "Clone Arc" in snippet_applied["createdSnippetNames"], "snippet import apply")
            expect(snippet_applied["createdRootFolderName"], "snippet import root folder")

            obsidian_files = [{"name": "note.md", "content": "# Imported Note\n\nsome words here"}]
            status, obsidian_preview, _ = request("POST", "/imports/preview", {"source": "obsidian", "files": obsidian_files}, token="test-session")
            expect(status == 200 and obsidian_preview["notes"] == 1 and obsidian_preview["source"] == "obsidian", "obsidian import preview")
            status, obsidian_applied, _ = request("POST", "/imports/apply", {"source": "obsidian", "files": obsidian_files}, token="test-session")
            expect(status == 200 and obsidian_applied["notes"] == 1, "obsidian import apply")
            status, auto_preview, _ = request("POST", "/imports/preview", {"files": obsidian_files}, token="test-session")
            expect(status == 200 and auto_preview["source"] == "obsidian", "import source auto-detection")

            status, body, _ = request("GET", "/system/storage-vault-path", token="test-session")
            expect(status == 200 and body["vaultPath"] == str(vault), "system vault path")
            status, body, _ = request("POST", "/system/storage-cache/reset", {}, token="test-session")
            expect(status == 200 and body["reset"] is True, "system cache reset")

            status, html, headers = request("GET", "/swagger")
            expect(status == 200 and "text/html" in headers.get("content-type", "") and "swagger-ui" in html, "swagger html without auth")
            status, doctor, _ = request("POST", "/system/vault-doctor/preview", {}, token="test-session")
            expect(status == 200 and "items" in doctor and "conflictGroups" in doctor and "summary" in doctor and "warnings" in doctor, "vault doctor preview shape")
            expect(isinstance(doctor["items"], list) and isinstance(doctor["conflictGroups"], list), "vault doctor lists")
            status, doctor_apply, _ = request("POST", "/system/vault-doctor/apply", {}, token="test-session")
            expect(status == 200 and "summary" in doctor_apply, "vault doctor apply shape")
            status, doctor_decision, _ = request("POST", "/system/vault-doctor/apply", {"decisions": [{"groupId": "missing", "keepPath": "/missing"}]}, token="test-session")
            expect(status == 200 and "summary" in doctor_decision, "vault doctor decision tolerance")

            status, spec, _ = request("GET", "/swagger/json")
            expect(status == 200 and spec["openapi"] == "3.1.0", "swagger json without auth")
            expect("/http-requests/{id}/runtime" in spec["paths"] and "/imports/apply" in spec["paths"], "swagger spec paths")
            expect("get" in spec["paths"]["/snippets"] and "patch" in spec["paths"]["/notes/{id}"], "swagger spec methods")
            # MCP surface
            def mcp(method, params=None, token="test-integration", expect_status=200):
                payload = {"jsonrpc": "2.0", "id": 1, "method": method}
                if params is not None:
                    payload["params"] = params
                status, body, _ = request("POST", "/mcp", payload, token=token)
                expect(status == expect_status, f"mcp {method} status {status}")
                return body

            def mcp_call(name, arguments=None, token="test-integration"):
                body = mcp("tools/call", {"name": name, "arguments": arguments or {}}, token=token)
                expect("result" in body, f"mcp call {name} result")
                content = body["result"].get("content", [])
                expect(bool(content), f"mcp call {name} content")
                text = content[0]["text"]
                try:
                    parsed = json.loads(text)
                except json.JSONDecodeError:
                    parsed = text
                return body["result"], parsed

            status, body, _ = request("POST", "/mcp", {"jsonrpc": "2.0", "id": 1, "method": "ping"}, token="bad")
            expect(status == 401, "mcp rejects bad integration token")

            initialized = mcp("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "verify", "version": "0"}})
            expect(initialized["result"]["serverInfo"]["name"] == "massCode", "mcp initialize serverInfo")
            expect(initialized["result"]["protocolVersion"] == "2025-03-26", "mcp protocol echo")

            listed = mcp("tools/list")
            tool_names = [tool["name"] for tool in listed["result"]["tools"]]
            expected_tools = {
                "search", "get_item", "list_structure", "create_snippet", "create_note",
                "update_snippet", "update_note", "trash_item", "get_note_links", "list_items",
                "create_folder", "update_folder", "delete_folder", "move_items", "restore_item",
                "list_http_collections", "list_http_requests", "create_http_collection",
                "create_http_request", "execute_http_request", "update_http_request",
                "preview_http_request", "list_http_history", "get_http_history",
            }
            expect(expected_tools.issubset(set(tool_names)), "mcp tool registry completeness")
            expect(len(tool_names) == 24, "mcp tool count")

            _, search_result = mcp_call("search", {"query": "Plugin", "type": "snippet"})
            expect(search_result["items"] and search_result["items"][0]["type"] == "snippet", "mcp search snippets")
            expect("hasMore" in search_result and "nextOffset" in search_result, "mcp search pagination fields")

            _, structure = mcp_call("list_structure", {"space": "code"})
            expect("folders" in structure and "tags" in structure, "mcp list_structure shape")

            _, created = mcp_call("create_snippet", {
                "name": "MCP Created", "content": "fn main() {}", "language": "rust",
                "tags": ["mcp", "Verify"],
            })
            snippet_id = created["id"]
            if not (created.get("contentRevision") and sorted(created.get("createdTags", [])) == ["Verify", "mcp"]):
                raise AssertionError(f"mcp create_snippet result: {json.dumps(created)[:400]}")

            _, fetched = mcp_call("get_item", {"type": "snippet", "id": snippet_id})
            expect(fetched["contents"][0]["value"] == "fn main() {}", "mcp get_item fragment content")
            expect(fetched["contentRevision"] == created["contentRevision"], "mcp revision stability")

            result, updated = mcp_call("update_snippet", {
                "id": snippet_id, "expectedRevision": created["contentRevision"],
                "patch": {"name": "MCP Renamed", "fragment": {"content": "fn updated() {}"}},
            })
            expect(not result.get("isError") and updated["name"] == "MCP Renamed", "mcp update_snippet")
            expect(updated["contentRevision"] != created["contentRevision"], "mcp revision rotation")

            conflict, conflict_body = mcp_call("update_snippet", {
                "id": snippet_id, "expectedRevision": created["contentRevision"],
                "patch": {"name": "Stale"},
            })
            expect(conflict.get("isError") and conflict_body["code"] == "CONFLICT", "mcp stale revision conflict")

            _, note_created = mcp_call("create_note", {"name": "MCP Note", "content": "See [[MCP Renamed]]"})
            note_id = note_created["id"]
            _, links = mcp_call("get_note_links", {"id": note_id})
            expect(links["outgoing"] and links["outgoing"][0]["type"] == "snippet", "mcp note outgoing link type")
            expect(links["outgoing"][0]["status"] == "resolved" and links["outgoing"][0]["id"] == snippet_id, "mcp note link resolution")

            _, items = mcp_call("list_items", {"space": "code", "tag": "mcp"})
            expect(any(item["id"] == snippet_id for item in items["items"]), "mcp list_items tag filter")

            _, folder = mcp_call("create_folder", {"space": "code", "name": "MCP Folder"})
            folder_id = folder["id"]
            _, moved = mcp_call("move_items", {"space": "code", "ids": [snippet_id], "folderId": folder_id})
            expect(moved["results"][0]["ok"] is True, "mcp move_items")

            not_empty, not_empty_body = mcp_call("delete_folder", {"space": "code", "id": folder_id})
            expect(not_empty.get("isError") and not_empty_body["code"] == "FOLDER_NOT_EMPTY", "mcp delete non-empty folder")

            _, before_trash = mcp_call("get_item", {"type": "snippet", "id": snippet_id})
            expect(before_trash["folderId"] == folder_id, "mcp move_items applied folder")
            _, trashed = mcp_call("trash_item", {"type": "snippet", "id": snippet_id, "expectedRevision": before_trash["contentRevision"]})
            expect(trashed["trashed"] is True, "mcp trash_item")
            _, restored = mcp_call("restore_item", {"type": "snippet", "id": snippet_id})
            expect(restored["contentRevision"], "mcp restore_item revision")
            _, after_restore = mcp_call("get_item", {"type": "snippet", "id": snippet_id})
            expect(after_restore["isDeleted"] == 0, "mcp restored item active")

            _, collection = mcp_call("create_http_collection", {"name": "MCP Collection"})
            collection_id = collection["id"]
            _, collections = mcp_call("list_http_collections")
            expect(any(item["id"] == collection_id for item in collections), "mcp collections tree")

            _, request_created = mcp_call("create_http_request", {
                "name": "MCP Request", "url": "https://example.test/api", "method": "POST",
                "folderId": collection_id, "bodyType": "json", "body": "{\"a\": 1}",
                "headers": [{"key": "X-Test", "value": "1"}],
            })
            mcp_request_id = request_created["id"]
            _, request_items = mcp_call("list_http_requests", {"folderId": collection_id})
            expect(any(item["id"] == mcp_request_id for item in request_items["items"]), "mcp list_http_requests folder")

            _, request_detail = mcp_call("get_item", {"type": "http_request", "id": mcp_request_id})
            expect(request_detail["body"] == "{\"a\": 1}", "mcp http detail body")

            http_updated_result, http_updated = mcp_call("update_http_request", {
                "id": mcp_request_id, "expectedRevision": request_detail["contentRevision"],
                "patch": {"url": "https://example.test/v2"},
            })
            expect(not http_updated_result.get("isError") and http_updated["contentRevision"] != request_detail["contentRevision"], "mcp update_http_request")

            _, preview = mcp_call("preview_http_request", {"id": mcp_request_id})
            expect(preview["url"] == "https://example.test/v2", "mcp preview resolved url")
            expect("body" not in json.dumps(preview.get("auth", {})), "mcp preview masks auth")

            _, history = mcp_call("list_http_history", {})
            expect("items" in history and "hasMore" in history, "mcp history list shape")


            print("api verification passed")
        finally:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.wait(timeout=3)


if __name__ == "__main__":
    main()
