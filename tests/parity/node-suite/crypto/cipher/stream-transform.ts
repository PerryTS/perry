// Cipheriv / Decipheriv are LazyTransforms: written chunks are update(),
// end() is final(), and the auth tag is readable once the stream is done.
// Cipheriv / Decipheriv 是 LazyTransform：寫入即 update()、end() 即 final()。
import { createCipheriv, createDecipheriv } from "node:crypto";
import { Readable, Transform, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { Buffer } from "node:buffer";

const key = Buffer.alloc(32);
const iv = Buffer.alloc(12);
const plain = Buffer.from("0123456789abcdef".repeat(5000));

function sink(out: Buffer[]): Writable {
  return new Writable({ write(chunk, _enc, cb) { out.push(chunk); cb(); } });
}

const c0 = createCipheriv("aes-256-gcm", key, iv);
console.log("instanceof Transform:", c0 instanceof Transform);
console.log("methods:", typeof c0.pipe, typeof c0.on, typeof c0.write, typeof c0.end, typeof c0.read);

// pipeline() with a GCM cipher, then getAuthTag() after it settles.
const enc: Buffer[] = [];
const cipher = createCipheriv("aes-256-gcm", key, iv);
await pipeline(Readable.from([plain.subarray(0, 30000), plain.subarray(30000)]), cipher, sink(enc));
const ct = Buffer.concat(enc);
const tag = cipher.getAuthTag();
console.log("ct", ct.length, ct.subarray(0, 8).toString("hex"), ct.subarray(-8).toString("hex"));
console.log("tag", tag.toString("hex"));

// The same through update()/final().
const c2 = createCipheriv("aes-256-gcm", key, iv);
const ct2 = Buffer.concat([c2.update(plain), c2.final()]);
console.log("same as update/final:", ct2.equals(ct), c2.getAuthTag().equals(tag));

// setAuthTag() before end(), on('data') + write/end.
const dec: Buffer[] = [];
const d = createDecipheriv("aes-256-gcm", key, iv);
d.setAuthTag(tag);
d.on("data", (chunk: Buffer) => dec.push(chunk));
await new Promise<void>((resolve, reject) => {
  d.on("end", resolve);
  d.on("error", reject);
  d.write(ct.subarray(0, 100));
  d.end(ct.subarray(100));
});
console.log("decrypted equal:", Buffer.concat(dec).equals(plain));

// A tampered byte fails authentication as a stream error.
const bad = Buffer.from(ct);
bad[7] ^= 1;
const d2 = createDecipheriv("aes-256-gcm", key, iv);
d2.setAuthTag(tag);
try {
  await pipeline(Readable.from([bad]), d2, sink([]));
  console.log("tampered: resolved");
} catch (e: any) {
  console.log("tampered rejected:", e.message, e.code);
}

// A GCM decipher ended without a tag.
const d3 = createDecipheriv("aes-256-gcm", key, iv);
try {
  await pipeline(Readable.from([ct]), d3, sink([]));
  console.log("no tag: resolved");
} catch (e: any) {
  console.log("no tag rejected:", e.message);
}

// CBC through pipe(), read() after 'readable'.
const cbcKey = Buffer.alloc(16, 1);
const cbcIv = Buffer.alloc(16, 2);
const cbc = createCipheriv("aes-128-cbc", cbcKey, cbcIv);
const cbcOut: Buffer[] = [];
await new Promise<void>((resolve) => {
  Readable.from([Buffer.from("hello "), Buffer.from("world")]).pipe(cbc).pipe(sink(cbcOut)).on("finish", resolve);
});
const cbcCt = Buffer.concat(cbcOut);
console.log("cbc", cbcCt.toString("hex"));
const cbcD = createDecipheriv("aes-128-cbc", cbcKey, cbcIv);
cbcD.end(cbcCt);
await new Promise<void>((resolve) => cbcD.once("readable", resolve));
console.log("cbc read:", String(cbcD.read()));

// A wrong key gives bad decrypt as an error event.
const wrong = createDecipheriv("aes-128-cbc", Buffer.alloc(16, 9), cbcIv);
try {
  await pipeline(Readable.from([cbcCt]), wrong, sink([]));
  console.log("wrong key: resolved");
} catch (e: any) {
  console.log("wrong key rejected:", e.code, e.message);
}

// An incomplete final block is a length error, not bad decrypt.
const partial = createDecipheriv("aes-128-cbc", cbcKey, cbcIv);
try {
  await pipeline(Readable.from([Buffer.alloc(1)]), partial, sink([]));
  console.log("partial block: resolved");
} catch (e: any) {
  console.log("partial block rejected:", e.code, e.message);
}

// end() after a direct final() is an invalid state, not a clean end.
const finalized = createCipheriv("aes-128-cbc", cbcKey, cbcIv);
finalized.final();
await new Promise<void>((resolve) => {
  finalized.on("error", (e: any) => {
    console.log("end after final:", e.code, e.message);
    resolve();
  });
  finalized.end();
});

// destroy() keeps the written input for a direct final().
const destroyed = createCipheriv("aes-128-cbc", cbcKey, cbcIv);
destroyed.write("x");
destroyed.destroy();
const direct = createCipheriv("aes-128-cbc", cbcKey, cbcIv);
direct.update("x");
console.log("final after destroy:", destroyed.final().equals(direct.final()));

// Whole blocks come out per write, before end(); decryption holds back the
// last block for unpadding, and a method update() emits the same.
const early = createCipheriv("aes-128-cbc", cbcKey, cbcIv);
early.write(Buffer.alloc(20, 3));
const firstChunk: Buffer = await new Promise((resolve) =>
  early.once("data", (chunk: Buffer) => {
    early.pause();
    resolve(chunk);
  }),
);
console.log("cbc before end:", firstChunk.length);
early.end();
const earlyTail: Buffer[] = [];
for await (const chunk of early) earlyTail.push(chunk);
const earlyCt = Buffer.concat([firstChunk, ...earlyTail]);
const earlyD = createDecipheriv("aes-128-cbc", cbcKey, cbcIv);
console.log("decipher update lengths:", earlyD.update(earlyCt.subarray(0, 16)).length, earlyD.update(earlyCt.subarray(16)).length, earlyD.final().length);
const ecb = createCipheriv("aes-256-ecb", Buffer.alloc(32, 4), null);
console.log("ecb update lengths:", ecb.update(Buffer.alloc(15)).length, ecb.update(Buffer.alloc(18)).length, ecb.final().length);
