# Iceberg

Standalone 4-layer multilingual story-graph IR (`v0.5`), Loro CRDT store, Rust/WASM validator,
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
  - `clusters/` — cluster indexing and bounded retrieval tools.
  - `viz_api/` — visualization/export API (including Mermaid & ACH projections).
  - `service.py`, `cli.py`, `mcp_server.py` — service layer, `ikb`/`iceberg` CLI, optional FastMCP
    server (`[mcp]` extra).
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
  `tests/fixtures/v05_validator_parity_fixtures.json`.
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
