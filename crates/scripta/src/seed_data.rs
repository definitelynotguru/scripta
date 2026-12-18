//! Demo vault seeding: snippet/notes/http/math/drawings demo content and the seed orchestrator. Extracted from main.rs.

use rune::*;
use scripta_core::*;

use crate::*;

fn seed_snippet(
    s: &mut State,
    name: &str,
    folder: Option<Id>,
    tag: Option<Id>,
    label: &str,
    language: &str,
    value: &str,
) -> Id {
    let snippet = s
        .service().with_vault(|v| v.create_snippet(name, folder, tag))
        .expect("demo snippet");
    s.svc_vault(|v| v.create_fragment(
            snippet,
            NewFragment {
                label: label.into(),
                language: language.into(),
                value: value.into(),
            },
        ))
        .expect("demo fragment");
    snippet
}

fn seed_notes_demo(s: &mut State) {
    if !s.notes_snap.notes().is_empty() {
        return;
    }
    let development = s
        .service().with_notes(|v| v.create_folder("Development", None))
        .expect("demo notes folder");
    s.svc_notes(|v| v.create_folder("Architecture", None))
        .expect("demo notes folder");
    let devops = s.svc_notes(|v| v.create_tag("devops")).expect("demo notes tag");
    let reference = s.svc_notes(|v| v.create_tag("reference")).expect("demo notes tag");
    let rollout = s
        .service().with_notes(|v| v.create_note("Release Rollout Matrix", Some(development), None))
        .expect("demo note");
    let content = r#"# Release Rollout Matrix

Operational checklist for coordinating the 5.8 release across product, docs, QA, and support.

> [!TODO] Write docs
> Document the remaining release evidence.

> [!WARNING] Check input
> Validate migration warnings before signoff.

This note links directly to [[Release Readiness Review]], [[Feature Rollout Timeline]], [[QA Smoke Test Matrix]], [[Git Workflow Guide]], and [[Weekly Ops Review]].

References: [massCode documentation](https://example.com/masscode-docs) and the [documentation mirror](https://example.com/masscode-docs). Status feed: https://status.example.com/release. Weekly follow-up: [[Weekly Ops Review|ops review]].

## Rollout Owners

| Area | Owner | Status | Next check |
| --- | --- | --- | --- |
| Release branch | Anton | In progress | Confirm final docs commit and tag readiness |
| Notes editor QA | Maya | Review | Verify context menu commands and table editing |
| Demo vault | Sam | In progress | Add realistic notes that show editable tables |
| Website docs | Nina | Review | Check version labels and screenshots before deploy |
| Support copy | Alex | Todo | Prepare short notes for common upgrade questions |

## Daily Metrics

- [x] Notes storage writes plain Markdown
- [x] Task checkboxes toggle the source
- [ ] Backlinks inspector
- [ ] Graph view

## Release Sketch

![release sketch](masscode://drawing/Sketch)
"#;
    s.svc_notes(|v| v.update_note(
            rollout,
            NotePatch {
                description: Some(Some("Operational release checklist".into())),
                content: Some(content.into()),
                tags: Some(vec![devops, reference]),
                ..NotePatch::default()
            },
        ))
        .expect("demo note content");
    for (name, body) in [
        (
            "API integration checklist",
            "# API integration checklist\n\n- [ ] Validate webhook retries\n- [ ] Document token rotation\n",
        ),
        (
            "Review onboarding checklist",
            "# Review onboarding checklist\n\n- [ ] Create first note\n- [ ] Link it to the project index\n",
        ),
        (
            "Ship notes task properties",
            "# Ship notes task properties\n\nstatus: active\n",
        ),
        (
            "QA Smoke Test Matrix",
            "# QA Smoke Test Matrix\n\nCore flows for release validation.\n",
        ),
        (
            "Feature Rollout Timeline",
            "# Feature Rollout Timeline\n\nMilestones and launch gates.\n",
        ),
        (
            "Release Readiness Review",
            "# Release Readiness Review\n\nFinal release gate and owner signoff.\n",
        ),
        (
            "Git Workflow Guide",
            "# Git Workflow Guide\n\nBranch, review, and release-tagging workflow.\n",
        ),
        (
            "Weekly Ops Review",
            "# Weekly Ops Review\n\nRecurring operational review notes.\n",
        ),
    ] {
        let id = s
            .service().with_notes(|v| v.create_note(name, Some(development), None))
            .expect("demo note");
        s.svc_notes(|v| v.update_note(
                id,
                NotePatch {
                    content: Some(body.into()),
                    ..NotePatch::default()
                },
            ))
            .expect("demo note body");
    }
    s.selected_note_folder = Some(development);
    s.notes.library_mode = NoteLibraryMode::All;
    s.selected_note = Some(rollout);
    s.refresh_note_visible();
    s.load_note_editor();
}

fn seed_http_demo(s: &mut State) {
    if !s.http.snap.requests().is_empty() {
        return;
    }
    let store = s
        .service().with_http(|v| v.create_folder("E-commerce store", None))
        .expect("demo HTTP collection");
    let marketing = s
        .service().with_http(|v| v.create_folder("Marketing site", None))
        .expect("demo HTTP collection");
    s.svc_http(|v| v.create_folder("Internal admin", None))
        .expect("demo HTTP collection");
    let mut variables = std::collections::BTreeMap::new();
    variables.insert(
        "baseUrl".to_string(),
        std::env::var("MASSCODE_DEMO_HTTP_BASE")
            .unwrap_or_else(|_| "https://api.masscode.io".into()),
    );
    variables.insert(
        "wsBase".to_string(),
        std::env::var("MASSCODE_DEMO_WS_BASE")
            .unwrap_or_else(|_| "wss://echo.websocket.org".into()),
    );
    s.svc_http(|v| v.create_environment("Demo API", variables))
        .expect("demo HTTP environment");
    s.load_http_environment_editor();
    for (folder, name, method, url, body, description) in [
        (
            store,
            "Products list",
            "GET",
            "{{baseUrl}}/products",
            None,
            "List storefront products with pagination and category filters.",
        ),
        (
            store,
            "Create product",
            "POST",
            "{{baseUrl}}/products",
            Some(
                r#"{
  "name": "Snippet expansion pack",
  "price": 19
}"#,
            ),
            "Create a product in the demo store.",
        ),
        (
            marketing,
            "Campaign metrics",
            "GET",
            "{{baseUrl}}/marketing/campaigns",
            None,
            "Marketing campaign metrics endpoint.",
        ),
    ] {
        let id = s
            .service().with_http(|v| v.create_request(name, Some(folder)))
            .expect("demo HTTP request");
        s.svc_http(|v| v.update_request(
                id,
                HttpRequestPatch {
                    method: Some(method.into()),
                    url: Some(url.into()),
                    headers: Some(vec![
                        HttpKeyValue {
                            key: "accept".into(),
                            value: "application/json".into(),
                            enabled: Some(true),
                            ..HttpKeyValue::default()
                        },
                        HttpKeyValue {
                            key: "x-demo-space".into(),
                            value: "masscode".into(),
                            enabled: Some(true),
                            ..HttpKeyValue::default()
                        },
                    ]),
                    query: Some(vec![HttpKeyValue {
                        key: "limit".into(),
                        value: "25".into(),
                        enabled: Some(true),
                        ..HttpKeyValue::default()
                    }]),
                    body_type: Some(if body.is_some() { "json" } else { "none" }.into()),
                    body: Some(body.map(str::to_string)),
                    description: Some(description.into()),
                    ..HttpRequestPatch::default()
                },
            ))
            .expect("demo HTTP request patch");
        if name == "Products list" {
            // a seeded assertion keeps the demo's Assertions tab non-empty, matching
            // how massCode's own examples document the testing workflow
            let runtime = serde_yaml::from_str(
                "assertions:\n  - name: status ok\n    source: status\n    operator: eq\n    expected: 200\n",
            );
            if let Ok(runtime) = runtime {
                let _ = s.svc_http(|v| v.update_request(
                    id,
                    HttpRequestPatch {
                        runtime: Some(Some(runtime)),
                        ..HttpRequestPatch::default()
                    },
                ));
            }
            s.http.selected = Some(id);
            s.load_http_editor();
        }
    }
    let socket = s
        .service().with_http(|v| v.create_request("Store events", Some(store)))
        .expect("demo websocket request");
    s.svc_http(|v| v.update_request(
            socket,
            HttpRequestPatch {
                protocol: Some(Some("websocket".into())),
                method: Some("GET".into()),
                url: Some("{{wsBase}}/events".into()),
                headers: Some(vec![HttpKeyValue {
                    key: "x-demo-space".into(),
                    value: "masscode".into(),
                    enabled: Some(true),
                    ..HttpKeyValue::default()
                }]),
                description: Some("Realtime store event stream.".into()),
                ..HttpRequestPatch::default()
            },
        ))
        .expect("demo websocket request patch");
    // Deterministic history entry so the history dialog has content on first
    // open: written directly because record_history stamps time-based ids.
    if let Some(first) = s.http.snap.requests().first().map(|request| request.id) {
        let directory = s.svc_http(|v| Ok(v.http_root().to_path_buf())).unwrap_or_default().join(".history").join(first.to_string());
        if std::fs::create_dir_all(&directory).is_ok() {
            let record = serde_yaml::to_string(&vec![scripta_core::HttpHistoryRecord {
                id: 1796991866858,
                request_id: Some(first),
                method: "GET".into(),
                url: "{{baseUrl}}/products".into(),
                status: Some(200),
                duration_ms: 142,
                size_bytes: 1024,
                requested_at: 1796991866858,
                error: None,
                snapshot_file: Some("1796991866858.json".into()),
            }])
            .unwrap_or_default();
            let _ = std::fs::write(directory.join("index.yaml"), record);
            let snapshot = scripta_core::HttpResponseSnapshot {
                status: Some(200),
                headers: vec![scripta_core::HttpKeyValue {
                    key: "content-type".into(),
                    value: "application/json".into(),
                    enabled: Some(true),
                    description: None,
                }],
                body: "{\"products\": []}".into(),
                body_kind: "json".into(),
                truncated: false,
                error: None,
                ..Default::default()
            };
            if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
                let _ = std::fs::write(directory.join("1796991866858.json"), json);
            }
        }
    }
}

