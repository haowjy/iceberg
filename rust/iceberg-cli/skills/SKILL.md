---
name: ikb
description: |
  CLI reference for Iceberg (`ikb`): story facts as inline hidden `<!-- ikb` blocks in `.md` chapters and `.ikb` files, data model, commands, POV/secret limits, errors, and common mistakes. Served by `ikb skill show`.
---

# Iceberg CLI Mechanics (`ikb`)

> **Pre-1.0:** Commit or back up your files before upgrading `ikb`; newer versions may read them differently.

Iceberg keeps a story's continuity facts as linked records, one per line, in `.ikb` files and hidden `<!-- ikb ... -->` comments inside `.md` chapters. `ikb check` finds what contradicts what.

- **Nodes** include `Char`, `Place`, `Object`, `Event`, `Fact`, `Thread`, `Want`, `Expectation`, `Group`, `Constraint`, `Part`, `Voice`, `Image`, `Scheme`, `Parallel`, `Problem` (IDs like `c:ann`, `v:nar`, `i:fire`, `f:poison`, `par:foils`, `prob:motive`).
- **Assertions**: edges, deliveries, beliefs, reader knowledge, signals, sayings (`says(...)`), steps and roles (`plays(...)`). Assertion IDs start with `^`.
- **Two clocks**: integer `t_story` (in-world, fabula) and `t_page` (reader order, syuzhet). Leave either out until known (`caused_by` checks order once numbered); use one `t_page` unit for the whole project (e.g. chapter number or `chapter * 100 + scene`).
- **Status**: `committed` is canon; `tentative` and `hypothetical` are ideas (omitted from most views without `--include-tentative`).
- **Record only what connects**: do not annotate every paragraph or line of dialogue. Put records only on beats that something else in the book rests on, contradicts, conceals, promises, or connects to — key events, secrets, disclosures, unique items, hard rules, setups/payoffs, and sayings that matter (see below).

## Start

The project is the nearest folder, from where you are up, with an `iceberg.toml` or `.git` (or name it with `--root DIR`). Every `*.ikb` file, every hidden `<!-- ikb` comment in `.md` chapters, and every visible fenced `ikb` block in `.md` notes is read as one knowledge base.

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

`iceberg.toml` is optional in a git repo. It takes `pack` (`fiction` or `core`) and `exclude` (folders, files or globs to leave out). A subfolder with its own `iceberg.toml` is a separate project.

Every field and relation, and the form of every line: `ikb skill show schema` (or `ikb skill show schema <Kind>` for one kind/section). Add `--json` to any command for structured output.

## Write records inside chapters

Put a chapter's records in hidden `<!-- ikb ... -->` comments (any letter case) above the paragraph they describe:

```markdown
<!-- ikb
:: e:cup [Event committed] {"summary":"Ann sets down the cup","actors":["c:ann"]}
-->
Ann set down the cup.
```

- A hidden record belongs to the first paragraph with text after its comment. An inline comment can point into its own paragraph. A standalone comment separates paragraphs even without blank lines. Stacked comments can share a paragraph, and a record at the end can have no paragraph. Explicit `spans` take precedence.
- **Hidden from readers**: any other HTML comment is ignored, and literal code (fenced or indented code blocks, inline code spans) is never treated as a record or stripped. Run `ikb prose CHAPTER.md` to print a Markdown file without comments for blind readers or publishing.
- **Escaping `-->`**: a literal `-->` inside a hidden record closes the HTML comment early. Write `--\u003e` inside JSON strings instead.
- **Manuscripts are never rewritten**: Iceberg never writes to a `.md` chapter. `ikb fmt` formats `.ikb` files only.

## Look before you write

```bash
ikb find "poison wine"                       # search; reuse returned IDs
ikb find toast --kind Event                  # only one kind of node
ikb recall e:toast                           # one record of any status, with quotes
ikb slice relations c:ann                    # linked records
ikb slice trace_forward f:poison             # what rests on it, before changing it
ikb pov c:ann --page 3 --detail compact      # Ann's view at end of page 3
ikb pov c:ann --page 3 --format md           # the same as a Markdown brief, for a prompt
ikb find wine --mode reader --page 3         # reader view at page 3
ikb recall e:toast --mode reader --page 3 --include-quotes
ikb mermaid --center p:hall --hops 1         # a diagram of what surrounds the hall
ikb render --out notes.md                    # everything as a page for the author, secrets included
```

