// A store under a key that can be `undefined`: key first, then value, each once.
type Any = any;
const own = (a: Any): string => Object.keys(a).filter((k) => !/^\d+$/.test(k)).map((k) => `${k}=${String(a[k])}`).join() || "-";
const big = 4294967000;
const show = (name: string, i: number, out: Any, src: Any, log: Any) => console.log(name, i, out.join(), own(out), src.join(), String(log));
function keyWritesValue(perm: Uint8Array, i: number) { const out = new Uint32Array(4), src = new Uint32Array([big, big + 1]); out[(src[0] = 9, perm[i])] = src[0] + 1; show("key writes the array", i, out, src, 0); }
function keyWritesLocal(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let r = 1; out[(r = big, perm[i])] = src[0] + r; out[perm[(r++, i)]] = src[1] + r; show("key writes the variable", i, out, src, r); }
function keyUpdates(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let k = i; out[perm[k++]] = src[0] + k; out[perm[--k]] = src[1] - k; show("key updates", i, out, src, k); }
function sharedBuffer(perm: Uint8Array, i: number) { const b = new ArrayBuffer(16), out = new Uint32Array(b), src = new Uint32Array(b); src.fill(big); out[perm[i]] = src[perm[0]] + 1; out[perm[i]] = src[perm[0]] + 1; show("shared buffer", i, out, src, 0); }
function sharedBytes(perm: Uint8Array, i: number) { const b = new ArrayBuffer(16), out = new Uint8Array(b), src = new Uint32Array(b); src.fill(big); out[perm[i]] = src[0] + src[1]; out[perm[i]] = src[0] + src[1]; show("shared bytes", i, out, src, 0); }
function self(perm: Uint8Array, i: number) { const out = new Uint32Array([big, big, 1, 2]); out[perm[i]] = out[perm[0]] + out[0]; out[out[i + 2]] = out[0] + 7; show("the array itself", i, out, out, 0); }
function valueCalls(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let n = 0; const f = (): number => { n++; return big; }; out[perm[i]] = src[0] + f(); show("value calls", i, out, src, n); }
function valueAssigns(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let n = 0; out[perm[i]] = src[0] + (n += 3); out[perm[i]] = (src[1] = big + 5) + 1; show("value assigns", i, out, src, n); }
function valueUpdates(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let n = 0; out[perm[i]] = src[0] + n++; out[perm[i]] = src[1]++ + 1; out[perm[i]] = --src[0] + n; show("value updates", i, out, src, n); }
function valueReads(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let n = 0; const o = { get v() { n++; return big; } }; out[perm[i]] = src[0] + o.v; show("value has a getter", i, out, src, n); }
function valueConverts(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); let n = 0; const o: Any = { valueOf() { n++; return big; } }; out[perm[i]] = src[0] + (o | 0); out[perm[i]] = src[0] - o; show("value converts", i, out, src, n); }
function valueMisses(perm: Uint8Array, i: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1]); out[perm[i]] = src[i + 2] + 1; out[perm[i]] = src[perm[i]] - 1; show("value misses", i, out, src, 0); }
function loop(perm: Uint8Array, n: number) { const out = new Int32Array(4), src = new Uint32Array([big, big + 1, 5, 6]); let r = 0; for (let j = 0; j < n; j++) { out[perm[j]] = src[j & 3] + r; r += 3; } show("loop", n, out, src, r); }
const perm = new Uint8Array([1, 3, 0, 7]);
for (const f of [keyWritesValue, keyWritesLocal, keyUpdates, sharedBuffer, sharedBytes, self, valueCalls, valueAssigns, valueUpdates, valueReads, valueConverts, valueMisses, loop]) for (const i of [0, 1, 3, 4, 9]) f(perm, i);
export {};
