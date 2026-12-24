// Object.create(null) and setPrototypeOf(o, null): the member read gives undefined, the call throws TypeError.
const log = [];
function k() { log.push("arg"); return "a"; }
const a = Object.create(null); a.a = 1;
const b = { a: 1 }; Object.setPrototypeOf(b, null);
const c = { a: 1 };
for (const o of [c, a, b]) {
  try { console.log(o.hasOwnProperty(k())); } catch (e) { console.log(e instanceof TypeError ? "TE" : "other"); }
}
const d = { a: 1 };
const e = { a: 2 };
Object.setPrototypeOf(e, { hasOwnProperty() { return "proto-own"; } });
for (const o of [d, e]) console.log(o.hasOwnProperty("a"));
console.log(log.join(","));
