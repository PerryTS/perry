// A released writer cannot act on the stream, and a transform that errors its
// controller settles every promise of the writer.
process.on("uncaughtException", (e: any) => console.log("uncaughtException:", e?.name, e?.message));
const wait = (ms = 20) => new Promise((r) => setTimeout(r, ms));
const track = (name: string, p: Promise<any>) => { p.then((v) => console.log(name, "resolved", v), (e) => console.log(name, "rejected", e?.name, e?.message)); };
for (const op of ["close", "abort", "write"]) {
  let calls = 0;
  const s = new WritableStream({ close() { calls++; }, abort() { calls++; }, write(x) { if (x === "old") calls++; } });
  const w: any = s.getWriter();
  w.releaseLock();
  await w[op]("old").then(() => console.log(op, "resolved"), (e: any) => console.log(op, "rejected", e.name, e.code, e.message));
  console.log("sink calls", calls);
  await s.getWriter().write("x").then(() => console.log("write resolved"), (e: any) => console.log("write rejected", e.message));
}
{
  const ts = new TransformStream();
  const w: any = ts.writable.getWriter();
  w.releaseLock();
  await w.close().then(() => console.log("transform close resolved"), (e: any) => console.log("transform close rejected", e.code));
}
{
  const s = new WritableStream();
  const old = s.getWriter(); old.releaseLock();
  s.getWriter(); old.releaseLock();
  console.log("a second release keeps the new lock:", s.locked);
}
const error = (chunk: any) => new Error("boom " + chunk);
const kinds: any = {
  "controller.error": { transform(chunk: any, c: any) { c.error(error(chunk)); } },
  "async controller.error": { async transform(chunk: any, c: any) { await 1; c.error(error(chunk)); } },
  "throws": { transform(chunk: any) { throw error(chunk); } },
  "rejects": { async transform(chunk: any) { throw error(chunk); } },
};
for (const k in kinds) {
  console.log("--", k);
  const ts = new TransformStream(kinds[k]);
  const writer = ts.writable.getWriter();
  const reader = ts.readable.getReader();
  track("closed", writer.closed);
  track("read", reader.read());
  track("write1", writer.write("a"));
  await wait();
  track("write2", writer.write("b"));
  await wait();
}
{
  console.log("-- queued writes");
  const ts = new TransformStream(kinds["controller.error"]);
  const writer = ts.writable.getWriter();
  track("read", ts.readable.getReader().read());
  track("closed", writer.closed);
  for (const c of ["a", "b", "c"]) track("write " + c, writer.write(c));
  await wait();
}
for (const [k, flush] of Object.entries({
  "flush rejects": async () => { await 1; throw new Error("no flush"); },
  "flush throws": () => { throw new Error("no flush"); },
  "flush errors the controller": (c: any) => { c.error(new Error("no flush")); },
}) as [string, any][]) {
  console.log("--", k);
  const ts = new TransformStream({ flush });
  const writer = ts.writable.getWriter();
  const results = await Promise.allSettled([ts.readable.getReader().read(), writer.close(), writer.closed]);
  console.log(results.map((r: any) => r.status + " " + r.reason?.message).join(", "));
}
{
  console.log("-- error from outside, write parked on backpressure");
  let c: any;
  const ts = new TransformStream({ start(x) { c = x; } });
  const writer = ts.writable.getWriter();
  track("write", writer.write("a"));
  track("closed", writer.closed);
  await wait();
  c.error(new Error("outside"));
  await wait();
}
{
  console.log("-- decoder");
  const ds: any = new TextDecoderStream("utf-8", { fatal: true });
  const writer = ds.writable.getWriter();
  const results = await Promise.allSettled([ds.readable.getReader().read(), writer.write(new Uint8Array([255])), writer.closed]);
  console.log(results.map((r: any) => r.status + " " + r.reason?.name).join(", "));
}
process.exit(0);
