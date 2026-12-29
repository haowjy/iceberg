# Iceberg

Standalone 4-layer multilingual story-graph IR (`v0.6`), Loro CRDT store, Rust/WASM validator,
PyO3 extension, CLI (`ikb` / `iceberg`), bounded formal checks, and FastMCP server.

## Layout

- `rust/iceberg-core/` — pure Rust validator (`meridian-iceberg-core`), transaction gate, and 3-way merge planner.
  Must remain `wasm32-unknown-unknown` clean (no OS filesystem/threading dependencies).
- `rust/iceberg-py/` — PyO3 `abi3-py310` bindings (`meridian-iceberg-py`) exposing `iceberg_core` (built by root
  `pyproject.toml` (`meridian-iceberg`) via `maturin`; do not add a separate `rust/iceberg-py/pyproject.toml`).
- `src/iceberg/` — Python package:
  - `schema.py`, `ids.py`, `ops.py`, `dsl.py` — 4-layer IR models, ID grammar, write ops, DSL.
  - `validator.py` — Python wrapper over `iceberg_core` (`ABI_VERSION` must match Rust).
  - `store.py` — `LoroKBStore` (pinned `loro==1.21.3`) and `MemoryKBStore`.
  - `projections.py`, `projection_types.py`, `slices.py` — author/POV/reader projections and
    bounded slices (zero-leak guarantees).
  - `redaction.py` — what a content-rating ceiling keeps. A new persisted field must be classified
    here (`RATING_RULES`) and in `projections._PUBLIC_FIELDS`, or restricted views drop it.
  - Restricted views never hold a `hot_note` Fact, and nothing they return may vary with hidden records,
    `budget` and `truncated` included. With `include_quotes`, a reader sees only the first span's quote of a
    record that is itself dated by the page: later spans may come from later chapters.
  - `spans.py` — prose ↔ KB links: `verify-spans`, sidecar stamps, `splice`, rename preview, `verify-agency`.
    Doc IDs are root-relative; absolute, `..`, hidden and symlink-escaping paths are refused for reads
    and writes. Anything that cannot be checked fails rather than passing. A stamp never decides a span's status.
    A Thread nags (`open_setups`, `is_open_thread`, `stalled_chapters`) only when its `commitment` is `promised`.
    `needs_plant` and `readiness` read the whole plan: a page or story cutoff would remove what they look for.
    A slice returns at most 15 records, so filter before `_bounded`, never after.
  - `clusters/` — cluster indexing and bounded retrieval tools.
  - `viz_api/` — visualization/export API (including Mermaid & ACH projections).
  - `service.py`, `cli.py`, `mcp_server.py` — service layer, `ikb`/`iceberg` CLI, optional FastMCP
    server (`[mcp]` extra). Reads through a projection share `ScopeArgs`. `dismantle_scaffolding` asks the
    validator what a teardown leaves dangling, so a new checked reference needs no change there.
  - `formal/` — bounded formal verification (`schema.py`, `executor.py` have no solver deps;
    `asp_compiler.py`, `z3_sidecar.py`, `runner.py` require `[formal]` extra). See
    `src/iceberg/formal/.context/CONTEXT.md`.
  - `migrate_v04_to_v05.py` — one-way migration from v0.4.1 SQLite/JSONL stores to v0.5 `.loro`.
- `spec/` — TLA+/TLC formal protocol specification (`LoroKBStore.tla`, `LoroKBStoreBuggy.tla`, `run_tlc.sh`).
- `tests/` — pytest suite and fixtures (`fixtures/familiar_media_pd/`, validator parity fixtures).

## Invariants

- **Zero ML dependencies.** `pyproject.toml` and `uv.lock` must never pull in `torch`,
  `transformers`, `vllm`, `spacy`, `numpy`, `pyarrow`, `scikit-learn`, `pydantic-ai`, etc.
- **Loro pin.** Keep `loro==1.21.3` aligned with downstream consumers (`meridian-flow`,
  `writing-assistant`).
