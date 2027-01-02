# Rules and repairs

`ikb check` gives a location, code in brackets, problem and repair. Look up the code here.

Errors fail the check. Reread warnings and correct or suppress with the `@allow` line from `ikb warnings`.

The examples repair the story that starts `ikb skill show main`. An `ikb` block shows the lines as they should read: put each in place of the line with the same ID, or add it.

If every repair here would make the story say something the author did not mean, stop and ask the author.

## `R1_DANGLING_REF`

A record points at something that is not there. `ref-missing`: no such ID. `ref-inactive`: it was superseded, shelved or rejected, or committed canon points at an idea. `ref-wrong-kind`: that relation or field takes another kind. `predecessor-unusable`: `supersedes` names a record that is missing or was set aside. `record-invalid`: a record, or a line of an `.ikb` or `.md` file, cannot be read.

Add the target, or point at the right one. When the source is only an idea, make it `tentative` too.

```ikb
:: p:attic [Place committed] {"name":"Attic"}
c:bo -located_at-> p:attic ^bo_at [committed] {}
```

## `R6_EPISTEMIC_LEAK`

For `epistemic-leak-secret`, say how they learned it. Use `initial` if they knew from the start, or `inferred` with the `source_event` where they work it out. Otherwise cite a line another character spoke in earshot with `words` (exclude `hides`). An `asserts` line at a telling can disclose a fact framed by that event. For a direct observation (including reading a letter), use `observed` with the same-frame `source_event` the holder attended. Remove `delivery_id`. For `epistemic-leak-unobserved`, cite a delivery, speech or a same-frame event within sight or hearing.

```ikb
says(c:bo, f:poison, asserts) ^told [committed] {"to":["c:ann"],"private":true,"words":"Do not drink."}
believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
```

`belief-on-hidden-secret` (warning): a character suspects, doubts, disbelieves or misremembers a `secret` fact they do not know, so their own view cannot show what they think. Write what they think as its own `local` fact, in their words, and aim the belief at that:

`:: f:hunch [Fact committed] {"text":"Something is wrong with the wine"}`, then `believes(c:ann, f:hunch, suspects) ^hunch [committed] {"acquisition":"inferred"}`.

## `E1_TRUST_VIOLATION`

You tried to do what only the author, or the text, may. Your records are `model_inferred`. In a git repo, `ikb check` compares your edit with the last commit; the author checks their own edits with `ikb check --as author`.

- `provenance-above-ceiling`: leave `provenance` out.
- `provenance-downgrade`: the author or the text said this. Put the record back and propose the change to the author.
- `memory-committed`, `memory-replaced-ungrounded`: a `from_memory` record stays `tentative` until the text or the author confirms it.
- `anachrony-unconfirmed`: remove `anachrony`, or fix the times.
- `protected-record-removed`: the author or the text said this. Put the line back; to retire it, propose that to the author.
- `visibility-lowered`: only the author may open a fact, rule, thread or want to more people (`secret` to `local` or `common`, `local` to `common`). If one character learned it, record a delivery and a `knows_true` belief instead.
- `keep-unauthored` means a model marked or changed a kept record, or took away its support. Restore the record and its links. Ask the author to make the change.
- `cannot-suppress-error`: an `@allow` names an error, and only warnings can be suppressed. Delete it and repair the record.

```ikb
:: f:cook [Fact tentative] {"text":"The cook knew"}
```

## `R5_DEAD_ACTOR_ACTING`

`dead-actor-acting`: a character is in `actors` or `teller` after an event that kills them in the same frame, or after they are `dead`. If others only talk about them, use `mentions`. If they truly act (a ghost, a letter), add them to `posthumous_actors`. For a dream, memory, or play, place the event inside a frame with `frame_id`.

```ikb
:: e:wake [Event committed] {"summary":"The wake","t_story":5,"actors":["c:ann"],"mentions":["c:bo"]}
```

## `R3_TEMPORAL_PARADOX`

Time runs backwards. `cause-after-effect`: a cause's `t_story` is not before its effect's. `setup-after-payoff`: a setup's `t_page` is not before its payoff's. Warnings: `payoff-target-before-setup`, a `target_payoff_page` at or before the setup; `anachrony-confirmed`, an exemption the author made; `part-pages-clash`, a Part that starts on the same page as the one beside it, or outside the Part around it. Until it is moved, neither of two Parts on one page is counted.

