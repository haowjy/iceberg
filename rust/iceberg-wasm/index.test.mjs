import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import * as iceberg from "meridian-iceberg";

const fixtures = JSON.parse(
  readFileSync(new URL("../../tests/fixtures/v06_validator_parity_fixtures.json", import.meta.url)),
);
const same = (got, expected, name) => assert.deepEqual(got.map(String).sort(), expected.map(String).sort(), name);

test("whole-graph cases match the parity fixtures", () => {
  for (const { name, maps, pack, source_texts, historical_status, expected_rule_ids } of fixtures.cases) {
    const { diagnostics } = iceberg.validate(maps, { pack, source_texts, historical_status });
    same(diagnostics.map((d) => [d.rule_id, d.severity, d.subject_id]), expected_rule_ids, name);
  }
});

test("scene, reader, and character remain distinct", () => {
  const { maps } = fixtures.cases.find(c => c.name === "wants_expectations_and_terms");
  assert.equal(iceberg.runSlice(maps, "wants", "e").notes["^g"].owner, "c");
  assert.equal(iceberg.runSlice(maps, "wants", "e").notes["^g"].for, "g");
  assert.deepEqual(iceberg.runSlice(maps, "wants", "w").order, ["w", "^g", "w2", "^slip"]);
  assert.equal(iceberg.runSlice(maps, "expectations", "f").notes.x.page, 2);
  assert.equal(iceberg.runSlice(maps, "expectations", "c").notes.x2.outcome, "open");
  assert.equal(iceberg.runSlice(maps, "needs", "e").notes["^n"].told_by_then, false);
});

test("only the author follows joins, open questions and true_in_story", () => {
  const base = `
:: c [Char committed] {"name":"Kit"}
:: ask [Event committed] {"summary":"Ask","actors":["c"],"t_page":1,"t_story":1}
:: end [Event committed] {"summary":"Answer","actors":["c"],"t_page":2,"t_story":2}
:: q [Thread committed] {"summary":"Who?","setup_event_id":"ask","payoff_event_id":"end"}
`;
  const parse = text => iceberg.parseDslFiles([["book.ikb", text]]).maps;
  const book = parse(base);
  const withParts = parse(base + `
:: a [Part committed] {"summary":"A","from_page":1}
:: b [Part committed] {"summary":"B","from_page":2}
a -hinders-> b ^bar [committed] {}
:: future [Event committed] {"summary":"Later","teller":"c","t_page":50}
:: future_lie [Event committed] {"summary":"Later lie","frame_id":"future","true_in_story":false,"actors":["c"],"t_page":50}
`);
  assert.deepEqual(iceberg.projectReader(withParts, 5), iceberg.projectReader(book, 5));
  assert.deepEqual(iceberg.projectPov(withParts, "c", { as_of_page: 5 }), iceberg.projectPov(book, "c", { as_of_page: 5 }));

  const withTale = truth => parse(base + `
:: a [Part committed] {"summary":"A","from_page":1}
:: b [Part committed] {"summary":"B","from_page":2}
a -hinders-> b ^bar [committed] {}
:: yarn [Event committed] {"summary":"Account","teller":"c","t_page":1}
:: lie [Event committed] {"summary":"Alibi","frame_id":"yarn"${truth},"actors":["c"],"t_page":2}
`);
  const maps = withTale(',"true_in_story":false');
  const plain = withTale("");
  assert.deepEqual(iceberg.validate(maps, {pack: "fiction"}).diagnostics, []);
  assert.equal(iceberg.runSlice(maps, "shape").notes.b.join.links[0].kind, "but");
  assert.equal(iceberg.runSlice(maps, "questions").notes.q.kind, "suspense");
  assert.equal(iceberg.runSlice(maps, "tales", "yarn").notes.lie.true_in_story, false);
  // Listeners and readers see the telling and framed record without true_in_story.
  const reader = iceberg.projectReader(maps, 5);
  const pov = iceberg.projectPov(maps, "c");
  assert.equal(reader.nodes.lie.frame_id, "yarn");
  assert.equal(pov.nodes.lie.frame_id, "yarn");
  assert.ok(!("true_in_story" in reader.nodes.lie));
  assert.ok(!("true_in_story" in pov.nodes.lie));
  assert.deepEqual(reader, iceberg.projectReader(plain, 5));
  assert.deepEqual(pov, iceberg.projectPov(plain, "c"));
});

