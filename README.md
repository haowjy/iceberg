# Iceberg

**A continuity checker for long fiction.**

[Get started](#get-started) · [Examples](#examples) · [MCP server](#mcp-server) · [Packages & development](#packages--development)

> [!WARNING]
> **Iceberg is early (pre-1.0) and will change a lot, with no backward compatibility before `1.0`.**
> A new version may not open your `.loro` story file from an older one — keep a backup before you upgrade. It is experimental and has not yet been proven to help write a full story.

Iceberg stores a story's hard continuity facts as linked records and refuses to record claims that contradict them. It works with stories in any human language, makes no model calls, and needs no API keys.

- **Catches contradictions on write.** Models characters, places, objects, events, facts, promises, and hard world rules, and blocks writes that break them — a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.
- **Character and reader views.** A fact or thread stays out of a character's `ikb pov` view until something gives them access: mark it `visibility=common` if everyone knows it and `visibility=secret` if knowing it takes a recorded disclosure. Query `ikb pov` for one character's view up to a given page (`--page`) or in-world time (`--story`), or `ikb find --mode reader` for what the reader knows so far. You can also lock an MCP server (`ikb mcp --profile pov-read`) to one character's or reader's view.
- **Tracks setups, payoffs, and retcons.** Mark reader-owed questions as `promised` with target payoff pages, ask what is overdue (`open_setups`) or what a planned scene still lacks (`readiness`), and trace what rests on an earlier fact (`trace_forward`) before you change it.
- **Branches and merges for what-ifs.** Try a plot change on a branch, inspect the diff, and merge it back with three-way conflict detection over a local Loro CRDT store.
- **Links records to your manuscript.** Attach exact prose quotes to records and run `ikb verify-spans` after editing chapters to find quotes that no longer match — or run `ikb splice` to apply exact text replacements (such as character renames) across chapters.
- **Complements Markdown story notes.** Keep voice guides, character depth, worldbuilding prose, and outlines in plain Markdown; keep the checked continuity layer in Iceberg.
- **Local CLI, Python, MCP, Rust, and WebAssembly.** Runs locally as `ikb` / `iceberg` with zero ML dependencies, serves optional stdio MCP tools, and ships a pure-Rust validator (`meridian-iceberg-core`) compiled to WebAssembly (`meridian-iceberg` on npm).

## Get started

### CLI & Python

Install the `ikb` command (`ikb` and `iceberg` are the same command):

```sh
# Standalone CLI (uv)
uv tool install 'meridian-iceberg[loro]'

# Or with pip (also installs the Python package)
pip install 'meridian-iceberg[loro]'
```

### Use with an AI agent (experimental skill)

Install the `ikb` CLI above, then add the experimental `/ikb` skill from your story project folder with [Mars](https://github.com/haowjy/mars-agents) (zero-install; replace `claude` with `claude,codex`, `grok`, `opencode`, `agy`, or `pi`):

```sh
# Node (npx)
npx -y @meridian-flow/mars-agents@latest add haowjy/iceberg --link claude

# Python (uv)
uvx --from mars-agents@latest mars add haowjy/iceberg --link claude
```

*(With Meridian CLI, run `meridian mars add haowjy/iceberg --link claude`.)*

The skill is manual-only where your agent supports it: your agent won't invoke it on its own; type `/ikb` when you want it to set up, update, or query your Iceberg records.

Without Mars, print the bundled guide directly from the installed CLI:

```sh
ikb skill show
ikb skill show errors
ikb skill show schema
```

### JavaScript / TypeScript & Rust (validator only)

The pure-Rust validator also ships on npm (WebAssembly, Node `>=22.12` and browsers; see [`rust/iceberg-wasm/README.md`](rust/iceberg-wasm/README.md)) and crates.io (see [`rust/iceberg-core/README.md`](rust/iceberg-core/README.md)):

```sh
# npm (WASM validator)
npm install meridian-iceberg

# Rust (validator crate)
cargo add meridian-iceberg-core
```

| Platform | Needs |
|---|---|
| macOS / Linux (CLI / Python) | Python `>=3.12` (prebuilt wheels include the Rust extension) |
| Windows (CLI / Python) | Use WSL (`store.py` and `ikb splice` rely on POSIX `fcntl`) |
| Hosted / browser-only agents | CLI skill not supported — requires a local shell and Python (WASM validator works in browsers) |

## Examples

### Catch a secret leak

In a folder for your novel, record one small scene: Alice is in the hall, a letter is forged (marked `visibility=secret`), and Bo tells Alice it is a forgery. Prefixes like `c:`, `p:`, and `f:` name characters, places, and facts; `^` labels an assertion you want to cite later.

```sh
export IKB_PATH=story.loro
ikb init
ikb node c:alice --kind Char --set name=Alice
ikb node p:hall --kind Place --set name=Hall
ikb node f:letter --kind Fact --set "text=The letter is forged" --set visibility=secret
ikb edge c:alice located_at p:hall --id ^loc_a
```

Try recording that Alice knows the secret before anyone tells her — Iceberg refuses (exit code `2`) and prints what to fix:

```sh
ikb belief c:alice knows_true f:letter --via told_by
```

Record the conversation (`delivery`) where Bo tells her, then record the belief again and check what Alice is allowed to know:

```sh
ikb delivery c:alice private_speech --id ^told --fact f:letter --speech "It is a forgery." --summary "Bo tells Alice"
ikb belief c:alice knows_true f:letter --via told_by --delivery ^told
ikb pov c:alice
ikb check
```

`ikb pov c:alice` shows Alice's view (common facts plus what she has learned); `ikb check` reports any remaining contradictions or warnings (exit code `0` when clean). Your AI agent runs these commands for you through `/ikb`. Run `ikb --help` for every command.

### Check quotes and edit manuscript files

Run `ikb verify-spans --root <manuscript-dir>` after editing chapters to list any linked quotes that no longer match.

Iceberg only modifies prose files if you explicitly run `ikb splice`. Do not save the same chapter in an editor while `splice` runs: it refuses if a file changed during its checks, but a save in the instant before it writes can be lost, and if killed mid-run across multiple files it leaves no journal (earlier files stay changed and temporary `.<file>.*` files may remain).

## MCP server

To let a local agent connect over stdio MCP instead of shell commands, install the `[mcp]` extra (`pip install 'meridian-iceberg[loro,mcp]'`) and run `ikb mcp`. Writes through MCP are always marked as agent-entered rather than author-confirmed.

| `--profile` | What the agent may do |
|---|---|
| `compact` (default) | Search, view, write, and check (8 tools) |
| `author` | `compact`, plus per-assertion tools, branches, and workshop (18 tools) |
| `full` | `author`, plus signals, clusters, merges, diffs, and diagrams (25 tools) |
| `pov-read` | Read-only, locked at startup to one character's or a reader's view |

Use `pov-read` for an agent playing one character or reading blind:

```sh
ikb mcp --profile pov-read --lock-mode pov --lock-pov c:alice --kb story.loro
ikb mcp --profile pov-read --lock-mode reader --lock-page 40 --include-quotes --max-content-rating teen --kb story.loro
```

The lock is fixed at startup: the agent cannot switch views, pages, or branches, and hidden records look identical to missing ones. For a character in a flashback, add `--lock-story N` to hold them to what they knew at that in-world time (`--lock-mode pov` only). A page or story lock also leaves out undated edges, beliefs and threads, so date what the character should see. The agent must reach the store only through this server — anyone who can open the `.loro` file on disk can read all of it.

## Upgrading an older store

Back up your store first and stop anything writing to it. Migration writes a new `.loro` file and leaves the source untouched.

```sh
# from v0.6
iceberg migrate --from-v06 OLD.loro NEW.loro
# from v0.5
iceberg migrate --from-v05 OLD.loro NEW.loro [--default-commitment promised|ambient]
# from v0.4 (SQLite), straight to the current format
python -m iceberg.migrate_v04_to_v05 OLD.sqlite NEW.loro
```

A store file must be named `*.loro` (an older file with another name can be migrated as is; the new path needs `.loro`). Both `.loro` migrations bring every branch. Facts and threads marked `secret=true` become `visibility=secret`; the rest become `local`, so mark the ones everyone knows `common` or they no longer appear in `ikb pov`. From v0.5, old threads default to `promised` unless you pass `--default-commitment ambient`, and parked threads become `ambient`. New rule findings are printed without failing the migration so you can repair them in the new store.

## Packages & development

| Ecosystem | Package / Crate | Import / CLI |
|---|---|---|
| PyPI | `meridian-iceberg` | `import iceberg`, `import iceberg_core`, `ikb`, `iceberg` |
| Rust (core/WASM) | `meridian-iceberg-core` | `use iceberg_core::*` |
| npm (WASM) | `meridian-iceberg` | `import { validate } from "meridian-iceberg"` |
| Rust (PyO3) | `meridian-iceberg-py` | `iceberg_core` Python extension |

Optional Python extras (`loro` for the `.loro` store that the `ikb` commands read and write, `mcp` for `ikb mcp`, `formal` for the `clingo` + `z3-solver` Python API in `iceberg.formal`):

```sh
pip install 'meridian-iceberg[loro]'
pip install 'meridian-iceberg[loro,mcp]'
pip install 'meridian-iceberg[formal,loro,mcp]'
```

### Errors and exit codes

CLI errors lead with actionable advice. With `--json`, errors return `{"ok": false, "advice": ..., "error": ...}`, plus `valid_options` for invalid choices and `diagnostics` when a rule refuses a write.

| Exit | Meaning |
|---|---|
| 0 | Success (warnings included; inspect with `ikb check`) |
| 1 | Bad usage, an unknown ID or branch, or a file problem |
| 2 | A rule refused the write, a merge conflicts, or a check failed |
| 3 | Reserved for an inconclusive formal check; no command returns it yet |

### Platform notes

- Requires Python `>=3.12` (the bundled `iceberg_core` Rust extension targets `abi3-py310`).
- `LoroKBStore` and `ikb splice` use POSIX `fcntl` file locking; bounded `clingo` execution in `iceberg.formal.runner` uses Linux `resource.prlimit`.
- `ikb verify-spans --check-coverage` also lists every changed file stamped by `splice`.

### Building & testing

From a local checkout:

```sh
uv pip install '.[loro]'
uv tool install '.[loro]'
uv sync --group dev
uv run pytest
```

Rust workspace under `rust/` (`meridian-iceberg-core`, `meridian-iceberg-py`, and `meridian-iceberg-wasm`):

```sh
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
```

npm WASM package (requires Node `>=22.12`):

```sh
cd rust/iceberg-wasm && npm ci && npm run build && npm test
```

Release Python wheel (`abi3-py310`, bundling both `iceberg` and `iceberg_core`):

```sh
uv run maturin build --release
```

TLA+/TLC protocol model checker (`spec/LoroKBStore.tla` + intentional-bug mutation check):

```sh
./spec/run_tlc.sh
```

## License

Apache-2.0 — see [LICENSE](LICENSE).