```ikb
:: e:brew [Event committed] {"summary":"Bo brews the poison","t_story":1}
e:toast -caused_by-> e:brew ^cause [committed] {}
```

## `R4_SPATIAL_CYCLE_AND_MULTI_LOC`

`simultaneous-locations` means conflicting starts for one person or `unique` object. A room and its building agree. `place-cycle` means a place contains itself.

```ikb
c:ann -located_at-> p:cellar ^ann_down [committed] {"valid_from_story":5}
```

## `R8_DUPLICATE_UNIQUE_CUSTODY`

`simultaneous-custody` means two people take one `unique` object at once. `unexplained-move` warns when it changes hands or place without an Event naming it in `mentions` with the new keeper present or at the new place.

```ikb
:: o:cup [Object committed] {"name":"Silver cup","unique":true}
:: pass [Event committed] {"summary":"Bo hands Ann the cup","actors":["c:bo","c:ann"],"mentions":["o:cup"],"t_story":3}
c:ann -holds-> o:cup ^ann_cup [committed] {"valid_from_story":3}
```

## `R7_STALE_DEPENDENCY`

A warning: a direct dependency changed or left canon. Use `slice trace_forward` for more distant effects. `stale-belief`, `stale-dependent` and `stale-warrant` name the record to reread. If it still holds, point it at what replaced the old record, or suppress the warning with `@allow`. If not, correct or supersede it. These last until you commit, so settle them first.

`suppression-stale`: a record that an `@allow` names changed or is gone, so the warning it covered is back. Reread the records, then set the hash the advice gives, or delete the `@allow`.

```ikb
f:fear -depends_on-> f:poison ^rests [rejected] {"disposition_reason":"The guests feared the clean wine"}
f:fear -depends_on-> f:clean ^new [committed] {}
```

## `R7_REOPENABLE_BRANCH`

A warning, `thread-reopenable`: a `blocked` or `refuted` thread was closed by something that is no longer canon. Reopen it, or name what closes it now.

```ikb
:: t:wine [Thread committed] {"summary":"Who did it?","status":"open"}
```

## `R7_UNRESOLVED_CONTRADICTION`

A warning, `unresolved-refutation`: two live committed canon facts overlap in the same frame and one `refutes` the other. Supersede or demote one, separate their story-time spans, or mark one with a non-canon role (`claim`, `alibi`, `red_herring`, `evidence`, `tombstone`).

```ikb
:: f:clean_wine [Fact committed] {"text":"The wine was never poisoned","role":"alibi"}
```

## `R2_CAUSAL_CYCLE`

A chain leads back to its own start. `causal-cycle` through `caused_by` and `enables`, `thread-parent-cycle`, `part-parent-cycle` and `image-parent-cycle` through `parent_id`, `frame-cycle` through `frame_id`, `want-from-cycle` through `from`, `parallel-in-cycle` through `in`, `warrant-cycle` through `implies` edges. Remove the link that is not true, or reject it to keep the reason.

```ikb
e:brew -caused_by-> e:toast ^back [rejected] {"disposition_reason":"The toast did not cause the brewing"}
```

## `E4_KIND_IMMUTABILITY`

A record keeps its kind for good. `id-in-two-maps`: two lines give the same ID, and the message names both; merge them, or give one a new ID. `kind-changed`: use a new ID.

```ikb
:: bell [Object committed] {"name":"Bell"}
:: clerk [Char committed] {"name":"Bell"}
```

## `E3_INVALID_INTERVAL`

`interval-inverted`: a `valid_until` is not after its `valid_from`. The end is the first moment it no longer holds.

```ikb
:: f:cold [Fact committed] {"text":"The hall is cold","valid_from_story":2,"valid_until_story":5}
```

## `E2_INVALID_SPAN`

`span-invalid`: a span needs `doc_id` and a non-empty `quote` (and optional `uri`).

```ikb
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"],"spans":[{"doc_id":"ch01.md","quote":"Bo raised the cup."}]}
```

## `R11_SPAN_QUOTE`

A warning: an explicit span's quote does not name one place in the prose. `span-quote-missing`: the document or quote is no longer in the reader-visible text. `span-quote-ambiguous`: the quote appears more than once, so it names no one passage. Update the quote to match uniquely (use a longer quote when it appears twice), move the record into a hidden `<!-- ikb -->` block right above its paragraph, or suppress the warning with `@allow`.

```ikb
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"],"spans":[{"doc_id":"ch01.md","quote":"Bo raised the cup."}]}
```

## `F1_HARD_CONSTRAINT_BREACH`