A reader using `--include-quotes` can see an eligible record's first explicit quote. Only the author can see paragraph text taken from a live file.

`--detail compact` drops spans/bookkeeping. `names_only` is shorter. Slices and `passage` cap at 15 records and note truncation. While any line cannot be read, these commands refuse to answer: run `ikb check` and fix it first.

## Secrets and disclosures

Edit the files: one record per line, one line per ID, anywhere in the project. Change a record by editing its line. Then run `ikb fmt` and `ikb check`.

Secrets learned from speech take two steps — a `Saying` with its words that the listener can hear, then the belief citing it (`delivery_id`). Use `delivery(..., initial_fact)` for secrets known from the start, or `visual_action`/`sensory_clue` for non-speech perception:

```bash
cat >> world.ikb <<'IKB'
:: c:cook [Char committed] {"name":"The Cook"}
says(c:cook, f:poison, asserts) ^warning [committed] {"event_id":"e:toast","to":["c:ann"],"private":true,"words":"Do not drink."}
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
| `secret` | Holders of `knows_true` only. For a secret fact, record an `initial_fact` delivery, a hearable `Saying` with its words, or direct observation (below). |

- `believes_false`, `misremembers` and `unaware` never show a character the record. When someone suspects or has a secret wrong, write what they think as its own `local` fact and point the belief there; aiming it at the secret warns `belief-on-hidden-secret`.
- Others see a character's `name`, `aliases` and `public_role`, never `social_role`, `boundaries` or `skills_and_limits`. If `name` gives something away ("Amber (clone)"), set `public_name`: views then show it instead and drop the aliases.
- In a character's view, beliefs use `certain` and `disbelieves`, and `lied_to` appears as `told_by`. A character's view shows speech (`Saying` by a `Char`) they could hear and their own; if the target is hidden there, or the line `hides` it, it shows only speaker and words, with neither `target` nor `how`. It never shows that it was a lie or an evasion, `angle`, `ground`, `colored_by`, or any `Voice`'s narration. `Voice`, `Image` and `evokes` are author only. A reader's view shows a Saying's words once its page has come (omitting `target` and `how` when the target is hidden). A `Saying` does not by itself add to what the reader knows or what a listener believes.
- `ikb pov` takes a `Char` ID (not `Group`). Pass `--page N` so later chapters don't leak, or `--story N` for what they knew at that in-world time (use it for a flashback).
- With `--page` or `--story`, a record waits for its latest date and that of the event, delivery or saying it cites. Put `valid_from_page` and `valid_from_story` on edges and beliefs, or cite a dated `event_id`, `source_event` or `delivery_id`. A dated belief can show its holder an undated fact or thread under the rules above. A dated `reader_knows` can show one to the reader, even if it is secret. Otherwise only `common` facts, rules and named people, places, things and groups may stay undated.
- Silent secret acts can use `"acquisition":"observed"` with `source_event` when the character is in the same-frame event's `actors`, `participants`, or `observers`, the secret fact has an `about` edge to that event, and the belief does not predate the event.

## Voices, sayings and images

A `Saying` by a **`Char`** is speech, heard by those who can hear it. A `Saying` by a **`Voice`** is narration, and nobody in the story hears it. Record a `Voice` for a narrator or when you want to record how a character tells (`traits`, `person`, `tense`, `knows`, `to`); `slice voice c:ann` covers both her speech and her `Voice`s' narration, while `slice voice v:ann` covers only that telling. Use `evokes` for mood, and add `"props":{"real":true}` when the image also appears as a real thing in the story.

The voice slice compares each line with the latest committed factual belief then in force in that frame. A tie between conflicting beliefs, an uncertain memory or missing timing can leave the verdict unknown. A mistake needs settled evidence against the speaker's belief. The image and told slices also count comparisons where the requested node is the image. Check `truncated` and `totals` when the answer reaches the limit.

**When to record a `Saying`:**
- Something rests on it (a secret learned from speech, a promise, a witness account of an event).
- It is a lie, an honest mistake, or keeps something back (`hides`). Give an evasion its `words`, and the listener hears those and nothing else; leave them out when the subject is passed over in silence.
- It names or addresses someone or something in a way that shifts or is delayed (`names`, or `angle` / `recognized_at` for making a thing strange).
- It likens a thing to an `Image` (or another record) that returns elsewhere (`likens`), or borrows another voice (`colored_by`, free indirect style).

**When NOT to record a `Saying`:**
- Ordinary banter, pleasantries, or transitional dialogue that nothing rests on or contradicts.
- One-off dead metaphors or worn-out similes ("ran like the wind") that do not recur or link two things.

```bash
cat >> world.ikb <<'IKB'
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
says(v:nar, f:poison, hides) ^nar_hides [committed] {"t_page":3}
says(v:nar, c:bo, likens) ^bo_fire [committed] {"t_page":3,"as":"i:fire","form":"simile","ground":"warmth masking danger","words":"Bo smiled like a banked fire."}
IKB
ikb slice voice v:nar
ikb slice image i:fire
ikb slice told c:bo
```

## Parallels and foils

Use `Image` and `likens` when the link is a shared image. Use a `Scheme` and `plays` to name steps or roles that recur across storylines. Use `Parallel` for a direct comparison of specific records, such as two foils or a last scene that answers the first.

```bash
cat >> world.ikb <<'IKB'
:: par:foils [Parallel committed] {"sides":["c:ann","c:cook"],"measure":"c:bo","through":["e:toast"]}
:: par:secret [Parallel committed] {"in":"par:foils","sides":{"c:ann":"^ann_knows","c:cook":"^warning"},"match":"changed","ground":"One learns what the other tells","unspoken":true}
IKB
ikb slice parallels c:ann
```

List two or more records of any kind in `sides` on the main `Parallel`. Give the IDs of the events, facts or other records that join them in the story in `through`, and the person or thing they are measured against in `measure`. Leave either out when it has no part here.

For each correspondence inside a `Parallel`, write another `Parallel` with `in` pointing to it and map each present side ID to its piece in `sides`. Simply omit any side that has no answer, as in `:: par:alone [Parallel committed] {"in":"par:foils","sides":{"c:cook":"^warning"}}`. A single piece may belong to more than one side (`{"c:ann":"e:toast","c:cook":"e:toast"}`), the same piece may appear in several comparisons, and a correspondence with two or more distinct pieces may itself enclose deeper ones via `in`. Use `match` for `same`, `opposite` or `changed` and `ground` for the detail. To keep the echo implicit, mark it `unspoken`. If a character spells it out, target the `Parallel` with a Saying, as in `says(c:bo, par:secret, asserts)`.

Ask `ikb slice parallels ID` about any side, piece, `measure`, `through` record, or the `Parallel` itself. `page_order` lists the correspondence IDs on each side. `order_matches` asks whether one order fits all the dated correspondences. A tie, missing date or too little to compare can leave it unknown. `unmatched` names pieces that stand alone. Each row with a gap names the sides it skips in `missing_on`. `spoken` lists the character lines naming the comparison, excluding narration and evasions. `said_anyway` answers the question on an `unspoken` comparison. All of this stays in the author's view.

Use `ikb slice without ID` before a cut. It lists the direct `counterparts` to reread. A git edit to a piece or its paragraph brings up its untouched counterparts once in `ikb check`. The comparison carries no further change.

## Chapter loop: write, edit, check, fix, ask what connects

Write hidden `<!-- ikb` blocks only on paragraphs that matter to later scenes. After editing prose in a git repo, `ikb check` notes every changed or removed paragraph whose records did not change — and lists every passage elsewhere in the book whose records rest on them. Ask `ikb passage FILE.md[:LINE]` to see what sits on a passage and what connects one step away. It includes hypothetical records and marks their status. A quote spanning paragraphs attaches to each. Missing and ambiguous quotes have no live location.

```bash
mkdir -p story
cat > story/ch01.md <<'MD'
# One

