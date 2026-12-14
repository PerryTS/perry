// R-ITER-FIRST-LIVE fixture: iteration start past leading tombstones, exact JS order semantics.
function churnMap(cap: number, steps: number): string {
  const m = new Map<string, number>();
  let h = 0;
  for (let i = 0; i < steps; i++) {
    m.set("k" + i, i);
    if (m.size > cap) {
      const k = m.keys().next().value as string;
      h = (h * 31 + k.length + Number(k.slice(1))) | 0;
      m.delete(k);
    }
  }
  const first = [...m.keys()].slice(0, 3).join(",");
  return `map cap=${cap} size=${m.size} h=${h} first=${first}`;
}
function churnSet(cap: number, steps: number): string {
  const s = new Set<number>();
  let h = 0;
  for (let i = 0; i < steps; i++) {
    s.add(i * 3);
    if (s.size > cap) {
      const v = s.values().next().value as number;
      h = (h * 31 + v) | 0;
      s.delete(v);
    }
  }
  return `set cap=${cap} size=${s.size} h=${h} first=${[...s].slice(0, 3).join(",")}`;
}
for (const c of [1, 7, 100, 1000, 5000]) { console.log(churnMap(c, 30000)); console.log(churnSet(c, 30000)); }

// Front tombstones, then a re-added key goes to the end; entries/values/forEach all agree.
const m = new Map<number, string>();
for (let i = 0; i < 64; i++) m.set(i, "v" + i);
for (let i = 0; i < 20; i++) m.delete(i);
m.delete(30);
m.set(5, "again");
console.log("keys", [...m.keys()].join(","));
console.log("entries", [...m.entries()].slice(0, 3).map(([k, v]) => k + "=" + v).join(";"), [...m.values()].slice(-2).join(","));
const fe: number[] = [];
m.forEach((_v, k) => fe.push(k));
console.log("forEach", fe.join(","));

// A live iterator across front deletes and a compaction: keeps its place.
const m2 = new Map<number, number>();
for (let i = 0; i < 64; i++) m2.set(i, i);
const it = m2.keys();
const got: number[] = [];
for (let i = 0; i < 30; i++) got.push(it.next().value as number);
for (let i = 0; i < 45; i++) m2.delete(i);
m2.set(100, 100); m2.set(3, 3);
let r = it.next();
while (!r.done) { got.push(r.value as number); r = it.next(); }
console.log("live iter", got.slice(28).join(","));

// for-of: delete the current and the next entry, append while small: appends are visited.
const m3 = new Map<number, number>();
for (let i = 0; i < 48; i++) m3.set(i, i);
const seen: number[] = [];
let nn = 1000;
for (const [k] of m3) {
  seen.push(k);
  m3.delete(k); m3.delete(k + 1);
  if (nn < 1004) m3.set(nn++, 0);
}
console.log("for-of", seen.join(","), m3.size);

// Set twin: live iterator and for-of with front deletes.
const s = new Set<number>();
for (let i = 0; i < 64; i++) s.add(i);
const sit = s.values();
const sg: number[] = [];
for (let i = 0; i < 10; i++) sg.push(sit.next().value as number);
for (let i = 0; i < 40; i++) s.delete(i);
s.add(7);
for (const v of sit) sg.push(v);
console.log("set iter", sg.join(","));
const s2 = new Set<number>([1, 2, 3, 4, 5, 6, 7, 8]);
const s2seen: number[] = [];
for (const v of s2) { s2seen.push(v); s2.delete(v); if (v < 4) s2.add(v + 100); }
console.log("set for-of", s2seen.join(","), s2.size);
// clear then reuse
const m4 = new Map<number, number>();
for (let i = 0; i < 10; i++) m4.set(i, i);
for (let i = 0; i < 4; i++) m4.delete(i);
m4.clear(); m4.set(42, 1); m4.set(43, 2);
console.log("clear", [...m4.keys()].join(","), m4.keys().next().value);
