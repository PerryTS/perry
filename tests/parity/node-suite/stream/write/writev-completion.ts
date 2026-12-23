import { Duplex, Writable } from "node:stream";
// `_writev` is one write in flight: its callback completes every write of the
// batch, with its error, and nothing is written or finished before that.
const settle = () => new Promise((r) => setTimeout(r, 15));
type Done = (cb: (e?: Error | null) => void) => void;
const shown = (c: any): string => typeof c.chunk === "string" || Buffer.isBuffer(c.chunk) ? String(c.chunk) : JSON.stringify(c.chunk);
const encoded = (c: any): string => shown(c) + "/" + c.encoding;
class Method extends Writable {
  log: string[] = [];
  done: Done = () => {};
  _write(c: any, _e: any, cb: any) { this.log.push("_write " + c); cb(); }
  _writev(cs: any[], cb: any) { this.log.push("_writev " + cs.map(encoded).join("+")); this.done(cb); }
}
const option = (Base: any, options: any = {}) => (log: string[], done: Done): any => new Base({
  read() {},
  write(c: any, _e: any, cb: any) { log.push("_write " + c); cb(); },
  writev(cs: any[], cb: any) { log.push("_writev " + cs.map(options.objectMode ? shown : encoded).join("+")); done(cb); },
  ...options,
});
const kinds: Record<string, (log: string[], done: Done) => any> = {
  writable: option(Writable),
  "small mark": option(Writable, { highWaterMark: 2 }),
  objects: option(Writable, { objectMode: true }),
  strings: option(Writable, { decodeStrings: false }),
  duplex: option(Duplex),
  method: (log, done) => { const s = new Method(); s.log = log; s.done = done; return s; },
};
const outcomes: Record<string, Done> = {
  "sync success": (cb) => cb(),
  "async success": (cb) => { setTimeout(cb, 3); },
  "sync failure": (cb) => cb(new Error("disk full")),
  "async failure": (cb) => { setTimeout(() => cb(new Error("disk full")), 3); },
  "no completion": () => {},
};
const batch = (s: any, log: string[], chunks: any[]): void => {
  s.cork();
  for (const c of chunks) s.write(c, (e: any) => log.push("callback " + (typeof c === "object" ? "object" : c) + " " + (e?.message ?? "ok")));
  s.uncork();
};
async function main(): Promise<void> {
  for (const [outcome, done] of Object.entries(outcomes)) {
    for (const [kind, create] of Object.entries(kinds)) {
      const log: string[] = [];
      const s = create(log, done);
      for (const event of ["drain", "error", "finish", "close"]) s.on(event, (e: any) => log.push(event + (e ? " " + e.message : "")));
      const chunks = kind === "objects" ? [{ a: 1 }, "b", { c: 3 }] : ["a", "b", "c"];
      setTimeout(() => {
        batch(s, log, chunks);
        if (outcome !== "sync failure") log.push("length " + s.writableLength);
        if (!outcome.endsWith("failure")) {
          // A second batch and the end wait for the first.
          batch(s, log, ["d", "e"]);
          s.end(() => log.push("end callback"));
        }
      }, 1);
      await settle();
      console.log(outcome, "|", kind, "|", s.destroyed, s.writableFinished, "|", log.join(", "));
    }
  }
  // Without callbacks a failure is still an 'error'.
  const quiet = new Writable({ writev(_c, cb) { setTimeout(() => cb(new Error("quiet")), 1); } });
  quiet.on("error", (e) => console.log("error", e.message));
  quiet.cork();
  quiet.write("a");
  quiet.write("b");
  quiet.uncork();
  await settle();
}
main();
