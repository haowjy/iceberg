# Formal TLA+ Protocol Specification (`LoroKBStore`)

This directory contains the formal TLA+ / TLC protocol specification for Iceberg v0.6's
CRDT store, branching/merge lineage, frontier CAS, and `CommitContext` trust-boundary layer:

- `LoroKBStore.tla` / `LoroKBStore.cfg` — models concurrent peers acquiring `flock`,
  optimistic `expected_frontier` CAS, nested/chained branch creation (`main -> A -> B`)
  and 3-way semantic merges (`merged_from_frontiers` tracking, key conflicts), binary
  `.loro` import gating, and `CommitContext` trust-boundary invariants (`max_provenance`,
  `allow_trust_override`, `allow_formal_spec_write`, `allow_anachrony_exemption`).
- `LoroKBStoreBuggy.tla` / `LoroKBStoreBuggy.cfg` — intentional-bug mutation that omits
  the `expected_frontier` CAS check, proving TLC produces a counterexample violating
  `NoSilentClobber`.
- `run_tlc.sh` — runs the main TLC model check and two negative mutation checks. The
  second removes the invariant-record guard in a temporary copy; the independent
  postcondition must still report `TrustBoundaryPreserved` violated.

## Trust profiles

`RecFormal` stands for either a `FormalRuleSpec` or a constraint with `locked_hashes`:
both have the same author-only transitions at this level of abstraction. `RecInvariant`
stands for a committed invariant fact even at `prov = 0`. An agent may neither enter nor
leave that profile; an author can do both. A change, downgrade, supersession or deletion
of an invariant is modeled as replacing its protected profile on the affected key.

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
