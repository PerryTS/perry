// Deletes, re-adds and lookups with keys of every kind, each checked against a plain list.
let seed = 7; const rnd = (n: number) => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n;
const pool: any[] = [];
for (let i = 0; i < 40; i++) pool.push("k" + i, "a long key of the map " + i, "ü" + i, i, i + 0.5, { i }, Symbol("s" + i), BigInt(i), -i);
pool.push("", "a", "ab", "abcde", "abcdef", NaN, 0, -0, undefined, null, true, false, "1", "-1");
const join = (a: string, b: string) => a + b;
const copy = (k: any) => typeof k === "string" ? join(k.slice(0, k.length >> 1), k.slice(k.length >> 1)) : k;
let out = 0;
for (let round = 0; round < 60; round++) {
  const m = new Map<any, any>(), model: [any, any][] = []; const size = 1 + rnd(round < 30 ? 12 : 200);
  const at = (k: any) => model.findIndex(([x]) => Object.is(x, k) || (x === k));
  for (let j = 0; j < 800; j++) {
    const k = copy(pool[rnd(Math.min(pool.length, size * 2))]), i = at(k), op = rnd(10);
    if (op < 4) { const v = rnd(2) ? { j } : "v" + j; m.set(k, v); if (i < 0) model.push([Object.is(k, -0) ? 0 : k, v]); else model[i][1] = v; }
    else if (op < 7) { const r = m.delete(k); if (r !== (i >= 0)) throw new Error("delete " + String(k)); if (i >= 0) model.splice(i, 1); }
    else if (op < 9) { if (m.get(k) !== (i < 0 ? undefined : model[i][1])) throw new Error("get " + String(k)); if (m.has(k) !== i >= 0) throw new Error("has"); }
    else if (rnd(60) === 0) { m.clear(); model.length = 0; }
    else if (rnd(3) === 0) { let n = 0; for (const [a, b] of m) { if (!Object.is(a, model[n][0]) || b !== model[n][1]) throw new Error("order"); n++; } if (n !== model.length) throw new Error("size"); }
    if (m.size !== model.length) throw new Error("size " + m.size + " " + model.length);
  }
  out = (out * 31 + m.size) % 1000003;
}
const live = new Map<string, number>(); for (const k of ["a", "b", "c", "d"]) live.set(k, 1);
const seen: string[] = []; for (const [k] of live) { seen.push(k); if (k === "a" && seen.length < 3) { live.delete("b"); live.delete("a"); live.set("a", 2); live.set("e", 3); } }
console.log(out, seen.join());
