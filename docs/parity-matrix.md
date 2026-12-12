# massCode v6 parity matrix

Source of truth: massCode `6.4.0` in `/home/ubuntu/repos/massCode`, especially `src/renderer/router/index.ts`, `src/renderer/components`, `src/main/api/routes`, `src/main/ipc/handlers`, and the official reference screenshots copied into `docs/reference/`.

Status legend:

- **missing** — no meaningful implementation yet
- **partial** — visible or functional slice exists, but behavior is not 1:1
- **ported** — behavior and storage semantics match closely enough for ordinary use
- **verified** — ported and covered by behavior or scripted UI verification

This document is intentionally exhaustive at feature-area granularity. It will become more detailed as implementation reaches each seam.

## Reference visual targets

| Area | Reference |
| --- | --- |
| Code space | ![Code reference](reference/code-home.png) |
| Notes space | ![Notes reference](reference/notes-home.png) |
| HTTP space | ![HTTP reference](reference/http-home.png) |
| Math notebook | ![Math reference](reference/math-home.png) |
| Drawings | ![Drawings reference](reference/drawings-home.png) |
| Command palette | ![Command palette reference](reference/command-palette-search.png) |
| JSON diff tool | ![JSON diff reference](reference/devtools-json-diff.png) |

## Application shell

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Space rail | 54 px left rail with Code, Notes, HTTP, Math, Drawings, Tools; settings at bottom; active icon tile; cloud/semantic/support status affordances | **partial**: native left rail with all six spaces/settings and active tiles exists; exact width, cloud/semantic/support affordances missing |
| Route preservation | Active space and notes subroute persist in `store.app`; restored on launch | **partial**: active space/workspace state persists through Scripta UI state; exact notes subroute restoration missing |
| Layout modes | `all-panels`, `list-editor`, `editor-only`; panel widths/heights persisted | **partial**: space-scoped code/notes/HTTP modes exist, command-palette layout commands and Cmd/Ctrl+B primary-sidebar toggle persist, and panel widths persist; native View-menu items/accelerators and exact per-space panel ratio restoration missing |
| Resizable panels | Sidebar/list/editor drag handles with minimum widths and persisted dimensions | **partial**: drag/double-click reset exists and dimensions persist across restarts |
| Native menus | Electron application/context menus, edit roles, platform shortcuts | **missing** |
| Deep links | `masscode://goto?snippetId=...` and related navigation | **missing** |
| Tray/dock/window state | Window bounds, devtools state, dock badge sources | **missing** |
| Auto updates | Update preferences, release notes toast, update checks | **missing** |
| Localization | i18next locale files and runtime locale switching | **missing** |
| Themes | built-in light/dark plus community themes, custom editor themes | **missing** |
| Command palette | fuzzy search across spaces/content/commands, recent/use-frequency ranking, keyboard navigation | **partial**: Cmd/Ctrl+K modal searches snippets, notes, HTTP requests, drawings, tools, spaces, and create/import/preference/HTTP-navigation commands, contextual snippet/note/HTTP create fallbacks (including URL-aware HTTP creation), keyboard navigation, jump execution, vault-scoped persisted recents/usage boosting, duplicate suppression, `>` command mode, and `@code`/`@notes`/`@http` scopes with exact tag/folder filter tokens; exact upstream frecency/grouped sections/action panel, semantic search, cloud-download handling, token suggestions/scoped-home rows, contextual runner/request-settings commands, and exact upstream positioning/detail missing |
| Toaster/dialogs | sonner-style toast notifications, modal forms, confirmation dialogs | **partial** through ad-hoc status text only |
| Donation/support prompts | usage milestone tracking and supporter flows | **missing** |

## Code snippets space

