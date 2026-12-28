// The arguments of a `new` through a const that holds a builtin class, and the code
// around it, run once and in order, also when they suspend. Before the declaration the
// read of the const throws and no argument runs.
import * as buffer from "node:buffer";
type Result = [string, Promise<unknown>, string];
const log: string[] = [];
const s = <T>(n: string, v: T): T => { log.push(n); return v; };
const w = async <T>(n: string, v: T): Promise<T> => { log.push("<" + n); await null; log.push(n + ">"); return v; };
const start = (name: string, f: () => unknown): Result => {
  const out = new Promise((resolve) => resolve(f())).catch((e) => (e as Error).name + ": " + (e as Error).message);
  return [name, out, log.splice(0).join(" ")];
};
const report = async (when: string, [name, out, first]: Result) => {
  const value = JSON.stringify(await out);
  console.log(when, name, value, "|", first, "|", log.splice(0).join(" "));
};

// Lowered before the declaration: the `new` reads the const as any other value.
const earlier = async () => new U(s("s", "../e"), await w("b", "http://a.b/c/d")).href;
const forms: [string, () => unknown][] = [
  ["argument", argument], ["arguments", twoArguments], ["chain", chain], ["method", method], ["json", json], ["loop", loop],
  ["encode", encode], ["options", options], ["blob", blob], ["class key", classKey], ["generator", generated], ["earlier", earlier],
];
const early = forms.map(([name, f]) => start(name, f));

const U = globalThis.URL;
const Params = globalThis.URLSearchParams;
const Encoder = globalThis.TextEncoder;
const Decoder = globalThis.TextDecoder;
const NodeBlob = buffer.Blob;

async function argument() { return new U(await w("s", "http://a.b/c")).pathname; }
async function twoArguments() { return new U(s("s", "../e"), await w("b", "http://a.b/c/d")).href; }
async function chain() { return new U(s("s", "http://a.b/?x=1")).searchParams.get(await w("n", "x")); }
async function method() { return new Params(await w("p", "a=1&b=2")).get(s("n", "b")); }
async function json() { return JSON.stringify(new U(await w("s", "http://a.b/c"))); }
async function loop() { let t = ""; for (const [k] of new Params(await w("p", "a=1&b=2"))) t += await w(k, k); return t; }
async function encode() { return new Encoder().encode(await w("t", "abc")).length; }
async function options() { return new Decoder(await w("l", "utf-8"), { fatal: s("f", true) }).decode(new Uint8Array([104, 105])); }
async function blob() { return new NodeBlob([await w("a", "ab"), s("b", "c")]).size; }
async function classKey() { class A { [new U(await w("s", "http://k/")).host]() { return s("run", 7); } } return (new A() as any).k(); }
function* parts(): Generator<unknown, unknown, any> { return new U(yield s("ask", 0)).pathname; }
function generated() { const g = parts(); g.next(); return g.next("http://a.b/g").value; }
async function inSwitch(op: number) {
  switch (op) {
    case 0:
      const V = globalThis.URL;
      return new V(await w("s", "http://a.b/c")).pathname;
    default:
      return new V(await w("s", "http://a.b/c")).pathname;
  }
}

// One computed name in a class that is defined again, in a function that uses no alias.
async function awaitedName(n: string) { class A { [await w(n, n)]() { return n; } } return (new A() as any)[n](); }
async function awaitedStatic(n: string) { class A { static [await w(n, n)]() { return n; } } return (A as any)[n](); }

// An argument that the constructor does not read is evaluated too.
const unread: [string, () => unknown][] = [
  ["encoder", () => new (Encoder as any)(s("a", 1), s("b", 2)).encoding],
  ["url", () => new (U as any)({ toString: () => s("text", "x") }, "http://a.b", s("c", 3)).href],
  ["params", () => new (Params as any)("a=1", s("b", 2)).get("a")],
  ["decoder", () => new (Decoder as any)("utf-8", {}, s("c", 3)).encoding],
  ["direct encoder", () => new (TextEncoder as any)(s("a", 1)).encoding],
  ["direct decoder", () => new (TextDecoder as any)("utf-8", {}, s("c", 3)).encoding],
  ["direct url", () => new (URL as any)("x", "http://a.b", s("c", 3)).href],
  ["direct params", () => new (URLSearchParams as any)("a=1", s("b", 2)).get("a")],
];

async function main() {
  for (const result of early) await report("before", result);
  for (const [name, f] of forms) await report("after", start(name, f));
  for (const [name, f] of unread) await report("unread", start(name, f));
  for (const op of [0, 1]) await report("switch", start(String(op), () => inSwitch(op)));
  for (const n of ["k", "l"]) for (const f of [awaitedName, awaitedStatic]) await report("class", start(f.name, () => f(n)));
}
main();
