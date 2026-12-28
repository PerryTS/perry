// A const that holds a builtin class is read by each `new` through it, before the
// arguments are evaluated: in its dead zone the read throws.
import * as buffer from "node:buffer";

const attempt = (f: () => unknown): string => {
  try { return String(f()); } catch (e) { return (e as Error).name + ": " + (e as Error).message; }
};
const evaluated: string[] = [];
const arg = <T>(name: string, value: T): T => { evaluated.push(name); return value; };

const uses: [string, () => unknown][] = [
  ["URL", () => pathOf("http://a.b/c?d=1")],
  ["URLSearchParams", () => param("q=1&r=2")],
  ["TextEncoder", () => byteLength("héllo")],
  ["TextDecoder", () => decoded([104, 105])],
  ["Blob", () => blobSize("abc")],
  ["method", () => new Endpoint().host("http://a.b/c")],
  ["default", () => withDefault()],
  ["retyped", () => retyped()],
  ["size", () => new Params("a=1&b=2").size + new NativeURL("http://a.b/?c=3").searchParams.size],
  ["destructured", () => new PatternURL("http://a.b/p").pathname],
];
const run = (when: string) => {
  for (const [name, use] of uses) console.log(when, name, attempt(use));
  console.log(when, "arguments", evaluated.splice(0).join());
};
class Endpoint {
  host(s: string) { return new NativeURL(arg("method", s)).host; }
}
run("before");

const NativeURL = globalThis.URL;
const Params = globalThis.URLSearchParams;
const Encoder = globalThis.TextEncoder;
const Decoder = globalThis.TextDecoder;
const NodeBlob = buffer.Blob;
const { URL: PatternURL } = globalThis;

function pathOf(s: string) { const u = new NativeURL(arg("URL", s)); return u.pathname; }
function param(s: string) { return new Params(arg("Params", s)).get("r"); }
function byteLength(s: string) { return new Encoder().encode(s).length; }
function decoded(bytes: number[]) { return new Decoder().decode(new Uint8Array(bytes)); }
function blobSize(s: string) { return new NodeBlob([arg("Blob", s)]).size; }
function withDefault(n = new Encoder().encode("ab").length) { return n; }
// The declared type does not hold: the variable is an ordinary object after the store.
function retyped() { let a: number[] = [1]; a = new NodeBlob(["x"]) as any; return a.length; }
run("after");

function inSwitch(op: number): unknown {
  switch (op) {
    case 0:
      const U = globalThis.URL;
      return new U("http://a.b/c").pathname;
    case 1:
      return new U(arg("switch", "http://a.b/c")).pathname;
    case 2:
      return (() => new U("http://a.b/c").pathname)();
    case 3:
      const P = globalThis.URLSearchParams;
    default:
      return new P("a=1&b=2").size + new P("c=3").toString() + JSON.stringify(new P("d=4").get("d"));
  }
}
for (const op of [0, 1, 2, 3, 4]) console.log("switch", op, attempt(() => inSwitch(op)));
console.log("switch arguments", evaluated.splice(0).join());

function inFunction(): string {
  const early = attempt(() => host("http://a.b/c"));
  const U = globalThis.URL;
  function host(s: string) { return new U(s).host; }
  const late = () => new U("http://c.d/e").host;
  return [early, host("http://a.b/c"), late(), new U("http://e.f/g").host].join(" | ");
}
console.log(inFunction());

function perIteration(): string {
  const seen: string[] = [];
  for (let i = 0; i < 2; i++) {
    const read = () => new Params("i=" + i).get("i");
    seen.push(attempt(read));
    const Params = globalThis.URLSearchParams;
    seen.push(attempt(read));
  }
  return seen.join(" | ");
}
console.log(perIteration());
