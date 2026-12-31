# Iceberg

A plain-text compiler for story facts (`v0.7`): a linter for contradictions and drift, and a zero-leak POV engine, over
`.ikb` files. A Rust/WASM validator, the native `ikb` / `iceberg` CLI and MCP server, and the Python package they
replace, whose own CLI, FastMCP server and Loro CRDT store remain until it is removed.

The author and the agent edit the text; Iceberg checks it. The CLI and the MCP server write no records and no prose: only
`stamp` and `fmt` touch `.ikb` files, `export` makes new ones, and `render` writes a page to read. There is no backward compatibility: an older format is refused, not migrated.

## Layout

- `rust/iceberg-core/` — pure Rust validator (`meridian-iceberg-core`), transaction gate, 3-way merge planner, and
  the views, slices and rendering.
  Must remain `wasm32-unknown-unknown` clean (no OS filesystem/threading dependencies).
  - `dsl.rs` — the only Line-DSL parser, for `*.ikb` text and fenced `ikb` blocks of `.md` files. It checks syntax,
    header/body conflicts, intervals and duplicate IDs; the record schema is the validator's and the models' to check.
    A new field that holds a record ID goes in `ID_FIELDS`, or an NFD spelling of it dangles.
  - `allow.rs` — `@allow` hashes and suppression. The hash covers records as written, so a text store must not fill in
    defaults, and a new warning must list what it rests on in `witness_ids`, which `refs` is matched against.
  - `schema.rs` — every record type, typed. Fields are in the order a brief lists them, which Python shares.
  - `snapshot.rs`, `redaction.rs`, `projections.rs`, `slices.rs`, `mermaid.rs`, `dsl_render.rs`, `markdown.rs` — the
    same reads as the Python modules below, over `RawKbMaps`. Until Python is removed, a change to one goes in both.
    A new field stays out of a restricted or redacted view until `View::public` and `redaction::body` list it: both
    fill the rest with `..Default::default()`, so do not copy a record there with `..x`.
  - `markdown.rs` also has `render_project_markdown`, the whole project in words with a link and a passage for every
    span. It is the author's view and shows every secret.
- `rust/iceberg-cli/` — the `ikb` and `iceberg` programs (`meridian-iceberg-cli`), one program under two names. It has
  the file, git and store access that the core must not have. Until Python is removed, a change to a command goes in both.
  - `cli.rs` — the arguments and the text output of every command. Each handler builds the JSON first and words the text
    from it. `error.rs` is every failure: an exit code and a payload that says what to do. The advice must hold over MCP too,
    so it names no command-line flag that a tool lacks.
  - `project.rs` — `Source` picks what to read (`--kb`, `IKB_PATH`, `kb` in `iceberg.toml`, else the text project) and
    opens it anew for each request. Call `Kb::readable` before a read: a line that cannot be read may be the one that hides a
    record. `Config::is_kb_file` decides which files hold records, on disk and in git alike.
  - `reads.rs`, `check.rs` — what the CLI and the MCP server share. `spans.rs`, `drift.rs`, `files.rs`, `text.rs` — quotes
    in the prose, stamps, all-or-none writes, and `fmt`, `export` and `render`. The rules on `spans.py`, `drift.py` and
    `_files.py` below hold here too.
  - `loro_store.rs` — reads `.loro` stores, behind the default feature `loro`. A text project must work without it.
  - `mcp.rs` — JSON-RPC by hand over stdio. `view_tools` is what a locked server offers. A new argument there must choose
    only within the view, and `tests/mcp.rs` must send it with and without hidden records.
  - `skills/` — `SKILL.md` and `references/`, built into the program. `tests/skill.rs` runs the commands in order and
    applies every repair in `errors.md`.
- `rust/iceberg-py/` — PyO3 `abi3-py310` bindings (`meridian-iceberg-py`) exposing `iceberg_core` (built by root
  `pyproject.toml` (`meridian-iceberg`) via `maturin`; do not add a separate `rust/iceberg-py/pyproject.toml`).
- `rust/iceberg-wasm/` — `wasm-bindgen` bindings, published to npm as `meridian-iceberg` (the crate itself is not
  published). `build.mjs` embeds the WASM in `dist/`, so one import works in Node and the browser with no loading step.
  `src/types.d.ts` is written by hand: change it with the Rust types it describes.
