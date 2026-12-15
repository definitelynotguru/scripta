# Architecture

This document describes the application as it exists today and the target
structure the codebase is migrating toward. Sections marked "target" are not
yet implemented; everything else is measured from the current source.

## Current shape

```text
scripta/
  crates/
    scripta-core/   domain engine, 49 modules
    scripta/        Rune desktop shell, REST/MCP server, integrations
  scripts/
    batch-verify.py strict UI regression harness
    bench-api.py    REST/MCP latency benchmark
  docs/
    benchmarks.md   measured performance baselines
    parity-matrix.md feature-by-feature massCode parity state
```

`scripta-core` holds the domain engine: the snippet vault (`vault.rs`,
1,615 lines), notes (`notes.rs`), the HTTP workspace (`http.rs`, 4,595
lines), drawings, math notebooks, semantic search, the AI provider layer,
import/export, and the crash-safe vault relocation engine
(`move_vault.rs`). Its public surface is domain operations: callers ask for
`create_snippet` or `trash_note` and never touch frontmatter, file
placement, id allocation, or atomic writes.

`scripta` is the desktop shell. `main.rs` is 45,235 lines and holds the
`State` struct, every Rune view, and the wiring for every feature. `api.rs`
(4,083 lines) is the REST server, `mcp.rs` (2,647 lines) the MCP interface,
`http_scripts.rs` the JavaScript scripting runtime glue.

## Known structural problems

These are confirmed by source inspection and tracked as remediation work.

1. **The `State` struct is a god object.** Vault data, HTTP workspace
   editors, AI conversations, semantic search state, drawing controls,
   networking channels, and unrelated UI state live in one struct. Features
   couple accidentally because everything can reach everything.
2. **Vault instances are opened per consumer.** The desktop keeps its own
   `Vault`, `NotesVault`, `HttpVault`, and `DrawingsVault`. The REST server
   opens a fresh instance from disk on every request, which costs a measured
   13–14 ms floor per read (see `docs/benchmarks.md`) and means concurrent
   writers exist in one process. Atomic renames prevent torn files and
   revision checks protect the main write paths, but the design does not
   serialize mutations across consumers.
3. **REST and MCP duplicate domain logic.** Roughly 6,700 lines across
   `api.rs` and `mcp.rs` re-implement serialization, validation, revision
   handling, and error mapping per protocol. A behavior fix in one can leave
   the other stale.
4. **API requests process serially on one thread.** A slow HTTP execution
   delays unrelated operations.

## Target shape

### Feature states replace the god object

```rust
struct State {
    vault: VaultState,
    snippets: SnippetState,
    notes: NotesState,
    http: HttpWorkspaceState,
    ai: AssistantState,
    search: SearchState,
    drawings: DrawingState,
    math: MathState,
    settings: SettingsState,
    services: AppServices,
}
```

Each feature state owns its data and transitions. Features become
independently testable and stop reaching across each other. The two-crate
split stays; modularity comes from internal boundaries, not new crates.

### One vault service owns the vaults

A `VaultService` in `scripta-core` owns the canonical `Vault`,
`NotesVault`, `HttpVault`, and `DrawingsVault` instances for the process.
Every consumer — desktop UI, REST, MCP, AI assistant — operates on the same
instances.

The borrow problem drives the design. Read methods like
`snippet(id) -> Option<&Snippet>` cannot return references across a mutex,
so a naive `Arc<Mutex<Vault>>` forces every read into a closure. The service
instead uses copy-on-read snapshots:

- Readers clone an `Arc<VaultSnapshot>` (one atomic increment) and read
  freely for as long as they hold it. No locks during rendering.
- Writers hold a mutation mutex, apply the domain operation to the live
  vault, and publish a fresh snapshot. Mutations are user-paced, so the
  copy cost (low single-digit milliseconds at 1,000 snippets) is invisible.
- External edits on disk fold in through the existing fingerprint watcher:
  the service reloads and republishes, and every consumer converges on the
  same state.
- Relocation is a service operation: move, swap root, reopen, republish.
  The server cannot diverge from the desktop because there is nothing to
  diverge from — one owner exists. (Until the service lands, the server
  resolves the shared root per request, which already prevents the
  split-brain but not the extra scans.)

### Domain operations below the protocols

REST and MCP become thin protocol adapters over shared domain operations
exposed by the service. Validation, revision checks, serialization, and
error taxonomy live once in the operation layer. Protocol modules keep only
what the protocols genuinely differ on: wire formats, status codes, and the
MCP tool schema.

### Bounded concurrency, serialized writes

The request loop becomes a bounded worker pool. Reads parallelize against
snapshots. All vault mutations funnel through the service's single mutation
mutex regardless of which worker received the request, so write ordering is
total and snapshots never fork.

## Migration sequence

Each step must compile, pass the core test suite, and keep the strict UI
regression batch green before the next begins.

1. Introduce `VaultService` with snapshot reads and serialized writes.
   Migrate the REST/MCP server first — small, bounded surface, immediate
   removal of the per-request rescan floor. `docs/benchmarks.md` verifies
   the win.
2. Migrate desktop vault access to the service. This is the large step:
   roughly 150 call sites move from direct instance access to snapshot
   reads. Feature states are extracted as they are touched, starting with
   the ones the review named.
3. Extract the shared domain-operation layer and delete the duplicated
   REST/MCP logic onto it.
4. Replace the single-threaded request loop with bounded concurrency.
5. Decompose `main.rs` into cohesive view modules along feature-state
   lines, then `api.rs`, `mcp.rs`, and `http.rs` equivalently.

## Verification contract

- `scripts/batch-verify.py` requires each fixture's own final mark. A
  snapshot file alone never counts as a pass.
- Benchmarks in `docs/benchmarks.md` regenerate with `cargo bench
  -p scripta-core --bench vault_bench` and `python3 scripts/bench-api.py`.
  Movement beyond 20 percent must be explained in the commit that causes
  it.
- Vault mutations fsync payload and directory before returning. Relocation
  is staged, checksum-verified, journaled, and resumable after a crash.
- Supply chain: the ONNX Runtime is pinned by sha256 digest, the embedding
  model repository by revision, and update downloads verify against the
  release checksum manifest.
