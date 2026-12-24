// A stream read by pipeTo() or pipeThrough() is a used body (#18029).
const src = () => new ReadableStream({ start(c) { c.enqueue(new TextEncoder().encode("hi")); c.close(); } });
const fails = (n: string, f: () => any) => Promise.resolve().then(f).then((v) => console.log(n, "ok", JSON.stringify(v)), (e) => console.log(n, e.name));
{
  const r = new Response(src());
  console.log(r.bodyUsed);
  await r.body!.pipeTo(new WritableStream());
  console.log(r.bodyUsed);
  await fails("text", () => r.text());
}
{
  const r = new Response(src());
  const out = r.body!.pipeThrough(new TransformStream());
  console.log(r.bodyUsed, await new Response(out).text());
  await fails("bytes", () => r.arrayBuffer());
  await fails("clone", () => r.clone());
}
{
  const s = src();
  await s.pipeTo(new WritableStream());
  await fails("request", () => new Request("http://a/", { method: "POST", body: s, duplex: "half" } as any).text());
  await fails("response", () => new Response(s).text());
  await fails("fetch", () => fetch("http://127.0.0.1:9/", { method: "POST", body: s, duplex: "half" } as any));
}
{
  const q = new Request("http://a/", { method: "POST", body: src(), duplex: "half" } as any);
  await q.body!.pipeTo(new WritableStream());
  console.log(q.bodyUsed);
  await fails("copy", () => new Request(q));
  await fails("json", () => q.json());
}
