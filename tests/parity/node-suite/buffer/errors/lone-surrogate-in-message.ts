// An error message keeps a lone surrogate of the text it quotes.
import buffer from "node:buffer";
import crypto from "node:crypto";
import { StringDecoder } from "node:string_decoder";
import util from "node:util";

const text: any = "a\ud800b";
const c: any = crypto;
const B: any = Buffer;
const calls: Record<string, () => unknown> = {
  from: () => Buffer.from("x", text),
  toString: () => Buffer.from("x").toString(text),
  fill: () => Buffer.alloc(1).fill("x", text),
  alloc: () => Buffer.alloc(text),
  allocUnsafe: () => Buffer.allocUnsafe(text),
  concat: () => B.concat(text),
  "concat element": () => B.concat([text]),
  copyBytesFrom: () => B.copyBytesFrom(text),
  transcode: () => buffer.transcode(text, "utf8", "latin1"),
  isUtf8: () => buffer.isUtf8(text),
  randomBytes: () => crypto.randomBytes(text),
  randomFillSync: () => c.randomFillSync(text),
  randomUUID: () => c.randomUUID(text),
  generateKeyPairSync: () => c.generateKeyPairSync("rsa", { modulusLength: text }),
  "Hash write": () => crypto.createHash("sha1").write("x", text),
  StringDecoder: () => new StringDecoder(text),
  TextDecoder: () => new TextDecoder(text),
  BigInt: () => BigInt(text),
  promisify: () => util.promisify(text),
  inherits: () => util.inherits(text, text),
  styleText: () => util.styleText(text, "x"),
};
for (const [name, call] of Object.entries(calls)) {
  try {
    console.log(name, call());
  } catch (error: any) {
    console.log(name, error.name, error.code, JSON.stringify(error.message));
  }
}
