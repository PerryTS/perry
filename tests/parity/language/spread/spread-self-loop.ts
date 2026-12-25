// A self-spread loop `st = {...st, k: v}` copies the same few keys on every
// step: the copy's width must not grow with the step count. The values, the
// key order and a later plain copy that adds a key (the spread copies share
// one layout) must all read back as in node.

function mix(h: number, v: number): number {
  return (Math.imul(h ^ v, 16777619) + 0x9e3779b9) | 0;
}

interface St {
  inner: { x: number; y: number };
  step: number;
  t: { a: number; b: number };
  z: number;
}

const inner = { x: 1, y: 2 };
let st: St = { inner, step: 0, t: { a: 0, b: 0 }, z: 1 };
let h = 0;
for (let i = 0; i < 20000; i++) {
  st = { ...st, step: i, t: { ...st.t, a: st.t.a + 1 } };
  h = mix(h, st.step + st.t.a);
}
console.log("fixed", h, JSON.stringify(st));

// A tail that adds one of three keys: the key set grows to 7 and stays there.
let g: any = { a: 0, b: 1, c: 2, d: 3 };
for (let i = 0; i < 20000; i++) {
  g = { ...g, ["n" + (i % 3)]: i };
}
console.log("addkey", JSON.stringify(g), Object.keys(g).join(","));

// A plain copy of the loop result, then a key added to it.
const v: any = { ...st };
v.extra = 7;
console.log("copy", JSON.stringify(v), v.extra, Object.values(v).length);
const w: any = { ...g };
w.extra = 8;
w.more = 9;
const forIn: string[] = [];
for (const k in w) forIn.push(k + "=" + String(w[k]));
console.log("copy2", JSON.stringify(w), forIn.join(" "));
