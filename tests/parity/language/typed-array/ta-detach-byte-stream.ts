// parity-skip: perry's byte streams do not transfer the view's buffer yet (the runtime keeps the program's view); the facts already treat these views as detached
// WHATWG Streams: ReadableByteStreamController.enqueue(view),
// ReadableStreamBYOBReader.read(view) and
// ReadableStreamBYOBRequest.respondWithNewView(view) transfer the view's
// buffer (TransferArrayBuffer): the program's view is detached although no
// buffer is named (length 0, every element read `undefined`, every store
// dropped). Each case runs for a view whose elements live inline (8 bytes)
// and one past 4096 bytes.
function report(tag: string, t: Uint8Array | Float64Array) {
  let u = 0, s = 0;
  for (let i = 0; i < 16; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  t[1] = 9;
  console.log(tag, t.length, u, s, t[1]);
}
function enqueue(n: number) {
  const t = new Float64Array(n);
  for (let i = 0; i < n; i++) t[i] = 1;
  const rs = new ReadableStream({ type: "bytes", start(c: any) { c.enqueue(t); c.close(); } } as any);
  report("enqueue " + n * 8, t);
  return rs.cancel();
}
async function byobRead(n: number) {
  const t = new Uint8Array(n);
  for (let i = 0; i < n; i++) t[i] = 1;
  const rs = new ReadableStream({ type: "bytes", pull(c: any) { const v = c.byobRequest.view; v[0] = 7; c.byobRequest.respond(1); } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const p = r.read(t);
  report("byob read " + n, t);
  const q = await p;
  console.log("byob value", q.value.length, q.value[0], q.value.buffer === t.buffer);
}
async function withNewView(n: number) {
  const w = new Uint8Array(n);
  for (let i = 0; i < n; i++) w[i] = 1;
  const rs = new ReadableStream({
    type: "bytes",
    pull(c: any) {
      const v = c.byobRequest.view;
      const nv = new Uint8Array(v.buffer, v.byteOffset, 1);
      nv[0] = 5;
      c.byobRequest.respondWithNewView(nv);
      report("new view " + n, nv);
    },
  } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const q = await r.read(w);
  report("read view " + n, w);
  console.log("filled", q.value.length, q.value[0]);
}
await enqueue(1);
await enqueue(1024);
await byobRead(8);
await byobRead(8192);
await withNewView(8);
await withNewView(8192);