<!-- ikb
:: e:flinch [Event committed] {"summary":"The cook flinches at the toast","t_page":3,"t_story":3,"location_id":"p:hall","observers":["c:ann"]}
:: t:cook [Thread committed] {"summary":"Why did the cook flinch?","setup_event_id":"e:flinch"}
-->
Ann saw the cook flinch as Bo raised the cup.

Rain tapped the tall windows.
MD
cat > story/ch02.md <<'MD'
# Two

<!-- ikb
:: e:confront [Event committed] {"summary":"Ann questions the cook","t_page":8,"t_story":4,"location_id":"p:cellar","actors":["c:ann"]}
e:confront -caused_by-> e:flinch ^because_flinch [committed] {}
-->
Down in the cellar, Ann asked why he had flinched.
MD
ikb fmt                                      # formats .ikb files only; never touches .md chapters
ikb passage story/ch01.md:7                  # records on that paragraph + one step away with file:line
ikb prose story/ch01.md                      # reader-clean Markdown with all comments stripped
git init -q && git config user.email test@example.com && git config user.name Test
git add . && git commit -qm "Chapters 1 and 2"
sed -i.bak 's/Ann saw the cook flinch/Ann saw the steward flinch/' story/ch01.md && rm story/ch01.md.bak
ikb check                                    # notes the changed paragraph, unchanged records, and story/ch02.md:7 resting on them
sed -i.bak 's/The cook flinches at the toast/The steward flinches at the toast/' story/ch01.md && rm story/ch01.md.bak
ikb check                                    # edit note clears once the record is updated
```

## Check

`ikb check` prints `file:line: severity [code]: problem — what to do`. Look a code up with `ikb skill show errors <code|rule>` (or `ikb skill show errors` for all rules).

In a git repo it also compares your edit with the last commit (`--base REF` for another, `--no-base` to skip), which adds:
- **Span quote checks**: an explicit `spans` quote that is gone (`span-quote-missing`) or matches more than once (`span-quote-ambiguous`) warns at the record's line and can be suppressed with `@allow`. Quotes match whole words outside comments and `ikb` fences. Any run of whitespace equals any other, and emphasis marks and link targets do not count. Chinese and Japanese quotes can start and end within unspaced prose.
- **Edit notes**: when a paragraph changed and the records on it did not, `ikb check` notes those records and the passages elsewhere whose records rest on them. These are notes, not errors.
- **Ripple**: `stale-belief` and `stale-dependent` name records that rest on a record you changed. They go quiet once you commit, so settle them first.
- **Trust**: an agent may not open a `secret`, remove or downgrade what the author or the text stated, or claim `author_stated`. The author checks their own edits with `--as author`; never use it for yours.

| Exit | Meaning |
|---|---|
| 0 | No errors (warnings and edit notes may remain) |
| 1 | Bad usage, unknown ID, or file problem (`valid options` lists allowed values) |
| 2 | An error in the story, a line that cannot be read, or a failed check |

Triage every error against accepted prose:
1. **Record incomplete/wrong, prose supports the fix** — fix the line.
2. **Prose doesn't support it (or contradicts canon)** — report exact lines to the author; never invent a delivery.
3. **Intentional retcon, waiver, or rule change** — ask the author first.

Never bypass a rule by distorting truth: don't lower `visibility`, soften `Constraint.rigor`, claim `author_stated`/`text_explicit` for inferences, or pass `--as author`.

**Suppressing a warning.** `ikb warnings` prints an `@allow(...)` line under each warning. Give it a real `reason` and put it in any `.ikb` file or hidden `<!-- ikb` block. It lapses when a record it names changes. Errors cannot be suppressed. `ikb warnings --suppressed` lists what was suppressed and why.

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

## Wants and the reader

A Thread asks a question the reader waits on. A Want belongs to a character or group and can stay private for the entire book. An Expectation records what the reader believes about a truth, person or question. These three slices read the author's whole plan.

```bash
cat >> plan.ikb <<'IKB'
:: w:safe [Want committed] {"owner":"c:cook","for":"c:ann","aim":"keep","text":"Ann alive","visibility":"secret"}
e:toast -hinders-> w:safe ^danger [committed] {}
^warning -caused_by-> w:safe ^motive [committed] {}
:: x:wine [Expectation committed] {"target":"f:poison","text":"The wine is safe","outcome":"overturned","because_of":["e:toast"]}
reader_knows(f:custom, 5, reliable) ^custom [committed] {"exposure":"buried"}
f:custom -foreshadows-> f:poison ^hint [committed] {}
e:toast -needs-> f:custom ^order [committed] {}
IKB
ikb slice wants e:toast
ikb slice wants w:safe
ikb slice without w:safe
ikb slice expectations f:poison
ikb slice needs e:toast
```

- Ask `wants` about a scene, character, group, want or the whole book. Use `for` when a want is for someone else, `visibility: "secret"` when hidden from others, and `believes(owner, want, unaware)` when the character cannot see it in themselves. Use `from` on a new Want when an older want turns into it, `opposes` once for a conflict, and `advances`, `hinders`, `grants`, `costs` or `ends` for what a scene does to it. If the want motivates the scene, record that separately with `caused_by`. `wants` also lists beliefs about those wants and sayings that assert, deny or hide them (judging an owner's denial a lie unless a belief says otherwise).
- Point `Expectation.target` at any node (including a `Want` or `Char`). Omit `text` only when `target` is a Fact, Event or Want the reader expects as stated. Set `outcome` to `confirmed` or `overturned`, or omit it when the book never settles it (a Fact, Event or Want with no `text` confirms when revealed). Give `because_of` the cues behind the guess. A hint points to the target or expectation with `foreshadows`, and an explicit turn can point to an expectation with `payoff_for`. The first reliable disclosure of a Fact or Want, a Thread's `payoff_event_id`, or the page of an Event marks the turn; give the reveal `valid_from_story` in an out-of-order story so `knows_true` beliefs are filtered in story time rather than page order.
- A passage (Event, Part or Saying) `needs` a name, term, rule or event the reader is assumed to know there; earlier `Event.mentions` and non-hiding `Saying`s also count toward `first_use`. Put `reader_knows` on the explanation (an Event counts on its own page). Ask `needs` about a passage, a term or the whole book. It reports the first dated use and whether a reliable explanation was recorded by that page, including that page. Withheld material does not count.

## Outline

A `Part` is a stretch of the telling: a book, a chapter, a beat, a section of a paper. Nest them with `parent_id` to any depth. A Part starts at `from_page` and runs until the next one starts, so every event, reveal and question dated in between is in it; nothing is listed twice. Number pages finely enough to tell its scenes apart (`chapter * 100 + beat`).

```bash
cat > outline.ikb <<'IKB'
:: part:feast [Part committed] {"summary":"The feast","level":"chapter","from_page":1,"before":"Ann trusts Bo","change":"she is warned","after":"she watches him"}
:: part:arrival [Part committed] {"summary":"Ann arrives","level":"scene","parent_id":"part:feast","from_page":1}
:: part:warning [Part committed] {"summary":"The toast and the warning","level":"scene","parent_id":"part:feast","from_page":3}
IKB
ikb slice shape                              # the top of the outline
ikb slice shape part:feast                   # it and the Parts right inside it
ikb slice questions                          # questions in page order and unexpected disclosures
ikb slice questions t:cook                   # follow one through the scenes
ikb slice without part:warning               # what falls, is shaken, or is left hanging without it
```

`shape` counts turning points, `news` (facts, links and hidden objects the reader is first told of there), and questions opened, moved and closed.

A Part’s `join` checks the preceding sibling first, and when no direct cause connects them, looks back to earlier Parts (noting `from` when the cause sits further back). A cause (`caused_by` or `enables`) gives `because`. Put `reader_knows` on the causal edge, or show the cause itself on a later page as a flashback, and you’ll see `why later` with the page. A `hinders` edge in either direction, or a scene that `costs` someone the want the previous scene `grants`, gives `but`. Both links can hold. **`then` is no fault.** It can mean nobody recorded a cause. Look under `shared` for people present, places, questions still open, wants affected and images evoked.

`questions` compares story time at a Thread’s setup and answer. A later answer gives suspense, an earlier one curiosity. With missing or equal times it leaves the kind out. Give a Thread a `payoff_event_id` or use `closed_by` with a Fact and date the reader’s discovery with `reader_knows`. A past Event shown now, or the first reliable disclosure of a dated old Fact, gives surprise when no question asked for it. The clock comes from earlier pages. For one Thread the innermost Parts show where it opens, moves (an Event or Part linked to the Thread), is left alone or gets an answer.

- **A low count is a question for the author, never a fault.** A quiet stretch may be the point, and voice, comedy and dread are not counted.
- **`used_elsewhere` counts what outside a Part depends on it** (`falls + shaken + left_hanging` from `without`). Link counts only know what was written down: check for an unrecorded link before you call a scene loose, and remember that mood, character and rest are not links.
- **`nothing_recorded` means the outline stops there,** not that the stretch is empty. `unplaced` means its pages are missing or clash with another Part's, so nothing was counted.
- **Read two levels together.** A chapter can be full of turning points and still come out where it went in: compare its own `before` and `after`.
- Splitting one turn into three events makes a Part look denser. One event is one change that something later could rest on; mark the rest `"role":"texture"`.

## A tale inside a tale

```bash
cat > tale.ikb <<'IKB'
:: tale [Event committed] {"summary":"Bo gives his account","teller":"c:bo","observers":["c:ann"],"t_page":8,"t_story":8}
:: walk [Event committed] {"summary":"Bo walks home","frame_id":"tale","t_page":9,"t_story":2,"true_in_story":false}
believes(c:ann, walk, knows_true) ^taken [committed] {"acquisition":"lied_to","source_event":"tale"}
IKB
ikb slice tales
ikb slice tales tale
```

The telling is an Event (`teller` is a `Char` or `Voice`, and `observers` hear it; leave `teller` off for a silent dream or memory, putting the dreamer in `actors`). Put `frame_id` on each record inside it, including location claims and facts. Keep using the same ID when the tale resumes on another page. A telling with its own `frame_id` sits inside another. Listeners and readers who witness the telling still see it and its non-secret framed records (kept separate under `## Inside tales`, with `frame_id` intact), while `true_in_story` and `Voice` IDs stay hidden for the author alone.

