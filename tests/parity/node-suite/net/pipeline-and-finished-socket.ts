// A socket is the source, the middle and the sink of a pipeline(), and finished() knows it.
import net from "node:net";
import { pipeline, finished, Readable, Writable } from "node:stream";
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
const echo = net.createServer({ allowHalfOpen: true }, (s) => { s.on("error", () => {}); s.pipe(s); });
await new Promise<void>((r) => echo.listen(0, "127.0.0.1", r)); const ep = (echo.address() as any).port;
await step("socket sink", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); const o: string[] = []; s.on("data", (d) => o.push(String(d))); s.on("end", () => log("end " + o.join(""))); s.on("close", done); pipeline(src(), s, (e) => log("cb " + code(e))); }));
await step("socket both", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); const o: string[] = []; pipeline(src(), s, collect(o), (e) => { log("cb " + code(e) + " " + o.join("")); done(); }); }));
await step("socket source", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); const o: string[] = []; s.end("xyz"); pipeline(s, collect(o), (e) => { log("cb " + code(e) + " " + o.join("")); done(); }); }));
await step("socket source fn", async (log) => { const s = net.connect(ep, "127.0.0.1"); const o: string[] = []; s.end("xyz"); await sp.pipeline(s, async (it: any) => { for await (const c of it) o.push(String(c)); }); log(o.join("")); });
await step("socket destroyed", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); const r = new Readable({ read() {} }); pipeline(r, s, (e) => { log("cb " + code(e) + " " + r.destroyed); done(); }); s.destroy(); }));
await step("finished socket", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); finished(s, (e) => { log("cb " + code(e)); done(); }); s.resume(); s.end("x"); }));
await step("finished socket destroyed", (log) => until((done) => { const s = net.connect(ep, "127.0.0.1"); finished(s, (e) => { log("cb " + code(e)); done(); }); s.destroy(); }));
await step("finished promise socket", async (log) => { const s = net.connect(ep, "127.0.0.1"); s.resume(); s.end("x"); await sp.finished(s); log("ok"); await wait(20); await sp.finished(s); log("again"); });
echo.close();
process.exit(0);
