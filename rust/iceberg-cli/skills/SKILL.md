---
name: ikb
description: |
  Iceberg (ikb) guide to story records, views, slices, MCP and checks.
---

# Iceberg CLI Mechanics (`ikb`)

> **Pre-1.0:** Commit or back up your files before upgrading `ikb`; newer versions may read them differently.

Write one record per line in `*.ikb`, hidden `<!-- ikb ... -->` comments in chapters or visible fenced `ikb` blocks in Markdown notes. Run `ikb check` for contradictions and drift.

- **Nodes (16):** `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread`, `Group`, `Constraint`, plus author-only `Part`, `Voice`, `Image`, `Scheme`, `Parallel`, `Want`, `Expectation`, `Problem`.
- **Assertions (7, IDs start with `^`):** edges (`src -rel-> dst ^id`), `delivery(...)`, `believes(...)`, `reader_knows(...)`, `signal(...)`, `says(...)`, `plays(...)`.
- Use integer `t_page` for reading order and `t_story` for chronology. Date the Event once. Sayings and beliefs inherit dates from their evidence.
- Reads include `tentative` plans. Use `--canon-only` for `committed` records. Author `recall` can also find `hypothetical`, `shelved` and `rejected` records by ID.
- Record what other beats rely on, contradict, conceal, promise or echo.
- See `ikb skill show schema <Kind|Section>` or `ikb skill show errors <code|rule>`. Any command takes `--json`.

Omit the status to plan (`[Event]` or just `^id`). Omit empty `{}` too. Use arrays for lists. Try these examples in an empty folder.

## Start

Project root is the nearest ancestor with `iceberg.toml` or `.git` (override with `--root DIR`). `iceberg.toml` is optional and accepts `pack` (`fiction` or `core`) and `exclude` globs.

```bash
printf 'pack = "fiction"\n' > iceberg.toml
cat > world.ikb <<'IKB'
# People and places
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Great Hall"}
:: p:cellar [Place committed] {"name":"Cellar"}

# The toast
:: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:bo"],"observers":["c:ann"]}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
:: f:custom [Fact committed] {"text":"The host always drinks first","visibility":"common"}
IKB
ikb check
```

Everyone present, observers included, stays at the Event’s location until their next move. Use `located_at` between scenes. A `unique` object follows its holder until the next `holds` or `located_at`. Name it in the transfer Event’s `mentions`. Use `valid_until_story` or `valid_until_page` to leave a gap. When a Group ends, end `member_of` and `controls` by its `valid_until_story`.

`ikb slice relations c:bo --kind located_at --page 3` gives Bo’s last place. Add `--mode pov --pov c:ann` for Ann’s last sighting.

## Inline chapter records & reading

Put chapter records in hidden `<!-- ikb ... -->` comments (case-insensitive) above the paragraph they describe. They attach to the next paragraph with text below (explicit `spans` win). Other HTML comments are ignored; literal code is never parsed or stripped. Inside `<!-- ikb`, escape `-->` in JSON as `--\u003e`. Iceberg never edits `.md` files (`ikb fmt` formats `.ikb` files only).

```bash
ikb find "poison wine"                       # search all visible records, including speech, deliveries and edge notes (--kind Saying narrows)
ikb recall e:toast                           # one record of any status, with quotes and plants
ikb pov c:ann --page 3 --detail compact      # Ann's view at page 3 (--format md for a brief)
ikb find wine --mode reader --page 3         # reader view at page 3
ikb recall e:toast --mode reader --page 3 --include-quotes
ikb mermaid --center p:hall --hops 1         # cluster, causal, or dynamics diagram
ikb render --out notes.md                    # full author reference page (secrets included)
```

- `--detail compact` drops spans/bookkeeping; `names_only` is shorter. Slices and `passage` cap at 15 records and set `truncated`.
- `--include-quotes` is reader-only and shows a dated record's first explicit quote (only the author reads live file paragraphs).
- **MCP server:** `ikb mcp` serves author tools (`--profile read`) or a zero-leak locked view (`--profile pov-read --lock-mode pov --lock-pov c:ann --lock-page 3` or `--lock-mode reader --lock-page 3`; add `--lock-inside EVENT_ID` to lock inside a tale).

## All 22 slices (`ikb slice <name> [target]`)

