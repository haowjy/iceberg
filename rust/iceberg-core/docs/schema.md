# Records, fields and relations

## Line-DSL

One record per line; `#` starts a comment line. The JSON at the end holds every field the front of the line does not. Write `-` for an unknown reader page or a signal with no target. A line replaces the whole record.

```dsl
:: c:ann [Char committed] {"name":"Ann"}
:: w:truth [Want committed] {"owner":"c:ann","text":"The truth"}
:: c:cook [Char committed] {"name":"The Cook"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: part:feast [Part committed] {"summary":"The feast","level":"chapter","from_page":3,"voice":"v:nar","seen_by":"c:ann","distance":3,"change":"Ann stops trusting her host"}
:: plot [Scheme committed] {"name":"Hospitality","steps":[{"name":"welcome","by":"host"},{"name":"warning","optional":true}],"roles":["host"]}
plays(c:cook, plot, host) ^host [committed] {}
plays(part:feast, plot, welcome) ^welcome [committed] {}
:: e:toast [Event committed] {"summary":"A toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:ann","c:cook"]}
:: f:poison [Fact committed] {"text":"The wine is poisoned","visibility":"secret","spans":[{"doc_id":"ch01.md","quote":"It smelled of almonds."}]}
:: x:wine [Expectation committed] {"target":"f:poison","text":"It is safe to drink","outcome":"overturned","because_of":["e:toast"]}
e:toast -advances-> w:truth ^closer [committed] {}
e:toast -needs-> f:poison ^need [committed] {}
:: prob:motive [Problem committed] {"text":"Bo has no reason to risk the toast","on":["e:toast"],"tried":["added a grudge line"]}
c:ann -located_at-> p:hall ^at1 [committed] {"valid_from_story":1}
p:hall -connected_to-> p:hall ^door [tentative] {"props":{"door":"locked"}}
e:toast -evokes-> i:fire ^ev1 [committed] {}
delivery(c:cook, initial_fact) ^d1 [committed] {"fact_id":"f:poison","summary":"The cook saw the vial"}
says(c:cook, f:poison, asserts) ^s_warn [committed] {"event_id":"e:toast","to":["c:ann"],"private":true,"words":"Do not drink."}
believes(c:ann, f:poison, knows_true) ^b1 [committed] {"acquisition":"told_by","delivery_id":"^s_warn"}
reader_knows(f:poison, 12, reliable) ^r1 [committed] {"exposure":"prominent"}
signal(tension, c:ann, 0.8) ^s1 [committed] {"t_page":3}
:: escape [Fact committed] {"text":"The cook could slip out."}
:: key [Fact committed] {"text":"The cook had a key."}
:: hour [Fact committed] {"text":"The door was unguarded for an hour."}
:: clock [Fact committed] {"text":"The clock sometimes stops."}
:: confession [Fact committed] {"text":"The cook admitted leaving."}
escape -depends_on-> key + hour ^way [committed] {"props":{"ground":"Only through the yard."}}
escape -depends_on-> confession ^admission [committed] {}
clock -counts_against-> ^way ^doubt [committed] {}
says(c:ann, ^way, asserts) ^accept [committed] {}
says(c:cook, ^way, denies) ^reject [committed] {}
:: par:foils [Parallel committed] {"sides":["c:ann","c:cook"],"through":["e:toast"]}
:: par:verdicts [Parallel committed] {"in":"par:foils","sides":{"c:ann":"^accept","c:cook":"^reject"},"match":"opposite","ground":"Whether the key and hour prove escape","unspoken":true}
:: par:alone [Parallel committed] {"in":"par:foils","sides":{"c:cook":"^s_warn"}}
```

A `*.ikb` file holds these lines as they are. A `.md` file holds them in hidden `<!-- ikb ... -->` comments (in any letter case) above the paragraph they describe — each record attaches to the next paragraph below its comment (blank lines or not, unattached only if no paragraph follows) — or in visible fenced `ikb` blocks in story notes. Any other HTML comment is ignored, and literal code (fenced or indented code blocks, inline code spans) is never treated as a record or stripped. Write `--\u003e` inside JSON strings instead of `-->` so a record never closes its HTML comment early.

The `@allow` directive sets one warning aside until `target` or a record in `refs` changes (`ikb warnings` writes it for you):

```text
@allow(stale-dependent, target=f:fear, refs=[f:poison], hash=0a1b2c3d, by=author, reason="They fear it anyway")
```

With `refs`, `@allow` covers only a warning about those records; without, every warning of that code on `target`.

## Every record