A `hard` rule of the story is broken. `forbidden-tag`: a record carries a tag that the rule's `forbids_tags` lists. `cost-unpaid`: a world rule was broken and the story has not charged its `cost_or_consequence`. `contract-breach`, `contract-waiver-unauthored`: a `contract` rule was broken, and only the author can excuse that.

For `cost-unpaid`, write the cost into the story first, then record it. For a contract, remove what breaks it.

```ikb
e:rite -violates-> k:blood ^breaks [committed] {"props":{"cost_paid":true,"cost_note":"Ann loses her voice"}}
```

## `F4_UNFORESHADOWED_WAIVER`

`waiver-unforeshadowed`: a scene uses an exception, `waiver_ref`, that the reader has not been shown on an earlier page. Plant it, then record where. A warning for world rules, an error for contracts.

```ikb
reader_knows(f:loophole, 2, reliable) ^planted [committed] {}
```

## `R10_INVARIANT_RETCON`

The author fixed this fact for good. `invariant-retcon`: you changed, replaced or removed it; ask the author. `invariant-ungrounded`: you made a fact `invariant` on your own authority; use `evolving`.

```ikb
:: f:born [Fact committed] {"text":"Ann was born at sea","mutability":"evolving"}
```

## `R10_DECAY_CHECK`

A warning, `fact-past-decay`: a fact that was only good for a while is still open when its subject appears later. End it, or supersede it with what is true now.

```ikb
:: f:drunk [Fact committed] {"text":"Bo is drunk","mutability":"evolving","valid_from_story":1,"decay_after_story":2,"valid_until_story":3}
```

## `F2_EXCLUSIVE_CONTROL_CONFLICT`

`overlapping-control`: two parties have `exclusive` control of one place or object. End one, or drop `exclusive`.

```ikb
c:bo -controls-> p:cellar ^bo_runs [committed] {"props":{"exclusive":true},"valid_until_story":3}
c:ann -controls-> p:cellar ^ann_runs [committed] {"props":{"exclusive":true},"valid_from_story":3}
```

## `F3_DEAD_LEADER_OR_DISSOLVED_GROUP`

`leader-dead`: a group keeps a leader who has died. Name the next one, or end the group with `valid_until_story`. `group-dissolved` means `member_of` or `controls` outlasts its group. Set the link’s `valid_until_story` at or before the group’s end.

```ikb
:: g:guild [Group committed] {"name":"Vintners","leader_id":"c:ann"}
```

## `R9_DUPLICATE_SUCCESSOR`

`duplicate-successor`: two records replace the same one. Keep one; shelve the other, or make it `tentative` and take out its `supersedes`.

```ikb
:: f:cook_did_it [Fact tentative] {"text":"The cook poisoned the wine"}
```

## `R9_SUPERSESSION_CYCLE`

`supersession-cycle`: a record replaces itself through others. Clear `supersedes` on the one that came first.

```ikb
:: f:first [Fact committed] {"text":"Early draft"}
```

## `R12_VOICE_KNOWLEDGE`

A warning, `voice-out-of-knowledge`: a `Voice` whose `knows` is `own` speaks about something its character is recorded as `unaware` of at that story time, a secret with no belief recorded at that story time, or an event its character neither attended nor holds a belief about (noting any belief recorded at a later story time). A `hides` line says nothing of its subject and needs no such warning. Record how the character learns it, set `knows` to `everything` if the voice is omniscient, or suppress with `@allow`.

```ikb
:: v:nar [Voice committed] {"name":"Ann's telling","char_id":"c:ann","knows":"everything"}
```

## `R13_PART_PERSPECTIVE`

`part-seen-by-absent` warns when a Part’s `seen_by` character misses an Event on its pages. List them on the Event if present. For a distant witness use a `visual_action` delivery with that `event_id`. Otherwise change `seen_by` or use `@allow`.

```ikb
:: e:alone [Event committed] {"summary":"Bo pours the wine","t_page":4,"actors":["c:bo"],"observers":["c:ann"]}
```

## `R14_AGES`

Warnings about the `ages` on Events. `age-clash`: an age doesn't fit an earlier one, given how much story time has passed. Correct the age or the `t_story`, then the prose. `age-unchecked`: the Event has no `t_story`, or no `Constraint` has a `year`, or two do. Keep one.

```ikb
:: k:calendar [Constraint committed] {"name":"The calendar","statement":"One step of story time is a day","visibility":"common","year":365}
```
