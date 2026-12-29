// A module namespace's own %Symbol.toStringTag% is the String "Module", not
// writable, not enumerable, not configurable (ECMA-262 28.3.1, 10.4.6).
import * as m from "./fixtures/namespace_tag/dep.mjs";
import * as fs from "node:fs";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const tag = Symbol.toStringTag;

console.log(m[Symbol.toStringTag]);
{
  const t = m[Symbol.toStringTag];
  console.log(t || "falsy", typeof t, t === "Module", t ?? "nullish", t === undefined);
  if (t) console.log("has a tag"); else console.log("no tag");
  console.log(m[Symbol.toStringTag] || "falsy direct");
}
{
  const t = m[tag];
  console.log(t || "falsy", t ? t.length : -1);
}
const keys = [];
for (const k in m) keys.push(k);
console.log("forin", keys.join());
console.log("keys", Object.keys(m).join(), Object.getOwnPropertyNames(m).join());
console.log("spread", Object.keys({ ...m }).join(), Object.getOwnPropertySymbols({ ...m }).length);
console.log("symbols", Object.getOwnPropertySymbols(m).length, Object.getOwnPropertySymbols(m)[0] === tag);
console.log("reflect", Reflect.get(m, tag), Reflect.has(m, tag), tag in m, Reflect.ownKeys(m).map(String).join());
const d = Object.getOwnPropertyDescriptor(m, tag);
const dv = d.value;
console.log("desc", dv || "falsy", d.writable, d.enumerable, d.configurable);
try {
  console.log("delete", delete m[tag]);
} catch (e) {
  console.log("delete throws", e instanceof TypeError);
}
console.log("reflect delete", Reflect.deleteProperty(m, tag), m[tag]);
try {
  m[tag] = "x";
  console.log("write no throw", m[tag]);
} catch (e) {
  console.log("write throws", e instanceof TypeError, m[tag]);
}
console.log("reflect set", Reflect.set(m, tag, "y"), m[tag]);
try {
  Object.defineProperty(m, tag, { value: "z" });
  console.log("define no throw", m[tag]);
} catch (e) {
  console.log("define throws", e instanceof TypeError, m[tag]);
}
{
  const t = m[Symbol.toStringTag];
  console.log("after the writes", t || "falsy");
}
console.log("tostr", Object.prototype.toString.call(m), String(Object.getPrototypeOf(m)));
{
  const t = fs[Symbol.toStringTag];
  console.log("fs", t, t || "falsy", Object.prototype.toString.call(fs));
  const rfs = require("node:fs");
  const u = rfs[Symbol.toStringTag];
  console.log("require fs", u, u || "falsy", rfs === fs);
}
const dyn = await import("./fixtures/namespace_tag/dep.mjs");
{
  const t = dyn[Symbol.toStringTag];
  console.log("dyn", t || "falsy", dyn === m);
  if (t) console.log("has a tag"); else console.log("no tag");
}
const dfs = await import("node:fs");
{
  const t = dfs[Symbol.toStringTag];
  console.log("dyn fs", t || "falsy");
}
