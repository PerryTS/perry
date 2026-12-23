// However a source fails, the error reaches its reader, both tee() branches,
// the output of pipeThrough() and pipeTo().
const show = async (name: string, s: any) => {
  const r = s.getReader();
  const late = new Promise((_, reject) => setTimeout(() => reject(new Error("STILL WAITING")), 300));
  try {
    for (;;) { const x: any = await Promise.race([r.read(), late]); if (x.done) break; }
    console.log(name, "done");
  } catch (e: any) { console.log(name, "error:", e.message); }
};
const closed = (s: any) => { const r = s.getReader(); return r.closed.then(() => "closed", (e: any) => e.message); };
const kinds: any = {
  startRejects: () => new ReadableStream({ async start() { await 1; throw new Error("boom"); } }),
  pullRejects: () => new ReadableStream({ async pull() { await 1; throw new Error("boom"); } }),
  pullThrows: () => new ReadableStream({ pull() { throw new Error("boom"); } }),
  controllerError: () => new ReadableStream({ start(c: any) { setTimeout(() => c.error(new Error("boom")), 20); } }),
  bytesError: () => new ReadableStream({ type: "bytes", start(c: any) { setTimeout(() => c.error(new Error("boom")), 20); } } as any),
  bytesPullRejects: () => new ReadableStream({ type: "bytes", async pull() { await 1; throw new Error("boom"); } } as any),
  iterable: () => (ReadableStream as any).from((async function* () { yield "a"; throw new Error("boom"); })()),
};
for (const k in kinds) {
  await show(k + " plain", kinds[k]());
  const [a, b] = kinds[k]().tee();
  await Promise.all([show(k + " tee a", a), show(k + " tee b", b)]);
  const [a1, a2] = kinds[k]().tee()[0].tee();
  await Promise.all([show(k + " nested tee a", a1), show(k + " nested tee b", a2)]);
  await show(k + " pipeThrough", kinds[k]().pipeThrough(new TransformStream()));
  await show(k + " two pipes", kinds[k]().pipeThrough(new TransformStream()).pipeThrough(new TransformStream()));
  await show(k + " tee of a pipe", kinds[k]().pipeThrough(new TransformStream()).tee()[1]);
  await kinds[k]().pipeTo(new WritableStream()).then(() => console.log(k, "pipeTo done"), (e: any) => console.log(k, "pipeTo error:", e.message));
}
{
  const [a, b] = kinds.controllerError().tee();
  console.log("closed of the branches:", await Promise.all([closed(a), closed(b)]));
}
{
  // The output fails with the source although a chunk was already transformed.
  let c: any;
  const out = new ReadableStream({ start(x) { c = x; } }).pipeThrough(new TransformStream());
  const r = out.getReader();
  c.enqueue("one");
  console.log("chunk", (await r.read() as any).value);
  c.error(new Error("later"));
  console.log("then", await r.read().then(() => "a result", (e: any) => e.message));
}
{
  // A writer that aborts a transform errors its readable side.
  const ts = new TransformStream();
  const read = ts.readable.getReader().read().then(() => "a result", (e: any) => e.message);
  await ts.writable.getWriter().abort(new Error("aborted"));
  console.log("read after abort:", await read);
}
for (const type of [undefined, "bytes"] as any[]) {
  // Chunks and the end reach the branches of a branch.
  let n = 0;
  const [a, b] = new ReadableStream({ type, async pull(c: any) { await 1; if (++n === 3) c.close(); else c.enqueue(new Uint8Array([n])); } } as any).tee();
  const all = async (s: any) => { const r = s.getReader(); const got: any[] = []; for (;;) { const x = await r.read(); if (x.done) break; got.push(x.value[0]); } await r.closed; return got; };
  console.log(type ?? "default", "tee of a branch:", JSON.stringify(await Promise.all([...a.tee(), b].map(all))));
}
{
  // The chunk before an iterable's error reaches every branch that waits.
  const [a, b] = kinds.iterable().tee();
  const [a1, a2] = a.tee();
  const readers = [...a1.tee(), a2, b].map((s: any) => s.getReader());
  const read = () => Promise.all(readers.map((r: any) => r.read().then((x: any) => x.value, (e: any) => e.message)));
  console.log("nested branches:", await read(), await read());
}
process.exit(0);
