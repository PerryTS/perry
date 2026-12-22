// An init that builds other fetch objects must not take over the outer body,
// its bytes or its content type.

const bytes = new Uint8Array([1, 2, 3, 0, 255]);
const R: any = (globalThis as any)["Resp" + "onse"];
async function show(label: string, r: Response) {
  const t = r.headers.get("content-type");
  console.log(label, r.status, r.statusText, t, Array.from(new Uint8Array(await r.arrayBuffer())).join());
}
const nested = () => (new Response("inner").status, new Request("http://x/", { method: "POST", body: "in" }).method, 201);
await show("binary", new Response(bytes, { status: nested() }));
await show("string", new Response("outer", { status: nested(), statusText: "S" + nested(), headers: { a: String(nested()) } }));
await show("stream", new Response(new Response("streamed").body, { status: nested() }));
await show("blob", new Response(new Blob(["blob"]), { status: nested() }));
const init = { get status() { return nested(); } };
await show("getter", new Response(bytes, init));
await show("value", new R(bytes, init));
await show("value string", new R("outer", init));
const body = { toString() { new Response(bytes); return "text" + nested(); } };
await show("toString", new Response(body as any, { statusText: "a" + nested(), headers: new Headers({ "content-type": "q/r" }) }));
async function* gen() { yield new TextEncoder().encode("g1"); yield new TextEncoder().encode("g2"); }
await show("iterable", new Response(gen() as any, { status: nested() }));
