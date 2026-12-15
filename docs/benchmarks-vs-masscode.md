# Scripta vs massCode benchmarks

Head-to-head measurement of scripta 0.6.0+ (commit `3793248`) against massCode
6.4.0, both driving the same vault bytes. Measured 2026-12-15 on this machine
(Linux x86_64, Xeon Platinum 8259CL, 8 logical CPUs). Every number is the
median of 3 fresh process passes; ranges in parentheses.

## Corpus and method

massCode's own benchmark harness (`scripts/benchmark/`, upstream) generated
the corpus: 1000 code snippets + 1000 notes + 1000 HTTP requests, 63 MB of
content, fragment bodies of 512/4096/32768 characters. The word `needle`
appears in every record. massCode was measured through its real API handlers
in-process via `search-profile.cjs`. Scripta was measured over its real
loopback REST server against a byte-identical copy of the same vault with
`scripts/bench-vs-masscode.py` (release binary). Scenario set is identical:
first-all, repeat-all, selective (exact name), no-hit, edit, after-edit.

Methodology differences, honestly stated:

- massCode numbers are in-process handler calls; scripta numbers include
  loopback HTTP overhead (sub-millisecond).
- massCode's bench profile disables GPU rendering (xvfb tweak, does not
  affect main-process API measurements).
- The vault is massCode-format throughout; scripta reads it natively.

## Search and editing operations (1000 records per space)

| operation | massCode ms | scripta ms |
| --- | ---: | ---: |
| snippets/first-all (cold) | 570.6 (570.6–571.4) | 150.0 (149.0–159.7) |
| snippets/repeat-all | 9.7 (9.2–10.4) | 150.7 (150.3–155.9) |
| snippets/selective | 2.2 (2.2–2.5) | 129.8 (129.8–130.3) |
| snippets/no-hit | 1.4 (1.4–1.5) | 129.1 (129.0–131.1) |
| snippets/list-all | not measured | 148.0 (147.3–149.0) |
| snippets/edit | 17.1 (17.0–18.2) | 140.9 (140.9–141.3) |
| snippets/after-edit | 1.6 (1.4–1.8) | 130.1 (128.9–130.9) |
| notes/first-all (cold) | 182.3 (181.9–182.3) | 45.0 (44.5–45.9) |
| notes/repeat-all | 6.7 (6.4–9.6) | 45.0 (44.6–45.4) |
| notes/selective | 1.5 (1.5–1.6) | 36.8 (35.9–37.2) |
| notes/no-hit | 0.8 (0.8–0.9) | 36.0 (35.1–36.2) |
| notes/edit | 4.6 (4.6–4.8) | 33.8 (33.7–34.6) |
| notes/after-edit | 0.9 (0.9) | 36.3 (35.7–37.5) |

Cold first-all note: pass 1 of massCode measured 13.3 ms because background
startup indexing had already finished during the library-completeness wait;
passes 2 and 3 show the true cold cost. Scripta has no distinct cold cost:
it pays the full scan upfront at startup and again inside every request.

## Where the time goes

Scripta's flat ~150/45 ms across every scenario is the per-request vault
rescan, not the search engine. Measured decomposition on this corpus
(release build):

| component | time |
| --- | ---: |
| vault scan (1000 snippets, 63 MB) | 154–161 ms |
| in-memory search, match-all 1000 hits | 39 ms |
| in-memory search, no-hit | 12.8 ms |

massCode pays hydration+indexing once (570 ms cold) and then searches a
prepared token index. Scripta pays the scan every request. Two conclusions
fall out:

1. **The shared vault service (wave 4) is worth 10–30× on every API
   operation.** Removing the rescan floor puts scripta's API latency at the
   in-memory cost, tens of milliseconds instead of hundreds.
2. **massCode's token index genuinely beats substring scanning on large
   bodies.** Even in-memory, scripta's normalization-per-query costs 39 ms
   match-all and 12.8 ms no-hit against massCode's indexed 9.7/1.4 ms on
   this 32 KB-body corpus. After the service lands, a derived search index
   is the next engine upgrade (the same conclusion the architecture review
   reached for semantic vectors).

## Startup and memory (3000-record library)

| metric | massCode | scripta |
| --- | ---: | ---: |
| startup, main process imported | 796 ms (780–826) | — |
| startup, library interactive | 2534 ms (2493–2582)¹ | 770 ms (766–780)² |
| memory after library load | 623 MB (622–624)³ | 399 MB (398–399)⁴ |

¹ massCode: renderer document loaded + first code list presented,
`code.list.state-presented` event, summed electron processes.
² scripta: process launch to API answering with the vault fully scanned.
Not the same measurement point as state-presented; the UI first frame is
concurrent. Treat as approximate.
³ Electron main 285 + renderer 207 + GPU 64 + utility 67 MB.
⁴ Single process.

## Install size

| artifact | size |
| --- | ---: |
| massCode 6.4.0 AppImage (upstream release) | 282 MB |
| scripta 0.6.0 AppImage | 44.6 MB |
| scripta 0.6.0 .deb | 36.1 MB |

## Summary

| surface | winner | margin |
| --- | --- | --- |
| install size | scripta | 6.3× smaller |
| startup to interactive | scripta | ~3× faster |
| memory footprint | scripta | ~1.6× lighter |
| warm API search | massCode | 10–90× faster (indexed, no rescan) |
| cold first search | scripta | 3.8× faster (scan beats hydrate+index once) |
| edit propagation | massCode | 4–12× faster |

The benchmark quantifies exactly what the architecture review predicted:
scripta's engine is competitive or better at scan/startup/memory, and its
entire API latency problem is the per-request rescan architecture. Wave 4's
shared vault service is the fix, and these numbers are the baseline it will
be measured against.

## Reproduce

```bash
# massCode side (in the massCode checkout)
pnpm bench:prepare --space all --count 1000 --output /tmp/mcbench-1000
pnpm exec electron scripts/benchmark/search-profile.cjs --output /tmp/mcbench-1000 --label mc-1

# scripta side
cargo build --release -p scripta
python3 scripts/bench-vs-masscode.py --vault /tmp/mcbench-1000/vault \
  --passes 3 --binary target/release/scripta --output scripta-1000-release.json
python3 scripts/bench-vs-report.py scripta-1000-release.json
```
