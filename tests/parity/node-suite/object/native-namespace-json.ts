import os from "node:os";
import zlib from "node:zlib";
import crypto from "node:crypto";
import { constants as bufferConstants } from "node:buffer";

// JSON.stringify of a builtin namespace serializes its own enumerable data
// properties, never an internal field.
console.log("buffer.constants:", JSON.stringify(bufferConstants));
console.log("zlib.constants:", JSON.stringify(zlib.constants) === JSON.stringify({ ...zlib.constants }));
console.log("crypto.constants:", JSON.stringify(crypto.constants) === JSON.stringify({ ...crypto.constants }));
console.log("zlib/crypto constants prototypes:", Object.getPrototypeOf(zlib.constants) === null, Object.getPrototypeOf(crypto.constants) === null);
const osJson = JSON.parse(JSON.stringify(os));
console.log("os keys:", Object.keys(osJson).join(","));
console.log("os EOL:", JSON.stringify(osJson.EOL), typeof osJson.constants);
console.log("no internal key:", !JSON.stringify(os).includes("__module__"), !JSON.stringify(os, null, 2).includes("__module__"));
console.log("replacer:", JSON.stringify(bufferConstants, (k, v) => (k === "" ? v : typeof v)));
