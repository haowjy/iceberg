# Iceberg

**A continuity checker for long fiction.**

[Get started](#get-started) · [Examples](#examples) · [Merging and Meridian Flow](#merging-and-meridian-flow) · [MCP server](#mcp-server) · [Packages & development](#packages--development)

> [!WARNING]
> **Iceberg is early (pre-1.0) and will change a lot, with no backward compatibility before `1.0`.**
> A new version may read your files differently and does not open an older `.loro` store — commit or back up before you upgrade. It is experimental and has not yet been proven to help write a full story.

Iceberg keeps a story's hard continuity facts as linked records, one per line in plain text files beside your manuscript, and reports what contradicts what. There is no database to set up. It works with stories in any human language, makes no model calls, and needs no API keys.

- **Catches contradictions.** `ikb check` prints `file:line: error [code]: problem — what to do`, like a compiler. It models characters, places, objects, events, facts, promises, and hard world rules, and finds what breaks them — a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, or a payoff before its setup.
- **Character and reader views.** A fact or thread stays out of a character's `ikb pov` view until something gives them access: mark it `visibility=common` if everyone knows it and `visibility=secret` if knowing it takes a recorded disclosure. Query `ikb pov` for one character's view up to a given page (`--page`) or in-world time (`--story`), or `ikb find --mode reader` for what the reader knows so far. You can also lock the built-in MCP server (`ikb mcp --profile pov-read`) to one character's or reader's view.
- **Tracks setups, payoffs, and retcons.** Mark reader-owed questions as `promised` with target payoff pages, ask what is overdue (`open_setups`) or what a planned scene still lacks (`readiness`), and trace what rests on an earlier fact (`trace_forward`) before you change it.
- **Shows the ripple of a change.** In a git repo, `ikb check` compares your edit with the last commit and lists the beliefs and facts that rested on what you changed. It also stops an agent from opening a secret, or removing what the author stated.
- **Knows which chapters to reread.** `ikb stamp` records that a chapter's notes were reviewed; `ikb check CHAPTER.md` lists the paragraphs that changed since.
- **Links records to your manuscript.** Attach exact prose quotes to records and run `ikb verify-spans` after editing chapters to find quotes that no longer match. `ikb render` translates the whole knowledge base into a readable Markdown page with clickable `.md` links and inline quoted passage previews. Iceberg never edits your prose.
- **Complements Markdown story notes.** Keep voice guides, character depth, worldbuilding prose, and outlines in plain Markdown; keep the checked continuity layer in `.ikb` files, or in fenced `ikb` blocks inside the notes.
- **Native CLI, MCP server, Rust crate, and WebAssembly.** Ships as a single native binary (`ikb` / `iceberg`) with built-in stdio MCP tools and zero runtime dependencies, plus a pure-Rust library (`meridian-iceberg-core`) compiled to WebAssembly (`meridian-iceberg` on npm).

## Get started

### Native CLI (`ikb` / `iceberg`)

Install the native binary (`ikb` and `iceberg` are the same program):

- **macOS / Linux (one-liner):**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh
  ```

  *(Installs into `~/.local/bin`; set `IKB_INSTALL_DIR` or `IKB_VERSION=v0.7.0` to customize. On Windows, download `ikb-windows-x64.zip` from [GitHub Releases](https://github.com/haowjy/iceberg/releases) or use `uv tool install meridian-iceberg`.)*

- **Prebuilt binaries:** download `ikb-macos-arm64.tar.gz`, `ikb-macos-x64.tar.gz`, `ikb-linux-x64.tar.gz`, `ikb-linux-arm64.tar.gz`, or `ikb-windows-x64.zip` from [GitHub Releases](https://github.com/haowjy/iceberg/releases).
- **Cargo (Rust):**

  ```sh
  cargo install meridian-iceberg-cli
  ```

- **Python tooling (installs the native binary wheel — zero Python dependencies):**

  ```sh
  uv tool install meridian-iceberg
  # or
  pip install meridian-iceberg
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
ikb skill show schema [KIND]       # e.g. Event, Belief, relations, directives
ikb skill show errors [CODE|RULE]  # e.g. epistemic-leak-secret, R6_EPISTEMIC_LEAK
```

### JavaScript / TypeScript & Rust library

The pure-Rust engine (`meridian-iceberg-core`) ships on npm (WebAssembly, Node `>=22.12` and browsers; see [`rust/iceberg-wasm/README.md`](rust/iceberg-wasm/README.md)) and crates.io (see [`rust/iceberg-core/README.md`](rust/iceberg-core/README.md)):

```sh
# npm (WASM validator, views, slices, rendering)
npm install meridian-iceberg

# Rust library crate
cargo add meridian-iceberg-core
```

| Platform | Needs |
|---|---|
| macOS / Linux / Windows (CLI) | Native `ikb` binary (no Python or Node runtime required) |
| Hosted / browser-only agents | CLI skill requires a local shell (WASM package works in browsers and Node) |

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

To check continuity automatically on every commit (~6–11 ms), add a `.git/hooks/pre-commit` hook:

```sh
#!/bin/sh
exec ikb check --as author
```

### Keep notes and chapters in step

The records of `story/ch03.md` go in `story/ch03.md.ikb` beside it.

```sh
ikb stamp story/ch03.md    # after you review its records against the text
ikb check story/ch03.md    # later: the paragraphs that changed since, and quotes that no longer match
ikb verify-spans           # every quote in the project
```

If paragraphs changed and no record did, `ikb stamp` refuses until you pass `--unchanged` to say you read them. A stamp says the notes were reviewed against the text, not that they are complete.

### Read the whole knowledge base as Markdown

`ikb render` translates the project's records into a human-readable Markdown page for the author (secrets included), with clickable `.md` links and inline quoted passage previews from the manuscript:

```sh
ikb render --out notes.md
```

### Suppress a warning

`ikb warnings` prints an `@allow(...)` line for each warning. Put it in any `.ikb` file with your reason, and the warning stays quiet until a record it names changes. `ikb warnings --suppressed` lists what was suppressed. Errors cannot be suppressed.

### Draw the story

`ikb mermaid` prints a [Mermaid](https://mermaid.js.org) diagram: records boxed by place (`--view cluster`), causes and warrants (`causal`), or tension curves (`dynamics`). `--center ID --hops N` narrows it, and `--mode pov` or `--mode reader` draws only what that view may see.

## Merging and Meridian Flow

Each record is one line that stands on its own, so text merges work well: two people who add or edit different records merge without a conflict, in git or in a text CRDT.

Meridian Flow keeps `*.ikb` files as `LoroText` and runs the WASM `meridian-iceberg` package directly in the app. Edits to different lines merge cleanly. Two edits to the same line can interleave into a line that is no longer a record, or leave two lines with one ID; `ikb check` reports either at its `file:line`, and every other reading command refuses to answer until it is fixed.

### Reading a `.loro` store (optional)

For projects that store records in a `.loro` CRDT file instead of plain text, `ikb` reads `.loro` stores out of the box (built with the default `loro` Cargo feature). Point a project at a `.loro` store in `iceberg.toml`:

```toml
kb = "story.loro"
```

Or pass `--kb` (or `IKB_PATH`) on any reading command, or export a branch to a plain-text project:

```sh
ikb --kb story.loro pov c:alice
ikb export --from-loro story.loro --out notes
ikb check --root notes --as author
```

The export takes one branch (`--branch NAME`), records that were set aside included, and leaves the store as it was. A store written by another format version is refused. A plain-text project needs no `.loro` file.

## MCP server

To let a local agent connect over stdio MCP instead of shell commands, run `ikb mcp` in the project folder. The server is built into `ikb` and only reads: the agent edits the text files itself and calls `ikb_check`.

| `--profile` | What the agent may do |
|---|---|
| `read` (default) | Search, recall, views, slices, checks, diagrams, and on-demand schema/error help (8 tools) |
| `pov-read` | Search, views, slices, and diagrams locked to one character's or reader's view |

Use `pov-read` for an agent playing one character or reading blind:

```sh
ikb mcp --profile pov-read --lock-mode pov --lock-pov c:alice
ikb mcp --profile pov-read --lock-mode reader --lock-page 40 --include-quotes --max-content-rating teen
```

Example MCP client config (Claude Code, Cursor, Codex):

```json
{
  "mcpServers": {
    "iceberg-alice": {
      "command": "ikb",
      "args": ["mcp", "--root", "/path/to/novel", "--profile", "pov-read", "--lock-mode", "pov", "--lock-pov", "c:alice"]
    }
  }
}
```

The lock is fixed at startup: the agent cannot switch views, pages, or branches, and hidden records look identical to missing ones. For a character in a flashback, add `--lock-story N` to hold them to what they knew at that in-world time (`--lock-mode pov` only). A page or story lock also leaves out undated edges, beliefs and threads, so date what the character should see. The agent must reach the story only through this server — anyone who can open the files on disk can read all of it. The server does not start while a line cannot be read, and stops answering if one appears.

## Packages & development

| Ecosystem | Package / Crate | Interface |
|---|---|---|
| crates.io (CLI) | `meridian-iceberg-cli` | `ikb`, `iceberg` native binaries |
| PyPI (binary wheel) | `meridian-iceberg` | `ikb`, `iceberg` native binaries (zero Python dependencies) |
| crates.io (library) | `meridian-iceberg-core` | `use iceberg_core::*` (pure Rust, WASM-clean) |
| npm (WASM) | `meridian-iceberg` | `import { validate } from "meridian-iceberg"` |

### Errors and exit codes

CLI errors lead with actionable advice. With `--json`, errors return `{"ok": false, "advice": ..., "error": ...}`, plus `valid_options` for invalid choices and `diagnostics` when a check fails.

| Exit | Meaning |
|---|---|
| 0 | Success (warnings may remain; `ikb warnings` lists them) |
| 1 | Bad usage, an unknown ID or branch, or a file problem |
| 2 | A check failed, or a line cannot be read |

### Building & testing

Rust workspace under `rust/` (`meridian-iceberg-core`, `meridian-iceberg-cli`, and `meridian-iceberg-wasm`):

```sh
cargo test --locked --manifest-path rust/Cargo.toml
cargo test --locked --manifest-path rust/Cargo.toml -p meridian-iceberg-cli --no-default-features
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
```

npm WASM package (requires Node `>=22.12`):

```sh
cd rust/iceberg-wasm && npm ci && npm run build && npm test
```

PyPI binary wheel (bundles native `ikb` and `iceberg` via `maturin` `bindings = "bin"`):

```sh
uvx --from 'maturin>=1.7,<2' maturin build --release
```

TLA+/TLC protocol model checker (`spec/LoroKBStore.tla` + intentional-bug mutation check):

```sh
./spec/run_tlc.sh
```

## License

Apache-2.0 — see [LICENSE](LICENSE).
