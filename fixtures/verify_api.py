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
            status, body, _ = request("PATCH", f"/snippets/{snippet_id}", {"isDeleted": 1}, token="test-session")
            expect(status == 200, "snippet trash update")
            status, body, _ = request("DELETE", "/snippets/trash", token="test-session")
            expect(status == 200 and "1 snippet(s) deleted" in body["message"], "empty trash")

            status, created, _ = request("POST", "/snippets", {"name": "Permanent API"}, token="test-session")
            permanent_id = created["id"]
            status, body, _ = request("DELETE", f"/snippets/{permanent_id}", token="test-session")
            expect(status == 200 and body["message"] == "Snippet deleted", "snippet deletion")
            status, _, _ = request("GET", f"/snippets/{permanent_id}", token="test-session")
            expect(status == 404, "deleted snippet absence")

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

            status, body, _ = request("GET", "/system/storage-vault-path", token="test-session")
            expect(status == 200 and body["vaultPath"] == str(vault), "system vault path")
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
