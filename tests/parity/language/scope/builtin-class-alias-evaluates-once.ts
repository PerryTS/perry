// An argument, a computed class member name and a class step around a `new` through a
// const that holds a builtin class run once and in order, also when they suspend.
import * as buffer from "node:buffer";
let log: string[] = [];
const s = <T>(n: string, v: T): T => { log.push(n); return v; };
const w = async <T>(n: string, v: T): Promise<T> => { log.push("<" + n); await null; log.push(n + ">"); return v; };
const show = async (name: string, f: () => unknown) => {
  let out: unknown;
  try { out = await f(); } catch (e) { out = (e as Error).name; }
  console.log(name, JSON.stringify(out), "|", log.splice(0).join(" "));
};

const forms: [string, () => unknown][] = [
  ["argument", async () => new U(await w("s", "http://a.b/c")).pathname],
  ["two arguments", async () => new U(s("s", "../e"), await w("b", "http://a.b/c/d")).href],
  ["chain", async () => new U(s("s", "http://a.b/?x=1")).searchParams.get(await w("n", "x"))],
  ["method", async () => new Params(await w("p", "a=1&b=2")).get(s("n", "b"))],
  ["json", async () => JSON.stringify(new U(await w("s", "http://a.b/c")))],
  ["loop", async () => { let t = ""; for (const [k] of new Params(await w("p", "a=1&b=2"))) t += await w(k, k); return t; }],
  ["encode", async () => new Encoder().encode(await w("t", "abc")).length],
  ["options", async () => new Decoder(await w("l", "utf-8"), { fatal: s("f", true) }).decode(new Uint8Array([104, 105]))],
  ["blob", async () => new NodeBlob([await w("a", "ab"), s("b", "c")]).size],
  ["class key", async () => { class A { [new U(await w("s", "http://k/")).host]() { return s("run", 7); } } return (new A() as any).k(); }],
  ["generator", () => { const g = parts(); g.next(); return g.next("http://a.b/g").value; }],
];
function* parts(): Generator<unknown, unknown, any> { return new U(yield s("ask", 0)).pathname; }

// One computed name in a class that can be defined again, in a function that calls no alias.
async function awaitedName(n: string) { class A { [await w(n, n)]() { return n; } } return (new A() as any)[n](); }
async function awaitedStatic(n: string) { class A { static [await w(n, n)] = s("value", n); } return (A as any)[n]; }

for (const [name, f] of forms) await show("before " + name, f);
const U = globalThis.URL;
const Params = globalThis.URLSearchParams;
const Encoder = globalThis.TextEncoder;
const Decoder = globalThis.TextDecoder;
const NodeBlob = buffer.Blob;
for (const [name, f] of forms) await show("after " + name, f);
for (const n of ["k", "l"]) {
  await show("awaited name", () => awaitedName(n));
  await show("awaited static", () => awaitedStatic(n));
}

async function inSwitch(op: number) {
  switch (op) {
    case 0:
      const V = globalThis.URL;
      return new V(await w("s", "http://a.b/c")).pathname;
    default:
      return new V(await w("s", "http://a.b/c")).pathname;
  }
}
for (const op of [0, 1]) await show("switch", () => inSwitch(op));
