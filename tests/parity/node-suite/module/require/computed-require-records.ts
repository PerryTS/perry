// The CommonJS loader's records: a require cycle, `module.children`, the
// record a computed require of a `.json` gets in `require.cache`, a deleted
// cache key then a fresh load, two computed requires of different files,
// and a missing optional module in try/catch.
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const base = (f: string | undefined) => (f === undefined ? "none" : f.slice(f.lastIndexOf("/") + 1));
const at = (p: string) => require.resolve("./fixtures/cjsl4/" + p);

const a = require("./fixtures/cjsl4/a.cjs");
console.log("cycle:", a.name, a.bName, a.bSawA);
const recA = require.cache[at("a.cjs")]!;
const recB = require.cache[at("b.cjs")]!;
console.log("a record:", recA.loaded, recA.exports === a, recA.children.map((c) => base(c.filename)).join(","));
console.log("b record:", recB.loaded, base(recB.parent?.filename), recB.children.map((c) => base(c.filename)).join(","));

const load = require("./fixtures/cjsl4/loader.cjs");
const names = ["data1.json", "data2.json"];
const d1 = load(names[0]);
const d2 = load(names[1]);
console.log("computed:", d1.v, d1.tag, d2.v, d2.list.length, d1 === load(names[0]), d1 !== d2);
const keys = Object.keys(require.cache)
  .filter((k) => k.includes("cjsl4"))
  .map((k) => base(k))
  .sort();
console.log("cache keys:", keys.join(","));
const r1 = require.cache[at("data1.json")]!;
const r2 = require.cache[at("data2.json")]!;
console.log("json records:", r1.loaded, r1.exports === d1, r2.exports === d2, r1 !== r2, base(r1.filename));
console.log("json parents:", base(r1.parent?.filename), base(r2.parent?.filename));
const loaderRec = require.cache[at("loader.cjs")]!;
console.log("loader children:", loaderRec.children.map((c) => base(c.filename)).join(","));

delete require.cache[at("data1.json")];
const d1b = load(names[0]);
console.log("after delete:", d1b !== d1, d1b.v, require.cache[at("data1.json")]!.exports === d1b);

let opt: unknown;
try {
  opt = load("missing-" + names.length + ".cjs");
} catch (e) {
  opt = (e as { code?: string }).code;
}
console.log("optional:", opt);
