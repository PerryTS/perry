// Keys that can be `undefined`, by the form of the key.
type Any = any;
const own = (a: Any): string => Object.keys(a).filter((k) => !/^\d+$/.test(k)).map((k) => `${k}=${String(a[k])}`).join() || "-";
class Holder { k: number = 1; at(u: Uint8Array, i: number): number { return u[i]; } }
const read = (u: Uint8Array, i: number): number => u[i];
const forms: Record<string, (a: Int32Array, u: Uint8Array, f: Float64Array, v: Uint32Array, i: number) => void> = {
  read: (a, u, f, v, i) => { a[u[i]] = v[0] + 1; },
  float: (a, u, f, v, i) => { a[f[i]] = v[0] + 1; },
  local: (a, u, f, v, i) => { const k = u[i]; a[k] = v[0] + 1; },
  let: (a, u, f, v, i) => { let k = 0; k = u[i]; a[k] = v[0] + 1; },
  loop: (a, u, f, v, i) => { for (let j = i; j < i + 2; j++) { const k = u[j]; a[k] = v[0] + j; } },
  loopRead: (a, u, f, v, i) => { for (let j = i; j < i + 2; j++) a[u[j]] = v[0] + j; },
  nested: (a, u, f, v, i) => { a[u[u[i]]] = v[0] + 1; },
  call: (a, u, f, v, i) => { a[read(u, i)] = v[0] + 1; },
  method: (a, u, f, v, i) => { a[new Holder().at(u, i)] = v[0] + 1; },
  field: (a, u, f, v, i) => { const h = new Holder(); h.k = u[i]; a[h.k] = v[0] + 1; },
  condition: (a, u, f, v, i) => { a[i > 0 ? u[i] : 2] = v[0] + 1; },
  nullish: (a, u, f, v, i) => { a[u[i] ?? 4] = v[0] + 1; },
  or: (a, u, f, v, i) => { a[u[i] || u[i + 1]] = v[0] + 1; },
  and: (a, u, f, v, i) => { a[1 && u[i]] = v[0] + 1; },
  comma: (a, u, f, v, i) => { a[(i++, u[i])] = v[0] + 1; },
  assign: (a, u, f, v, i) => { let k = 0; a[k = u[i]] = v[0] + k; },
  array: (a, u, f, v, i) => { const n = [1, 2, 3]; a[n[i]] = v[0] + 1; },
  plus: (a, u, f, v, i) => { a[u[i] + 1] = v[0] + 1; },
  half: (a, u, f, v, i) => { a[u[i] / 2] = v[0] + 1; },
  rest: (a, u, f, v, i) => { a[u[i] % 5] = v[0] + 1; },
  floor: (a, u, f, v, i) => { a[Math.floor(u[i] / 2)] = v[0] + 1; },
  negate: (a, u, f, v, i) => { a[-u[i]] = v[0] + 1; },
  unary: (a, u, f, v, i) => { a[+u[i]] = v[0] + 1; },
  bits: (a, u, f, v, i) => { a[u[i] | 0] = v[0] + 1; },
  parsed: (a, u, f, v, i) => { a[Number(u[i])] = v[0] + 1; },
  destructured: (a, u, f, v, i) => { const [k = 3] = [u[i]]; a[k] = v[0] + 1; },
  parameter: (a, u, f, v, i) => { const put = (k: number): void => { a[k] = v[0] + 1; }; put(u[i]); put(f[i]); },
};
const bytes = new Uint8Array([3, 1, 2]), floats = new Float64Array([2, 0.5, NaN]), words = new Uint32Array([4294967295]);
for (const [name, run] of Object.entries(forms)) for (const i of [0, 1, 2, 3, 9]) { const a = new Int32Array(5).fill(7); run(a, bytes, floats, words, i); console.log(name, i, a.join(), own(a)); }
export {};
