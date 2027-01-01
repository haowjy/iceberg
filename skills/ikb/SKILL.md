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

## Setup & Mechanics

Runs locally as a native binary on macOS, Linux, or Windows (not browser-only or hosted agents).

1. Check `command -v ikb`. If missing, **ask before installing**: run `curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh` (macOS/Linux), download a prebuilt binary from [GitHub Releases](https://github.com/haowjy/iceberg/releases), run `cargo install meridian-iceberg-cli`, or install the native binary wheel via `uv tool install meridian-iceberg` / `pip install meridian-iceberg`.
2. Load only what you need from the installed binary:
   - **Read-only checks & queries** (`ikb check`, `ikb passage`, `ikb prose`, `ikb pov`, `ikb find`, `ikb slice`, `ikb render`): run directly without loading the full guide first (use `--help` if you need flags).
   - **Authoring or editing records**: load `ikb skill show` once in a session for Line-DSL, hidden `<!-- ikb` comments, POV/secret limits, and workflow mechanics.
   - **Before writing a new record kind or relation**: load just that entry with `ikb skill show schema <Kind>` (e.g. `Event`, `Belief`, `relations`, `directives`; omit `<Kind>` only for the full reference).
   - **When `ikb check` reports a diagnostic**: look up just that rule (~12 lines) with `ikb skill show errors <code|rule>` (e.g. `epistemic-leak-secret` or `R6_EPISTEMIC_LEAK`).

## Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md`, layout, and author instructions first. Put shared world records (cast, places, rules, outline) in `.ikb` files or visible fenced `ikb` blocks in `kb/` notes; put passage-bound records directly in hidden `<!-- ikb ... -->` comments right above their paragraph in `.md` chapters.

- **Record only what connects.** Do not annotate every line or paragraph. Record only what something else rests on, conceals, contradicts, or pays off: thin entities (`Char`, `Place`, `Object`, `Group`), turning-point `Event` records and causal links, secrets + deliveries/sayings + beliefs + reader reveals (facts and threads start `visibility=local`; mark world basics `common` and guarded ones `secret`), `promised` threads, hard `Constraint` rules, unique custody/locations, and `Voice`/`Image`/`Saying` records only when something rests on them (speech that discloses a secret, a lie or mistake, a narrator hiding what they know, a shifting or delayed name, or an image that returns — never routine banter or one-off dead metaphors). Keep voice guides, character depth, worldbuilding prose, brainstorms, and session state in plain Markdown `kb/` notes.
- **Hidden from readers.** Comments opening with `<!-- ikb` (any letter case) attach records to the next paragraph below them (blank lines or not; write `--\u003e` in JSON instead of literal `-->`). Any other HTML comment is ignored. Use `ikb prose CHAPTER.md` for blind readers or publishing so no comment or hidden record ever appears.
- **Full loop at natural checkpoints.** Write inline `<!-- ikb` blocks on load-bearing paragraphs -> edit prose -> run `ikb check` (read any edited-paragraph notes and every passage elsewhere resting on them) -> fix records -> ask `ikb passage FILE.md:LINE` to inspect what connects -> run `ikb fmt` (formats `.ikb` files only; Iceberg never writes to a `.md` chapter). When fixes fail repeatedly or excuses (`rationalizes`) pile up, record `Problem` nodes and run `ikb slice problems` / `ikb slice without` (never touch author `keep` records). Only the author may pass `--as author`.
- **Accepted prose is ground truth.** When prose, `kb/`, and Iceberg disagree, check accepted chapters and flag the contradiction to the author.
- **State actual coverage.** `ikb check` returning `OK` only checks recorded facts — name which chapters or scope have records.

## Common Mistakes

| Instead of | Do |
|---|---|
| Recording every paragraph | Record only beats something else rests on or connects to |
| Recording every line of dialogue as a `Saying` | Record a `Saying` only when something rests on it, or it is a lie, mistake, withholding, shifting/delayed name, or returning image |
| Writing `-->` inside a JSON string in `<!-- ikb` | Write `--\u003e` |
| A second line for an ID, to add a field | Edit the first line |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