On any framed record (`Event`, `Fact`, `Edge`), `true_in_story` says whether it also holds in the surrounding story. Leave it out for a fairy tale. This judgment never moves the record between worlds, and an outer Event can `refutes` a framed Event when a tale bends what really happened. Use `believes` with the telling as `source_event` (or citing a `Saying` via `delivery_id`) for what a listener learns, takes on trust or reads into it (`modality` of `lens` and a `value` in their words). A consequence can point to that belief or telling with `caused_by` (shown directly in `ikb slice tales` and followed further with `ikb slice trace_forward tale`).

## Schemes

Use a Scheme when a question depends on the work an act does in the plot, whoever does it. Does the second courtship skip the part where they make up? Does every victory come from the same trick? You can also lay out the sections you expect in an article. These labels are a reading. Two careful readers may disagree about whether a gift is really a test.

```bash
cat > hospitality.ikb <<'IKB'
:: welcome [Scheme committed] {"name":"Hospitality","steps":[{"name":"arrival"},{"name":"toast","by":"host"},{"name":"farewell","optional":true}],"roles":["host"]}
plays(part:arrival, welcome, arrival) ^arrives [committed] {}
plays(e:toast, welcome, toast) ^drink [committed] {}
plays(c:ann, welcome, host) ^hosts [committed] {}
IKB
ikb slice scheme welcome
```

