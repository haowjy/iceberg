# Meridian Iceberg (`meridian-iceberg`)

Iceberg (`v0.5`) is a 4-layer multilingual story-graph intermediate representation (IR) with a
Loro CRDT store, a Rust/WASM validator (`meridian-iceberg-core`), PyO3 bindings (`iceberg_core`),
a patch-style CLI (`ikb` / `iceberg`), bounded formal checks (`clingo` / `z3`), an optional
FastMCP server, and a TLA+/TLC protocol spec (`spec/`).

## Package & Crate Names

| Ecosystem | Package / Crate | Import / CLI |
|---|---|---|
| PyPI | `meridian-iceberg` | `import iceberg`, `import iceberg_core`, `ikb`, `iceberg` |
| Rust (core/WASM) | `meridian-iceberg-core` | `use iceberg_core::*` |
| Rust (PyO3) | `meridian-iceberg-py` | `iceberg_core` Python extension |

## Install

Core package (Python + bundled `iceberg_core` Rust extension, zero ML dependencies):

```bash
pip install meridian-iceberg
# or from source:
uv pip install .
# or as a standalone CLI tool:
uv tool install .
```

Optional extras:

```bash
pip install 'meridian-iceberg[formal]'        # clingo + z3-solver for iceberg.formal
pip install 'meridian-iceberg[mcp]'           # fastmcp for iceberg.mcp_server
pip install 'meridian-iceberg[formal,mcp]'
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

## Rust, WASM & TLA+ Verification

The Rust workspace lives under `rust/` (`meridian-iceberg-core` + `meridian-iceberg-py`):

```bash
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
```

Build a release Python wheel (`abi3-py310`, bundling both `iceberg` and `iceberg_core`):

```bash
uv run maturin build --release
```

Run the TLA+/TLC protocol model checker (`spec/LoroKBStore.tla` + intentional-bug mutation check):

```bash
./spec/run_tlc.sh
```

## License

MIT — see [LICENSE](LICENSE).
