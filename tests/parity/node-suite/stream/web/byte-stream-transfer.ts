// WHATWG byte streams transfer the buffer behind a view (TransferArrayBuffer):
// enqueue(chunk), BYOB read(view), respond(n) and respondWithNewView(view)
// detach the program's view, and the values handed out are views over the
// transferred buffer at the same byteOffset, with the same buffer byteLength.
// A pooled Buffer, a SharedArrayBuffer-backed view and a zero-length or
// detached view are refused with Node's errors.
const log = (...a: unknown[]) => console.log(...a);
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
function attempt(label: string, f: () => void) {
  try {
    f();
    log(label, "ok");
  } catch (e: any) {
    log(label, e.name, e.code, e.message);
  }
}

async function enqueueDetaches() {
  let ctl: any;
  const rs = new ReadableStream({ type: "bytes", start(c) { ctl = c; } } as any);
  const v = new Uint8Array([1, 2, 3, 4]);
  ctl.enqueue(v);
  log("enqueue", v.length, v.byteLength, v.buffer.byteLength, v[0]);
  const sub = new Uint8Array(new ArrayBuffer(8), 2, 3);
  sub.set([7, 8, 9]);
  ctl.enqueue(sub);
  log("enqueue sub", sub.length, sub.byteOffset, sub.buffer.byteLength);
  const i16 = new Int16Array([1, 2]);
  ctl.enqueue(i16);
  log("enqueue i16", i16.length, i16.byteLength);
  attempt("enqueue detached", () => ctl.enqueue(v));
  attempt("enqueue zero-length", () => ctl.enqueue(new Uint8Array(0)));
  attempt("enqueue at end", () => ctl.enqueue(new Uint8Array(new ArrayBuffer(4), 4)));
  const pooled = Buffer.from("hi");
  const neighbour = Buffer.from("there");
  attempt("enqueue pooled", () => ctl.enqueue(pooled));
  log("pooled kept", pooled.toString(), neighbour.toString());
  const sab = new Uint8Array(new SharedArrayBuffer(4));
  try {
    ctl.enqueue(sab);
  } catch (e: any) {
    log("enqueue shared", e.name, e.code);
  }
  const r = rs.getReader();
  for (let i = 0; i < 3; i++) {
    const { value } = await r.read();
    log("read", value!.constructor.name, Array.from(value!), value!.byteOffset, value!.buffer.byteLength);
  }
  r.releaseLock();
}

async function byobReadDetaches() {
  let req: any;
  const rs = new ReadableStream({ type: "bytes", pull(c: any) { req = c.byobRequest; } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const mine = new Uint8Array(4);
  const p = r.read(mine);
  log("after read(view)", mine.length, mine.byteLength, mine.buffer.byteLength);
  await tick();
  const view = req.view;
  log("request view", view.byteOffset, view.byteLength, view.buffer.byteLength, view.buffer === mine.buffer);
  view[0] = 0x41;
  view[1] = 0x42;
  req.respond(2);
  log("after respond", view.byteLength);
  const { value } = await p;
  log("respond value", value.constructor.name, Array.from(value), value.byteOffset, value.buffer.byteLength);
}

async function respondWithNewViewDetaches() {
  let req: any;
  const rs = new ReadableStream({ type: "bytes", pull(c: any) { req = c.byobRequest; } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const p = r.read(new Uint8Array(new ArrayBuffer(10), 2, 6));
  await tick();
  attempt("other buffer", () => req.respondWithNewView(new Uint8Array(2)));
  const nv = new Uint8Array(req.view.buffer, req.view.byteOffset, 2);
  nv.set([5, 6]);
  req.respondWithNewView(nv);
  log("after respondWithNewView", nv.length, nv.byteLength);
  const { value } = await p;
  log("new view value", Array.from(value), value.byteOffset, value.buffer.byteLength);
}

async function enqueueFillsPendingRead() {
  let ctl: any;
  const rs = new ReadableStream({ type: "bytes", start(c) { ctl = c; } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const mine = new Uint16Array(4);
  const p = r.read(mine);
  ctl.enqueue(new Uint8Array([1, 0, 2, 0, 3, 0]));
  const { value } = await p;
  log("enqueue value", value.constructor.name, Array.from(value), value.buffer.byteLength, mine.byteLength);
  const queued = new Uint8Array(3);
  ctl.enqueue(new Uint8Array([9, 8, 7, 6, 5]));
  const second = await r.read(queued);
  log("queued value", Array.from(second.value), queued.byteLength, second.value.buffer.byteLength);
  const pooled = Buffer.from("abcd");
  await r.read(pooled).then(
    () => log("read pooled ok"),
    (e: any) => log("read pooled", e.name, e.code, e.message),
  );
  const detached = new Uint8Array(4);
  structuredClone(detached.buffer, { transfer: [detached.buffer] });
  await r.read(detached).then(
    () => log("read detached ok"),
    (e: any) => log("read detached", e.name, e.code, e.message),
  );
}

async function closedReadSettlesOverTransfer() {
  const rs = new ReadableStream({ type: "bytes", start(c: any) { c.close(); } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  const mine = new Uint8Array(4);
  const { done, value } = await r.read(mine);
  log("closed value", done, value.constructor.name, value.byteLength, value.buffer.byteLength, mine.byteLength);
}

await enqueueDetaches();
await byobReadDetaches();
await respondWithNewViewDetaches();
await enqueueFillsPendingRead();
await closedReadSettlesOverTransfer();

// Values that are no view, and a view over shared memory.
for (const bad of ["x", new ArrayBuffer(8), {}, 1, null, new Uint8Array(new SharedArrayBuffer(2))]) {
  let ctl: any;
  const rs = new ReadableStream({ type: "bytes", start(c) { ctl = c; } } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  await r.read(bad).catch((e: any) => log("read", e.name, e.code, e.message));
  r.read(new Uint8Array(8));
  attempt("respondWithNewView", () => ctl.byobRequest.respondWithNewView(bad));
}