- Give each step a name and, if useful, a line of `means`. Use another `plays` line for a second role or a step the same event also plays. Mark an unspoken act `"implied":true`. Mark an opposite act such as refusing a gift `"reversed":true`. An omitted gift has no playing at all.
- When the same Scheme runs twice, put `"in":"t:courtship"` or another Thread or Part ID on **each** assignment. Storylines may overlap. Omitted `in` makes a storyline of its own.
- The slice returns the Scheme with notes for each storyline. It uses Event pages and Part page spans, or set `"clock":"story"` for Event story times. Equal dates and overlapping spans fit either order. Undated steps still count. Set `"clock":"none"` to skip order entirely. `shape` lists the steps of each Part and its directly contained Events, with `before` counting uses that finished on earlier pages in that storyline.
- Iceberg chooses one occurrence per dated step to keep as many steps in order as possible. It flags a tie only if another set of steps fits equally well. For `by` it checks whether any Event actor holds the role (or belongs to a Group that does) at the time, using `valid_from_page` or `valid_from_story` inclusively and `valid_until_page` or `valid_until_story` exclusively. A Part has no cast of its own. A missing assignment, a role held by something that cannot be an Event actor (an Object, Fact, or a Group with no listed members), or a date too vague to settle who holds the role leaves the comparison open.
- `slice without` lists `lost_steps` when a cut leaves a step with no player. This observation adds nothing to the counts of records lost.
- A gap, a repeat or a surprise in the casting can be deliberate. None changes `check`. Only the author sees Schemes and their playings.