### Navigation and library

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Library rows | Inbox, Favorites, All Snippets, Trash with counts and icons | **partial**: all modes and live inbox/favorites/all/trash counts exist; trash emptying exists without confirmation parity |
| Folder tree | nested folders, expansion state, custom icons/emoji/uploaded icons, drag/drop, context menus, create/rename/delete | **partial**: nested tree/expansion/create/rename/delete/default-language context actions exist; center-drop folder nesting plus before/after reordering move real directories/subtrees and normalize sibling order indexes; hover highlighting and delayed expansion exist; multi-folder drag, precise upstream drop chrome, and custom icons are missing |
| Tags | tag rows, counts, selection, context operations | **partial**: selection, delete context action, and live nondeleted-snippet counts exist |
| Sorting | created/updated/name with ASC/DESC per content type | **partial**: created/updated/name cycling and ascending/descending toggle are persisted and reorder the virtual list; exact upstream menu/control placement and per-content-type independence missing |
| Content counts | library counts endpoint behavior and trash/inbox/favorites semantics | **partial** in core queries, not full UI parity |
| Import dialog | VS Code, Raycast, SnippetsLab, GitHub Gist import preview/apply | **partial**: file picker and drag/drop review/apply dialog, auto-detection, command-palette source entries, nested folders/tags/descriptions/multi-fragments, warnings, unique names, and public-Gist URL parsing/fetch path exist; exact localized warning taxonomy, live Gist proof, and upstream AI-import reporting hooks remain missing |
| Cloud download state | placeholder/pending download rows and lazy content materialization | **missing** |

### Snippet list

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Header search | context-sensitive placeholder (`Search in TypeScript`), 200 ms debounce, clear button, new button, arrow-key navigation, Escape | **partial**: context placeholder, 200 ms debounce, clear, Ctrl/Cmd+N, arrow navigation and Escape exist |
| Virtual list | normal rows 61 px and compact rows 37 px, virtual scrolling, stable selected scroll restoration | **partial**: virtual rows exist with normal 61px rows and persisted compact 37px rows for snippets/notes; exact stable selected scroll restoration missing |
| Row content | name, language, folder context, formatted date, cloud icon, selected/multi-selected/highlighted/focused states | **partial** |
| Multi-select | shift/cmd selection, bulk favorite/delete/restore/drag | **partial**: shift/cmd selection and bulk favorite/trash/restore/permanent-delete exist; dragging a selected row drags the whole multi-selection |
| Context menu | favorite/unfavorite, duplicate, copy content/link, reveal in file manager, delete/restore | **partial**: favorite, duplicate, copy, reveal, trash/restore/permanent delete and destructive confirmation dialogs exist |
| Drag/drop | drag one or multiple snippets into folder tree rows | **partial**: dragging one or multi-selected snippets into folders/Inbox moves the real Markdown files; dragging a deleted snippet onto a folder restores it there as upstream does; hover expansion and drop-position chrome are missing |
| Keyboard deletion | platform delete shortcut only when list item focused | **partial**: focused list rows support Delete/Backspace plus Up/Down navigation; focus restoration after deletion is approximate |

### Snippet editor

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Editor header | snippet title inline rename, tags, description, fragment tabs and tools | **partial**: rename, tags/chips/suggestions, description, fragment rename/delete and tools exist; multi-select and previews are missing |
| Fragments | multiple fragments, create/delete/reorder, labels, languages, active fragment persistence | **partial**: create/edit/select/delete/rename/drag reorder exist; active index and layout/selection state persist in `.masscode/ui-state.json` |
| Code editor | CodeMirror 6 with line numbers, syntax highlighting, bracket matching/close, history, multiple selections, tab indentation, search, wrap, active line, font settings | **partial**: multiline `TextEdit` with line numbers and Rune syntax highlighting; advanced editing/search/font settings are missing |
| Autosave | debounced content queue with stale-update protection and flush lifecycle | **partial**: 500 ms debounce, retry backoff and close/quit flush exist; per-snippet/per-fragment queues and stale-update protection are missing |
| Content search | Cmd/Ctrl+F panel, match count/index, next/previous, editor highlighting and scrolling | **partial**: case-insensitive Unicode search, count/current index, match highlighting, Enter/Shift+Enter, arrow cycling, and Escape/close exist; exact center-scroll margin behavior is approximate |
| Markdown preview | split/resizable rendered preview for markdown fragments | **missing** |
| Code image | configurable rendered code image export/copy | **partial**: massCode-style preview with dark/light mode, five exact gradient choices, optional background, resizable width, traffic-light frame, line numbers, syntax highlighting, and PNG/SVG file export exist; upstream direct clipboard copy, edge-only resize handles, exact font/wrapping preferences, DOM-faithful rendering, and AI bridge actions are missing |
| JSON visualizer | object/array graph visualization with node layout/dialog info | **partial**: JSON fragments expose a visualizer toggle and render object/array nodes in insertion order with nested-object edges, upstream-style object/array cards, primitive summaries, left-to-right tree layout, pan/zoom, invalid-JSON and primitive-root states, click-to-inspect node dialogs with syntax-highlighted read-only JSON, and explicit copy actions; fit/lock controls, PNG/SVG export, exact dagre layout, node dragging, and AI bridge actions are missing |
| Image drop | drop image into markdown fragment, copy asset into vault, insert Markdown link | **partial**: dropping a PNG/JPEG/GIF/WebP/SVG/AVIF/BMP file onto a Markdown fragment copies it into the vault root `assets/` with a random URL-safe id and inserts massCode-compatible `![name](./assets/id.ext)` Markdown at the caret; MIME-sniffing exactness, multi-file behavior, and cloud-placeholder handling are approximate |
| Editor footer | language, cursor line/column, selection and formatting controls | **partial**: searchable full language picker and cursor position exist; selection/formatting controls are missing |
| Formatting | Prettier-powered formatting where supported | **missing** |
| AI integration | composer/context/diff/edit review/actions | **missing** |

