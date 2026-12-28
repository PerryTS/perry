// The pipes of a child are members of pipeline(), and finished() knows them.
import { spawn } from "node:child_process";
import { finished, pipeline, Readable, Writable } from "node:stream";
import * as sp from "node:stream/promises";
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
await step("child stdin", (log) => until((done) => { const c = spawn("cat"); const o: string[] = []; pipeline(c.stdout, collect(o), (e) => { log("out " + code(e) + " " + o.join("")); done(); }); pipeline(src(), c.stdin, (e) => log("in " + code(e))); }));
await step("child through", (log) => until((done) => { const c = spawn("cat"); c.stdout.on("data", () => {}); c.on("close", done); finished(c.stdin, (e) => log("fin " + code(e))); c.stdin.end("x"); }));
await step("child stdin promise", async (log) => { const c = spawn("cat"); const o: string[] = []; await Promise.all([sp.pipeline(src(), c.stdin), sp.pipeline(c.stdout, collect(o))]); log(o.join("")); });
