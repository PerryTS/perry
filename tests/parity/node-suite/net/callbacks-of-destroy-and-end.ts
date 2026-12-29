// The callbacks of destroy, end, close and write on sockets, HTTP messages and HTTP/2 streams.
import net from "node:net";
import http from "node:http";
import http2 from "node:http2";
import fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
let log: string[] = [];
const L = (s: string) => log.push(s);
const show = (a: any[]) => a.length + ":" + a.map((x) => (x instanceof Error ? (x as any).code ?? x.message : String(x))).join(",");
const cb = (n: string) => (...a: any[]) => L(n + " " + show(a));
const wait = (n: number) => new Promise<void>((r) => setTimeout(r, n));
const flush = (n: string) => { console.log(n, "|", log.join(" > ")); log = []; };
const srv = net.createServer((s) => { s.on("error", () => {}); s.resume(); }).listen(0, "127.0.0.1");
await new Promise((r) => srv.on("listening", r));
const port = (srv.address() as any).port;
const conn = () => new Promise<any>((r) => { const s: any = net.connect(port, "127.0.0.1", () => r(s)); s.on("error", (e: any) => L("error " + (e.code ?? e.message))); s.on("close", (h: any) => L("close " + h)); });
const T: Record<string, (s: any) => void> = {
  "net destroy(null,cb)": (s) => { L("ret " + (s.destroy(null, cb("cb")) === s)); },
  "net destroy(err,cb)": (s) => { s.destroy(new Error("x"), cb("cb")); },
  "net destroy twice": (s) => { s.destroy(null, cb("c1")); s.destroy(null, cb("c2")); },
  "net end(cb)": (s) => { s.end(cb("end")); },
  "net end(x,cb)": (s) => { s.end("x", cb("end")); },
  "net end(x,enc,cb)": (s) => { s.end("x", "utf8", cb("end")); },
  "net write cb": (s) => { s.write("x", cb("w")); s.write("y", "utf8", cb("w2")); s.end(); },
  "net write after end": (s) => { s.end(); s.write("x", cb("w")); },
  "net write after destroy": (s) => { s.destroy(); s.write("x", cb("w")); s.end(cb("e")); },
  "net end twice": (s) => { s.end(cb("e1")); s.end(cb("e2")); },
  "net destroySoon": (s) => { s.write("x", cb("w")); s.destroySoon(); },
  "net resetAndDestroy": (s) => { s.resetAndDestroy(); },
};
for (const [n, f] of Object.entries(T)) { const s = await conn(); f(s); await wait(60); flush(n); }
srv.close(cb("srv")); await wait(80); srv.close(cb("srv2")); await wait(30); flush("net server close");

const dir = fs.mkdtempSync(join(tmpdir(), "perry-destroy-"));
process.on("exit", () => fs.rmSync(dir, { recursive: true, force: true }));
const files = dir + "/out.txt";
{ const w: any = fs.createWriteStream(files); w.on("error", (e: any) => L("error " + e.message)); w.on("close", () => L("close")); w.on("open", () => w.destroy(new Error("x"), cb("cb"))); await wait(40); flush("fs.write destroy"); }
{ const w: any = fs.createWriteStream(files); w.on("close", () => L("close")); w.close(cb("cl")); await wait(40); w.close(cb("cl2")); await wait(20); flush("fs.write close"); }
{ const w: any = fs.createReadStream(files); w.on("error", (e: any) => L("error " + e.message)); w.on("close", () => L("close")); w.on("open", () => w.destroy(new Error("x"), cb("cb"))); await wait(40); flush("fs.read destroy"); }
{ const w: any = fs.createReadStream(files); w.on("close", () => L("close")); w.close(cb("cl")); await wait(40); flush("fs.read close"); }

