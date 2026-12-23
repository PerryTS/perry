// Byte-stream transfers of buffers that move (above 4096 bytes) and of small
// ones that are copied: the program keeps reading into value.buffer, moves the
// request's buffer away, resizes the result, or keeps other views over it.
const log = (...a: unknown[]) => console.log(...a);
const err = (label: string) => (e: any) => log(label, e.name, e.code, e.message);
function attempt(label: string, f: () => void) {
  try {
    f();
    log(label, "ok");
  } catch (e: any) {
    err(label)(e);
  }
}
const move = (b: ArrayBuffer) => structuredClone(b, { transfer: [b] });
const byob = (pull: (c: any) => void) =>
  (new ReadableStream({ type: "bytes", pull } as any) as any).getReader({ mode: "byob" });

for (const size of [16, 65536]) {
  log("size", size);
  // The source moves the request's buffer away (as to a worker) and answers
  // with a view over the moved buffer.
  {
    const r = byob((c) => {
      const req = c.byobRequest;
      const v = req.view;
      const offset = v.byteOffset;
      const away = move(v.buffer);
      const nv = new Uint8Array(away, offset, 3);
      nv.set([1, 2, 3]);
      req.respondWithNewView(nv);
      log("moved view", v.byteLength, nv.byteLength, away.byteLength);
    });
    await r.read(new Uint8Array(new ArrayBuffer(size), 4, 8)).then(
      ({ value, done }: any) => log("moved and back", done, Array.from(value), value.byteOffset, value.buffer.byteLength),
      err("moved and back"),
    );
  }
  // respond(n) and enqueue after the request's buffer was moved away.
  {
    let ctl: any;
    const r = byob((c) => {
      ctl = c;
    });
    const p = r.read(new Uint8Array(size));
    p.catch(() => {});
    await null;
    const req = ctl.byobRequest;
    const away = move(req.view.buffer);
    attempt("respond after detach", () => req.respond(1));
    attempt("enqueue after detach", () => ctl.enqueue(new Uint8Array([1])));
    log(away.byteLength);
  }
  // A resizable buffer keeps its maxByteLength; a kept view goes empty.
  {
    const rab = new (ArrayBuffer as any)(size, { maxByteLength: size * 2 });
    const mine = new Uint8Array(rab);
    const r = byob((c) => {
      const v = c.byobRequest.view;
      v.fill(5);
      c.byobRequest.respond(4);
      log("kept view", v.length, v[0]);
    });
    await r.read(mine).then(({ value }: any) => {
      const b = value.buffer;
      log("resizable", value.length, b.byteLength, b.resizable, b.maxByteLength, mine.length, rab.byteLength);
      b.resize(size + 8);
      const all = new Uint8Array(b);
      log("grown", all.length, all[0], all[size - 1], all[size], all[size + 7]);
    }, err("resizable"));
  }
  // A DataView and other views over the buffer that moved.
  {
    const ab = new ArrayBuffer(size);
    const dv = new DataView(ab, 2, 8);
    const f64 = new Float64Array(ab);
    const r = byob((c) => {
      const v = c.byobRequest.view;
      new Uint8Array(v.buffer, v.byteOffset, 2).set([0x12, 0x34]);
      c.byobRequest.respond(2);
    });
    await r.read(dv).then(({ value }: any) => {
      log("DataView", value.constructor.name, value.byteLength, value.getUint16(0), f64.length, ab.byteLength);
      try {
        log("old DataView", dv.getUint8(0));
      } catch (e: any) {
        log("old DataView", e.name);
      }
    }, err("DataView"));
  }
}
// Reads into value.buffer until the buffer is full, with the source ready
// and pending.
for (const size of [32, 1 << 20]) for (const pending of [false, true]) {
  const step = size / 16;
  let next = 1;
  const answer = (c: any) => {
    const req = c.byobRequest;
    if (req) {
      const v = req.view;
      new Uint8Array(v.buffer, v.byteOffset, v.byteLength).fill(next++);
      req.respond(v.byteLength);
    }
  };
  const rs = new ReadableStream({
    type: "bytes",
    pull(c: any) {
      if (pending) setTimeout(() => answer(c), 0);
      else answer(c);
    },
  } as any);
  const r = (rs as any).getReader({ mode: "byob" });
  let buffer = new ArrayBuffer(size);
  let filled = 0;
  while (filled < size) {
    const { value } = await r.read(new Uint8Array(buffer, filled, step));
    filled += value.byteLength;
    buffer = value.buffer;
  }
  const all = new Uint8Array(buffer);
  let sum = 0;
  for (let i = 0; i < all.length; i++) sum += all[i];
  log("read into", size, pending, all.length, all[0], all[size - 1], sum);
}
