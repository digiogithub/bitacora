---
created_at: 2026-12-22T21:14:33.243033141Z
updated_at: 2026-12-22T21:14:33.243033141Z
tags:
    - change
    - cli
    - mcp
    - release
---
# 2026-12-22 — CLI query mode (`bitacora <command>`), tasks filters, MCP schema fix, release 2.5.0

Implements [[cli-query-mode-plan]] (ADR-037 in [[architecture]]). Owner request: a CLI for agents with every MCP tool capability plus task listing by tag, date and status; `bitacora` alone opens the app.

## What changed
- **Index** (`bitacora-index`): `TaskFilter.ref_page_id` (path-refs: block, ancestor or own page references the tag page) applied in `IndexReader::tasks` and `task_groups`; `read/refs.rs` `in_path_refs` now `pub(super)`. Test `tasks_filter_by_tag_uses_path_refs` (`tests/read_misc.rs`).
- **MCP** (`bitacora-mcp`):
  - `TaskQuery.tag`; `IndexGraphReader::tasks` resolves `#tag` / `[[tag]]` / name (missing page = empty result).
  - `tools::TasksArgs`: `tag`, `scheduled_after`, `deadline_after`, `due_before`, `due_after` (due = earliest of scheduled/deadline).
  - New public module `local` (`catalog`, `access_of`, `Access`, `ToolDescriptor`, `LocalTools`, `LocalOutput`, `LocalError`, `LIVE_ONLY_TOOLS`); `handler::tool_catalog`.
  - **Fix**: every tool published `inputSchema: {"properties": {}}` because handlers used `Parameters as P`; the `#[tool]` macro only recognises the literal `Parameters<T>`. Renamed in `handler.rs`; regression assertion in `tests/read_tools.rs` `tools_list_declares_schemas_and_read_only_hints`. New `tests/local_tools.rs`.
- **CLI** (`bitacora-cli`): new lib target `bitacora_cli` (`Command`, `run`, `install_crash_hook`); binary keeps `self-update` via a flattened wrapper. New `cmd/query/` (`mod.rs` commands + `tasks_args` + `parse_day`, `client.rs` blocking MCP Streamable-HTTP client over ureq, `target.rs` transport choice and local write session, `tests.rs`). Deps: `directories`, `jiff`, `tempfile` (now normal dep). Broken pipes (`| head`) are not errors.
- **App** (`bitacora-app`): `main.rs` parses `Cli { command: Option<bitacora_cli::Command>, gui: Args }` with `args_conflicts_with_subcommands`; new dep `bitacora-cli`. `xtask check-deps` allows `bitacora-app -> bitacora-cli`.
- Workspace `clap` gains the `env` feature (`BITACORA_GRAPH`, `BITACORA_MCP_TOKEN`, `BITACORA_MCP_ENDPOINT`, hidden `BITACORA_INSTANCE_DIR`).
- Docs: ADR-037, `AGENTS.md` layout/deps/commands, [[mcp-server]] tasks row + implementation notes, `README.md` command-line section, `CHANGELOG.md` 2.5.0.
- Release 2.5.0: `cargo xtask bump 2.5.0`, Flatpak metainfo entry, website hero version.

## Verification
- `cargo test -j 6 -p` bitacora-index, bitacora-mcp, bitacora-cli (23 lib tests incl. in-process reads, local write session with `--allow-writes`, forwarding to a real `serve` with token, wrong token, other graph), xtask; `bitacora-app --bin bitacora` (parse dispatch test).
- `cargo clippy -D warnings --all-targets` on index, mcp, cli, app, xtask; `cargo fmt`; `xtask check-deps` OK; `cargo machete` clean.
- Smoke with the built `target/debug/bitacora` on a copy of `logseq-docs`: `tasks --open`, `tasks --tag docs --json`, `search`, `query`, `tools | head` (no panic), tool error exit 2, write refused without `--allow-writes`, `call append_block --allow-writes` then visible in `tasks --page`.
- Not run: full `bitacora-app` lib test suite (only `main.rs` changed). `cargo deny check` fails on **pre-existing** advisories (serde_json RUSTSEC-2026-0649/0650/0659, url RUSTSEC-2026-0592, git2 RUSTSEC-2026-0706, zip RUSTSEC-2026-0545..0548, chrono unmaintained, yanked serde/pin-project-lite); not touched here, needs its own dependency pass.

## Follow-ups
- Tag filter does not expand page aliases (Logseq's alias closure); an alias tag redirects to the declaring page only.
- Dependency advisories pass (see above).
