// A client request is a member of pipeline(), and pipe() knows it.
import http from "node:http";
import { pipeline, Readable, PassThrough, Writable } from "node:stream";
import * as sp from "node:stream/promises";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const src = () => Readable.from([Buffer.from("abc"), Buffer.from("def")]);
const code = (e: any) => (e ? e.code ?? e.message : "ok");
const collect = (out: string[]) => new Writable({ write(c, _e, cb) { out.push(String(c)); cb(); } });
async function step(name: string, f: (log: (x: string) => void) => Promise<any> | any) {
  const l: string[] = [];
  try { await f((x) => l.push(x)); } catch (e: any) { l.push("throws " + code(e)); }
  console.log(name + ":", l.join(" | "));
}
const until = (arm: (done: () => void) => void, ms = 5000) =>
  new Promise<void>((r) => { const t = setTimeout(r, ms); arm(() => { clearTimeout(t); r(); }); });
const web = http.createServer((q, r) => { let n = 0; q.on("error", () => {}); q.on("data", (d) => (n += d.length)); q.on("end", () => r.end("got" + n)); });
await new Promise<void>((r) => web.listen(0, "127.0.0.1", r)); const wp = (web.address() as any).port;
await step("client request", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { const o: string[] = []; pipeline(res, collect(o), (e) => { log("res " + code(e) + " " + o.join("")); done(); }); }); pipeline(src(), req, (e) => log("cb " + code(e))); }));
await step("client request promise", async (log) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }); const got = new Promise<any>((r) => req.on("response", r)); await sp.pipeline(src(), req); log("sent"); const o: string[] = []; await sp.pipeline(await got, async (s: any) => { for await (const c of s) o.push(String(c)); }); log(o.join("")); });
await step("client request through", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { res.resume(); done(); }); pipeline(src(), new PassThrough(), req, (e) => log("cb " + code(e))); }));
await step("client request from generator", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { const o: string[] = []; res.on("data", (d) => o.push(String(d))); res.on("end", () => { log(o.join("")); done(); }); }); pipeline(async function* () { yield "abc"; await wait(3); yield "def"; }, req, (e) => log("cb " + code(e))); }));
await step("client request from array", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { const o: string[] = []; res.on("data", (d) => o.push(String(d))); res.on("end", () => { log(o.join("")); done(); }); }); pipeline(["abc", "def"], req, (e: any) => log("cb " + code(e))); }));
await step("client request fn stage", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { const o: string[] = []; res.on("data", (d) => o.push(String(d))); res.on("end", () => { log(o.join("")); done(); }); }); pipeline(src(), async function* (s: any) { for await (const c of s) { yield String(c).toUpperCase(); await wait(1); } }, req, (e: any) => log("cb " + code(e))); }));
await step("client request refused", (log) => until((done) => { const req = http.request({ port: 1, host: "127.0.0.1", method: "POST", agent: false }); pipeline(new Readable({ read() {} }), req, (e) => { log("cb " + code(e)); done(); }); }));
await step("client request destroyed", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }); req.on("error", () => {}); const s = new Readable({ read() {} }); pipeline(s, req, (e) => { log("cb " + code(e) + " src " + s.destroyed); done(); }); req.destroy(); }));
await step("client request source fails", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }); req.on("error", () => {}); pipeline(new Readable({ read() { this.destroy(new Error("bad")); } }), req, (e) => { log("cb " + code(e) + " destroyed " + req.destroyed); done(); }); }));
await step("client request events", (log) => until((done) => { const req = http.request({ port: wp, host: "127.0.0.1", method: "POST", agent: false }, (res) => { res.resume(); res.on("end", done); }); for (const e of ["pipe", "unpipe", "finish"]) req.on(e, () => log(e)); src().pipe(req); }));

web.close();
process.exit(0);
