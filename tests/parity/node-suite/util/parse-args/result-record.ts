import { parseArgs } from "node:util";

const r: any = parseArgs({ args: ["--a", "p"], options: { a: { type: "boolean" } }, allowPositionals: true });
console.log("proto:", Object.getPrototypeOf(r) === Object.prototype);
console.log("keys:", Object.keys(r).join(","));
console.log("tokens in:", "tokens" in r, Object.prototype.hasOwnProperty.call(r, "tokens"));
console.log("json:", JSON.stringify(r));
console.log("desc:", JSON.stringify(Object.getOwnPropertyDescriptor(r, "values")));
console.log("spread:", JSON.stringify({ ...r }));
r.extra = 1;
console.log("extra:", Object.keys(r).join(","));
delete r.values;
console.log("deleted:", Object.keys(r).join(","), "values" in r);

const t: any = parseArgs({ args: ["--a", "p"], options: { a: { type: "boolean" } }, allowPositionals: true, tokens: true });
console.log("tokens keys:", Object.keys(t).join(","));
console.log("tokens json:", JSON.stringify(t.tokens));

const u: any = parseArgs({ args: [] });
u.tokens = [1];
console.log("late tokens:", Object.keys(u).join(","), JSON.stringify(u));

const w: any = parseArgs({ args: ["--a", "--b=1", "--b=2", "x"], options: { a: { type: "boolean" }, b: { type: "string", multiple: true }, d: { type: "string", default: "z" } }, allowPositionals: true });
console.log("values proto null:", Object.getPrototypeOf(w.values) === null, "toString" in w.values, w.values.hasOwnProperty);
console.log("values keys:", Object.keys(w.values).join(","), JSON.stringify(w.values));
