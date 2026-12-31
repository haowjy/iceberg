# Rules and repairs

A refusal names a rule and, in brackets, the way it was broken: `R6_EPISTEMIC_LEAK [epistemic-leak-secret]`. The `error:` line above it says what to change in your story. Look the rule up here for why it exists and what a repair looks like. Most common first.

Errors stop the write. Warnings are saved with it: read them with `ikb check`. The examples repair the story that starts `iceberg skill show main`.

If every repair here would make the story say something the author did not mean, stop and ask the author.

## `R1_DANGLING_REF`

A record points at something that is not there. `ref-missing`: no such ID. `ref-inactive`: it was superseded, shelved or rejected, or committed canon points at an idea. `ref-wrong-kind`: that relation or field takes another kind. `predecessor-unusable`: `supersedes` names a record that is missing or was set aside. `record-invalid`: a record, or a line of an `.ikb` or `.md` file, cannot be read.

Create the target in the same batch, or point at the right one. When the source is only an idea, make it `tentative` too.

```bash
ikb apply <<'DSL'
:: p:attic [Place committed] {"name":"Attic"}
c:bo -located_at-> p:attic ^bo_at [committed] {}
DSL
```

## `R6_EPISTEMIC_LEAK`

Someone knows what they had no way to learn. `epistemic-leak-secret`: `knows_true` on a `secret` fact needs a delivery to that character with the same `fact_id`, by `initial_fact`, or by `private_speech` or `audible_speech` with the words in `speech`, or direct `observed` presence at a non-dream `source_event` that the secret fact is `about`. `epistemic-leak-unobserved`: an `observed` belief needs a delivery, or a `source_event` where the character was present or within sight or hearing.

```bash
ikb delivery c:ann private_speech --id ^told --fact f:poison --speech "Do not drink." --summary "The cook warns Ann"
ikb belief c:ann knows_true f:poison --via told_by --delivery ^told --id ^knows
```

`belief-on-hidden-secret` (warning, saved): a character suspects, doubts, disbelieves or misremembers a `secret` fact they do not know, so their own view cannot show what they think. Write what they think as its own `local` fact, in their words, and aim the belief at that:

`ikb node f:hunch --kind Fact --set "text=Something is wrong with the wine"`, then `ikb belief c:ann suspects f:hunch --via inferred`.

## `E1_TRUST_VIOLATION`

You tried to do what only the author, or the text, may. Your writes are `model_inferred`.

- `provenance-above-ceiling`: leave `provenance` out.
- `provenance-downgrade`: the author or the text said this. Leave the record alone and propose the change to the author.
- `memory-committed`, `memory-replaced-ungrounded`: a `from_memory` record stays `tentative` until the text or the author confirms it.
- `anachrony-unconfirmed`: remove `anachrony`, or fix the times.
- `author-only-field-changed`, `author-only-status-changed`, `author-only-superseded`, `author-only-reused`, `protected-record-removed`: the author locked or formalized this. Leave it as it is.
- `visibility-lowered`: only the author may open a fact or thread to more people (`secret` to `local` or `common`, `local` to `common`). If one character learned it, record a delivery and a `knows_true` belief instead.
- `binary-import-untrusted`: import JSONL or DSL, not `.loro`.
- `cannot-suppress-error`: an `@allow` names an error, and only warnings can be allowed. Delete it and repair the record.

```bash
ikb node f:cook --kind Fact --set "text=The cook knew" --set canon_status=tentative
```

## `R5_DEAD_ACTOR_ACTING`

`dead-actor-acting`: a character is in `actors` after an event that kills them, or after they are `dead`. If others only talk about them, use `mentions`. If they truly act (a ghost, a letter), add them to `posthumous_actors`. If it is a dream, set `staging_mode`.

```bash
ikb node e:wake --kind Event --set "summary=The wake" --set t_story=5 --set 'actors=["c:ann"]' --set 'mentions=["c:bo"]'
```

## `R3_TEMPORAL_PARADOX`

Time runs backwards. `cause-after-effect`: a cause's `t_story` is not before its effect's. `setup-after-payoff`: a setup's `t_page` is not before its payoff's. Warnings: `payoff-target-before-setup`, a `target_payoff_page` at or before the setup; `anachrony-confirmed`, an exemption the author made.

```bash
ikb apply <<'DSL'
:: e:brew [Event committed] {"summary":"Bo brews the poison","t_story":1}
e:toast -caused_by-> e:brew ^cause [committed] {}
DSL
```

## `R4_SPATIAL_CYCLE_AND_MULTI_LOC`

`overlapping-locations`: one person or unique object is in two places at once. `place-cycle`: a place contains itself. End the old location when the new one starts.

```bash
ikb apply <<'DSL'
c:ann -located_at-> p:hall ^ann_at [committed] {"valid_until_story":5}
c:ann -located_at-> p:cellar ^ann_down [committed] {"valid_from_story":5}
DSL
```

## `R8_DUPLICATE_UNIQUE_CUSTODY`

`overlapping-custody`: two people hold a `unique` object at once. End the first `holds` when the second starts.

```bash
ikb apply <<'DSL'
:: o:cup [Object committed] {"name":"Silver cup","unique":true}
c:bo -holds-> o:cup ^bo_cup [committed] {"valid_until_story":3}
c:ann -holds-> o:cup ^ann_cup [committed] {"valid_from_story":3}
DSL
```

## `R7_STALE_DEPENDENCY`

A warning: something this rests on changed or left canon. `stale-belief`, `stale-dependent` and `stale-warrant` name the record to reread. If it still holds, point it at what replaced the old record. If not, correct or supersede it.

