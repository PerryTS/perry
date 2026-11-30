// WSDW1: the writable and transform families (WritableStream,
// WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStream,
// TransformStreamDefaultController) are Node's globals with Node's prototype shape;
// getWriter() and the sink's controller have their interface's prototype;
// `new WritableStreamDefaultWriter(stream)` locks the stream (a locked one throws);
// the controllers are not constructible; a subclass of the writer (or a reader) is
// an instance of the subclass that writes through `super`.
function pub(o: any): any[] {
  return Reflect.ownKeys(o).filter((k: any) => typeof k === "string" || k === Symbol.toStringTag);
}
function desc(o: any, k: any): string {
  const d: any = Object.getOwnPropertyDescriptor(o, k);
  if (!d) return "none";
  const len = typeof d.value === "function" ? "/" + d.value.length : "";
  return (d.get ? "get" : "") + (d.set ? "set" : "") + ("value" in d ? typeof d.value : "") + len + ":" +
    (d.enumerable ? "e" : "") + (d.configurable ? "c" : "") + (d.writable ? "w" : "");
}
function shape(label: string, p: any): void {
  if (p === null || p === undefined) { console.log(label, String(p)); return; }
  for (const k of pub(p)) console.log(label, String(k), desc(p, k));
  console.log(label, "ctor", p.constructor && p.constructor.name, "tag", p[Symbol.toStringTag]);
}
function err(label: string, f: () => any, message = true): void {
  try { f(); console.log(label, "no throw"); } catch (e: any) { console.log(label, e.name, e.code, message ? e.message : ""); }
}
const G: any = globalThis;
const NAMES = [
  "WritableStream",
  "WritableStreamDefaultWriter",
  "WritableStreamDefaultController",
  "TransformStream",
  "TransformStreamDefaultController",
];
for (const n of NAMES) {
  console.log(n, typeof G[n], n in G, desc(G, n), G[n].length, G[n].name);
}

// The instances' prototypes are the interfaces'.
let seen: any = null;
const ws = new WritableStream({
  start(c: any) { seen = c; },
  write(chunk: any, c: any) { console.log("write", chunk, c === seen); },
});
const w = ws.getWriter();
console.log("writer proto", Object.getPrototypeOf(w) === G.WritableStreamDefaultWriter.prototype,
  w instanceof G.WritableStreamDefaultWriter, Object.prototype.toString.call(w));
console.log("controller proto", Object.getPrototypeOf(seen) === G.WritableStreamDefaultController.prototype,
  seen instanceof G.WritableStreamDefaultController, Object.prototype.toString.call(seen));
console.log("signal", typeof seen.signal, seen.signal.aborted);
const ts = new TransformStream({
  start(c: any) {
    console.log("tcontroller proto", Object.getPrototypeOf(c) === G.TransformStreamDefaultController.prototype,
      c instanceof G.TransformStreamDefaultController, typeof c.enqueue, typeof c.terminate);
  },
});
console.log("transform proto", Object.getPrototypeOf(ts) === G.TransformStream.prototype,
  ts.readable instanceof ReadableStream, ts.writable instanceof WritableStream);
for (const n of NAMES) shape(n, G[n].prototype);

// Constructor steps.
const s1 = new WritableStream({});
const w1 = new G.WritableStreamDefaultWriter(s1);
console.log("new writer", s1.locked, Object.getPrototypeOf(w1) === G.WritableStreamDefaultWriter.prototype);
err("locked writer", () => new G.WritableStreamDefaultWriter(s1));
err("locked getWriter", () => s1.getWriter());
err("not a stream", () => new G.WritableStreamDefaultWriter({}), false);
err("new WSDC", () => new G.WritableStreamDefaultController());
err("new TSDC", () => new G.TransformStreamDefaultController());
w1.releaseLock();
console.log("released", s1.locked);

// Members through `.call` on a wrong receiver.
err("getWriter.call", () => G.WritableStream.prototype.getWriter.call({}));
err("desiredSize.call", () => Object.getOwnPropertyDescriptor(G.WritableStreamDefaultWriter.prototype, "desiredSize")!.get!.call({}));

// A subclass of the writer.
class SI extends G.WritableStreamDefaultWriter {
  x: number;
  constructor(s: any) { super(s); this.x = 1; }
  write(chunk: any): any { console.log("SI.write", chunk); return super.write(chunk); }
  commit(): string { return "commit"; }
}
const s2 = new WritableStream({ write(chunk: any) { console.log("sink", chunk); } });
const sw: any = new SI(s2);
console.log("subclass", sw.x, typeof sw.write, s2.locked, sw instanceof SI, sw instanceof G.WritableStreamDefaultWriter,
  Object.getPrototypeOf(sw) === SI.prototype, sw.commit(), Object.keys(sw).join(","));
err("subclass locked", () => new SI(s2));

// A subclass of the reader.
class RI extends ReadableStreamDefaultReader {
  constructor(s: any) { super(s); }
  hi(): number { return 7; }
}
const rs = new ReadableStream({ start(c: any) { c.enqueue("r1"); c.close(); } });
const ri: any = new RI(rs);
console.log("reader subclass", ri instanceof RI, ri instanceof ReadableStreamDefaultReader, ri.hi(), rs.locked);
err("locked reader", () => new ReadableStreamDefaultReader(rs));

(async () => {
  await w.write("a");
  await sw.write("b");
  console.log("desiredSize", sw.desiredSize, typeof (await sw.ready));
  const r = await ri.read();
  console.log("read", r.value, r.done);
  // controller.error(e) errors the stream: writes reject, closed rejects.
  let ctl: any = null;
  const s3 = new WritableStream({ start(c: any) { ctl = c; } });
  const w3 = s3.getWriter();
  ctl.error(new Error("boom"));
  await w3.write("x").then(() => console.log("write ok"), (e: any) => console.log("write rejected", e.message));
  await w3.closed.then(() => console.log("closed ok"), (e: any) => console.log("closed rejected", e.message));
  // abort(reason) aborts the controller's signal.
  let ctl4: any = null;
  const s4 = new WritableStream({ start(c: any) { ctl4 = c; } });
  const sig = ctl4.signal;
  sig.addEventListener("abort", () => console.log("signal abort event", sig.reason));
  await s4.abort("why");
  console.log("signal", sig.aborted, sig.reason, ctl4.signal === sig);
})();
