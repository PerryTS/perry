// When a default stream calls pull(): after a read, after an enqueue and after
// start(), while a read waits or the queue is under the high water mark.
const tick = (ms = 20) => new Promise((r) => setTimeout(r, ms));
{
  let n = 0;
  new ReadableStream({ async pull(c) { if (++n === 50) c.error(new Error("stop")); } });
  await tick();
  console.log("async pull that enqueues nothing, no read:", n);
}
{
  let n = 0;
  const r = new ReadableStream({ async pull(c) { if (++n === 50) c.error(new Error("stop")); } }).getReader();
  r.read().catch(() => {});
  await tick();
  console.log("async pull that enqueues nothing, one read:", n);
}
for (const sync of [true, false]) for (const hwm of [0, 1, 3]) {
  let n = 0;
  const s = new ReadableStream(sync ? { pull(c) { c.enqueue(++n); } } : { async pull(c) { await 1; c.enqueue(++n); } }, { highWaterMark: hwm });
  await tick();
  const unread = n;
  const r = s.getReader();
  const got = [(await r.read()).value, (await r.read()).value];
  await tick();
  console.log("highWaterMark", hwm, sync ? "sync" : "async", "- no read:", unread, "- read:", got, "- after:", n);
}
{
  let c: any;
  new ReadableStream({ start(x) { c = x; } }, { highWaterMark: 0 });
  console.log("desiredSize with highWaterMark 0:", c.desiredSize);
}
{
  let n = 0;
  const s = new ReadableStream({ async start() { await tick(5); }, pull(c) { c.enqueue(++n); } });
  const r = s.getReader();
  const got: any[] = [];
  for (let i = 0; i < 3; i++) r.read().then((x) => got.push(x.value));
  await tick(60);
  console.log("three reads parked before start ends:", JSON.stringify(got));
}
{
  let n = 0; let c: any;
  const s = new ReadableStream({ start(x) { c = x; }, pull() { n++; } });
  await tick();
  const before = n;
  c.enqueue("a");
  await tick();
  const full = n;
  await s.getReader().read();
  await tick();
  console.log("enqueue from outside:", before, full, n);
}
for (const hwm of [0, 1]) {
  let n = 0;
  const [a, b] = new ReadableStream({ async pull(c) { if (++n > 50) return c.close(); if (n > 2) return; c.enqueue(n); } }, { highWaterMark: hwm }).tee();
  const got: any[] = [];
  const ra = a.getReader(); const rb = b.getReader();
  for (let i = 0; i < 3; i++) ra.read().then((x) => got.push("a" + x.value));
  await tick();
  rb.read().then((x) => got.push("b" + x.value));
  await tick();
  console.log("tee, highWaterMark", hwm, JSON.stringify(got), "pulls end:", n < 6);
}
{
  let n = 0;
  const s = new ReadableStream({ async pull(c) { await 1; if (++n === 4) c.close(); else c.enqueue(new TextEncoder().encode("p" + n)); } }, { highWaterMark: 0 });
  console.log("whole body:", await new Response(s).text(), n);
}
{
  let n = 0;
  new Response(new ReadableStream({ async pull(c) { if (++n === 50) c.error(new Error("stop")); } })).text().catch(() => {});
  await tick();
  console.log("body of a pull that enqueues nothing:", n);
}
{
  let n = 0; const out: any[] = [];
  await new ReadableStream({ pull(c) { if (++n === 4) c.close(); else c.enqueue(n); } }, { highWaterMark: 0 })
    .pipeThrough(new TransformStream()).pipeTo(new WritableStream({ write(x) { out.push(x); } }));
  console.log("piped:", out, n);
}
process.exit(0);
