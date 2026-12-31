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
| `parseDslFiles(files)` | Reads records from `[path, text]` pairs: `.ikb` files and fenced `ikb` blocks in `.md` files |
| `applyAllows(diagnostics, kb, allows)` | Sets aside the warnings an `@allow` line suppresses |
| `diagnosticCodes()` | Lists every rule and code |
| `abiVersion()` | The validator's format version |

A knowledge base is up to six maps (`nodes`, `edges`, `deliveries`, `beliefs`, `reader`, `signals`) from record ID to the
record as a JSON string. Field and option names are the same as in the Python and Rust packages. TypeScript types are
included.

It works in browsers and in Node 22.12 or later, with `import` or `require`. The WebAssembly is embedded, so there is
nothing to load first; it adds about 610 KB compressed to a bundle. A page with a content security policy must allow
`'wasm-unsafe-eval'`. Hosts that forbid compiling WebAssembly at run time, such as Cloudflare Workers, can't use it.

Storage, the command line and the MCP server are in the
[Python package](https://pypi.org/project/meridian-iceberg/). Every rule and how to repair it is in
[errors.md](https://github.com/haowjy/iceberg/blob/main/src/iceberg/skills/references/errors.md).

## License

Apache-2.0
