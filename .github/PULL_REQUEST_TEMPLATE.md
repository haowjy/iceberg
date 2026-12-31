<!-- Describe the PR's final state, not how it got there. A reader should learn,
     in this order: what changes for writers/agents, why, what it looks like in
     use, what it costs and risks, and how we know it works.

     Write for a reader who knows nothing about this area. Explain each term in
     a few words the first time it appears, and link what you refer to
     (issues, PRs, code, docs) instead of assuming the reader remembers it. Say
     each thing once, in the section that owns it.

     Keep every ## section. When a section doesn't apply, keep the heading and
     write "None." with the reason. Add ### subheadings freely. -->

## Changelog

<!-- One line per change a writer, agent, or library user will notice, in the
     terms of whoever feels it. Start each line with Added:, Changed:, Fixed: or
     Removed:, at most 300 characters. A refactor, test, documentation or
     tooling change nobody can notice says "None." and why. -->

- Fixed: <what a writer or caller sees now that was broken before>

## Why

<!-- The problem or opportunity and who it hurts or helps, with before-state
     evidence when it exists: failing `ikb` output, a minimal `.ikb`
     reproduction, or timings. Then what must be true after merge, and the
     long-term direction when this PR is one step of it. Link the issues it
     fixes ("Fixes #N"). -->

## Examples

<!-- Walk through each behavior change as a writer or agent meets it, one ###
     block per change, in Changelog order. Each block gives:
     - Setup: main or this branch, minimal `.ikb` / `.md` files (or `.loro`
       store / WASM call).
     - Steps: exact `ikb` commands (or MCP JSON-RPC / WASM calls) and verbatim
       output.
     - Expect: what main does and what this branch does.
     When a change has no CLI/WASM path, give the test command plus the edit
     that makes it fail. -->

### <behavior change>

1. Setup: ...
2. ...
3. Expect: main ... This branch ...

## Benchmarks

<!-- Run matching release-binary benchmarks back to back on one machine,
     alternating before/after (A/B/A/B) on a 20-chapter (~250 records) and/or
     100-chapter (~1,050 records) fixture.
     Include every user-facing path whose speed this PR could change: `ikb check`
     (`--no-base` and `--base HEAD`), `ikb pov`, `ikb find`, `ikb slice`,
     `ikb mermaid`, `ikb verify-spans`, `ikb render`, or WASM bundle size/speed.
     State the machine, workload, commits and method (runs, warm or cold,
     statistic) once above the table, and give a range when runs vary. A path
     that got slower doesn't block the merge, but say below the table why the
     cost is worth it, and the reviewer checks that reason.
     Write "None." with why performance is unaffected when nothing on such a
     path changed. -->

<machine · workload · method>

| Path | Before | After | Change |
|---|---:|---:|---:|
| <path> | <N> ms | <N> ms | <±N%> |

## Design decisions

<!-- The decisions that shaped the change, each aimed at an underlying problem
     rather than its symptom. For each: what was wrong, what this PR decides,
     and what it rules out. Give the reason, not who said it.
     Write "None." when the change involves no design choice. -->

1. **<decision>.** <the problem>. <what this PR decides>. Ruled out: <alternative and why>.

## Changes

<!-- Every part of the PR: each change a reviewer could ask "why is this here?"
     about, including fixes found along the way and anything added during
     review. A change missing from this table should not be in the diff.
     Line counts come from `git diff --numstat origin/main...HEAD`, excluding
     lockfiles and generated fixtures; parts sharing a file are approximate, the
     total is exact. Below the table, explain how a part works only where the
     diff alone would not make it clear: which module now owns which decision,
     what seam is new, what was merged or deleted. -->

| # | Part | Why it's here | Key paths | Source | Tests | Docs |
|---|---|---|---|---|---|---|
| 1 | <part> | <reason> | `<path>` | +N / -N | +N / -N | +N / -N |
| | **Total (N files)** | | | **+N / -N** | **+N / -N** | **+N / -N** |

## Compatibility and risk

<!-- What changes for existing `.ikb` projects, `.loro` stores, WASM/Rust
     callers, and zero-leak boundaries, and where a reviewer's time pays off
     most. Write "None." with the reason for an item that doesn't apply.
     - Breaking or changed for writers / callers: CLI flags, DSL syntax, JSON
       fields, MCP tool schemas, WASM types, or `ABI_VERSION`.
     - Zero-leak / security boundary: how restricted views (`pov`, `reader`,
       `pov-read` MCP) stay invariant to hidden records.
     - Rollback: what reverting this PR leaves behind.
     - Where to look: the two or three riskiest files or behaviors. -->

- Breaking or changed for writers / callers:
- Zero-leak / security boundary:
- Rollback:
- Where to look:

## Verification

<!-- What you ran and what you saw, expected against observed.
     - Live CLI / MCP / WASM: real release-binary or npm runs exercised.
     - Tests: each test added, changed or deleted, with the risk it protects or
       why deleting it is safe.
     - Not exercised: what you didn't run (e.g. Windows/macOS, TLC), and why.
     - Gates: `cargo fmt --manifest-path rust/Cargo.toml --all --check`,
       `cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings`,
       `cargo test --locked --manifest-path rust/Cargo.toml`,
       `cargo test --locked --manifest-path rust/Cargo.toml -p meridian-iceberg-cli --no-default-features`,
       `cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown`,
       `cargo package --locked --manifest-path rust/Cargo.toml -p meridian-iceberg-core -p meridian-iceberg-cli`,
       `(cd rust/iceberg-wasm && npm run build && npm test)`. -->

- Live CLI / MCP / WASM:
- Tests:
- Not exercised:
- Gates:

## Deferred

<!-- Scope this PR leaves out, each with its tracking home (GitHub issue or
     doc note). Temporary code this PR ships names the trigger that removes it.
     Write "None." if nothing is. -->

- [ ] <deferred work>: <tracking home>

## References

<!-- The work item, design or plan this PR delivers (or "Direct maintenance."),
     related PRs and issues and how they relate, the AGENTS.md / README / skill
     docs it updated (or why none needed it), what someone does right after
     merge, and every spawn whose work it carries (or `Spawns: none — direct
     edit by owner.`). -->

- Work item:
- Related:
- Docs updated:
- After merge:

| Spawn | Agent | Model | Role |
|---|---|---|---|
| <id> | <agent> | <model> | <what it did, and what it reviewed or verified> |
