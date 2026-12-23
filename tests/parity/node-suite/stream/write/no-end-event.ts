import { Readable, Writable, Duplex, PassThrough, finished } from "node:stream";
// `'end'` belongs to the readable side: a Writable finishes without one.
const settle = () => new Promise((r) => setTimeout(r, 5));
const watch = (name: string, s: any): any => {
  for (const event of ["end", "finish", "error", "close"]) {
    s.on(event, (e: any) => console.log(name, event, e?.message, s.writableFinished));
  }
  return s;
};
const write = (_c: any, _e: any, cb: any) => cb();
class Sink extends Writable {
  _write(_c: any, _e: any, cb: any) { setImmediate(cb); }
}
async function main(): Promise<void> {
  watch("option", new Writable({ write })).end("a");
  await settle();
  watch("empty", new Writable({ write })).end();
  await settle();
  watch("subclass", new Sink()).end("a", () => console.log("end callback"));
  await settle();
  watch("final fails", new Writable({ write, final(cb) { cb(new Error("form")); } })).end("a");
  await settle();
  watch("write fails", new Writable({ write(_c, _e, cb) { cb(new Error("disk")); } })).end("a");
  await settle();
  watch("cork", new Writable({ write })).cork();
  const piped = watch("piped", new Sink());
  Readable.from(["a", "b"]).pipe(piped);
  await settle();
  await settle();
  const done = new Sink();
  finished(done, (e) => console.log("finished", e, (done as any).readableEnded));
  done.end();
  await settle();
  // Streams with a readable side still end.
  watch("through", new PassThrough()).resume().end("a");
  await settle();
  const duplex = watch("duplex", new Duplex({ read() {}, write }));
  duplex.resume().end("a");
  await settle();
  duplex.push(null);
  await settle();
}
main();
