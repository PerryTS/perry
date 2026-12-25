// pause() does nothing on a destroyed stream: neither a listener that pauses nor
// a full pipe destination keeps back what was buffered when _read() threw. A
// pause() before the throw still holds the buffer.
import { Readable, Writable } from "node:stream";
const wait = (ms = 30) => new Promise((done) => setTimeout(done, ms));
const make = (at: number, highWaterMark: number, objectMode: boolean, log: string[]) => {
  let n = 0;
  const r = new Readable({ highWaterMark, objectMode, read() { if (++n === at) throw new Error("boom"); this.push("c" + n); } });
  return r.on("error", () => log.push("error")).on("close", () => log.push("close"));
};
for (const highWaterMark of [1, 4]) for (const at of [2, 4, 6]) {
  const log: string[] = [];
  const r = make(at, highWaterMark, false, log);
  r.on("pause", () => log.push("pause"));
  r.on("data", (d) => { log.push(String(d)); r.pause(); setTimeout(() => r.resume(), 1); });
  await wait();
  console.log("data", highWaterMark, at, log.join(","), r.readableLength, r.isPaused(), r.readableFlowing);
  for (const objectMode of [false, true]) {
    const written: string[] = [], events: string[] = [];
    const piped = make(at, highWaterMark, objectMode, events);
    piped.pipe(new Writable({ highWaterMark: 1, write(c, _e, done) { written.push(String(c)); setTimeout(done, 1); } }));
    await wait();
    console.log("pipe", highWaterMark, at, objectMode, written.join(","), events.join(","), piped.readableLength);
  }
}
{
  const log: string[] = [];
  const r = make(3, 100, false, log);
  r.on("data", (d) => log.push(String(d)));
  r.pause();
  r.read(0);
  await wait();
  r.resume();
  await wait();
  console.log("paused before", log.join(","), r.readableLength, r.isPaused());
}
{
  const log: string[] = [];
  const r = new Readable({ read() {} });
  r.on("pause", () => log.push("pause"));
  r.resume();
  r.destroy();
  r.pause();
  await wait();
  console.log("healthy, destroyed", log.join(","), r.isPaused(), r.readableFlowing);
}
{
  // Many chunks left for a full destination: no listener for each of them.
  let n = 0, most = 0;
  const written: string[] = [];
  process.on("warning", (warning) => console.log("warning", warning.name));
  const r = new Readable({ objectMode: true, highWaterMark: 20, read() { if (++n === 41) throw new Error("boom"); this.push("c" + n); } });
  const w = new Writable({ highWaterMark: 1, write(c, _e, done) { written.push(String(c)); most = Math.max(most, w.listenerCount("drain")); setTimeout(done, 1); } });
  r.on("error", () => written.push("error")).pipe(w);
  await wait(200);
  console.log("many", written.length, written.at(-1), most <= 1);
}
