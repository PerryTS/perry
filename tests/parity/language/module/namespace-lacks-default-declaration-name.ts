// A declaration exported as `default` (or under another name) gives the namespace that name only
// (ECMA-262 16.2.1.7.1, 16.2.1.6.2, 10.4.6): the declaration's own name is no key of the namespace.
import * as solo from "./fixtures/ns_default_name/solo.ts";
import * as solo2 from "./fixtures/ns_default_name/solo2.ts";
import * as fn from "./fixtures/ns_default_name/fn.ts";
import * as renamed from "./fixtures/ns_default_name/renamed.ts";
import * as both from "./fixtures/ns_default_name/both.ts";
import * as anon from "./fixtures/ns_default_name/anon.cjs";
import * as main from "./fixtures/ns_default_name/main.cjs";
import Def from "./fixtures/ns_default_name/main.cjs";

const a: any = solo;
console.log(typeof a.Solo, typeof a.default, Object.keys(a).sort().join(","));
const v = a.Solo;
if (typeof v === "function") console.log("fn"); else console.log("not fn");
if (v === undefined) console.log("undefined"); else console.log("defined");
console.log("Solo" in a, new a.default().solo());

const b: any = solo2;
console.log(typeof b.Solo2, typeof b.default, Object.keys(b).sort().join(","));

const c: any = fn;
const h = c.helper;
console.log(typeof h, typeof c.default, c.default(), Object.keys(c).sort().join(","));

const d: any = renamed;
console.log(typeof d.Inner, typeof d.inner, typeof d.Outer, typeof d.outer, d.outer(), new d.Outer().m());
console.log(Object.keys(d).sort().join(","));

const e: any = both;
console.log(typeof e.Both, typeof e.default, e.Both === e.default, Object.keys(e).sort().join(","));

const f: any = anon;
console.log(typeof f.Anon, typeof f.default);

const g: any = main;
console.log(typeof g.Main, typeof g.extra, typeof g.default, g.default === Def);