| Field | Holds |
|---|---|
| `id` | A letter, then letters, digits and `:` `_` `-` `/`, in any script. Assertions put `^` in front |
| `canon_status` | `committed`, `tentative`, `hypothetical`, `shelved` (good, wrong place), `rejected` |
| `disposition_reason` | Why it was set aside |
| `provenance` | `author_stated`, `text_explicit`, `model_inferred` (yours), `reader_assumed`, `from_memory` (never committed) |
| `scaffolding` | `true` for a placeholder to take down later; `ikb slice readiness` counts them |
| `keep` | `true` when the author won't give this up. Only the author may set it, change the record (including its text and status), remove it or supersede it. A model also cannot make it fall or lose an end by removing its support. Hidden from POV and reader views |
| `content_rating` | `general`, `teen`, `mature`, `explicit`. `--max-content-rating` blanks the prose of anything above it |
| `valid_from_story`, `valid_until_story`, `valid_from_page`, `valid_until_page` | When it holds, in story time (fabula) or page order (syuzhet). The end is not included. A view cut at a page or story time leaves out undated edges, beliefs, threads and facts that are not `common` |
| `supersedes` | The record this one replaces |
| `spans` | Where the prose says it: `doc_id`, `quote`, and optional `uri`. Quotes match whole words outside comments and `ikb` fences. Any run of whitespace equals any other, and emphasis marks and link targets do not count. Chinese and Japanese quotes can start and end within unspaced prose. `ikb check` warns on missing or duplicate quotes |
| `frame_id` | The Event in which this tale, dream, memory, letter, or play is staged. A framed record holds only in that frame on its own story clock, and enters a restricted view only when its framing Event is visible |
| `true_in_story` | On any framed record, `true` or `false` in the surrounding story; omit for a tale alone. Author only: never shown in `pov` or `reader` views, and never moves the record between worlds |
| `variance`, `attestation`, `meta` | `canonical` or `perspectival`; `attested`, `disputed`, `archival_silence`, `invented`, `deliberately_bent`; anything else |

## Nodes

All also take `description` and `tags`. **Bold** is required.

