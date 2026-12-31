# Iceberg

**A continuity checker for long fiction.**

[Get started](#get-started) · [Examples](#examples) · [Merging and Meridian Flow](#merging-and-meridian-flow) · [MCP server](#mcp-server) · [Packages & development](#packages--development)

> [!WARNING]
> **Iceberg is early (pre-1.0) and will change a lot, with no backward compatibility before `1.0`.**
> A new version may read your files differently or not open an older `.loro` store — commit or back up before you upgrade. It is experimental and has not yet been proven to help write a full story.

Iceberg keeps a story's hard continuity facts as linked records, one per line in plain text files beside your manuscript, and reports what contradicts what. There is no database to set up. It works with stories in any human language, makes no model calls, and needs no API keys.

- **Catches contradictions.** `ikb check` prints `file:line: error [code]: problem — what to do`, like a compiler. It models characters, places, objects, events, facts, promises, and hard world rules, and finds what breaks them — a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.
- **Character and reader views.** A fact or thread stays out of a character's `ikb pov` view until something gives them access: mark it `visibility=common` if everyone knows it and `visibility=secret` if knowing it takes a recorded disclosure. Query `ikb pov` for one character's view up to a given page (`--page`) or in-world time (`--story`), or `ikb find --mode reader` for what the reader knows so far. You can also lock an MCP server (`ikb mcp --profile pov-read`) to one character's or reader's view.
- **Tracks setups, payoffs, and retcons.** Mark reader-owed questions as `promised` with target payoff pages, ask what is overdue (`open_setups`) or what a planned scene still lacks (`readiness`), and trace what rests on an earlier fact (`trace_forward`) before you change it.
- **Shows the ripple of a change.** In a git repo, `ikb check` compares your edit with the last commit and lists the beliefs and facts that rested on what you changed. It also stops an agent from opening a secret or changing a rule the author locked.
- **Knows which chapters to reread.** `ikb stamp` records that a chapter's notes were reviewed; `ikb check CHAPTER.md` lists the paragraphs that changed since.
- **Links records to your manuscript.** Attach exact prose quotes to records and run `ikb verify-spans` after editing chapters to find quotes that no longer match — or run `ikb splice` to apply exact text replacements (such as character renames) across chapters.
- **Complements Markdown story notes.** Keep voice guides, character depth, worldbuilding prose, and outlines in plain Markdown; keep the checked continuity layer in `.ikb` files, or in fenced `ikb` blocks inside the notes.
- **Local CLI, Python, MCP, Rust, and WebAssembly.** Runs locally as `ikb` / `iceberg` with zero ML dependencies, serves optional stdio MCP tools, and ships a pure-Rust validator (`meridian-iceberg-core`) compiled to WebAssembly (`meridian-iceberg` on npm).

## Get started

### CLI & Python

Install the `ikb` command (`ikb` and `iceberg` are the same command):

```sh
# Standalone CLI (uv)
uv tool install meridian-iceberg

# Or with pip (also installs the Python package)
pip install meridian-iceberg
```

The optional `[loro]` extra adds [a CRDT store](#the-loro-store-optional) with branches and record-level merges.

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
| Windows (CLI / Python) | Use WSL (the CLI is tested on Windows only for a smoke run) |
| Hosted / browser-only agents | CLI skill not supported — requires a local shell and Python (WASM validator works in browsers) |

## Examples

### Catch a secret leak

In a folder for your novel, record one small scene: Alice is in the hall, and a letter is forged (marked `"visibility":"secret"`). Prefixes like `c:`, `p:`, and `f:` name characters, places, and facts; `^` labels the links between them. A git repo needs no `iceberg.toml`; anywhere else, that file marks the project folder.

```sh
touch iceberg.toml
cat > world.ikb <<'IKB'
:: c:alice [Char committed] {"name":"Alice"}
:: p:hall [Place committed] {"name":"Hall"}
:: f:letter [Fact committed] {"text":"The letter is forged","visibility":"secret"}
c:alice -located_at-> p:hall ^loc_a [committed] {}
IKB
```

Claim that Alice knows the secret before anyone tells her, and `ikb check` fails (exit code `2`) with the line and what to fix:

```sh
echo 'believes(c:alice, f:letter, knows_true) ^knows [committed] {"acquisition":"told_by"}' >> world.ikb
ikb check
```

Record the conversation (`delivery`) where Bo tells her, cite it in the belief, and check again. Then see what Alice is allowed to know:

```sh
grep -v '\^knows' world.ikb > world.tmp && mv world.tmp world.ikb
cat >> world.ikb <<'IKB'
delivery(c:alice, private_speech) ^told [committed] {"fact_id":"f:letter","speech":"It is a forgery.","summary":"Bo tells Alice"}
believes(c:alice, f:letter, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
IKB
ikb check
ikb pov c:alice
ikb pov c:alice --format md
```

`ikb pov c:alice` shows Alice's view (common facts plus what she has learned); `--format md` prints it as a brief to paste into a prompt. Your AI agent edits the files and runs these commands for you through `/ikb`. Run `ikb --help` for every command.

### Keep notes and chapters in step

The records of `story/ch03.md` go in `story/ch03.md.ikb` beside it.

```sh
ikb stamp story/ch03.md    # after you review its records against the text
ikb check story/ch03.md    # later: the paragraphs that changed since, and quotes that no longer match
ikb verify-spans           # every quote in the project
```

If paragraphs changed and no record did, `ikb stamp` refuses until you pass `--unchanged` to say you read them. A stamp says the notes were reviewed against the text, not that they are complete.

### Accept a warning

`ikb warnings` prints an `@allow(...)` line for each warning. Put it in any `.ikb` file with your reason, and the warning stays quiet until a record it names changes. `ikb warnings --suppressed` lists what was accepted. Errors cannot be accepted.

### Edit manuscript files

Iceberg only modifies prose files if you explicitly run `ikb splice`. Do not save the same chapter in an editor while `splice` runs: it refuses if a file changed during its checks, but a save in the instant before it writes can be lost, and if killed mid-run across multiple files it leaves no journal (earlier files stay changed and temporary `.<file>.*` files may remain).

## Merging and Meridian Flow

Each record is one line that stands on its own, so text merges work well: two people who add or edit different records merge without a conflict, in git or in a text CRDT.

Meridian Flow keeps `*.ikb` files as `LoroText`, edited like any other text. Edits to different lines merge cleanly. Two edits to the same line can interleave into a line that is no longer a record, or leave two lines with one ID; `ikb check` reports either at its `file:line`, and every other reading command refuses to answer until it is fixed.

When whole records must merge, and not lines of text, the optional `meridian-iceberg[loro]` store keeps them in a `LoroMap` and checks each merge against the story. A plain-text project on your own machine needs neither `.loro` files nor the `loro` package.

### The `.loro` store (optional)

`pip install 'meridian-iceberg[loro]'`, then name the store with `--kb` (or `IKB_PATH`). The commands that `ikb --help` marks `[store]` write to it, and each write is refused if it contradicts the story:

```sh
ikb --kb story.loro init
ikb --kb story.loro node c:alice --kind Char --set name=Alice
ikb --kb story.loro branch create what-if
ikb --kb story.loro merge what-if --dry-run
```

Before v0.7, `ikb` opened `./.iceberg/main.loro` by itself; now pass `--kb .iceberg/main.loro`. To move a store to text files:

```sh
ikb export --from-loro story.loro --out notes
ikb check --root notes --as author
```

The export copies one branch (`--branch NAME`), records that were set aside and the author's locks included, and leaves the store as it was.

## MCP server

To let a local agent connect over stdio MCP instead of shell commands, install the `[mcp]` extra (`pip install 'meridian-iceberg[mcp]'`) and run `ikb mcp` in the project folder. Over text files the server only reads: the agent edits the files itself and calls `ikb_check`. Over a `.loro` store (`--kb`) it can also write, always as an agent and never as the author.

| `--profile` | What the agent may do (in a text project, the reading part of it) |
|---|---|
| `compact` (default) | Search, view, write, and check (8 tools) |
| `author` | `compact`, plus per-assertion tools, branches, and workshop (18 tools) |
| `full` | `author`, plus signals, clusters, merges, diffs, and diagrams (25 tools) |
| `pov-read` | Read-only, locked at startup to one character's or a reader's view |

Use `pov-read` for an agent playing one character or reading blind:

```sh
ikb mcp --profile pov-read --lock-mode pov --lock-pov c:alice
ikb mcp --profile pov-read --lock-mode reader --lock-page 40 --include-quotes --max-content-rating teen
```

The lock is fixed at startup: the agent cannot switch views, pages, or branches, and hidden records look identical to missing ones. For a character in a flashback, add `--lock-story N` to hold them to what they knew at that in-world time (`--lock-mode pov` only). A page or story lock also leaves out undated edges, beliefs and threads, so date what the character should see. The agent must reach the story only through this server — anyone who can open the files on disk can read all of it. The server does not start while a line cannot be read, and stops answering if one appears.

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

Optional Python extras (`loro` for the `.loro` store, `mcp` for `ikb mcp`, `formal` for the `clingo` + `z3-solver` Python API in `iceberg.formal`):

```sh
pip install 'meridian-iceberg[mcp]'
pip install 'meridian-iceberg[loro,mcp]'
pip install 'meridian-iceberg[formal,loro,mcp]'
```

### Errors and exit codes

CLI errors lead with actionable advice. With `--json`, errors return `{"ok": false, "advice": ..., "error": ...}`, plus `valid_options` for invalid choices and `diagnostics` when a rule refuses a write.

| Exit | Meaning |
|---|---|
| 0 | Success (warnings may remain; `ikb warnings` lists them) |
| 1 | Bad usage, an unknown ID or branch, or a file problem |
| 2 | A check failed, a line cannot be read, a store refused a write, or a merge conflicts |
| 3 | Reserved for an inconclusive formal check; no command returns it yet |

### Platform notes

- Requires Python `>=3.12` (the bundled `iceberg_core` Rust extension targets `abi3-py310`).
- `LoroKBStore` and `ikb splice` use POSIX `fcntl` file locking; bounded `clingo` execution in `iceberg.formal.runner` uses Linux `resource.prlimit`.
- `ikb verify-spans --update-stamps` and `--check-coverage` keep a `stamps.json` beside a `.loro` store. Text projects use `ikb stamp`.

### Building & testing

From a local checkout:

```sh
uv pip install .
uv tool install .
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