test("transactions match the parity fixtures", () => {
  for (const { name, before, after, ctx, expected } of fixtures.transactions) {
    const result = iceberg.validateTransaction(before, after, { context: ctx });
    assert.equal(result.ok, expected.every((e) => e[2] === "warning"), name);
    const got = result.all_diagnostics.map((d) => [d.rule_id, d.code, d.severity, d.subject_id, d.field ?? ""]);
    same(got, expected, name);
  }
});

test("Line-DSL files match the parity fixtures", () => {
  const filled = (maps) => Object.fromEntries(Object.entries(maps).filter(([, m]) => Object.keys(m).length));
  for (const { name, files, maps, locations, passages, allows, errors } of fixtures.dsl) {
    const got = iceberg.parseDslFiles(files);
    assert.deepEqual(filled(got.maps), maps, name);
    const at = Object.fromEntries(Object.entries(got.locations).map(([id, l]) => [id, [l.file, l.line]]));
    assert.deepEqual(at, locations, name);
    if (passages) {
      const p = Object.fromEntries(
        Object.entries(got.passages).map(([id, x]) => [id, [x.file, x.line, x.paragraph, x.quote]]),
      );
      assert.deepEqual(p, passages, name);
    }
    assert.deepEqual(got.allows, allows, name);
    assert.deepEqual(got.errors.map((e) => [e.file, e.line, e.code]), errors, name);
  }
});

test("allowed warnings match the parity fixtures", () => {
  for (const { name, files, active, suppressed } of fixtures.allows) {
    const { maps, allows } = iceberg.parseDslFiles(files);
    const got = iceberg.applyAllows(iceberg.validate(maps).diagnostics, maps, allows);
    assert.deepEqual(got.active.map((d) => [d.code, d.severity, d.subject_id]), active, name);
    const aside = got.suppressed.map((s) => [s.diagnostic.code, s.diagnostic.subject_id, s.allow.line]);
    assert.deepEqual(aside, suppressed, name);
  }
});

test("a merge keeps both sides and reports a conflict", () => {
  const node = (name) => JSON.stringify({ id: "c:a", kind: "Char", name });
  const base = { nodes: { "c:a": node("A") } };
  const added = { nodes: { ...base.nodes, "p:h": '{"id":"p:h","kind":"Place","name":"Hall"}' } };
  const clean = iceberg.planMerge(base, { nodes: { "c:a": node("B") } }, added);
  assert.equal(clean.ok, true);
  assert.deepEqual(Object.keys(clean.merged_maps.nodes).sort(), ["c:a", "p:h"]);
  const clash = iceberg.planMerge(base, { nodes: { "c:a": node("B") } }, { nodes: { "c:a": node("C") } });
  assert.equal(clash.ok, false);
  assert.equal(clash.conflicts[0].record_id, "c:a");
});

const story = iceberg.parseDslFiles([["story.ikb", `
:: c:bo [Char committed] {"name":"Bo","description":"SECRET","spans":[{"doc_id":"story/ch01.md","quote":"Bo waited"}]}
:: p:hall [Place committed] {"name":"Hall"}
:: e:wait [Event committed] {"summary":"Bo waits","t_page":1,"location_id":"p:hall","actors":["c:bo"]}
:: t:who [Thread committed] {"summary":"Who is late?","setup_event_id":"e:wait","commitment":"promised"}
:: f:key [Fact committed] {"text":"SECRET key","visibility":"secret"}
f:key -about-> p:hall ^about [committed] {}
reader_knows(f:key, 5, reliable) ^r [committed] {}
`]]).maps;
const bo = { mode: "pov", pov_char_id: "c:bo" };

