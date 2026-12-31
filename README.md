# Iceberg

**A continuity checker for long fiction.**

[Get started](#get-started) · [Examples](#examples) · [Merging and Meridian Flow](#merging-and-meridian-flow) · [MCP server](#mcp-server) · [Packages & development](#packages--development)

> [!WARNING]
> **Iceberg is early (pre-1.0) and will change a lot, with no backward compatibility before `1.0`.**
> A new version may read your files differently and does not open an older `.loro` store — commit or back up before you upgrade. It is experimental and has not yet been proven to help write a full story.

Iceberg keeps a story's hard continuity facts as linked records, one per line in plain text files beside your manuscript, and reports what contradicts what. There is no database to set up. It works with stories in any human language, makes no model calls, and needs no API keys.

- **Catches contradictions.** `ikb check` prints `file:line: error [code]: problem — what to do`, like a compiler. It models characters, places, objects, events, facts, promises, and hard world rules, and finds what breaks them — a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.
- **Character and reader views.** A fact or thread stays out of a character's `ikb pov` view until something gives them access: mark it `visibility=common` if everyone knows it and `visibility=secret` if knowing it takes a recorded disclosure. Query `ikb pov` for one character's view up to a given page (`--page`) or in-world time (`--story`), or `ikb find --mode reader` for what the reader knows so far. You can also lock an MCP server (`ikb mcp --profile pov-read`) to one character's or reader's view.
- **Tracks setups, payoffs, and retcons.** Mark reader-owed questions as `promised` with target payoff pages, ask what is overdue (`open_setups`) or what a planned scene still lacks (`readiness`), and trace what rests on an earlier fact (`trace_forward`) before you change it.
- **Shows the ripple of a change.** In a git repo, `ikb check` compares your edit with the last commit and lists the beliefs and facts that rested on what you changed. It also stops an agent from opening a secret, or removing what the author stated.
- **Knows which chapters to reread.** `ikb stamp` records that a chapter's notes were reviewed; `ikb check CHAPTER.md` lists the paragraphs that changed since.
- **Links records to your manuscript.** Attach exact prose quotes to records and run `ikb verify-spans` after editing chapters to find quotes that no longer match. Iceberg never edits your prose.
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

The optional `[loro]` extra adds [a CRDT store](#the-loro-store-optional) for Python programs.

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

### Suppress a warning

`ikb warnings` prints an `@allow(...)` line for each warning. Put it in any `.ikb` file with your reason, and the warning stays quiet until a record it names changes. `ikb warnings --suppressed` lists what was suppressed. Errors cannot be suppressed.

### Draw the story

`ikb mermaid` prints a [Mermaid](https://mermaid.js.org) diagram: records boxed by place (`--view cluster`), causes and warrants (`causal`), or tension curves (`dynamics`). `--center ID --hops N` narrows it, and `--mode pov` or `--mode reader` draws only what that view may see.

## Merging and Meridian Flow

Each record is one line that stands on its own, so text merges work well: two people who add or edit different records merge without a conflict, in git or in a text CRDT.

Meridian Flow keeps `*.ikb` files as `LoroText`, edited like any other text. Edits to different lines merge cleanly. Two edits to the same line can interleave into a line that is no longer a record, or leave two lines with one ID; `ikb check` reports either at its `file:line`, and every other reading command refuses to answer until it is fixed.

When whole records must merge, and not lines of text, the optional `meridian-iceberg[loro]` store keeps them in a `LoroMap` and checks each merge against the story. A plain-text project on your own machine needs neither `.loro` files nor the `loro` package.

### The `.loro` store (optional)

`pip install 'meridian-iceberg[loro]'` adds `LoroKBStore`, a Python API with branches, three-way merges and a check on every write:

```python
from iceberg import CommitContext, dsl_to_op_batch
from iceberg.store_loro import LoroKBStore

with LoroKBStore("story.loro") as store:
    result = store.commit(dsl_to_op_batch(':: c:alice [Char committed] {"name":"Alice"}'), CommitContext())
    assert result.ok, result.diagnostics
```

The `ikb` command only reads such a store. Name it with `--kb` (or `IKB_PATH`) on any reading command, or copy a branch of it to a new text project:

```sh
ikb --kb story.loro pov c:alice
ikb export --from-loro story.loro --out notes
ikb check --root notes --as author
```

The export takes one branch (`--branch NAME`), records that were set aside included, and leaves the store as it was. A store that another version of the format wrote is refused.

## MCP server

To let a local agent connect over stdio MCP instead of shell commands, install the `[mcp]` extra (`pip install 'meridian-iceberg[mcp]'`) and run `ikb mcp` in the project folder. The server only reads: the agent edits the text files itself and calls `ikb_check`.

| `--profile` | What the agent may do |
|---|---|
| `read` (default) | Search, recall, views, slices, checks and diagrams (7 tools) |
| `pov-read` | Search, and read one locked view: a character's (`ikb_pov`) or the reader's (`ikb_recall`) |

Use `pov-read` for an agent playing one character or reading blind:

```sh
ikb mcp --profile pov-read --lock-mode pov --lock-pov c:alice
ikb mcp --profile pov-read --lock-mode reader --lock-page 40 --include-quotes --max-content-rating teen
```

The lock is fixed at startup: the agent cannot switch views, pages, or branches, and hidden records look identical to missing ones. For a character in a flashback, add `--lock-story N` to hold them to what they knew at that in-world time (`--lock-mode pov` only). A page or story lock also leaves out undated edges, beliefs and threads, so date what the character should see. The agent must reach the story only through this server — anyone who can open the files on disk can read all of it. The server does not start while a line cannot be read, and stops answering if one appears.

## Packages & development

| Ecosystem | Package / Crate | Import / CLI |
|---|---|---|
| PyPI | `meridian-iceberg` | `import iceberg`, `import iceberg_core`, `ikb`, `iceberg` |
| Rust (core/WASM) | `meridian-iceberg-core` | `use iceberg_core::*` |
| npm (WASM) | `meridian-iceberg` | `import { validate } from "meridian-iceberg"` |
| Rust (PyO3) | `meridian-iceberg-py` | `iceberg_core` Python extension |

Optional Python extras (`loro` for the `.loro` store, `mcp` for `ikb mcp`):

```sh
pip install 'meridian-iceberg[mcp]'
pip install 'meridian-iceberg[loro,mcp]'
```

### Errors and exit codes

CLI errors lead with actionable advice. With `--json`, errors return `{"ok": false, "advice": ..., "error": ...}`, plus `valid_options` for invalid choices and `diagnostics` when a check fails.

| Exit | Meaning |
|---|---|
| 0 | Success (warnings may remain; `ikb warnings` lists them) |
| 1 | Bad usage, an unknown ID or branch, or a file problem |
| 2 | A check failed, or a line cannot be read |

### Platform notes

- Requires Python `>=3.12` (the bundled `iceberg_core` Rust extension targets `abi3-py310`).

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
