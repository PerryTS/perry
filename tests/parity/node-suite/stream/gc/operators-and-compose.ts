// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17784 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1
// Collections that move the streams while the operators and compose() wait.
import { PassThrough, Readable, Transform } from "node:stream";
import { createGzip, gunzipSync } from "node:zlib";

const text = (stream: Readable) =>
  new Promise((resolve) => {
    let all = "";
    stream.on("data", (chunk) => { all += chunk; });
    stream.on("end", () => resolve(all));
  });
const change = (map: (text: string) => string) =>
  new Transform({ transform(chunk, _encoding, callback) { callback(null, map(String(chunk))); } });
const upper = change((part) => part.toUpperCase());
const reverse = change((part) => [...part].reverse().join(""));
const composed = [
  text((Readable.from(["a", "b"]) as any).compose(new PassThrough())),
  text((Readable.from(["ab", "cd"]) as any).compose(upper).compose(reverse)),
];
console.log(await Promise.all(composed));

const later = (count: number) => {
  const source = new Readable({ objectMode: true, read() {} });
  let next = 0;
  const step = () => {
    source.push(next < count ? { id: `item-${next}` } : null);
    if (next++ < count) setImmediate(step);
  };
  setImmediate(step);
  return source;
};
const mapped = later(4)
  .map(async (item) => ({ name: `${item.id}!` }), { concurrency: 2 })
  .filter((item) => !item.name.includes("1"))
  .flatMap(async function* (item: { name: string }) { yield item.name; yield item.name.toUpperCase(); })
  .drop(1)
  .take(4);
console.log(await mapped.toArray());
const failed = later(3).map((item) => { throw new Error(`refused ${item.id}`); });
await failed.toArray().catch((error) => console.log(error.message));

const gzip = createGzip();
gzip.end(new Uint8Array(50_000).fill(65));
const parts: Buffer[] = [];
for await (const part of gzip) parts.push(part);
let size = 0;
for (const byte of gunzipSync(Buffer.concat(parts))) size += byte === 65 ? 1 : 0;
console.log(size);
