import { Duplex, Transform, Writable } from "node:stream";
// `end()` on a stream that a failed write or `destroy()` has destroyed does
// not finish it: no `_final`, no flush, no 'finish', no success callback.
const settle = () => new Promise((r) => setTimeout(r, 60));
const full = (cb: any) => cb(new Error("disk full"));
const sink = (log: string[]) => ({
  read() {},
  write(_c: any, _e: any, cb: any) { full(cb); },
  writev(_cs: any, cb: any) { full(cb); },
  final(cb: any) { log.push("final"); cb(); },
});
const kinds: Record<string, (log: string[]) => any> = {
  writable: (log) => new Writable(sink(log)),
  duplex: (log) => new Duplex(sink(log)),
  transform: (log) => new Transform({
    transform(_c, _e, cb) { full(cb); },
    flush(cb) { log.push("flush"); cb(); },
  }),
};
const steps: Record<string, (s: any) => void> = {
  "one write": (s) => { s.write("a"); },
  "corked batch": (s) => { s.cork(); s.write("a"); s.write("b"); },
  "destroyed": (s) => { s.destroy(new Error("gone")); },
};
async function main(): Promise<void> {
  for (const [step, run] of Object.entries(steps)) {
    for (const [kind, create] of Object.entries(kinds)) {
      const log: string[] = [];
      const s = create(log);
      for (const event of ["error", "finish", "close"]) s.on(event, (e: any) => log.push(event + (e ? " " + e.message : "")));
      let ended = "not called";
      run(s);
      s.end((e: any) => { ended = e ? "failed" : "succeeded"; });
      await settle();
      console.log(step, "|", kind, "|", log.join(", "), "| end", ended, "|", s.writableFinished, s.destroyed);
    }
  }
  // A write that succeeded, its completion still queued or yet to come.
  for (const [when, done] of Object.entries({ sync: (cb: any) => cb(), async: (cb: any) => { setTimeout(cb, 3); } })) {
    const events: string[] = [];
    const s = new Writable({ write(_c, _e, cb) { done(cb); } });
    for (const event of ["error", "finish", "close"]) s.on(event, () => events.push(event));
    s.write("a");
    s.destroy();
    s.end();
    await settle();
    console.log("write, destroy, end |", when, "|", events.join(","), "|", s.writableFinished);
  }
}
main();
