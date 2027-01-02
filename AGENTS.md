# Iceberg

A plain-text compiler for story facts (`v0.7`): a linter for contradictions and drift, and a zero-leak POV engine, over
`.ikb` files. Pure Rust workspace (`meridian-iceberg-core`, `meridian-iceberg-cli`, and `meridian-iceberg-wasm`), shipped as
the native `ikb` binary (GitHub Releases, crates.io, and PyPI via `maturin` `bindings = "bin"`), a Rust crate,
and an npm WebAssembly package.

The author and the agent edit the text; Iceberg checks it. The CLI and the MCP server write no records and no prose — Iceberg never writes to a Markdown chapter. Only `fmt` updates `.ikb` files, and `render --out` writes a new rendered page to read. There is no backward compatibility: an older format is refused, not migrated.

## Layout

- `rust/iceberg-core/` — pure Rust library (`meridian-iceberg-core`): Line-DSL parser, validator, transaction gate, 3-way
  merge planner, projections, slices, Mermaid diagrams, and Markdown rendering.
  Must remain `wasm32-unknown-unknown` clean (no OS filesystem/threading dependencies).
  - `docs.rs` and `docs/` (`schema.md`, `errors.md`) — single source of truth for the schema and error repair guides,
    with deterministic filtered lookups (`lookup_schema`, `lookup_error`, `resolve_help`, `skill_help`, `schema_topics` derived from `NODE_KINDS`) shared by `ikb skill show`,
    the `read` MCP `ikb_help` tool, and WASM `skillHelp`.
  - `prose.rs` — single CommonMark-backed (`pulldown-cmark`) reading of a Markdown file (`parse_markdown`, `strip_comments`,
    `paragraphs`, `resolve_span`): HTML comments, case-insensitive hidden `<!-- ikb` blocks, visible fenced `ikb` blocks,
    reader-visible text with exact byte/line maps, paragraphs, and whitespace-normalized quote resolution. Literal code is
    never a record and is never stripped; an unclosed comment hides the rest.
  - `dsl.rs` — the only Line-DSL parser, for `*.ikb` text, hidden `<!-- ikb ... -->` comments, and visible fenced `ikb` blocks of `.md` files.
    Reads `prose::parse_markdown`, keeps its index in `ParseResult.documents`, attaches hidden records without explicit `spans`
    to the first paragraph with text after their comment, and checks syntax, header/body conflicts, intervals and duplicate IDs.
    A new field that holds a record ID goes in the `record_refs!` table in `schema.rs` (it generates `Record::visit_refs` and `is_id_field`), or an NFD spelling of it dangles and `passage` won't walk it.
  - `passage.rs` — `ParseResult::attachments` resolves all spans and crossed paragraphs for edit notes and `query_passage`.
    The author sees records on `file` or `file:line`,
    then records one step away (walking `Record::visit_refs` over the parsed `Snapshot`) and each record's own `file:line`, capped at `MAX_LIMIT`.
  - `allow.rs` — `@allow` hashes and suppression. The hash covers records as written, so reading and formatting must not fill in
    defaults, and a new warning must list what it rests on in `witness_ids`, which `refs` is matched against.
  - `schema.rs` — every record type, typed, plus single-source descriptors: `Record::audience` (`Story`, `Telling`, `Editorial`), `PUBLIC_NODE_KINDS`, `Record::visit_refs`, non-empty `Targets`, and bounded `Distance` (`1..=5`). Fields are in the order a brief lists them.
  - `snapshot.rs`, `redaction.rs`, `projections.rs`, `slices.rs`, `mermaid.rs`, `dsl_render.rs`, `markdown.rs` — views,
    redaction, bounded slices (`Slice::spec` owns group, audience, whole-plan cutoffs, target kind, and summaries, driving both `slices.rs` and `mcp.rs`), unified record dating (`body_page`, `own_dates`, `placed_page` in `snapshot.rs`), diagrams, and rendering over `RawKbMaps`.
    A new field stays out of a restricted or redacted view until `View::public` and `redaction::body` list it: both
    fill the rest with `..Default::default()`, so do not copy a record there with `..x`.
  - `parts.rs` — what each `Part` of the outline holds. A Part's contents follow from page numbers, so no record lists
    them. It derives joins between siblings and follows questions across the outline.
  - `schemes.rs` — steps and roles in each storyline. The scheme slice keeps the largest ordered set of distinct steps, with one occurrence per step.
  - `parallels.rs` — comparisons of particular records by side and page, with gaps and spoken lines. The dependency walk in `refactor.rs` crosses a comparison once.
  - `reading.rs` — the author’s `tales`, `wants`, `expectations` and `needs` slices. A guess does not disclose its target. Use `reader_knows` for disclosures and `believes` for characters.
  - `refactor.rs` — unified dependency walk and the author-only `without` and `problems` slices (what falls, is shaken,
    is left hanging, and which `keep` records are touched; where open `Problem`s and `rationalizes` workarounds meet).
    Link counts only know what was written down; neither slice scores prose or recommends deletion.
  - `markdown.rs` also has `render_project_markdown`, the whole project in words with a link and a passage for every
    span. It is the author's view and shows every secret.
