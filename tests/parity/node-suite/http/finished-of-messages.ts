// Both forms of finished() know a client request, its answer, and the response of a server.
import http from "node:http";
import { finished } from "node:stream";
import * as sp from "node:stream/promises";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const code = (e: any) => (e ? e.code ?? e.message : "ok");
async function step(name: string, f: (log: (x: string) => void) => Promise<any> | any) {
  const l: string[] = [];
  try { await f((x) => l.push(x)); } catch (e: any) { l.push("throws " + code(e)); }
  console.log(name + ":", l.join(" | "));
}
const until = (arm: (done: () => void) => void, ms = 5000) =>
  new Promise<void>((r) => { const t = setTimeout(r, ms); arm(() => { clearTimeout(t); r(); }); });
const web = http.createServer((q, r) => { let n = 0; q.on("error", () => {}); q.on("data", (d) => (n += d.length)); q.on("end", () => r.end("got" + n)); });
await new Promise<void>((r) => web.listen(0, "127.0.0.1", r)); const wp = (web.address() as any).port;
await step("finished client request", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { finished(res, (e) => { log("res " + code(e)); done(); }); res.resume(); }); finished(req, (e) => log("req " + code(e))); req.end("x"); }));
await step("finished promise client request", async (log) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (r) => r.resume()); req.end("x"); await sp.finished(req); log("ok"); await wait(30); await sp.finished(req); log("again"); });
const messages = http.createServer(async (q, r) => {
  q.resume();
  finished(r, (e) => { logged("callback " + code(e)); });
  r.end("x");
  await sp.finished(r);
  logged("promise ok");
  await wait(20);
  await sp.finished(r);
  finished(r, (e) => { logged("closed " + code(e)); answered(); });
});
let logged = (_x: string) => {};
let answered = () => {};
await new Promise<void>((r) => messages.listen(0, "127.0.0.1", r));
await step("response", (log) => until((done) => {
  logged = log;
  answered = done;
  http.get({ port: (messages.address() as any).port, host: "127.0.0.1", agent: false }, (res) => res.resume());
}));

web.close();
messages.close();
process.exit(0);