## Changing the past

Trace dependents, edit, and read the ripple before you commit. Try a what-if on a git branch.

```bash
git add . && git commit -qm "Outline and plan"
ikb slice trace_forward f:custom
sed -i.bak 's/The host always drinks first/The guest always drinks first/' world.ikb && rm world.ikb.bak
ikb check --format md                        # a Markdown brief of what to reread
```

To keep the old version on record, add a new line with a new ID and `"supersedes":"OLD_ID"`, and point dependents at the new ID.

## When to stop patching

After two failed fixes, or when excuses pile up around a beat, check how far the problem goes.

1. Record each `Problem` with `text`, where it shows (`on`), failed fixes (`tried`) and any suspected cause (`because_of`). An excuse `rationalizes` the beat it defends.
2. Run `ikb slice problems [PART]`. It traces open complaints from their suspected causes, falling back to where they show. In `order`, shared causes come first after the requested Part, most complaints first, then the lowest common Part. Cycles count once. Check which enclosing premises the complaints actually reach.
3. Write the premise in one sentence if it is missing, as a `Fact` the `Part` `depends_on`. Ask whether it is worth keeping. Run `ikb slice without ID` on it or the Part.
4. Bring the author two or three different premises with the losses and affected keeps for each. Once they pick, draft on a branch from that premise and the keeps. Bring back only what fits. Run `problems` again to see whether the trouble moved.

