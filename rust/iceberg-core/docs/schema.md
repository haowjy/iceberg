# Records, fields and relations

## Line-DSL

One record per line; `#` starts a comment line. Omit status for `tentative` (`[Event]` or bare `^id`), and omit empty `{}`. Write `-` for an unknown reader page or a signal with no target. A line replaces the whole record.

```dsl
:: c:ann [Char committed] {"name":"Ann"}
:: w:truth [Want committed] {"owner":"c:ann","text":"The truth"}
:: c:cook [Char committed] {"name":"The Cook"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: part:feast [Part committed] {"summary":"The feast","level":"chapter","from_page":3,"voice":"v:nar","seen_by":"c:ann","distance":3,"pace":"scene","change":"Ann stops trusting her host"}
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
believes(c:cook, f:poison, knows_true, initial) ^b0 [committed]
says(c:cook, f:poison, asserts) ^s_warn [committed] {"event_id":"e:toast","to":["c:ann"],"private":true,"words":"Do not drink."}
believes(c:ann, f:poison, knows_true, told_by, ^s_warn) ^b1 [committed]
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

A `*.ikb` file holds these lines directly. A `.md` file holds them in hidden `<!-- ikb ... -->` comments (case-insensitive, attaching to the next paragraph with text below) or visible fenced `ikb` blocks. Other HTML comments are ignored; literal code is never parsed or stripped. Inside `<!-- ikb`, write `--\u003e` in JSON strings instead of `-->`.

The `@allow` directive sets one warning aside until `target` or a record in `refs` changes (`ikb warnings` writes it for you):

```text
@allow(stale-dependent, target=f:fear, refs=[f:poison], hash=0a1b2c3d, by=author, reason="They fear it anyway")
```

With `refs`, `@allow` covers only warnings about those records; without, every warning of that code on `target`.

## Every record

| Field | Holds |
|---|---|
| `id` | Starts with a letter, then letters, digits, `:` `_` `-` `/` (any script). Assertions start with `^` |
| `canon_status` | `committed`, `tentative`, `hypothetical`, `shelved` (good, wrong place), `rejected` |
| `disposition_reason` | Why it was set aside |
| `provenance` | `author_stated`, `text_explicit`, `model_inferred` (agent default), `reader_assumed`, `from_memory` (never committed) |
| `scaffolding` | `true` for a placeholder to replace later; `readiness` counts them |
| `keep` | `true` when the author won't cut it (author-only edit/remove/support protection; hidden from POV/reader) |
| `content_rating` | `general`, `teen`, `mature`, `explicit` (`--max-content-rating` blanks prose above ceiling) |
| `valid_from_story`, `valid_until_story`, `valid_from_page`, `valid_until_page` | Half-open `[from, until)`. Cut views need dated evidence for beliefs, links, threads and non-`common` facts |
| `supersedes` | ID of the record this one replaces |
| `spans` | Give `doc_id` and quote, e.g. `[{"doc_id":"ch01.md","quote":"Exact words"}]`. Whole words in visible prose (CJK unspaced, whitespace and emphasis normalized). Missing or ambiguous quotes warn |
| `frame_id` | Telling Event. Opens the tale without supplying dates. Keep its own story clock |
| `true_in_story` | On a framed record, `true` or `false` in the outer story; omit for a tale alone. Author only |
| `attestation`, `meta` | `attested`, `disputed`, `archival_silence`, `invented`, `deliberately_bent`; a JSON object of metadata |

## Nodes

All also take `description` (text) and `tags` (list of strings). **Bold** is required.

| Kind | Fields |
|---|---|
| `Char` | **`name`**, `aliases` (list), `lang`, `lifecycle` (`alive`, `dead`, `incapacitated`, `absent`, `unborn`), `motive`, `wound` (strings), `boundaries`, `blind_spots`, `skills_and_limits` (string lists), `public_name` (replaces name in views, aliases stay private), `public_role` (all eras) |
| `Want` | **`owner`** (`Char`/`Group`), **`text`**, `aim` (`get`, `keep`, `escape`), `for` (`Char`/`Group`), `from` (earlier `Want`), `visibility` (`local`: owner knows, `common`: everyone knows, `secret`: even the owner needs explicit knowledge). POV shows the want, not `from` or its story links |
| `Expectation` | **`target`** (any node), `text` (omit only when `target` is a `Fact`/`Event`/`Want` expected as stated), `outcome` (`confirmed`, `overturned`; omit if unsettled), `because_of` (list of cue IDs). Author only |
| `Place` | **`name`**, `aliases` (list), `lang`, `parent_place_id` |
| `Object` | **`name`**, `aliases` (list), `lang`, `unique` (one holder at a time), `concealed`, `condition` (`intact`, `damaged`, `consumed`, `lost`), `quantity` |
| `Event` | **`summary`** (all present see it, put hidden motives and lies in `description` or separate records), `t_story`, `t_page`, `location_id`, character lists `actors`, `participants`, `observers`, `kills`, `posthumous_actors`; `mentions` (list of node IDs, mentioned only), `role` (`turning_point`, `texture`), `turn_type` (`conflict`, `juxtaposition`, `revelation`, `decision`), `track`, `teller` (`Char` or `Voice` telling a tale to `observers`; `Voice` shows as `"narrator"` to readers and is omitted in POV), `staging_pos`, `ages` (`{"CHAR_ID":years}` as the story gives them; readers don't see it, and a character sees only their own) |
| `Fact` | **`text`**, `visibility` (`local` default, `common` everyone, `secret` needs disclosure), `role` (`background`, `clue`, `red_herring`, `secret`, `alibi`, `anomaly`, `claim`, `evidence`, `tombstone`), `truth_mode`, `observable_sign`, `mutability` (`invariant`, `evolving`, `conditional`), `decay_after_story` |
| `Thread` | **`summary`**, `commitment` (`promised` nags in `open_setups`, `ambient`, `dropped`), `status` (`planted`, `open`, `advanced`, `resolved`, `blocked`, `refuted`, `parked`), `setup_event_id`, `payoff_event_id`, `target_payoff_page`, `needs_plant_before_page`, `last_touched_page`, `closed_by` (list of IDs), `parent_id`, `visibility` (`local` by default, setup alone grants no POV access), `stakes` (object with ID lists `at_risk`, `for_char`), `visible_sign`, `truth_mode`, `track`, `affect_type` (`promise`, `yearning`, `anticipation`, `comfort`), `mode` (`linear`, `recurring`, `ritual`) |
| `Group` | **`name`**, `aliases` (list), `lang`, `group_kind`, `public_face`, `leader_id`, `home_place_id`. End the group with `valid_until_story` |
| `Constraint` | **`name`**, **`statement`**, `visibility` (as for `Fact`), `layer` (`diegetic`, `norm`, `contract`, `style` author-only narration rule), `rigor` (`hard`, `soft`, `opaque`), `cost_or_consequence`, `enforced_by`, `forbids_tags` (list of strings), `observable_sign`, `exception_or_dissent`, `year` (how many steps of story time make a year, on one rule) |
| `Part` | **`summary`**, `level` (volume, chapter, scene, beat, section), `parent_id`, `from_page` (runs until the next sibling starts), `before`, `change`, `after`, `voice` (`Voice`/`Char`), `seen_by` (`Char`), `distance` (`1`..`5`), `pace` (`scene`, `summary`, `pause`, `ellipsis`), `dominant`. Children inherit `level`, `voice`, `seen_by`, `distance` and `pace` unless overridden. Author only |
| `Scheme` | **`name`**, **`steps`** (ordered `{name, means?, by?, optional?}`), `roles` (list of distinct names), `clock` (`page`, `story`, `none`). Author only |
| `Parallel` | **`sides`** (list of 2+ distinct IDs at top level, or `{"side":"piece"}` map inside `in`; omit sides with no counterpart, a piece may appear on multiple sides), `in` (enclosing `Parallel`; nests), `match` (`same`, `opposite`, `changed`), `ground`, `through` (list of joining IDs), `measure` (standard ID), `unspoken` (flag implicit echoes; target the `Parallel` with a `Saying` when voiced). Author only |
| `Voice` | **`name`**, `char_id`, `person` (`first`, `second`, `third`), `tense` (`past`, `present`), `knows` (`everything`, `own`; defaults `own` with `char_id`), `to` (`Char`/`Group`), `traits` (list of strings). Author only |
| `Image` | **`name`**, `parent_id` (enclosing `Image`). Author only |
| `Problem` | **`text`**, `on` (list of record IDs), `because_of` (list of suspected cause IDs), `tried` (list of failed fixes in words), `status` (`open`, `fixed`, `accepted`). Author only |

`track`: `external`, `internal`, `relational`, `thematic`, `ritual`. `truth_mode`: `settled`, `open_slot`, `unknowable_by_design`, `superposed`.

## Assertions

| Record | Fields |
|---|---|
| Edge | **`src`**, **`rel`**, **`dst`** (or `a + b` on `depends_on`/`caused_by`), `props` (`public: true` for common knowledge) |
| Delivery | **`recipient_id`**, **`channel`** (`visual_action`, `sensory_clue`), **`summary`**, `fact_id` (`Fact` or `Constraint`), `event_id` (a `sensory_clue` shares only its summary), `t_story`, `seq` (ties go highest first). Neither channel can tell a secret |
| Belief | **`holder`**, **`target`**, **`epistemic_state`** (`knows_true`, `believes_false`, `suspects`, `unaware`, `uncertain`, `misremembers`), **`acquisition`** (`observed`, `told_by`, `inferred`, `assumed`, `lied_to`, `initial`: knew from the start, or from its own date if they learned it offstage), `delivery_id` (`Delivery`/`Saying`), `source_event`, `value` (scalar), `modality` (`factual`, `lens`). Optional last pair in `believes(…)` gives acquisition and evidence (`^id` for a Delivery or Saying, node ID for an Event) |
| Reader | **`target`**, `revealed_at_page`, `exposure` (`withheld`, `buried`, `prominent`, `flagged`), `reliability` (`reliable`, `misreport`, `underreport`, `ambiguous`) |
| Signal | **`concept`**, **`value`**, `target`, `t_page`, `t_story`, `note`, `secret` |
| Play | `plays(WHAT, SCHEME, NAME)`: **`what`** (`Event`/`Part` for step; `Char`/`Group`/`Object`/`Fact` for role), **`scheme`**, **`name`** (quote spaces), `in` (`Thread`/`Part` storyline), `implied`, `reversed` (steps only). Author only |
| Saying | **`speaker`** (`Char` heard in-world; `Voice` narration, never heard), **`target`** (any node, or an edge ID — edge-targeting sayings are author only; restricted views hide `target`/`how` for unseen nodes), **`how`** (`names`, `asserts`, `denies`, `asks`, `promises`, `hides`, `likens`), `words` (needed for secrets; blank `hides` is silence), `to` (list of IDs), `private`, `event_id`, `t_page`, `t_story`, `as` (for `likens`), `form` (`simile`, `metaphor`), `ground`, `colored_by` (`Voice`/`Char`), `angle` (`unknowing`, `refusing`, `sense`, `place`, `parts`), `recognized_at` (on `names`: until that page, reader views leave `target` out of `event_id`) |

## Relations

`any` accepts any node or assertion. Unlisted props are kept unchecked. Joint `+` edges and edges with `ground` are author only.

| `rel` | `src` | `dst` | `props` / notes |
|---|---|---|---|
| `located_at` | any | Place | A Char stays until their next location or located Event. Observers count, mentions and posthumous actors do not. Use story time, or page order for page-only plans |
| `contains` | any | any | |
| `connected_to` | Place | Place | `door` (`open`, `closed`, `locked`), `travel_time`, `distance_band` (`adjacent`, `local`, `regional`, `distant`) |
| `sightline_to` | Place | Place | |
| `sound_bleeds_to` | Place | Place | |
| `holds` | Char | Object | A `unique` object travels with its keeper until the next `holds` or `located_at`. Name it in Event `mentions` after the old start and by the new one, with the new keeper present or (for `located_at`) at the destination. For ownership use `controls` |
| `caused_by` | any | any | effect is `src`; `+` joins co-required causes; `ground` |
| `enables` | any | any | cause is `src`; `ground` |
| `hinders` | Event, Part, Fact, Constraint, Char, Group, Object | Event, Part, Thread, Want | `severity` (`partial`, `full`) |
| `advances` | Event, Part | Want | author only; brings it closer |
| `grants` | Event, Part | Want | author only; fulfills it |
| `costs` | Event, Part | Want | author only; loses it, or `price` in words for a sacrifice |
| `ends` | Event, Part | Want | author only; stops wanting it |
| `opposes` | Want | Want | author only; conflicts either way |
| `needs` | Event, Part, Saying | any node | author only; assumes reader knows `dst` here; not a cause |
| `foreshadows` | any | any | setup is `src`. For Event → Thread use `setup_event_id` instead. `ground` |
| `payoff_for` | any | any | payoff is `src`. For Event → Thread use `payoff_event_id` instead. `ground` |
| `depends_on` | any | any | `src` depends on `dst`; `+` joins co-required premises; `ground` |
| `counts_against` | any | any | author only; `src` questions `dst` (claim, step, or objection); `ground` |
| `relates_to` | Char, Group | Char, Group | `trust`, `power`, `warmth`, `intimacy`, `friction` (-2..2), `public`, `status_label`, `frame` (one-way in POV unless `public: true` or believed) |
| `about` | Fact, Constraint | Char, Group, Constraint, Place, Object, Event | |
| `implies` | Constraint, Fact | Fact, Constraint, Group, Event, or `implies`/`refutes` edge | |
| `refutes` | Fact, Event, Object | Fact, Event | |
| `bound_by` | Char, Group, Place, Object, Event, Voice, Part | Constraint | `exempt`, `ground` (author only with `ground`) |
| `violates` | Event, Char, Group, Voice, Part | Constraint | `ground` (author only with `ground`), `cost_paid`, `cost_note`, `waiver_ref`, `waiver_scope`, `detected`, `public` |
| `member_of` | Char | Group | `role`, `covert` |
| `controls` | Char, Group | Place, Object | `exclusive` |
| `rationalizes` | any | any | author only; `src` is an excuse for `dst` |
| `evokes` | any | Image | author only; `real` (true when literal in-world), `ground` |

`anachrony` on any causal or setup edge exempts it from time order. Only the author sets it.
