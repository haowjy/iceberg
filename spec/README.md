# Formal TLA+ Protocol Specification (`LoroKBStore`)

This directory contains the formal TLA+ / TLC protocol specification for Iceberg v0.5's
CRDT store, branching/merge lineage, frontier CAS, and `CommitContext` trust-boundary layer:

- `LoroKBStore.tla` / `LoroKBStore.cfg` — models concurrent peers acquiring `flock`,
  optimistic `expected_frontier` CAS, nested/chained branch creation (`main -> A -> B`)
  and 3-way semantic merges (`merged_from_frontiers` tracking, key conflicts), binary
  `.loro` import gating, and `CommitContext` trust-boundary invariants (`max_provenance`,
  `allow_trust_override`, `allow_formal_spec_write`, `allow_anachrony_exemption`).
- `LoroKBStoreBuggy.tla` / `LoroKBStoreBuggy.cfg` — intentional-bug mutation that omits
  the `expected_frontier` CAS check, proving TLC produces a counterexample violating
  `NoSilentClobber`.
- `run_tlc.sh` — runs both the main TLC model check and the negative mutation check.

## Running TLC

Requires Java 17+ and `tla2tools.jar` (set `TLA2TOOLS_JAR` or place it at
`~/.local/share/tla/tla2tools.jar`):

```bash
./spec/run_tlc.sh
```
