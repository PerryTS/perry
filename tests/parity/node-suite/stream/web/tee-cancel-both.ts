// Cancelling both branches of tee() cancels the source with both reasons.
const race = (p: Promise<any>) => Promise.race([p.then((v) => "resolved " + v, (e) => "rejected " + e.message), new Promise((r) => setTimeout(() => r("pending"), 50))]);
for (const type of [undefined, "bytes"] as any[]) {
  const name = type ?? "default";
  const make = (cancel: (r: any) => any) => new ReadableStream({ type, cancel } as any);
  {
    const [a, b] = make((r) => { console.log(name, "source cancelled with", r); }).tee();
    const p = a.cancel("one");
    console.log(name, "one branch:", await race(p));
    const q = b.cancel("two");
    console.log(name, "both:", await race(p), "/", await race(q));
  }
  {
    const [a, b] = make((r) => { console.log(name, "reversed:", r); }).tee();
    const q = b.cancel("two"); const p = a.cancel("one");
    await Promise.all([p, q]);
  }
  {
    const [a, b] = make(() => Promise.reject(new Error("no"))).tee();
    const p = a.cancel(); const q = b.cancel();
    console.log(name, "cancel rejects:", await race(p), "/", await race(q));
  }
  {
    const [a, b] = make(() => { throw new Error("thrown"); }).tee();
    const p = a.getReader().cancel(); const q = b.getReader().cancel();
    console.log(name, "cancel throws:", await race(p), "/", await race(q));
  }
  {
    let done = false;
    const [a, b] = make(async () => { await new Promise((r) => setTimeout(r, 10)); done = true; }).tee();
    await Promise.all([a.cancel(), b.cancel()]);
    console.log(name, "waits for the source:", done);
  }
  {
    const [a, b] = make((r) => { console.log(name, "nested:", JSON.stringify(r)); }).tee();
    const [a1, a2] = a.tee();
    await Promise.all([a1.cancel(1), a2.cancel(2), b.cancel(3)]);
  }
}
{
  // A branch cancelled alone settles when the source ends.
  let c: any;
  const [a, b] = new ReadableStream({ start(x) { c = x; }, cancel() { console.log("never"); } }).tee();
  const p = a.cancel("one");
  const r = b.getReader();
  c.enqueue(1); c.close();
  console.log((await r.read()).value, (await r.read()).done, await race(p));
}
{
  const ts = new TransformStream();
  const [a, b] = ts.readable.tee();
  const w = ts.writable.getWriter();
  const closed = w.closed.then(() => "closed", (e: any) => JSON.stringify(e));
  await Promise.all([a.cancel("x"), b.cancel("y")]);
  console.log("transform behind a tee:", await closed);
}
process.exit(0);