- `rust/iceberg-cli/` — the `ikb` program (`meridian-iceberg-cli`).
  It holds the file and git access that `iceberg-core` must not have.
  - `cli.rs` — arguments and text output of every command. Each handler builds the JSON first and words the text from it.
    `error.rs` is every failure: an exit code and a payload that says what to do. The advice must hold over MCP too,
    so it names no command-line flag that a tool lacks.
  - `project.rs` — `find_root` and `Project::open` read a project folder's `.ikb` files and fenced `ikb` blocks anew for
    each request. Call `Project::readable` before a read: a line that cannot be read may be the one that hides a record.
    `Config::is_kb_file` decides which files hold records, on disk and in git alike: a rule kept in only one of them
    shows up as records added or removed.
  - `reads.rs`, `check.rs` — what the CLI and the MCP server share. `find` searches the projected records only. Restricted
    views (`pov` and `reader`) return only the quote on a span, never anything read from the live file. `check` validates
    explicit span quotes against reader-visible text (`span-quote-missing`, `span-quote-ambiguous`, warnings suppressible
    via `@allow`), refusing absolute, `..`, hidden, and symlink-escaping `doc_id` paths.
  - `files.rs`, `text.rs` — all-or-none `.ikb` file writes for `fmt` (under the project lock), plus `prose`
    (reader-clean Markdown via `iceberg_core::strip_comments`) and `render`. `fmt` touches `.ikb` files only and keeps each
    record exactly as written, because an `@allow` hash covers that.
  - `mcp.rs` — JSON-RPC by hand over stdio. `view_tools` derives its slice menus and descriptions from `Slice::for_mode` and `Slice::spec`. A new argument there
    must choose only within the view, and `tests/mcp.rs` must send it with and without hidden records (testing all 22 slices via `Slice::ALL`).
  - `skills/SKILL.md` — CLI mechanics guide, built into the binary and printed by `ikb skill show` (which also
    serves filtered `schema` and `errors` lookups from `iceberg-core`). `tests/skill.rs` runs the commands in order
    and applies every repair in `rust/iceberg-core/docs/errors.md`.
- `rust/iceberg-wasm/` — `wasm-bindgen` bindings, published to npm as `meridian-iceberg` (the crate itself is not
  published). `build.mjs` embeds the WASM in `dist/`, so one import works in Node and the browser with no loading step.
  `src/types.d.ts` is written by hand: change it with the Rust types it describes.
- `pyproject.toml` — packages `rust/iceberg-cli` as a native binary wheel (`[tool.maturin] bindings = "bin"`, zero Python
  source and zero Python dependencies) for `pip install meridian-iceberg` / `uv tool install meridian-iceberg`.
- `mars.toml` and `skills/ikb/SKILL.md` — Mars package manifest and thin experimental `/ikb` workflow skill (setup,
  `kb/` coexistence, POV/secret boundaries, error triage) that delegates version-matched CLI mechanics to
  `ikb skill show` (`rust/iceberg-cli/skills/`).
