// What a stream had buffered when its _read() threw is still handed out before
// its error, a falsy thrown value is no error, and the failure stays with the state.
import { Readable, PassThrough, Writable } from "node:stream";
const wait = () => new Promise((done) => setTimeout(done, 10));
const boom = new Error("boom");
const failing = (chunks: number, thrown: any) => { let n = 0; return function (this: any) { if (n++ === chunks) throw thrown; this.push("c" + n); }; };
const show = async (name: string, stream: any, start: (log: string[]) => void) => {
  const log: string[] = [];
  stream.on("error", (e: any) => log.push("error " + (e?.message ?? e))).on("end", () => log.push("end")).on("close", () => log.push("close"));
  start(log);
  await wait();
  console.log(name + ":", log.join(", "), "|", stream.destroyed, stream.errored?.message, stream.readableLength);
};
for (const chunks of [1, 2, 3]) {
  for (const objectMode of [false, true]) {
    const r = new Readable({ objectMode, read: failing(chunks, boom) });
    await show(`data ${chunks} ${objectMode}`, r, (log) => r.on("data", (d) => log.push(String(d))));
  }
  const piped = new Readable({ read: failing(chunks, boom) });
  await show("pipe " + chunks, piped, (log) => piped.pipe(new Writable({ write(c, _e, done) { log.push(String(c)); done(); } })));
}
for (const autoDestroy of [true, false]) {
  const both = new Readable({ autoDestroy, read() { this.push("a"); this.push("b"); throw new Error("after push"); } });
  await show("push, then throw " + autoDestroy, both, (log) => both.on("data", (d) => log.push(String(d))));
  const ended = new Readable({ autoDestroy, read() { this.push("a"); this.push(null); throw new Error("after end"); } });
  await show("end, then throw " + autoDestroy, ended, (log) => ended.on("data", (d) => log.push(String(d))));
  for (const thrown of [undefined, null, 0, "", false, NaN, "text"]) {
    const r = new Readable({ autoDestroy, objectMode: true, read: failing(1, thrown) });
    await show(`throws ${typeof thrown} ${thrown} ${autoDestroy}`, r, (log) => r.on("data", (d) => log.push(String(d))));
  }
  for (const encoding of ["utf8", "base64"] as const) for (const method of ["push", "unshift"] as const) {
    const r = new Readable({ autoDestroy, encoding, read() { this.push(Buffer.from([0xe2, 0x82])); throw new Error("half a character"); } });
    await show(`${encoding}, ${method}(null) ${autoDestroy}`, r, (log) => { r.on("data", (d) => log.push(d)); setTimeout(() => r[method](null as any), 2); });
  }
  // A failed stream reads from the state of another one, and that one gets the failure.
  const failed: any = new Readable({ autoDestroy, read: failing(0, boom) });
  await show("failed " + autoDestroy, failed, () => failed.read(0));
  const next: any = new Readable({ read() {} });
  next.push("new");
  next.push(null);
  const own = failed._readableState;
  failed._readableState = next._readableState;
  await show("another state " + autoDestroy, failed, (log) => failed.on("data", (d: any) => log.push(String(d))));
  const healthy: any = new PassThrough();
  healthy._readableState = own;
  console.log("the failed state", healthy.push("late"));
}