fn seed_math_demo(s: &mut State) {
    if !s.math.sheets().is_empty() {
        return;
    }
    let sheets: &[(&str, &str)] = &[
        (
            "Cloud Cost Planner",
            "# Cloud cost estimate\n\ninstances = 3\ninstance_price = 140 USD\ncompute = instances * instance_price\n\nstorage_gb = 500\nstorage_rate = 0.023 USD\nstorage = storage_gb * storage_rate\n\nbandwidth_gb = 1200\nbandwidth_rate = 0.09 USD\nbandwidth = bandwidth_gb * bandwidth_rate\n\nmonthly_total = compute + storage + bandwidth\nyearly_total = monthly_total * 12",
        ),
        (
            "Loan Calculator",
            "# Loan calculator\n\nprincipal = 24000 USD\nannual_rate = 6.5%\nmonths = 48\n\nmonthly_rate = annual_rate / 12\npayment = principal * monthly_rate / (1 - (1 + monthly_rate) ^ -months)\n\ntotal_paid = payment * months\ntotal_interest = total_paid - principal",
        ),
        (
            "Unit Converter",
            "# Unit conversions\n\nmarathon = 42.195 km\nmarathon_miles = marathon * 0.621371\n\nweekly_distance = 55 km\nlong_run_share = 30%\nlong_run = weekly_distance * long_run_share\n\nscreen_hours = 6.5\nper_week = screen_hours * 7",
        ),
        (
            "Monthly Budget",
            "# Monthly budget\n\nsalary = 4200 USD\n\nrent = 1350 USD\ngroceries = 480 USD\ntransport = 120 USD\nsubscriptions = 45 USD\nsavings_rate = 20%\nsavings = salary * savings_rate\n\nspent = rent + groceries + transport + subscriptions\nfree = salary - spent - savings",
        ),
    ];
    let mut first_id = None;
    for (name, content) in sheets {
        if let Ok(id) = s.math.create_sheet() {
            let _ = s.math.rename_sheet(&id, (*name).to_string());
            let _ = s.math.update_sheet(&id, (*content).to_string());
            if first_id.is_none() {
                first_id = Some(id);
            }
        }
    }
    if let Some(id) = first_id {
        s.select_math_sheet(id);
    }
}

