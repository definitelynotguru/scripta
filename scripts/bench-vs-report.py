#!/usr/bin/env python3
"""Merge massCode search-profile JSONs, scripta-vs JSON, startup/memory data
into the comparison table for docs/benchmarks-vs-masscode.md."""
import json
import glob
import sys


def median(values):
    values = sorted(values)
    n = len(values)
    if n % 2:
        return values[n // 2]
    return (values[n // 2 - 1] + values[n // 2]) / 2


def load_mc(pattern):
    rows = {}
    memory = {}
    for f in sorted(glob.glob(pattern)):
        d = json.load(open(f))
        for r in d["rows"]:
            key = f"{r['space']}/{r['scenario']}"
            rows.setdefault(key, []).append(r["durationMs"])
    return rows


def load_scripta(path):
    d = json.load(open(path))
    rows = {}
    startups = []
    rss_start = []
    rss_search = []
    for run in d["runs"]:
        startups.append(run["startupMs"])
        rss_start.append(run["rssAfterStartMb"])
        rss_search.append(run["rssAfterSearchMb"])
        for r in run["rows"]:
            if r.get("error"):
                continue
            key = f"{r['space']}/{r['scenario']}"
            rows.setdefault(key, []).append(r["durationMs"])
    return rows, startups, rss_start, rss_search


def fmt(values):
    if not values:
        return "n/a"
    med = median(values)
    if len(values) > 1:
        return f"{med:.1f} ({min(values):.1f}\u2013{max(values):.1f})"
    return f"{med:.1f}"


def main():
    mc = load_mc("/tmp/mcbench-1000/search-mc-*.json")
    sc, startups, rss_start, rss_search = load_scripta(sys.argv[1] if len(sys.argv) > 1 else "/tmp/scripta-1000-release.json")
    keys = sorted(set(mc) | set(sc), key=lambda k: (k.split('/')[0], k))
    print("| operation | massCode ms, median (range) | scripta ms, median (range) |")
    print("| --- | ---: | ---: |")
    order = ["first-all", "repeat-all", "selective", "no-hit", "list-all", "edit", "after-edit", "after-edit-repeat"]
    for space in ("snippets", "notes"):
        for scenario in order:
            key = f"{space}/{scenario}"
            if key not in mc and key not in sc:
                continue
            print(f"| {key} | {fmt(mc.get(key, []))} | {fmt(sc.get(key, []))} |")
    print()
    print(f"scripta startup ms: {fmt(startups)}  rss start: {fmt(rss_start)} MB  rss after search: {fmt(rss_search)} MB")


if __name__ == "__main__":
    main()