test("a view holds only what its audience may see", () => {
  const pov = iceberg.projectPov(story, "c:bo", { as_of_page: 1 });
  assert.deepEqual(Object.keys(pov.nodes), ["c:bo", "e:wait", "p:hall"]);
  assert.ok(!JSON.stringify(pov).includes("SECRET"));
  assert.ok(!("f:key" in iceberg.projectReader(story, 4).nodes));
  assert.equal(iceberg.projectReader(story, 5).nodes["f:key"].text, "SECRET key");
});

test("search and diagrams read one view", () => {
  const found = iceberg.findRecords(story, { mode: "author" }, "SECRET key", { limit: 1 });
  assert.deepEqual(found, { records: [{ canon_status: "committed", id: "f:key", kind: "Fact", label: "SECRET key" }], truncated: true });
  assert.deepEqual(iceberg.findRecords(story, bo, "key").records, []);
  assert.match(iceberg.toMermaid(story, bo, { direction: "TD" }), /^flowchart TD\n[^]*Bo waits/);
  const refusal = (id) => {
    try {
      return iceberg.toMermaid(story, bo, { center_id: id });
    } catch (e) {
      return e.message;
    }
  };
  assert.equal(refusal("f:key"), "NOT_FOUND_OR_HIDDEN");
  assert.equal(refusal("f:missing"), refusal("f:key"));
});

test("a slice and a project page are for the author", () => {
  const setups = iceberg.runSlice(story, "open_setups", undefined, { as_of_page: 3, detail: "names_only" });
  assert.equal(setups.dsl, "t:who [Thread] Who is late?");
  assert.equal(setups.notes["t:who"].stale_pages, 2);
  const page = iceberg.renderProjectMarkdown(story, { "story/ch01.md": "Rain.\n\nBo waited there.\n" });
  assert.ok(page.includes("> Rain.\n>\n> **Bo waited** there.\n>\n> — [story/ch01.md](story/ch01.md)"), page);
  assert.ok(iceberg.renderProjectMarkdown(story).includes("> Bo waited\n"));
});

test("bad input throws an error naming the argument", () => {
  assert.throws(() => iceberg.validate({ nope: {} }), /kb: unknown field `nope`/);
  assert.throws(() => iceberg.validate(undefined), /kb: expected an object/);
  assert.throws(() => iceberg.validate({}, { sourceTexts: {} }), /options: unknown field/);
  assert.throws(() => iceberg.projectPov(story, "c:bo", { page: 1 }), /options: unknown field `page`/);
  assert.throws(() => iceberg.findRecords(story, {}, "x"), /key: missing field `mode`/);
  assert.throws(() => iceberg.findRecords(story, { mode: "reader" }, "x"), /requires as_of_page/);
  assert.throws(() => iceberg.runSlice(story, "nope"), /slice: unknown variant `nope`/);
  assert.throws(() => iceberg.runSlice(story, "relations"), /needs entity_id/);
  assert.ok(iceberg.diagnosticCodes().length > 0);
});