fn seed_drawings_demo(s: &mut State) {
    if !s
        .drawings
        .list()
        .map(|records| records.is_empty())
        .unwrap_or(false)
    {
        return;
    }
    if let Ok(record) = s.drawings.create(Some("Sketch")) {
        let rectangle = scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Rectangle,
            points: scripta_core::drawing_shape_points(
                scripta_core::DrawingElementKind::Rectangle,
                [60.0, 40.0],
                [320.0, 170.0],
            ),
            color: "#ececf1".into(),
            text: String::new(),
            fill: "#a5d8ff".into(),
            angle: 0.0,
        };
        let ellipse = scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Ellipse,
            points: scripta_core::drawing_shape_points(
                scripta_core::DrawingElementKind::Ellipse,
                [370.0, 60.0],
                [520.0, 180.0],
            ),
            color: "#ececf1".into(),
            text: String::new(),
            fill: "transparent".into(),
            angle: 0.0,
        };
        let caption = scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Text,
            points: vec![[70.0, 200.0]],
            color: "#ececf1".into(),
            text: "release sketch".into(),
            fill: "transparent".into(),
            angle: 0.0,
        };
        let content = scripta_core::serialize_drawing_strokes(&[rectangle, ellipse, caption], &[]);
        let _ = s.drawings.write(&record.id, &content);
    }
}