const hs = http.createServer((q, r: any) => {
  const u = q.url!; q.on("error", () => {}); r.on("error", (e: any) => L("res error " + (e.code ?? e.message))); r.on("close", () => L("res close"));
  if (u === "/end") r.end(cb("rend"));
  else if (u === "/endx") r.end("x", "utf8", cb("rend"));
  else if (u === "/twice") { r.end("x", cb("r1")); r.end(cb("r2")); setTimeout(() => r.end(cb("r3")), 10); }
  else if (u === "/twicex") { r.end("x"); r.end("y", cb("r2")); }
  else if (u === "/wae") { r.end("x"); r.write("y", cb("w")); }
  else if (u === "/w") { r.write("x", cb("w1")); r.write("y", "utf8", cb("w2")); r.end(); }
  else if (u === "/d") { r.write("x", cb("w1")); r.destroy(null, cb("d")); r.write("y", cb("w2")); r.end(cb("e")); }
  else if (u === "/de") { r.destroy(new Error("x"), cb("d")); }
  else if (u === "/qd") { (q as any).destroy(null, cb("qd")); }
  else { q.resume(); q.on("end", () => r.end("ok")); }
}).listen(0, "127.0.0.1");
await new Promise((r) => hs.on("listening", r));
const hp = (hs.address() as any).port;
for (const p of ["/end", "/endx", "/twice", "/twicex", "/wae", "/w", "/d", "/de", "/qd"]) {
  const q = http.get({ port: hp, host: "127.0.0.1", path: p, agent: false }, (r) => { r.on("error", () => {}); r.resume(); }); q.on("error", () => {});
  await wait(80); flush("http res " + p);
}
const C: Record<string, (q: any) => void> = {
  "req end(cb)": (q) => q.end(cb("end")),
  "req end(x,cb)": (q) => q.end("x", cb("end")),
  "req end twice": (q) => { q.end(cb("e1")); q.end(cb("e2")); },
  "req write": (q) => { q.write("x", cb("w1")); q.write("y", "utf8", cb("w2")); q.end(); },
  "req write after end": (q) => { q.end(); q.write("x", cb("w")); },
  "req destroy": (q) => { q.destroy(null, cb("d")); },
  "req destroy err": (q) => { q.destroy(new Error("x"), cb("d")); },
};
for (const [n, f] of Object.entries(C)) {
  const q: any = http.request({ port: hp, host: "127.0.0.1", path: "/n", method: "POST", agent: false }, (r) => { L("response"); r.resume(); });
  q.on("error", (e: any) => L("error " + (e.code ?? e.message))); q.on("close", () => L("close")); f(q); await wait(80); log = log.filter((x) => !x.startsWith("res ")); flush(n);
}
{ const q: any = http.get({ port: hp, host: "127.0.0.1", path: "/n", agent: false }, (r: any) => { r.on("close", () => L("rclose")); r.on("error", (e: any) => L("rerror " + e.message)); L("ret " + (r.destroy(new Error("x"), cb("d")) === r)); }); q.on("error", (e: any) => L("error " + e.message)); q.on("close", () => L("close")); await wait(80); log = log.filter((x) => !x.startsWith("res ")); flush("incoming destroy"); }
hs.close(cb("srv")); (hs as any).closeAllConnections(); await wait(60); flush("http server close");

const h2 = http2.createServer(); h2.on("stream", (s: any, h: any) => {
  s.on("error", (e: any) => L("s error " + (e.code ?? e.message))); s.on("close", () => L("s close"));
  const p = h[":path"]; s.respond();
  if (p === "/end") s.end("x", cb("end")); else if (p === "/w") { s.write("a", cb("w")); s.end("b", "utf8", cb("e")); }
  else if (p === "/d") s.destroy(null, cb("d")); else if (p === "/de") s.destroy(new Error("x"), cb("d")); else if (p === "/c") s.close(0, cb("c"));
  else { s.resume(); s.end("ok"); }
}); h2.listen(0, "127.0.0.1"); await new Promise((r) => h2.on("listening", r));
const cl: any = http2.connect("http://127.0.0.1:" + (h2.address() as any).port); cl.on("error", (e: any) => L("cl error " + e.message));
for (const p of ["/end", "/w", "/d", "/de", "/c"]) { const q = cl.request({ ":path": p }); q.on("error", () => {}); q.resume(); q.end(); await wait(60); flush("h2 server " + p); }
const H: Record<string, (q: any) => void> = {
  "h2 destroy": (q) => q.destroy(null, cb("d")), "h2 destroy err": (q) => q.destroy(new Error("x"), cb("d")), "h2 close": (q) => q.close(8, cb("c")), "h2 write destroy": (q) => { q.write("a", cb("w")); q.destroy(null, cb("d")); },
};
for (const [n, f] of Object.entries(H)) { const q = cl.request({ ":path": "/n", ":method": "POST" }); await wait(20); q.on("error", (e: any) => L("error " + (e.code ?? e.message))); q.on("close", () => L("close")); q.resume(); f(q); await wait(80); log = log.filter((x) => !x.startsWith("s ")); flush(n); }
cl.close(cb("clc")); await wait(40); h2.close(cb("srv")); await wait(40); flush("h2 close");
