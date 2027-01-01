# Records, fields and relations

## Line-DSL

One record per line; `#` starts a comment line. The JSON at the end holds every field the front of the line does not. Write `-` for an unknown reader page or a signal with no target. A line replaces the whole record.

```dsl
:: c:ann [Char committed] {"name":"Ann","wants":["the truth"]}
:: p:hall [Place committed] {"name":"Great Hall"}
:: part:feast [Part committed] {"summary":"The feast","level":"chapter","from_page":3,"change":"Ann stops trusting her host"}
:: e:toast [Event committed] {"summary":"A toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:ann"]}
:: f:poison [Fact committed] {"text":"The wine is poisoned","visibility":"secret","spans":[{"doc_id":"ch01.md","quote":"It smelled of almonds."}]}
c:ann -located_at-> p:hall ^at1 [committed] {"valid_from_story":1}
p:hall -connected_to-> p:hall ^door [tentative] {"props":{"door":"locked"}}
delivery(c:ann, private_speech) ^d1 [committed] {"fact_id":"f:poison","speech":"Do not drink.","summary":"The cook warns Ann"}
believes(c:ann, f:poison, knows_true) ^b1 [committed] {"acquisition":"told_by","delivery_id":"^d1"}
reader_knows(f:poison, 12, reliable) ^r1 [committed] {"exposure":"prominent"}
signal(tension, c:ann, 0.8) ^s1 [committed] {"t_page":3}
```

A `*.ikb` file holds these lines as they are. A `.md` file holds them in hidden `<!-- ikb ... -->` comments right above the paragraph they describe (so they move with the prose and stay hidden from readers), or in visible fenced `ikb` blocks in story notes. Any other HTML comment is ignored, including one containing a fence. Write `--\u003e` inside JSON strings instead of `-->` so a record never closes its HTML comment early. Two directives may stand among them; `ikb stamp` and `ikb warnings` write them for you:

```text
@reviewed-at page=12 records=0a1b2c3d paragraphs=[p1:0a1b2c3d, p2:4e5f6a7b]
@allow(stale-dependent, target=f:fear, refs=[f:poison], hash=0a1b2c3d, by=author, reason="They fear it anyway")
```

`@reviewed-at` records what a chapter's records were last checked against, and lives in a hidden `<!-- ikb` block at the end of that chapter's `.md` file. `page` and `records` are optional. `@allow` sets one warning aside until `target` or a record in `refs` changes. With `refs` it covers only a warning about those records; without, every warning of that code on `target`.

## Every record

| Field | Holds |
|---|---|
| `id` | A letter, then letters, digits and `:` `_` `-` `/`, in any script. Assertions put `^` in front |
| `canon_status` | `committed`, `tentative`, `hypothetical`, `shelved` (good, wrong place), `rejected` |
| `disposition_reason` | Why it was set aside |
| `provenance` | `author_stated`, `text_explicit`, `model_inferred` (yours), `reader_assumed`, `from_memory` (never committed) |
| `scaffolding` | `true` for a placeholder to take down later; `ikb slice readiness` counts them |
| `content_rating` | `general`, `teen`, `mature`, `explicit`. `--max-content-rating` blanks the prose of anything above it |
| `valid_from_story`, `valid_until_story`, `valid_from_page`, `valid_until_page` | When it holds, in story time (fabula) or page order (syuzhet). The end is not included. A view cut at a page or story time leaves out undated edges, beliefs, threads and facts that are not `common` |
| `supersedes` | The record this one replaces |
| `spans` | Where the prose says it: `doc_id`, and `quote` or `start`/`end`. A quote may move in the text; with one, offsets only choose between copies of it. Also `block_id`, `cursor_start`, `cursor_end`, `sha256`, `uri` |
| `frame_id` | The story within the story it belongs to |
| `variance`, `attestation`, `meta` | `canonical` or `perspectival`; `attested`, `disputed`, `archival_silence`, `invented`, `deliberately_bent`; anything else |

## Nodes

All also take `description` and `tags`. **Bold** is required.