pub(crate) fn seed_demo(s: &mut State) {
    seed_drawings_demo(s);
    seed_notes_demo(s);
    seed_http_demo(s);
    seed_math_demo(s);
    if !s.vault_snap.snippets().is_empty() {
        s.refresh_visible();
        return;
    }

    let javascript = s
        .service().with_vault(|v| v.create_folder("JavaScript", None))
        .expect("demo folder");
    let typescript = s
        .service().with_vault(|v| v.create_folder("TypeScript", None))
        .expect("demo folder");
    s.svc_vault(|v| v.create_folder("Python", None)).expect("demo folder");
    let css_html = s
        .service().with_vault(|v| v.create_folder("CSS & HTML", None))
        .expect("demo folder");
    s.svc_vault(|v| v.create_folder("Go", None)).expect("demo folder");
    s.svc_vault(|v| v.create_folder("Shell", None)).expect("demo folder");
    s.svc_vault(|v| v.create_folder("Blog API", None))
        .expect("demo folder");
    let api = s.svc_vault(|v| v.create_tag("api")).expect("demo tag");
    s.svc_vault(|v| v.create_tag("async")).expect("demo tag");
    s.svc_vault(|v| v.create_tag("concurrency")).expect("demo tag");
    s.svc_vault(|v| v.create_tag("devops")).expect("demo tag");
    let pattern = s.svc_vault(|v| v.create_tag("pattern")).expect("demo tag");

    seed_snippet(
        s,
        "API Response Example",
        Some(typescript),
        Some(api),
        "response",
        "typescript",
        "interface ApiResponse<T> {\n  data: T\n  status: number\n  message?: string\n}\n\nexport function ok<T>(data: T): ApiResponse<T> {\n  return { data, status: 200 }\n}",
    );
    seed_snippet(
        s,
        "Discriminated Union Helpers",
        Some(typescript),
        None,
        "helpers",
        "typescript",
        "type Result<T, E> =\n  | { ok: true; value: T }\n  | { ok: false; error: E }\n\nexport const isOk = <T, E>(result: Result<T, E>) => result.ok",
    );
    seed_snippet(
        s,
        "Retry with Exponential Backoff",
        Some(typescript),
        Some(api),
        "retry",
        "typescript",
        "export async function retry<T>(fn: () => Promise<T>, tries = 3): Promise<T> {\n  let delay = 100\n  for (let attempt = 1; attempt <= tries; attempt++) {\n    try {\n      return await fn()\n    } catch (error) {\n      if (attempt === tries) throw error\n      await new Promise(resolve => setTimeout(resolve, delay))\n      delay *= 2\n    }\n  }\n  throw new Error('unreachable')\n}",
    );
    seed_snippet(
        s,
        "Command Pattern with Undo",
        Some(typescript),
        Some(pattern),
        "command",
        "typescript",
        "interface Command {\n  execute(): void\n  undo(): void\n}\n\nclass CommandHistory {\n  private commands: Command[] = []\n\n  run(command: Command) {\n    command.execute()\n    this.commands.push(command)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Config Loader",
        Some(typescript),
        None,
        "config",
        "typescript",
        "type ConfigSchema<T> = {\n  [K in keyof T]: (value: string | undefined) => T[K]\n}\n\nexport function loadConfig<T>(schema: ConfigSchema<T>): T {\n  return Object.fromEntries(\n    Object.entries(schema).map(([key, parse]) => [key, parse(process.env[key])]),\n  ) as T\n}",
    );
    let plugin_system = seed_snippet(
        s,
        "Plugin System",
        Some(typescript),
        Some(pattern),
        "pattern",
        "typescript",
        "interface PluginContext {\n  config: Record<string, unknown>\n  hooks: HookRegistry\n  logger: Logger\n}\n\ninterface Plugin {\n  name: string\n  version: string\n  setup(ctx: PluginContext): void | Promise<void>\n  teardown?(): void | Promise<void>\n}\n\ntype HookCallback = (...args: any[]) => any | Promise<any>\n\nclass HookRegistry {\n  private hooks = new Map<string, HookCallback[]>()\n\n  register(name: string, callback: HookCallback) {\n    if (!this.hooks.has(name)) {\n      this.hooks.set(name, [])\n    }\n    this.hooks.get(name)!.push(callback)\n  }\n\n  async call<T = void>(name: string, ...args: any[]): Promise<T[]> {\n    const callbacks = this.hooks.get(name) ?? []\n    const results: T[] = []\n    for (const cb of callbacks) {\n      results.push(await cb(...args))\n    }\n    return results\n  }\n\n  async waterfall<T>(name: string, initial: T): Promise<T> {\n    let value = initial\n    for (const cb of this.hooks.get(name) ?? []) {\n      value = await cb(value)\n    }\n    return value\n  }\n}",
    );
    seed_snippet(
        s,
        "Mapped Types Utilities",
        Some(typescript),
        None,
        "types",
        "typescript",
        "type Mutable<T> = {\n  -readonly [K in keyof T]: T[K]\n}\n\ntype Nullable<T> = {\n  [K in keyof T]: T[K] | null\n}",
    );
    seed_snippet(
        s,
        "Type Guards Collection",
        Some(typescript),
        None,
        "guards",
        "typescript",
        "export const isString = (value: unknown): value is string => typeof value === 'string'\nexport const isNumber = (value: unknown): value is number => typeof value === 'number'\nexport const isRecord = (value: unknown): value is Record<string, unknown> =>\n  typeof value === 'object' && value !== null && !Array.isArray(value)",
    );
    seed_snippet(
        s,
        "Middleware Pipeline",
        Some(typescript),
        Some(pattern),
        "pipeline",
        "typescript",
        "type Middleware<T> = (ctx: T, next: () => Promise<void>) => Promise<void>\n\nexport function compose<T>(middleware: Middleware<T>[]): (ctx: T) => Promise<void> {\n  return async ctx => {\n    const dispatch = async (index: number): Promise<void> => {\n      if (index >= middleware.length) return\n      await middleware[index](ctx, () => dispatch(index + 1))\n    }\n    await dispatch(0)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Router",
        Some(typescript),
        None,
        "router",
        "typescript",
        "type Route<Path extends string, Params> = {\n  path: Path\n  parse: (input: string) => Params | null\n}\n\nexport function route<Path extends string, Params>(route: Route<Path, Params>) {\n  return route\n}",
    );
    seed_snippet(
        s,
        "Observable Store",
        Some(typescript),
        Some(pattern),
        "store",
        "typescript",
        "type Listener<T> = (value: T) => void\n\nexport class Store<T> {\n  private listeners = new Set<Listener<T>>()\n\n  constructor(private value: T) {}\n\n  subscribe(listener: Listener<T>) {\n    this.listeners.add(listener)\n    return () => this.listeners.delete(listener)\n  }\n}",
    );
    seed_snippet(
        s,
        "Async Queue",
        Some(typescript),
        Some(api),
        "queue",
        "typescript",
        "export class AsyncQueue<T> {\n  private queue: T[] = []\n  private waiting: Array<(value: T) => void> = []\n\n  push(value: T) {\n    const resolve = this.waiting.shift()\n    if (resolve) resolve(value)\n    else this.queue.push(value)\n  }\n}",
    );
    seed_snippet(
        s,
        "Branded Types",
        Some(typescript),
        None,
        "brand",
        "typescript",
        "declare const brand: unique symbol\n\ntype Brand<T, Name extends string> = T & { readonly [brand]: Name }\n\ntype UserId = Brand<string, 'UserId'>\ntype Email = Brand<string, 'Email'>",
    );
    seed_snippet(
        s,
        "Debounce Search Input",
        Some(javascript),
        None,
        "debounce",
        "javascript",
        "function debounce(fn, delay) {\n  let timer\n  return (...args) => {\n    clearTimeout(timer)\n    timer = setTimeout(() => fn(...args), delay)\n  }\n}",
    );

    seed_snippet(
        s,
        "Markdown Release Notes",
        Some(css_html),
        None,
        "notes",
        "markdown",
        "# Release notes\n\n## Added\n\n- Image assets can be dropped into Markdown fragments.\n",
    );
    let landing = seed_snippet(
        s,
        "Landing Page Hero",
        Some(css_html),
        None,
        "index.html",
        "html",
        "<section class=\"hero\">\n  <h1>Scripta</h1>\n  <p>Local-first snippets, notes, and HTTP workspaces.</p>\n  <button id=\"cta\">Get started</button>\n  <p id=\"clicks\"></p>\n</section>",
    );
    s.svc_vault(|v| v.create_fragment(
            landing,
            NewFragment {
                label: "style.css".into(),
                language: "css".into(),
                value: ".hero {\n  padding: 48px;\n  text-align: center;\n  font-family: system-ui, sans-serif;\n}\n\n.hero h1 {\n  font-size: 42px;\n  margin: 0 0 12px;\n}\n\n.hero button {\n  padding: 10px 18px;\n  border-radius: 8px;\n  border: none;\n  background: #579bd3;\n  color: white;\n  cursor: pointer;\n}".into(),
            },
        ))
        .expect("demo css fragment");
    s.svc_vault(|v| v.create_fragment(
            landing,
            NewFragment {
                label: "script.js".into(),
                language: "javascript".into(),
                value: "let clicks = 0\ndocument.getElementById('cta').addEventListener('click', () => {\n  clicks += 1\n  document.getElementById('clicks').textContent = `Clicked ${clicks} times`\n})".into(),
            },
        ))
        .expect("demo js fragment");

    seed_snippet(
        s,
        "JSON API Fixture",
        Some(javascript),
        Some(api),
        "fixture",
        "json",
        r#"{
  "service": "massCode",
  "meta": {
    "version": 6,
    "spaces": ["code", "notes", "http"]
  },
  "items": [
    { "name": "snippets", "count": 15 },
    { "name": "notes", "count": 10 }
  ]
}
"#,
    );

    let demo_time = |day: u32| {
        NaiveDate::from_ymd_opt(2026, 3, day)
            .and_then(|date| date.and_hms_opt(12, 0, 0))
            .expect("demo date")
            .and_utc()
            .timestamp_millis() as u64
    };
    for (name, day) in [
        ("API Response Example", 28),
        ("Discriminated Union Helpers", 27),
        ("Retry with Exponential Backoff", 25),
        ("Command Pattern with Undo", 23),
        ("Type-Safe Config Loader", 22),
        ("Plugin System", 20),
        ("Mapped Types Utilities", 19),
        ("Type Guards Collection", 17),
        ("Middleware Pipeline", 16),
        ("Type-Safe Router", 14),
        ("Observable Store", 13),
        ("Async Queue", 11),
        ("Branded Types", 10),
    ] {
        s.refresh_snapshots();
        let id = s
            .vault_snap
            .snippets()
            .iter()
            .find(|snippet| snippet.name == name)
            .expect("demo snippet")
            .id;
        let timestamp = demo_time(day);
        s.svc_vault(|v| v.set_snippet_times(id, timestamp, timestamp))
            .expect("demo timestamp");
    }

    s.selected_folder = Some(typescript);
    s.selected_tag = None;
    s.refresh_visible();
    s.selected_snippet = Some(plugin_system);
    s.load_editor_from_selection();
    s.status = "Demo vault seeded".into();
}
