// What each operation of a byte stream does in each of its states, and which
// bytes a parked read covers when the source resizes its buffer.
const tick = () => new Promise((resolve) => setTimeout(resolve, 2));
const E = (e: any) => (e instanceof Error ? e.name + " " + (e as any).code + " " + e.message : String(e));
const S = (v: any) => (v ? v.constructor.name + "[" + Array.from(new Uint8Array(v.buffer, v.byteOffset, v.byteLength)) + "]@" + v.byteOffset + "/" + v.buffer.byteLength : String(v));
function open(mode?: string) {
  const x: any = { log: [] };
  const s: any = new ReadableStream({
    type: "bytes",
    start(c: any) { x.c = c; },
    cancel(why: any) { x.log.push("source cancelled " + why); Promise.resolve().then(() => x.log.push("source tick")); },
  } as any);
  x.s = s;
  x.r = mode ? s.getReader({ mode }) : s.getReader();
  x.r.closed.then(() => x.log.push("closed"), (e: any) => x.log.push("closed rejects " + E(e)));
  x.read = (name: string, view?: any) => x.r.read(view).then((o: any) => x.log.push(name + " " + S(o.value) + " " + o.done), (e: any) => x.log.push(name + " rejects " + E(e)));
  return x;
}
const states: Record<string, (x: any) => void> = {
  readable() {},
  queued(x) { x.c.enqueue(new Uint8Array([1, 2, 3])); },
  parked(x) { x.read("a", new Uint8Array(3)); x.read("b", new Uint16Array(2)); },
  partial(x) { x.read("a", new Uint16Array(2)); x.c.enqueue(new Uint8Array([7])); },
  closeRequested(x) { x.c.enqueue(new Uint8Array([1, 2, 3])); x.c.close(); },
  closed(x) { x.c.close(); },
  closedParked(x) { x.read("a", new Uint8Array(3)); x.read("b", new Uint16Array(2)); x.q = x.c.byobRequest; x.c.close(); },
  cancelled(x) { x.read("a", new Uint8Array(3)); x.q = x.c.byobRequest; x.r.cancel("first"); },
  errored(x) { x.read("a", new Uint8Array(3)); x.q = x.c.byobRequest; x.c.error("boom"); },
};
const part = (x: any, n: number) => { const v = x.q.view; return new Uint8Array(v ? v.buffer : new ArrayBuffer(3), v ? v.byteOffset : 0, n); };
const operations: Record<string, (x: any) => void> = {
  "cancel()"(x) { x.r.cancel("why").then((v: any) => x.log.push("cancel " + v), (e: any) => x.log.push("cancel rejects " + E(e))); },
  "stream.cancel()"(x) { x.s.cancel("why").catch((e: any) => x.log.push("cancel rejects " + E(e))); },
  "close()"(x) { x.c.close(); },
  "enqueue(2)"(x) { x.c.enqueue(new Uint8Array([4, 5])); },
  "enqueue(5)"(x) { x.c.enqueue(new Uint8Array([4, 5, 6, 7, 8])); },
  "enqueue(empty)"(x) { x.c.enqueue(new Uint8Array(0)); },
  "enqueue('x')"(x) { x.c.enqueue("x"); },
  "error()"(x) { x.c.error("bad"); },
  "read(2)"(x) { x.read("n", new Uint8Array(2)); },
  "read(empty)"(x) { x.read("n", new Uint8Array(0)); },
  "respond(0)"(x) { x.q.respond(0); },
  "respond(1)"(x) { x.q.respond(1); },
  "respond(9)"(x) { x.q.respond(9); },
  "respondWithNewView(0)"(x) { x.q.respondWithNewView(part(x, 0)); },
  "respondWithNewView(1)"(x) { x.q.respondWithNewView(part(x, 1)); },
  "respondWithNewView(other)"(x) { x.q.respondWithNewView(new Uint8Array(9)); },
};
for (const mode of ["byob", undefined]) for (const [operation, run] of Object.entries(operations)) {
  if (!mode && operation.startsWith("respond")) continue;
  for (const [state, enter] of Object.entries(states)) {
    const x = open(mode);
    enter(x);
    x.q ??= x.c.byobRequest;
    await tick();
    if (operation.startsWith("respond") && !x.q) continue;
    x.log.push("|");
    try { run(x); } catch (e) { x.log.push("throws " + E(e)); }
    await tick();
    const q = x.c.byobRequest;
    x.log.push("| " + x.c.desiredSize + " " + (q ? (q === x.q) + " " + S(q.view) : q));
    if (x.q) { try { x.q.respond(0); x.log.push("answered"); } catch (e: any) { x.log.push(e.code); } }
    await tick();
    console.log(mode ?? "default", operation, state + ":", x.log.join("; "));
  }
}

