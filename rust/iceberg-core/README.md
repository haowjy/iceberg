# meridian-iceberg-core

The validator behind [Meridian Iceberg](https://github.com/haowjy/iceberg), which keeps a long story consistent. It
takes characters, places, events, facts and who knows what as small linked JSON records, and reports the ones that
contradict each other.

- `validate_raw_maps` checks a whole knowledge base.
- `validate_transaction` compares two versions and says which errors the change introduced.
- `parse_dsl_files` reads records from `*.ikb` text and fenced `ikb` blocks in Markdown, with the line each came from.
- `apply_allows` sets aside the warnings an `@allow` line suppresses, until a record it names changes.
- `project_snapshot` keeps only the records that an author, one character or a reader may see. `build_world_packet`,
  `find_records` and `to_mermaid` read such a view, so none of them shows that a record is hidden.
- `run_slice` answers one question, such as which setups are still open or what depends on an event, from the
  author's records or from such a view.
- `render_dsl` writes records back as Line-DSL, and `render_project_markdown` writes a whole project as a page for its
  author, with a link and a quote for every source.
- `plan_merge` merges two branches from a common base and lists the conflicts.
- `skill_help`, `lookup_schema`, and `lookup_error` return targeted sections of the embedded `schema.md` and
  `errors.md` guides.

It is pure Rust, does no I/O and compiles to `wasm32-unknown-unknown`. The command line and MCP server are in
`meridian-iceberg-cli`.

```rust
use iceberg_core::{validate_raw_maps, Pack, RawKbMaps};

let mut kb = RawKbMaps::default();
kb.nodes.insert(
    "e:meet".into(),
    r#"{"id": "e:meet", "kind": "Event", "summary": "They meet", "location_id": "p:hall"}"#.into(),
);

let report = validate_raw_maps(&kb, Pack::Fiction, None, None, None);
assert_eq!(report.diagnostics[0].rule_id, "R1_DANGLING_REF"); // there is no p:hall
```

Every rule and how to repair it is in
[errors.md](https://github.com/haowjy/iceberg/blob/main/rust/iceberg-core/docs/errors.md).

## License

Apache-2.0
