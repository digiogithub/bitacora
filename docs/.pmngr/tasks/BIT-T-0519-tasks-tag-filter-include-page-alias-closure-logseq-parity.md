---
id: BIT-T-0519
type: task
title: "Tasks tag filter: include page alias closure (Logseq parity)"
status: todo
priority: medium
parent: BIT-US-0189
author: mcp
labels: [bitacora-index, bitacora-mcp, cli]
created: 2026-12-22T21:47:47Z
updated: 2026-12-22T21:47:47Z
---

## Description
`bitacora tasks --tag X` and the MCP `tasks` tool `tag` argument match only the resolved page (`TaskFilter.ref_page_id`). Logseq's `[[X]]` filter also matches references to X's aliases (symmetric 2-hop alias closure). Tasks linking an alias of X are missed today.

## Acceptance Criteria
- `TaskFilter` accepts the alias closure (`IndexReader::alias_closure`) and matches path-refs of any page in it.
- Index test: task tagged with an alias of X is returned for `ref` X and vice versa.
- MCP/CLI test covering an aliased tag.

## Notes
Owner decision 2026-12-22 (Q2 = A, next cycle). See [[2026-12-22-cli-query-mode]] follow-ups.
