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

Iceberg is a local continuity checker (`ikb` and `iceberg` are the same command). It stores a story's hard continuity facts as small linked records and refuses writes that contradict them: a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.

## Setup & Environment

Iceberg runs locally on macOS or Linux (WSL on Windows) with Python `>=3.12`. It does not work in browser-only chats or hosted agents without local Python.

Check whether `ikb` is installed with `command -v ikb`. If it is missing, **ask the author before installing** and offer one of:

```sh
uv tool install meridian-iceberg
# or:
pip install meridian-iceberg
```

## Role Alongside Story Notes (`kb/`)

Yield to the project's `AGENTS.md`, layout, and author instructions first. Do not rewrite prose chapters or existing `kb/` notes unless asked.

- **Keep human-readable notes in Markdown; keep checked invariants in Iceberg.** When a project already keeps story notes (`kb/`, outlines, inline comments, work docs), keep voice guides, character depth (`wants`, `motive`, `wound`, `voice_notes`), worldbuilding prose, chapter summaries, brainstorms, and session state there — do not duplicate them in Iceberg. Put only what benefits from graph checking or POV filtering into Iceberg, aligned to natural scene boundaries:
  - Thin entity records (`Char`, `Place`, `Object`, `Group`) with canonical names, aliases, and `lifecycle`
  - Key `Event` records (`actors`, `observers`, `kills`, `location_id`, `t_story`, `t_page`) and causal links
  - Secrets, `Delivery` records, `Belief` assertions, and `Reader` reveals
  - Promised setups/payoffs (`Thread` with `commitment=promised`) and hard world `Constraint` rules
  - Unique-object custody (`holds`) and locations (`located_at`) where continuity matters
  *(If a project has no Markdown notes at all, Iceberg can also hold `hot_note`, `workshop`, and character-depth fields.)*
- **Run at natural checkpoints, not mid-draft.** Update the store and run `ikb verify-spans` / `ikb check` after an accepted chapter or edit, before a retcon (`trace_forward` + branch), or at arc planning — not while drafting rough prose.
- **Query it when it saves real work.** Use `ikb pov <char-id> --page N` for one character's view up to page `N` (common-knowledge facts plus secrets they have learned), `ikb find QUERY --mode reader --page N` for blind reader checks, `ikb slice open_setups` / `readiness` for planning, and `ikb slice trace_forward` before changing earlier canon.
- **Accepted prose is ground truth.** When prose, `kb/`, and Iceberg disagree, check the accepted chapters and flag the contradiction to the author.
- **State what is actually covered.** `ikb check` returning `OK` only proves that the *recorded* facts do not contradict each other — say which chapters or scope are in the store so a sparse graph never looks like full-book verification.

## Data Model

- **Nodes**: `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread` (an open question or promise), `Group`, `Constraint` (a rule). Their IDs look like `c:ann` or `f:poison`.
- **Assertions** link nodes: edges, deliveries (who was told what), beliefs, what the reader knows, signals. Their IDs start with `^`.
- **Two clocks**: `t_story` is when something happens in the world, `t_page` where the reader meets it. Both are integers (either may be left out). Pick one `t_page` unit for the whole store (such as chapter number, or `chapter * 100 + scene`), follow whatever the store already uses, and record the choice in the project's notes.
- **Status**: `committed` is canon. `tentative` and `hypothetical` are ideas, and most views leave them out until you add `--include-tentative`.

## Start

The store is `./.iceberg/main.loro` unless you pass `--kb FILE.loro` or set `IKB_PATH`. Add `--json` to any command for structured output. The examples below share one made-up story; adapt them rather than running them in the author's project.

```bash
ikb init
ikb apply <<'DSL'
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: p:cellar [Place committed] {"name":"Cellar"}
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"]}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","secret":true}
c:ann -located_at-> p:hall ^ann_at [committed] {}
DSL
ikb check
```

`apply` writes every line or none; `--dry-run` only checks. Full record, field, and relation reference: open `references/schema.md` or run `iceberg skill show schema`.

