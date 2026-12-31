# Iceberg

Standalone 4-layer multilingual story-graph IR (`v0.7`) kept in plain `.ikb` files, an optional Loro CRDT store, Rust/WASM validator,
PyO3 extension, CLI (`ikb` / `iceberg`), bounded formal checks, and FastMCP server.

## Layout

- `rust/iceberg-core/` — pure Rust validator (`meridian-iceberg-core`), transaction gate, and 3-way merge planner.
  Must remain `wasm32-unknown-unknown` clean (no OS filesystem/threading dependencies).
  - `dsl.rs` — the only Line-DSL parser, for `*.ikb` text and fenced `ikb` blocks of `.md` files. It checks syntax,
    header/body conflicts, intervals and duplicate IDs; the record schema is the validator's and the models' to check.
    A new field that holds a record ID goes in `ID_FIELDS`, or an NFD spelling of it dangles.
  - `allow.rs` — `@allow` hashes and suppression. The hash covers records as written, so a text store must not fill in
    defaults, and a new warning must list what it rests on in `witness_ids`, which `refs` is matched against.
- `rust/iceberg-py/` — PyO3 `abi3-py310` bindings (`meridian-iceberg-py`) exposing `iceberg_core` (built by root
  `pyproject.toml` (`meridian-iceberg`) via `maturin`; do not add a separate `rust/iceberg-py/pyproject.toml`).
- `rust/iceberg-wasm/` — `wasm-bindgen` bindings, published to npm as `meridian-iceberg` (the crate itself is not
  published). `build.mjs` embeds the WASM in `dist/`, so one import works in Node and the browser with no loading step.
  `src/types.d.ts` is written by hand: change it with the Rust types it describes.