## Markdown Vault compatibility

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Snippet files | `.md` frontmatter plus `## Fragment:` sections in real folders | **verified** for core fixture behavior |
| State metadata | `.masscode/state.json` ids/counters/folder UI/index metadata | **partial** compatible shape, including folder expansion/default language; not full upstream scanner/cache semantics |
| Folder metadata | `.meta.yaml` with display metadata | **partial**: rename/open/default-language persist; custom icons are missing |
| Inbox/trash | hidden `.masscode/inbox` and `.masscode/trash` | **verified** |
| External changes | watcher-driven incremental reload and conflict handling | **partial**: manual reload only |
| Vault doctor | duplicate ids, merge markers, invalid frontmatter scan/preview/apply safe fixes | **partial**: Storage settings scan previews duplicate ids, merge markers, invalid frontmatter, missing folder metadata, unregistered files, conflicted-copy warnings, and math/environment state issues while malformed files no longer prevent vault access; non-destructive safe repairs are implemented, but explicit duplicate-id winner decisions are implemented, but merge-conflict resolution UI, exact upstream status rows, cloud placeholders, notes asset migration, secret remapping, and result-row lifecycle are missing |
| Multi-space vault | `code`, `notes`, `http`, `drawings`, `math` spaces coexist under one vault | **partial**: code, notes, and HTTP coexist in massCode-compatible flat space directories |
| Cloud placeholders | iCloud/cloud placeholder detection and download orchestration | **missing** |

## Notes space