| Group | Slice | Target | Answers |
|---|---|---|---|
| **World & POV** | `what_knows` | `char_id` | What one character knows (POV-safe) |
| | `sightlines` | `place_id` | Sight and sound paths, even through closed doors (`--max-hops`) |
| | `relations` | `entity_id` | Edges touching an entity (`--kind`) |
| | `reader_knows` | — | What the reader has been shown (Reader-safe) |
| **Planning & Pacing** | `open_setups` | — | Open `promised` threads & setups (`--commitment`) |
| | `needs_plant` | — | Threads needing an earlier plant (`--before-page`) |
| | `readiness` | — | Unready scenes (`--page` = draft frontier). One informed actor per secret suffices |
| | `shape` | `[part_id]` | Outline `Part`s, counts, and `because`/`but`/`then` joins |
| | `questions` | `[thread_id]` | Openings, suspense/curiosity, surprises, scene movement |
| | `scheme` | `scheme_id` | `Scheme` steps and roles by storyline |
| | `wants` | `[target_id]` | `Want`s and scene changes (scene, owner, want, or book) |
| | `expectations` | `[target_id]` | Reader guesses, clues, reveals, and who knew |
| | `needs` | `[target_id]` | Prerequisites and whether explained by first use |
| **Craft & Telling** | `tales` | `[telling_id]` | Framed tellings, or one telling and its contents |
| | `voice` | `voice_id` | Lies, mistakes, withholdings, names, likenings (`Voice`/`Char`) |
| | `image` | `image_id` | Appearances in page order, real things, unlinked pairs |
| | `told` | `target_id` | Everything said about a record, naming delay, recognition |
| | `parallels` | `target_id` | Sides, pieces, page order, gaps, spoken lines |
| **Refactoring** | `trace_back` | `target_id` | What a record rests on (`--max-hops`) |
| | `trace_forward` | `target_id` | What rests on a record (`--max-hops`) |
| | `without` | `target_id` | What falls, shakes, hangs, or touches a `keep` without it |
| | `problems` | `[part_id]` | Open `Problem`s, `rationalizes`, shared causes, premises |

## Secrets, beliefs, and POV limits

Hearing is separate from believing. End `believes(…)` with acquisition and evidence. Use `told_by, ^line` for speech the listener hears, `initial` alone for what they knew from the start (add a date if they learned it offstage), `inferred, event` for the scene where they work it out or `observed, event` for a silent act (witness present, fact `about` the Event). A tale’s `asserts` can show listeners a framed fact before they believe it.

```bash
cat >> world.ikb <<'IKB'
:: c:cook [Char committed] {"name":"The Cook"}
:: o:cup [Object committed] {"name":"Silver cup","unique":true}
:: g:staff [Group committed] {"name":"Hall staff","leader_id":"c:cook"}
:: k:toast [Constraint committed] {"name":"Toast etiquette","statement":"The host drinks first","layer":"norm","rigor":"soft","forbids_tags":["guest_first"]}
c:cook -member_of-> g:staff ^staff [committed] {"props":{"role":"head cook"}}
believes(c:cook, f:poison, knows_true, initial) ^knew [committed]
signal(tension, c:ann, 0.8) ^fear [committed] {"t_page":3}
says(c:cook, f:poison, asserts) ^warning [committed] {"event_id":"e:toast","to":["c:ann"],"private":true,"words":"Do not drink."}
believes(c:ann, f:poison, knows_true, told_by, ^warning) ^ann_knows [committed]
reader_knows(f:poison, 12, reliable) ^reader_poison [committed]
IKB
ikb fmt
ikb check
```

- Facts, rules (`Constraint`) and Threads default to `local`. Show them through `knows_true`, `suspects` or `uncertain`. Witnessing a setup alone gives no question away. Use `common` for everyone or `secret` for knowledge only. `rigor` governs enforcement.
- **`believes_false`, `misremembers`, `unaware`** never expose their target. For wrong guesses about a secret, write a separate `local` fact in the character's words.
- Write names (`public_name` can replace a name), `public_role`, `public_face`, signs and `Event.summary` for everyone who sees them. Write `skills_and_limits` and `boundaries` as the character knows them. Keep private interpretations in `description`, `motive`, `wound` or `blind_spots`. POV says `certain`/`disbelieves` and renders `lied_to` as `told_by`.
- Everyone at an Event knows who else is there. For an unseen witness use `delivery(ada, visual_action)` with the `event_id` and `summary`. For sound alone, `delivery(ada, sensory_clue) ^tap {"event_id":"e:below","summary":"One clink."}` gives away neither room nor source.
- Leave permanent `connected_to`, `sightline_to` and `sound_bleeds_to` links undated. They show even at a page cut once both places are known. Mark secret paths `"props":{"public":false}`.
- POV shows your own outgoing ties, positions and possessions you witness, links marked `"props":{"public":true}` and links you know. `relates_to` is one-way (for shared ties like family, mark `public: true`, record both sides, or add a belief). For a cause or proof use `public` or a belief targeting the edge ID. A tale shows its listeners who was where with what, never feelings or causes unless marked the same way. `--place` or `--chars` puts the scene first. Only `--limit` shortens it.