| Kind | Fields |
|---|---|
| `Char` | **`name`**, `aliases`, `lang`, `lifecycle` (`alive`, `dead`, `incapacitated`, `absent`, `unborn`), `motive`, `wound`, `boundaries`, `blind_spots`, `skills_and_limits`, `social_role`, `public_name` (what other views show in place of `name`), `public_role` (the role anyone can see; `social_role` is author only), `external_id` |
| `Want` | **`owner`** (`Char` or `Group`), **`text`** (what they want), `aim` (`get` by default, `keep`, `escape`), `for` (`Char` or `Group` it is for), `from` (an earlier `Want` this one turned from), `visibility` (`local`, `common`, `secret` when hidden from others; use `believes(owner, want, unaware)` when they cannot see it themselves). Use the ordinary validity dates. Author only |
| `Expectation` | **`target`** (any node it is about), `text` (what the reader expects; omit only when `target` is a `Fact`, `Event` or `Want` they expect as stated), `outcome` (`confirmed`, `overturned`; omit when unsettled — a `Fact`, `Event` or `Want` with no `text` confirms when revealed), `because_of` (record IDs that led them there). Starts on the latest of those pages and `valid_from_page`. Author only |
| `Place` | **`name`**, `aliases`, `lang`, `parent_place_id`, `external_id` |
| `Object` | **`name`**, `aliases`, `lang`, `unique` (one holder at a time), `concealed`, `condition` (`intact`, `damaged`, `consumed`, `lost`), `quantity`, `external_id` |
| `Event` | **`summary`**, `t_story`, `t_page`, `location_id`, `actors` (they act), `participants`, `observers`, `kills`, `posthumous_actors`, `mentions` (talked about, not there), `role` (`turning_point`, `texture`), `turn_type` (`conflict`, `juxtaposition`, `revelation`, `decision`), `track`, `teller` (`Char` or `Voice` telling a tale to `observers`; visible to listeners, with a `Voice` shown as `"narrator"` to readers and omitted in POV), `staging_pos`, `temporal_rel`, `duration_mode`, `external_id` |
| `Fact` | **`text`**, `visibility` (`local` shown only to a character with a reason to know, `common` everyone, `secret` only on `knows_true`), `role` (`background`, `clue`, `red_herring`, `secret`, `alibi`, `anomaly`, `claim`, `evidence`, `tombstone` something that is not so), `truth_mode`, `observable_sign`, `mutability` (`invariant`, `evolving`, `conditional`), `decay_after_story` (how long after `valid_from_story` an `evolving` fact stays good) |
| `Thread` | **`summary`**, `commitment` (`promised` nags until paid, `ambient`, `dropped`), `status` (`planted`, `open`, `advanced`, `resolved`, `blocked`, `refuted`, `parked`), `setup_event_id`, `payoff_event_id`, `target_payoff_page`, `needs_plant_before_page`, `last_touched_page`, `closed_by`, `closure_note`, `parent_id`, `visibility` (as on `Fact`), `stakes` (`at_risk`, `for_char`, `cost_if_fail`, `gain_if_succeed`), `deadline`, `visible_sign`, `truth_mode`, `track`, `affect_type` (`promise`, `yearning`, `anticipation`, `comfort`), `mode` (`linear`, `recurring`, `ritual`) |
| `Group` | **`name`**, `aliases`, `lang`, `group_kind`, `public_face`, `impulse`, `leader_id`, `home_place_id`, `dissolved` |
| `Constraint` | **`name`**, **`statement`**, `layer` (`diegetic` a law of the world, `norm` a custom, `contract` a promise about the book, `style` an author-only rule for the telling), `rigor` (`hard`, `soft`, `opaque`), `cost_or_consequence`, `enforced_by`, `forbids_tags`, `observable_sign`, `exception_or_dissent` |
| `Part` | **`summary`**, `level` (your word: volume, chapter, beat, section), `parent_id` (the Part it sits in), `from_page` (it runs until the next Part starts, so everything dated in between is in it), `before`, `change`, `after` (the situation going in, what turns, the situation coming out), `voice` (who tells it: `Voice` or `Char`), `seen_by` (`Char` whose eyes it follows), `distance` (`1` far off to `5` inside the thoughts), `dominant` (the record the rest of it serves). Nested Parts inherit `voice`, `seen_by` and `distance`. Author only: no `pov` or `reader` view shows one |
| `Scheme` | **`name`**, **`steps`** in order (each has a unique `name`, optionally `means` in one line, `by` naming a role and `optional` default false), `roles` (distinct names), `clock` (`page` default, `story`, `none` for repeats without order). Author only |
| `Parallel` | **`sides`** (a list of 2+ distinct record IDs at top level, or a `{"side":"piece"}` map inside `in`; omit sides with no counterpart, and the same piece may appear on more than one side), `in` (enclosing `Parallel` ID; may nest), `match` (`same`, `opposite`, `changed`), `ground` (how they agree or part), `through` (record IDs joining the sides in the story), `measure` (record ID they are judged against), `unspoken` (leave it to the reader). Author only |
| `Voice` | **`name`**, `char_id` (when it is a character's own), `person` (`first`, `second`, `third`), `tense` (`past`, `present`), `knows` (`everything`, or `own`: what its character believes; default `own` with `char_id`, `everything` without), `to` (`Char` or `Group` whom the telling addresses), `traits` (how it talks, in words). Author only |
| `Image` | **`name`**, `parent_id` (a larger `Image` it sits inside, e.g. ember inside fire). Author only |
| `Problem` | **`text`**, `on` (records or Parts where it shows), `because_of` (what it comes from, once you have an idea), `tried` (each fix that did not hold, in words), `status` (`open` default, `fixed`, `accepted` the author likes it that way). Author only |

`track`: `external`, `internal`, `relational`, `thematic`, `ritual`. `truth_mode`: `settled`, `open_slot`, `unknowable_by_design`, `superposed`.

## Assertions

| Record | Fields |
|---|---|
| Edge | **`src`**, **`rel`**, **`dst`**, `props` |
| Delivery | **`recipient_id`**, **`channel`** (`visual_action`, `sensory_clue`, `initial_fact` known from the start, `system_notice`), **`summary`**, `fact_id`, `event_id`, `t_story`, `seq` |
| Belief | **`holder`**, **`target`**, **`epistemic_state`** (`knows_true`, `believes_false` thinks target is untrue, `suspects`, `unaware`, `uncertain`, `misremembers`), **`acquisition`** (`observed`, `told_by`, `inferred`, `assumed`, `lied_to`, `initial`), `delivery_id` (a `Delivery` or `Saying`), `source_event`, `origin_event_id`, `value`, `modality` (`factual`, `lens` how they see it, not what they know) |
| Reader | **`target`**, `revealed_at_page`, `exposure` (`withheld`, `buried`, `prominent`, `flagged`), `reliability` (`reliable`, `misreport`, `underreport`, `ambiguous`) |
| Signal | **`concept`**, **`value`**, `target`, `t_page`, `t_story`, `phase`, `phase_label`, `cycle`, `note`, `secret` |
| Play | `plays(WHAT, SCHEME, NAME)` gives **`what`**, **`scheme`**, **`name`**. An Event or Part plays a step, a Char, Group, Object or Fact a role. Quote names with spaces as JSON strings. `in` (Thread or Part for separate storylines), `implied` (left unsaid), `reversed` (opposite act, steps only). Role assignments take ordinary validity dates. Author only |
| Saying | **`speaker`** (`Char` is speech, heard in-world; `Voice` is narration, never heard in-world), **`target`** (any node, or an edge ID such as `^step` to accept or dispute an inference. Restricted views omit sayings about edges and hide `target` and `how` for unseen nodes), **`how`** (`names`, `asserts`, `denies`, `asks`, `promises`, `hides`, `likens`), `words` (as they stand on the page; a secret needs them, and `hides` without them is a silence), `to` (`Char`s it is said to), `private` (only `to` hears it; otherwise anyone witnessing `event_id` does, and speech inside a frame does not authorize outer-story knowledge), `event_id` (gives its page, story time and place), `t_page`, `t_story`, `as` (for `likens`: an `Image` or any node), `form` (`simile`, `metaphor`), `ground` (what the two share), `colored_by` (`Voice` or `Char`, free indirect style), `angle` (`unknowing`, `refusing`, `sense`, `place`, `parts`), `recognized_at` (page where it becomes plain what it is) |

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
| `caused_by` | any | any | the effect is `src`; join causes with `+` when they only work together (separate edges are independent); `ground` limits how far the cause reaches. With `+` or `ground` the edge is author only |
| `enables` | any | any | the cause is `src`; `ground` limits how far it reaches (author only with `ground`) |
| `hinders` | Event, Part, Fact, Constraint, Char, Group, Object | Event, Part, Thread, Want | `severity` (`partial`, `full`) |
| `advances` | Event, Part | Want | brings it closer |
| `grants` | Event, Part | Want | gets them what they want |
| `costs` | Event, Part | Want | costs them what they want, or give a `price` in words for a sacrifice along the way |
| `ends` | Event, Part | Want | they stop wanting it |
| `opposes` | Want | Want | conflicts either way, even for the same owner |
| `needs` | Event, Part, Saying | any node | author only; assumes the reader knows it here (`Event.mentions` and `Saying` also count toward first use) |
| `foreshadows` | any | any | the setup is `src`; `ground` limits how far it reaches (author only with `ground`) |
| `payoff_for` | any | any | the payoff is `src`; `ground` limits how far it reaches (author only with `ground`) |
| `depends_on` | any | any | `src` depends on `dst`; join destinations with `+` when all are needed together (separate edges are independent); `ground` limits how far the inference reaches. With `+` or `ground` the edge is author only |
| `counts_against` | any | any | `src` casts doubt on `dst` (a claim, a step, or another objection); `ground` qualifies the objection. Author only |
| `simultaneous_with` | any | any | |
| `relates_to` | Char, Group | Char, Group | `trust`, `power`, `warmth`, `intimacy`, `friction` (each -2 to 2), `public`, `status_label`, `frame` |
| `about` | Fact | Char, Group, Constraint, Place, Object, Event | |
| `disposed_by` | Thread | Event, Thread | `decision` (`adopt`, `reject`), `reason` |
| `implies` | Constraint, Fact | Fact, Constraint, Group, Event, or an `implies` or `refutes` edge | |
| `refutes` | Fact, Event, Object | Fact, Event | |
| `bound_by` | Char, Group, Place, Object, Event, Voice, Part | Constraint | `exempt`, `ground` (why the rule applies) |
| `violates` | Event, Char, Group, Voice, Part | Constraint | `ground` (why break it here), `cost_paid`, `cost_note`, `waiver_ref`, `waiver_scope`, `detected`, `public` |
| `member_of` | Char | Group | `role`, `covert` |
| `controls` | Char, Group | Place, Object | `exclusive` |
| `shaped_by` | Char, Group | Event | |
| `rationalizes` | any | any | author only; `src` is only there to make `dst` okay |
| `evokes` | any | Image | `real` (true when the thing itself is real in the story; omit for mood), `ground` |

`anachrony` on any causal or setup edge exempts it from time order. Only the author sets it.

In the example, `par:alone` omits `c:ann`, so the cook's warning has no answer from Ann. A `Saying` targeting `par:verdicts` names the contrast itself. `ikb slice parallels c:ann` shows where the pieces fall in page order, which stand alone and which comparisons characters voice.

One line makes one reason. In the Line-DSL example `key + hour` work together; the confession stands alone. The clock challenges the inference `^way`. Point `counts_against` at `escape` to challenge the claim itself, or at `^doubt` to challenge an objection; neither refutes anything. A saying about an edge is author only even when it includes spoken words.

For a rule of narration give a Constraint `"layer":"style"`. Bind a Voice or Part to it with `bound_by` and attach a `violates` edge to the exceptional passage. Style rules, joint edges, `counts_against`, and edges with `ground` are author only. Iceberg never tests prose against a style rule.
