---
name: ikb
description: |
  CLI reference for Iceberg (`ikb` / `iceberg`, `.loro` store): data model, commands, Line-DSL, POV/secret limits, refusal rules, and common mistakes. Served by `ikb skill show`.
---

# Iceberg CLI Mechanics (`ikb`)

> **Pre-1.0:** Back up the `.loro` file before upgrading `meridian-iceberg`; newer versions may not open older files.

Iceberg (`ikb` / `iceberg`) stores continuity facts as linked records and refuses contradictory writes.

- **Nodes**: `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread`, `Group`, `Constraint` (IDs like `c:ann`, `f:poison`).
- **Assertions**: edges, deliveries, beliefs, reader knowledge, signals; IDs start with `^` (name ones you'll cite; the CLI invents the rest).
- **Two clocks**: integer `t_story` (in-world) and `t_page` (reader order). Leave either out until known (`caused_by` checks order once numbered); use one `t_page` unit for the whole store (e.g. chapter number or `chapter * 100 + scene`).
- **Status**: `committed` is canon; `tentative` and `hypothetical` are ideas (omitted from most views without `--include-tentative`).

## Start

Default store: `./.iceberg/main.loro` (override with `--kb FILE.loro` or `IKB_PATH`). Add `--json` to any command for structured output.

```bash
ikb init
ikb apply <<'DSL'
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: p:cellar [Place committed] {"name":"Cellar"}
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"]}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
:: f:custom [Fact committed] {"text":"The host always drinks first","visibility":"common"}
c:ann -located_at-> p:hall ^ann_at [committed] {"valid_from_page":3,"valid_from_story":3}
DSL
ikb check
```

`apply` is atomic; `--dry-run` only checks. Full record, field, and relation reference: `ikb skill show schema`.

## Look before you write

```bash
ikb find "poison wine"                       # search; reuse returned IDs
ikb recall e:toast                           # one record of any status, with quotes
ikb slice relations c:ann                    # linked records
ikb slice trace_forward f:poison             # what rests on it, before changing it
ikb pov c:ann --page 3 --detail compact      # Ann's view at end of page 3
ikb find wine --mode reader --page 3         # reader view at page 3
ikb expand place:p:hall --mode reader --page 3 --include-quotes
```

`--detail compact` drops spans/bookkeeping; `names_only` is shorter. Slices cap at 15 records and note truncation.

## Write

`ikb node` updates only named fields; values parse as JSON when valid (lists need brackets).

```bash
ikb node c:ann --set 'aliases=["Annie"]' --set lifecycle=alive
ikb node o:cup --kind Object --set "name=Silver cup" --set unique=true
ikb edge c:bo holds o:cup --id ^bo_cup
```

Secrets take two steps — delivery, then the belief citing it:

```bash
ikb delivery c:ann private_speech --id ^warning --fact f:poison --event e:toast --t-story 3 \
  --speech "Do not drink." --summary "The cook warns Ann"
ikb belief c:ann knows_true f:poison --via told_by --delivery ^warning --id ^ann_knows
ikb reader f:poison --page 12
```

**Secrets & POV limits:**
- A fact or thread appears in `ikb pov` only for a reason, set by its `visibility`:

| `visibility` | Who sees it in `ikb pov` |
|---|---|
| `common` | Everyone |
| `local` (default) | Holders of `knows_true`, `suspects` or `uncertain` on it; for a thread, also anyone at its `setup_event_id` |
| `secret` | Holders of `knows_true` only. For a secret fact, record a delivery or direct observation (below). |

- `believes_false`, `misremembers` and `unaware` never show a character the record. When someone suspects or has a secret wrong, write what they think as its own `local` fact and point the belief there; aiming it at the secret warns `belief-on-hidden-secret`.
- Others see a character's `name`, `aliases` and `public_role`, never `social_role`, `voice_notes`, `boundaries` or `skills_and_limits`. If `name` gives something away ("Amber (clone)"), set `public_name`: views then show it instead and drop the aliases.
- `ikb pov` takes a `Char` ID (not `Group`). Pass `--page N` so later chapters don't leak, or `--story N` for what they knew at that in-world time (use it for a flashback).
- With `--page` or `--story`, a record waits for its latest date and that of the event or delivery it cites. Put `valid_from_page` and `valid_from_story` on edges and beliefs, or cite a dated `--event`, `--source-event` or `--delivery`. A dated belief can show its holder an undated fact or thread under the rules above. A dated `reader_knows` can show one to the reader, even if it is secret. Otherwise only `common` facts, rules and named people, places, things and groups may stay undated.
- Silent secret acts can use `--via observed --source-event e:...` when the character is in the non-dream event's `actors`, `participants`, or `observers`, the secret fact has an `about` edge to that event, and the belief does not predate the event.

## When a write is refused

Nothing was saved. Follow `error:` or run `ikb skill show errors`.

| Exit | Meaning |
|---|---|
| 0 | Done (warnings saved; inspect with `ikb check`) |
| 1 | Bad usage, unknown ID/branch, or file error (`valid options` lists allowed values) |
| 2 | Rule refused the write, merge conflict, or failed check |

Triage every refusal against accepted prose:
1. **Record incomplete/wrong, prose supports the fix** — fix and retry.
2. **Prose doesn't support it (or contradicts canon)** — report exact lines to the author; never invent a delivery.
3. **Intentional retcon, waiver, or rule change** — ask the author first.

Never bypass a rule by distorting truth: don't lower `visibility`, soften `Constraint.rigor`, claim `author_stated`/`text_explicit` for inferences, or set `IKB_TRUST_MODE`.

## Workflows

**Recording after drafting.** Link accepted prose quotes; leave loose details `ambient` (default) so they don't nag.

```bash
mkdir -p ikb-sample && printf 'Bo raised the cup.\n\nAnn saw the cook flinch.\n' > ikb-sample/ch01.md
ikb node e:toast --doc ch01.md --quote "Bo raised the cup."
ikb node t:cook --kind Thread --set "summary=Why did the cook flinch?" --doc ch01.md --quote "Ann saw the cook flinch."
```

**Planning and payoffs.** Mark reader-owed threads `promised`; track overdue setups, unready scenes, and late-found payoffs.

```bash
ikb node t:wine --kind Thread --set "summary=Who poisoned the wine?" --set commitment=promised \
  --set setup_event_id=e:toast --set target_payoff_page=40
ikb slice open_setups --page 45
ikb node e:duel --kind Event --set "summary=Ann accuses Bo" --set 'actors=["c:ann","c:bo"]' --set canon_status=tentative
ikb edge e:duel depends_on f:poison --canon-status tentative   # canon may not point at an idea
ikb slice readiness --page 12
ikb recall t:wine
ikb node t:key --kind Thread --set "summary=The cellar key" --set needs_plant_before_page=10
ikb slice needs_plant
```

**Changing the past.** Trace dependents, test on a branch, and supersede + re-point in one batch.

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

## Prose links & edits

`--doc` paths (`doc_id`) are relative to `--root`.

```bash
ikb verify-spans --root ikb-sample           # exit 2 if any quote drifted
ikb rename-preview Bo Beau --root ikb-sample --json | ikb splice --root ikb-sample --edits - --dry-run
```

Fix what `verify-spans` flags before adding records. `splice` edits Markdown all-or-none; pass one `--root` per manuscript, don't save target files mid-run, and if interrupted, use `verify-spans` and `rename-preview` to see what remains.

## Common mistakes

| Instead of | Do |
|---|---|
| A DSL node line to change one field | `ikb node ID --set` (a node line replaces the whole node, spans included) |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `suspects` on the secret itself | `suspects` on a separate `local` fact in the character's words |
| An undated edge you expect in `ikb pov --page N` | `valid_from_page` on it |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
