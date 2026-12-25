// A 'data' listener gives the stream another state while the chunks in front of
// a failed _read() are handed out: the flow goes on with the new buffer.
import { Duplex, Readable } from "node:stream";
const wait = (ms = 10) => new Promise((done) => setTimeout(done, ms));
const donor = (chunks: (string | null)[]): any => { const d = new Readable({ highWaterMark: 1000, read() {} }); for (const c of chunks) d.push(c); return d; };
const swap = (a: any, b: any) => { const own = a._readableState; a._readableState = b._readableState; b._readableState = own; };
const donors: Record<string, () => any[]> = {
  "open": () => [donor(["x", "y", "z"])],
  "ended": () => [donor(["x", "y", "z", null])],
  "empty": () => [donor([])],
  "empty and ended": () => [donor([null])],
  "two": () => [donor(["x", "y"]), donor(["p", "q", null])],
};
for (const kind of ["Readable", "Duplex"]) for (const [name, make] of Object.entries(donors)) for (const at of [1, 2, 4]) for (const back of [false, true]) {
  // Node reads an empty open state at once: that second failure emits 'close' again.
  if (kind === "Readable" && name === "empty") continue;
  const log: string[] = [];
  let reads = 0, taken = 0;
  const read = function (this: any) { if (reads++) throw new Error("boom"); for (const c of ["a", "b", "c", "d"]) this.push(c); };
  const stream: any = kind === "Readable" ? new Readable({ highWaterMark: 5, read }) : new Duplex({ readableHighWaterMark: 5, read, write(_c, _e, done) { done(); } });
  const others = make();
  await wait(1);
  stream.on("error", (e: Error) => log.push(e.message)).on("end", () => log.push("end")).on("close", () => log.push("close"));
  stream.on("data", (chunk: any) => {
    log.push(String(chunk));
    if (++taken === at) swap(stream, others[0]);
    else if (taken === at + 1 && (back || others[1])) swap(stream, back ? others[0] : others[1]);
  });
  await wait();
  console.log(kind, name, at, back, log.join(), stream.readableLength, others.map((o) => o.readableLength).join());
}
