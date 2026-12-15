#!/usr/bin/env python3
"""Scripta side of the scripta-vs-massCode benchmark comparison.

Mirrors the scenario set of massCode's scripts/benchmark/search-profile.cjs
against the same vault bytes: first-all, repeat-all, selective, no-hit,
edit and after-edit, plus list-all latency, startup time and RSS memory.

Usage: python3 scripts/bench-vs-masscode.py --vault <masscode-bench-vault> [--passes 3]

Differences from the massCode harness, stated honestly:
- massCode measures its API handler in-process; scripta is measured over the
  real loopback HTTP server (sub-millisecond overhead, but included).
- massCode hydrates/indexes lazily inside the first search; scripta scans the
  vault at startup and per API request. Both are the real user-facing cost of
  each architecture.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import urllib.error

TOKEN = "bench-token"


def api(method, path, body=None, raw=False):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        f"http://localhost:4321{path}",
        data=data,
        method=method,
        headers={
            "Authorization": f"Bearer {TOKEN}",
            "Content-Type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=60) as response:
        payload = response.read()
    return payload if raw else json.loads(payload)


def rss_mb(pid):
    total = 0.0
    # include all children (scripta is single-process, but be safe)
    pids = [pid]
    try:
        children = open(f"/proc/{pid}/task/{pid}/children").read().split()
        pids += [int(c) for c in children]
    except Exception:
        pass
    for p in pids:
        try:
            for line in open(f"/proc/{p}/status"):
                if line.startswith("VmRSS:"):
                    total += int(line.split()[1]) / 1024.0
        except Exception:
            pass
    return total


def measure(fn):
    start = time.perf_counter()
    result = fn()
    return (time.perf_counter() - start) * 1000, result


def run_pass(vault_src, binary, pass_index):
    tmp = tempfile.mkdtemp(prefix="scripta-vsbench-")
    home = os.path.join(tmp, "home")
    vault = os.path.join(tmp, "vault")
    os.makedirs(home)
    shutil.copytree(vault_src, vault)
    env = dict(os.environ)
    env["HOME"] = home
    env["MASSCODE_VAULT"] = vault
    env["SCRIPTA_API_TOKEN"] = TOKEN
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

    subprocess.run(["pkill", "-x", "scripta"], capture_output=True)
    time.sleep(0.3)
    launched = time.perf_counter()
    proc = subprocess.Popen(
        ["xvfb-run", "-a", os.path.abspath(binary)],
        env=env,
        stdout=open(os.path.join(tmp, "app.log"), "w"),
        stderr=subprocess.STDOUT,
    )
    rows = []
    try:
        deadline = time.time() + 60
        while time.time() < deadline:
            try:
                api("GET", "/folders")
                break
            except Exception:
                time.sleep(0.2)
        else:
            raise RuntimeError("API never came up")
        startup_ms = (time.perf_counter() - launched) * 1000
        rss_after_start = rss_mb(proc.pid)

        # wait until the library is fully visible, matching the massCode
        # harness's incomplete-library guard
        expected = seed_count(vault)
        deadline = time.time() + 120
        complete = False
        while time.time() < deadline:
            items = api("GET", "/snippets")
            if len(items) >= expected:
                complete = True
                break
            time.sleep(0.3)
        if not complete:
            raise RuntimeError(f"incomplete library: {len(items)}/{expected}")

        # same scenario set as massCode's search-profile.cjs, per space
        for space in ("snippets", "notes"):
            try:
                ms, result = measure(lambda: api("GET", f"/{space}?search=needle"))
                rows.append({"space": space, "scenario": "first-all", "durationMs": ms, "count": len(result)})
                ms, result = measure(lambda: api("GET", f"/{space}?search=needle"))
                rows.append({"space": space, "scenario": "repeat-all", "durationMs": ms, "count": len(result)})

                items = api("GET", f"/{space}")
                first_name = items[0]["name"]
                ms, result = measure(lambda: api("GET", f"/{space}?search=" + urllib.parse.quote(first_name)))
                rows.append({"space": space, "scenario": "selective", "durationMs": ms, "count": len(result)})
                ms, result = measure(lambda: api("GET", f"/{space}?search=editedsearchsentinelxyz"))
                rows.append({"space": space, "scenario": "no-hit", "durationMs": ms, "count": len(result)})

                ms, result = measure(lambda: api("GET", f"/{space}"))
                rows.append({"space": space, "scenario": "list-all", "durationMs": ms, "count": len(result)})

                target = items[0]
                sentinel = "editedsearchsentinelxyz"
                if space == "snippets":
                    full = api("GET", f"/snippets/{target['id']}")
                    fr = full["contents"][0]
                    new_value = fr["value"] + "\n" + sentinel
                    edit_fn = lambda: api("PATCH", f"/snippets/{target['id']}/contents/{fr['id']}", {"value": new_value})
                else:
                    full = api("GET", f"/notes/{target['id']}")
                    new_value = full["content"] + "\n" + sentinel
                    edit_fn = lambda: api("PATCH", f"/notes/{target['id']}/content", {"content": new_value})
                ms, _ = measure(edit_fn)
                rows.append({"space": space, "scenario": "edit", "durationMs": ms})
                ms, result = measure(lambda: api("GET", f"/{space}?search=" + sentinel))
                rows.append({"space": space, "scenario": "after-edit", "durationMs": ms, "count": len(result)})
            except Exception as error:
                rows.append({"space": space, "scenario": "error", "durationMs": 0, "error": str(error)})

        rss_after_search = rss_mb(proc.pid)

        return {
            "pass": pass_index,
            "startupMs": startup_ms,
            "rssAfterStartMb": rss_after_start,
            "rssAfterSearchMb": rss_after_search,
            "rows": rows,
        }
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except Exception:
            proc.kill()
        # xvfb-run does not propagate termination to the app; an orphaned
        # process keeps port 4321 and the next pass measures the zombie.
        subprocess.run(["pkill", "-x", "scripta"], capture_output=True)
        time.sleep(0.5)
        shutil.rmtree(tmp, ignore_errors=True)


def seed_count(vault):
    # count snippet markdown files under code/
    count = 0
    code = os.path.join(vault, "code")
    for root, _dirs, files in os.walk(code):
        count += sum(1 for f in files if f.endswith(".md"))
    return count


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--vault", required=True)
    parser.add_argument("--passes", type=int, default=3)
    parser.add_argument("--binary", default="target/debug/scripta")
    parser.add_argument("--output", default=None)
    args = parser.parse_args()

    runs = []
    for i in range(args.passes):
        print(f"pass {i + 1}/{args.passes}...", file=sys.stderr)
        runs.append(run_pass(args.vault, args.binary, i))
    report = {"binary": args.binary, "vault": args.vault, "runs": runs}
    out = args.output or "scripta-vs-masscode.json"
    json.dump(report, open(out, "w"), indent=2)
    # print a compact table
    scenarios = ["first-all", "repeat-all", "selective", "no-hit", "list-all", "edit", "after-edit"]
    print(f"{'space/scenario':<22} " + " ".join(f"pass{i+1}".rjust(9) for i in range(len(runs))))
    for space in ("snippets", "notes"):
        for scenario in scenarios:
            cells = []
            for run in runs:
                row = next((r for r in run["rows"] if r["scenario"] == scenario and r.get("space") == space), None)
                cells.append(f"{row['durationMs']:9.1f}" if row else "      n/a")
            print(f"{space + '/' + scenario:<22} " + " ".join(cells))
    print(f"{'startup':<14} " + " ".join(f"{r['startupMs']:9.0f}" for r in runs))
    print(f"{'rss-start MB':<14} " + " ".join(f"{r['rssAfterStartMb']:9.0f}" for r in runs))
    print(f"{'rss-search MB':<14} " + " ".join(f"{r['rssAfterSearchMb']:9.0f}" for r in runs))
    print(f"report written to {out}")


if __name__ == "__main__":
    sys.exit(main() or 0)