| Feature area | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Notes library | inbox/favorites/all/trash, nested folders, tags, counts, custom folder metadata | **partial**: inbox/favorites/all/trash with counts, nested folders, tag rows/filtering, and compatible `.meta.yaml` folder metadata exist; context menus now create/rename/delete nested folders, reveal folders, export folder static sites, collapse/expand folders, and set/remove emoji folder icons; notes and folders can be dragged into/across folders with massCode-style before/after/center folder positioning; material/Lucide/upload icon pickers, multi-select drag/drop, and exact picker workflows are missing |
| Import | Obsidian Markdown folder picker preview/apply | **partial**: recursive `.md`-only folder collection (symlink-safe, paths relative to selected root), preview counts/folders/tags/warnings, explicit apply, nested physical folders, frontmatter tag extraction, invalid-frontmatter/wiki-link/local-asset warnings, `.excalidraw.md` exclusion, unique names, and note selection after apply; exact localized warning presentation and asset migration missing |
| Notes list | search, sorting, tasks state, context operations, multi-select | **partial**: debounced search, 61px rows, folder/date metadata, selection, note/task creation with persisted create kind, favorite, trash/restore exist; task rows have completion checkboxes, priority flags, due/overdue labels, and Tasks/Today/Upcoming/Completed library rollups; compact rendering uses upstream-shaped single-line rows; createdAt/updatedAt/name sorting with persisted direction and Shift/Cmd multi-select bulk favorite/trash/restore/delete/drag actions exist; context operations now include favorite, task/note conversion, reveal, copy content/link, duplicate, trash/restore/permanent delete, and HTML/PDF export |
| Markdown editor | raw/live-preview/preview modes, typography, tables, callouts, images, tasks, fenced code, Mermaid, drawings embeds | **partial**: inline tag chips support adding/creating/removing note tags with immediate Markdown frontmatter persistence plus lowercase-substring autocomplete, mouse selection, ArrowUp/ArrowDown cycling, Enter/Escape handling, and two-step Backspace deletion;  persisted Raw/Live Preview/Preview mode selection exists in the upstream footer position; Raw uses configurable separate body/code typography, indentation/optional line numbers, and Markdown syntax decorations, Live Preview editably conceals heading/emphasis/link/list/quote/fence markup outside the caret line with width limiting, renders display-only table widgets with wrapping-aware height reservations and Mermaid block widgets and local image/drawing embeds with click-to-source editing, opens drawing embeds on Ctrl/Cmd-click, projects callout title markers, and Preview uses rendered Rune Markdown with modifier-gated delayed internal-link hover previews, clickable task checkboxes, local image/drawing embeds, plain-click drawing navigation, and native Mermaid diagrams; clipboard PNG paste writes massCode-compatible notes assets and inserts image Markdown; remote HTTP(S) and data-URL images render through bounded app-side fetching/decoding; the editor context menu implements massCode's Format/Paragraph/Insert groups with block/line/list/inline transformations plus Ctrl/Cmd+B/I/E/K and Ctrl/Cmd+Shift+S/H shortcuts, and its source-aware Table submenu implements row/column insertion/deletion plus alignment; upstream nested editable table-cell/grid interactions, row/column gutters, direct table-widget cell menus, live-link hover previews, full Excalidraw/theme rendering, exact syntax-tree inline formatting/clearing behavior, exact callout styling, exact Mermaid.js behavior, and full mode parity are missing |
| Internal links | `[[note]]` parsing, picker, planned links, previews, creation source, backlink rewrites | **partial**: existing `[[note]]` references render as accent pill links through a source-preserving Rune input transform, Ctrl/Cmd-clicking opens targets while plain clicks do not navigate, missing targets create planned notes or snippets, planned HTTP requests use massCode's root `Inbox` HTTP collection, and the picker searches snippets, HTTP requests, and notes with mouse/keyboard selection and upstream-style typed or folder-qualified insertion; the Links inspector has massCode summary counts, status/space filters, grouped linked/planned/missing/external rows, aliases, occurrence counts, reveal cycling, external open actions, and Ctrl/Cmd planned-link activation with source validation plus title focus/selection; backlink rewrites run after note rename/move, folder path changes, and collision-introducing creation, including alias preservation, snippet shadowing, bare-link promotion, and path normalization; creation-source metadata, exact upstream disambiguation/reveal behavior, deferred/cloud rewrite queues, editable-mode hover integration, and remaining folder-context edge cases are missing |
| Inspector | outline, links, annotations, properties/tags, width persistence | **partial**: collapsible inspector with persisted Outline/Links/Annotations tabs exists; outline and annotations parse/reveal headings/callouts, and Links now follows upstream grouping/filtering rather than Scripta-specific backlinks/YAML sections; upstream-shaped inspector resizing with a 240px minimum, workspace-dependent maximum, and persisted width is implemented; outline rows now support cursor-following active tracking, collapse/expand, and drag reordering/nesting with descendant-preserving Markdown rewrites plus collapsed-position remapping; annotations use upstream sentence-case type groups/filters, icons, border-separated rows, wrapped summaries, and separate locate actions, with a fixed help footer and tab-specific help popover content; exact upstream tree presentation, three-line clamp ellipsization, popover collision/animation details, and upstream metadata properties/tags fidelity are missing |
| Dashboard | stats, activity heatmap, recent notes, graph preview, top-linked notes, configurable widgets | **partial**: overview stats, Monday-aligned 53-week activity heatmap, recent notes, graph preview, top-linked notes, persisted widget visibility controls, and an all-hidden empty state are implemented with upstream-shaped cards; upstream popover styling, navigation-history integration, and async loading/error states are missing |
| Graph | force-directed note graph, links, navigation, persistence | **partial**: massCode-shaped compact/full force-directed world layout, accent neighborhoods, clickable node navigation, node dragging, hover metadata, drag panning, pointer-anchored wheel zoom, fitted weighted-focus viewport calculation, and viewport reset exist; live continuous d3-force simulation/reheat behavior, node release physics, viewport persistence, and exact label collision suppression are missing |
| Presentation | Markdown slide presentation mode, keyboard navigation, laser pointer | **partial** — full-height Markdown preview presentation exists with previous/next note navigation, zoom controls, fullscreen toggle, close action, arrow-key navigation, and a laser-pointer overlay; upstream loading/stale-state handling, native bridge controls, and exact presentation typography are missing |
| Mindmap | markmap rendering and navigation | **partial** — Markdown headings/lists convert into a native Rune Mermaid mindmap with zoom controls and SVG/PNG save dialogs; upstream markmap parser fidelity, collapse/expand interactions, native export bridge, and exact visual styling are missing |
| Export | note HTML/PDF export, notes folder static-site export, rendered artifact export | **partial**: note context-menu export writes styled standalone HTML and paginated PDF through native Rust, including frontmatter, tables/tasks, internal links, valid managed notes assets as data images, supported drawing previews, and renderer-generated Mermaid previews; folder context-menu export writes a static HTML site with per-note pages, index/folder navigation, breadcrumbs, rewritten internal links, an external client-side search asset, renderer-generated Mermaid previews, portable raster managed assets under `assets/images`, portable drawing previews under `assets/drawings`, and safe inline SVG assets; PDF generation rasterizes embedded images into the document; export warnings/dialogs, strict unresolved-asset failures, upstream's atomic staging/rename and cloud-preparation flow, exact search extraction/scoring/runtime and styling behavior, full Excalidraw object rendering, exact Mermaid.js output, and exact browser print layout are missing |
| Tasks | task metadata, due-date cleanup, dashboard integration, dock badge source | **partial**: tasks use compatible `type`/`status`/`priority`/`due` frontmatter; library filters implement Tasks/Today/Upcoming/Completed semantics; rows expose completion state/priority/due metadata; the detail editor exposes typed status/priority popup pickers and due editing; manual cleanup moves completed tasks to trash with positional undo, trash emptying permanently deletes notes, preferences expose Never/1d/7d/30d automatic cleanup plus cleanup-now, and startup/hourly scheduling is implemented; a calendar-grid due picker with adjacent-month days/month navigation, short-month/year caption selectors, and clearing is implemented; exact shadcn visual details, undo conflict/rename semantics, dashboard rollups, dock badge integration, and long-running scheduler validation are missing |

