// ReadableStream.from() asks its iterator for one item per read, waits for it,
// and returns it on cancel (#17894).
const from = (x: any) => (ReadableStream as any).from(x);
const wait = () => new Promise((r) => setTimeout(r, 5));
async function* g() { yield "a"; await wait(); yield "b"; await wait(); yield "c"; }
const enc = new TextEncoder();
async function* bytes() { for await (const s of g()) yield enc.encode(s); }
console.log("from", await new Response(from(bytes())).text());
console.log("body", await new Response(bytes() as any).text());
let out = "";
for await (const c of from(g())) out += c;
console.log("loop", out);

function* endless() { let n = 0; try { while (true) { console.log("next", n); yield n++; } } finally { console.log("returned"); } }
{
  const r = from(endless()).getReader();
  console.log(await r.read(), await r.read());
  console.log(await r.cancel("enough"), await r.read());
}
{
  async function* bad() { yield 1; await wait(); throw new Error("mid"); }
  const r = from(bad()).getReader();
  console.log(await r.read());
  for (let i = 0; i < 2; i++) await r.read().catch((e: any) => console.log("error", e.message));
}
{
  // Values that are promises are awaited.
  const seen: any[] = [];
  for await (const v of from([Promise.resolve(1), 2, new Set([3])])) seen.push(v);
  for await (const v of from(new Set([Promise.resolve(4), 5]))) seen.push(v);
  for await (const v of from("héy")) seen.push(v);
  console.log(seen);
  await from([Promise.reject(new Error("item"))]).getReader().read().catch((e: any) => console.log(e.message));
}
{
  const it = (o: any) => ({ [Symbol.asyncIterator]: () => o });
  const say = (n: string, p: Promise<any>) => p.then((v) => console.log(n, v), (e) => console.log(n, e.name, e.code, e.message));
  await say("no object", from(it({ next: () => 5 })).getReader().read());
  await say("throws", from(it({ next() { throw new Error("next"); } })).getReader().read());
  await say("cancel", from(it({ next: async () => ({ done: false, value: 1 }), return: (r: any) => (console.log("return", r), { done: true }) })).cancel("r"));
  await say("bad return", from(it({ next: async () => ({ done: false, value: 1 }), return: () => 3 })).cancel("r"));
  await say("no return", from(it({ next: async () => ({ done: true }) })).cancel("r"));
}
{
  // Leaving the loop early cancels the stream, unless preventCancel says not to.
  for await (const v of from(endless())) if (v === 1) break;
  const make = () => new ReadableStream({
    pull(c) { c.enqueue("x"); }, cancel(r) { console.log("cancel", r); },
  }, { highWaterMark: 0 });
  const broken = make();
  for await (const [first] of broken) { console.log(first); break; }
  console.log("locked", broken.locked, await broken.getReader().read());
  const kept = make();
  for await (const v of (kept as any).values({ preventCancel: true })) { console.log(v); break; }
  console.log("locked", kept.locked, await kept.getReader().read());
  const thrown = make();
  try { for await (const v of thrown) throw new Error("body " + v); } catch (e: any) { console.log(e.message); }
  // The end and an error release the lock, and next() then says done.
  let c: any;
  const ended = new ReadableStream({ start(k) { c = k; } });
  const it = (ended as any).values(), last = it.next();
  c.close();
  console.log(await last, ended.locked, await it.next());
  const failed = new ReadableStream({ start(k) { c = k; } }), it2 = (failed as any).values();
  const bad = it2.next().catch((e: any) => console.log(e.message, failed.locked));
  c.error(new Error("failed"));
  console.log(await bad, await it2.next());
  const returned = async () => { for await (const v of make()) return v; };
  console.log(await returned());
}