- **Rust/Python ABI parity.** `iceberg.ABI_VERSION` and `iceberg_core.abi_version()` must match;
  schema or rule changes in `rust/iceberg-core` require matching updates in `src/iceberg/` and
  `tests/fixtures/v06_validator_parity_fixtures.json`, which both the Rust and the Python tests read.
- **Diagnostic codes.** Every rule emits a code from `rust/iceberg-core/src/codes.rs`
  (`iceberg_core.diagnostic_codes()` lists them); `store.py` and `service.py` add their own.
- **WASM cleanliness.** `iceberg-core` must compile cleanly for `--target wasm32-unknown-unknown`.
- **Optional extras stay optional.** Importing `iceberg` or running core CLI/store/validator paths
  must not require `clingo`, `z3-solver`, or `fastmcp`.

## Build & Verify

```bash
# Rust + WASM
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown

# TLA+ / TLC protocol model checking
./spec/run_tlc.sh

# Python (dev env with [formal,mcp])
uv sync --group dev
uv run pytest

# Release wheel (bundles iceberg + iceberg_core)
uv run maturin build --release
```

## Roadmap (Planned Additions)

All planned features preserve the zero-ML and WASM-clean invariants above:

- **3-tier foreshadowing & planning ledger (calm author UX, full LLM recall):**
  - Add a commitment tier on `Thread` (`promised | ambient | dropped`, defaulting to `ambient`).
  - Author-facing `open_setups` surfaces only explicitly `promised` setups (with optional `target_payoff_page` / arc and staleness/aging checks) so loose texture never nags the writer.
  - `ambient` details stay quietly indexed with `SourceSpan`s and queryable on demand by agents for retroactive planting and callbacks; `dropped` dismisses pure flavor without payoff.
  - Add plant-quote (`SourceSpan`) auto-recall for payoff planning and a planning-readiness query listing planned beats that still depend on `tentative` facts or missing knowledge channels.
- **Authorial workshop & "cutting-room floor" (shelved/rejected ideas):**
  - Support lightweight `shelved` / `rejected` ideas with an explicit `reason` and tags/links — suppressed from default canon/nag views (so agents stop re-pitching a killed idea in the same spot) while staying queryable on demand during later brainstorming/salvage so a shelved idea can be revived when it fits a later puzzle piece.
- **Drafting-strategy agnosticism (supporting how real novelists actually write):**
  - Never force a single "macro-outline first" workflow; support all major drafting strategies cleanly:
    - *Discovery / cycling (zero-outline-first):* allow prose-first drafting with quiet `ambient` capture and session-edge "hot notes" for the next session's on-ramp.
    - *Non-linear / index-card drafting:* allow drafting scenes out of order (floating/partial `fabula` and `syuzhet` positions) without blocking on unwritten earlier chapters.
    - *Retroactive planting:* first-class `needs_plant_before(page)` queue linking a late-discovered payoff back to earlier chapters, verified once patched.
    - *Temporary scaffolding:* mark structural schemes/placeholder beats as removable scaffolding so dismantling them later does not break committed canon.
    - *Blind reader-mode passes:* pair `--mode reader --page <n>` with `SourceSpan`-grounded evidence to separate what is literally on the page from author-head intention.
- **Richer deterministic IR rules:**
  - Fact mutability scopes (`invariant | evolving | conditional`) to separate accidental invariant retcons from expected state evolution.
  - `characters` vs. `mentions` participation split to avoid false-positive `R5_DEAD_ACTOR_ACTING` on memories or dialogue references.
  - Paid-cost world-exception waiver contracts (declared scope, foreshadowing requirement, and paid cost) beyond bare `exempt=True`.
  - Optional 3rd timeline axis (`staging_pos`) alongside `fabula` / `syuzhet` for framing devices, dreams, and montages.
- **Agent & MCP ergonomics:**
  - Bundled progressive-disclosure `SKILL.md` + `references/errors.md` so agents can drive `iceberg` / `ikb` directly.
  - Focused MCP tool profiles (compact default vs. full surface), hash-bound `speakFor` agency gates, and per-scene content-rating boundary gates (summary-only crossing).