## HTTP space

| Feature area | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Sidebar | collections/folders/tree, unfiled, trash, favorites filter, environments, runner, import | **partial**: collections/tree rows with disclosure, context actions, request drag/drop, inbox/favorites/all/trash, search, creation, active environments, and collection overview/config panel; rename UI absent; OpenAPI/Postman import and collection runner entry implemented |
| Requests | CRUD, duplicate/move/trash/restore, descriptions, variables, runtime state | **partial**: Markdown-backed create/select/edit URL/body/description, method cycling, favorite/trash/restore/permanent delete, duplicate, drag moves, context menus, massCode-style cURL/request-link clipboard actions, variable interpolation storage, autosaved massCode-style request-name editing with file rename; sibling-name validation/import runtime state absent |
| Request editor | method/URL, params, headers, auth inheritance, body types, GraphQL, scripts, assertions, extraction, settings | **partial**: method/URL/body/description UI plus editable query/header rows, bearer/basic/API-key auth fields including inherit mode, structured URL-encoded/multipart form rows with file mode, structured GraphQL query/operation/variables editing plus GraphQL/binary body transport, editable extraction/assertion rule rows, pre/post script editors, and runtime YAML viewing; structured collection editors, validation detail, and protocol-version editing absent |
| Runtime | send/cancel, streaming response, timings, size, status, cookies, redirects, certificate behavior, proxy transport | **partial**: worker-thread ureq execution, status/headers/body capture, interpolation, duration/size in history, runtime timeout/redirect/response-size/certificate-verification/URL-encoding controls, collection/header/auth/variable inheritance, merged data-only extractions/assertions with volatile session variables, sandboxed synchronous pre/post JavaScript through Rune PsychoScript with scoped trust/destination protection, manual redirect hops with massCode method/header policy, validated GraphQL envelopes with response-state classification, exact automatic/manual Cookie merging, and vault-scoped automatic cookie jars persisted outside the vault; cancellation/streaming/proxy/protocol-version controls absent |
| Response panel | body preview, headers, cookies, tests, script results, history snapshots, wrap/preview format | **partial**: generated request preview tab with persisted line wrapping, massCode-style status/time/size metadata, inner Test Results/Body/Headers tabs, read-only syntax-highlighted line-numbered body viewer with persisted wrapping, header copying, parsed response-cookie rows, basic vault cookie-jar inspection/delete/clear, persisted history list, assertion/extraction result rows, and compact script test/write results; exact grouping/collapsible result presentation and cookie domain grouping absent |
| Runner | collection runs, step ordering, runtime groups, cancellation, persisted results | **partial**: massCode-shaped prepare-then-start snapshots, recursive `createdAt`/`orderIndex` step ordering, websocket exclusion, 500-step validation, drag reordering before start, recursive collection execution, shared script/runtime execution, massCode-style pass/fail classification, progressive per-request rows with compact script/runtime result groups, stop-on-failure default plus continue control, between-step cancellation, statuses/durations, history persistence, and async UI completion implemented; true in-flight cancellation, retries, live upstream polling/adoption, exact visual grouping, and run disposal semantics missing |
| Environments | scoped variables/secrets, active environment, inheritance, inspector interpolation, encrypted local secrets | **partial**: active environment selection, creation, rename, confirmed deletion, editable nonsecret rows, Rune secure password inputs, OS-keychain secret key storage hooks, nonsecret/secret interpolation, history/copy redaction, and runtime-extracted volatile session variables; secret inheritance/inspector absent and Linux headless keychain availability is platform-dependent |
| Settings | global transport defaults, request overrides, cookie jar controls, interface behavior | **partial**: global/default and request timeout/max-response/max-redirect/follow-redirect/original-method/auth-forwarding/referer settings apply, default request preview format/line wrapping/auto-switch-to-response/history-limit preferences persist, and automatic vault-scoped cookie persistence and per-request jar disablement exist; protocol-version controls missing |
| History | per-request history list, request/response snapshot inspection, retention limits | massCode `.history` index and full request/response snapshot persistence, per-request retention limits (`off`/10/20/50/100) with snapshot pruning, list UI, and an upstream-shaped snapshot dialog with Request/Response tabs |
| Import/export | OpenAPI/Postman/Bruno preview/apply and generated client snippets | **partial**: unified multi-file Postman v2.1 collections/environments, OpenAPI JSON/YAML, ZIP archives, and bundled or directory/ZIP Bruno/OpenCollection YAML import auto-detect formats, enforces count/size limits, and creates massCode Markdown folders/requests, examples, auth/query/body/runtime metadata and environments through a review-then-apply dialog with collection/request/environment counts, runtime assertions/script-state review, plaintext-environment notices, warnings, file-drop import, and explicit cancel/apply actions; bottom-panel generated previews cover local `http`, `curl`, `fetch`, and `axios` formats with persisted format preference, interpolation toggle, and automatic-cookie composition; exact archive warning taxonomy and the broader httpsnippet language matrix missing; massCode likewise has no HTTP collection export workflow |
| WebSocket | connect/send/receive frames, socket lifecycle | **partial**: ws/wss connect/disconnect, validated/interpolated query/header/auth handshakes, massCode-shaped message composer persisted in the request body, text/binary receive log with time/byte/truncation metadata, outgoing text sends with variable interpolation and secret-masked display, 1 MiB outgoing/socket message limits, 16 KiB previews, clearable 100-message UI cap with dropped count, close-code/status/error display, environment-change invalidation, collection inheritance, and runner exclusion; exact handshake error taxonomy, write-buffer backpressure, proxy/certificate controls, adoption/session-generation invalidation, history/AI redaction, and exact upstream lifecycle semantics are missing |
| HTTP console | terminal/devtools dock with console, cookies, terminal, preview client tabs | **partial**: massCode-shaped bottom dock and footer with Console/Terminal tabs plus a Cookies dialog, network completion entries, script console logs, filtering/copy/clear, expandable details, a real PTY shell rendered through vt100 with command submit/interrupt/restart, and cookie search/add/delete/clear plus structured field/raw editing with validation and hidden-attribute preservation; direct keystroke/escape-sequence input, terminal selection/copy, resize-aware dimensions, dock resize/maximize/detach, pending network updates, inline per-cell immediate cookie editing, domain grouping and expiry picker, retention caps, and AI-redaction semantics missing |
| AI | proposal/action/check review flows | **missing** |

