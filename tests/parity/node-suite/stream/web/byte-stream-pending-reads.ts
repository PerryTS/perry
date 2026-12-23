// Parked BYOB reads: the queue serves them in order, a close leaves them for
// the source's respond(0), and byobRequest.view is one Uint8Array.
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
const S = (v: any) => (v ? v.constructor.name + "[" + Array.from(new Uint8Array(v.buffer, v.byteOffset, v.byteLength)) + "]@" + v.byteOffset + "/" + v.buffer.byteLength : String(v));
function open(source: any = {}) {
  let c: any;
  const s: any = new ReadableStream({ type: "bytes", start(x: any) { c = x; }, ...source } as any);
  return { s, c, r: s.getReader({ mode: "byob" }) };
}
async function show(label: string, p: Promise<any>) {
  const text = p.then((x) => (x ? S(x.value) + " " + x.done : String(x)), (e) => "rejects " + e.name + " " + e.code + " " + e.message);
  console.log(label, await Promise.race([text, tick().then(tick).then(() => "waits")]));
}
function attempt(label: string, f: () => void) {
  try { f(); console.log(label, "ok"); } catch (e: any) { console.log(label, e.name, e.code, e.message); }
}

console.log("- one chunk serves three reads");
{
  const { c, r } = open();
  const reads = [r.read(new Uint8Array(2)), r.read(new Uint16Array(1)), r.read(new Uint8Array(4))];
  const kept = c.byobRequest.view;
  const order: number[] = [];
  reads.forEach((p, i) => p.then(() => order.push(i)));
  c.enqueue(new Uint8Array([1, 2, 3, 4, 5]));
  for (const [i, p] of reads.entries()) await show("read " + i, p);
  console.log(order.join(), kept.byteLength, c.byobRequest);
}
console.log("- a part of an element stays with the second read");
{
  const { c, r } = open();
  const a = r.read(new Uint16Array(1)), b = r.read(new Uint16Array(1));
  c.enqueue(new Uint8Array([1, 2, 3]));
  await show("a", a);
  console.log(S(c.byobRequest.view));
  c.enqueue(new Uint8Array([4]));
  await show("b", b);
}
console.log("- the rest of a respond serves the next read");
for (const newView of [false, true]) {
  const { c, r } = open();
  const a = r.read(new Uint16Array(2)), b = r.read(new Uint8Array(2));
  const { view } = c.byobRequest;
  view.set([1, 2, 3]);
  if (newView) c.byobRequest.respondWithNewView(new DataView(view.buffer, 0, 3)); else c.byobRequest.respond(3);
  await show("a", a);
  await show("b", b);
}
console.log("- what is left of a chunk keeps its buffer");
{
  const { s, c, r } = open();
  c.enqueue(new Uint8Array([1, 2, 3, 4]));
  await show("byob", r.read(new Uint8Array(1)));
  r.releaseLock();
  await show("default", s.getReader().read());
}
console.log("- one Uint8Array over the part to be filled");
for (const view of [new Uint16Array(new ArrayBuffer(8), 2, 2), new DataView(new ArrayBuffer(6), 1, 4), Buffer.from(new ArrayBuffer(4))]) {
  const { c, r } = open();
  const p = r.read(view);
  const q = c.byobRequest, v = q.view;
  v.tag = 1;
  console.log(S(v), q.view === v, q.view.tag, c.byobRequest === q);
  v[0] = 9;
  q.respond(1);
  console.log(q.view, v.byteLength, c.byobRequest === q, S(c.byobRequest?.view));
  if (c.byobRequest) c.byobRequest.respond(1);
  await show("read", p);
}
console.log("- a queue that ends inside an element");
{
  const { c, r } = open();
  c.enqueue(new Uint8Array([1]));
  c.close();
  await show("read", r.read(new Uint16Array(1)));
  await show("closed", r.closed);
  await show("next", r.read(new Uint8Array(1)));
}
{
  const r = (new Response(new Uint8Array([1, 2, 3])).body as any).getReader({ mode: "byob" });
  await show("body", r.read(new Uint16Array(4)));
  await show("rest", r.read(new Uint16Array(4)));
  await show("closed", r.closed);
}
console.log("- close leaves the reads to respond(0)");
for (const newView of [false, true]) {
  const { c, r } = open();
  const a = r.read(new Uint8Array(new ArrayBuffer(4), 1, 2)), b = r.read(new Uint16Array(1));
  const q = c.byobRequest;
  c.close();
  const d = r.read(new Uint8Array(3));
  await show("closed", r.closed);
  await show("a", a);
  attempt("close", () => c.close());
  attempt("error", () => c.error(new Error("late")));
  attempt("respond 1", () => q.respond(1));
  attempt("view of 2", () => q.respondWithNewView(q.view));
  attempt("answer", () => (newView ? q.respondWithNewView(new Uint8Array(q.view.buffer, 1, 0)) : q.respond(0)));
  for (const [i, p] of [a, b, d].entries()) await show("read " + i, p);
  attempt("again", () => q.respond(0));
}
console.log("- closed settles before the last read");
{
  const { c, r } = open();
  const order: string[] = [];
  c.enqueue(new Uint8Array(2));
  c.close();
  r.closed.then(() => order.push("closed"));
  r.read(new Uint8Array(2)).then(() => order.push("read"));
  await tick();
  console.log(order.join());
}
console.log("- cancel");
{
  const { c, r } = open({ cancel() { console.log("source", c.byobRequest); } });
  const a = r.read(new Uint8Array(2)), b = r.read(new Uint8Array(2));
  await r.cancel();
  await show("closed", r.closed);
  await show("a", a);
  await show("b", b);
}
console.log("- refused answers keep the request");
{
  const { c, r } = open();
  const p = r.read(new Uint8Array(2));
  const q = c.byobRequest;
  attempt("0", () => q.respond(0));
  attempt("undefined", () => q.respond());
  attempt("5", () => q.respond(5));
  attempt("empty view", () => q.respondWithNewView(new Uint8Array(q.view.buffer, 0, 0)));
  attempt("1", () => q.respond(1));
  await show("read", p);
}
console.log("- arguments of read");
{
  const { r } = open();
  await show("none", r.read());
  r.releaseLock();
  await show("released", r.read(new Uint8Array(1)));
}
console.log("- pulls");
{
  let n = 0;
  const { r } = open({ pull(c: any) { n++; setTimeout(() => c.enqueue(new Uint8Array([n])), 1); } });
  const a = r.read(new Uint8Array(1)), b = r.read(new Uint8Array(1));
  await show("a", a);
  await show("b", b);
  console.log(n);
}
{
  let n = 0;
  const { r } = open({ async pull() { if (++n > 20) await new Promise(() => {}); } });
  await show("a", r.read(new Uint8Array(1)));
  console.log(n);
}
{
  let n = 0, c: any;
  new ReadableStream({ type: "bytes", start(x: any) { c = x; }, pull() { c.enqueue(new Uint8Array([n++])); } } as any, { highWaterMark: 3 });
  await tick();
  console.log(n, c.desiredSize);
}
console.log("- a tee branch");
{
  const { s, c, r } = open();
  r.releaseLock();
  const [x] = s.tee();
  const q = x.getReader({ mode: "byob" });
  const a = q.read(new Uint8Array(2)), b = q.read(new Uint8Array(2));
  await tick();
  c.enqueue(new Uint8Array([1, 2]));
  c.enqueue(new Uint8Array([3, 4]));
  await show("a", a);
  await show("b", b);
}
export {};
