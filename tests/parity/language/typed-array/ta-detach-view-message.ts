// A transfer list of `postMessage` detaches the listed buffer; when it is
// the buffer of a `subarray` of a typed array, the typed array is detached
// too (ECMA-262 25.1.3.5: one data block).
function sum(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function make(n: number): Uint32Array { const a = new Uint32Array(n); for (let i = 0; i < n; i++) a[i] = i + 1; return a; }
function post(n: number): void {
  const a = make(n);
  console.log("before", sum(a, 8));
  const ch = new MessageChannel();
  const v = a.subarray(1, 3);
  ch.port1.postMessage(v, [v.buffer] as any);
  a[4] = 7;
  console.log("post " + n, a.length, a[3], a[4], sum(a, 8), v.length);
  ch.port1.close();
  ch.port2.close();
}
post(8);
post(1500);
export {};
