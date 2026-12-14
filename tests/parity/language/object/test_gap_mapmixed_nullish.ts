// @ts-nocheck
// MAPMIXED: a Map beside primitives (undefined, null, a string, a number) and a literal: primitives keep the generic call.
const m = new Map();
const lit = { get(k) { return "lit:" + k; }, set(k, v) { return "lit-set"; } };
const rs = [m, undefined, "str", null, 5, lit, m];
const KK = ["k0", "k1", "k2"];
const out = [];
for (let i = 0; i < rs.length * 2; i++) {
  const r = rs[i % rs.length];
  try {
    const x = r.set(KK[i % 3], i);
    out.push(x === m ? "m" : String(x), String(r.get(KK[(i + 1) % 3])));
  } catch (e) {
    out.push(e instanceof TypeError ? "TypeError" : "other:" + e);
  }
}
console.log(out.join(","));
// The same receivers with constant arguments.
const m2 = new Map();
const rs2 = [m2, undefined, "str", null, 5, lit, m2];
const out2 = [];
for (let i = 0; i < rs2.length; i++) {
  const r = rs2[i];
  try {
    const x = r.set("c", 7);
    out2.push(x === m2 ? "m2" : String(x), String(r.get("c")), String(r.has("c")));
  } catch (e) {
    out2.push(e instanceof TypeError ? "TypeError" : "other:" + e);
  }
}
console.log(out2.join(","));
// Map | nullish only (the shape the chess app has).
let seen = 0;
function look(x, k) { try { return x.get(k); } catch (e) { seen++; return e.constructor.name; } }
const mm = new Map([["a", 1]]);
console.log(look(mm, "a"), look(undefined, "a"), look(null, "a"), look(mm, "b"), seen);
