# Benchmarks

Measured performance of the storage engine, search, semantic ranking, and the
REST/MCP API, plus the method to reproduce every number. All figures come from
this machine (Linux x86_64, debug binary for API numbers, release-profile for
criterion benches). Treat them as order-of-magnitude baselines, not promises.

## How to run

Core engine benches (criterion, release profile):

```bash
cargo bench -p scripta-core --bench vault_bench
```

API latency benches (launches the binary under xvfb against a synthetic
100-snippet vault, 50 iterations per operation):

```bash
cargo build -p scripta
python3 scripts/bench-api.py
```

## Core engine numbers

Synthetic vaults: each snippet carries two fragments of about 2 KB of
code-shaped text.

| operation | size | time |
| --- | --- | --- |
| vault open/scan | 100 snippets | 4.4 ms |
| vault open/scan | 500 snippets | 23.1 ms |
| vault open/scan | 1000 snippets | 49.7 ms |
| create snippet + fragment | 100-snippet vault | 13.7 ms |
| create snippet + fragment | 1000-snippet vault | 14.6 ms |
| update snippet metadata | 500-snippet vault | 3.9 ms (2.0 ms before fsync) |
| content search, matching term | 100 snippets | 0.28 ms |
| content search, no match | 100 snippets | 0.20 ms |
| content search, matching term | 1000 snippets | 3.5 ms |
| content search, no match | 1000 snippets | 2.2 ms |
| semantic rank, 2000 documents | in-memory index | 4.8 ms (18.9 ms before borrowed ranking) |

Vault scanning scales linearly at roughly 50 µs per snippet (one markdown file
read plus parse per snippet). Search now scales linearly at roughly 3 µs per
snippet after the normalization fix below.

Durability note: mutation benches include `fsync` of the payload and parent
directory, added after the first run. It costs about 2 ms per write on this VM.
That is the correct tradeoff for a vault entrusted with user files: a crash can
no longer surface a zero-length or truncated file at the final path.

## What the first benchmark run caught

The initial measurement showed content search at 8.5 ms for 100 snippets and
89.8 ms for 1000 — about 90 µs per snippet per query. The cause: every query
ran Unicode NFD normalization and a fresh string allocation over each snippet's
full haystack, and rebuilt that haystack once per search term.

The fix keeps exact normalization semantics but fast-paths pure-ASCII input
(NFD decomposes ASCII to itself and carries no combining marks, so
normalization is exactly lowercasing) and builds the haystack once per snippet
per query. Measured improvement:

| case | before | after | speedup |
| --- | --- | --- | --- |
| content term, 100 snippets | 8.5 ms | 0.28 ms | 30x |
| no match, 100 snippets | 8.4 ms | 0.20 ms | 43x |
| content term, 1000 snippets | 89.8 ms | 3.5 ms | 26x |
| no match, 1000 snippets | 87.2 ms | 2.2 ms | 40x |

## API latency numbers

Debug binary, 100-snippet vault created through the API itself.

| operation | p50 | p95 |
| --- | --- | --- |
| REST list folders | 13.7 ms | 13.9 ms |
| REST list snippets | 16.2 ms | 16.6 ms |
| REST get snippet | 13.8 ms | 14.0 ms |
| REST create snippet | 20.5 ms | 23.6 ms |
| MCP list items | 26.1 ms | 28.2 ms |
| MCP search vault | 2.7 ms | 2.7 ms |

The flat 13-14 ms floor on every REST read is architectural, not load-dependent:
each REST request reopens the vault from disk (`with_vault` in api.rs), paying a
full directory scan plus parse per request. MCP search is fast because it runs
against a different access path. The remedy is the planned shared vault service:
one set of vault instances per process, shared by the desktop UI, REST, and MCP
behind a serialized mutation coordinator, with external-change folding through
the existing fingerprint watcher. That refactor is tracked as part of the
architecture program; these numbers are its baseline.

## Regression tracking

Rerun both suites after storage or search changes and compare against this
table. When a number moves more than about 20 percent, the diff that moved it
should either explain the cost or come with a fix.