console.log("- respond() converts its argument");
const written: [string, any][] = [["1", 1], ["'2'", "2"], ["true", true], ["{ valueOf }", { valueOf: () => 2 }], ["1.5", 1.5], ["2.9", 2.9], ["3.5", 3.5], ["''", ""], ["false", false], ["null", null], ["undefined", undefined], ["NaN", NaN], ["-0", -0], ["Infinity", Infinity], ["2 ** 53", 2 ** 53], ["throws", { valueOf() { throw new Error("mine"); } }]];
for (const closed of [false, true]) for (const [name, value] of written) {
  const x = open("byob");
  x.read("read", new Uint8Array(3));
  const q = x.c.byobRequest;
  q.view.fill(5);
  if (closed) x.c.close();
  try { q.respond(value); } catch (e: any) { x.log.push(name === "throws" && !closed ? e.message : E(e)); }
  await tick();
  console.log(closed ? "closed" : "open", name + ":", x.log.join("; "), x.c.byobRequest === q);
}
{
  // A valueOf that closes the stream.
  const x = open("byob");
  x.read("read", new Uint8Array(3));
  const q = x.c.byobRequest;
  try { q.respond({ valueOf() { x.c.close(); return 1; } }); } catch (e: any) { console.log(e.name); }
  await tick();
  console.log(x.log.join("; "));
}

console.log("- the source resizes the buffer of a parked read");
const RB = (n: number) => new (ArrayBuffer as any)(n, { maxByteLength: 16 });
const reads: [string, () => any][] = [
  ["tracking", () => new Uint8Array(RB(4))], ["fixed", () => new Uint8Array(RB(4), 0, 4)], ["at 2", () => new Uint8Array(RB(6), 2)],
  ["Uint16Array", () => new Uint16Array(RB(4))], ["DataView", () => new DataView(RB(4))],
];
const answers: Record<string, (x: any, q: any, v: any) => void> = {
  "enqueue(6)"(x) { x.c.enqueue(new Uint8Array([1, 2, 3, 4, 5, 6])); },
  "enqueue(1)"(x) { x.c.enqueue(new Uint8Array([1])); },
  "respond(4)"(x, q) { q.respond(4); },
  "respond(6)"(x, q) { q.respond(6); },
  "respondWithNewView(2)"(x, q, v) { q.respondWithNewView(new Uint8Array(v.buffer, v.byteOffset, 2)); },
  "close()"(x, q) { x.c.close(); q.respond(0); },
};
for (const [answer, run] of Object.entries(answers)) for (const [name, view] of reads) for (const size of [16, 7, 5, 2]) {
  const x = open("byob");
  x.read("read", view());
  const q = x.c.byobRequest, v = q.view;
  v.buffer.resize(size);
  // Node fails an internal assertion on a buffer shrunk below the view.
  try { run(x, q, v); } catch (e: any) { x.log.push(e.code === "ERR_INTERNAL_ASSERTION" || /resized/.test(e.message) ? "refused" : E(e)); }
  await tick();
  console.log(answer, name, size + ":", x.log.join("; "), "|", v.byteLength);
}
{
  const x = open("byob");
  x.read("a", new Uint8Array(RB(4)));
  x.read("b", new Uint8Array(RB(4)));
  x.c.byobRequest.view.buffer.resize(16);
  x.c.enqueue(new Uint8Array([1, 2, 3, 4, 5, 6]));
  await tick();
  console.log(x.log.join("; "));
}

console.log("- enqueue() and close() after a close, on both kinds of stream");
for (const type of ["bytes", undefined] as any[]) {
  const chunk = () => (type ? new Uint8Array([1, 2]) : "chunk");
  const attempt = (run: () => void) => { try { run(); return "ok"; } catch (e) { return E(e); } };
  const show = (name: string, c: any) => console.log(type ?? "default", name + ":", attempt(() => c.enqueue(chunk())), "|", attempt(() => c.close()), "|", c.desiredSize);
  const make = (queued: boolean) => {
    let c: any;
    const s: any = new ReadableStream({ type, start(x: any) { c = x; } } as any);
    if (queued) c.enqueue(chunk());
    return [s, c];
  };
  let [s, c] = make(false);
  c.close();
  show("closed empty", c);
  [s, c] = make(true);
  c.close();
  show("close requested", c);
  const reader = s.getReader();
  await reader.read();
  show("read out", c);
  await reader.read();
  show("done", c);
  [s, c] = make(true);
  c.close();
  await s.cancel();
  show("close requested, cancelled", c);
  [s, c] = make(true);
  c.close();
  c.error("boom");
  show("close requested, errored", c);
  [s, c] = make(false);
  c.error("boom");
  show("errored", c);
  [s, c] = make(true);
  await s.cancel();
  show("cancelled", c);
  [s, c] = make(true);
  const branches = s.tee();
  c.close();
  show("tee, close requested", c);
  for (const branch of branches) for await (const _ of branch);
  await tick();
  show("tee, read out", c);
}
export {};
