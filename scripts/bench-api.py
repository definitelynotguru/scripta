#!/usr/bin/env python3
"""REST/MCP latency benchmarks against a running scripta instance.

Launches the debug binary with a synthetic vault, times core API operations
over repeated iterations, and prints percentile latency in milliseconds.
Numbers land in docs/benchmarks.md.
"""
import json
import os
import subprocess
import sys
import tempfile
import time
import hashlib
import shutil
import urllib.request

ITERATIONS = 50


def timed(fn, iterations=ITERATIONS):
    samples = []
    for _ in range(iterations):
        start = time.perf_counter()
        fn()
        samples.append((time.perf_counter() - start) * 1000)
    samples.sort()
    return {
        "p50": samples[len(samples) // 2],
        "p95": samples[int(len(samples) * 0.95)],
        "mean": sum(samples) / len(samples),
    }


def main():
    binary = sys.argv[1] if len(sys.argv) > 1 else "target/debug/scripta"
    tmp = tempfile.mkdtemp(prefix="scripta-bench-")
    home = os.path.join(tmp, "home")
    vault = os.path.join(tmp, "vault")
    os.makedirs(home)
    os.makedirs(vault)
    env = dict(os.environ)
    env["HOME"] = home
    env["MASSCODE_VAULT"] = vault
    env["SCRIPTA_API_TOKEN"] = "bench-token"
    cfgdir = os.path.join(home, ".config", "scripta")
    os.makedirs(cfgdir, exist_ok=True)
    prefs = {
        "apiEnabled": True,
        "apiMcpEnabled": True,
        "apiMcpAllowEdits": True,
        "apiIntegrationsEnabled": True,
        "apiIntegrationsTokenHash": hashlib.sha256(b"mc_benchintegrationtoken").hexdigest(),
    }
    json.dump(prefs, open(os.path.join(cfgdir, "preferences.json"), "w"))

    proc = subprocess.Popen(
        ["xvfb-run", "-a", binary],
        env=env,
        stdout=open(os.path.join(tmp, "app.log"), "w"),
        stderr=subprocess.STDOUT,
    )
    try:
        # wait for the API to accept connections
        deadline = time.time() + 30
        while time.time() < deadline:
            try:
                urllib.request.urlopen(
                    urllib.request.Request(
                        "http://localhost:4321/folders",
                        headers={"Authorization": "Bearer bench-token"},
                    ),
                    timeout=2,
                )
                break
            except Exception:
                time.sleep(0.4)
        else:
            print("API never came up", file=sys.stderr)
            return 1

        def rest(path, method="GET", body=None):
            def call():
                data = json.dumps(body).encode() if body is not None else None
                req = urllib.request.Request(
                    f"http://localhost:4321{path}",
                    data=data,
                    method=method,
                    headers={
                        "Authorization": "Bearer bench-token",
                        "Content-Type": "application/json",
                    },
                )
                urllib.request.urlopen(req, timeout=5).read()
            return call

        def mcp(tool, args):
            def call():
                payload = json.dumps({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": tool, "arguments": args},
                }).encode()
                req = urllib.request.Request(
                    "http://localhost:4321/mcp",
                    data=payload,
                    headers={
                        "Authorization": "Bearer mc_benchintegrationtoken",
                        "Content-Type": "application/json",
                        "Accept": "application/json, text/event-stream",
                        "Origin": "http://localhost:4321",
                    },
                )
                urllib.request.urlopen(req, timeout=8).read()
            return call

        # seed content through the API itself so setup matches real usage
        for index in range(100):
            rest("/snippets", "POST", {"name": f"bench-snippet-{index}", "fragments": [
                {"label": "main", "language": "javascript", "value": "x" * 2000}
            ]})()

        results = {}
        results["rest-list-folders"] = timed(rest("/folders"))
        results["rest-list-snippets"] = timed(rest("/snippets"))
        results["rest-get-snippet"] = timed(rest("/snippets/1"))
        create_counter = {"n": 0}
        def create_once():
            create_counter["n"] += 1
            rest("/snippets", "POST", {"name": f"created-{create_counter['n']}", "fragments": [
                {"label": "main", "language": "javascript", "value": "y" * 2000}
            ]})()
        results["rest-create-snippet"] = timed(create_once)
        results["mcp-list-items"] = timed(mcp("list_items", {"space": "code"}))
        results["mcp-search"] = timed(mcp("search_vault", {"query": "bench"}))

        print(f"{'operation':<24} {'p50 ms':>9} {'p95 ms':>9} {'mean ms':>9}")
        for name, stats in results.items():
            print(f"{name:<24} {stats['p50']:>9.2f} {stats['p95']:>9.2f} {stats['mean']:>9.2f}")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
        shutil.rmtree(tmp, ignore_errors=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
