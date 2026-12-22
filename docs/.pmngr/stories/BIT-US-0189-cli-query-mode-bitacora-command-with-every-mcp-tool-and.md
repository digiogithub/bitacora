---
id: BIT-US-0189
type: story
title: "CLI query mode: `bitacora <command>` with every MCP tool and task filters"
status: done
priority: high
parent: BIT-EP-0010
author: mcp
labels: [bitacora-cli, bitacora-app, bitacora-mcp, cli]
created: 2026-12-22T21:15:08Z
updated: 2026-12-22T21:15:08Z
---

## Description
As an AI agent or terminal user, I want to query (and, when allowed, edit) a graph from the command line with every MCP tool capability, and list tasks by tag, status and dates. `bitacora` with no arguments opens the desktop app; with a subcommand it acts as the CLI.

## Acceptance Criteria
- `bitacora <command>` and `bitacora-cli <command>` share commands: info, search, page, block, pages, journals, today, backlinks, tasks, query, tools, call (+ serve, reindex, sync, doctor, semantic).
- `tasks`: --open/--done/--status, --tag (path-refs), --page, --priority, --scheduled-*/--deadline-*/--due-* ranges, --overdue, --upcoming N; relative days.
- Reads work in-process from the index; with a token calls go through the running instance; writes outside a running instance need --allow-writes (--allow-deletes).
- MCP `tasks` gains tag, scheduled_after, deadline_after, due_before, due_after.

## Notes
ADR-037; [[cli-query-mode-plan]]; [[2026-12-22-cli-query-mode]]. Also fixed MCP tools publishing empty argument schemas. Released in 2.5.0.
