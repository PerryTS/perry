import * as zlib from "node:zlib";

const text = "a" + String.fromCharCode(0xd83d) + "b";
console.log(zlib.gunzipSync(zlib.gzipSync(text)).toString("hex"));
console.log(zlib.inflateRawSync(zlib.deflateRawSync(text)).toString("hex"));
console.log(zlib.brotliDecompressSync(zlib.brotliCompressSync(text)).toString("hex"));
const gzip = zlib.createGzip();
const parts: Buffer[] = [];
gzip.on("data", (part) => parts.push(part));
gzip.on("end", () => console.log(zlib.gunzipSync(Buffer.concat(parts)).toString("hex")));
gzip.write(text);
gzip.end(text);
