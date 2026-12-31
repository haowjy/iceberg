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

> **Backup before upgrading:** Iceberg is pre-1.0 (`0.x`) with no backward compatibility guarantees before `1.0`. Newer versions may not open older `.loro` files — back up the `.loro` file before upgrading `meridian-iceberg`.

Iceberg is a local continuity checker (`ikb` and `iceberg` are the same command). It stores hard continuity facts as linked records and refuses writes that contradict them: a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.

## 1. Check Setup & Load CLI Mechanics

Iceberg runs locally on macOS or Linux (WSL on Windows) with Python `>=3.12`. It does not work in browser-only chats or hosted agents without local Python.

1. Check `command -v ikb`. If it is missing, **ask the author before installing** and offer `uv tool install meridian-iceberg` or `pip install meridian-iceberg`.
2. Before running `ikb` writes or queries for the first time in a session, load the exact CLI mechanics for the installed binary:
   - `ikb skill show` — commands, Line-DSL, and workflows
   - `ikb skill show schema` — every node kind, field, and relation (load before batching new record types)
   - `ikb skill show errors` — every validation rule and repair (load when a write is refused)

## 2. Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md`, layout, and author instructions first. Do not rewrite prose chapters or existing `kb/` notes unless asked.

- **Keep human-readable notes in Markdown; keep checked invariants in Iceberg.** When a project already keeps story notes (`kb/`, outlines, inline comments, work docs), keep voice guides, character depth (`wants`, `motive`, `wound`, `voice_notes`), worldbuilding prose, chapter summaries, brainstorms, and session state there — do not duplicate them in Iceberg. Put only what benefits from graph checking or POV filtering into Iceberg, aligned to natural scene boundaries:
  - Thin entity records (`Char`, `Place`, `Object`, `Group`) with canonical names, aliases, and `lifecycle`
  - Key `Event` records (`actors`, `observers`, `kills`, `location_id`, `t_story`, `t_page`) and causal links
  - Secrets, `Delivery` records, `Belief` assertions, and `Reader` reveals
  - Promised setups/payoffs (`Thread` with `commitment=promised`) and hard world `Constraint` rules
  - Unique-object custody (`holds`) and locations (`located_at`) where continuity matters
  *(If a project has no Markdown notes at all, Iceberg can also hold `hot_note`, `workshop`, and character-depth fields.)*
- **Run at natural checkpoints, not mid-draft.** Update the store and run `ikb verify-spans --root <manuscript-dir>` and `ikb check` after an accepted chapter or edit, before a retcon (`trace_forward` + branch), or at arc planning — not while drafting rough prose.
- **Query it when it saves real work.** Use `ikb pov <char-id> --page N` for one character's view up to page `N` (common-knowledge facts plus secrets they have learned), `ikb find QUERY --mode reader --page N` for blind reader checks, `ikb slice open_setups` / `readiness` for planning, and `ikb slice trace_forward` before changing earlier canon.
- **Accepted prose is ground truth.** When prose, `kb/`, and Iceberg disagree, check the accepted chapters and flag the contradiction to the author.
- **Use one `t_page` unit for the whole store.** `t_story` and `t_page` are integers; pick one unit (such as chapter number or `chapter * 100 + scene`), follow whatever the store already uses, and record the choice in project notes.
- **State what is actually covered.** `ikb check` returning `OK` only proves the *recorded* facts do not contradict each other — name which chapters or scope are in the store so a sparse graph never looks like full-book verification.

## 3. Marking Secrets & Current POV Limits

- **Mark non-public facts and threads `secret=true`.** Facts and threads without `secret=true` are treated as common knowledge and appear in every character's `ikb pov` view.
- **Always pass `--page N` on restricted views.** `ikb pov` takes a `Char` ID (not a `Group`); without `--page N`, later chapters leak in.
- **Suspicious/uncertain beliefs on secrets stay hidden in `pov`.** `ikb pov` currently shows a `secret=true` fact only when the character has a `knows_true` belief (`suspects`, `uncertain`, and `believes_false` beliefs on secrets stay hidden — inspect them in author view with `ikb recall`).
- **Silent secret acts cannot use `observed` yet.** A character who performs or witnesses a secret act without speech cannot currently be recorded as `knows_true` via `observed` (`R6_EPISTEMIC_LEAK` requires a speech or `initial_fact` delivery). Leave the belief unrecorded rather than inventing speech.

## 4. When a Write Is Refused

Nothing was saved. Inspect the `error:` line and run `ikb skill show errors` if needed. Treat every refusal as one of three things:

1. **The record is incomplete or wrong, and the accepted prose supports the fix** (for example, a character is told on the page, but no delivery was recorded) — fix the record and retry.
2. **The prose does not support it** (nobody told them, or the draft actually contradicts canon) — report the contradiction to the author with the exact lines. Never invent a missing delivery to clear a refusal.
3. **An intentional canon or rule change** (a retcon, waiver, or deliberate exception) — ask the author before changing canon.

**Never get past a rule by making the story less true.** Do not set `secret` to false, soften a `Constraint`'s `rigor`, claim `author_stated` or `text_explicit` for something you inferred, or set `IKB_TRUST_MODE`.

## 5. Common Mistakes

| Instead of | Do |
|---|---|
| A DSL node line to change one field | `ikb node ID --set` (a DSL node line replaces the whole node, spans included) |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| An assertion ID without `^` | `^ann_knows` (name the ones you will cite again; the CLI invents the rest) |
| Putting someone only talked about in `actors` | `mentions` |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background and authorizes nothing |
| Editing a delivery | Supersede it — what was said stays said |
| Deleting a record | `shelve`, `retract`, or `supersede`, with a reason |
| Writing `formal_spec` or `locked_hashes` | Leave them alone — only the author confirms those |
| Committing a guess | `canon_status=tentative` until the author or the text settles it |
