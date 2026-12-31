# Formal TLA+ Protocol Specification (`LoroKBStore`)

This directory contains the formal TLA+ / TLC protocol specification for Iceberg v0.7's
CRDT store, branching/merge lineage, frontier CAS, and `CommitContext` trust-boundary layer:

- `LoroKBStore.tla` / `LoroKBStore.cfg` — models concurrent peers acquiring `flock`,
  optimistic `expected_frontier` CAS, nested/chained branch creation (`main -> A -> B`)
  and 3-way semantic merges (merge ancestry, key conflicts), binary
  `.loro` import with its author and frontier checks, and `CommitContext` trust-boundary invariants (`max_provenance`,
  `allow_trust_override`, `allow_formal_spec_write`, `allow_anachrony_exemption`).
- `LoroKBStoreNested.tla` / `LoroKBStoreNested.cfg` — the same protocol with one key, one author and
  two record values, which lets TLC reach histories where a nested branch is merged into both its
  parent and `main`, more than once, with reverted edits.
- `LoroKBStoreVisibility.tla` / `LoroKBStoreVisibility.cfg` — the same protocol with one key that is either guarded
  or open, so an agent's attempts to lower a visibility are checked without enlarging the main model.
- `LoroKBStoreBuggy.tla` / `LoroKBStoreBuggy.cfg` — intentional-bug mutation that omits
  the `expected_frontier` CAS check, proving TLC produces a counterexample violating
  `NoSilentClobber`.
- `LoroKBStoreStaleBase.tla` / `LoroKBStoreStaleBase.cfg` — intentional-bug mutation that takes the
  merge base from the ancestor's last merged version even when the source forked before it. It
  must violate `NoDroppedOneSidedEdits`.
- `run_tlc.sh` — runs the three model checks and four mutation checks. Two
  remove the invariant-record guard or the visibility guard in a temporary copy; the independent
  postcondition must still report `TrustBoundaryPreserved` violated.

## Merges

A version is a branch and an ordinal, and `TakenIn` follows forks and merges back from it. The merge
base is the newest version both sides have taken in. When several stand and disagree on a key, the key
has no base and conflicts unless both sides now read the same.

`NoDroppedOneSidedEdits` never looks at the base. It asks which commits and imports wrote each key in
what each side has taken in. If only one side has such writes, its value must survive the merge. Stated
against the chosen base instead, it would hold for any base, including a wrong one.

The model gives every peer every branch's history. The store also refuses a merge when a missing or
outdated branch file could change the base; that refusal is tested, not modeled.

## Trust profiles

`RecFormal` stands for either a `FormalRuleSpec` or a constraint with `locked_hashes`:
both have the same author-only transitions at this level of abstraction. `RecInvariant`
stands for a committed invariant fact even at `prov = 0`. An agent may neither enter nor
leave that profile; an author can do both. A change, downgrade, supersession or deletion
of an invariant is modeled as replacing its protected profile on the affected key.

`RecGuarded` stands for a Fact or Thread less open than the agent wants it (`secret`, or `local`
against `common`). An agent may enter that profile but not leave it for another live record.

Shelved needs no separate profile. Shelving a committed invariant exits the protected
profile, just like making it tentative or rejecting it. For other records, shelf status
does not introduce a distinct trust class: the record's provenance and protected fields
still govern the write. The model checks transitions between representative values, not
individual payload fields or which records the read projections show.

## Running TLC

Requires Java 17+ and `tla2tools.jar` (set `TLA2TOOLS_JAR` or place it at
`~/.local/share/tla/tla2tools.jar`):

```bash
./spec/run_tlc.sh
```
