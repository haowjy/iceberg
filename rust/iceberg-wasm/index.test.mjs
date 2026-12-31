import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import * as iceberg from "meridian-iceberg";

const fixtures = JSON.parse(
  readFileSync(new URL("../../tests/fixtures/v06_validator_parity_fixtures.json", import.meta.url)),
);
const same = (got, expected, name) => assert.deepEqual(got.map(String).sort(), expected.map(String).sort(), name);

test("whole-graph cases match Rust and Python", () => {
  for (const { name, maps, pack, source_texts, historical_status, expected_rule_ids } of fixtures.cases) {
    const { diagnostics } = iceberg.validate(maps, { pack, source_texts, historical_status });
    same(diagnostics.map((d) => [d.rule_id, d.severity, d.subject_id]), expected_rule_ids, name);
  }
});

test("transactions match Rust and Python", () => {
  for (const { name, before, after, ctx, expected } of fixtures.transactions) {
    const result = iceberg.validateTransaction(before, after, { context: ctx });
    assert.equal(result.ok, expected.every((e) => e[2] === "warning"), name);
    const got = result.all_diagnostics.map((d) => [d.rule_id, d.code, d.severity, d.subject_id, d.field ?? ""]);
    same(got, expected, name);
  }
});

test("Line-DSL files match Rust and Python", () => {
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

test("allowed warnings match Rust and Python", () => {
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

test("bad input throws an error naming the argument", () => {
  assert.throws(() => iceberg.validate({ nope: {} }), /kb: unknown field `nope`/);
  assert.throws(() => iceberg.validate(undefined), /kb: expected an object/);
  assert.throws(() => iceberg.validate({}, { sourceTexts: {} }), /options: unknown field/);
  assert.ok(iceberg.diagnosticCodes().length > 0);
});
