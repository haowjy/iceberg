---
name: ikb
description: |
  CLI reference for Iceberg (`ikb` / `iceberg`): story facts as lines in `.ikb` files, data model, commands, POV/secret limits, errors, and common mistakes. Served by `ikb skill show`.
---

# Iceberg CLI Mechanics (`ikb`)

> **Pre-1.0:** Commit or back up your files before upgrading `meridian-iceberg`; newer versions may read them differently.

Iceberg keeps a story's continuity facts as linked records, one per line, in text files you edit. `ikb check` finds what contradicts what.

- **Nodes**: `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread`, `Group`, `Constraint` (IDs like `c:ann`, `f:poison`).
- **Assertions**: edges, deliveries, beliefs, reader knowledge, signals; IDs start with `^`.
- **Two clocks**: integer `t_story` (in-world) and `t_page` (reader order). Leave either out until known (`caused_by` checks order once numbered); use one `t_page` unit for the whole project (e.g. chapter number or `chapter * 100 + scene`).
- **Status**: `committed` is canon; `tentative` and `hypothetical` are ideas (omitted from most views without `--include-tentative`).

## Start

The project is the nearest folder, from where you are up, with an `iceberg.toml` or `.git` (or name it with `--root DIR`). Every `*.ikb` file in it, and every fenced `ikb` block in its `.md` notes, is read as one knowledge base. Keep `ikb` blocks out of manuscript chapters.

```bash
printf 'pack = "fiction"\n' > iceberg.toml
cat > world.ikb <<'IKB'
# People and places
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: p:cellar [Place committed] {"name":"Cellar"}
c:ann -located_at-> p:hall ^ann_at [committed] {"valid_from_page":3,"valid_from_story":3}

# The toast
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"]}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
:: f:custom [Fact committed] {"text":"The host always drinks first","visibility":"common"}
IKB
ikb check
```

`iceberg.toml` is optional in a git repo. It takes `pack` (`fiction` or `core`), `story_dirs` (chapter folders to track, such as `["story"]`) and `exclude` (folders, files or globs to leave out). A subfolder with its own `iceberg.toml` is a separate project.

Every field and relation, and the form of every line: `ikb skill show schema`. Add `--json` to any command for structured output.

## Look before you write

```bash
ikb find "poison wine"                       # search; reuse returned IDs
ikb recall e:toast                           # one record of any status, with quotes
ikb slice relations c:ann                    # linked records
ikb slice trace_forward f:poison             # what rests on it, before changing it
ikb pov c:ann --page 3 --detail compact      # Ann's view at end of page 3
ikb pov c:ann --page 3 --format md           # the same as a Markdown brief, for a prompt
ikb find wine --mode reader --page 3         # reader view at page 3
ikb expand place:p:hall --mode reader --page 3 --include-quotes
```

`--detail compact` drops spans/bookkeeping; `names_only` is shorter. Slices cap at 15 records and note truncation. While any line cannot be read, these commands refuse to answer: run `ikb check` and fix it first.

## Write

Edit the files: one record per line, one line per ID, anywhere in the project. Change a record by editing its line. Then run `ikb check`; `ikb fmt` tidies spacing and field order.

Secrets take two steps — delivery, then the belief citing it:

```bash
cat >> world.ikb <<'IKB'
delivery(c:ann, private_speech) ^warning [committed] {"fact_id":"f:poison","event_id":"e:toast","t_story":3,"speech":"Do not drink.","summary":"The cook warns Ann"}
believes(c:ann, f:poison, knows_true) ^ann_knows [committed] {"acquisition":"told_by","delivery_id":"^warning"}
reader_knows(f:poison, 12, reliable) ^reader_poison [committed] {}
IKB
ikb fmt
ikb check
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
- With `--page` or `--story`, a record waits for its latest date and that of the event or delivery it cites. Put `valid_from_page` and `valid_from_story` on edges and beliefs, or cite a dated `event_id`, `source_event` or `delivery_id`. A dated belief can show its holder an undated fact or thread under the rules above. A dated `reader_knows` can show one to the reader, even if it is secret. Otherwise only `common` facts, rules and named people, places, things and groups may stay undated.
- Silent secret acts can use `"acquisition":"observed"` with `source_event` when the character is in the non-dream event's `actors`, `participants`, or `observers`, the secret fact has an `about` edge to that event, and the belief does not predate the event.

## Check

`ikb check` prints `file:line: severity [code]: problem — what to do`. Look a code up with `ikb skill show errors`.

In a git repo it also compares your edit with the last commit (`--base REF` for another, `--no-base` to skip), which adds:
- **Ripple**: `stale-belief` and `stale-dependent` name records that rest on something you changed. They go quiet once you commit, so settle them first.
- **Trust**: an agent may not open a `secret`, change a locked rule, or claim `author_stated`. The author checks their own edits with `--as author`; never use it for yours.

| Exit | Meaning |
|---|---|
| 0 | No errors (warnings may remain) |
| 1 | Bad usage, unknown ID, or file problem (`valid options` lists allowed values) |
| 2 | An error in the story, a line that cannot be read, or a failed check |

Triage every error against accepted prose:
1. **Record incomplete/wrong, prose supports the fix** — fix the line.
2. **Prose doesn't support it (or contradicts canon)** — report exact lines to the author; never invent a delivery.
3. **Intentional retcon, waiver, or rule change** — ask the author first.

Never bypass a rule by distorting truth: don't lower `visibility`, soften `Constraint.rigor`, claim `author_stated`/`text_explicit` for inferences, or pass `--as author`.

**Accepting a warning.** `ikb warnings` prints an `@allow(...)` line under each warning. Give it a real `reason` and put it in any `.ikb` file. It lapses when a record it names changes. Errors cannot be accepted. `ikb warnings --suppressed` lists what was accepted and why.

## Chapters

Keep a chapter's records beside it: the notes of `story/ch01.md` go in `story/ch01.md.ikb`. Quote the prose in `spans`; `doc_id` is the path from the project folder. Leave loose details `ambient` (default) so they don't nag.

```bash
mkdir -p story && printf '# One\n\nBo raised the cup.\n\nAnn saw the cook flinch.\n' > story/ch01.md
cat > story/ch01.md.ikb <<'IKB'
:: t:cook [Thread committed] {"summary":"Why did the cook flinch?","spans":[{"doc_id":"story/ch01.md","quote":"Ann saw the cook flinch."}]}
IKB
ikb stamp story/ch01.md --page 3             # the notes were reviewed against this text
ikb check story/ch01.md                      # paragraphs changed since, and quotes that no longer match
ikb verify-spans                             # exit 2 if any quote in the project is gone
```

After an edit to the prose, run `ikb check CHAPTER.md`, read the paragraphs it lists, correct the records, and stamp again. If the paragraphs changed and no record did, `ikb stamp` refuses until you pass `--unchanged`, which says you read them and nothing needs recording. A stamp shows that notes were reviewed against the text, not that every fact was recorded. HTML comments and line wrapping do not count as changes.

A quote may move. Speech locked by a `speak_for:` contract may not: `ikb verify-agency` holds it to its exact `start` and `end`.

## Planning and payoffs

Mark reader-owed threads `promised`; track overdue setups, unready scenes, and late-found payoffs.

```bash
cat > plan.ikb <<'IKB'
:: t:wine [Thread committed] {"summary":"Who poisoned the wine?","commitment":"promised","setup_event_id":"e:toast","target_payoff_page":40}
:: e:duel [Event tentative] {"summary":"Ann accuses Bo","actors":["c:ann","c:bo"]}
# canon may not point at an idea, so this link is tentative too
e:duel -depends_on-> f:poison ^duel_rests [tentative] {}
:: t:key [Thread committed] {"summary":"The cellar key","needs_plant_before_page":10}
IKB
ikb slice open_setups --page 45
ikb slice readiness --page 12
ikb slice needs_plant
ikb recall t:wine
```

## Changing the past

Trace dependents, edit, and read the ripple before you commit. Try a what-if on a git branch.

```bash
git init -q && git add . && git commit -qm "Chapter one"
ikb slice trace_forward f:custom
sed -i.bak 's/The host always drinks first/The guest always drinks first/' world.ikb && rm world.ikb.bak
ikb check --format md                        # a Markdown brief of what to reread
```

To keep the old version on record, add a new line with a new ID and `"supersedes":"OLD_ID"`, and point dependents at the new ID.

## Renames in prose

```bash
ikb rename-preview Bo Beau --root story --json | ikb splice --root story --edits - --dry-run
```

`splice` edits Markdown all-or-none and never touches `.ikb` files. Don't save target files mid-run; if it is interrupted, use `verify-spans` and `rename-preview` to see what remains.

## The `.loro` store (optional)

With the `[loro]` extra, `--kb FILE.loro` (or `IKB_PATH`) works on one CRDT file with branches and record-level merges in place of the text project. Commands that `ikb --help` marks `[store]` write to it, each write is checked before it is saved, and the reading commands above work on it too.

```bash
ikb --kb story.loro init
ikb --kb story.loro apply --file world.ikb            # all or nothing; --dry-run only checks
ikb --kb story.loro node c:ann --set 'aliases=["Annie"]' --set lifecycle=alive
ikb --kb story.loro branch create what-if
ikb --kb story.loro --branch what-if node c:ann --set "motive=Revenge"
ikb --kb story.loro diff main what-if
ikb --kb story.loro merge what-if --dry-run
ikb export --from-loro story.loro --out from-store    # copy a store to a new text project
```

`apply` takes lines without directives. A node line replaces the whole node, spans included; `ikb node ID --set` changes one field.

## Common mistakes

| Instead of | Do |
|---|---|
| A second line for an ID, to add a field | Edit the first line |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `suspects` on the secret itself | `suspects` on a separate `local` fact in the character's words |
| An undated edge you expect in `ikb pov --page N` | `valid_from_page` on it |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
| `ikb stamp --unchanged` to clear a stale chapter | Read the listed paragraphs first |