**Zero falls does not mean safe to cut.** Read `lost` and `remaining`. A required input or last reason lost makes a record fall. Another reason leaves it shaken. Losing a setup, payoff, sole reveal, Part premise, cast member or place leaves a loose end. Losing all of several distinct ends makes a record fall. Only falls propagate. Counts miss unwritten links, mood and voice.

If two clues work only together, write one line like `escape -depends_on-> key + hour ^way [committed] {"props":{"ground":"Only through the yard."}}` (joint causes work on `caused_by` too). A separate line gives an independent reason. Use `counts_against` to question a claim, a step, or another objection, and `says(jo, ^way, denies)` to record who disagrees. The author’s traces, `without` and `problems` show these lines beside the answer. Only support carries a loss. See `ikb skill show schema line-dsl` for a worked example.

A Part takes its nested Parts and records dated on its pages. An `unplaced` Part still has children and links. Counts describe what changes **outside** the cut. `assertions` counts fallen assertions without a keep. `keeps` includes records inside the cut too. They come first after the target. Only the author can change a `"keep":true` record, even its cast or page. Ask before removing its support.

```bash
cat >> outline.ikb <<'IKB'
:: f:feast_premise [Fact committed] {"text":"Bo expects the custom to shield him at the toast"}
part:feast -depends_on-> f:feast_premise ^feast_on [committed] {}
e:toast -depends_on-> f:feast_premise ^toast_on [committed] {}
:: prob:toast_risk [Problem committed] {"text":"Bo takes an unnecessary risk in public","on":["e:toast"],"tried":["added a distraction","made the hall dimmer"]}
IKB
ikb slice problems part:feast                # where open problems meet and which premises they reach
ikb slice without f:feast_premise            # what falls, is shaken, is left hanging, and which keeps are touched
```

## Common mistakes

| Instead of | Do |
|---|---|
| Recording every paragraph of a chapter | Record only beats something else rests on or connects to |
| Recording every line of dialogue as a `Saying` | Record a `Saying` only when something rests on it, or it is a lie, mistake, withholding, shifting/delayed name, or returning image |
| Writing literal `-->` inside a JSON string in `<!-- ikb` | Write `--\u003e` so it does not close the HTML comment early |
| A second line for an ID, to add a field | Edit the first line |
| `{"door":"locked"}` as an edge's JSON | `{"props":{"door":"locked"}}` |
| Putting someone only talked about in `actors` | `mentions` |
| `suspects` on the secret itself | `suspects` on a separate `local` fact in the character's words |
| An undated edge you expect in `ikb pov --page N` | `valid_from_page` on it |
| `origin_event_id` for how they found out | `source_event` is what they witnessed; `origin_event_id` is background only |
