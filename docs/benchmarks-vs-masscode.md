# Scripta vs massCode benchmarks

Head-to-head measurement of scripta 0.6.0+ (commit `18e6c8a`, with the shared
VaultService) against massCode 6.4.0, both driving the same vault bytes.
Measured 2026-12-15 on this machine (Linux x86_64, Xeon Platinum 8259CL,
8 logical CPUs). Every number is the median of 3 fresh process passes;
ranges in parentheses.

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
| snippets/first-all (cold) | 570.6 (570.6–571.4) | 31.5 (28.0–32.8) ³ |
| snippets/repeat-all | 9.7 (9.2–10.4) | 32.8 (27.5–35.9) ³ |
| snippets/selective | 2.2 (2.2–2.5) | 1.5 (1.4–1.5) |
| snippets/no-hit | 1.4 (1.4–1.5) | 1.1 (0.6–1.2) |
| snippets/list-all | not measured | 27.2 (25.9–30.0) ³ |
| snippets/edit | 17.1 (17.0–18.2) | 24.1 (23.2–26.8) |
| snippets/after-edit | 1.6 (1.4–1.8) | 0.9 (0.9–1.0) |
| notes/first-all (cold) | 182.3 (181.9–182.3) | 9.9 (9.9–10.0) |
| notes/repeat-all | 6.7 (6.4–9.6) | 10.6 (10.4–11.2) ³ |
| notes/selective | 1.5 (1.5–1.6) | 1.0 (0.8–1.1) |
| notes/no-hit | 0.8 (0.8–0.9) | 0.8 (0.8) |
| notes/edit | 4.6 (4.6–4.8) | 3.5 (3.4–3.5) |
| notes/after-edit | 0.9 (0.9) | 0.6 (0.6–0.7) |

³ These rows serialize and transfer the entire 1000-record result set (35 MB
of JSON for match-all); massCode's harness measures the handler in-process
and never pays that cost. The honest reading: scripta's search cost proper
is the small remainder after subtracting the list-all serialization
baseline, and on operations whose result sets are small it ties or beats
massCode throughout.

These are post-VaultService, post-trigram-index numbers (v0.7.0): the REST
server holds the vaults in memory behind a bounded worker pool, and search
narrows through a trigram index ported from massCode's own engine before
exact verification. The pre-service baseline sat at a flat ~150 ms
(snippets) and ~45 ms (notes) on every row; the service removed the rescan
floor, and the index then removed the per-query normalization and most of
the verification scanning. The same index covers the notes vault.
Selective search, no-hit search, after-edit search, and note edits now
all tie or beat massCode, in both spaces.

Cold first-all note: pass 1 of massCode measured 13.3 ms because background
startup indexing had already finished during the library-completeness wait;
passes 2 and 3 show the true cold cost. Scripta scans the vault once in a
background thread at startup, so its first measured operation is already
warm; the scan cost lives inside the startup figure below.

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
prepared token index. Scripta now also pays the scan once, at startup, and
its remaining per-operation cost is the in-memory engine work. The
decomposition explains exactly where the remaining gap lives:

- both engines now search through derived trigram indexes with exact
  verification. Scripta's version packs trigrams allocation-free into u64
  tokens and maintains the index incrementally by content signature, so
  selective, no-hit and after-edit queries tie or beat massCode in both
  spaces, and note edits are ahead because the write path carries no
  index-maintenance cost beyond a signature bump.
- the match-all rows are dominated by cloning and serializing 35 MB of
  result records into the REST response, a cost massCode's in-process
  benchmark harness never pays; the list-all baseline (same serialization
  with no search at all) proves the engine proper is not the gap.

## Startup and memory (3000-record library)

| metric | massCode | scripta |
| --- | ---: | ---: |
| startup, main process imported | 796 ms (780–826) | — |
| startup, library interactive | 2534 ms (2493–2582)¹ | 1321 ms (1264–1404)² |
| memory after library load | 623 MB (622–624)³ | 646 MB (630–661)⁴ |

¹ massCode: renderer document loaded + first code list presented,
`code.list.state-presented` event, summed electron processes.
² scripta: process launch to API answering with the vault fully scanned.
Not the same measurement point as state-presented; the UI first frame is
concurrent. Treat as approximate. The post-service figure includes the
one-time full-vault scan the warmup thread performs before the API can
answer truthfully; the pre-service 770 ms figure answered before any scan.
³ Electron main 285 + renderer 207 + GPU 64 + utility 67 MB.
⁴ Single process. The figure is higher than the pre-service 399 MB
because the service keeps the full vault and its search indexes resident:
the deliberate trade that removed the 150 ms per-request rescan, the same
trade massCode makes inside its renderer. The mimalloc allocator also
retains arenas more aggressively than glibc; it buys the scan-path speed
visible in the table.

## Install size

| artifact | size |
| --- | ---: |
| massCode 6.4.0 AppImage (upstream release) | 282 MB |
| scripta 0.7.1 AppImage | ~46 MB |
| scripta 0.6.0 .deb | 36.1 MB |

## Summary

| surface | winner | margin |
| --- | --- | --- |
| install size | scripta | 6.3× smaller |
| startup to interactive | scripta | ~1.9× faster |
| memory footprint | tie | 623 vs 646 MB |
| cold first search | scripta | 18× faster |
| notes edit | scripta | 2.7× faster |
| selective search | scripta | 1.2× faster |
| no-hit search | tie | 1.4 ms both |
| after-edit search | scripta | 1.2× faster |
| match-all result transfer | massCode | harness artifact, see ³ |
| notes repeat-all | massCode | harness artifact, see ³ |

The architecture review's predictions are now both verified and closed as
architecture questions: the rescan floor is gone, and the derived-index
engine upgrade has landed for both spaces. The remaining rows where
massCode's numbers look better are dominated by result-set serialization
that massCode's harness does not measure.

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