## Math notebook

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Sheets | multiple sheets, search, sorting, create/edit/delete/select persistence | **partial**: `.state.yaml`-compatible sheets, create/select/rename, sheet search with keyboard selection, createdAt-descending default ordering plus persisted command-palette content sorting by created/updated/name in ascending or descending order, updated-date rows, confirmed permanent deletion, autosave flush before switching/creating, and active-sheet persistence; compact single-line rows and focused-row Delete/Backspace confirmation are implemented; cloud-download pending states and native View-menu integration are missing |
| Math editor | highlighted math input, line numbers, active-line state, horizontal scrolling | **partial**: multiline code editor with 22px line alignment, line-number gutter, and massCode-classified variable/builtin/unit/keyword syntax highlighting; active-line gutter emphasis, exact horizontal scroll synchronization, and upstream textarea overlay behavior are missing |
| Engine | mathjs expressions, units, currency, dates/timezones/calendar operations | **partial**: arithmetic, variables, assignments, constants, common math functions, natural operator aliases, `prev`, percentages, inline/block aggregates, output rounding/formats, calendar arithmetic, and common length/mass/time/volume/digital/temperature/CSS-unit conversions; live currency rates, full timezone database, exact mathjs unit algebra, and locale-aware input parsing are missing |
| Results panel | per-line results, copy actions, numeric total, documentation footer | **partial**: aligned per-line results/errors, click-to-copy rows, numeric total with copy/toggle, locale/decimal-aware number/date presentation, and documentation footer exist; exact mathjs rich result types, pending/currency states, unit-aware total exclusion rules, active-line typography, and scroll synchronization are missing |
| Preferences | locale, decimal places, date format, live fiat/crypto rate refresh | **partial**: persisted locale (15 upstream options), decimal places 0–14, and numeric/short/long date format preferences exist with live previews and are applied to math result/total presentation; live fiat and cryptocurrency rate refreshing are missing |