- `src/iceberg/` — Python package:
  - `schema.py`, `ids.py`, `ops.py`, `dsl.py` — 4-layer IR models, ID grammar, write ops, DSL rendering. `parse_dsl_files`
    reads files; `parse_dsl` reads lines bound for a store and refuses directives, `formal_spec` and `locked_hashes`.
  - `validator.py` — Python wrapper over `iceberg_core` (`ABI_VERSION` must match Rust).
  - `store.py` — the protocols `KBReader` ⊂ `KBWriter` ⊂ `BranchingStore` ⊂ `KBStore` (annotate with the narrowest that
    fits), snapshots, and the read-only `MapStore` and `TextKBStore`. It never imports `loro` at the top. A line
    `TextKBStore` cannot read is only in `parse_errors`: report those before anything else.
  - `project.py` — where a text project is (`iceberg.toml` or `.git`), its config, and its files at a git revision, read
    from git's objects without touching the checkout. `is_kb_file` decides which files hold records, on disk and in git
    alike: a rule kept in only one of them shows up as records added or removed.
  - `drift.py` — `@reviewed-at` stamps. A chapter's notes are `CHAPTER.md.ikb`, and a stamp anywhere else counts for
    nothing. A stamp says the notes were reviewed, never that they are complete: word no output as if it did.
  - `markdown.py` — `--format md` briefs and the `file:line` diagnostic line. A brief is given records that are already
    projected and may show nothing else.
  - `store_loro.py` — `LoroKBStore` (pinned `loro==1.21.3`) and `MemoryKBStore`, behind the `[loro]` extra; `_staging.py`
    turns their write ops into records. Two ways in for `.loro` bytes:
    `commit_loro_bytes` is a write and checks the author and `expected_frontier` under the lock; `import_loro_bytes` is
    live replication between peers already trusted, and checks neither. A store file must be named `*.loro`
    (`store_path`), because its branch folder is named from the stem.
  - `_ancestry.py` — the merge base, from which versions each side has taken in. Compare versions of different branches
    only as Loro version vectors, never by ordinal or by which branch was merged last. A version whose file is missing or
    behind has an unknown history, not an empty one: the merge stops if that could change the base.
  - `projections.py`, `projection_types.py`, `slices.py` — author/POV/reader projections and
    bounded slices (zero-leak guarantees). A Thread nags (`open_setups`, `is_open_thread`, `stalled_chapters`)
    only when its `commitment` is `promised`. `needs_plant` and `readiness` read the whole plan: a page or story
    cutoff would remove what they look for. A slice returns at most 15 records, so filter before `_bounded`, never after.
  - `redaction.py` — what a content-rating ceiling keeps. A new persisted field must be classified
    here (`RATING_RULES`) and in `projections._PUBLIC_FIELDS`, or restricted views drop it.
  - `spans.py` — prose ↔ KB links: `verify-spans`, sidecar stamps, `splice`, rename preview, `verify-agency`.
    Doc IDs are root-relative; absolute, `..`, hidden and symlink-escaping paths are refused for reads
    and writes. Anything that cannot be checked fails rather than passing. A stamp never decides a span's status.
    A quote is found wherever it is, except in speech a `speak_for:` contract locks: there the offsets are part of
    what the author confirmed. `stamps.json` is for `.loro` stores only.
    `splice` and stamp updates read and write under `exclusive_dir_lock` (`flock` on the folder on POSIX; `.iceberg.lock` via `msvcrt.locking` on Windows); keep the read inside it.
  - `clusters/` — cluster indexing and bounded retrieval tools.
  - `viz_api/` — visualization/export API (including Mermaid & ACH projections).
  - `service/` (`_common.py`, `writes.py`, `reads.py`, `branches.py`, `prose.py`, `text.py`, re-exported from `service/__init__.py`)
    and `cli.py` (one handler per command, attached via `set_defaults(handler=...)`) — service layer and the
    `ikb`/`iceberg` CLI. `resolve_kb` picks the source: the `.loro` file that `--kb` or `IKB_PATH` names, else the text
    project. Open it with `open_reader`, which refuses a project with an unreadable line, since a dropped line may be the
    one that hides a record; `check` uses `open_project` and reports such lines first. `text.py` holds what only a
    text project does. `fmt` keeps each record exactly as written, because an `@allow` hash covers that. Reads through a projection share `ScopeArgs`; writes that take
    `branch` and `commit_ctx` go through `_context` or `_pinned`, which refuse a mismatch. `dismantle_scaffolding` asks the validator
    what a teardown leaves dangling, so a new checked reference needs no change there.
  - `errors.py` — every failure as an exit code and a payload that leads with `advice`. Raise
    `IcebergServiceError(..., advice=, valid_options=)`; the CLI and the open MCP profiles both render it with `describe`.
  - `mcp_server.py` — FastMCP server (`[mcp]` extra): the nested `compact`, `author` and `full` profiles, and the
    separate `pov-read` server. Over a text project a profile keeps only its reading tools (`_READS`).
  - `skills/` — `SKILL.md` and `references/`, shipped in the wheel and printed by `iceberg skill show`. Tests run
    its commands in order and apply every repair in `errors.md` to a `.loro` store, and compare `schema.md` with the models and the validator.
  - `formal/` — bounded formal verification (`schema.py`, `executor.py` have no solver deps;
    `asp_compiler.py`, `z3_sidecar.py`, `runner.py` require `[formal]` extra). See
    `src/iceberg/formal/.context/CONTEXT.md`.
  - `migrate_v04_to_v05.py` — one-way migration from v0.4.1 SQLite/JSONL stores; despite its name it writes the
    current `.loro` schema. It re-hashes a formal rule only when the rule still means what the author confirmed;
    otherwise it suspends it.
  - `migrate_loro.py`, `_store_format.py` — `iceberg migrate --from-v06 OLD.loro NEW.loro`, or `--from-v05` with
    `[--default-commitment promised|ambient]`, copies a store nothing is writing to onto a new path. History stays in
    its old encoding, and the store converts an old checkout in memory. Rule findings are reported and do not fail it; a
    record v0.7 cannot represent does.
- `mars.toml` and `skills/ikb/SKILL.md` — Mars package manifest and thin experimental `/ikb` workflow skill (setup,
  `kb/` coexistence, POV/secret boundaries, error triage) that delegates version-matched CLI mechanics to
  `ikb skill show` (`src/iceberg/skills/`).
- `spec/` — TLA+/TLC formal protocol specification (`LoroKBStore.tla` and its small nested and visibility configurations, `run_tlc.sh`, and
  mutations that must fail). A change to merging or to the trust gate goes in the model too.
