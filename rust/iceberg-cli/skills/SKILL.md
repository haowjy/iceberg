---
name: ikb
description: |
  Iceberg (ikb) guide to story records, views, slices, MCP and checks.
---

# Iceberg CLI Mechanics (`ikb`)

> **Pre-1.0:** Commit or back up your files before upgrading `ikb`; newer versions may read them differently.

## Plan small

Write the outline as paragraphs first. Records don't retell it. Record only what you'll have to ask about later:

- a secret, and who knows it
- a thing that matters and changes hands
- why one chapter leads to the next
- a question you promise to answer

Leave moods, menus and even whole chapters in prose. Two or three records a chapter is plenty.

```bash
mkdir -p drafts && cat > drafts/outline.md <<'MD'
<!-- ikb
:: ann [Char] {"name":"Ann"}
:: bo [Char] {"name":"Bo"}
:: cook [Char] {"name":"The cook"}
:: letter [Object] {"name":"The letter","unique":true}
:: forged [Fact] {"text":"The cook forged the letter","visibility":"secret"}
believes(cook, forged, knows_true, initial) ^cook_knows
:: one [Part] {"summary":"Found","from_page":100}
:: found [Event] {"summary":"Ann finds the letter","t_page":100,"actors":["ann"],"mentions":["letter"]}
ann -holds-> letter ^ann_has {"valid_from_page":100}
-->
A letter under Ann's plate says Bo stole the silver. She tells no one.

<!-- ikb
:: two [Part] {"summary":"Burned","from_page":200}
:: burns [Event] {"summary":"Bo burns the letter","t_page":200,"actors":["bo"]}
bo -holds-> letter ^bo_has {"valid_from_page":200}
burns -caused_by-> found ^because
-->
Bo feeds it to the stove.

<!-- ikb
:: three [Part] {"summary":"Owned up","from_page":300}
:: owns_up [Event] {"summary":"The cook owns up","t_page":300,"actors":["cook","ann"]}
-->
The cook tells Ann who wrote it.
MD
ikb --root drafts check          # the letter reached Bo with no scene for it
ikb --root drafts slice shape    # chapter three joins by "then": why does the cook own up?
```

Each answer is a question for the story, not always a fault. Fix the story, not only the record.

Write one record per line in `*.ikb`, hidden `<!-- ikb ... -->` comments or visible fenced `ikb` blocks in Markdown. Omit empty `{}`; use arrays for lists. Nodes start with `::`; assertions (including edges) have `^id`. Keep IDs unique. See `ikb skill show schema <Kind|Section>` and `ikb skill show errors <code|rule>`. Commands accept `--json`.

Omit status to plan (`[Event]`, bare `^id`). Reads include tentative plans; `--canon-only` takes committed records. When the scene becomes canon, change `[Event]` to `[Event committed]` **and** promote everything it references, including cast, props and place. Promote assertions separately (`^id [committed]`). For a fuller example after promotion, run the shell blocks in order in an empty folder.

Root: nearest ancestor with `iceberg.toml` or `.git` (override: `--root DIR`). Optional config takes `pack` (fiction/core) and exclude globs.

