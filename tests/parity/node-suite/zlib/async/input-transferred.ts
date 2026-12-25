import * as zlib from "node:zlib";
import { promisify } from "node:util";

// The input of a one-shot call is held from the call on: moving its buffer
// away before the work runs changes nothing in the result.
const codecs: [string, string][] = [
  ["gzip", "gunzip"],
  ["deflate", "inflate"],
  ["deflateRaw", "inflateRaw"],
  ["gzip", "unzip"],
  ["brotliCompress", "brotliDecompress"],
  ["zstdCompress", "zstdDecompress"],
];
const views: Record<string, (buffer: ArrayBuffer) => any> = {
  ArrayBuffer: (buffer) => buffer,
  Uint8Array: (buffer) => new Uint8Array(buffer),
  part: (buffer) => new Uint8Array(buffer, 10, 100),
  Buffer: (buffer) => Buffer.from(buffer),
  DataView: (buffer) => new DataView(buffer, 5),
};
const api: any = zlib;
// Node reads the moved memory on another thread, so it must stay reachable.
const moved: ArrayBuffer[] = [];
const call = (name: string, input: any) => {
  const result = promisify(api[name])(input);
  moved.push((input.buffer ?? input).transfer());
  return result as Promise<Buffer>;
};
const copy = (bytes: Uint8Array) => {
  const buffer = new ArrayBuffer(bytes.length);
  new Uint8Array(buffer).set(bytes);
  return buffer;
};

for (const [compress, decompress] of codecs) {
  for (const [view, make] of Object.entries(views)) {
    for (const size of [200, 10_000]) {
      const packed = await call(compress, make(copy(new Uint8Array(size).fill(3))));
      const plain = await call(decompress, new Uint8Array(copy(packed)));
      console.log(compress, decompress, view, size, plain.length, plain.every((byte) => byte === 3));
    }
  }
}

// A view that is detached already has no bytes.
const detached = new Uint8Array(64).fill(1);
(detached.buffer as any).transfer();
console.log(zlib.gunzipSync(zlib.gzipSync(detached)).length);
console.log(zlib.brotliDecompressSync(zlib.brotliCompressSync(detached)).length);
console.log(zlib.gunzipSync(await promisify(zlib.gzip)("a string")).toString());
