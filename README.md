# Meridian Iceberg (`meridian-iceberg`)

Iceberg (`v0.6`) keeps a long story consistent. It stores characters, places, events, facts, promises and
who knows what as small linked records, and refuses a write that contradicts them: a dead character acting,
someone knowing a secret nobody told them, a payoff before its setup. It works in any language.

It comes as a CLI (`ikb` or `iceberg`), a Python package and an optional MCP server, over a Loro CRDT store and a
validator in Rust that also compiles to WASM. It has no machine-learning dependencies.

## Package & Crate Names

| Ecosystem | Package / Crate | Import / CLI |
|---|---|---|
| PyPI | `meridian-iceberg` | `import iceberg`, `import iceberg_core`, `ikb`, `iceberg` |
| Rust (core/WASM) | `meridian-iceberg-core` | `use iceberg_core::*` |
| npm (WASM) | `meridian-iceberg` | `import { validate } from "meridian-iceberg"` |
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

```bash
export IKB_PATH=story.loro        # or pass --kb; the default is ./.iceberg/main.loro
ikb init
ikb node c:alice --kind Char --set name=Alice
ikb node p:hall --kind Place --set name=Hall
ikb node f:letter --kind Fact --set "text=The letter is forged" --set secret=true
ikb edge c:alice located_at p:hall --id ^loc_a
ikb belief c:alice knows_true f:letter --via told_by      # refused: nobody has told her
ikb delivery c:alice private_speech --id ^told --fact f:letter --speech "It is a forgery." --summary "Bo tells Alice"
ikb belief c:alice knows_true f:letter --via told_by --delivery ^told
ikb pov c:alice                                           # only what Alice may know
ikb check
```

`ikb --help` lists every command, among them views by character or by page, planning queries, branches and merges,
a workshop for ideas set aside, and checks that quotes still match the manuscript.

### Errors and exit codes

An error starts with what to do about it. With `--json` it is `{"ok": false, "advice": ..., "error": ...}`, plus
`valid_options` when a value was not one of the allowed ones and `diagnostics` when a rule refused the write.

| Exit | Meaning |
|---|---|
| 0 | Success, warnings included |
| 1 | Bad usage, an unknown ID or branch, or a file problem |
| 2 | A rule refused the write, a merge conflicts, or a check failed |
| 3 | Reserved for a formal check that reaches no answer; no command returns it yet |

## For Agents

The package carries a guide written for an agent that has never seen Iceberg:

```bash
iceberg skill show            # the guide
iceberg skill show errors     # every rule, why it fires and a repair
iceberg skill show schema     # every record, field and relation
iceberg skill path            # the folder, to link into an agent's skills directory
```

### MCP server

`ikb mcp` serves a knowledge base over stdio (needs the `mcp` extra). Pick a profile for the caller:

| `--profile` | Tools |
|---|---|
| `compact` (default) | Search, view, write and check: 8 tools |
| `author` | `compact`, plus one tool per kind of assertion, branches and the workshop: 18 |
| `full` | `author`, plus signals, clusters, merges, diffs and diagrams: 25 |
| `pov-read` | Read only, fixed to one character's or a reader's view |

Writes through MCP are always an agent's: they cannot claim the author's authority.

A `pov-read` server is for a caller that must not learn what it is not shown, such as an agent playing one
character or a test reader:

```bash
ikb mcp --profile pov-read --lock-mode pov --lock-pov c:alice --kb story.loro
ikb mcp --profile pov-read --lock-mode reader --lock-page 40 --include-quotes --max-content-rating teen --kb story.loro
```

The lock is set when the server starts. No tool takes a view, page or branch, and a hidden record gets the same answer
as one that does not exist. The caller must reach the store only through this server: anyone who can open the
`.loro` file can read all of it.

## Upgrading a Knowledge Base

Stop anything that writes to the old store, then copy it to a new path. The source is left as it was.

```bash
# from v0.5
iceberg migrate --from-v05 OLD.loro NEW.loro [--default-commitment promised|ambient]
# from v0.4 (SQLite), straight to the current format
python -m iceberg.migrate_v04_to_v05 OLD.sqlite NEW.loro
```

A store file must be named `*.loro`. An older one with another name can be migrated as it is; the new path needs the
extension.

The v0.5 migration brings every branch. Threads now say whether the reader is owed an answer: old ones become
`promised` unless you choose `ambient`, and parked ones are always `ambient`. It prints what the new rules find in
the story, and those findings do not fail the migration. Repair them in the new store.

## Platform Notes

- Requires Python `>=3.12` (the bundled `iceberg_core` Rust extension targets `abi3-py310`).
- `LoroKBStore` and `ikb splice` file locking uses POSIX `fcntl`; bounded `clingo` execution in `iceberg.formal.runner` uses Linux `resource.prlimit`.
- `ikb splice` puts files back if a write fails, but it keeps no journal. If the process is killed between two files, the
  earlier ones stay changed and hidden `.<file>.*` copies may be left beside them. `ikb verify-spans` lists the linked
  passages that no longer match; with `--check-coverage` it also lists every changed file that had been stamped.
- Splices given the same `--root` take turns. An editor does not take that lock: `splice` refuses if a file was saved
  while it ran, but a save in the instant between that last check and the write is lost.

## Rust, WASM & TLA+ Verification

The Rust workspace lives under `rust/` (`meridian-iceberg-core`, `meridian-iceberg-py` and `meridian-iceberg-wasm`):

```bash
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
```

Build and test the npm package (needs Node 22.12 or later):

```bash
cd rust/iceberg-wasm && npm ci && npm run build && npm test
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

Apache-2.0 — see [LICENSE](LICENSE).
