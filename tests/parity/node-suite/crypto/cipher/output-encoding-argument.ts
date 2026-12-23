// The output encoding of a Cipheriv or Decipheriv is not converted to a
// string: only a string or a String object names one. ECDH does convert it.
import * as crypto from "node:crypto";

const key = Buffer.alloc(32, 7);
const iv = Buffer.alloc(16, 9);
const block = Buffer.alloc(16, 3);
const attempt = (label: string, run: () => unknown) => {
  try {
    const value = run();
    console.log(label, typeof value, JSON.stringify(value));
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
};
const values: [string, any][] = [
  ["array", ["hex"]],
  ["object", { toString: () => "hex" }],
  ["String object", new String("hex")],
  ["unknown String object", new String("nope")],
  ["true", true],
  ["number", 5],
  ["bigint", 1n],
  ["symbol", Symbol("x")],
  ["plain object", {}],
  ["empty array", []],
  ["unknown", "nope"],
  ["BUFFER", "BUFFER"],
  ["null", null],
  ["zero", 0],
  ["false", false],
  ["empty", ""],
];

for (const create of [crypto.createCipheriv, crypto.createDecipheriv] as any[]) {
  const make = () => create("aes-256-cbc", key, iv).setAutoPadding(false);
  for (const [name, value] of values) {
    attempt(`${create.name} update ${name}`, () => make().update(block, undefined, value));
    attempt(`${create.name} final ${name}`, () => make().final(value));
    const used = make();
    used.update(block, undefined, "hex");
    attempt(`${create.name} after hex ${name}`, () => used.update(block, undefined, value));
    attempt(`${create.name} the input was consumed`, () => used.update(block, undefined, "hex"));
  }
}

const ecdh: any = crypto.createECDH("prime256v1");
ecdh.setPrivateKey(Buffer.alloc(32, 1));
for (const [name, value] of values) attempt(`ecdh ${name}`, () => ecdh.getPrivateKey(value));

// A refused object is read only for the message, after the cipher took the
// input; what its `toString` then encrypts stays in order.
const order: any = crypto.createCipheriv("aes-256-cbc", key, iv);
const reentrant = {
  toString() {
    attempt("inner", () => order.update(block, undefined, "base64"));
    return "base64";
  },
};
attempt("before", () => order.update(block, undefined, "base64"));
attempt("outer", () => order.update(block, undefined, reentrant));
attempt("after", () => order.update(block, undefined, "base64"));
attempt("end", () => order.final("base64"));
