import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

process.chdir(import.meta.dirname);
rmSync("pkg", { recursive: true, force: true });
execFileSync(
  "npx",
  ["wasm-pack", "build", "--release", "--no-pack", "--target", "bundler", "--out-name", "iceberg"],
  { stdio: "inherit" },
);

rmSync("dist", { recursive: true, force: true });
mkdirSync("dist");
cpSync("pkg/iceberg_bg.js", "dist/iceberg_bg.js");
cpSync("pkg/iceberg.d.ts", "dist/index.d.ts");
const wasm = readFileSync("pkg/iceberg_bg.wasm").toString("base64");
writeFileSync("dist/wasm.js", `export default "${wasm}";\n`);
const glue = readFileSync("pkg/iceberg.js", "utf8");
writeFileSync(
  "dist/index.js",
  `import * as bindings from "./iceberg_bg.js";
import wasm from "./wasm.js";

const bytes = Uint8Array.from(atob(wasm), (c) => c.charCodeAt(0));
const { exports } = new WebAssembly.Instance(new WebAssembly.Module(bytes), {
  "./iceberg_bg.js": bindings,
});
bindings.__wbg_set_wasm(exports);
exports.__wbindgen_start();

${glue.slice(glue.indexOf("export {"))}`,
);
