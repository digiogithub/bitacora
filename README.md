# Bitacora

A fast, cross-platform desktop outliner for your **Logseq Markdown graphs**, written in Rust with [GPUI](https://www.gpui.rs/) and [GPUI Kit](https://gpui-kit.com/).

- **Logseq-compatible**: opens an existing Logseq graph folder and keeps its paths, file names and Markdown format intact. You can keep using Logseq on the same graph.
- **Own index**: SQLite + FTS5 for instant search, backlinks, journals and tasks.
- **Git sync built in**: automatic commit / pull / push; metadata conflicts resolve themselves, content conflicts are shown block by block — never as conflict markers in your notes.
- **MCP server**: an always-on Model Context Protocol endpoint over HTTP (localhost, token-protected) so AI agents can search and edit your notes.

**New in 2.0:** a redesigned, frameless interface (Bitacora Light/Dark), reopen-last-graph and a Graph menu, a tasks view, a Context/Agent right panel, a graph view with settings and SVG/PNG export, and an optional [Pando](docs/user/pando-setup.md) integration for semantic search, chat with approved edits, ghost text and Compose with AI (all off until you opt in, per graph). See [What is new](docs/user/whats-new-2.0.md), the [upgrade guide](docs/user/upgrade-from-1x.md) and the [CHANGELOG](CHANGELOG.md).

## Command line (for agents and scripts)

`bitacora` alone opens the app. Any subcommand runs headless against your graph (default: `--graph`, `$BITACORA_GRAPH`, or the graph you opened last):

```bash
bitacora tasks --open --tag work            # open tasks tagged #work (also inherited from parents)
bitacora tasks --overdue                     # open tasks whose scheduled/deadline date is past
bitacora tasks --done --scheduled-from -1w   # done tasks scheduled in the last week
bitacora tasks --upcoming 7 --json           # due in the next 7 days, as JSON
bitacora search "release plan"
bitacora page "Project X"                    # or --tree for the block tree with UUIDs
bitacora query '(and (task TODO) [[Project X]])'
bitacora tools                               # every MCP tool and its arguments
bitacora call append_block '{"page":"today","content":"TODO call Ana"}'
```

Reads work whether or not the app is running. Set `BITACORA_MCP_TOKEN` (a token from Settings › Agents) to route every call through the running app, including edits with undo. Without the app, edits need `--allow-writes` (`--allow-deletes` for deletes and renames). Exit codes: 0 ok, 1 setup error, 2 tool error. `bitacora-cli` offers the same commands.

> Status: 2.0 release preparation. See [docs/architecture.md](docs/architecture.md) and the backlog (gintrack project `BIT`).

## Documentation

- [User guide](docs/user/README.md)
- [Changelog](CHANGELOG.md)
- [Architecture & decisions](docs/architecture.md)
- [Knowledge base index](docs/README.md)
- [Contributor / agent guide](AGENTS.md)

## License

[MIT](LICENSE)
