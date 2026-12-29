// The namespace's tag beside exports named "Module", `default` and `then`,
// and the tag of a namespace that is itself an export (`export * as`).
import * as ns from "./fixtures/namespace_tag/names.ts";
import def, { Module, inner } from "./fixtures/namespace_tag/names.ts";

const tag: any = Symbol.toStringTag;
{
  const t = (ns as any)[Symbol.toStringTag];
  console.log(t || "falsy", t === ns.Module, ns.Module, ns.default, ns.then(), def, Module);
}
{
  const t = (ns.inner as any)[Symbol.toStringTag];
  const u = (inner as any)[tag];
  console.log(t || "falsy", u || "falsy", ns.inner === inner, inner.deep);
  if (u) console.log("inner has a tag"); else console.log("inner has no tag");
}
console.log(Object.keys(ns).join(), Object.keys(inner).join());
const seen: string[] = [];
for (const k in ns) seen.push(k);
console.log(seen.join());
const copy: any = { ...ns };
const ct = copy[Symbol.toStringTag];
console.log(ct || "no tag on a copy", Object.getOwnPropertySymbols(copy).length, copy.Module);
for (const k of Reflect.ownKeys(ns)) {
  const v = (ns as any)[k];
  console.log(typeof k, typeof v, typeof k === "symbol" ? v : "");
}
console.log(Object.prototype.toString.call(ns), Object.prototype.toString.call(inner));
