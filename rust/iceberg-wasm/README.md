# meridian-iceberg

The validator behind [Meridian Iceberg](https://github.com/haowjy/iceberg), which keeps a long story consistent. It
takes characters, places, events, facts and who knows what as small linked JSON records, and reports the ones that
contradict each other. This package is the Rust validator compiled to WebAssembly.

```sh
npm install meridian-iceberg
```

```js
import { validate } from "meridian-iceberg";

const { diagnostics } = validate({
  nodes: {
    "e:meet": JSON.stringify({ id: "e:meet", kind: "Event", summary: "They meet", location_id: "p:hall" }),
  },
});

diagnostics[0].rule_id; // "R1_DANGLING_REF": there is no p:hall
diagnostics[0].advice; // what to change
```

| Function | What it does |
|---|---|
| `validate(kb, options?)` | Checks a whole knowledge base |
| `validateTransaction(before, after, options?)` | Says which errors a change introduced |
| `planMerge(base, target, branch, options?)` | Merges two branches and lists the conflicts |
| `parseDslFiles(files)` | Reads records from `[path, text]` pairs: `.ikb` files, hidden `<!-- ikb` blocks, and visible fenced `ikb` blocks in `.md` files (with paragraph `passages`) |
| `stripComments(text)` | Removes HTML comments from Markdown, leaving what a blind reader or publisher sees |
| `paragraphs(text)` | Extracts reader-visible paragraphs with real line ranges and hashes |
| `queryPassage(files, file, line?, options?)` | Author-only: lists records on `file` or `file:line` and those one step away with relations and `file:line` |
| `applyAllows(diagnostics, kb, allows)` | Sets aside the warnings an `@allow` line suppresses |
| `projectPov(kb, charId, options?)` | Returns only the records one character may know of |
| `projectReader(kb, page, options?)` | Returns only the records a reader has been shown by a page |
| `findRecords(kb, key, query, options?)` | Searches the records of one view |
| `runSlice(kb, slice, target?, options?)` | Answers one author's question, such as which setups are still open |
| `toMermaid(kb, key, options?)` | Draws one view as a Mermaid diagram |
| `renderProjectMarkdown(kb, sourceTexts?, passages?)` | Writes the whole project as Markdown for its author, secrets included, with links and quotes |
| `diagnosticCodes()` | Lists every rule and code |
| `skillHelp(topic)` | Returns a section of the schema or error repair guide (`"schema:Event"`, `"errors:epistemic-leak-secret"`) |
| `abiVersion()` | The validator's format version |

A `key` says who is looking: `{ mode: "author" }`, `{ mode: "pov", pov_char_id }` or `{ mode: "reader", as_of_page }`. A
view leaves out what it hides without a trace: asking for a hidden record fails exactly like asking for one that does
not exist. `runSlice` and `renderProjectMarkdown` are for the author only.

A knowledge base is up to eight maps (`nodes`, `edges`, `deliveries`, `sayings`, `plays`, `beliefs`, `reader`, `signals`) from record ID to the
record as a JSON string. Field and option names are the same as in the Rust crate and CLI. TypeScript types are
included.

It works in browsers and in Node 22.12 or later, with `import` or `require`. The WebAssembly is embedded, so there is
nothing to load first; it adds about 1.1 MB compressed to a bundle. A page with a content security policy must allow
`'wasm-unsafe-eval'`. Hosts that forbid compiling WebAssembly at run time, such as Cloudflare Workers, can't use it.

The native CLI (`ikb`) and MCP server are in
[`meridian-iceberg-cli`](https://crates.io/crates/meridian-iceberg-cli) (also distributed as a binary wheel on
[PyPI](https://pypi.org/project/meridian-iceberg/)). Every rule and how to repair it is in
[errors.md](https://github.com/haowjy/iceberg/blob/main/rust/iceberg-core/docs/errors.md).

## License

Apache-2.0
