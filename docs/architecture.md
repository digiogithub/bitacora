# Bitacora — Architecture

Bitacora is a cross-platform (Linux, macOS, Windows) desktop outliner written in Rust with a GPUI / [GPUI Kit](https://gpui-kit.com/) UI. It reads and writes **Logseq Markdown graphs** byte-compatibly, keeps its own SQLite index for fast navigation and search, syncs the graph with a git remote automatically, and runs an always-on **MCP server over Streamable HTTP** so AI agents can read and edit the graph.

This page is the entry point to the design. Detailed analyses and designs live in sibling pages; decisions taken across them are recorded in the ADR section below.

## 1. Goals

| # | Goal | MVP |
|---|---|---|
| G1 | 100% compatible with Logseq file graphs (0.10.x): same paths, file names, Markdown dialect, round-trip safe | Yes |
| G2 | Block outliner editing with the core Logseq keyboard model | Yes |
| G3 | Own indexing in SQLite (FTS5) — fast search, backlinks, journals, tasks | Yes |
| G4 | Automatic git sync; metadata conflicts auto-resolved; content conflicts shown visually per block; never leave conflict markers in files | Yes (basic), visual merge UI in M3 |
| G5 | MCP server over HTTP (localhost, token auth) | Yes (read tools + safe writes) |
| G6 | Cross-platform packaging and auto-update | M4 |

Non-goals (for now): Logseq DB graphs, Logseq Sync, plugins (JS), whiteboards editing, org-mode editing (`.org` files are preserved and indexed read-only), mobile.

## 2. Source documents

Logseq analysis (reference snapshot: Logseq tag `0.10.15`, file-graph code line):

- [[01-file-graph-layout]] — folders, config.edn, title ↔ file name encoding, journals, assets, rename/delete/backup behaviour.
- [[02-markdown-block-syntax]] — outline grammar, properties, refs, tasks, macros, serialization quirks, content vs metadata properties.
- [[03-parsing-indexing-search]] — parse pipeline, data model, path-refs, search, query DSL.
- [[04-editor-outliner-operations]] — editing model, outliner ops, write path, undo, shortcuts.
- [[05-git-and-apis]] — Logseq git auto-commit, HTTP API, plugin API surface.

Rust stack:

- [[gpui-and-gpui-kit]] — GPUI fundamentals, GPUI Kit components, text-editing strategy.
- [[crate-stack]] — crates, versions, workspace layout, CI matrix.
- [[block-editor-spike-report]] — ADR-002 spike: custom block text element, IME, 1,000-block performance, Textarea fallback, go/no-go.

Bitacora designs:

- [[block-editor]] — document model, `Op` enum, transactions/undo, byte-preserving serializer, GPUI editor.
- [[sqlite-index-schema]] — DDL, indexing pipeline, search, query DSL → SQL.
- [[git-sync-merge]] — sync loop, git backend, block-aware 3-way merge, conflict UI.
- [[mcp-server]] — rmcp + axum Streamable HTTP, tools, resources, security.

## 3. System overview

```mermaid
flowchart LR
  subgraph Disk["Graph folder (source of truth)"]
    MD["pages/*.md, journals/*.md"]
    CFG["logseq/config.edn"]
    AS["assets/"]
    GIT[".git"]
  end

  subgraph App["bitacora-app (GPUI + GPUI Kit)"]
    UI["Views: Journals, Page, Search, Sidebar, Merge UI"]
    BE["BlockEditor"]
  end

  subgraph Core["bitacora-core (sync, no UI, no tokio)"]
    CQ["Command queue (single writer)"]
    DOC["Document model + Op log / undo"]
    WR["Writer (atomic, debounced)"]
  end

  MDP["bitacora-markdown (lossless parser/serializer)"]
  IDX["bitacora-index (SQLite + FTS5)"]
  W["bitacora-watch (notify)"]
  SYNC["bitacora-sync (git CLI + gix)"]
  MRG["bitacora-merge (block 3-way merge)"]
  MCP["bitacora-mcp (rmcp + axum, tokio)"]
  AG["AI agents"]

  UI --> BE --> CQ
  MCP --> CQ
  AG -- "HTTP /mcp" --> MCP
  CQ --> DOC --> WR --> MD
  DOC <--> MDP
  W -- "external changes" --> CQ
  MD --> W
  WR -- "file changed" --> IDX
  W --> IDX
  IDX --> UI
  IDX --> MCP
  SYNC <--> GIT
  SYNC -- "merged files" --> CQ
  SYNC --> MRG
  CQ --> MRG
  MRG <--> MDP
```

Key rules:

1. **Files are the source of truth.** The SQLite index is a disposable cache, rebuildable from the graph at any time.
2. **Single writer.** UI, MCP and sync all mutate through the core command queue, so every change gets undo, echo suppression and consistent indexing.
3. **Byte-preserving writes.** Untouched blocks are written back verbatim; edited blocks use Logseq's canonical form. Minimal diffs → cleaner git history and merges.
4. **Only `bitacora-app` depends on GPUI Kit.** Everything else builds and tests headless.

## 4. Workspace layout

See [[crate-stack]] §5. Summary:

| Crate | Responsibility |
|---|---|
| `bitacora-markdown` | Lossless outline splitter, property/ref/inline scanners, serializer, round-trip tests |
| `bitacora-config` | `config.edn` read + comment-preserving edits; app settings |
| `bitacora-core` | Graph/Page/Block model, title ↔ path mapping, `Op` enum, transactions, undo, journals, command queue, writer |
| `bitacora-watch` | `notify` + debouncer, echo suppression |
| `bitacora-index` | rusqlite schema, migrations, incremental reindex, search, backlinks, query DSL → SQL |
| `bitacora-merge` | Block-aware 3-way merge of Logseq pages: block matching, metadata auto-resolution, conflict model (ADR-016) |
| `bitacora-sync` | `GitBackend` (CLI + gix), sync loop, uses `bitacora-merge`, persisted conflict state |
| `bitacora-mcp` | rmcp tools/resources/prompts, axum Streamable HTTP, auth |
| `bitacora-app` | GPUI binary: views, BlockEditor, keymaps, themes, i18n, tokio bridge |
| `bitacora-runtime` | Headless graph session (ADR-024): composes core, index, watch, sync and mcp; used by app and cli |
| `pando-rs` | Generic async Pando SDK (lib name `pando`; ADR-027): REST KB client now, AG-UI client later. Depends on no bitacora crate and no bitacora crate is required to use it |
| `bitacora-pando` | Pando integration (ADR-028/029): keychain credentials, endpoint resolution with consent and loopback policy, `PandoService` lifecycle and events, `Supervisor` seam for managed mode; started by `bitacora-runtime`; see [[pando-integration]] |
| `bitacora-graph` | GPUI-free force-directed layout engine for the graph view (ADR-034): Barnes-Hut simulation, background thread, position snapshots; leaf crate fed with `bitacora-index` graph data by runtime/app |
| `bitacora-cli` | Headless binary: `serve` (MCP without UI), `reindex`, `sync`, `doctor` |
| `bitacora-testkit` | Dev-only test helpers (fixture graphs, temp repos, golden files) |

## 5. Architecture decisions (ADR log)

| ID | Decision | Rationale / source |
|---|---|---|
| ADR-001 | UI = `gpui-kit = "=0.7.1"` (exact pin), reach GPUI only via `gpui_kit::gpui` | Avoid version skew with the `gpui-pre` snapshot it pins. [[gpui-and-gpui-kit]] |
| ADR-002 | Block editor is custom, built on GPUI `EntityInputHandler` (one text buffer per block) | No GPUI Kit component covers an outliner with inline refs. [[block-editor]]. Spike (BIT-US-0040/0060): preliminary go, 1,000-5,000 blocks fast on Linux; macOS/Windows/Linux IME validation still pending (BIT-US-0072), see [[block-editor-spike-report]] |
| ADR-003 | Custom line-based outline parser keeping raw bytes; `pulldown-cmark` only for rendering block bodies | Lossless round-trip is impossible with AST-based Markdown parsers. [[02-markdown-block-syntax]] |
| ADR-004 | SQLite via `rusqlite` (bundled, FTS5 word + trigram), single writer thread | [[sqlite-index-schema]] |
| ADR-005 | Index stored **outside** the graph, in the platform data dir (`<data_dir>/bitacora/graphs/<graph-hash>/index.sqlite`) | Keeps it out of git and out of Logseq's view; it is a cache. |
| ADR-006 | Block identity: session-stable ids in memory; `id::` written to the file **only** when a block is referenced/embedded (Logseq behaviour) | Avoid polluting files and diffs. Index rebuild re-derives ids; referenced blocks already have `id::`. |
| ADR-007 | Git: **hybrid backend** — git CLI for network and ref-writing ops (fetch, push, commit, clone), `gix` for reads and building merged trees; `git2` kept as fallback option behind the `GitBackend` trait | CLI gives working auth on all OSes (ssh config, agents, credential helpers, GCM). Supersedes the `git2`-first suggestion in [[crate-stack]]. [[git-sync-merge]] |
| ADR-008 | Merges of `.md` are done by Bitacora's block-aware 3-way merge; `*.md merge=binary` in `.git/info/attributes` so git never writes markers | [[git-sync-merge]] |
| ADR-009 | Metadata differences (`collapsed::`, `id::` additions, `:LOGBOOK:`, `card-*`, property order, whitespace, pure reorders) auto-resolve deterministically; content conflicts go to the visual per-block resolver | User requirement; classification table in [[02-markdown-block-syntax]] |
| ADR-010 | MCP: `rmcp` (~3.5) + axum 0.8 on a dedicated tokio runtime; `127.0.0.1` only, bearer token always required, Origin check, read-only by default | [[mcp-server]] |
| ADR-011 | Writes are atomic (temp + fsync + rename) with a pre-write hash check; external changes are merged, never silently overwritten | Logseq's `writeFileSync` is not atomic. [[04-editor-outliner-operations]] |
| ADR-012 | `bitacora-core` is synchronous and executor-agnostic; tokio only in `mcp`/`app` bridge | [[crate-stack]] |
| ADR-013 | Logseq naming: support both `:file/name-format :triple-lowbar` and legacy; missing key = legacy | [[01-file-graph-layout]] |
| ADR-014 | License MIT. Never copy code from GPL Zed crates; `cargo deny` license check in CI | GPUI is Apache-2.0; most Zed crates are GPL. |
| ADR-015 | **Clean-room compatibility with Logseq.** Logseq is AGPL-3.0: never copy or translate its source code, templates or test files into Bitacora. Re-implement behaviour from the specs in `docs/analysis/`, write our own test vectors (facts such as "`a/b` maps to `a___b.md`" are fine), and only use Logseq-produced graphs as fixtures when their license allows it | Keeps the MIT license valid. |
| ADR-016 | Block-aware 3-way merge lives in its own crate **`bitacora-merge`** (depends only on `bitacora-markdown`); used by `bitacora-core` for external edits (M2, BIT-US-0069) and by `bitacora-sync` for git (M3, BIT-EP-0012). Content/metadata classification stays in `bitacora-markdown` | One implementation, testable in isolation with the golden merge matrix. |
| ADR-017 | Merge base for external edits is kept **in memory only**: the last bytes Bitacora read or wrote for each loaded/touched file (`HashMap<FileId, Arc<[u8]>>` in core). No `file_snapshots` table. After a restart there is no base: an external change to a file with no pending local edits is simply reloaded; if local edits are pending, fall back to a 2-way per-block diff surfaced in the conflict notice | Simplicity and zero disk cost; git history covers long-term recovery. |
| ADR-018 | Auto-update with **Velopack**, validated by an early spike (M0/M1) against cargo-packager bundles; fallback = update notice + download link from GitHub Releases | [[crate-stack]] |
| ADR-020 | **Git is not bundled.** At startup detect a system `git` (on `PATH`, minimum version checked); if present, `CliBackend` handles network and commits (ADR-007). If absent, fall back to a **pure-Rust backend on `gix`** for everything, including fetch/push/commit (HTTPS via credential store/keyring, SSH via `gix` transport). Both behind the `GitBackend` trait; the UI shows which backend is active and suggests installing git when auth fails on the fallback | User preference: no MinGit bundling; app still works without git installed. Amends ADR-007. |
| ADR-021 | The **`logseq/docs`** graph (MIT-licensed, github.com/logseq/docs) may be used as a test fixture: copy only `pages/`, `journals/`, `logseq/config.edn` from a pinned file-graph-era commit, plus its `LICENSE.md` and a provenance note; no large media (`assets/`, `gifs/`, `screenshots/`) | Real-world corpus with compatible license. |
| ADR-022 | Minimum system git accepted by `CliBackend` is **2.38**; older or missing git falls back to the pure-`gix` backend (ADR-020) | Decided by the project owner on 2026-10-06. 2.38 adds `merge-tree --write-tree`; Ubuntu 24.04 ships 2.43. |
| ADR-023 | **Push without system git uses `git2` (libgit2)** behind the `GitBackend` trait. gix 0.88 has no push client, so when no git ≥ 2.38 is found the fallback backend is gix for reads/fetch/clone plus a `git2`-based push (HTTPS via credential callbacks/keyring, SSH via libssh2/agent). libgit2 is GPL-2.0 with linking exception — allowed in `deny.toml` as an explicit exception. Amends ADR-020 | Decided by the project owner on 2026-10-06 after the sync spike found gix cannot push. |
| ADR-024 | **`bitacora-runtime`** is a headless crate that owns a running graph session and composes `core` + `index` + `watch` + `sync` + `mcp`: index open/reconcile, the core command queue over an echo-registering `FileStore`, the watcher glue (external change -> index + core reload, `Rescan` -> reconcile), the sync `GraphWriter` over `QueueLock`, index-backed MCP reader/status and ordered shutdown with a time budget. `bitacora-app` and `bitacora-cli` depend on it; it depends on no UI crate (never `gpui-kit`). Edge `runtime -> {markdown, config, merge, core, watch, index, sync, mcp}` | Decided 2026-10-06. The wiring lived nowhere; app and cli would otherwise duplicate it and drift. Keeps `core` synchronous and `app` the only UI crate (ADR-001, ADR-012). |
| ADR-025 | **Single instance, crash reports and update checks live in `bitacora-runtime` / `bitacora-app`.** One process per user owns the graph and the MCP port: an exclusive OS lock (`std::fs::File::try_lock`) plus a loopback-TCP IPC endpoint with a random token published in `instance.json` (works identically on every OS; the sidecar left behind after a crash is the "abnormal exit" marker). Crash reports are local JSON files with redacted paths; nothing is uploaded. Update checks use the Velopack crate (builds and passes `cargo deny` on Linux; `RUSTSEC-2024-0388` for the unmaintained `derivative` proc-macro is ignored) for Velopack installs and a GitHub-API notice-only fallback for every other install. Confirms ADR-018 | Decided 2026-10-06 while implementing BIT-US-0086/0111/0100. See [[auto-update]]. |
| ADR-026 | **`block_path_refs` stays a view; no materialized table.** Measured on the ~540k-block `large` preset (release, this host): `(and [[a]] [[b]] [[c]])` p95 18 ms (target < 200 ms), `(task TODO DOING)` and `(between -30d today)` 2 ms with the app's 501-row cap, cold build 9.7 s (target < 60 s), search p95 93 ms (target < 100 ms), page open 0.25 ms. The interval join is far inside budget, so the file-local `block_path_refs_mat` prototype is not built (design section 3.1 keeps it as the escape hatch). Linked references of an extreme tag page (41k referencing blocks) take 330 ms because of the result volume, not the join; the UI must paginate such pages rather than the index change. Performance work in the app is guided by the opt-in `perf` module (`--perf-bench`, `BITACORA_PERF=1`), see [[performance-report-1.0]] | Decided 2026-10-07 with the 1.0 performance pass (BIT-US-0109, BIT-T-0336). |
| ADR-027 | **`pando-rs` is a generic SDK that lives in this workspace until it moves to Pando `sdk/rust/`.** Crate `crates/pando-rs` (package `pando-rs`, lib `pando`, MIT, tokio + reqwest/rustls, thiserror) wraps Pando's REST knowledge-base API (`X-Pando-Token`, typed errors, tolerant deserialisation) and later the AG-UI client in a sibling `agui` module. It depends on no bitacora crate and contains nothing Bitacora-specific, so the move is a copy; `bitacora-*` crates that talk to Pando depend on it (never the reverse). Pando itself is not changed: gaps are solved client-side. Own AG-UI event types are preferred over `ag-ui-core` (single 0.1.0 release in 2025-08, no repository link), see the crate README | Decided 2026-10-07 (owner override of plan D1 location; BIT-US-0129). |
| ADR-032 | **Design tokens pipeline.** The design system's `tokens.json` is vendored in `design/tokens/` (upstream Python tools kept in `design/tools/` for provenance only); `cargo xtask tokens` (Rust port, no Python in the build) generates `crates/bitacora-app/src/ui/theme/palette.rs` (`Palette::dark()/light()`), `--check` fails CI when it is stale and `--contrast` enforces WCAG 4.5:1 for text tokens on every surface. A unit test asserts both palettes equal the JSON. The same command also generates `ui/theme/scale.rs` (`TypeScale`, `Metrics`) and the bundled "Bitacora Dark/Light" kit themes `assets/themes/bitacora.json`; the app exposes them as the `BitacoraTheme` global (`cx.bitacora()`). The 1.x "Paper", Solarized and Midnight themes and user theme files are removed (settings naming them fall back to Bitacora; `light_theme`/`dark_theme` are no longer stored) | Decided 2026-10-07 (v2 plan D6) so colours cannot drift from the design. See [[bitacora-v2-plan]]. |
| ADR-019 | Pando local config (`.pando.toml`) and data (`.pando/`) are not versioned (gitignored) | Machine-local paths and state. |
| ADR-028 | **`bitacora-pando` owns all Pando communication of Bitacora, between `index` and `runtime`.** It depends on `bitacora-config` (settings types), `pando-rs` (the generic SDK, ADR-027) and, as the sync stories land, `bitacora-core` (types) and `bitacora-index` (read API); `bitacora-runtime` depends on it and starts/stops its `PandoService` (own small tokio runtime, health probe, `PandoEvent` channel) in `Session::open` / `shutdown` (stopped first: it reads core and the index). `bitacora-core` stays synchronous and free of tokio and Pando (`cargo xtask check-deps` fails if `pando-rs` or `bitacora-pando` enter the core closure; `pando-rs` may depend on no bitacora crate). A Pando failure never fails a graph open: it surfaces as `PandoStatus::Unavailable`. Managed-mode process supervision plugs in through the `Supervisor` trait (BIT-US-0141) | One integration point for UI and CLI; keeps async and HTTP out of the writer path | Decided in [[bitacora-v2-plan]] D2; implemented by BIT-US-0135 |
| ADR-029 | **Pando is opt-in, managed by default, on the shared KB; settings are machine-local.** Off until the user enables it; per-graph consent (the dialog says any Pando agent can read indexed blocks); endpoints must be loopback unless `allow_remote` and then `https`; managed endpoints are always loopback. Settings (`enabled`, `mode` managed/external/off, REST and AG-UI URLs, `allow_remote`, profile per feature, feature switches, consent and exclusions per graph) live in a JSON file in the platform config directory (`PandoSettings::load/save` in `bitacora-config`), never in a graph or git (cf. ADR-019). Tokens are never in that file: OS keychain (service `bitacora`, accounts `pando/rest`, `pando/agui`) with `BITACORA_PANDO_REST_TOKEN` / `BITACORA_PANDO_AGUI_TOKEN` overriding it; redacted `Debug`, never logged | Sensitive text must not leave the machine by surprise; reuses the keychain backend pattern of the MCP tokens | Decided in [[bitacora-v2-plan]] D3; implemented by BIT-US-0136 |
| ADR-034 | **Graph layout in-house in a new GPUI-free leaf crate `bitacora-graph`.** Deterministic force simulation with Logseq 0.10.x graph-view parameters (link distance 70, charge -600 within range 600, collide 26 x2, gravity 0.02, velocity decay 0.5, alpha cooling over ~300 ticks): quadtree Barnes-Hut many-body (theta 0.5), grid-accelerated collide, link springs with degree bias; a worker thread takes control messages (`SetParams`, `Pause`, `Reheat`, `Pin`/`Unpin`) and publishes `Arc<[[f32; 2]]>` snapshots. The crate has **no dependency on any other Bitacora crate nor on GPUI**; data comes from `bitacora-index` (`IndexReader::graph_data` / `local_graph_data`, read-only) and is converted to `GraphInput` by `bitacora-runtime` / `bitacora-app`. Dependency direction: `index` and `graph` are independent; both feed `runtime` -> `app` (enforced by `cargo xtask check-deps`). Settings persist in `config.edn` `:graph/settings` / `:graph/forcesettings` through the core Op path | No mature, permissively licensed, GPUI-free force-layout crate matches Logseq's behaviour; a leaf crate stays unit-testable and benchmarkable (5k nodes >= 60 ticks/s, release) without a UI toolchain | Decided in [[bitacora-v2-plan]] D8; implemented by BIT-US-0156 |
| ADR-030 | **Semantic documents are block-level, keyed by block uuid, synced from a machine-local ledger.** Each eligible block is one Pando KB document `bitacora/<graph_id>/<block-uuid>` whose text is page title + breadcrumb + block content and whose metadata carries graph, page, page path, block uuid, journal day, tags, marker, content hash and schema. `graph_id` is `bitacora_index::graph_id` (hash of the canonical graph path; no file is written to the graph, rule 1). Blocks without `id::` use the index uuid, which is stable across incremental reparses (carry-over) but not across a full index rebuild: after a rebuild the old documents are deleted and the new ones sent, found through the ledger; we never write `id::` just for indexing. A `ContentPolicy` (consent exclusions, `private::` pages and blocks, journals switch, property-only / asset-only / short blocks, default 20 characters) decides eligibility. What exists in Pando is recorded in a **machine-local ledger** (`<data_dir>/bitacora/graphs/<graph-id>/semantic.sqlite`, tables `semantic_state` and `semantic_outbox`) kept outside the rebuildable index database, so purge and orphan cleanup never need a remote listing; it is bound to the remote (a different server empties it). A worker diffs `content_hash` on `IndexWriter` events into the outbox and sends per-document `POST`/`DELETE /api/v1/remembrances/kb/documents` through `pando-rs` with debounce, bounded concurrency and backoff. Only Pando's generic REST API is used; the module is `bitacora_pando::semantic`. Design: [[semantic-search]] |
| ADR-033 | **Frameless main window with client-side decorations.** `WindowOptions { window_decorations: Client, titlebar.appears_transparent, app_owns_titlebar_drag }` (`views::title_bar::main_window_options`); a 52px `AppTitleBar` (`views::title_bar`) draws the chrome with left/centre/right slots and, only when the *granted* `Window::window_decorations()` is `Client` on Linux/Windows, min/max/close filtered by `window_controls()`; the kit `window_border` wraps the workspace for the shadow ring, 8-edge resize and tiling insets; macOS keeps native traffic lights (78px inset); Windows tags buttons with `WindowControlArea` for snap layouts. Server decorations (X11 without compositor, refusing compositor) draw no controls. Close dispatches the existing `Quit` action. Window minimum size 640x400 | A design-system top bar needs the whole window frame; ported from the kit `TitleBar` (fixed 34px, private constants) instead of depending on it. All GPUI symbols stay behind `ui::frameless`. See [[frameless-window]], [[frameless-checklist]] | Decided in [[bitacora-v2-plan]] D7; implemented by BIT-US-0120 / BIT-US-0121 |
| ADR-031 | **Pando agents read the graph through Bitacora's MCP server with a dedicated least-privilege token; managed Pando is a supervised per-graph process.** The runtime mints a token named `pando` (`PANDO_TOKEN_NAME`, secret in the OS keychain like every MCP token) with the **Read** scope only; the Write scope is added solely when the graph's consent record sets `agent_writes` (and the global `mcp.allow_writes` stays the master switch, so the default is no agent writes). The graph's consent exclusions (path prefixes, page names with their namespaces, `#tags`) plus every `private:: true` page are enforced for that token in every read path (tools, resources, prompts, backlinks, tasks, queries, search) by `bitacora_mcp::FilteredReader`; change notifications and aggregate/tuple queries are withheld because they cannot be attributed to pages. In managed mode the endpoint and token are written into the generated `.pando.toml` as `[MCPServers.bitacora]`; in external mode the user copies a snippet (`external_config_snippet`). Agent-initiated edits never use MCP writes by default: they go through the frontend tool `propose_edit` (diff card applied through the core Op queue, audited, undoable) or HITL-approved MCP writes, and unanswered approvals are denied. Managed mode (BIT-US-0141) runs one `pando serve` per graph from `<cache>/pando/<graph-key>/` (mode 0700, nothing inside the graph) with `PANDO_CONFIG_PARENT_SEARCH=false`; the generated config is merged by Pando over the user's global config, carries the AG-UI listener (loopback, `RequireToken`, empty `AllowedOrigins`), the four Bitacora profiles with read-only tool allow-lists and never sets `[Data]` or `[Remembrances]`, so the user's shared KB is used as is. `pando serve` is HTTPS-only with a private CA, so the REST and AG-UI clients trust that CA (`PandoConfig::with_root_certificate_pem`) and learn the API token from the loopback `GET /api/v1/token` | Least privilege and auditability: an agent can only read what the user consented to, cannot write unless the user opts in per graph, and a Pando outage or crash never touches the graph. Bitacora must supervise its own Pando to give a zero-setup experience without Pando changes (D3b) | Decided in [[bitacora-v2-plan]] D3/D5; implemented by BIT-US-0139 and BIT-US-0141; see [[pando-integration]] |
| ADR-035 | **`#+BEGIN_EXPORT` regions render as labelled source, not as HTML or KaTeX.** Logseq 0.10.15 shows `#+BEGIN_EXPORT html` as sanitized HTML and `latex` through KaTeX (`block.cljs:3262-3280`). Bitacora has no HTML or math engine, so the region is drawn as a code view under a localized kind label ("HTML export", "LaTeX export", "ASCII export", plain "Export" without a type) with html/latex highlighting (`render::model::ExportKind`). The file text is untouched; this is a rendering divergence only | No safe HTML sanitizer or KaTeX renderer fits the native GPUI view; showing the source keeps content readable and honest. Revisit when a math renderer exists (see Later in [[block-editor]] §8) | Implemented by BIT-T-0511 (BIT-US-0188); see [[2026-10-13-angle-block-structured-regions]] |
| ADR-036 | **The desktop binary never shows a console window.** `bitacora.exe` is built with `windows_subsystem = "windows"`; started from a terminal it attaches to the parent console only for unset stdout/stderr (`main.rs` `console::attach_parent`), so `--help`, logs and bench output still reach it and redirected/piped handles are kept. Every console child spawned by the desktop process (git, hostname, pando) sets `CREATE_NO_WINDOW` through `bitacora_sync::process::hide_console` or `bitacora-pando` `sys::hide_console`. `bitacora-cli` stays a console program | The console subsystem opened a terminal with internal logs before the window, and closing it ended the app; a GUI process without a console would make each `git` call flash its own window | Implemented by BIT-T-0515; see [[2026-10-14-windows-no-console-window]] |
| ADR-037 | **`bitacora <command>` is a headless CLI; the command set is a library of `bitacora-cli`.** `bitacora` with no subcommand opens the window; with one it runs a shared command (`bitacora_cli::Command`: `serve`, `reindex`, `sync`, `doctor`, `semantic` plus the query commands `info`, `search`, `page`, `block`, `pages`, `journals`, `today`, `backlinks`, `tasks`, `query`, `tools`, `call`). `bitacora-cli` keeps the same commands plus `self-update` (the app updates through Velopack). New edge `bitacora-app -> bitacora-cli` (enforced by `xtask check-deps`); the CLI never depends on the app. Every query maps to one MCP tool and prints its Markdown (or `--json` structured content), so a CLI answer equals an MCP answer. Transport per call: (1) with a token (`--token` / `BITACORA_MCP_TOKEN`) and a reachable endpoint serving the same graph, the call goes over MCP to the running instance (live state; writes through its queue, policy, audit and undo); (2) otherwise read tools run in-process against the SQLite index through `bitacora_mcp::local::LocalTools`, reconciling the index first unless an instance owns the graph; (3) write tools without a running instance open a short-lived runtime session (instance lock held, MCP on an ephemeral loopback port with a throwaway token) and only with `--allow-writes` (`--allow-deletes` for delete/rename). With an instance running and no token, writes are refused. Graph: `--graph` / `BITACORA_GRAPH`, else the served graph, else the app's most recent graph. Exit codes 0 / 1 (setup or transport) / 2 (tool error) | Agents work better with a shell command than with an MCP client, and a second binary on PATH is friction; reusing the MCP tool functions keeps one behaviour, and routing writes through a session keeps the single-writer rule (AGENTS.md rule 3) and MCP write consent (rule 7) | Decided 2026-12-22 with the owner's request for a query CLI; see [[cli-query-mode-plan]] and [[2026-12-22-cli-query-mode]] |

## 6. Milestones

| Milestone | Scope |
|---|---|
| M0 — Foundations & spikes | Workspace, CI 3-OS, GPUI Kit hello window, block-editor IME spike (1,000 blocks), parser round-trip harness |
| M1 — Read-only viewer (MVP-α) | Open a Logseq graph, parse, index, journals, page view, refs/backlinks, search, MCP read tools |
| M2 — Editor MVP (MVP-β) | Block editing, outliner ops, undo, atomic writes, watcher merge, autocomplete, rename cascade, MCP write tools |
| M3 — Git sync | Auto-commit, fetch/merge/push, block-aware merge, visual conflict resolver |
| M4 — Release 1.0 | Packaging, auto-update, settings, themes, queries, polish |

The backlog lives in gintrack project **BIT** (`docs/.pmngr`).

## 7. Open decisions

- None at the moment.

Resolved on 2026-10-06: merge location (ADR-016), external-edit merge base (ADR-017), auto-update channel (ADR-018), pando config not versioned (ADR-019), git without bundling + gix fallback (ADR-020), `logseq/docs` fixture (ADR-021), minimum system git 2.38 (ADR-022), runtime crate (ADR-024).
