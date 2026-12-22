---
created_at: 2026-12-22T20:56:55.988830183Z
updated_at: 2026-12-22T20:56:55.988830183Z
tags:
    - plan
    - cli
    - mcp
---
# CLI query mode plan (2026-12-22)

Goal: agents and humans query (and, when allowed, edit) a graph from the command line with every MCP tool capability, plus rich task listing. The desktop binary `bitacora` opens the GUI with no subcommand and acts as the CLI with one; `bitacora-cli` exposes the same commands.

## Decisions (ADR-037)
- Shared command set lives in a new library target of `bitacora-cli` (`bitacora_cli::Command`, `bitacora_cli::run`). `bitacora-app` depends on it (new edge app -> cli; cli never depends on app). `self-update` stays only in `bitacora-cli` (the app updates through Velopack).
- Graph resolution: `--graph` > `BITACORA_GRAPH` > most recent graph of the desktop app (`recent-graphs.json`).
- Transport per call:
  1. A running instance (app or `serve`) with a token (`--token` / `BITACORA_MCP_TOKEN`) serving the same graph: every tool call goes over its MCP HTTP endpoint (exact parity, live state, writes through its single-writer queue, policy, audit, undo).
  2. Otherwise read tools run in-process against the SQLite index through `bitacora_mcp::local::LocalTools` (same functions as the MCP handlers). The index is reconciled first only when no instance owns the graph.
  3. Write tools without a reachable instance open a short-lived local runtime session (instance lock held, MCP on an ephemeral loopback port, throwaway token file with a minted token) and call through it; writes need `--allow-writes`, deletes also `--allow-deletes`. Audit + undo are kept.
- Tasks: `tasks` tool gains `tag` (path-refs, like Logseq `[[tag]]` in queries), `scheduled_after`, `deadline_after`; CLI `tasks` adds `--open`, `--done`, `--tag`, `--scheduled-from/--scheduled-to`, `--deadline-from/--deadline-to`, `--overdue`, `--today`.

## Phases
1. Index + MCP: TaskFilter.ref_page_id, TasksArgs new fields, tests.
2. `bitacora_mcp::local`: catalog + in-process dispatch for read tools; tests.
3. `bitacora-cli` lib: query subcommands (`info`, `search`, `page`, `tree`, `block`, `pages`, `journals`, `today`, `backlinks`, `tasks`, `query`, `tools`, `call`) + HTTP MCP client + local write session.
4. `bitacora` binary: optional subcommand dispatch.
5. Docs (README, mcp-server design, ADR), KB change record, release.

Status: done 2026-12-22 (all phases), released as 2.5.0; see [[2026-12-22-cli-query-mode]].