Use `signal(concept, target, number)` for a measured change, not a belief. Write `-` in place of a missing signal target or an unknown `reader_knows` page.

## Voices, sayings, images, and parallels

- A `Char` speaks aloud. A `Voice` narrates. Record consequential lines, silences (`hides`, omit `words`), comparisons (`likens` + `as`), free indirect style (`colored_by`) or delayed names (`names` + `recognized_at` hides that person in the reader’s event until recognition).
- **`Image` & `evokes`:** nest images with `parent_id`; add `"props":{"real":true}` on `evokes` when the image is literal in-world.
- **`Parallel`:** direct comparison of specific records (`sides` list at top level; `in` + `{"side":"piece"}` map for nested rows, omitting gaps; `unspoken: true` flags implicit echoes; target the `Parallel` with a `Saying` when voiced). See `ikb skill show schema Parallel`.

```bash
cat >> world.ikb <<'IKB'
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past","traits":["terse"]}
:: i:fire [Image committed] {"name":"Fire"}
says(v:nar, f:poison, hides) ^nar_hides [committed] {"t_page":3}
says(v:nar, c:bo, likens) ^bo_fire [committed] {"t_page":3,"as":"i:fire","form":"simile","ground":"warmth masking danger","words":"Bo smiled like a banked fire."}
:: par:foils [Parallel committed] {"sides":["c:ann","c:cook"],"measure":"c:bo","through":["e:toast"]}
:: par:secret [Parallel committed] {"in":"par:foils","sides":{"c:ann":"^ann_knows","c:cook":"^warning"},"match":"changed","ground":"One learns what the other tells","unspoken":true}
IKB
ikb slice voice v:nar
ikb slice image i:fire
ikb slice told c:bo
ikb slice parallels c:ann
```

## Chapter loop, checks, and warnings

Write `<!-- ikb` blocks on load-bearing paragraphs. In a git repo, `ikb check` compares against `HEAD` (`--base REF`, `--no-base`), reporting span-quote warnings, edit notes (changed paragraphs + resting passages elsewhere), ripple warnings (`stale-belief`, `stale-dependent`), and trust rules (agents cannot open secrets, downgrade author/text claims, or set `author_stated`; only the author passes `--as author`).

```bash
mkdir -p story
cat > story/ch01.md <<'MD'
# One

<!-- ikb
:: e:flinch [Event committed] {"summary":"The cook flinches at the toast","t_page":3,"t_story":3,"location_id":"p:hall","observers":["c:ann"]}
:: t:cook [Thread committed] {"summary":"Why did the cook flinch?","setup_event_id":"e:flinch"}
-->
Ann saw the cook flinch as Bo raised the cup.
MD
cat > story/ch02.md <<'MD'
# Two

<!-- ikb
:: e:confront [Event committed] {"summary":"Ann questions the cook","t_page":8,"t_story":4,"location_id":"p:cellar","actors":["c:ann"]}
e:confront -caused_by-> e:flinch ^because_flinch [committed]
-->
Down in the cellar, Ann asked why he had flinched.
MD
ikb fmt
ikb passage story/ch01.md:7                  # records on paragraph + 1-hop neighbors with file:line
ikb prose story/ch01.md                      # comment-free Markdown for blind readers
git init -q && git config user.email test@example.com && git config user.name Test
git add . && git commit -qm "Chapters 1 and 2"
sed -i.bak 's/Ann saw the cook flinch/Ann saw the steward flinch/' story/ch01.md && rm story/ch01.md.bak
ikb check                                    # edit note flags story/ch01.md and story/ch02.md
sed -i.bak 's/The cook flinches at the toast/The steward flinches at the toast/' story/ch01.md && rm story/ch01.md.bak
ikb check
```

