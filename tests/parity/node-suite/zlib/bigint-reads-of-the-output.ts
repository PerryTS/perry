// Bytes that zlib gave have the BigInt reads of a Buffer, in a program that
// names no BigInt.
import { gzipSync, gunzipSync } from "node:zlib";
const raw = gunzipSync(gzipSync("ABCDEFGHIJKLMNOP"));
console.log(raw.readBigUInt64LE(0), typeof raw.readBigUInt64BE(8));
const n = ["readBig", "UInt64LE"].join("");
console.log((raw as any)[n](0));
const v: any = new DataView(raw.buffer, raw.byteOffset, 8);
const get = ["getBig", "Uint64"].join("");
console.log(v[get](0, true));
