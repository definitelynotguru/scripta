# Rust rewrite playbook

This document distills the Rust replacement case studies that shaped the massCode Rune rewrite. The important pattern is not “Rust is faster”; it is that successful rewrites identify a user-visible invariant, isolate the part of the system that violates it, preserve compatibility through fixtures, and measure the result.

## Case studies

### Zed: rewrite when the platform itself prevents the product promise

Sources:

- [We Have to Start Over: From Atom to Zed](https://zed.dev/blog/we-have-to-start-over)
- [Leveraging Rust and the GPU to render user interfaces at 120 FPS](https://zed.dev/blog/videogame)
- [Introducing Zed](https://zed.dev/blog/beta)

What they accounted for:

- Atom's product vision was not wrong; the implementation platform could not sustain it. Zed kept the product goal and changed the substrate.
- JavaScript object arrays often become pointer chases. Memory layout, allocation behavior, and garbage collection were treated as product constraints, not implementation trivia.
- Electron/DOM relayout and GC pauses made frame timing unreliable. At 120 FPS a frame has only 8.33 ms; average speed is less important than consistently hitting the deadline.
- Zed did not merely port widgets. It built GPUI because no existing web layer gave the needed control. The framework was scoped to what the editor actually rendered rather than arbitrary graphics.
- Tree-sitter mattered because editor features need richer text representations than characters and lines.

Applied here:

- Rune is the native GPU/control point, not an Electron shell around web UI.
- Snippet rows use `virtual_rows`; the UI must not instantiate thousands of rows for large vaults.
- Vault mutation and querying are in Rust data structures rather than JSON-in-renderer objects.
- The first slice prioritizes text editing, list navigation, search, and storage correctness before peripheral features.

### Discord: measure tail behavior and understand the memory model

Source: [Why Discord is switching from Go to Rust](https://discord.com/blog/why-discord-is-switching-from-go-to-rust)

What they accounted for:

- The service was in the hot path and user-facing latency spikes were the concrete problem.
- Go was usually fast, but garbage collection scans of a large long-lived cache caused periodic spikes. Shrinking the cache traded GC cost for database misses.
- Rust's deterministic ownership let evicted cache entries disappear immediately, without a periodic heap scan. That allowed a larger cache and better latency, CPU, and memory behavior.
- Even a basic Rust implementation beat the hand-tuned Go service; profiling then improved it further. Discord did not assume every implementation decision should be copied blindly.

Applied here:

- Storage writes are explicit and atomic; there is no hidden database or GC-managed object graph in the content path.
- The vault can be scanned from disk and external edits are a first-class case because local-first files may change outside the app.
- Performance claims in this repository are limited to measured evidence; no broad speed claim is made from a one-frame startup snapshot.

### Firefox/Stylo: incrementally replace isolated components, then prove compatibility

Sources:

- [Implications of Rewriting a Browser Component in Rust](https://hacks.mozilla.org/2019/02/rewriting-a-browser-component-in-rust/)
- [Boiling the Ocean, Incrementally](https://bholley.net/blog/2017/stylo.html)

What they accounted for:

- Do not rewrite the universe. Replace a component with a clean boundary and a concrete payoff.
- Rust prevents many memory/thread-safety bugs but not correctness bugs. Firefox engineers still reintroduced a known security bug during the rewrite, so tests and specifications remain essential.
- Browser compatibility means preserving many observable quirks, not just the happy path.
- Incremental integration lets the old system remain the answer key while the Rust component matures.

Applied here:

- The first deep component is the Markdown Vault, because it is the user-data boundary and can be tested without UI coupling.
- Existing massCode files are fixtures and the old TypeScript implementation is the answer key for file layout, frontmatter, ids, naming validation, inbox, and trash behavior.
- Behavior tests exercise public `Vault` operations, not private parser implementation details.

### Production C++→Rust rewrite: incremental migration beats parallel reimplementation

Source: [Lessons learned from a successful Rust rewrite](https://gaultier.github.io/blog/lessons_learned_from_a_successful_rust_rewrite.html)

What they accounted for:

- A successful rewrite can preserve the public API and replace one function at a time. New features do not then have to be implemented twice.
- Rust code is not automatically shorter. It often gets slightly larger because errors and encoding checks become explicit; that is a correctness win.
- Rewriting reveals dead code and invalid hidden assumptions, but unsafe interop can preserve or even concentrate undefined behavior. The boundary must shrink over time.
- Cross-compilation, ABI stability, custom allocators, and build integration are real migration costs; “just rewrite it” ignores operational reality.

Applied here:

- The rewrite keeps massCode's storage contract rather than inventing a new one.
- The Rust core is pure safe Rust (`unsafe_code` forbidden), avoiding an unsafe interop layer.
- The vertical slice is deliberately runnable end-to-end so future feature work lands in one codebase, not parallel prototypes.

## Rewrite rules adopted for massCode Rune

1. **Preserve user data before features.** Markdown files, ids, folders, tags, inbox, trash, and names are compatibility surfaces.
2. **Use the old implementation as an oracle.** massCode's TypeScript storage runtime defines expected behavior; deviations need a documented reason.
3. **Build vertical slices.** A small workflow must run end-to-end before broad feature coverage.
4. **Protect frame time.** Keep heavy scanning, parsing, and persistence out of the render path as the app grows; use Rune's background/latest-wins facilities where latency matters.
5. **Test at seams.** Public `Vault` behavior and Rune scene snapshots are more durable than private implementation tests.
6. **Measure, then optimize.** Treat Discord/Zed numbers as motivation, not evidence for this app. Record local evidence in `docs/verification.md`.
7. **Do not copy decisions blindly.** massCode is not Zed or Discord; local-first file compatibility and editing correctness dominate the first migration phase.
8. **Keep the rewrite incremental.** Implement missing massCode capabilities behind the existing `Vault` interface instead of replacing the storage model again.
