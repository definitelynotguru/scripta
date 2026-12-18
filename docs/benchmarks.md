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
| REST list folders | 0.52 ms | 0.62 ms |
| REST list snippets | 2.96 ms | 3.04 ms |
| REST get snippet | 0.57 ms | 0.65 ms |
| REST create snippet | 5.81 ms | 25.18 ms |
| MCP list items | 6.20 ms | 6.62 ms |
| MCP search vault | 3.09 ms | 3.18 ms |

The pre-service baseline had a flat 13-14 ms floor on every REST read because
each request reopened the vault from disk. The shared vault service removed
that floor entirely: reads are now sub-millisecond to low-single-digit
milliseconds, and writes pay only their own fsync cost. Snapshot publication
is per-space: measured on the 1000-entry bench corpus, a snippet mutation
rebuilds the vault snapshot (26 ms) but leaves notes (7 ms) and http (8 ms)
snapshots untouched, where the process-wide epoch previously forced all
three after every write.

## Regression tracking

Rerun both suites after storage or search changes and compare against this
table. When a number moves more than about 20 percent, the diff that moved it
should either explain the cost or come with a fix.
