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
  for (const { name, files, maps, locations, stamps, allows, errors } of fixtures.dsl) {
    const got = iceberg.parseDslFiles(files);
    assert.deepEqual(filled(got.maps), maps, name);
    const at = Object.fromEntries(Object.entries(got.locations).map(([id, l]) => [id, [l.file, l.line]]));
    assert.deepEqual(at, locations, name);
    assert.deepEqual([got.stamps, got.allows], [stamps, allows], name);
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
:: c:bo [Char committed] {"name":"Bo","social_role":"SECRET","spans":[{"doc_id":"story/ch01.md","quote":"Bo waited"}]}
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
  assert.deepEqual(Object.keys(pov.nodes), ["c:bo", "e:wait", "p:hall", "t:who"]);
  assert.ok(!JSON.stringify(pov).includes("SECRET"));
  assert.ok(!("f:key" in iceberg.projectReader(story, 4).nodes));
  assert.equal(iceberg.projectReader(story, 5).nodes["f:key"].text, "SECRET key");
});

test("search and diagrams read one view", () => {
  const found = iceberg.findRecords(story, { mode: "author" }, "key hall", { limit: 1 });
  assert.deepEqual(found, { nodes: [{ node_id: "f:key", kind: "Fact", label: "SECRET key" }], truncated: true });
  assert.deepEqual(iceberg.findRecords(story, bo, "key").nodes, []);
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
