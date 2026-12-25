// `new Request(request)` reads the body through a proxy: the source keeps its
// own stream, locked, and nothing done to that stream reaches the copy.
const make = (body: any) => new Request("http://a.test/", { method: "POST", body, duplex: "half" } as any);
const stream = () => new ReadableStream({
  start(c) { c.enqueue(new TextEncoder().encode("te")); c.enqueue(new TextEncoder().encode("xt")); c.close(); },
});

for (const [name, body] of [["text", () => "text"], ["blob", () => new Blob(["text"])], ["stream", stream]] as const) {
  const source = make(body());
  const held = source.body!;
  const copy = new Request(source);
  console.log(name, held.locked, held === source.body, held === copy.body, copy.body!.locked, source.bodyUsed, copy.bodyUsed);
  try { held.getReader(); console.log("a reader"); } catch (e: any) { console.log("getReader", e.name); }
  await held.cancel().catch((e) => console.log("cancel", e.name));
  console.log(await copy.text(), copy.bodyUsed);

  const looked = make(body());
  looked.body;
  const third = new Request(new Request(new Request(looked)));
  const clone = third.clone();
  console.log("copies", await third.text(), await clone.text());
}

const failing = make(new ReadableStream({ pull(c) { c.error(new Error("broken")); } }));
console.log("error", await new Request(failing).text().catch((e) => e.message));
let cancelled: any = "not cancelled";
const cancelling = new Request(make(new ReadableStream({ cancel(reason) { cancelled = reason; } })));
await cancelling.body!.cancel("enough");
await new Promise((done) => setTimeout(done, 1)); // the pipe passes it on
console.log("cancel", cancelled);
