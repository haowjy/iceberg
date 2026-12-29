# Formal checks

`schema.py` declares the action language and the `core4_room` pack. `executor.py` (runtime) and
`asp_compiler.py` (solver) each interpret it, so a new expression or effect type needs both
(downstream `writing-assistant` golden trace tests compare them). `runner.verify` is the entry point.

Two question kinds read the records and take no actions: `culprit_uniqueness` (`mystery.deduction`
rules, clingo) and `arithmetic_consistency` (`arith.*` rules, `z3_sidecar.py`). A rule compiles only
with its own family; the answer's caveat names the rules it left out.

- **Core 4 plays by these schemas.** Downstream `writing-assistant` (`character_sim/ledger.py`)
  imports `schema` and `executor`. Changing a `core4.*` action changes gameplay, and neither module
  may import a solver.
- **Rule versions.** Changing what a `core4_room` name means, or a rule's encoding, needs a new
  `RuleTemplate.version`. Every confirmed rule then reads as stale until its author confirms it.
- **Keys** are `Entity.unlocks` in a ledger and `Object -enables-> ^connected_to edge` in the graph.
  An edge that points at the passage disappears with the key in a restricted projection; an object
  ID in the passage's `props` would leak.
- **Start state** comes from the projected snapshot via `project_graph` (mapping `ClusterError` to
  `manifest_error` so invalid frontier pins never leak `head_frontier()`). `ScenarioSpec.initial_fluents`
  holds only what a question assumes instead, and any such assumption makes the answer conditional.
- **Directed passages vs. symmetric doors.** `connected_to` edges are directional (matching
  downstream `character_sim` ledgers), while `door` and `unlocks` fluents are symmetric (`canon_pair`).
- **Boolean fluent default.** An unset boolean fluent evaluates to `"false"` consistently across
  `DomainPack.fluent_value`, `executor.py`, `asp_compiler.py` (`not holds(K,"true",T)`), and
  `_parse_goal`.
- **Pre-solve manifest verification.** `VerificationManifest` is built and checked before invoking
  clingo or Z3; `_verify_manifest_obligations` independently verifies each confirmed template's real
  violation/constraint encoding (not merely the `obligation(id,hash)` declaration).
- **The door exercise check has a second start.** With a correct repair and no key in scope, no
  legal move touches a locked door, so a plain "is some move legal" test would reject every
  correct repair. The runner asks again with the door closed: a working door passes, while a
  speech-only room or a severed passage does not. It also fails when nobody can reach the door
  within the horizon.
- **Closure rules** read `Event.t_story` as the step number, so the story window has to start
  near 0 and fit in the horizon (at most 20).
- **Staleness and a rule's places:** the hash covers the place, its passages and door states. Who
  is standing there is left out, or every move would stale the rule.
- **Exemptions match F1.** `asp_compiler.exemptions` honours what the Rust rule honours: committed,
  and `author_stated` on a contract. Only honoured ones enter the staleness hash, so an agent's
  exemption can neither excuse anyone nor stale the author's rule.
- **clingo is a child process** because it cannot be interrupted while grounding. The memory limit
  is `RLIMIT_DATA`, which is slightly stricter than resident memory. Z3 honors its own time and
  memory limits, so it runs in-process.
- **One tracked conjunction per arithmetic rule.** Tracking a rule's clauses separately lets a core
  mix half of one rule with half of another and blame a rule that is not needed. The records are
  checked alone first, so a conflict among them is never blamed on a rule.
- **What the reader can deduce from.** A clue needs a reliable reader assertion revealed by the
  page asked about. A deduction rule is dropped when its own reader assertion is withheld, late or
  unreliable; one with no reader assertion still counts, since most rules are never told as such.
- **`cluster_ids` are real cluster IDs** (`place:p:vault`). The runner builds the cluster index from
  the projection itself, and any scope smaller than the snapshot makes the answer conditional.
- Whispers enumerate recipient sets. Leave `core4.whisper` out of a check that does not need it.
