// A getter on `transfer` changes a field, a local's length and the list itself.
class Box { v: any = 1; n = 4; }
function direct(): void {
  const b = new Box(); const ta = new Float32Array([1, 2, 3, 4]); const lim = [1, 2, 3, 4];
  const o: any = { get transfer() { b.v = "changed"; b.n = 2; lim.length = 1; return [ta.buffer]; } };
  structuredClone(0, o);
  console.log("direct", typeof b.v, b.v, b.n + 1, lim.length, ta.length, ta[0]);
}
function inherited(): void {
  const b = new Box(); const ta = new Float32Array([1, 2, 3, 4]);
  class O { get transfer() { b.v = { k: 7 }; return new Set([ta.buffer]); } }
  structuredClone(0, new O() as any);
  console.log("inherited", typeof b.v, b.v.k, ta.length);
}
function alias(): void {
  const b = new Box(); const ta = new Float32Array([1, 2, 3, 4]); const f = structuredClone;
  f(0, { get transfer() { b.v = [9]; return [ta.buffer]; } } as any);
  console.log("alias", typeof b.v, b.v.length, b.v[0], ta.length);
}
function iter(): void {
  const b = new Box(); const ta = new Float32Array([1, 2, 3, 4]);
  structuredClone(0, { transfer: { *[Symbol.iterator]() { b.v = null; yield ta.buffer; b.n = 8; } } } as any);
  console.log("iter", b.v, b.n, ta.length);
}
direct(); inherited(); alias(); iter();