```bash
printf 'pack = "fiction"\nexclude = ["outline-before.md", "drafts/**"]\n' > iceberg.toml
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

Use integers: `t_page` for reading order (leave gaps), `t_story` for chronology. To keep ages right, put `"ages":{"c:ann":13}` on the Event where the story gives one, and `"year":365` on one `common` `Constraint` if a step of `t_story` is a day. `check` catches ages that don't fit, `slice shape` gives each person's age when a chapter last shows them, and `pov --story N` gives the character's. Sayings and beliefs inherit dates from evidence. **Draft from the page before the scene**: `ikb pov c:ann --page 2 --format md` for the toast. Page 3 includes its Events; use that to check afterwards. A tie with no date was always true, so date one that starts later. If it has only a story date, pass `--story` as well. `located_at` and `holds` always need a date. Don't give a blind writer the author's outline.

Everyone present stays until their next move (`ikb slice relations c:bo --kind located_at`). Use `located_at` between scenes. A `unique` object travels with its holder until another `holds` or `located_at`. Put it in Event `mentions` with the new holder present or at the new place. End intervals with `valid_until_story` or `valid_until_page` (exclusive), including memberships and control when a Group ends.

## Read the story

Hidden blocks attach to the next paragraph with text; explicit `spans` win. Literal code stays intact. Inside comments escape `-->` as `--\u003e`. Only `ikb fmt` edits records, in `.ikb` files only.

```bash
ikb find "poison wine"                       # --kind Saying narrows
ikb recall e:toast                           # author: any status, even rejected/shelved/hypothetical
ikb pov c:ann --page 3 --detail compact      # after the toast
ikb find wine --mode reader --page 3         # reader view at page 3
ikb recall e:toast --mode reader --page 3 --include-quotes
ikb mermaid --center p:hall --hops 1         # cluster, causal, or dynamics diagram
ikb render --out notes.md                    # full author reference page (secrets included)
```

- `--detail compact` drops spans/bookkeeping; `names_only` is shorter. Reads give every match unless you pass `--limit`; `find` gives 15 at a time.
- `--include-quotes` is reader-only and shows a dated record's first explicit quote (only the author reads live file paragraphs).
- **MCP server:** `ikb mcp` serves author tools (`--profile read`) or a zero-leak locked view (`--profile pov-read --lock-mode pov --lock-pov c:ann --lock-page 3` or `--lock-mode reader --lock-page 3`; add `--lock-inside EVENT_ID` to lock inside a tale).

## Slices (`ikb slice <name> [target]`)

| Slice | Target | Answers |
|---|---|---|
| `what_knows` | `char_id` | What one character knows (POV-safe) |
| `sightlines` | `place_id` | Sight out, sound in/out even through closed doors (`--max-hops`) |
| `relations` | `entity_id` | Edges touching an entity (`--kind`) |
| `reader_knows` | — | What the reader has been shown (Reader-safe) |
| `open_setups` | — | Open `promised` threads & setups (`--commitment`) |
| `needs_plant` | — | Threads needing an earlier plant (`--before-page`) |
| `readiness` | — | Unready scenes (`--page` = draft frontier). Tentative premise Facts count as unsettled; one informed actor per secret suffices |
| `shape` | `[part_id]` | Outline `Part`s, counts, and `because`/`but`/`then` joins |
| `questions` | `[thread_id]` | Openings, suspense/curiosity, surprises, scene movement |
| `scheme` | `scheme_id` | `Scheme` steps and roles by storyline |
| `wants` | `[target_id]` | `Want`s and scene changes (scene, owner, want, or book) |
| `expectations` | `[target_id]` | Guesses, cues, reveals (`already_revealed_at` flags late cues) |
| `needs` | `[target_id]` | Prerequisites and whether explained by first use |
| `tales` | `[telling_id]` | Framed tellings, or one telling and its contents |
| `voice` | `voice_id` | Lies, mistakes, withholdings, names, likenings (`Voice`/`Char`) |
| `image` | `image_id` | Appearances in page order, real things, unlinked pairs |
| `told` | `target_id` | Everything said about a record, naming delay, recognition |
| `parallels` | `target_id` | Sides, pieces, page order, gaps, spoken lines |
| `trace_back` | `target_id` | What a record rests on (`--max-hops`) |
| `trace_forward` | `target_id` | Dependents and mentions (`--max-hops`) |
| `without` | `target_id` | What falls, shakes, hangs, or touches a `keep` without it |
| `problems` | `[part_id]` | Open `Problem`s, `rationalizes`, shared causes, premises |

## Secrets, beliefs, and POV limits

Hearing isn't believing. End `believes(…)` with `told_by, ^line` for speech, `initial` for prior knowledge (date offstage learning), `inferred, event` for deduction or `observed, event` for discovery, including reading a letter. Put the witness in the scene; no `about` needed. Unless `private`, everyone in the scene hears, even outside `to`. A tale’s `asserts` can show listeners a framed fact before they believe it.

```bash
cat >> world.ikb <<'IKB'
:: f:sleeve [Fact committed] {"text":"Ann's cuff is torn","visibility":"common"}
f:sleeve -about-> c:ann ^detail [committed]
:: c:cook [Char committed] {"name":"The Cook"}
believes(c:cook, f:poison, knows_true, initial) ^knew [committed]
signal(tension, c:ann, 0.8) ^fear [committed] {"t_page":3}
says(c:cook, f:poison, asserts) ^warning [committed] {"event_id":"e:toast","to":["c:ann"],"private":true,"words":"Do not drink."}
believes(c:ann, f:poison, knows_true, told_by, ^warning) ^ann_knows [committed]
reader_knows(f:poison, 12, reliable) ^reader_poison [committed]
IKB
ikb fmt
ikb check
```

- For a visible detail of a person or room, use a `common` Fact `about` them (see `f:sleeve`). Facts, rules (`Constraint`) and Threads default to `local`. Show them through `knows_true`, `suspects` or `uncertain`. Witnessing a setup alone gives no question away. Use `common` for everyone or `secret` for knowledge only. `rigor` governs enforcement.
- **`believes_false`, `misremembers`, `unaware`** never expose their target. For wrong guesses about a secret, write a separate `local` fact in the character's words.
- Write names (`public_name` can replace a name), `public_role`, `public_face`, signs and `Event.summary` for everyone who sees them. Write `skills_and_limits` and `boundaries` as the character knows them. Even your own `description`, `motive`, `wound` and `blind_spots` stay hidden. A `Want` is known to its owner unless `secret` (unacknowledged); others need `common` or `knows_true`. Its story links stay private. POV says `certain`/`disbelieves` and renders `lied_to` as `told_by`.
- Everyone at an Event knows who else is there. For an unseen witness use `delivery(ada, visual_action)` with the `event_id` and `summary`. For sound alone, `delivery(ada, sensory_clue) ^tap {"event_id":"e:below","summary":"One clink."}` gives away neither room nor source.
- Leave permanent `connected_to`, `sightline_to` and `sound_bleeds_to` links undated. They show even at a page cut once both places are known. Mark secret paths `"props":{"public":false}`.
- POV shows your own outgoing ties, positions and possessions you witness, links marked `"props":{"public":true}` and links you know. `relates_to` is one-way (for shared ties like family, mark `public: true`, record both sides, or add a belief). For a cause or proof use `public` or a belief targeting the edge ID. A tale shows its listeners who was where with what, never feelings or causes unless marked the same way. `--place` or `--chars` prioritizes the scene; `--limit` shortens the list.

Use `signal(concept, target, number)` for a measured change, not a belief. Write `-` in place of a missing signal target or an unknown `reader_knows` page.

## Voices, sayings, images, and parallels

- A `Char` speaks aloud. A `Voice` narrates. Record consequential lines, silences (`hides`, omit `words`), comparisons (`likens` + `as`), free indirect style (`colored_by`) or delayed names (`names` + `recognized_at` hides that person in the reader’s event until recognition).
- **`Image` & `evokes`:** nest images with `parent_id`; add `"props":{"real":true}` on `evokes` when the image is literal in-world.
- `Parallel` compares named pieces across sides. Use `in` for nested comparisons. See `ikb skill show schema Parallel`.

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

## Outline, tales, and schemes

- A `promised` Thread opens at `setup_event_id` and closes at `payoff_event_id`. Put both on the Thread. Use `foreshadows` between scenes.
- A `Part` (volume, chapter, scene, beat, section) runs from `from_page` to the next sibling. Children inherit `level`, `voice`, `seen_by`, `distance` and `pace` via `parent_id`. A `then` join in `shape` asks why these scenes follow each other.
- **Tales** use an Event with `teller` and `observers`. Inside, set `frame_id` to that Event. It supplies no page. Date records for `--page`/`--story` (`valid_from_page`/`valid_from_story` or dated evidence). `--inside EVENT_ID` enters the inner clock. Only authors see `true_in_story`.
- **Schemes:** `Scheme` defines ordered `steps` and `roles`; `plays(WHAT, SCHEME, NAME)` assigns events/parts to steps and entities to roles (use `in` per storyline). See `ikb skill show schema Scheme` and `Play`.

```bash
cat > plan.ikb <<'IKB'
:: t:wine [Thread] {"summary":"Who poisoned the wine?","commitment":"promised","setup_event_id":"e:toast","payoff_event_id":"e:duel","target_payoff_page":40}
:: e:duel [Event] {"summary":"Ann accuses Bo","t_page":42,"actors":["c:ann","c:bo"]}
e:duel -depends_on-> f:poison ^duel_rests
:: t:key [Thread committed] {"summary":"The cellar key","needs_plant_before_page":10}
:: w:safe [Want committed] {"owner":"c:cook","for":"c:ann","aim":"keep","text":"Ann alive"}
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
ikb pov c:bo --inside tale --page 11 --detail compact
ikb slice scheme welcome
ikb check
```

## Changing the past & refactoring

Edit records in place. Git keeps drafts. Use `supersedes` for in-story revisions. `ikb check` warns on unchanged direct dependents; `trace_forward` follows indirect effects.

When fixes keep failing or excuses (`rationalizes`) pile up:
1. Record each `Problem` (`text`, `on`, `tried`, `because_of`) and any `rationalizes` edges.
2. Run `ikb slice problems [PART]` to see shared causes and enclosing premises.
3. Run `ikb slice without ID` on a premise or `Part` to see what `falls`, is `shaken`, is `left_hanging`, and which author `"keep":true` records are touched. Counts cover the whole plan.
4. Separate reasons are alternatives. `needs` is reader context, never a cause. Use `+` on `depends_on` or `caused_by` for reasons needed together, `props.ground` to limit reach, `counts_against` to question a claim/edge, and `says(char, ^edge, denies)` for disagreement. Only the author may modify a `keep` record or remove its support.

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

Use `mentions` for absent people. Nest edge properties (`{"props":{"door":"locked"}}`); date edges (`valid_from_page`) for page cuts. Put quotes on Events or Sayings, not interpretations.
