// A key read past the end of another array is `undefined`: a store under it
// names no element, whatever the value is.
function plain(freq: Uint32Array, sym: Uint8Array, words: Uint32Array, n: number): void {
  for (let i = 0; i < n; i++) freq[sym[i]] = words[i] + 1;
}
function whole(freq: Uint32Array, sym: Uint8Array, words: Uint32Array, n: number): void {
  for (let i = 0; i < n; i++) freq[sym[i]] = (words[i] + 1) >>> 0;
}
function signed(freq: Int32Array, sym: Uint8Array, words: Uint32Array, n: number): void {
  for (let i = 0; i < n; i++) freq[sym[i]] = words[i] | 0;
}
function counted(freq: Uint32Array, sym: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) freq[sym[i]]++;
}
function held(freq: Uint32Array, sym: Uint8Array, words: Uint32Array, n: number): number {
  let k = 0;
  for (let i = 0; i < n; i++) { k = sym[i]; freq[k] = words[i] + 1; }
  return k;
}
function masked(freq: Uint32Array, sym: Uint8Array, words: Uint32Array, n: number): number {
  let h = 5;
  for (let i = 0; i < n; i++) { h = (h ^ words[i & 3]) >>> 0; freq[sym[i]] = h; }
  return h;
}
const sym = new Uint8Array([3, 1, 2, 3]);
const words = new Uint32Array([10, 20, 4294967295, 40]);
function show(label: string, a: Uint32Array | Int32Array, more: unknown = ""): void {
  console.log(label, a.join(), Object.keys(a).length, String((a as unknown as Record<string, unknown>)["undefined"]), more);
}
for (const n of [0, 4, 5, 9]) {
  const f = (): Uint32Array => new Uint32Array(6).fill(7);
  const a = f(); plain(a, sym, words, n); show("plain " + n, a);
  const b = f(); whole(b, sym, words, n); show("whole " + n, b);
  const c = new Int32Array(6).fill(7); signed(c, sym, words, n); show("signed " + n, c);
  const d = f(); counted(d, sym, n); show("counted " + n, d);
  const e = f(); const k = held(e, sym, words, n); show("held " + n, e, k);
  const g = f(); const h = masked(g, sym, words, n); show("masked " + n, g, h);
}
