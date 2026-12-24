// Each callback starts the next operation, so one is due on every loop turn.
// Perry's guard against a spinning loop took that for a wedge and slept 1 ms
// per turn after 1,024 of them: 4 s or more for the 10,000 here, which take
// well under a second without the sleeps.
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import * as zlib from "node:zlib";

const COUNT = 10_000;
const chain = (start: (done: () => void) => void) =>
  new Promise<void>((resolve) => {
    let ran = 0;
    const next = () => (ran++ < COUNT ? start(next) : resolve());
    next();
  });

const file = process.argv[1];
const fd = fs.openSync(file, "r");
const buffer = Buffer.alloc(16);
const cases: [string, () => Promise<void>][] = [
  ["fs.read", () => chain((done) => fs.read(fd, buffer, 0, 16, 0, () => done()))],
  ["fs.stat", () => chain((done) => fs.stat(".", () => done()))],
  ["crypto.randomBytes", () => chain((done) => crypto.randomBytes(8, () => done()))],
  ["zlib.deflateRaw", () => chain((done) => zlib.deflateRaw(buffer, () => done()))],
  ["fs.createReadStream", () =>
    new Promise<void>((resolve) => {
      let chunks = 0;
      const read = () => {
        fs.createReadStream(file, { highWaterMark: 1 })
          .on("data", () => { chunks++; })
          .on("close", () => (chunks < COUNT ? read() : resolve()));
      };
      read();
    })],
];

for (const [name, run] of cases) {
  // A real wait: the guard starts counting from zero.
  await new Promise((resolve) => setTimeout(resolve, 5));
  const start = performance.now();
  await run();
  const ms = performance.now() - start;
  console.log(name, ms < 2500 ? "does not wait" : `took ${Math.round(ms)} ms`);
}
fs.closeSync(fd);
