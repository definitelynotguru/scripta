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

`scripta` is the desktop shell, decomposed into cohesive modules.
`main.rs` (~3,100 lines) keeps only the `State` struct definition, the core
service accessors, the view root, event entry points, and `main()`.
Everything else lives in feature modules: render layers (`sidebar`,
`snippet_list_ui`, `editor_render`, `editor_chrome`, `notes_ui`,
`note_links`, `notes_detail_ui`, `note_editor_ui`, `http_ui`,
`drawings_ui`, `settings_ui`, `devtools_ui`, `overlays_ui`, `ai_panel_ui`,
`markdown_render`, `syntax_highlight`, `theme`), behavior-preserving
`impl State` action splits (`notes_actions`, `http_actions`,
`snippets_actions`, `drawings_actions`, `settings_actions`, `math_actions`,
`ai_actions`, `vault_actions`, `semantic_actions`, `pickers_actions`,
`palette_actions`, `devtools_actions`, `misc_actions`, `nav_actions`,
`menu_actions`), infrastructure (`poll_loop`, `tool_logic`, `seed_data`,
`http_execution`), the REST server (`api.rs`), the MCP interface (`mcp.rs`),
and the JavaScript scripting runtime glue (`http_scripts.rs`).

Change detection is write-attributed. Every engine write travels through one
durable atomic-write helper, which stat-records what it wrote and tags
whether the write happened inside a vault-service operation
(`writetrack.rs`). The service walks the vault tree at most once a second
and diffs against its baseline: changes explained by its own writes are
ignored (memory is already correct, so rescanning would be pure waste),
anything else, external editors or desktop-UI writes, forces an in-place
reload. The tree walk descends into `.masscode/`, the hidden directory that
holds the actual snippet and note content; before this was fixed, content
edits were invisible to change detection everywhere.

## Known structural problems

These are confirmed by source inspection and tracked as remediation work.

1. **The `State` struct is a god object — being dismantled.** The behavior
   and render layers are fully decomposed into feature modules, and the
   struct-field split is well underway: sixteen feature states extracted so
   far (`HttpUiState` 146 fields, `NotesUiState` 51, `DrawingsUiState` 38,
   `AiUiState`, `ToolsUiState`, `DiffUiState`, `MathUiState`,
   `SemanticUiState`, `UpdateUiState`, `CommunityUiState`, `PaletteUiState`,
   `SearchUiState`, `TagsUiState`, `PickerUiState`, `FragmentsUiState`,
   `NavUiState`), taking the struct from 466 fields to ~150. What remains is
   the long tail of smaller clusters (notes-graph, json-visualizer,
   code-image, settings editors) plus the genuinely core fields. Cross-feature
   coupling is now visible as compile-time module dependencies rather than
   hidden inside one struct.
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

**Status, measured where applicable:**

- Step 1 landed in v0.7.0 with one deliberate deviation: REST/MCP
  operations execute inside mutex-guarded closures on the canonical
  instances instead of reading snapshots. Protocol operations are
  short-lived, so closure execution is simpler and sufficient there;
  snapshots remain the design for the UI render loop, which cannot hold
  a lock across a frame. The measured win is in
  `docs/benchmarks-vs-masscode.md`: the 150 ms per-request rescan floor
  is gone, and selective/no-hit/after-edit search now tie or beat
  massCode. The trigram index landed with it: u64-packed tokens,
  signature-based incremental maintenance, build cost moved into the
  startup warmup. The snapshot-clone cost the review asked to benchmark
  before committing measured 15-32 ms over the 63 MB corpus, acceptable
  for user-paced mutations; Arc-per-entry structural sharing is the
  documented upgrade path if mutation rates outgrow it.
- Step 2 (desktop migration) is underway: the snippet space is fully
  migrated (commit 7586f5f) — the desktop no longer owns a private
  `Vault`; reads come from per-frame copy-on-read snapshots and writes
  funnel through the service. Notes and HTTP spaces migrate next with
  the same pattern. Step 3 (domain-operation extraction) remains. The
  REST/MCP deduplication that matters most already happened with step 1:
  one vault lifecycle, one engine, one durability path. What remains
  duplicated is parameter mapping and wire shaping for two genuinely
  different protocol formats.

  Invariant the migration relies on: a write through the service bumps
  the write epoch, so the next snapshot publication rebuilds. Code that
  writes and then reads snapshot state within the same tick must refresh
  snapshots in between (`refresh_snapshots`, or the `refresh_visible` /
  `refresh_after_vault_mutation` funnels that already call it); per-frame
  refreshing in `poll` alone leaves one frame of staleness. The demo
  seeding path is the canonical example.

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
   Done for `main.rs` (December 18): 43,688 lines down to ~3,100 across
   twenty-eight feature modules, verified by the full regression suite at
   every step. The struct-field split into independent feature states and
   the `api.rs`/`mcp.rs` equivalents remain.

