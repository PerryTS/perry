// A receiver whose static type is a built-in class may still hold undefined or
// null: the member read throws the TypeError of GetValue (ECMA-262 6.2.5.5,
// 7.1.18) before the arguments are evaluated (13.3.6.1), an assignment after
// its value is evaluated (13.15.2), and `?.` gives undefined.
import { AsyncLocalStorage } from "node:async_hooks";
import * as http from "node:http";
import { BlockList, Socket } from "node:net";
import { Readable } from "node:stream";

const no = process.argv.length < 100;
let log = "";
function arg(): any {
  log += " arg";
  return "a";
}

function row(name: string, f: (n: any) => any) {
  for (const n of [undefined, null]) {
    log = "";
    try {
      const v = f(n);
      console.log(name, String(n), "value", v, log);
    } catch (e: any) {
      console.log(name, String(n), e instanceof TypeError, e.message, log);
    }
  }
}

// A variable that starts as an instance.
row("date call", (n) => { let e = new Date(); if (no) e = n; return e.getTime(); });
row("date setter", (n) => { let e = new Date(); if (no) e = n; return e.setHours(arg()); });
row("date utc", (n) => { let e = new Date(); if (no) e = n; return e.toUTCString(); });
row("date gmt", (n) => { let e = new Date(); if (no) e = n; return (e as any).toGMTString(); });
row("date opt", (n) => { let e = new Date(); if (no) e = n; return e?.getTime(); });
row("url get", (n) => { let e = new URL("http://a.b/"); if (no) e = n; return e.href; });
row("url set", (n) => { let e = new URL("http://a.b/"); if (no) e = n; e.pathname = arg(); return 1; });
row("url call", (n) => { let e = new URL("http://a.b/"); if (no) e = n; return e.toString(); });
row("url opt", (n) => { let e = new URL("http://a.b/"); if (no) e = n; return e?.pathname; });
row("params call", (n) => { let e = new URLSearchParams("a=1"); if (no) e = n; return e.get(arg()); });
row("params short", (n) => { let e = new URLSearchParams("a=1"); if (no) e = n; return (e as any).append(arg()); });
row("headers", (n) => { let e = new Headers(); if (no) e = n; return e.get(arg()); });
row("decoder call", (n) => { let e = new TextDecoder(); if (no) e = n; return e.decode(arg()); });
row("decoder get", (n) => { let e = new TextDecoder(); if (no) e = n; return e.encoding; });
row("encoder get", (n) => { let e = new TextEncoder(); if (no) e = n; return e.encoding; });
row("weakref", (n) => { let e = new WeakRef<object>({}); if (no) e = n; return e.deref(); });
row("storage", (n) => { let e = new AsyncLocalStorage<number>(); if (no) e = n; return e.getStore(); });
row("storage run", (n) => { let e = new AsyncLocalStorage<number>(); if (no) e = n; return e.run(arg(), () => 1); });
row("socket", (n) => { let e = new Socket(); if (no) e = n; return e.address(); });
row("block list", (n) => { let e = new BlockList(); if (no) e = n; return e.check(arg()); });
row("readable", (n) => { let e = new Readable({ read() {} }); if (no) e = n; return e.read(); });
row("readable get", (n) => { let e = new Readable({ read() {} }); if (no) e = n; return e.destroyed; });
row("agent set", (n) => { let e = new http.Agent(); if (no) e = n; e.maxSockets = arg(); return 1; });
row("agent call", (n) => { let e = new http.Agent(); if (no) e = n; return (e as any).getName(arg()); });

// A call with no node of its own, chosen by the static type: the arguments
// still come after the member read.
row("number fixed", (n) => { let e = Number(process.pid); if (no) e = n; return e.toFixed(arg()); });
row("date gmt argument", (n) => { let e = new Date(); if (no) e = n; return (e as Date & { toGMTString(a: any): string }).toGMTString(arg()); });
row("copy within", (n) => { let e = [1, 2]; if (no) e = n; return (e as any as { copyWithin(a: any): any }).copyWithin(arg()); });
function extra(a: number[], f: Float64Array, b: Buffer, r: Readable, i: number): any {
  return i === 0 ? (a as any).copyWithin(arg()) : i === 1 ? a.copyWithin(arg()) : i === 2 ? a.flat(arg()) : i === 3 ? f.keys(arg()) : i === 4 ? f.set(arg()) : i === 5 ? b.reduceRight(arg()) : i === 6 ? b.toSorted(arg()) : r.flatMap(arg());
}
for (let i = 0; i < 8; i++) row("extra " + i, (n) => extra(n, n, n, n, i));

// A parameter, a field, a call's result.
function param(e: Date, m: URL, a: number[], s: string, r: Map<string, number>, i: number): any {
  return i === 0 ? e.getDate() : i === 1 ? m.host : i === 2 ? a.indexOf(arg()) : i === 3 ? s.slice(arg()) : i === 4 ? r.get(arg()) : a.push(arg());
}
for (let i = 0; i < 6; i++) row("param " + i, (n) => param(n, n, n, n, n, i));
class Holder {
  url: URL = new URL("http://a.b/");
}
row("field url", (n) => { const h = new Holder(); if (no) h.url = n; return h.url.hash; });
let made = 0;
function make(n: any): Date { made++; return no ? n : new Date(0); }
row("result", (n) => make(n).getFullYear());
console.log("made", made);

// A real receiver is evaluated once and gives its value.
function real(): Date { made++; return new Date(86400000); }
console.log(real().getTime(), made, new URL("http://a.b/c").pathname, new TextEncoder().encoding);
process.exit(0);