- `tests/` — pytest suite and fixtures (`fixtures/familiar_media_pd/`, validator parity fixtures).

## Merging text, and Meridian Flow

Meridian Flow edits `*.ikb` files as `LoroText`. A record is one line that stands on its own, so edits to different
records merge cleanly; two edits to one line can leave a broken line or a repeated ID, which `ikb check` reports at its
`file:line`. Keep it so: no record may span lines or depend on the order of lines. The `[loro]` store is for merging
whole records (`LoroMap`) under the validator. A text project on disk needs neither.

## Invariants

- **Zero ML dependencies.** `pyproject.toml` and `uv.lock` must never pull in `torch`,
  `transformers`, `vllm`, `spacy`, `numpy`, `pyarrow`, `scikit-learn`, `pydantic-ai`, etc.
- **Loro pin.** Keep `loro==1.21.3` aligned with downstream consumers (`meridian-flow`,
  `writing-assistant`).
- **Rust/Python ABI parity.** `iceberg.ABI_VERSION` and `iceberg_core.abi_version()` must match;
  schema or rule changes in `rust/iceberg-core` require matching updates in `src/iceberg/` and
  `tests/fixtures/v06_validator_parity_fixtures.json`, which both the Rust and the Python tests read.
- **Diagnostic codes.** Every rule emits a code from `rust/iceberg-core/src/codes.rs`
  (`iceberg_core.diagnostic_codes()` lists them); `_staging.py`, `store_loro.py` and `service/` add their own.
  Each `rule_id` needs a section in `skills/references/errors.md` that names all its codes and repairs one.
- **POV is deny-by-default.** A Fact or Thread enters a character's view because it is `common`, they know it, or it is
  `local` and theirs to guess at. A belief that is `unaware`, `believes_false` or `misremembers` never brings its target
  in, and its label is the author's verdict: POV text renders a stance (`certain`), not `knows_true`.
- **A record holds from the latest of its dates** (`page_floor`, `story_floor` in `store.py`), its own and those of what it
  cites. In a restricted view cut at a page or story time, one with no date is left out, except `common` Facts and the
  entities something visible leads to. A new reference that dates a record goes in `_rests_on`.
- **Restricted views reveal nothing by omission.** They never hold a `hot_note` Fact, and nothing they return may vary
  with hidden records, `budget` and `truncated` included. A field that can hold a record ID, inside a tag too, goes
  through `ref` in `projections.py`, never into `_PUBLIC_FIELDS`. `speak_for:` tags are left out whole. A span names a chapter, so it is left
  out unless its quote is shown: only a reader with `include_quotes` sees one, the first span of a record that is itself
  dated by the page. Later spans may come from later chapters.
- **A `pov-read` server's callers are the ones it hides things from.** No tool, parameter, schema or error may name the
  lock, take a view, page or branch, or differ because of a hidden record. Frontiers and change cursors are dropped,
  since they move on hidden writes. Locks and the rating ceiling are refused on writing profiles, where a caller could
  lower a rating or a fact's visibility.
- **Loro raises a bare `BaseException` on bytes it cannot decode.** Wrap imports in `store_loro.decoding`.
- **WASM cleanliness.** `iceberg-core` must compile cleanly for `--target wasm32-unknown-unknown`.
- **Optional extras stay optional.** Importing `iceberg` or running core CLI/store/validator paths
  must not require `clingo`, `z3-solver`, or `fastmcp`, and nothing a text project does may require `loro` (CI runs it without). Import
  `store_loro` inside the function that needs it.

## Build & Verify

```bash
# Rust + WASM
cargo test --manifest-path rust/Cargo.toml
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown

# npm package
(cd rust/iceberg-wasm && npm ci && npm run build && npm test)

# TLA+ / TLC protocol model checking
./spec/run_tlc.sh

# Python (dev env with [formal,mcp,loro])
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

Still ahead. Both keep the zero-ML and WASM-clean invariants.

- **Formal checks from the CLI.** `iceberg.formal` is a Python API only. A command for it would return exit code 3 when
  a check is inconclusive; the code is reserved and nothing returns it.
- **Staging order.** `Event.staging_pos` is stored, but no view, slice or rule reads it yet.
