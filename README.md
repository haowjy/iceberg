# Iceberg

Iceberg (`v0.5`) is a 4-layer multilingual story-graph intermediate representation (IR) with a
Loro CRDT store, a Rust/WASM validator (`iceberg-core`), PyO3 bindings (`iceberg_core`), a
patch-style CLI (`ikb` / `iceberg`), bounded formal checks (`clingo` / `z3`), and an optional
FastMCP server.

## Consumers

- **`creative-writing-skills`** — installs the CLI (`ikb`) for agent-driven story-bible workflows.
- **`meridian-flow`** — embeds the Rust validator (`rust/iceberg-core`, `wasm32-unknown-unknown`
  compatible) alongside Loro CRDT story stores.
- **`writing-assistant`** — depends on `iceberg` (with `[formal]` / `[mcp]` as needed) for
  benchmarking, RL environments, and domain adapters without carrying ML dependencies in `iceberg`.

## Install

Core package (Python + bundled `iceberg_core` Rust extension, zero ML dependencies):

```bash
uv pip install .
# or as a standalone CLI tool:
uv tool install .
```

Optional extras:

```bash
uv pip install '.[formal]'        # clingo + z3-solver for iceberg.formal
uv pip install '.[mcp]'           # fastmcp for iceberg.mcp_server
uv pip install '.[formal,mcp]'
```

Development environment:

```bash
uv sync --group dev
uv run pytest
```

## CLI Usage

Both `ikb` and `iceberg` invoke `iceberg.cli:main`:

```bash
ikb --help
ikb init --kb story.loro
ikb node c:alice --kind Char --set name=Alice --kb story.loro
ikb node p:hall --kind Place --set name=Hall --kb story.loro
ikb edge c:alice located_at p:hall --id ^loc_a --kb story.loro
ikb check --kb story.loro
ikb pov c:alice --kb story.loro
```

## Platform Notes

- Requires Python `>=3.12` (the bundled `iceberg_core` Rust extension targets `abi3-py310`).
- `LoroKBStore` file locking uses POSIX `fcntl`; bounded `clingo` execution in `iceberg.formal.runner` uses Linux `resource.prlimit`.

## Rust & WASM

The Rust workspace lives under `rust/` (`iceberg-core` + `iceberg-py`):

```bash
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p iceberg-core --target wasm32-unknown-unknown
```

Build a release Python wheel (`abi3-py310`, bundling both `iceberg` and `iceberg_core`):

```bash
uv run maturin build --release
```