## Look before you write

```bash
ikb find "poison wine"                       # search; use the ID it returns, do not make a second one
ikb recall e:toast                           # one record of any status, with its quotes
ikb slice relations c:ann                    # what is linked to it
ikb slice trace_forward f:poison             # what rests on it, before you change it
ikb pov c:ann --page 3 --detail compact      # what Ann may know when page 3 ends
```

`--detail compact` drops source spans and bookkeeping. `names_only` is shorter still. Slices return at most 15 records and say when they were cut.

## Write

`ikb node` changes only the fields you name. Values are JSON when they parse as JSON, so lists need brackets.

```bash
ikb node c:ann --set 'aliases=["Annie"]' --set lifecycle=alive
ikb node o:cup --kind Object --set "name=Silver cup" --set unique=true
ikb edge c:bo holds o:cup --id ^bo_cup
```

A character learns a secret in two steps, first the delivery, then the belief that cites it:

```bash
ikb delivery c:ann private_speech --id ^warning --fact f:poison --event e:toast --t-story 3 \
  --speech "Do not drink." --summary "The cook warns Ann"
ikb belief c:ann knows_true f:poison --via told_by --delivery ^warning --id ^ann_knows
ikb reader f:poison --page 12                # the reader finds out on page 12
```

**Marking secrets and current POV limits:**
- Facts and threads **not** marked `secret=true` are treated as common knowledge and show in every character's `ikb pov` view. Set `secret=true` on any `Fact` or `Thread` that another character might not know.
- `ikb pov` currently shows a `secret=true` fact (and beliefs about it) only when the character has a `knows_true` belief — `suspects`, `uncertain`, and `believes_false` beliefs on secrets stay hidden from `pov` (inspect them in author view with `ikb recall`).
- A character who performs or witnesses a secret act silently cannot currently be recorded as `knows_true` via `observed` without a speech or `initial_fact` `DeliveryRecord` (`R6_EPISTEMIC_LEAK`). Leave the belief unrecorded rather than inventing speech.

## When a write is refused

Nothing was saved. The `error:` line says what to do; full rule explanations and repairs are in `references/errors.md` (or `iceberg skill show errors`).

| Exit | Meaning |
|---|---|
| 0 | Done (warnings, if any, are saved; inspect with `ikb check`) |
| 1 | The command, an ID, or a file was wrong. `valid options` lists what you could have said |
| 2 | A rule refused the write, a merge conflicts, or a check failed |

Treat every refusal as one of three things:
1. **The record is incomplete or wrong, and the accepted prose supports the fix** (for example, Ann is told on the page, but no delivery was recorded) — fix the record and retry.
2. **The prose does not support it** (nobody tells Ann, or the draft actually contradicts canon) — report the contradiction to the author with the exact lines. Never invent a missing delivery to clear a refusal.
3. **An intentional canon or rule change** (a retcon, waiver, or deliberate exception) — ask the author before changing canon.

**Never get past a rule by making the story less true.** Do not set `secret` to false, soften a `Constraint`'s `rigor`, claim `author_stated` or `text_explicit` for something you inferred, or set `IKB_TRUST_MODE`. That variable is the author's. If a rule is wrong for this story, say so and leave the record alone.

## Workflows

**Drafting first, recording after.** Record what accepted prose established, with the quote. Keep loose details `ambient` (the default), so they never nag.

```bash
mkdir -p ikb-sample && printf 'Bo raised the cup.\n\nAnn saw the cook flinch.\n' > ikb-sample/ch01.md
ikb node e:toast --doc ch01.md --quote "Bo raised the cup."
ikb node t:cook --kind Thread --set "summary=Why did the cook flinch?" --doc ch01.md --quote "Ann saw the cook flinch."
```

**Planning and payoffs.** Mark a thread `promised` when the reader is owed an answer. Ask what is overdue, and what a planned scene still lacks.

