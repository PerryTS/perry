// A handle-free hash chain (createHmac with a non-literal key, createHash
// with a non-literal input, a block-local hash) is still the node call it
// replaced: its digest is a value, so a `string | null` holding one is truthy.
import { createHash, createHmac } from "node:crypto";
import * as crypto from "node:crypto";

function signature(key: Buffer, data: string): string {
  return createHmac("sha256", key).update(data).digest("hex");
}

function presign(on: boolean, key: string): string | null {
  if (!on) return null;
  return `https://bucket.example/${key}?sig=${signature(Buffer.from("secret"), key)}`;
}

function bare(on: boolean): string | null {
  if (!on) return null;
  return signature(Buffer.from("k"), "d");
}

function hashed(on: boolean, data: string): string | null {
  if (!on) return null;
  const h = crypto.createHash("sha256");
  h.update(data);
  return h.digest("base64");
}

function raw(on: boolean): Buffer | null {
  if (!on) return null;
  return createHmac("sha1", Buffer.from("k")).update("d").digest();
}

const on = process.argv.length > 0;
const off = process.argv.length > 99;

const u = presign(on, "digital/abc.zip");
if (u) console.log("presign: redirect", u.length);
else console.log("presign: local");
console.log("presign off:", presign(off, "x") ? "redirect" : "local");

const b = bare(on);
console.log("bare:", b ? "T" : "F", !!b, b !== null, typeof b);

const t: string | null = off ? null : createHash("sha256").update(String(process.argv.length > 0)).digest("hex");
console.log("inline:", t ? "T" : "F", Boolean(t), t && t.length);

const hs = hashed(on, "abc");
console.log("block-local:", hs ? hs : "none");

const r = raw(on);
console.log("buffer digest:", r ? r.length : "none");
