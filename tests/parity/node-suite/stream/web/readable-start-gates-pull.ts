// When pull() may run relative to start(), and what each result of start() does.
const E = (e: any) => (e instanceof Error ? e.name + " " + e.message : String(e));
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const kinds: [string, any, (n: number) => any][] = [
  ["default", undefined, (n) => n],
  ["bytes", "bytes", (n) => new Uint8Array([n])],
];
const V = (v: any) => (v instanceof Uint8Array ? "[" + v + "]" : String(v));

for (const [kind, type, chunk] of kinds) {
  // `then` runs on the stream right after it is built, `source` adds its own start() and pull().
  const run = async (name: string, hwm: number, source: (log: string[]) => any, then?: (s: any, log: string[]) => void) => {
    const log: string[] = [];
    const record = (tag: string) => (v: any) => log.push(tag + " " + (v && typeof v === "object" && "done" in v ? V(v.value) + " " + v.done : E(v)));
    try {
      const s: any = new ReadableStream({ type, ...source(log) }, { highWaterMark: hwm });
      log.push("built");
      then?.(s, log);
      (async () => { for (let i = 1; i < 7; i++) { await null; log.push("t" + i); } })();
      await sleep(30);
      if (!s.locked) {
        const r = s.getReader();
        r.closed.then(() => log.push("closed"), record("closed rejects"));
        for (let i = 0; i < 2; i++) await Promise.race([r.read().then(record("read"), record("read rejects")), sleep(5)]);
      }
    } catch (e) { log.push("throws " + E(e)); }
    await sleep(5);
    console.log(kind + " " + name + ": " + log.join(", "));
  };
  const read = (n = 1) => (s: any, log: string[]) => {
    const r = s.getReader();
    for (let i = 0; i < n; i++) r.read().then((o: any) => log.push("read " + V(o.value) + " " + o.done), (e: any) => log.push("read rejects " + E(e)));
  };
  const pull = (log: string[]) => (c: any) => { log.push("pull " + c.desiredSize); };
  const pullOne = (log: string[]) => { let n = 5; return (c: any) => { log.push("pull " + c.desiredSize); if (n < 7) c.enqueue(chunk(n++)); else if (n++ == 7) c.close(); }; };

  await run("start fills the queue", 2, (log) => ({ start(c: any) { c.enqueue(chunk(1)); c.enqueue(chunk(2)); log.push("desired " + c.desiredSize); }, pull: pull(log) }));
  await run("start leaves room", 3, (log) => ({ start(c: any) { c.enqueue(chunk(1)); c.enqueue(chunk(2)); log.push("start"); }, pull: pull(log) }));
  await run("no start", 2, (log) => ({ pull: pull(log) }));
  for (const [what, value] of [["a number", 1], ["null", null], ["an object", {}], ["a function", () => 1]] as [string, any][])
    await run("start returns " + what, 2, (log) => ({ start() { return value; }, pull: pull(log) }));
  await run("start returns a resolved promise", 2, (log) => ({ start() { return Promise.resolve(); }, pull: pull(log) }));
  await run("start is async", 2, (log) => ({ async start() { await null; log.push("start ends"); }, pull: pull(log) }));
  await run("start returns a thenable", 2, (log) => ({ start() { return { then(f: any) { log.push("then"); setTimeout(f, 2); } }; }, pull: pull(log) }));
  await run("start waits, read before", 2, (log) => ({ async start() { await sleep(4); log.push("start ends"); }, pull: kind == "bytes" ? pullOne(log) : pull(log) }), read(kind == "bytes" ? 3 : 1));
  await run("start waits and fills the queue", 2, (log) => ({ async start(c: any) { await sleep(4); c.enqueue(chunk(1)); await sleep(1); c.enqueue(chunk(2)); log.push("desired " + c.desiredSize); }, pull: pull(log) }));
  await run("start waits and closes", 2, (log) => ({ async start(c: any) { c.enqueue(chunk(1)); await sleep(4); c.close(); }, pull: pull(log) }));
  if (kind == "bytes") await run("start enqueues later", 2, (log) => ({ start(c: any) { setTimeout(() => { c.enqueue(chunk(1)); c.enqueue(chunk(2)); }, 3); }, pull() { log.push("pull"); } }));
  await run("start closes", 2, (log) => ({ start(c: any) { c.enqueue(chunk(1)); c.close(); }, pull: pull(log) }));
  await run("start errors", 2, (log) => ({ start(c: any) { c.error(new Error("bad")); }, pull: pull(log) }));
  await run("start throws", 2, (log) => ({ start() { throw new Error("no"); }, pull: pull(log) }));
  await run("start rejects", 2, (log) => ({ async start(c: any) { c.enqueue(chunk(1)); throw new Error("no"); }, pull: pull(log) }));
  await run("start rejects, no pull", 2, () => ({ async start() { await sleep(3); throw new Error("no"); } }), read());
  await run("start rejects after close", 2, (log) => ({ async start(c: any) { c.close(); throw new Error("no"); }, pull: pull(log) }));
  await run("start rejects after close with a chunk", 2, (log) => ({ async start(c: any) { c.enqueue(chunk(1)); c.close(); throw new Error("no"); }, pull: pull(log) }));
  await run("start rejects after error", 2, (log) => ({ async start(c: any) { c.error(new Error("first")); throw new Error("no"); }, pull: pull(log) }));
  await run("then getter throws", 2, (log) => ({ start() { return { get then() { throw new Error("getter"); } }; }, pull: pull(log) }));
  await run("cancel before start ends", 2, (log) => ({ async start() { await sleep(3); }, pull: pull(log), cancel(why: any) { log.push("cancelled " + why); } }), (s) => { s.cancel("why"); });
  await run("start rejects after cancel", 2, (log) => ({ async start() { await sleep(3); throw new Error("no"); }, pull: pull(log) }), (s) => { s.cancel("why"); });
  await run("two reads, pull gives nothing", kind == "bytes" ? 0 : 1, (log) => ({ start() { return sleep(1); }, pull: pull(log) }), read(2));
  if (kind == "bytes") {
    let pulls = 0;
    await run("two reads, each pull answers one later", 0, () => ({ pull(c: any) { pulls++; setTimeout(() => c.enqueue(chunk(1)), 1); } }), read(2));
    console.log(pulls, "pulls");
  }
  await run("tee before start ends", kind == "bytes" ? 0 : 1, () => ({ async start() { await sleep(3); }, pull: pullOne([]) }), (s, log) => {
    for (const b of s.tee()) { const r = b.getReader(); (async () => { const got: string[] = []; for (;;) { const o: any = await r.read(); if (o.done) break; got.push(V(o.value)); } log.push("branch " + got); })(); }
  });
}
// A body drains a stream whose start() has not settled yet.
const body = (type: any, hwm: number) => { let n = 0; return new ReadableStream({ type, async start() { await null; }, pull(c: any) { if (n++ < 2) c.enqueue(new Uint8Array([97 + n])); else c.close(); } } as any, { highWaterMark: hwm }); };
for (const [type, hwm] of [[undefined, 1], ["bytes", 0], ["bytes", 4]] as [any, number][]) {
  console.log("body", type, hwm, await new Response(body(type, hwm)).text());
  const out: any[] = [];
  await body(type, hwm).pipeTo(new WritableStream({ write(c: any) { out.push(V(c)); } }));
  console.log("pipeTo", out.join(" "));
}
// The first error stays.
let control: any;
const failed = new ReadableStream({ start(c) { control = c; } });
control.error("first");
control.error("second");
await failed.getReader().read().catch((e: any) => console.log("stored", e));