## Drawings space

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Drawing list | create/select/delete drawings, sorting, active drawing persistence | **partial**: create/select/delete/duplicate/rename, name-sorted `.excalidraw` files, and active drawing persistence across restarts |
| Canvas | Excalidraw scene editing, shapes, freehand, text, images, arrows, zoom/pan | **partial**: freehand, rectangle, ellipse, line, and arrow tools render/edit in a native Rune canvas with Excalidraw-compatible element output and upstream number shortcuts for those tools; text/images/diamond/selection/eraser/zoom/pan missing |
| Persistence | scene files in vault and viewport state in app store | **partial**: massCode-compatible `.excalidraw` JSON files persist freedraw, rectangle, ellipse, line, and arrow elements; viewport state absent |
| Export | PNG/SVG/clipboard and notes embedding/export integration | **partial**: supported scenes export through native save dialogs as bounded SVG and rasterized PNG; notes embed supported scenes in editor preview and standalone/static exports as drawing-preview SVG data images; clipboard export, exact Excalidraw object/theme rendering, and full scene export integration are missing |

## DevTools space

| Feature | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Tool shell | routed tools list, input/output editors, copy/generate actions | **partial**: all 19 tool routes in upstream converter/crypto/web/generator/compare order in a native two-pane workspace with copy/generate actions; route-specific options, grouped navigation headings, persistent input state, per-digest copy controls, rich diff tree, and upstream visual detail missing |
| Text tools | case, Unicode, ASCII/binary, line breaks, slugify, URL encoding | **partial**: implemented as live transformations, exact route options absent |
| Encoding/data | Base64, JSON→YAML/TOML/XML | **partial**: implemented with error reporting; edge-case formatting parity unverified |
| Crypto/generators | hash/HMAC/password/UUID | **partial**: hash covers upstream SHA-1/SHA-224/SHA-256/SHA-384/SHA-512/SHA-3/MD5/RIPEMD-160 outputs and HMAC covers the same digest set with a secret-key input; password and UUID exist; configurable generators and per-digest copy rows missing |
| Inspectors | URL parser, color converter | **partial**: basic host/path/query and hex/RGB/HSL conversion implemented |
| Advanced tools | JSON generator, lorem ipsum, rich JSON diff | **partial**: fixed lorem ipsum generation, schema-driven JSON generation for upstream faker type paths, and recursive JSON diff implemented; upstream field-row editor, faker-data fidelity, count/type controls, rich interactive diff tree, and side-by-side editor layout missing |

## Preferences