## REST/MCP domain centralization (audit outcome, December 18)

Audited for the centralization roadmap item. Findings:

1. **Content-revision hashing was genuinely duplicated and divergent** —
   REST hashed serde_json's insertion-ordered output while MCP hashed a
   key-sorted canonical form. With `preserve_order` enabled workspace-wide,
   REST revision values silently depended on macro key insertion order.
   Both protocols now share `scripta_core::json_canon::canonical_sha256`.
2. **The remaining apparent duplication is protocol-shaped, not domain
   duplication.** REST mirrors massCode's upstream API surface (a
   compatibility requirement): thin create paths, massCode wire shapes.
   MCP is a richer agent protocol: thick creates with fragments/tags,
   partial-create recovery envelopes, revision validators. Both already
   funnel through the same engine domain operations
   (`vault.create_snippet`, `NotesVault` mutations, the VaultService
   serialized-write path) — that service layer IS the centralized domain
   operations the review called for. Forcing the two protocol surfaces
   into shared wire-shaping helpers would couple two deliberately
   different contracts without removing real duplication.

## Single-consumer stores: drawings and math (audit outcome)

Audited after the desktop migration: `MathNotebook` and the desktop-owned
`DrawingsVault` instance are the only consumers of their data — neither REST
nor MCP exposes math or drawings operations, so there is no competing source
of truth and no cross-consumer staleness. They stay desktop-owned as an
intentional exception: migrating them onto the service would buy nothing
today. The service does scan a drawings vault at construction for future
protocol parity; if protocol consumers never materialize, that scan is dead
weight worth removing. External edits to math/drawings files are picked up
on vault reopen rather than live — acceptable for single-consumer stores,
worth revisiting if collaboration becomes a feature.

The HTTP execution path duplication is two-way, not three-way as first
scoped: REST never executes requests, only MCP (`mcp_execute_http_scripted`)
and the interactive UI (`execute_http_job` callers) do. Both now live in
`crates/scripta/src/http_execution.rs`, the first vertical extraction from
main.rs. The remaining preparation sequence (collection resolution,
inheritance merge, runtime merge) is repeated with per-call-site variations
(preview deliberately skips the runtime merge, MCP overlays transport caps);
centralizing it requires normalizing those variations first, which is the
next extraction's design work.

## Step 3 scoping: REST/MCP domain centralization

Measured state after the desktop migration: `api.rs` is 4128 lines with 84
service calls across 81 handler functions; `mcp.rs` is 2739 lines with zero
direct service calls — MCP domain execution lives in `main.rs` helpers
(`mcp_execute_http_scripted` and siblings) because the interactive send path
was the only implementation of collection inheritance, script trust, session
commits, and redacted history when MCP was built. The duplication is therefore
three-way, not two-way: REST handlers, MCP tool handlers, and the interactive
UI paths each carry their own copy of the same domain sequences.

The extraction target is a `domain` module in `scripta-core` with operations
at the granularity the protocols share:

- `send_http_request(service, id, options) -> SendOutcome` — collection
  resolution + inheritance merge, environment secrets, transport caps,
  script trust verification, execution, extraction commits, redacted
  history recording. One implementation behind all three callers; the UI
  keeps only its progress reporting and tab switching.
- Snippet CRUD with the patch validation REST and MCP both reimplement.
- Search with query parsing shared verbatim.

The migration order that keeps the batch green: extract `send_http_request`
first (the worst duplication), move REST onto it, move MCP onto it, then let
the UI call it with its progress hooks. Parameter mapping and wire shaping
stay in the protocol adapters — they are genuinely different formats, not
duplication.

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

## Known flaky test: space_writes_rebuild_only_their_own_snapshot

Observed failing once in CI (run 50353767513, commit 85e74a5) and passing on
re-run and locally. Root cause is in the write-attribution timing window:
when `external_write_since` misfires during the test's mutation window, the
reload path republishes space epochs and the unrelated-space Arc identity
assertion fails. The correct fix is directional: reloads should republish
only spaces whose scanned content actually differs, not every space whose
tree walk moved. CI timing sensitivity (filesystem mtime granularity,
flush ordering) is why it reproduces there and not locally. Not caused by
the GraphQL completion/validation work — pre-existing invalidation edge.