test("skillHelp returns targeted schema and error sections", () => {
  const err = iceberg.skillHelp("errors:epistemic-leak-secret");
  assert.match(err, /^## `R6_EPISTEMIC_LEAK`/);
  assert.ok(!err.includes("## `R1_DANGLING_REF`"));
  assert.equal(err, iceberg.skillHelp("errors:R6_EPISTEMIC_LEAK"));

  const ev = iceberg.skillHelp("schema:Event");
  assert.ok(ev.includes("| `Event` |"));
  assert.ok(!ev.includes("| `Char` |"));

  assert.ok(iceberg.skillHelp("schema").includes("## Relations"));
  assert.ok(iceberg.skillHelp("errors").includes("## `R1_DANGLING_REF`"));
  assert.throws(() => iceberg.skillHelp("errors:not-a-code"), /R6_EPISTEMIC_LEAK/);
  assert.throws(() => iceberg.skillHelp("schema:Bogus"), /Event/);
});

test("hidden records in chapters never leak to pov or reader views and queryPassage finds links", () => {
  const world = `
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
`;
  const ch1Bare = `# One

<!-- ikb
:: e:cup [Event committed] {"summary":"Ann sets down the cup","t_page":1,"t_story":1,"actors":["c:ann"],"spans":[{"doc_id":"story/ch01.md","quote":"Ann set down the cup."}]}
-->
Ann set down the cup.
`;
  const ch1WithSecret = `# One

<!-- ikb
:: f:secret [Fact committed] {"text":"UNSEEN POISON IN CUP","visibility":"secret"}
-->
<!-- ikb
:: e:cup [Event committed] {"summary":"Ann sets down the cup","t_page":1,"t_story":1,"actors":["c:ann"],"spans":[{"doc_id":"story/ch01.md","quote":"Ann <!-- UNSEEN INLINE --\\u003e set down the cup."}]}
-->
<!-- UNSEEN AUTHOR NOTE -->
Ann <!-- UNSEEN INLINE --> set down the cup.
`;
  const ch2 = `# Two

<!-- ikb
:: e:collapse [Event committed] {"summary":"Bo collapses","t_page":2,"t_story":2,"actors":["c:bo"]}
e:collapse -caused_by-> e:cup ^cause [committed] {}
-->
Bo fell to the floor.
`;

  const bare = iceberg.parseDslFiles([["world.ikb", world], ["story/ch01.md", ch1Bare]]);
  const withSecret = iceberg.parseDslFiles([["world.ikb", world], ["story/ch01.md", ch1WithSecret]]);
  assert.equal(bare.errors.length, 0);
  assert.equal(withSecret.errors.length, 0);

  // Strip comments and paragraphs match identically despite hidden secrets and inline comments.
  assert.equal(iceberg.stripComments(ch1WithSecret), iceberg.stripComments(ch1Bare));
  assert.ok(!iceberg.stripComments(ch1WithSecret).includes("UNSEEN"));
  assert.deepEqual(
    iceberg.paragraphs(ch1WithSecret).map((p) => [p.label, p.hash, p.text]),
    iceberg.paragraphs(ch1Bare).map((p) => [p.label, p.hash, p.text]),
  );

  // POV and reader views (with include_quotes) are identical with or without the adjacent secret.
  const povBare = iceberg.projectPov(bare.maps, "c:ann", { as_of_page: 1 });
  const povSecret = iceberg.projectPov(withSecret.maps, "c:ann", { as_of_page: 1 });
  assert.deepEqual(povSecret, povBare);
  assert.ok(!JSON.stringify(povSecret).includes("UNSEEN"));

  const readerBare = iceberg.projectReader(bare.maps, 1, { include_quotes: true });
  const readerSecret = iceberg.projectReader(withSecret.maps, 1, { include_quotes: true });
  assert.deepEqual(readerSecret, readerBare);
  assert.equal(readerSecret.nodes["e:cup"].spans[0].quote, "Ann set down the cup.");
  assert.ok(!JSON.stringify(readerSecret).includes("UNSEEN"));

  // queryPassage finds records on the passage and one-step connections with their file:line.
  const ch1Implicit = `# One

<!-- ikb
:: e:cup [Event committed] {"summary":"Ann sets down the cup","t_page":1,"t_story":1,"actors":["c:ann"]}
-->
Ann set down the cup.
`;
  const report = iceberg.queryPassage(
    [["world.ikb", world], ["story/ch01.md", ch1Implicit], ["story/ch02.md", ch2]],
    "story/ch01.md",
    6,
  );
  assert.deepEqual(report.records.map((r) => r.id), ["e:cup"]);
  const collapse = report.connected.find((c) => c.id === "e:collapse");
  assert.ok(collapse, "connected should include e:collapse");
  assert.deepEqual(collapse.at, { file: "story/ch02.md", line: 7 });
  assert.ok(collapse.via.some((v) => v.includes("caused_by")));

  // Explicit span in same file resolves against reader-visible prose (line 4), never its own JSON (line 2).
  const explicitMd = "<!-- ikb\r\n:: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup fell.\"}]}\r\n-->\r\nCup <!--note--> fell.\r\n";
  const explicitReport = iceberg.queryPassage([["a.md", explicitMd]], "a.md", 4);
  assert.deepEqual(explicitReport.records[0].at, { file: "a.md", line: 4 });
  assert.deepEqual(explicitReport.records[0].defined_at, { file: "a.md", line: 2 });
});

test("voices, sayings, images, and author-only slices work through wasm without leaking", () => {
  const maps = iceberg.parseDslFiles([["story.ikb", `
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: v:nar [Voice committed] {"char_id":"c:ann","name":"Ann's account","person":"first","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
:: o:lamp [Object committed] {"name":"Brass lamp"}
:: f:real [Fact committed] {"text":"Bo broke the lock"}
believes(c:ann, f:real, knows_true) ^b [committed] {"acquisition":"lied_to"}
says(v:nar, f:real, denies) ^lie [committed] {"t_page":1,"words":"Bo never touched the lock."}
says(v:nar, o:lamp, likens) ^lik [committed] {"as":"i:fire","form":"simile","ground":"warmth","t_page":2,"words":"Like a small fire."}
says(v:nar, o:lamp, asserts) ^unlab [committed] {"angle":"unknowing","recognized_at":5,"t_page":1,"words":"A dented tin cylinder."}
reader_knows(o:lamp, 1, reliable) ^r_lamp [committed] {}
`]]).maps;

  assert.equal(iceberg.validate(maps, { pack: "fiction" }).diagnostics.length, 0);

  const v = iceberg.runSlice(maps, "voice", "v:nar");
  assert.equal(v.totals.lies, 1);
  assert.equal(v.notes["^lie"].verdict, "lie");

  const img = iceberg.runSlice(maps, "image", "i:fire");
  assert.equal(img.totals.appearances, 1);
  assert.equal(img.notes["i:fire"].is_real_thing, false);

  const told = iceberg.runSlice(maps, "told", "o:lamp");
  assert.equal(told.totals.unlabelled, 2);
  assert.equal(told.notes["^unlab"].pages_until_recognized, 4);

  const ann = iceberg.projectPov(maps, "c:ann");
  assert.equal(ann.beliefs["^b"].epistemic_state, "certain");
  assert.equal(ann.beliefs["^b"].acquisition, "told_by");
  assert.ok(!JSON.stringify(ann).includes("knows_true"));
  const pov = iceberg.projectPov(maps, "c:bo", { as_of_page: 5 });
  assert.ok(!("v:nar" in pov.nodes));
  assert.ok(!("i:fire" in pov.nodes));
  assert.equal(Object.keys(pov.sayings).length, 0);

  const reader = iceberg.projectReader(maps, 2);
  assert.equal(reader.sayings["^unlab"].speaker, "narrator");
  assert.equal(reader.sayings["^unlab"].target, "o:lamp");
  assert.equal(reader.sayings["^unlab"].angle, null);
  assert.equal(reader.sayings["^unlab"].recognized_at, null);
  // ^lie targets f:real (not visible to reader): reader sees narrator + words, never target or how.
  assert.equal(reader.sayings["^lie"].speaker, "narrator");
  assert.equal(reader.sayings["^lie"].words, "Bo never touched the lock.");
  assert.equal(reader.sayings["^lie"].target, undefined);
  assert.equal(reader.sayings["^lie"].how, undefined);
  assert.ok(!("v:nar" in reader.nodes));
  assert.ok(!("i:fire" in reader.nodes));
});

test("the author's scheme keeps reversed acts out of restricted views", () => {
  const story = `:: c [Char committed] {"name":"Lise"}
:: e [Event committed] {"summary":"Lise refuses","actors":["c"],"t_page":1}
`;
  const more = `:: s [Scheme committed] {"name":"Bargain","steps":[{"name":"answer","by":"hero"}],"roles":["hero"]}
plays(c, s, hero) ^hero [committed] {}
plays(e, s, answer) ^no [committed] {"reversed":true}
`;
  const read = (text) => iceberg.parseDslFiles([["story.ikb", text]]).maps;
  const bare = read(story);
  const maps = read(story + more);
  const { notes } = iceberg.runSlice(maps, "scheme", "s");
  assert.equal(notes.s.storylines[0].steps[0].plays[0].reversed, true);
  assert.deepEqual(iceberg.projectReader(maps, 1), iceberg.projectReader(bare, 1));
  assert.deepEqual(iceberg.projectPov(maps, "c"), iceberg.projectPov(bare, "c"));
});

test("Problem, rationalizes, keep, problems and without work through wasm without leaking", () => {
  const maps = iceberg.parseDslFiles([["story.ikb", `
:: c:ann [Char committed] {"name":"Ann"}
:: part:book [Part committed] {"summary":"Book","from_page":1}
:: part:arc [Part committed] {"summary":"Arc","parent_id":"part:book","from_page":10}
:: f:book_p [Fact committed] {"text":"Book premise","visibility":"common"}
:: f:arc_p [Fact committed] {"text":"Arc premise"}
part:book -depends_on-> f:book_p ^bp [committed] {}
part:arc -depends_on-> f:arc_p ^ap [committed] {}
:: e:scene1 [Event committed] {"summary":"Scene 1","t_page":11,"actors":["c:ann"],"keep":true}
:: e:scene2 [Event committed] {"summary":"Scene 2","t_page":15,"actors":["c:ann"]}
e:scene1 -depends_on-> f:arc_p ^d1 [committed] {}
e:scene2 -depends_on-> f:arc_p ^d2 [committed] {}
:: f:excuse [Fact committed] {"text":"Late excuse","visibility":"common"}
f:excuse -rationalizes-> e:scene2 ^rat [committed] {"valid_from_page":15}
:: prob:1 [Problem committed] {"text":"Stalled","on":["e:scene1"],"tried":["a","b"]}
:: prob:2 [Problem committed] {"text":"Forced","on":["e:scene2"]}
`]]).maps;

  assert.equal(iceberg.validate(maps, { pack: "fiction" }).diagnostics.length, 0);

  const probs = iceberg.runSlice(maps, "problems", "part:arc");
  assert.equal(probs.totals.open_problems, 2);
  assert.equal(probs.totals.workarounds, 1);
  assert.equal(probs.totals.repeated_fixes, 1);
  assert.equal(probs.notes["f:arc_p"].lowest_part, "part:arc");
  assert.equal(probs.notes["f:book_p"].no_problem_leads_to, true);

  const without = iceberg.runSlice(maps, "without", "f:arc_p");
  assert.equal(without.totals.falls, 3); // e:scene1, e:scene2, f:excuse
  assert.equal(without.totals.assertions, 4);
  assert.deepEqual(without.notes["part:arc"].lost.premise, ["f:arc_p"]);
  assert.equal(without.totals.keeps, 1);
  assert.deepEqual(without.order.slice(0, 2), ["f:arc_p", "e:scene1"]);
  assert.equal(without.notes["e:scene1"].status, "falls");
  assert.equal(without.notes["e:scene1"].keep, true);

  // Restricted views leak none of Problem, rationalizes, or keep.
  const pov = iceberg.projectPov(maps, "c:ann", { as_of_page: 20 });
  assert.ok(!("prob:1" in pov.nodes));
  assert.ok(!("^rat" in pov.edges));
  assert.ok(!JSON.stringify(pov).includes("\"keep\""));
  const reader = iceberg.projectReader(maps, 20);
  assert.ok(!("prob:1" in reader.nodes));
  assert.ok(!("^rat" in reader.edges));
  assert.ok(!JSON.stringify(reader).includes("\"keep\""));

  // skillHelp exposes Problem and keep-unauthored.
  assert.ok(iceberg.skillHelp("schema:Problem").includes("| `Problem` |"));
  assert.ok(iceberg.skillHelp("errors:keep-unauthored").includes("keep-unauthored"));
});

test("a parallel and the line that names it change neither restricted view", () => {
  const base = `
:: a [Char committed] {"name":"Ann"}
:: b [Char committed] {"name":"Bo"}
:: e [Event committed] {"summary":"Meeting","actors":["a","b"],"t_page":1,"t_story":1}
`;
  const extra = `
:: par:foils [Parallel committed] {"sides":["a","b"],"through":["e"],"unspoken":true,"valid_from_page":1}
says(a, par:foils, asserts) ^line [committed] {"event_id":"e","words":"We're alike."}
`;
  const bare = iceberg.parseDslFiles([["story.ikb", base]]).maps;
  const full = iceberg.parseDslFiles([["story.ikb", base + extra]]).maps;
  assert.equal(iceberg.runSlice(full, "parallels", "b").notes["par:foils"].said_anyway, true);
  assert.deepEqual(iceberg.runSlice(full, "without", "a").notes.a.counterparts, ["b"]);
  assert.deepEqual(iceberg.projectReader(full, 1), iceberg.projectReader(bare, 1));
  assert.deepEqual(iceberg.projectPov(full, "a"), iceberg.projectPov(bare, "a"));
});

test("joint reasons, nested objections, edge sayings and style rules work through wasm without leaking", () => {
  const parsed = iceberg.parseDslFiles([["reasons.ikb", `
:: c:ann [Char committed] {"name":"Ann"}
:: f:key [Fact committed] {"text":"Key","visibility":"common"}
:: f:hour [Fact committed] {"text":"Hour","visibility":"common"}
:: f:escape [Fact committed] {"text":"Escape","visibility":"common"}
:: f:clock [Fact committed] {"text":"Clock","visibility":"common"}
:: f:fixed [Fact committed] {"text":"Clock was reset","visibility":"common"}
:: v:nar [Voice committed] {"name":"Narrator"}
:: k:style [Constraint committed] {"name":"Quiet","statement":"Never hedge","layer":"style"}
f:escape -depends_on-> f:key + f:hour ^way [committed] {"props":{"ground":"Yard only"},"valid_from_page":1}
f:clock -counts_against-> ^way ^doubt [committed] {"valid_from_page":1}
f:fixed -counts_against-> ^doubt ^rebut [committed] {"valid_from_page":1}
says(c:ann, ^way, denies) ^no [committed] {"t_page":1,"words":"Impossible"}
v:nar -bound_by-> k:style ^rule [committed] {"props":{"ground":"Hedges belong to characters"}}
`]] );
  assert.equal(parsed.errors.length, 0);
  const maps = parsed.maps;
  assert.equal(iceberg.validate(maps, { pack: "fiction" }).diagnostics.length, 0);
  assert.deepEqual(JSON.parse(maps.edges["^way"]).dst, ["f:key", "f:hour"]);

  const traced = iceberg.runSlice(maps, "trace_back", "f:escape");
  assert.ok(traced.order.includes("^way"));
  assert.ok(traced.order.includes("^doubt"));
  assert.ok(traced.order.includes("^rebut"));
  assert.ok(traced.order.includes("^no"));
  assert.ok(traced.dsl.includes("f:escape -depends_on-> f:key + f:hour ^way"));

  const cut = iceberg.runSlice(maps, "without", "f:key");
  assert.equal(cut.notes["f:escape"].status, "falls");
  assert.ok(cut.order.includes("^rebut"));

  const pov = iceberg.projectPov(maps, "c:ann", { as_of_page: 5 });
  for (const id of ["^way", "^doubt", "^rebut", "^rule"]) {
    assert.ok(!(id in pov.edges));
  }
  assert.ok(!("^no" in pov.sayings));
  assert.ok(!("k:style" in pov.nodes));
});

test("inside, recognized_at, and Part.pace work through wasm without leaking", () => {
  const inner = `
:: c:old [Char committed] {"name":"Old Man"}
:: c:cutts [Char committed] {"name":"Cutts"}
:: c:bob [Char committed] {"name":"Bob"}
:: v:old [Voice committed] {"char_id":"c:old","name":"Old Man","person":"first","tense":"past"}
:: part:s [Part committed] {"summary":"Chase","from_page":1,"pace":"scene"}
:: e:tale [Event committed] {"summary":"Old Man speaks","teller":"c:old","t_page":1,"t_story":200}
:: e:run [Event committed] {"frame_id":"e:tale","summary":"Chase","actors":["c:bob","c:cutts"],"t_page":65,"t_story":65}
says(v:old, c:cutts, names) ^mask [committed] {"frame_id":"e:tale","event_id":"e:run","t_page":65,"words":"three men","recognized_at":68}
`;
  const outerNoise = `
:: f:outer [Fact committed] {"text":"UNSEEN outer","visibility":"common"}
:: e:future [Event committed] {"summary":"UNSEEN future","teller":"c:old","t_page":99,"t_story":250}
`;
  const bare = iceberg.parseDslFiles([["story.ikb", inner]]).maps;
  const full = iceberg.parseDslFiles([["story.ikb", inner + outerNoise]]).maps;

  // Part.pace shows up in shape slice.
  assert.equal(iceberg.runSlice(full, "shape").notes["part:s"].pace, "scene");

  // Inside e:tale: POV and Reader see e:run without frame_id or outer noise.
  const povBare = iceberg.projectPov(bare, "c:cutts", { as_of_page: 70, inside: "e:tale" });
  const povFull = iceberg.projectPov(full, "c:cutts", { as_of_page: 70, inside: "e:tale" });
  assert.deepEqual(povFull, povBare);
  assert.ok("e:run" in povFull.nodes);
  assert.equal(povFull.nodes["e:run"].frame_id, null);
  assert.ok(!("f:outer" in povFull.nodes));

  // Reader respects recognized_at both outside and inside the tale.
  const r65 = iceberg.projectReader(full, 65, { inside: "e:tale" });
  assert.deepEqual(r65.nodes["e:run"].actors, ["c:bob"]);
  assert.equal(r65.sayings["^mask"].target, undefined);
  const r68 = iceberg.projectReader(full, 68, { inside: "e:tale" });
  assert.deepEqual(r68.nodes["e:run"].actors, ["c:bob", "c:cutts"]);

  // findRecords, runSlice, and toMermaid accept inside.
  const found = iceberg.findRecords(
    full,
    { mode: "pov", pov_char_id: "c:cutts", as_of_page: 70, inside: "e:tale" },
    "Chase",
  );
  assert.ok(found.records.some((n) => n.id === "e:run"));
  const sliced = iceberg.runSlice(full, "what_knows", "c:cutts", {
    mode: "pov",
    pov_char_id: "c:cutts",
    as_of_page: 70,
    inside: "e:tale",
  });
  assert.ok(sliced.order.includes("e:run"));
  const mm = iceberg.toMermaid(full, { mode: "pov", pov_char_id: "c:cutts", as_of_page: 70, inside: "e:tale" });
  assert.ok(mm.includes("Cutts"));

  // Future tale fails the same way as a missing ID.
  let errFuture, errMissing;
  try { iceberg.projectReader(full, 70, { inside: "e:future" }); } catch (e) { errFuture = e.message; }
  try { iceberg.projectReader(full, 70, { inside: "e:missing" }); } catch (e) { errMissing = e.message; }
  assert.equal(errFuture, errMissing);
});
