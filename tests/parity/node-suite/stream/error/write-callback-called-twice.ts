// The callback of `_write` completes one write: a second call is an error.
import { Transform, Writable } from "node:stream";
import { setTimeout as wait } from "node:timers/promises";

async function run(name: string, stream: any, feed: (stream: any) => void = (s) => s.write("a")) {
  const log: string[] = [];
  stream.on("error", (e: any) => log.push(e.name + " " + e.code + " " + e.message));
  stream.on("close", () => log.push("close"));
  feed(stream);
  await wait(30);
  console.log(name, log.join("; "), stream.destroyed, stream.errored?.code);
}
await run("same call", new Writable({ write(_c, _e, done) { done(); done(); } }));
await run("later", new Writable({ write(_c, _e, done) { setTimeout(() => { done(); done(); }, 1); } }));
await run("one and one", new Writable({ write(_c, _e, done) { done(); setTimeout(done, 1); } }));
await run("with a write callback", new Writable({ write(_c, _e, done) { done(); done(); } }), (s) => s.write("a", () => {}));
await run("after an error", new Writable({ write(_c, _e, done) { done(new Error("first")); done(); } }));
await run("no autoDestroy", new Writable({ autoDestroy: false, write(_c, _e, done) { done(); done(); } }));
await run("object mode", new Writable({ objectMode: true, write(_c, _e, done) { done(); done(); } }), (s) => s.write({}));
await run("writev", new Writable({ writev(_c, done) { done(); done(); } }), (s) => { s.cork(); s.write("a"); s.write("b"); s.uncork(); });
await run("transform", new Transform({ transform(_c, _e, done) { done(); done(); } }));
let calls = 0;
await run("once for each write", new Writable({ write(_c, _e, done) { calls++; done(); } }), (s) => { for (let i = 0; i < 5; i++) s.write("a"); s.end(); });
console.log("calls", calls);