| Kind | Fields |
|---|---|
| `Char` | **`name`**, `aliases`, `lang`, `lifecycle` (`alive`, `dead`, `incapacitated`, `absent`, `unborn`), `wants`, `motive`, `wound`, `boundaries`, `blind_spots`, `voice_notes`, `skills_and_limits`, `social_role`, `public_name` (what other views show in place of `name`), `public_role` (the role anyone can see; `social_role` is author only), `external_id` |
| `Place` | **`name`**, `aliases`, `lang`, `parent_place_id`, `external_id` |
| `Object` | **`name`**, `aliases`, `lang`, `unique` (one holder at a time), `concealed`, `condition` (`intact`, `damaged`, `consumed`, `lost`), `quantity`, `external_id` |
| `Event` | **`summary`**, `t_story`, `t_page`, `location_id`, `actors` (they act), `participants`, `observers`, `kills`, `posthumous_actors`, `mentions` (talked about, not there), `role` (`turning_point`, `texture`), `turn_type` (`conflict`, `juxtaposition`, `revelation`, `decision`), `track`, `staging_mode` (`diegetic`, `flashback`, `dream`, `montage`, `frame`), `staging_pos`, `referenced_event_id`, `temporal_rel`, `duration_mode`, `external_id` |
| `Fact` | **`text`**, `visibility` (`local` shown only to a character with a reason to know, `common` everyone, `secret` only on `knows_true`), `role` (`background`, `clue`, `red_herring`, `secret`, `alibi`, `anomaly`, `claim`, `evidence`, `hot_note` a note to yourself, `tombstone` something that is not so), `truth_mode`, `observable_sign`, `mutability` (`invariant`, `evolving`, `conditional`), `decay_after_story` (how long after `valid_from_story` an `evolving` fact stays good) |
| `Thread` | **`summary`**, `commitment` (`promised` nags until paid, `ambient`, `dropped`), `status` (`planted`, `open`, `advanced`, `resolved`, `blocked`, `refuted`, `parked`), `setup_event_id`, `payoff_event_id`, `target_payoff_page`, `needs_plant_before_page`, `last_touched_page`, `closed_by`, `closure_note`, `parent_id`, `visibility` (as on `Fact`), `stakes` (`at_risk`, `for_char`, `cost_if_fail`, `gain_if_succeed`), `deadline`, `projected_outcome`, `visible_sign`, `truth_mode`, `track`, `affect_type` (`suspense`, `curiosity`, `surprise`, `promise`, `yearning`, `anticipation`, `comfort`), `mode` (`linear`, `recurring`, `ritual`) |
| `Group` | **`name`**, `aliases`, `lang`, `group_kind`, `public_face`, `impulse`, `leader_id`, `home_place_id`, `dissolved` |
| `Constraint` | **`name`**, **`statement`**, `layer` (`diegetic` a law of the world, `norm` a custom, `contract` a promise about the book), `rigor` (`hard`, `soft`, `opaque`), `cost_or_consequence`, `enforced_by`, `forbids_tags`, `observable_sign`, `exception_or_dissent` |
| `Part` | **`summary`**, `level` (your word: volume, chapter, beat, section), `parent_id` (the Part it sits in), `from_page` (it runs until the next Part starts, so everything dated in between is in it), `words`, `before`, `change`, `after` (the situation going in, what turns, the situation coming out), `function` (what it does for the story, in your own word, whoever does it: `chase`, `refusal`; the same word marks a repeat). Author only: no `pov` or `reader` view shows one |

`track`: `external`, `internal`, `relational`, `thematic`, `ritual`. `truth_mode`: `settled`, `open_slot`, `unknowable_by_design`, `superposed`.

## Assertions

| Record | Fields |
|---|---|
| Edge | **`src`**, **`rel`**, **`dst`**, `props` |
| Delivery | **`recipient_id`**, **`channel`** (`visual_action`, `audible_speech`, `private_speech`, `sensory_clue`, `initial_fact` known from the start, `system_notice`), **`summary`**, `speech` (the words; a secret needs them), `fact_id`, `event_id`, `t_story`, `seq`, `addressed_to` |
| Belief | **`holder`**, **`target`**, **`epistemic_state`** (`knows_true`, `believes_false` thinks target is untrue, `suspects`, `unaware`, `uncertain`, `misremembers`), **`acquisition`** (`observed`, `told_by`, `inferred`, `assumed`, `lied_to`, `initial`), `delivery_id`, `source_event`, `origin_event_id`, `value`, `modality` (`factual`, `lens` how they see it, not what they know) |
| Reader | **`target`**, `revealed_at_page`, `exposure` (`withheld`, `buried`, `prominent`, `flagged`), `reliability` (`reliable`, `misreport`, `underreport`, `ambiguous`), `framing`, `omitted_by_narrator`, `narrator_id` |
| Signal | **`concept`**, **`value`**, `target`, `t_page`, `t_story`, `phase`, `phase_label`, `cycle`, `note`, `secret` |

## Relations

`any` takes every node kind and assertions too. Unlisted props are kept but not checked.

| `rel` | `src` | `dst` | `props` |
|---|---|---|---|
| `located_at` | any | Place | |
| `contains` | any | any | |
| `connected_to` | Place | Place | `door` (`open`, `closed`, `locked`), `travel_time`, `distance_band` (`adjacent`, `local`, `regional`, `distant`) |
| `sightline_to` | Place | Place | |
| `sound_bleeds_to` | Place | Place | |
| `holds` | Char | Object | |
| `caused_by` | any | any | the effect is `src` |
| `enables` | any | any | the cause is `src` |
| `hinders` | Event, Fact, Constraint, Char, Group, Object | Event, Thread | `severity` (`partial`, `full`) |
| `foreshadows` | any | any | the setup is `src` |
| `payoff_for` | any | any | the payoff is `src` |
| `depends_on` | any | any | what depends is `src` |
| `simultaneous_with` | any | any | |
| `relates_to` | Char, Group | Char, Group | `trust`, `power`, `warmth`, `intimacy`, `friction` (each -2 to 2), `public`, `status_label`, `frame` |
| `about` | Fact | Char, Group, Constraint, Place, Object, Event | |
| `disposed_by` | Thread | Event, Thread | `decision` (`adopt`, `reject`), `reason` |
| `implies` | Constraint, Fact | Fact, Constraint, Group, Event, or an `implies` or `refutes` edge | |
| `refutes` | Fact, Event, Object | Fact | |
| `bound_by` | Char, Group, Place, Object, Event | Constraint | `exempt` |
| `violates` | Event, Char, Group | Constraint | `cost_paid`, `cost_note`, `waiver_ref`, `waiver_scope`, `detected`, `public` |
| `member_of` | Char | Group | `role`, `covert` |
| `controls` | Char, Group | Place, Object | `exclusive` |
| `shaped_by` | Char, Group | Event | |
| `rationalizes` | Event, Fact | Event, Object, Place | |

`anachrony` on any causal or setup edge exempts it from time order. Only the author sets it.