- **Exits:** `0` = no errors (warnings/notes may remain); `1` = usage/ID/file error; `2` = story error or unreadable line.
- **Triage against accepted prose:** fix wrong records; report prose contradictions without inventing deliveries; ask the author before retcons, waivers, or lowering `visibility`/`rigor`.
- **Suppressing warnings:** `ikb warnings` prints `@allow(...)` lines; add a real `reason` (lapses when any named record changes; errors cannot be suppressed; `--suppressed` lists active allows).

## Plan small

Write the outline in plain words first. Records don't retell it. They hold what you will need to ask about later, and most chapters need only a few:

- a secret, and who knows it from the start
- a question you promise to answer, with the Events that open and close it
- why one chapter leads to the next
- a thing that matters and changes hands
- whose eyes a chapter is seen through

Put each chapter's records above its paragraph. Leave out the rest until a question needs it: positions, motives, moods, and anything the paragraph already says.

```bash
cat > outline.md <<'MD'
# The letter

<!-- ikb
:: o:letter [Object] {"name":"The letter","unique":true}
:: f:forged [Fact] {"text":"The cook forged the letter","visibility":"secret"}
believes(c:cook, f:forged, knows_true, initial) ^cook_forged
:: t:letter [Thread] {"summary":"Who wrote it?","commitment":"promised","setup_event_id":"e:found","payoff_event_id":"e:owns_up"}
:: part:one [Part] {"summary":"Found","level":"chapter","from_page":100}
:: e:found [Event] {"summary":"Ann finds the letter","t_page":100,"actors":["c:ann"],"mentions":["o:letter"]}
c:ann -holds-> o:letter ^ann_letter {"valid_from_page":100}
-->
A letter under Ann's plate says Bo stole the silver. She tells no one.

<!-- ikb
:: part:two [Part] {"summary":"Burned","level":"chapter","from_page":200}
:: e:burns [Event] {"summary":"Bo burns the letter","t_page":200,"actors":["c:bo"]}
c:bo -holds-> o:letter ^bo_letter {"valid_from_page":200}
e:burns -caused_by-> e:found ^because
-->
Bo feeds the letter to the stove.

<!-- ikb
:: part:three [Part] {"summary":"Owned up","level":"chapter","from_page":300}
:: e:owns_up [Event] {"summary":"The cook owns up","t_page":300,"actors":["c:cook","c:ann"]}
-->
The cook tells Ann who wrote it.
MD
ikb check            # the letter reached Bo with no scene for it
ikb slice shape      # chapter three follows by "then": nothing makes her own up
```

A "then" or a warning is a question for the plan, not always a fault. `slice questions`, `open_setups` and `needs_plant` ask others. `ikb pov c:ann --page 200` is what Ann can know when you draft her scene.

## Outline, tales, and schemes

- A `promised` Thread opens at `setup_event_id` and closes at `payoff_event_id`. Put both on the Thread. Use `foreshadows` between scenes.
- **Outline** A `Part` runs from `from_page` until the next sibling starts. Set `parent_id` to inherit `level`, `voice`, `seen_by`, `distance` and `pace`. Override any of them. `shape` counts turns, news, questions and sibling joins (`because`/`but`/`why later`/`then`). `questions` tracks suspense, curiosity and surprises.
- **Tales** use an Event with `teller` and `observers`. Inside, set `frame_id` to that Event. It supplies no page. Date records for `--page`/`--story` (`valid_from_page`/`valid_from_story` or dated evidence). `--inside EVENT_ID` enters the inner clock. Only authors see `true_in_story`.
- **Schemes:** `Scheme` defines ordered `steps` and `roles`; `plays(WHAT, SCHEME, NAME)` assigns events/parts to steps and entities to roles (use `in` per storyline). See `ikb skill show schema Scheme` and `Play`.

