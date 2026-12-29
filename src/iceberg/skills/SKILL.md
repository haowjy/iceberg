---
name: iceberg
description: Keep a story's facts straight from the command line with iceberg (ikb). Use when drafting, planning, revising or checking long fiction that has an Iceberg knowledge base (a .loro file), or when starting one - who knows what and when, promises owed to the reader, what a change breaks, whether quotes still match the prose.
---

# Iceberg

Iceberg stores a story as small linked records and refuses writes that contradict each other: a dead man acting, a character knowing a secret nobody told them, a payoff before its setup. `ikb` and `iceberg` are the same command.

- **Nodes**: `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread` (an open question or promise), `Group`, `Constraint` (a rule). Their IDs look like `c:ann` or `f:poison`.
- **Assertions** link nodes: edges, deliveries (who was told what), beliefs, what the reader knows, signals. Their IDs start with `^`.
- **Two clocks**: `t_story` is when something happens in the world, `t_page` where the reader meets it. Either may be left out.
- **Status**: `committed` is canon. `tentative` and `hypothetical` are ideas, and most views leave them out until you add `--include-tentative`.

## Start

The store is `./.iceberg/main.loro` unless you pass `--kb FILE.loro` or set `IKB_PATH`. Add `--json` to any command for structured output.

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

`apply` writes every line or none; `--dry-run` only checks. Every line form, field and relation: `iceberg skill show schema`.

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
ikb node c:ann --set 'wants=["the truth"]' --set "motive=Her brother died here"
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

## When a write is refused

Nothing was saved. The `error:` line says what to do; do that and write again. `iceberg skill show errors` explains each rule and gives a repair.

| Exit | Meaning |
|---|---|
| 0 | Done |
| 1 | The command, an ID or a file was wrong. `valid options` lists what you could have said |
| 2 | A rule refused the write, a merge conflicts, or a check failed |

**Never get past a rule by making the story less true.** Do not set `secret` to false, soften a `Constraint`'s `rigor`, claim `author_stated` or `text_explicit` for something you inferred, or set `IKB_TRUST_MODE`. That variable is the author's. If a rule is wrong for this story, say so and leave the record alone.

## Work the way the author works

**Drafting first, notes after.** Record what the prose established, with the quote. Keep loose details `ambient` (the default), so they never nag. Leave a hot note for the next session; no character or reader view shows it.

```bash
mkdir -p book && printf 'Bo raised the cup.\n\nAnn saw the cook flinch.\n' > book/ch01.md
ikb node e:toast --doc ch01.md --quote "Bo raised the cup."
ikb node t:cook --kind Thread --set "summary=Why did the cook flinch?" --doc ch01.md --quote "Ann saw the cook flinch."
ikb node f:next_1 --kind Fact --set role=hot_note --set canon_status=tentative --set "text=Next: Ann follows the cook"
ikb find next --include-tentative            # the next session starts here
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

**An idea that does not fit.** Look in the workshop before you pitch something. Shelve what is good but misplaced, retract what is wrong, and always give the reason.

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

**Reading blind.** To write from one head or read as a stranger, use only what that view returns.

```bash
ikb pov c:ann --place p:hall --chars c:bo --page 3
ikb find wine --mode reader --page 3
ikb expand place:p:hall --mode reader --page 3 --include-quotes
```

## Keep the prose and the records together

```bash
ikb verify-spans --root book                 # does every quote still match? exit 2 if not
ikb rename-preview Bo Beau --root book --json | ikb splice --root book --edits - --dry-run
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
| Deleting | `shelve`, `retract` or `supersede`, with a reason |
| Writing `formal_spec` or `locked_hashes` | Leave them alone. Only the author confirms those |
| Committing a guess | `canon_status=tentative` until the author or the text settles it |
