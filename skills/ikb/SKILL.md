---
name: ikb
description: |
  Experimental. Machine-check a story's hard continuity facts via the `ikb` CLI, kept as inline hidden `<!-- ikb` comments in `.md` chapters and `.ikb` files: who knows what, deaths, unique custody, causal order, promised payoffs, passage links, and clean reader output. Unrelated to `/iceberg-theory`. Invoke manually with `/ikb`.
model-invocable: false
license: Apache-2.0
metadata:
  type: reference
---

# Iceberg (`ikb`) — Experimental

## Setup & Progressive Lookup

Runs locally as a native binary (macOS, Linux, Windows).

1. Check `command -v ikb`. If missing, **ask before installing**: `curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh`, [GitHub Releases](https://github.com/haowjy/iceberg/releases), `cargo install meridian-iceberg-cli`, or `uv tool install meridian-iceberg`.
2. Load only what you need from the installed binary:
   - **Read-only checks & queries** (`check`, `passage`, `prose`, `pov`, `find`, `slice`, `render`): run directly (`--help` for flags).
   - **Authoring or editing records**: run `ikb skill show` once per session for Line-DSL, slices, POV/secret limits, and common mistakes.
   - **New record kind or relation**: `ikb skill show schema <Kind>` (e.g. `Event`, `Belief`, `Parallel`, `relations`, `directives`).
   - **Diagnostic repair**: `ikb skill show errors <code|rule>`.

## Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md` and author instructions first. Put shared world records (cast, places, rules, outline) in `.ikb` files or visible fenced `ikb` blocks in `kb/` notes; put passage-bound records in hidden `<!-- ikb ... -->` comments above their paragraph in `.md` chapters.

- **Record only what connects.** Keep voice guides, character depth, worldbuilding prose, and brainstorms in plain Markdown `kb/` notes. In Iceberg, record only beats that something else rests on, conceals, contradicts, pays off, or echoes.
- **Hidden from readers.** `<!-- ikb` comments attach to the next paragraph below (`--\u003e` for `-->` inside JSON). Use `ikb prose CHAPTER.md` for blind readers or publishing. Iceberg never writes to `.md` files (`ikb fmt` formats `.ikb` files only).
- **Checkpoints & refactoring.** Run `ikb check` after prose edits (read edit notes and resting passages), inspect neighbors with `ikb passage FILE.md:LINE`, and use `Problem` + `ikb slice problems` / `without` when fixes stall (never touch author `keep` records or pass `--as author`).
- **Accepted prose is ground truth.** Report prose-vs-KB contradictions to the author; never invent deliveries or weaken `visibility`/`rigor` to silence a check. Always state which chapters/scope have records when reporting `OK`.