```bash
ikb node t:wine --kind Thread --set "summary=Who poisoned the wine?" --set commitment=promised \
  --set setup_event_id=e:toast --set target_payoff_page=40
ikb slice open_setups --page 45              # promises, most pressing first
ikb node e:duel --kind Event --set "summary=Ann accuses Bo" --set 'actors=["c:ann","c:bo"]' --set canon_status=tentative
ikb edge e:duel depends_on f:poison --canon-status tentative   # canon may not point at an idea
ikb slice readiness --page 12                # planned scenes that are not ready, and why
ikb recall t:wine                            # the exact words that planted it, for the payoff scene
```

**Out of order.** Leave `t_story` and `t_page` out until you know them. Link cause and effect with `caused_by`; order is checked once there are numbers.

**A payoff found late.** Say by which page its setup must be planted, then clear the queue.

```bash
ikb node t:key --kind Thread --set "summary=The cellar key" --set needs_plant_before_page=10
ikb slice needs_plant
```

**Shelving (only when not tracked in Markdown notes).** Shelve what is good but misplaced, retract what is wrong, and always give the reason.

```bash
ikb node f:twin --kind Fact --set "text=Bo has a twin" --set canon_status=tentative
ikb shelve f:twin --reason "Too early; try the last act"
ikb workshop list
ikb workshop revive f:twin
```

**Scaffolding.** Mark placeholders so they come down together. `dismantle` stops if canon rests on them.

```bash
ikb node e:stand_in --kind Event --set "summary=Something parts them" --set scaffolding=true
ikb dismantle e:stand_in --dry-run
ikb dismantle e:stand_in --reason "Replaced by the duel"
```

**Changing the past.** Trace what rests on it, then try the change on a branch. Replace a record and re-point whatever named it in one batch.

```bash
ikb slice trace_forward e:toast
ikb branch create what-if
ikb --branch what-if apply <<'DSL'
:: e:toast_2 [Event committed] {"supersedes":"e:toast","summary":"Ann proposes the toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:ann"]}
:: t:wine [Thread committed] {"summary":"Who poisoned the wine?","commitment":"promised","setup_event_id":"e:toast_2","target_payoff_page":40}
DSL
ikb diff main what-if
ikb merge what-if --dry-run
```

**Reading blind.** Always pass `--page N` so later chapters do not leak in; `ikb pov` takes a `Char` ID (not a `Group`). Remember the marking rules above: anything a character might not know must carry `secret=true`, and suspicions about secrets must be checked in author view with `ikb recall`.

```bash
ikb pov c:ann --place p:hall --chars c:bo --page 3
ikb find wine --mode reader --page 3
ikb expand place:p:hall --mode reader --page 3 --include-quotes
```

## Keep the prose and the records together

`--doc` paths (`doc_id`) are relative to `--root`.

```bash
ikb verify-spans --root ikb-sample           # does every quote still match? exit 2 if not
ikb rename-preview Bo Beau --root ikb-sample --json | ikb splice --root ikb-sample --edits - --dry-run
```

After an edit, fix the records `verify-spans` lists before you add new ones. `splice` applies exact edits to Markdown, all or none, and refuses if the text has moved. Give every splice of one manuscript the same `--root`: that is what makes them take turns. Do not save a chapter in an editor while one runs. If one is killed partway, some files may be changed and others not: `verify-spans` lists the linked passages that no longer match, and `rename-preview` lists what is left of a rename.

## Habits to drop

| Instead of | Do |
|---|---|
| A DSL node line to change one field | `ikb node ID --set`. A node line replaces the whole node, spans included |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| An assertion ID without `^` | `^ann_knows`. Name the ones you will cite again; the CLI invents the rest |
| Putting someone who is only talked about in `actors` | `mentions` |
| `origin_event_id` for how they found out | `source_event` is what they witnessed. `origin_event_id` is background and authorizes nothing |
| Editing a delivery | Supersede it. What was said stays said |
| Deleting | `shelve`, `retract`, or `supersede`, with a reason |
| Writing `formal_spec` or `locked_hashes` | Leave them alone. Only the author confirms those |
| Committing a guess | `canon_status=tentative` until the author or the text settles it |