- `src/iceberg/` — Python package:
  - `schema.py`, `ids.py`, `ops.py`, `dsl.py` — 4-layer IR models, ID grammar, write ops, DSL rendering. `parse_dsl_files`
    reads files; `parse_dsl` reads lines bound for a store and refuses directives.
  - `validator.py` — Python wrapper over `iceberg_core` (`ABI_VERSION` must match Rust).
  - `store.py` — the protocols `KBReader` (what every view and check takes) and `KBStore` (the whole `.loro` surface), snapshots, and the read-only `MapStore` and `TextKBStore`. It never imports `loro` at the top. A line
    `TextKBStore` cannot read is only in `parse_errors`: report those before anything else.
  - `project.py` — where a text project is (`iceberg.toml` or `.git`), its config, and its files at a git revision, read
    from git's objects without touching the checkout. `is_kb_file` decides which files hold records, on disk and in git
    alike: a rule kept in only one of them shows up as records added or removed.
  - `drift.py` — `@reviewed-at` stamps. A chapter's notes are `CHAPTER.md.ikb`, and a stamp anywhere else counts for
    nothing. A stamp says the notes were reviewed, never that they are complete: word no output as if it did.
  - `markdown.py` — `--format md` briefs and the `file:line` diagnostic line. A brief is given records that are already
    projected and may show nothing else.
  - `store_loro.py` — `LoroKBStore` (pinned `loro==1.21.3`) and `MemoryKBStore`, behind the `[loro]` extra; `_staging.py`
    turns their write ops into records, and `_store_format.py` encodes them. A store with another `schema_version` is refused. Two ways in for `.loro` bytes:
    `commit_loro_bytes` is a write and checks the author and `expected_frontier` under the lock; `import_loro_bytes` is
    live replication between peers already trusted, and checks neither. A store file must be named `*.loro`
    (`store_path`), because its branch folder is named from the stem.
  - `_ancestry.py` — the merge base, from which versions each side has taken in. Compare versions of different branches
    only as Loro version vectors, never by ordinal or by which branch was merged last. A version whose file is missing or
    behind has an unknown history, not an empty one: the merge stops if that could change the base.
  - `projections.py`, `projection_types.py`, `slices.py` — author/POV/reader projections and
    bounded slices (zero-leak guarantees). A Thread nags (`open_setups`)
    only when its `commitment` is `promised`. `needs_plant` and `readiness` read the whole plan: a page or story
    cutoff would remove what they look for. A slice returns at most 15 records, so filter before `_bounded`, never after.
    `what_knows` is cut from `project_pov`, so it can never show more than `ikb pov`.
  - `redaction.py` — what a content-rating ceiling keeps. A new persisted field must be classified
    here (`RATING_RULES`) and in `projections._PUBLIC_FIELDS`, or restricted views drop it.
  - `spans.py` — `verify-spans`: whether each quote is still in the prose. Doc IDs are root-relative; absolute, `..`, hidden
    and symlink-escaping paths are refused. Anything that cannot be checked fails rather than passing. A quote is found
    wherever it moved to.
  - `_files.py`, `_locks.py` — all-or-none file writes for `fmt` and `stamp`. `stamp` reads and writes under
    `exclusive_dir_lock` (`flock` on the folder on POSIX; `.iceberg.lock` via `msvcrt.locking` on Windows); keep the read inside it.
  - `mermaid.py` — `to_mermaid`, from one projected snapshot; the errors it marks come from validating that snapshot alone.
  - `service/` (`_common.py`, `reads.py`, `text.py`, re-exported from `service/__init__.py`)
    and `cli.py` (one handler per command, attached via `set_defaults(handler=...)`) — service layer and the
    `ikb`/`iceberg` CLI. `resolve_kb` picks the source: the `.loro` file that `--kb` or `IKB_PATH` names, else the text
    project. Open it with `open_reader`, which refuses a project with an unreadable line, since a dropped line may be the
    one that hides a record; `check` uses `open_project` and reports such lines first. `text.py` holds what only a
    text project does. `fmt` keeps each record exactly as written, because an `@allow` hash covers that. Reads through a projection share `ScopeArgs`. `find` searches the projected nodes only.
  - `errors.py` — every failure as an exit code and a payload that leads with `advice`. Raise
    `IcebergServiceError(..., advice=, valid_options=)`; the CLI and the `read` MCP profile both render it with `describe`.
  - `mcp_server.py` — FastMCP server (`[mcp]` extra): the `read` profile, and the separate locked `pov-read` server.
    A pov lock offers no `ikb_recall`: a record in full shows the author's verdict on a belief. The Rust server also
    offers `ikb_slice` and `ikb_mermaid` under a lock, over the projected view.
  - `skills/` — `SKILL.md` and `references/`, shipped in the wheel and printed by `iceberg skill show`. Tests run
    its commands in order and apply every repair in `errors.md` to a text project, and compare `schema.md` with the models and the validator.
- `mars.toml` and `skills/ikb/SKILL.md` — Mars package manifest and thin experimental `/ikb` workflow skill (setup,
  `kb/` coexistence, POV/secret boundaries, error triage) that delegates version-matched CLI mechanics to
  `ikb skill show` (`src/iceberg/skills/`).
- `spec/` — TLA+/TLC formal protocol specification (`LoroKBStore.tla` and its small nested and visibility configurations, `run_tlc.sh`, and
  mutations that must fail). A change to merging or to the trust gate goes in the model too.
- `tests/` — pytest suite and the validator parity fixtures.

## Merging text, and Meridian Flow

