---
name: ikb
description: |
  Experimental. Machine-check a story's hard continuity facts via the `ikb` CLI, kept as lines in plain `.ikb` files: who knows what, deaths, unique custody, causal order, promised payoffs, and quote checks. Unrelated to `/iceberg-theory`. Invoke manually with `/ikb`.
model-invocable: false
license: Apache-2.0
metadata:
  type: reference
---

# Iceberg (`ikb`) — Experimental

## Setup & Mechanics

Runs locally as a native binary on macOS, Linux, or Windows (not browser-only or hosted agents).

1. Check `command -v ikb`. If missing, **ask before installing**: run `curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh` (macOS/Linux), download a prebuilt binary from [GitHub Releases](https://github.com/haowjy/iceberg/releases), run `cargo install meridian-iceberg-cli`, or install the native binary wheel via `uv tool install meridian-iceberg` / `pip install meridian-iceberg`. To convert an older `.loro` store to plain text, run `ikb export --from-loro FILE.loro --out DIR` (or point `iceberg.toml` at it with `kb = "FILE.loro"`).
2. Load only what you need from the installed binary:
   - **Read-only checks & queries** (`ikb check`, `ikb pov`, `ikb find`, `ikb slice`, `ikb render`, `ikb verify-spans`): run directly without loading the full guide first (use `--help` if you need flags).
   - **Authoring or editing `.ikb` files**: load `ikb skill show` once in a session for Line-DSL, POV/secret limits, and workflow mechanics.
   - **Before writing a new record kind or relation**: load just that entry with `ikb skill show schema <Kind>` (e.g. `Event`, `Belief`, `relations`, `directives`; omit `<Kind>` only for the full reference).
   - **When `ikb check` reports a diagnostic**: look up just that rule (~12 lines) with `ikb skill show errors <code|rule>` (e.g. `epistemic-leak-secret` or `R6_EPISTEMIC_LEAK`).

## Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md`, layout, and author instructions first. Do not edit prose chapters or existing `kb/` notes unless asked. Put records in `.ikb` files, a chapter's in `CHAPTER.md.ikb` beside it; put a fenced `ikb` block in a `kb/` note only if the author wants records there, and never in a chapter.

- **Markdown owns prose notes; Iceberg owns checked invariants.** When a project keeps `kb/`, outlines, inline comments, or work notes, keep voice guides, character depth (`wants`, `motive`, `wound`, `voice_notes`), worldbuilding prose, summaries, brainstorms, and session state there — do not duplicate them in Iceberg. Record only what benefits from graph checking or POV filtering, aligned to scene boundaries: thin entities (`Char`, `Place`, `Object`, `Group`), key `Event` records and causal links, secrets + deliveries + beliefs + reader reveals (facts and threads start `visibility=local`, seen only by those with a reason to know; mark world basics `common` and guarded ones `secret`), `promised` threads, hard `Constraint` rules, and unique custody/locations. *(Projects with no Markdown notes may use Iceberg more broadly.)*
- **Run at natural checkpoints, not mid-draft.** After an accepted chapter or edit, run `ikb check CHAPTER.md`, read the paragraphs it lists, update the records, then run `ikb stamp CHAPTER.md` and `ikb verify-spans`. Run `ikb check` before a commit, before a retcon, and at arc planning. Use `ikb render --out notes.md` when the author wants a readable Markdown translation with clickable `.md` links and inline passage previews. Only the author may pass `--as author`.
- **Accepted prose is ground truth.** When prose, `kb/`, and Iceberg disagree, check accepted chapters and flag the contradiction to the author.
- **State actual coverage.** `ikb check` returning `OK` only checks recorded facts, and a current stamp only says the notes were reviewed — name which chapters or scope have records.

## Common Mistakes

| Instead of | Do |
|---|---|
| A second line for an ID, to add a field | Edit the first line |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
