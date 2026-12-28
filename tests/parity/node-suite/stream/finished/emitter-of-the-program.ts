// An emitter with on() and write() is a stream too: it can end without 'finish', and its on() can throw.
import { EventEmitter } from "node:events";
import { finished, pipeline, Readable } from "node:stream";
import * as sp from "node:stream/promises";

const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
const legacy = (close: boolean, stays: boolean) => {
  const emitter: any = new EventEmitter();
  emitter.writable = true;
  emitter.write = () => true;
  emitter.end = () => {
    emitter.writable = stays;
    emitter.emit("end");
    if (close) emitter.emit("close");
  };
  return emitter;
};
for (const close of [false, true]) {
  for (const stays of [false, true]) {
    const log: string[] = [];
    const report = (name: string) => (error: any) => log.push(`${name} ${error ? error.code : "ok"}`);
    const one = legacy(close, stays);
    finished(one, report("finished"));
    one.end();
    pipeline(Readable.from(["a"]), legacy(close, stays), report("pipeline"));
    await wait(20);
    console.log(close, stays, log.sort().join());
  }
}
const refuses: any = { on() { throw new Error("no listeners"); }, write() {}, writable: true };
await sp.finished(refuses).catch((error) => console.log("rejected", error.message));
process.exit(0);