Meridian Flow edits `*.ikb` files as `LoroText`. A record is one line that stands on its own, so edits to different
records merge cleanly; two edits to one line can leave a broken line or a repeated ID, which `ikb check` reports at its
`file:line`. Keep it so: no record may span lines or depend on the order of lines. The `[loro]` store is for merging
whole records (`LoroMap`) under the validator. A text project on disk needs neither.

## Invariants

- **Zero ML dependencies.** `pyproject.toml` and `uv.lock` must never pull in `torch`,
  `transformers`, `vllm`, `spacy`, `numpy`, `pyarrow`, `scikit-learn`, `pydantic-ai`, etc.
- **Loro pin.** Keep `loro==1.21.3`, and `loro` in `rust/Cargo.lock`, aligned with downstream consumers (`meridian-flow`,
  `writing-assistant`).
- **Rust/Python ABI parity.** `iceberg.ABI_VERSION` and `iceberg_core.abi_version()` must match;
  schema or rule changes in `rust/iceberg-core` require matching updates in `src/iceberg/` and
  `tests/fixtures/v06_validator_parity_fixtures.json`, which both the Rust and the Python tests read.
- **Diagnostic codes.** Every rule emits a code from `rust/iceberg-core/src/codes.rs`
  (`iceberg_core.diagnostic_codes()` lists them); `_staging.py` and `store_loro.py` add their own.
  Each `rule_id` needs a section in both copies of `skills/references/errors.md` that names all its codes and repairs one;
  the store's own share the last section of the Python copy.
- **POV is deny-by-default.** A Fact or Thread enters a character's view because it is `common`, they know it, or it is
  `local` and theirs to guess at. A belief that is `unaware`, `believes_false` or `misremembers` never brings its target
  in, and its label is the author's verdict: POV text renders a stance (`certain`), not `knows_true`.
- **A record holds from the latest of its dates** (`page_floor`, `story_floor` in `store.py`), its own and those of what it
  cites. In a restricted view cut at a page or story time, one with no date is left out, except `common` Facts and the
  entities something visible leads to. A new reference that dates a record goes in `_rests_on`.
- **Restricted views reveal nothing by omission.** They never hold a `hot_note` Fact, and nothing they return may vary
  with hidden records, `budget` and `truncated` included. A field that can hold a record ID, inside a tag too, goes
  through `ref` in `projections.py`, never into `_PUBLIC_FIELDS`. A span names a chapter, so it is left
  out unless its quote is shown: only a reader with `include_quotes` sees one, the first span of a record that is itself
  dated by the page. Later spans may come from later chapters.
- **A `pov-read` server's callers are the ones it hides things from.** No tool, parameter, schema or error may name the
  lock, take a view, page or branch, or differ because of a hidden record. Frontiers and change cursors are dropped,
  since they move on hidden writes. Locks and the rating ceiling are refused on the `read` profile, whose callers choose their own view.
- **Loro raises a bare `BaseException` on bytes it cannot decode.** Wrap imports in `store_loro.decoding`.
- **WASM cleanliness.** `iceberg-core` must compile cleanly for `--target wasm32-unknown-unknown`.
- **Optional extras stay optional.** Importing `iceberg` or running core CLI/store/validator paths
  must not require `fastmcp`, and nothing a text project does may require `loro` (CI runs it without). Import
  `store_loro` inside the function that needs it.

## Build & Verify

```bash
# Rust + WASM
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-cli --no-default-features

# npm package
(cd rust/iceberg-wasm && npm ci && npm run build && npm test)

# TLA+ / TLC protocol model checking
./spec/run_tlc.sh

# Python (dev env with [mcp,loro])
uv sync --group dev
uv run pytest

# Release wheel (bundles iceberg + iceberg_core)
uv run maturin build --release
```

## Pull Requests

Merge a PR yourself once it is reviewed and CI passes; don't leave it waiting on Jimmy.

## Releasing

`.github/workflows/release.yml` publishes one version to PyPI, crates.io and npm when a `v*` tag is pushed. It builds and
tests everything, then waits for approval on the `release` environment. Published versions are permanent: never push a tag
or approve a run without Jimmy's go-ahead.

1. In a PR, set the version in `rust/Cargo.toml` (`[workspace.package]`; the crates and the Python package read it) and
   run `cargo update --manifest-path rust/Cargo.toml --workspace`. In `rust/iceberg-wasm`, run
   `npm version X.Y.Z --no-git-tag-version`, and update `[package].version` in `mars.toml`. `STORE_SCHEMA_VERSION` in `store.py` is the file format, not the release.
2. After the merge, tag that commit on `main` `vX.Y.Z` and push the tag.
3. Approve the run on GitHub. If a publish fails, rerun the failed jobs: a version already up is skipped.

Run the workflow by hand on a branch to build and test without publishing. Each registry trusts this repository and the
file name `release.yml`, so renaming it breaks publishing.

## Roadmap

- **Staging order.** `Event.staging_pos` is stored, but no view, slice or rule reads it yet.
