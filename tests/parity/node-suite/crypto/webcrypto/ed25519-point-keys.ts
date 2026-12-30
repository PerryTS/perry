// Points of the curves as public keys and as the R of a signature.
import { createPrivateKey, createPublicKey, sign, verify } from "node:crypto";

const { subtle } = globalThis.crypto;
const hex = (text: string) => Buffer.from(text, "hex");
const le = (number: bigint, length: number) =>
  Buffer.from(number.toString(16).padStart(length * 2, "0"), "hex").reverse();

const P = 2n ** 255n - 19n;
const SIGN = 1n << 255n;
// The eight points of low order, and other encodings of some of them.
const lowOrder: [string, Buffer][] = [
  ["neutral", le(1n, 32)],
  ["order 2", le(P - 1n, 32)],
  ["order 4", le(0n, 32)],
  ["order 4, sign", le(SIGN, 32)],
  ["order 8, 1", hex("26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05")],
  ["order 8, 2", hex("26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85")],
  ["order 8, 3", hex("c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a")],
  ["order 8, 4", hex("c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa")],
  ["neutral, sign", le(1n | SIGN, 32)],
  ["neutral, y = p + 1", le(P + 1n, 32)],
  ["order 2, sign", le((P - 1n) | SIGN, 32)],
  ["order 4, y = p", le(P, 32)],
];

async function answers(x: Buffer, message: Buffer, signature: Buffer) {
  const key = createPublicKey({
    key: { kty: "OKP", crv: "Ed25519", x: x.toString("base64url") },
    format: "jwk",
  });
  const imported = await subtle.importKey("raw", x, "Ed25519", true, ["verify"]);
  return [
    verify(null, message, key, signature),
    await subtle.verify("Ed25519", imported, signature, message),
  ];
}

// S = 1 with the base point as R, and S = 0 with the neutral point.
const base = Buffer.concat([hex("58" + "66".repeat(31)), le(1n, 32)]);
const zero = Buffer.concat([le(1n, 32), le(0n, 32)]);
for (const [name, x] of lowOrder) {
  let valid = 0;
  for (let i = 0; i < 24; i++) {
    for (const signature of [base, zero]) {
      const both = await answers(x, Buffer.from(`message ${i}`), signature);
      valid += both.filter((answer) => answer !== false).length;
    }
  }
  console.log("key", name, valid);
}

// An ordinary key, and a signature by its holder whose R is the neutral point.
const ordinary = createPrivateKey({
  key: Buffer.concat([hex("302e020100300506032b657004220420"), Buffer.alloc(32, 7)]),
  format: "der",
  type: "pkcs8",
});
const x = Buffer.from(createPublicKey(ordinary).export({ format: "jwk" }).x!, "base64url");
const message = Buffer.from("message");
const good = sign(null, message, ordinary);
console.log("ordinary", await answers(x, message, good));
console.log("ordinary, other message", await answers(x, Buffer.from("other"), good));
console.log("neutral R", await answers(x, message, hex("0100000000000000000000000000000000000000000000000000000000000000d4c5323131ff9683cfb3d30197c786c9043f1052d6c2d5293f19d6f36b911104")));
