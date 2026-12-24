// With autoDestroy: false a stream whose _read() threw stays, but emits no
// data, readable or end again. Its buffer is still taken.
import { Readable, Writable } from "node:stream";
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const make = (steps: (string | null)[], log: string[]) => {
  let calls = 0;
  const r: any = new Readable({ autoDestroy: false, read(this: any) { calls++; for (const s of steps) this.push(s); throw new Error("x"); } });
  r.on("end", () => log.push("end")).on("close", () => log.push("close"));
  return { r, calls: () => calls };
};
const late = (method: "push" | "unshift", log: string[]) => {
  let calls = 0;
  const r: any = new Readable({ autoDestroy: false, read(this: any) { calls++; setTimeout(() => log.push("returned " + this[method]("late")), 1); throw new Error("x"); } });
  r.on("error", () => log.push("error")).on("end", () => log.push("end"));
  return { r, calls: () => calls };
};
const cases: Record<string, (log: string[]) => Promise<any>> = {
  "read(0), then data": async (log) => { const m = make(["a"], log); m.r.on("error", () => log.push("error")); m.r.read(0); await wait(5); m.r.on("data", (d: any) => log.push("data " + d)); await wait(10); return m; },
  "paused in the error listener": async (log) => { const m = make(["a"], log); m.r.on("error", () => { log.push("error"); m.r.pause(); }); m.r.on("data", (d: any) => log.push("data " + d)); await wait(10); log.push("resume"); m.r.resume(); await wait(10); return m; },
  "push, end, then throw": async (log) => { const m = make(["a", null], log); m.r.on("error", () => log.push("error")); m.r.on("data", (d: any) => log.push("data " + d)); await wait(10); return m; },
  "end, then throw": async (log) => { const m = make([null], log); m.r.on("error", () => log.push("error")); m.r.on("data", (d: any) => log.push("data " + d)); await wait(10); return m; },
  "end, then throw, read(0) first": async (log) => { const m = make(["a", null], log); m.r.on("error", () => log.push("error")); m.r.read(0); await wait(5); m.r.resume(); await wait(10); return m; },
  "read() by hand": async (log) => { const m = make(["a", "b"], log); m.r.on("error", () => log.push("error")); log.push("got " + m.r.read()); log.push("got " + m.r.read()); await wait(10); log.push("got " + m.r.read()); return m; },
  "readable listener": async (log) => { const m = make(["a"], log); m.r.on("error", () => log.push("error")); m.r.on("readable", () => log.push("readable " + m.r.read())); await wait(10); return m; },
  "a later push, data listener": async (log) => { const m = late("push", log); m.r.on("data", (d: any) => log.push("data " + d)); await wait(10); return m; },
  "a later push, read() by hand": async (log) => { const m = late("push", log); log.push("got " + m.r.read()); await wait(10); log.push("got " + m.r.read()); return m; },
  "a later unshift, read() by hand": async (log) => { const m = late("unshift", log); log.push("got " + m.r.read()); await wait(10); log.push("got " + m.r.read()); return m; },
  "pipe": async (log) => { const m = make(["a"], log); m.r.on("error", () => log.push("error")); const w = new Writable({ write(c, _e, cb) { log.push("write " + c); cb(); } }); w.on("finish", () => log.push("finish")); m.r.pipe(w); await wait(10); return m; },
  "read again after undestroy": async (log) => { let n = 0; const r: any = new Readable({ read(this: any) { if (++n === 1) throw new Error("x"); this.push(n === 2 ? "b" : null); } }); r.on("error", () => log.push("error")); r.read(0); await wait(10); r._undestroy(); r.on("data", (d: any) => log.push("data " + d)).on("end", () => log.push("end")); await wait(10); return { r, calls: () => n }; },
  "the program's own error event": async (log) => { const r: any = new Readable({ autoDestroy: false, read() {} }); r.on("error", () => log.push("error")).on("data", (d: any) => log.push("data " + d)).on("end", () => log.push("end")); r.emit("error", new Error("mine")); r.push("a"); r.push(null); await wait(10); return { r, calls: () => 0 }; },
};
for (const [name, run] of Object.entries(cases)) { const log: string[] = []; const m = await run(log); console.log(name + ":", log.join(", "), "|", m.calls(), m.r.destroyed, m.r.readableEnded, m.r.readableLength); }