- `tests/fixtures/v06_validator_parity_fixtures.json` — shared validator, transaction, DSL, and `@allow` parity fixtures
  read by both `rust/iceberg-core/tests/` and `rust/iceberg-wasm/index.test.mjs`.

## Merging text, and Meridian Flow

Meridian Flow is to run the WASM `meridian-iceberg` package in-app, and does not yet. A record is one line
that stands on its own, so edits to different records merge cleanly; two edits to one line can leave a broken line or a
repeated ID, which `ikb check` reports at its `file:line`. Keep it so: no record may span lines or depend on the order
of lines.

## Invariants

- **WASM cleanliness.** `meridian-iceberg-core` must compile cleanly for `--target wasm32-unknown-unknown` with no OS
  filesystem or threading dependencies.
- **Diagnostic codes.** Every rule emits a code from `rust/iceberg-core/src/codes.rs`. Each `rule_id` needs a section in
  `rust/iceberg-core/docs/errors.md` that names all its codes and repairs one (`tests/skill.rs` enforces it).
- **Parity fixtures.** Schema or rule changes in `rust/iceberg-core` require matching updates in
  `tests/fixtures/v06_validator_parity_fixtures.json`, which both `rust/iceberg-core` and `rust/iceberg-wasm` test.
- **POV is deny-by-default.** A Fact, Constraint or Thread enters a character's view because it is `common`, they know it, or it is
  `local` and theirs to guess at. A belief that is `unaware`, `believes_false`, or `misremembers` never brings its target
  in, and its label is the author's verdict: POV text renders a stance (`certain`), not `knows_true`.
- **A record holds from the latest of its dates** (`page_floor`, `story_floor`), its own and those of what it cites. In
  a restricted view cut at a page or story time, one with no date is left out, except `common` Facts and Constraints, paths between known places and the entities
  something visible leads to. A new reference that dates a record goes in the dependency list (`rests_on`).
- **Restricted views reveal nothing by omission.** A `Want` is visible to its owner unless secret, to everyone if common, or by explicit knowledge; undated wants apply from the start. Keep `from` and all edges involving wants private. Restricted views never hold an `Expectation`, `needs` edge, `Scheme`, `plays`, `Parallel`, `Problem`, `rationalizes` or `counts_against` edge, joint or grounded edge, edge-targeting `Saying`, `style` `Constraint`, `Part` (including `pace`), `Voice`, `Image`, `keep` flag, or `true_in_story`, and nothing they return may vary
  with hidden records, `budget` and `truncated` included. A telling and its non-secret framed records appear only when the viewer witnessed or read the telling (keeping `frame_id`, rewriting a `Voice` `teller` to `"narrator"` in reader views or omitting it in POV, and adding referenced real-world entities node-only so unreached edges never leak). Passing `inside` enters a telling before anything reads the records (clearing that `frame_id` and `true_in_story`, keeping nested tales framed, and carrying over only outer entities); an unseen `inside` fails identically to a missing ID (`NotFoundOrHidden`). In reader views, a `names` `Saying` with `recognized_at > page` hides that person from its `event_id` (and scrubs `target`/`how` on the saying) until that page. A field that can hold a record ID, inside a tag too, must be
  filtered by visibility rather than copied raw. A span names a chapter, so it is left out unless its quote is shown:
  only a reader with `include_quotes` sees one, the first span of a record that is itself dated by the page. Later spans
  may come from later chapters.
- **Slices stay bounded.** A Thread nags (`open_setups`) only when its `commitment` is `promised`. `needs_plant`,
  `readiness`, `shape`, `questions`, `tales`, `scheme`, `wants`, `expectations`, `needs`, `parallels`, `without` and `problems` read the whole plan (a page or story cutoff would remove what they look for). `trace_forward` returns every match within its hop bound unless given a limit. Other slices return at most 15
  records, so filter before bounding, never after. `what_knows` is cut from `project_pov`, so it can never show more than
  `ikb pov`.