```bash
cat > plan.ikb <<'IKB'
:: t:wine [Thread] {"summary":"Who poisoned the wine?","commitment":"promised","setup_event_id":"e:toast","payoff_event_id":"e:duel","target_payoff_page":40}
:: e:duel [Event] {"summary":"Ann accuses Bo","t_page":42,"actors":["c:ann","c:bo"]}
e:duel -depends_on-> f:poison ^duel_rests
:: t:guest [Thread committed] {"summary":"Can a guest drink first?","status":"blocked","closed_by":["f:custom"]}
:: t:key [Thread committed] {"summary":"The cellar key","needs_plant_before_page":10}
:: w:safe [Want committed] {"owner":"c:cook","for":"c:ann","aim":"keep","text":"Ann alive","visibility":"secret"}
e:toast -hinders-> w:safe ^danger [committed]
^warning -caused_by-> w:safe ^motive [committed]
:: x:wine [Expectation committed] {"target":"f:poison","text":"The wine is safe","outcome":"overturned","because_of":["e:toast"]}
reader_knows(f:custom, 5, reliable) ^custom [committed] {"exposure":"buried"}
f:custom -foreshadows-> f:poison ^hint [committed]
e:toast -needs-> f:custom ^order [committed]
:: part:feast [Part committed] {"summary":"The feast","level":"chapter","from_page":1,"before":"Ann trusts Bo","change":"she is warned","after":"she watches him"}
:: part:arrival [Part committed] {"summary":"Ann arrives","level":"scene","parent_id":"part:feast","from_page":1}
:: part:warning [Part committed] {"summary":"The toast and the warning","level":"scene","parent_id":"part:feast","from_page":3,"pace":"scene"}
:: tale [Event committed] {"summary":"Bo gives his account","teller":"c:bo","observers":["c:ann"],"t_page":8,"t_story":8}
:: walk [Event committed] {"summary":"Bo walks home","frame_id":"tale","actors":["c:bo"],"t_page":9,"t_story":2,"true_in_story":false}
:: gate [Event committed] {"summary":"The cook bars the gate","frame_id":"tale","actors":["c:cook"],"t_page":11,"t_story":4}
believes(c:ann, walk, knows_true, lied_to, tale) ^taken [committed]
:: welcome [Scheme committed] {"name":"Hospitality","steps":[{"name":"arrival"},{"name":"toast","by":"host"},{"name":"farewell","optional":true}],"roles":["host"]}
plays(part:arrival, welcome, arrival) ^arrives [committed]
plays(e:toast, welcome, toast) ^drink [committed]
plays(c:ann, welcome, host) ^hosts [committed]
IKB
ikb slice open_setups --page 45
ikb slice readiness --page 12
ikb slice needs_plant
ikb slice wants e:toast
ikb slice expectations f:poison
ikb slice needs e:toast
ikb slice shape part:feast
ikb slice questions t:cook
ikb slice tales tale
ikb pov c:cook --inside tale --page 11 --detail compact
ikb slice scheme welcome
ikb check
```

## Changing the past & refactoring

`ikb slice trace_forward ID` follows a change to later effects, deliveries, beliefs and lines of speech. Edit lines in place, including deliveries. Git keeps earlier drafts. `ikb check` warns about records to reread. Use `supersedes` to keep an earlier version in the story.

When fixes keep failing or excuses (`rationalizes`) pile up:
1. Record each `Problem` (`text`, `on`, `tried`, `because_of`) and any `rationalizes` edges.
2. Run `ikb slice problems [PART]` to see shared causes and enclosing premises.
3. Run `ikb slice without ID` on a premise or `Part` to see what `falls`, is `shaken`, is `left_hanging`, and which author `"keep":true` records are touched. The slice names lost assertions up to the record limit. Counts cover the whole plan.
4. Separate reasons can each support a scene. Use `+` on `depends_on` or `caused_by` for reasons needed together, `props.ground` to limit reach, `counts_against` to question a claim/edge, and `says(char, ^edge, denies)` for disagreement. Only the author may modify a `keep` record or remove its support.

```bash
git add . && git commit -qm "Plan and outline"
ikb slice trace_forward f:custom
sed -i.bak 's/The host always drinks first/The guest always drinks first/' world.ikb && rm world.ikb.bak
ikb check --format md
cat >> plan.ikb <<'IKB'
:: f:feast_premise [Fact committed] {"text":"Bo expects the custom to shield him at the toast"}
part:feast -depends_on-> f:feast_premise ^feast_on [committed]
e:toast -depends_on-> f:feast_premise ^toast_on [committed]
:: prob:toast_risk [Problem committed] {"text":"Bo takes an unnecessary risk in public","on":["e:toast"],"tried":["added a distraction","made the hall dimmer"]}
IKB
ikb slice problems part:feast
ikb slice without f:feast_premise
ikb check
```

## Common mistakes

| Instead of | Do |
|---|---|
| A second line with the same ID | Edit in place. For a saved Delivery use a new ID and `supersedes` |
| `{"door":"locked"}` on an edge | `{"props":{"door":"locked"}}` |
| Someone merely mentioned in `actors` | Put them in `mentions` |
| Undated edge expected in `--page N` | Set `valid_from_page` on it |
| `spans` on a `Belief` when quote warns | Put `spans` on the `Event`/`Saying`, or quote exact prose |
