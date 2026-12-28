// A codec keeps the bytes of a chunk that is transferred right after write().
import zlib from "node:zlib";

const codecs: [string, () => any, (bytes: Buffer) => Buffer][] = [
  ["gzip", zlib.createGzip, zlib.gunzipSync],
  ["deflate", zlib.createDeflate, zlib.inflateSync],
  ["deflateRaw", zlib.createDeflateRaw, zlib.inflateRawSync],
  ["brotli", zlib.createBrotliCompress, zlib.brotliDecompressSync],
  ["zstd", zlib.createZstdCompress, zlib.zstdDecompressSync],
];
for (const [name, create, decode] of codecs) {
  for (const last of [true, false]) {
    const input = new Uint8Array(300_000).fill(7);
    const codec = create();
    if (last) codec.end(input);
    else codec.write(input);
    (input.buffer as any).transfer();
    if (!last) codec.end();
    const parts: Buffer[] = [];
    for await (const part of codec) parts.push(part);
    const output = decode(Buffer.concat(parts));
    console.log(name, last, input.length, output.length, output.every((byte) => byte === 7));
  }
}