`suppression-stale`: a record that an `@allow` names changed or is gone, so the warning it covered is back. Reread the records, then set the hash the advice gives, or delete the `@allow`.

```bash
ikb edge f:fear depends_on f:clean --id ^rests
```

## `R7_REOPENABLE_BRANCH`

A warning, `thread-reopenable`: a `blocked` or `refuted` thread was closed by something that is no longer canon. Reopen it, or name what closes it now.

```bash
ikb node t:wine --set status=open --set 'closed_by=[]'
```

## `R7_UNRESOLVED_CONTRADICTION`

A warning, `unresolved-refutation`: two live committed canon facts overlap in the same frame and one `refutes` the other. Supersede or demote one, separate their story-time spans, or mark one with a non-canon role (`claim`, `alibi`, `red_herring`, `evidence`, `hot_note`, `tombstone`).

```bash
ikb node f:clean_wine --set role=alibi
```

## `R2_CAUSAL_CYCLE`

A chain leads back to its own start. `causal-cycle` through `caused_by` and `enables`, `thread-parent-cycle` through `parent_id`, `warrant-cycle` through `implies` edges. Remove the link that is not true.

```bash
ikb retract ^back --reason "The toast did not cause the brewing"
```

## `E4_KIND_IMMUTABILITY`

A record keeps its kind for good. `kind-changed`, `id-in-two-maps`: use a new ID. In text files, `id-in-two-maps` also means two lines give the same ID; the message names both. `delivery-rewritten`: what was said stays said, so supersede it.

```bash
ikb supersede ^told --new-id ^told_2 --set "speech=Leave the wine alone."
```

## `E3_INVALID_INTERVAL`

`interval-inverted`: a `valid_until` is not after its `valid_from`. The end is the first moment it no longer holds.

```bash
ikb node f:cold --kind Fact --set "text=The hall is cold" --set valid_from_story=2 --set valid_until_story=5
```

## `E2_INVALID_SPAN`

`span-invalid`: a span has nothing to find the text by. Give the exact `quote`, or `start` and `end` within the document.

```bash
ikb node e:toast --doc ch01.md --quote "Bo raised the cup."
```

## `DUPLICATE_ID`

`duplicate-id`: a batch writes the same record twice. DSL reports it as a duplicate on a line. Write the record once, with everything.

```bash
ikb node c:ann --set "motive=Her brother died here" --set "social_role=Guest"
```

## `FRONTIER_CONFLICT`

`frontier-conflict`: someone else wrote to the branch after you read it. Read the record again and repeat the command.

```bash
ikb recall c:ann
```

## `F1_HARD_CONSTRAINT_BREACH`

A `hard` rule of the story is broken. `forbidden-tag`: a record carries a tag that the rule's `forbids_tags` lists. `cost-unpaid`: a world rule was broken and the story has not charged its `cost_or_consequence`. `contract-breach`, `contract-waiver-unauthored`: a `contract` rule was broken, and only the author can excuse that.

For `cost-unpaid`, write the cost into the story first, then record it. For a contract, remove what breaks it.

```bash
ikb edge e:rite violates k:blood --id ^breaks --props '{"cost_paid":true,"cost_note":"Ann loses her voice"}'
```

## `F4_UNFORESHADOWED_WAIVER`

`waiver-unforeshadowed`: a scene uses an exception, `waiver_ref`, that the reader has not been shown on an earlier page. Plant it, then record where. A warning for world rules, an error for contracts.

```bash
ikb reader f:loophole --page 2
```

## `R10_INVARIANT_RETCON`

The author fixed this fact for good. `invariant-retcon`: you changed, replaced or removed it; ask the author. `invariant-ungrounded`: you made a fact `invariant` on your own authority; use `evolving`.

```bash
ikb node f:born --kind Fact --set "text=Ann was born at sea" --set mutability=evolving
```

## `R10_DECAY_CHECK`

A warning, `fact-past-decay`: a fact that was only good for a while is still open when its subject appears later. End it, or supersede it with what is true now.

```bash
ikb node f:drunk --set valid_until_story=3
```

## `F2_EXCLUSIVE_CONTROL_CONFLICT`

`overlapping-control`: two parties have `exclusive` control of one place or object. End one, or drop `exclusive`.

```bash
ikb apply <<'DSL'
c:bo -controls-> p:cellar ^bo_runs [committed] {"props":{"exclusive":true},"valid_until_story":3}
c:ann -controls-> p:cellar ^ann_runs [committed] {"props":{"exclusive":true},"valid_from_story":3}
DSL
```

## `F3_DEAD_LEADER_OR_DISSOLVED_GROUP`

`leader-dead`: a group keeps a leader who has died. Name the next one, or end the group with `valid_until_story`. `group-dissolved`: a membership or control outlasts a `dissolved` group; end it with `valid_until_story`.

```bash
ikb node g:guild --set leader_id=c:ann
```

## `R9_DUPLICATE_SUCCESSOR`

`duplicate-successor`: two records replace the same one. Keep one; shelve the other or make it `tentative`.

```bash
ikb node f:cook_did_it --kind Fact --set "text=The cook poisoned the wine" --set canon_status=tentative
```

## `R9_SUPERSESSION_CYCLE`

`supersession-cycle`: a record replaces itself through others. Clear `supersedes` on the one that came first.

```bash
ikb node f:first --set supersedes=null
```

## Merge conflicts

`ikb merge` stops when both branches changed one record (`key_conflict`) or replaced it differently (`lineage_conflict`). Decide which is right, make the branches agree, and merge again.

```bash
ikb --branch what-if node c:ann --set "motive=Grief"
ikb merge what-if
```
