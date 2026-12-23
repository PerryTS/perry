import { PassThrough } from "node:stream";

// The body of a Request is read when it is consumed, not when it is built.
function late(parts: number, fail?: Error) {
  let n = 0;
  return new ReadableStream({
    async pull(c) {
      await new Promise((r) => setTimeout(r, 2));
      if (n++ < parts) c.enqueue(new TextEncoder().encode("abc"));
      else if (fail) c.error(fail);
      else c.close();
    },
  });
}
const post = (body: any, more: any = {}) =>
  new Request("http://a/", { method: "POST", body, duplex: "half", ...more } as any);
const attempt = async (name: string, run: () => any) => {
  try {
    console.log(name, await run());
  } catch (e: any) {
    console.log(name, "throws", e.name, e.message);
  }
};

await attempt("text", () => post(late(3)).text());
await attempt("arrayBuffer", async () => (await post(late(3)).arrayBuffer()).byteLength);
await attempt("bytes", async () => (await post(late(3)).bytes()).length);
await attempt("blob", async () => {
  const blob = await post(late(3), { headers: { "content-type": "text/x" } }).blob();
  return `${blob.size} ${blob.type}`;
});
await attempt("json", () => {
  const body = new ReadableStream({
    async start(c) {
      for (const part of ['{"a":', "[1,2]}"]) {
        await new Promise((r) => setTimeout(r, 2));
        c.enqueue(new TextEncoder().encode(part));
      }
      c.close();
    },
  });
  return post(body).json().then(JSON.stringify);
});
await attempt("formData", async () => {
  const body = new ReadableStream({
    async start(c) {
      await new Promise((r) => setTimeout(r, 2));
      c.enqueue(new TextEncoder().encode("a=1&b=2"));
      c.close();
    },
  });
  const form = await post(body, { headers: { "content-type": "application/x-www-form-urlencoded" } }).formData();
  return `${form.get("a")} ${form.get("b")}`;
});
await attempt("error", () => post(late(2, new RangeError("cut"))).text());

const used = post(late(1));
console.log("before", used.bodyUsed, used.body instanceof ReadableStream, used.body === used.body);
const reading = used.text();
console.log("during", used.bodyUsed, (used.body as any).locked);
console.log("after", await reading, used.bodyUsed);
await attempt("again", () => used.text());
await attempt("clone used", () => used.clone());
await attempt("copy used", () => new Request(used));

const stream = late(3);
const same = post(stream);
console.log("same stream", same.body === stream);
const reader = same.body!.getReader();
const first = await reader.read();
console.log("chunk", new TextDecoder().decode(first.value as any), same.bodyUsed);
await attempt("read in part", () => same.text());

const original = post(late(3));
const clone = original.clone();
console.log("clone", await clone.text(), await original.text());

const source = post(late(3));
const copy = new Request(source);
console.log("copy", source.bodyUsed, copy.bodyUsed, await copy.text());
await attempt("copied from", () => source.text());

const override = post(late(3));
console.log("override", await new Request(override, { body: "new" }).text(), override.bodyUsed, await override.text());

class Sub extends Request {}
console.log("subclass", await new Sub("http://a/", { method: "POST", body: late(2), duplex: "half" } as any).text());

const locked = late(1);
locked.getReader();
await attempt("locked", () => post(locked));
const read = late(1);
const r1 = read.getReader();
await r1.read();
r1.releaseLock();
await attempt("disturbed", () => post(read));
await attempt("locked response", () => new Response(locked));
await attempt("disturbed response", () => new Response(read));

// An async iterable is a stream too.
async function* parts(fail?: Error) {
  for (const part of ["a", "b"]) {
    await new Promise((r) => setTimeout(r, 2));
    yield new TextEncoder().encode(part);
  }
  if (fail) throw fail;
}
const kinds: [string, (body: any) => any][] = [["request", post], ["response", (body) => new Response(body)]];
for (const [kind, wrap] of kinds) {
  await attempt(kind + " generator", () => wrap(parts()).text());
  await attempt(kind + " failing generator", () => wrap(parts(new RangeError("cut"))).text());
  const destroyed = new PassThrough();
  destroyed.write("x");
  setTimeout(() => destroyed.destroy(), 5);
  await attempt(kind + " destroyed stream", () => wrap(destroyed).text());
}
