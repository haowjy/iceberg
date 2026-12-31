---
name: ikb
description: |
  Experimental. Machine-check a story's hard continuity facts via the `ikb` CLI (`.loro` store): who knows what, deaths, unique custody, causal order, promised payoffs, and quote checks. Unrelated to `/iceberg-theory`. Invoke manually with `/ikb`.
model-invocable: false
license: Apache-2.0
metadata:
  type: reference
---

# Iceberg (`ikb`) — Experimental

## Setup & Mechanics

Runs locally on macOS or Linux (WSL on Windows) with Python `>=3.12` (not browser-only or hosted agents).

1. Check `command -v ikb`. If missing, **ask before installing** (`uv tool install 'meridian-iceberg[loro]'` or `pip install 'meridian-iceberg[loro]'`).
2. Before your first `ikb` write or query in a session, load the installed binary's exact rules and CLI mechanics:
   - `ikb skill show` — data model, commands, Line-DSL, POV/secret limits, and refusal rules
   - `ikb skill show schema` — every node kind, field, and relation (before batching new record types)
   - `ikb skill show errors` — every validation rule and repair (when a write is refused)

## Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md`, layout, and author instructions first. Do not edit prose chapters or existing `kb/` notes unless asked.

- **Markdown owns prose notes; Iceberg owns checked invariants.** When a project keeps `kb/`, outlines, inline comments, or work notes, keep voice guides, character depth (`wants`, `motive`, `wound`, `voice_notes`), worldbuilding prose, summaries, brainstorms, and session state there — do not duplicate them in Iceberg. Record only what benefits from graph checking or POV filtering, aligned to scene boundaries: thin entities (`Char`, `Place`, `Object`, `Group`), key `Event` records and causal links, secrets + deliveries + beliefs + reader reveals (facts and threads start `visibility=local`, seen only by those with a reason to know; mark world basics `common` and guarded ones `secret`), `promised` threads, hard `Constraint` rules, and unique custody/locations. *(Projects with no Markdown notes may use Iceberg more broadly.)*
- **Run at natural checkpoints, not mid-draft.** Update the store and run `ikb verify-spans --root <manuscript-dir>` and `ikb check` after an accepted chapter or edit, before a retcon, or at arc planning.
- **Accepted prose is ground truth.** When prose, `kb/`, and Iceberg disagree, check accepted chapters and flag the contradiction to the author.
- **State actual coverage.** `ikb check` returning `OK` only checks recorded facts — name which chapters or scope are in the store.

## Common Mistakes

| Instead of | Do |
|---|---|
| A DSL node line to change one field | `ikb node ID --set` (a node line replaces the whole node, spans included) |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
