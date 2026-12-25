// WHATWG Streams transfer the buffer of the view they are given
// (TransferArrayBuffer): `enqueue(view)`, a BYOB `read(view)` and
// `respondWithNewView(view)`. When that view is a `subarray` of a typed
// array, the typed array itself is detached too (one data block, ECMA-262
// 25.1.3.5): length 0, every read `undefined`, every store dropped.
function sum(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function sum8(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function make(n: number): Uint32Array { const a = new Uint32Array(n); for (let i = 0; i < n; i++) a[i] = i + 1; return a; }
function make8(n: number): Uint8Array { const a = new Uint8Array(n); for (let i = 0; i < n; i++) a[i] = 1; return a; }
function report(tag: string, a: Uint32Array): void {
  a[4] = 7;
  console.log(tag, a.length, a[3], a[4], sum(a, 8));
}
function report8(tag: string, a: Uint8Array): void {
  a[4] = 7;
  console.log(tag, a.length, a[3], a[4], sum8(a, 8));
}
function controller(): any {
  let c: any;
  new ReadableStream({ type: "bytes", start(x: any) { c = x; } } as any);
  return c;
}
function enqueue(n: number): void {
  const a = make(n);
  console.log("before", sum(a, 8));
  controller().enqueue(a.subarray(1, 3));
  report("enqueue " + n, a);
}
function enqueueNamed(n: number): void {
  const a = make(n);
  const v = a.subarray(1, 3);
  controller().enqueue(v);
  report("enqueue named " + n, a);
  console.log(v.length);
}
function enqueueKeyed(n: number): void {
  const a = make(n);
  const k = ["en", "queue"].join("");
  controller()[k](a.subarray(1, 3));
  report("enqueue keyed " + n, a);
}
function enqueueViewOfView(n: number): void {
  const a = make(n);
  controller().enqueue(a.subarray(1, 7).subarray(1, 3));
  report("enqueue view of view " + n, a);
}
async function byobRead(n: number): Promise<void> {
  const t = make8(n);
  const rs: any = new ReadableStream({ type: "bytes", pull(c: any) { const v = c.byobRequest.view; v[0] = 7; c.byobRequest.respond(1); } } as any);
  const r = rs.getReader({ mode: "byob" });
  const p = r.read(t.subarray(1, 5));
  report8("byob read " + n, t);
  const q = await p;
  console.log("byob value", q.value.length, q.value[0], q.value.byteOffset);
}
async function withNewView(n: number): Promise<void> {
  const w = make8(n);
  const rs: any = new ReadableStream({
    type: "bytes",
    pull(c: any) {
      const v = c.byobRequest.view;
      const nv = new Uint8Array(v.buffer, v.byteOffset, 1);
      nv[0] = 5;
      c.byobRequest.respondWithNewView(nv.subarray(0, 1));
    },
  } as any);
  const r = rs.getReader({ mode: "byob" });
  const q = await r.read(w.subarray(2, 6));
  report8("new view " + n, w);
  console.log("new view value", q.value.length, q.value[0], q.value.byteOffset);
}
async function main(): Promise<void> {
  for (const n of [8, 1500]) {
    enqueue(n); enqueueNamed(n); enqueueKeyed(n); enqueueViewOfView(n);
    await byobRead(n * 4);
    await withNewView(n * 4);
  }
}
main();
export {};
