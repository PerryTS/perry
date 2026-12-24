// One write is in flight at a time on the writable side of a TransformStream,
// and close() on the stream takes the writer's path (#18025).
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const show = (e: any) => (e instanceof Error ? `${e.name} ${(e as any).code ?? ""} ${e.message}` : String(e));

{
  const s = new TransformStream({
    async transform(c: string, k: any) {
      console.log("begin", c);
      await wait(c === "a" ? 20 : 5);
      k.enqueue(c);
      console.log("end", c);
    },
  });
  const w = s.writable.getWriter();
  const r = s.readable.getReader();
  w.write("a");
  w.write("b");
  console.log((await r.read()).value, (await r.read()).value);
}

{
  const s = new TransformStream({ flush(k: any) { k.enqueue("tail"); } });
  const r = s.readable.getReader();
  const closed = s.writable.close();
  console.log(await r.read(), await r.read(), await closed);
  await s.writable.close().catch((e) => console.log("again", show(e)));
}

{
  // The queue is what desiredSize and ready report.
  const s = new TransformStream({}, { highWaterMark: 2 });
  const w = s.writable.getWriter();
  console.log("desired", w.desiredSize);
  const writes = [w.write(1), w.write(2), w.write(3)];
  let ready = false;
  w.ready.then(() => { ready = true; });
  console.log("desired", w.desiredSize);
  await wait(1);
  console.log("ready", ready);
  const r = s.readable.getReader();
  console.log((await r.read()).value, (await r.read()).value);
  await wait(1);
  console.log("ready", ready, "desired", w.desiredSize);
  console.log((await r.read()).value);
  await Promise.all(writes);
  const closing = w.close();
  await w.close().catch((e) => console.log("second close", show(e)));
  await w.write(4).catch((e) => console.log("write after close", show(e)));
  console.log(await r.read(), await closing);
}

for (const [name, make] of [
  ["sink", (log: string[]) => new WritableStream({ async write(c) { log.push("write " + c); await wait(10); }, abort(e) { log.push("abort " + e.message); } }, { highWaterMark: 4 })],
  ["transform", (log: string[]) => new TransformStream({ async transform(c) { log.push("write " + c); await wait(10); } }, { highWaterMark: 4 }, { highWaterMark: 4 }).writable],
] as const) {
  // An abort waits for the write in flight; the queued ones settle after it.
  const log: string[] = [];
  const w = make(log).getWriter();
  const note = (n: string, p: Promise<unknown>) => p.then(() => log.push(n + " ok"), (e) => log.push(n + " " + show(e)));
  await wait(1);
  const all = [note("w1", w.write(1)), note("w2", w.write(2)), note("w3", w.write(3)), note("close", w.close()), note("closed", w.closed)];
  await wait(1);
  all.push(note("abort", w.abort(new Error("stop"))), note("ready", w.ready), note("late", w.write(5)));
  await Promise.all(all);
  console.log(name, log);
}

{
  // terminate() and error() fail the writes behind the one that called them.
  for (const how of ["terminate", "error"]) {
    const s = new TransformStream({ transform(c: any, k: any) { k.enqueue(c); how === "error" ? k.error(new Error("bad")) : k.terminate(); } }, undefined, { highWaterMark: 5 });
    const w = s.writable.getWriter();
    const r = s.readable.getReader();
    const log: string[] = [];
    const note = (n: string, p: Promise<unknown>) => p.then((v) => log.push(n + " " + JSON.stringify(v)), (e) => log.push(n + " " + show(e)));
    await Promise.all([note("w1", w.write(1)), note("w2", w.write(2)), note("closed", w.closed), note("r1", r.read()), note("r2", r.read())]);
    console.log(how, log);
  }
}

{
  // cancel() of the readable side reaches the transformer and the writes.
  const log: string[] = [];
  const s = new TransformStream({ cancel(e: any) { log.push("cancel " + e); } } as any);
  const w = s.writable.getWriter();
  const p = w.write("x").catch((e) => log.push("write " + e));
  w.closed.catch((e) => log.push("closed " + e));
  await s.readable.cancel("why");
  await p;
  await wait(1);
  console.log(log);
}

{
  // A write that waits for its size() or fails it.
  const w = new WritableStream({ write(c) { console.log("wrote", c); } }, { highWaterMark: 10, size(c: any) { if (c === "bad") throw new Error("size"); return c === "neg" ? -1 : 2; } }).getWriter();
  await w.write("ok");
  console.log(w.desiredSize);
  await w.write("neg").catch((e) => console.log(e.name, e.code));
  await w.closed.catch((e) => console.log(e.name, e.code));
  await w.write("ok").catch((e) => console.log(e.name, e.code));
  const w2 = new WritableStream({}, { highWaterMark: 10, size() { throw new Error("size"); } } as any).getWriter();
  await w2.write("bad").catch((e) => console.log(e.message));
}