- **A `pov-read` MCP server's callers are the ones it hides things from.** No tool, parameter, schema, or error may name
  the lock, take a view or page, or differ because of a hidden record. A `pov` lock offers no `ikb_recall` (a
  record in full shows the author's verdict on a belief); it offers `ikb_find`, `ikb_pov`, `ikb_slice`, and `ikb_mermaid`
  over the locked view. Locks and the rating ceiling are refused on the `read` profile, whose callers choose their own view.

## Build & Verify

```bash
# Rust workspace (fmt, clippy, tests, wasm target, packaging)
cargo fmt --manifest-path rust/Cargo.toml --all --check
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path rust/Cargo.toml
cargo check --manifest-path rust/Cargo.toml -p meridian-iceberg-core --target wasm32-unknown-unknown
cargo package --locked --manifest-path rust/Cargo.toml -p meridian-iceberg-core -p meridian-iceberg-cli

# npm WASM package
(cd rust/iceberg-wasm && npm ci && npm run build && npm test)

# PyPI native binary wheel & sdist
uvx --from 'maturin>=1.7,<2' maturin build --release
uvx --from 'maturin>=1.7,<2' maturin sdist
```

## Pull Requests

Merge a PR yourself once it is reviewed and CI passes; don't leave it waiting on Jimmy.

## Releasing

`.github/workflows/release-on-main.yml` cuts a release commit (`release: v<version>` with a `Release-Trigger:` trailer),
tags it, and dispatches `.github/workflows/release.yml` whenever a PR merges to `main`:

- `release:patch` or `release:stable` → next stable patch (`vX.Y.(Z+1)`)
- `release:minor` → next stable minor (`vX.(Y+1).0`)
- `release:major` → next stable major (`v(X+1).0.0`)
- `release:rc` (or missing, conflicting, or unknown `release:*` label) → next RC (`vX.Y.Z-rc.N`, safe default)
- `release:skip` (or a direct push with no PR, or `release:skip` in the commit message) → skip release

It computes the next version from `v*` tags, runs preflight (`cargo fmt --check`, `cargo clippy`, `cargo test --locked`,
`wasm32-unknown-unknown` check, and `rust/iceberg-wasm` build + tests), bumps `rust/Cargo.toml`,
`rust/iceberg-cli/Cargo.toml`, `rust/iceberg-wasm/package.json` + `package-lock.json`, `mars.toml`, and `rust/Cargo.lock`,
pushes the release commit and tag, and dispatches `release.yml -f tag=v<version>`. Reruns are idempotent via
`Release-Trigger:` and existing `v*` tags.

`.github/workflows/release.yml` publishes one version to PyPI, crates.io (`meridian-iceberg-core`, then
`meridian-iceberg-cli`), npm (`--tag next` for `-rc.` tags), and GitHub Releases (`--prerelease` for `-rc.` tags) when
dispatched with a `tag` input or when a `v*` tag is pushed directly. It builds and tests everything, then waits for
approval on the `release` environment. Published versions are permanent: never push a tag or approve a run without
Jimmy's go-ahead.

For a manual/backfill release:

1. In a PR, set the version in `rust/Cargo.toml` (`[workspace.package]`; the crates and the PyPI wheel read it), update
   the `meridian-iceberg-core` version pin in `rust/iceberg-cli/Cargo.toml`, and run
   `cargo update --manifest-path rust/Cargo.toml --workspace`. In `rust/iceberg-wasm`, run
   `npm version X.Y.Z --no-git-tag-version`, and update `[package].version` in `mars.toml`.
2. After the merge, tag that commit on `main` `vX.Y.Z` (or `vX.Y.Z-rc.N`) and push the tag (or dispatch
   `gh workflow run release.yml --ref main -f tag=vX.Y.Z`).
3. Approve the run on GitHub. If a publish fails, rerun the failed jobs: a version already up is skipped.

Run `release.yml` by hand on a branch with no `tag` input to build and test without publishing. Each registry trusts this
repository and the file name `release.yml`, so renaming it breaks publishing.

## Roadmap

- **Staging order.** `Event.staging_pos` is stored, but no view, slice, or rule reads it yet.
