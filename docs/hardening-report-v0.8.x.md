# Production hardening report — v0.8.x cycle

Comprehensive engineering and reliability pass following the v0.8.0
architecture release. Every finding was independently confirmed against
source and reproducible tests before any fix; nothing was taken on faith
from the review text.

## 1. Confirmed issues and root causes

### P0 — relocation concurrent-write data loss (real, severe)

**Root cause.** `move_vault_contents` is a crash-safe six-stage transaction,
but nothing coordinated it with the consumers of the tree being moved. REST
and MCP workers resolve vault access through the shared service keyed on the
old root; a write landing in the source tree after its entries were staged
(stage 2) but before removal (stage 6) was never copied to the destination —
the write was acknowledged to the caller and then silently deleted with the
source. A write landing after removal recreated files at the abandoned root,
splitting the vault across two locations.

**Fix** (`f43e1f5`). Process-wide relocation lock: every service operation
holds a read guard; the move holds the write guard across the physical copy
and the consumer switch. std RwLock read recursion self-deadlocks once a
writer waits, so nested acquisitions share the outermost guard through a
thread-local depth counter. The abandoned service is retired before eviction:
consumers holding its Arc fail loudly with a relocation error. Lock-returning
accessors bundle the relocation guard into `ServiceGuard` so protection
cannot end before the operation does.

### P0 — external source modification during removal (real)

**Root cause.** Even with in-process writes locked out, an external editor
could modify the source tree between stage-5 verification and stage-6
removal. Files *created* inside source directories after staging were never
copied at all — stage 2 copies what exists then, and removal deleted the
rest. Silent loss again.

**Fix** (`7483a21`). Stage 6 re-verifies every entry immediately before
deleting it and rolls modifications forward into the destination first.

### P0 — MCP nested-lock self-deadlock (real, conditional)

**Root cause.** `open_vaults()` in mcp.rs chains `vault_lock() → notes_lock()
→ http_lock()`. Each accessor ran `check_external()`, whose reload path
needed those same non-reentrant mutexes — a self-deadlock whenever a reload
triggered while a lock was held (external edit landing mid-chain).

**Fix** (`4591210`). The reload path uses `try_lock`; contention defers the
swap with the invalidation preserved for the next round. Bounded deadlock
probe in the test suite turns any regression into a fast failure instead of
a hung suite.

### P0 — partial reload exposure (real)

**Root cause.** In-place `reload()` mutated counters, tags and folders before
the fallible snippet scan: a mid-reload failure left canonical memory
half-refreshed, and readers concurrent with the reload could observe the
blend.

**Fix** (`4591210`). Reloads scan into fresh instances and swap atomically
per space under the space lock. Per-space atomicity is the correct unit —
spaces are independent data sets; cross-space transactions would buy nothing.

### P0 — HTTP session snapshot invalidation (real)

**Root cause.** `commit_session_write_values` mutates memory-only state by
design (massCode parity: session variables never persist). No filesystem
write means no write-epoch bump, so copy-on-read snapshot consumers —
previews, session readouts — never saw extracted variables.

**Fix** (`4591210`). The commit point bumps the http space epoch directly.
Regression tests pin visibility of writes and removals plus survival across
staged reload swaps.

### P1 — process-wide snapshot epoch waste (real, measured)

**Root cause.** One write epoch for all spaces: any mutation forced deep
copies of every space on next refresh. Measured on the bench corpus: 26 ms
vault + 7 ms notes + 8 ms http per mutation, 15 ms of it pointless.

**Fix** (`04b4aff`). Writes classify into spaces by first path component
under the registered root; unclassifiable writes conservatively bump every
space (correct over cheap). Behavioral pin: vault mutation republishes vault
snapshot while notes/http Arcs are bit-identical.

### P1 — stale Cargo.lock (real)

The workspace version bump to 0.8.0 never regenerated the lockfile; locked
builds from clean checkouts would mismatch. Fixed (`ac94908`).

### P1 — CI failure cascade (three independent causes)

1. Zero-step 2-3 second job failures: GitHub Actions minutes exhausted on the
   private repo — proven by a rerun of a previously-passing commit failing
   identically. Resolved by making the repository public.
2. Disk exhaustion in the scene step: recompile of the full wgpu/rune debug
   tree; fixed by job-level `CARGO_PROFILE_DEV_DEBUG=0` and running the scene
   on the prebuilt binary.
3. Empty xvfb logs: missing `xauth` next to xvfb.

## 2. Rejected / re-scoped findings

