// A chunk enqueued for the waiting reads of a tee arrives before the error that
// follows it; chunks no read waits for are dropped with the queue (#18025).
const tick = () => new Promise((r) => setTimeout(r, 5));
for (const type of [undefined, "bytes"] as any[]) {
  for (const chunks of [1, 2]) {
    let k: any;
    const [a, b] = new ReadableStream({ type, start(c: any) { k = c; } } as any).tee();
    const readers = [a, b].map((s) => s.getReader());
    const take = () => readers.map((r) => r.read().then((v: any) => (v.done ? "done" : String(v.value)), (e) => "ERR " + e.message));
    const first = take();
    await tick();
    for (let i = 0; i < chunks; i++) k.enqueue(new Uint8Array([7 + i]));
    k.error(new Error("boom"));
    try { k.enqueue(new Uint8Array([9])); console.log("no throw"); } catch (e: any) { console.log(e.name, e.code); }
    console.log(k.desiredSize);
    console.log(type, chunks, await Promise.all(first), await Promise.all(take()));
  }
}
{
  let k: any;
  const [a, b] = new ReadableStream({ start(c) { k = c; } }).tee();
  const p = [a, b].map((s) => s.getReader().read().then((v) => v.value, (e) => "ERR " + e.message));
  await tick();
  k.enqueue("x"); k.error(new Error("boom"));
  console.log(await Promise.all(p));
}
