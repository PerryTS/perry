// `request.body` is the stream of the body for every way to write the read, and
// only Request and Response have `body` and `bodyUsed`.
import { createServer } from "node:http";

const url = "http://a.test/";
const post = (body: any = "text", more: any = {}) => new Request(url, { method: "POST", body, ...more } as any);
const kind = (v: any) => (v === null ? "null" : v instanceof ReadableStream ? "stream" : typeof v);
const read = async (stream: any) => {
  let text = "";
  const decoder = new TextDecoder();
  for await (const chunk of stream) text += chunk instanceof Uint8Array ? decoder.decode(chunk, { stream: true }) : `<${typeof chunk}>`;
  return text;
};
const settle = async (name: string, run: () => any) => {
  try {
    console.log(name, "ok", await run());
  } catch (e: any) {
    console.log(name, e.name);
  }
};

class Own extends Request {}
class OwnResponse extends Response {}

// The receivers.
{
  const typed = new Request(url, { method: "POST", body: "text" });
  const untyped: any = post();
  const key = ["bo", "dy"].join("");
  const { body } = post();
  const { body: ofUntyped, bodyUsed } = post() as any;
  const parameter = (r: Request) => r.body;
  const untypedParameter = (r: any) => r.body;
  const destructuredParameter = ({ body }: any) => body;
  console.log("typed", kind(typed.body), "untyped", kind(untyped.body), "key", kind(untyped[key]));
  console.log("destructured", kind(body), kind(ofUntyped), bodyUsed);
  console.log("parameter", kind(parameter(post())), kind(untypedParameter(post())), kind(destructuredParameter(post())));
  console.log("subclass", kind(new Own(url, { method: "POST", body: "text" }).body), kind((new Own(url, { method: "POST", body: "text" }) as any)[key]));
  console.log("Reflect.get", kind(Reflect.get(post(), "body")), kind(post()?.body));
  for (const r of [post(), new Response("text"), new Own(url, { method: "POST", body: "text" }), new OwnResponse("text")] as any[]) {
    console.log("loop", kind(r.body), r.body === r.body, r.bodyUsed, r.body.locked, await read(r.body), r.bodyUsed);
  }
  console.log("same", typed.body === typed.body, untyped.body === untyped[key], typed.bodyUsed);
}

// No body.
for (const r of [new Request(url), new Request(url, { method: "POST" }), new Request(url, { method: "POST", body: null }), new Response(), new Response(null), new Own(url)] as any[]) {
  console.log("no body", r.body, r.bodyUsed, JSON.stringify(await r.text()), r.bodyUsed);
}
console.log("empty body", kind((post("") as any).body), JSON.stringify(await read(post("").body)));

// Every kind of body gives its bytes.
for (const [name, body] of [
  ["text", "h\u00e9 \u4e2d"],
  ["bytes", new Uint8Array([104, 105])],
  ["buffer", new Uint8Array([104, 105]).buffer],
  ["blob", new Blob(["hi"])],
  ["params", new URLSearchParams({ a: "1", b: "x y" })],
] as [string, any][]) {
  const r: any = post(body);
  console.log("kind", name, kind(r.body), await read(r.body), r.bodyUsed);
}
{
  const bytes = new Uint8Array(100_000).map((_, i) => i * 7);
  const chunks: Uint8Array[] = [];
  for await (const chunk of post(bytes).body as any) chunks.push(chunk);
  const all = Buffer.concat(chunks);
  console.log("bytes kept", all.length, all.equals(bytes));
}

// Reading `body` does not use it, a reader does, and the body methods still work.
{
  const r = post();
  r.body;
  console.log("looked at", r.bodyUsed, await r.text(), r.bodyUsed, kind(r.body), r.body!.locked);
  await settle("text again", () => r.text());
  await settle("reader of a read body", () => r.body!.getReader());
}
{
  const r: any = post('{"a":1}');
  r.body;
  console.log("json", (await r.json()).a);
  const b: any = post("abc", { headers: { "content-type": "text/x" } });
  b.body;
  const blob = await b.blob();
  console.log("blob", blob.type, await blob.text());
}
{
  const r = post();
  const reader = r.body!.getReader();
  console.log("locked", r.body!.locked, r.bodyUsed);
  await settle("text of a locked body", () => r.text());
  await settle("clone of a locked body", () => r.clone());
  const first = await reader.read();
  console.log("first", new TextDecoder().decode(first.value), first.done, r.bodyUsed);
  console.log("then", (await reader.read()).done);
}
{
  const r = post();
  await r.body!.cancel();
  console.log("cancelled", r.bodyUsed);
}

// Copies.
{
  const r = post();
  const held = r.body;
  const copy: any = new Request(r);
  console.log("copy", r.bodyUsed, copy.bodyUsed, kind(copy.body), await copy.text(), copy.bodyUsed, held!.locked);
  await settle("copy of a used one", () => new Request(r));
}
{
  const r = post();
  const copy = new Request(r, { body: "other", method: "PUT" });
  console.log("own body", r.bodyUsed, await copy.text(), await r.text());
}
{
  const r = post();
  const held = r.body;
  const clone = r.clone();
  console.log("clone", held!.locked, kind(r.body), kind(clone.body), await r.text(), await clone.text());
  const before = post();
  const other = before.clone();
  console.log("clone first", await read(before.body), before.bodyUsed, other.bodyUsed, await read(other.body));
}

// The stream as a body, and in a pipe.
console.log("into Response", await new Response(post().body).text());
console.log("into Request", await new Request(url, { method: "POST", body: post().body, duplex: "half" } as any).text());
{
  const r = post();
  let piped = "";
  await r.body!.pipeTo(new WritableStream({ write(chunk) { piped += new TextDecoder().decode(chunk); } }));
  console.log("pipeTo", piped, r.bodyUsed);
  console.log("pipeThrough", await read((post().body as any).pipeThrough(new TextDecoderStream()).pipeThrough(new TransformStream({ transform(t, c) { c.enqueue(new TextEncoder().encode(t.toUpperCase())); } }))));
  const [a, b] = post().body!.tee();
  console.log("tee", await read(a), await read(b));
}
{
  const server = createServer((req, res) => {
    let text = "";
    req.setEncoding("utf8");
    req.on("data", (d) => (text += d));
    req.on("end", () => res.end(`${req.method} ${text}`));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const at = `http://127.0.0.1:${(server.address() as any).port}/`;
  const looked = new Request(at, { method: "POST", body: "looked at" });
  looked.body;
  console.log("fetch(request)", await (await fetch(looked)).text(), looked.bodyUsed);
  const r = post("sent on");
  console.log("fetch(body)", await (await fetch(at, { method: "PUT", body: r.body, duplex: "half" } as any)).text(), r.bodyUsed);
  await new Promise((done) => server.close(done));
}

// Blob, File, FormData and Headers have neither.
for (const v of [new Blob(["a"]), new File(["a"], "n"), new FormData(), new Headers(), new URLSearchParams()] as any[]) {
  const used = ["body", "Used"].join("");
  const { bodyUsed, body } = v;
  console.log(v.constructor.name, v.bodyUsed, v[used], bodyUsed, "bodyUsed" in v, v.body, body, "body" in v);
}
console.log("typed", (new Blob(["a"]) as any).bodyUsed, (new File(["a"], "n") as any).bodyUsed, (new FormData() as any).bodyUsed);