| Pane | massCode behavior | Rust + Rune status |
| --- | --- | --- |
| Settings shell | native preferences navigation and persisted settings | **partial**: General/HTTP/Storage/About shell and JSON persistence implemented; full upstream pane structure/localization missing |
| Storage | vault location, cache reset, Vault Doctor scan/fix, sync state | **partial**: vault location display/open and Vault Doctor preview scan implemented; cache reset, merge-conflict resolution UI and manual sync-state controls missing |
| Language | locale selection | **missing** |
| Appearance | theme, light/dark themes, community themes, date format, dock badge | **partial**: snippet description visibility is persisted; themes/date formats/dock badge missing |
| Editor | code font size/family/wrap/tab/highlight/match/prettier settings | **partial**: persisted font size, font family, tab size, and word wrap exist and apply to the snippet editor; active-line highlighting, bracket matching, and Prettier settings/actions missing |
| Notes editor | typography, width, tables, line numbers, indentation | **partial**: upstream defaults and persisted font size/font family/code font family/line height/limit width/wrap tables/line numbers/indent size preferences exist; raw editing applies font size, line height, configurable Tab/Shift+Tab indentation, optional line-number gutter, and Markdown syntax decorations; Live Preview applies body font family and width limiting; exact proportional-font-plus-raw-gutter composition, per-range configured code font, and upstream live-preview table wrapping/horizontal scrolling remain missing |
| Math | locale/decimals/date format | **partial**: persisted locale, decimal places, and date format exist with live previews and apply to math results; live rate settings missing |
| HTTP | transport, history, wrapping, preview default, response focus, certificate validation | **partial**: persisted default timeout/max redirects/follow redirects/certificate verification/URL encoding apply to HTTP execution when requests do not override them; remaining panes/options missing |
| AI | provider/model/key/settings/prompt history | **missing** |
| Semantic search | embedding model/index management/status | **missing** |
| API | local HTTP API port, MCP server enable/edit permissions, integrations token | **partial**: persisted loopback port, enable/disable integration access, SHA-256-token generation/preview/revocation, live authorization updates, and server-status display exist; MCP controls, edit-permission toggles, full upstream navigation placement, and restart-free rebind are missing |
| Updates | auto update setting/version state | **missing** |
| Supporter | license/donation state | **missing** |
| About | version/links/credits | **partial**: basic version/project/vault-format panel exists; upstream links/credits missing |

## API and integration surface

| Surface | Upstream endpoints/capabilities | Rust + Rune status |
| --- | --- | --- |
| Snippet API | list/count/get/create/update/delete/trash/contents/order/tags | **partial**: loopback HTTP routes implement list/count/detail/create/update/permanent delete/trash emptying, content create/update/reorder/delete, snippet tag assignment/removal, physical trash moves, and content-wide/name-only search filtering through the same Markdown Vault core; strict schema validation, cloud placeholders, exact error taxonomy, and async search behavior are missing |
| Folder/tag API | CRUD/tree/count behavior | **partial**: loopback HTTP routes implement folder list/tree/create/update/delete and tag list/create/delete; unmanaged-file inspection, count endpoints, exact hydration/cloud errors, and full validation taxonomy are missing |
| Notes API | full notes/tags/folders/counts/dashboard/graph/tasks/internal-links | **partial**: loopback routes implement note list/count/detail/create/update/content/properties/permanent delete/trash emptying/tag relations/task cleanup plus note-folder tree/CRUD and note-tag create/rename/delete; dashboard/graph/internal-link routes, exact validation/error taxonomy, cloud placeholders, and async search are missing |
| HTTP API | requests/folders/environments/history/import/captures | **partial**: capture creation into the HTTP Markdown space is implemented; request/folder/environment/history/import entity routes are missing |
| System API | vault path/cache reset/vault doctor | **partial**: the loopback vault-path endpoint is implemented; cache reset, Vault Doctor mutation, storage-sync notifications, and remaining system routes are missing |
| MCP server | optional MCP integration with edit permissions | **missing** |
| Browser clipper integration | token-authenticated external capture endpoint | **partial**: CORS-enabled integration-token capture endpoint creates code snippets, notes, and HTTP requests with upstream name resolution/sanitization/source metadata; strict DTO validation, browser-extension UI, and exact cloud/error semantics are missing |
| Semantic search | local embedding index and async semantic search | **missing** |

## Immediate implementation order

1. Rebuild the application shell and code-space visual layout against `reference/code-home.png`.
2. Port snippet list/editor interactions and autosave until the code space is genuinely daily-usable.
3. Extend the core vault model to notes/http/math/drawings spaces without breaking snippet compatibility.
4. Implement devtools first among missing spaces because each tool is small and highly testable.
5. Implement notes persistence/editor, then HTTP runtime, then drawings/math advanced rendering.
6. Track every Rune framework blocker in `docs/rune-issues.md` with a concrete reproduction and proposed upstream issue.