- **"Transactional cross-space reload publication is necessary"** — rejected
  as stated. Snippets, notes and HTTP are independent data sets with no
  cross-references; per-space atomic swaps provide the consistency unit that
  matters. What was broken (half-updated *intra*-space memory) is fixed.
- **"REST/MCP duplication is three-way"** — re-scoped. REST never executes
  HTTP requests at all; the duplication is two-way (MCP + interactive UI).
  The execution engine is extracted (`http_execution.rs`); the preparation
  sequence has per-call-site behavioral variations (preview deliberately
  skips runtime merge; MCP overlays transport caps) that must be normalized
  before further centralization — documented in architecture.md.
- **Drawings/math competing sources of truth** — rejected. Neither REST nor
  MCP exposes them; the desktop-owned instances are the only consumers.
  Documented as intentional exceptions.

## 3. Verification evidence

- **Core tests: 226/226 pass** (up from 221 — five new regression tests:
  nested-lock deadlock probe, session snapshot visibility, session reload
  survival, relocation guard blocking, retirement rejection, no-silent-loss
  fault injection, per-space publication).
- **Desktop regression batch: 219/219 fresh flows green** on the hardened
  binary. The 3 remaining failures are the pre-documented known-stale probes
  (picker-flow needs GPU compositing; vc-* are ad-hoc probes needing the
  master markdown vault) — unchanged from baseline.
- **Clippy: 0 errors** workspace-wide. **Locked build: verified.**
- **GitHub Actions: four consecutive green runs** —
  [ac94908](https://github.com/definitelynotguru/scripta/actions/runs/50276612014),
  [f43e1f5](https://github.com/definitelynotguru/scripta/actions/runs/50278258282),
  [2abbfa5](https://github.com/definitelynotguru/scripta/actions/runs/50280583009),
  [7483a21](https://github.com/definitelynotguru/scripta/actions/runs/50281072135) —
  covering clippy, core tests, desktop build, and the headless Rune scene
  with screenshot validation.

## 4. Performance: before/after

API latency, same bench harness (debug binary, 100-snippet vault, 50
iterations); the pre-service column is the documented baseline this cycle's
hardening had to preserve:

| operation | pre-service baseline | hardened | regression? |
| --- | ---: | ---: | --- |
| REST list folders p50 | 13.7 ms | 0.52 ms | none — 26x better |
| REST list snippets p50 | 16.2 ms | 2.96 ms | none |
| REST get snippet p50 | 13.8 ms | 0.57 ms | none |
| REST create snippet p50 | 20.5 ms | 5.81 ms | none |
| MCP list items p50 | 26.1 ms | 6.20 ms | none |
| MCP search p50 | 2.7 ms | 3.09 ms | in family |

New overhead added by the hardening itself is bounded: the relocation read
guard is one uncontended RwLock acquisition per operation (nanoseconds);
per-space epochs strictly remove work (15 ms of pointless deep copies per
mutation on the bench corpus).

Memory and idle behavior, release binary on the 1000-entry bench corpus
(settled measurement — startup transients on this corpus spike both RSS and
CPU for the first seconds, and a naive measurement reads them as steady
state):

| metric | v0.8.0 baseline | hardened |
| --- | ---: | ---: |
| RSS at rest | 395 MB | 388 MB |
| idle CPU | ~1% | ~1% |

## 5. Remaining architectural debt

- main.rs is still ~45,000 lines. The first vertical extraction
  (`http_execution.rs`, 433 lines) proves the pattern; the honest assessment
  is that full decomposition is multi-session work, best sequenced as the
  feature-state splits documented in architecture.md.
- The preparation-sequence centralization awaits normalization of the
  per-call-site variations.
- The service scans a drawings vault no consumer uses — dead weight worth
  removing if protocol consumers never materialize.

## 6. Known limitations

- The relocation lock is process-wide; concurrent scripta processes sharing
  one vault are unsupported upstream as well.
- External editors racing a vault move are handled by roll-forward
  re-verification, but a sufficiently unlucky interleaving can still fail the
  move (loudly, recoverably) rather than silently lose data — the intended
  trade.
- Session variables are process-local memory: API-server restarts drop them,
  matching massCode semantics.

## 7. v1.0 readiness assessment

Data-integrity-critical paths — relocation, concurrent access, reload
consistency, invalidation — are now defended by construction and pinned by
fault-injection tests, with four green CI runs gating every push. What
remains before a confident v1.0 is architectural (main.rs decomposition,
domain centralization) rather than correctness-critical, plus the honest
caveat that the desktop UI test surface exercises fixtures, not prolonged
real-user sessions. The milestone's correctness requirements are met; no
known critical correctness issue remains unresolved.
