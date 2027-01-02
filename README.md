# Iceberg

**A continuity checker for long fiction.**

[Get started](#get-started) · [Examples](#examples) · [Merging and Meridian Flow](#merging-and-meridian-flow) · [MCP server](#mcp-server) · [Packages & development](#packages--development)

> [!WARNING]
> **Iceberg is early (pre-1.0) and will change a lot, with no backward compatibility before `1.0`.**
> A new version may read your files differently — commit or back up before you upgrade. It is experimental and has not yet been proven to help write a full story.

Iceberg keeps a story's hard continuity facts as linked records, one per line, in `.ikb` files and hidden `<!-- ikb ... -->` comments inside your Markdown chapters, and reports what contradicts what. Record only what something else rests on or connects to — not every line. There is no database to set up. It works with stories in any human language, makes no model calls, and needs no API keys.

- **Catches contradictions.** `ikb check` prints `file:line: error [code]: problem — what to do`, like a compiler. It models characters, places, objects, events, facts, promises, and hard world rules, and finds what breaks them — a dead character acting, someone knowing a secret nobody told them, two people holding one unique object, a payoff before its setup, or an explicit span quote that is missing or ambiguous.
- **Hidden records inside chapters.** Put `<!-- ikb ... -->` right above a load-bearing paragraph in a `.md` chapter; each record belongs to the paragraph right below it automatically, so it moves with the prose. Other HTML comments are ignored, and `ikb prose CHAPTER.md` prints the Markdown without comments for blind readers or publishing.
- **Character and reader views.** A fact, rule or thread stays out of a character's `ikb pov` view until something gives them access: mark it `visibility=common` if everyone knows it and `visibility=secret` if knowing it takes a recorded disclosure. Query `ikb pov` for one character's view up to a given page (`--page`) or in-world time (`--story`), or `ikb find --mode reader` for what the reader knows so far. No text from a hidden record or comment can leak into a `pov` or `reader` view. You can also lock the built-in MCP server (`ikb mcp --profile pov-read`) to one character's or reader's view.
- **Keeps ages straight.** Say how old someone is where the story does, and how many steps of story time make a year. `ikb check` warns when an age doesn't fit, and `ikb slice shape` gives people's ages chapter by chapter.
- **Follow a pattern.** `ikb slice scheme propp` shows who plays each role and where the steps recur, go missing or change order. Copy [Propp's wonder tale](examples/propp.ikb) into a project and see [The Swan-Geese](tests/ideas/21-swan-geese.md) for a worked reading. You can also define your own Scheme.
- **Ask what connects.** `ikb passage FILE.md[:LINE]` lists the records on that passage and the records one step away across the whole book, each with its linking relation and `file:line`.
- **Shows the ripple of a change.** In a git repo, `ikb check` compares your edit with the last commit (`--base REF` for another): when a paragraph changed and the records on it did not, it notes those records and every passage elsewhere resting on them. When a record changed, it lists the beliefs and dependents that rested on it, and stops an agent from opening a secret or removing what the author stated.
- **Never rewrites your manuscript.** Iceberg never writes to a `.md` chapter. `ikb fmt` formats `.ikb` files only.
- **Readable author view.** `ikb render` translates the whole knowledge base into a readable Markdown page with clickable `.md` links and inline quoted passage previews.
- **Complements Markdown story notes.** Keep voice guides, character depth, worldbuilding prose, and outlines in plain Markdown; keep checked continuity records in `.ikb` files, visible fenced `ikb` blocks in notes, or hidden `<!-- ikb` comments in chapters.
- **Native CLI, MCP server, Rust crate, and WebAssembly.** Ships as a single native binary (`ikb`) with built-in stdio MCP tools and zero runtime dependencies, plus a pure-Rust library (`meridian-iceberg-core`) compiled to WebAssembly (`meridian-iceberg` on npm).

## Get started

### Native CLI (`ikb`)

Install the native binary:

- **macOS / Linux (one-liner):**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/haowjy/iceberg/main/install.sh | sh
  ```

  *(Installs into `~/.local/bin`; set `IKB_INSTALL_DIR` or `IKB_VERSION=v0.8.0` to customize. On Windows, download `ikb-windows-x64.zip` from [GitHub Releases](https://github.com/haowjy/iceberg/releases) or use `uv tool install meridian-iceberg`.)*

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

Record the words Bo tells her (`says`), cite them in the belief, and check again. Then see what Alice is allowed to know:

```sh
grep -v '\^knows' world.ikb > world.tmp && mv world.tmp world.ikb
cat >> world.ikb <<'IKB'
:: c:bo [Char committed] {"name":"Bo"}
says(c:bo, f:letter, asserts) ^told [committed] {"words":"It is a forgery.","to":["c:alice"],"private":true}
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

### Catch a lie, and follow an image

Record what someone says and what they believe; a lie is worked out, never labelled. Narrators (`Voice`) can lie and hide things too, and an `Image` can run through a book. The examples in [`tests/ideas/`](tests/ideas/) each show one idea: an honest mistake, an unreliable narrator, a thing described before it is named, one event told by two witnesses.

```sh
echo 'says(c:alice, f:letter, denies) ^lie [committed] {"words":"I am sure it is genuine.","to":["c:bo"]}' >> world.ikb
ikb slice voice c:alice    # ^lie: verdict=lie, resting on ^knows and f:letter
```

### Write inline records, edit, check, and ask what connects

Put hidden `<!-- ikb ... -->` comments (in any letter case) above the paragraphs that something else rests on or connects to (not every line). Each record attaches to the next paragraph below its comment (blank lines or not; unattached only if no paragraph follows). Write `--\u003e` inside JSON strings instead of literal `-->`.

```sh
touch iceberg.toml
cat > cast.ikb <<'IKB'
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
IKB
mkdir -p story
cat > story/ch01.md <<'MD'
# One

<!-- ikb
:: e:cup [Event committed] {"summary":"Ann sets down the cup","t_page":1,"t_story":1,"actors":["c:ann"]}
-->
Ann set down the cup.

Rain tapped the tall windows.
MD
cat > story/ch02.md <<'MD'
# Two

<!-- ikb
:: e:accuse [Event committed] {"summary":"Ann confronts Bo over the cup","t_page":5,"t_story":2,"actors":["c:ann","c:bo"]}
e:accuse -caused_by-> e:cup ^because_cup [committed] {}
-->
Ann asked Bo why he had stared at the cup.
MD

ikb fmt                         # formats .ikb files only; never touches .md chapters
ikb passage story/ch01.md:6     # records on that paragraph and one step away, with file:line
ikb prose story/ch01.md         # reader-clean Markdown with all comments stripped
```

Commit the chapters, then edit a paragraph without updating its record. `ikb check` notes the unchanged records and every passage elsewhere whose records rest on them:

```sh
git init -q && git add . && git commit -qm "Draft chapters 1-2"
sed -i.bak 's/Ann set down the cup./Ann shattered the cup./' story/ch01.md && rm story/ch01.md.bak
ikb check                       # notes story/ch01.md:6 -> e:cup, and story/ch02.md:7 (e:accuse) resting on it
sed -i.bak 's/Ann sets down the cup/Ann shatters the cup/' story/ch01.md && rm story/ch01.md.bak
ikb check                       # edit note clears once the record is updated
```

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

The WASM `meridian-iceberg` package is meant to run inside an editor such as Meridian Flow, which does not use it yet. In a text CRDT, edits to different lines merge cleanly. Two edits to the same line can interleave into a line that is no longer a record, or leave two lines with one ID; `ikb check` reports either at its `file:line`, and every other reading command refuses to answer until it is fixed.

## MCP server

To let a local agent connect over stdio MCP instead of shell commands, run `ikb mcp` in the project folder. The server is built into `ikb` and only reads: the agent edits the text files itself and calls `ikb_check`.

| `--profile` | What the agent may do |
|---|---|
| `read` (default) | Search, recall, passage links, views, slices, checks, diagrams, and on-demand schema/error help (9 tools) |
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

The lock is fixed at startup: the agent cannot switch views or pages, and hidden records look identical to missing ones. For a character in a flashback, add `--lock-story N` to hold them to what they knew at that in-world time (`--lock-mode pov` only). A page or story lock also leaves out undated edges, beliefs and threads, so date what the character should see. The agent must reach the story only through this server — anyone who can open the files on disk can read all of it. The server does not start while a line cannot be read, and stops answering if one appears.

## Packages & development

| Ecosystem | Package / Crate | Interface |
|---|---|---|
| crates.io (CLI) | `meridian-iceberg-cli` | `ikb` native binary |
| PyPI (binary wheel) | `meridian-iceberg` | `ikb` native binary (zero Python dependencies) |
| crates.io (library) | `meridian-iceberg-core` | `use iceberg_core::*` (pure Rust, WASM-clean) |
| npm (WASM) | `meridian-iceberg` | `import { validate } from "meridian-iceberg"` |

### Errors and exit codes

CLI errors lead with actionable advice. With `--json`, errors return `{"ok": false, "advice": ..., "error": ...}`, plus `valid_options` for invalid choices and `diagnostics` when a check fails.

| Exit | Meaning |
|---|---|
| 0 | Success (warnings may remain; `ikb warnings` lists them) |
| 1 | Bad usage, an unknown ID, or a file problem |
| 2 | A check failed, or a line cannot be read |

### Building & testing

Rust workspace under `rust/` (`meridian-iceberg-core`, `meridian-iceberg-cli`, and `meridian-iceberg-wasm`):

```sh
cargo test --locked --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
```

npm WASM package (requires Node `>=22.12`):

```sh
cd rust/iceberg-wasm && npm ci && npm run build && npm test
```

PyPI binary wheel (bundles native `ikb` via `maturin` `bindings = "bin"`):

```sh
uvx --from 'maturin>=1.7,<2' maturin build --release
```

## License

Apache-2.0 — see [LICENSE](LICENSE).
