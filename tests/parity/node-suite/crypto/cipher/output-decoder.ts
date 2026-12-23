// A Cipheriv or Decipheriv keeps one string decoder for its output: what a
// chunk leaves incomplete is carried into the next one.
import * as crypto from "node:crypto";
import { StringDecoder } from "node:string_decoder";

const key = Buffer.alloc(32, 7);
const encodings = ["utf8", "base64", "base64url", "hex", "latin1", "ascii", "utf16le"] as const;
const algorithms: [string, Buffer | null][] = [
  ["aes-256-cbc", Buffer.alloc(16, 9)],
  ["aes-256-ecb", null],
  ["aes-256-gcm", Buffer.alloc(12, 9)],
  ["chacha20-poly1305", Buffer.alloc(12, 9)],
];
const plain = Buffer.concat([
  Buffer.from("añ€😀 múltiple bytes por carácter, 日本語テキスト 🎉🎉 fin"),
  Buffer.from([0xe2, 0x41, 0x42, 0xf0, 0x9f, 0xc3, 0xa9, 0xff, 0xe0, 0x80]),
]);

const cipherFor = (alg: string, iv: Buffer | null): any =>
  crypto.createCipheriv(alg as any, key, iv as any, { authTagLength: 16 } as any);
const decipherFor = (alg: string, iv: Buffer | null, tag: Buffer | null): any => {
  const d: any = crypto.createDecipheriv(alg as any, key, iv as any, { authTagLength: 16 } as any);
  if (tag) d.setAuthTag(tag);
  return d;
};

// The text of the whole output in one piece, which every split must add up to.
const whole = (bytes: Buffer, enc: any) => {
  const d = new StringDecoder(enc);
  return d.write(bytes) + d.end();
};

for (const [alg, iv] of algorithms) {
  const c = cipherFor(alg, iv);
  const sealed = Buffer.concat([c.update(plain), c.final()]);
  const tag: Buffer | null = iv && iv.length === 12 ? c.getAuthTag() : null;
  for (const enc of encodings) {
    const sealedText = whole(sealed, enc);
    const plainText = whole(plain, enc);
    let wrong = 0;
    for (let cut = 0; cut <= plain.length; cut++) {
      const e = cipherFor(alg, iv);
      const text =
        e.update(plain.subarray(0, cut), undefined, enc) +
        e.update(plain.subarray(cut), undefined, enc) +
        e.final(enc);
      if (text !== sealedText) wrong++;
    }
    for (let cut = 0; cut <= sealed.length; cut++) {
      const d = decipherFor(alg, iv, tag);
      const text =
        d.update(sealed.subarray(0, cut), undefined, enc) +
        d.update(sealed.subarray(cut), undefined, enc) +
        d.final(enc);
      if (text !== plainText) wrong++;
    }
    const e = cipherFor(alg, iv);
    const d = decipherFor(alg, iv, tag);
    let sealedBytes = "";
    let plainBytes = "";
    for (const byte of plain) sealedBytes += e.update(Buffer.from([byte]), undefined, enc);
    for (const byte of sealed) plainBytes += d.update(Buffer.from([byte]), undefined, enc);
    sealedBytes += e.final(enc);
    plainBytes += d.final(enc);
    console.log(alg, enc, "wrong splits:", wrong, sealedBytes === sealedText, plainBytes === plainText);
  }
}

// What each call returns, not only the sum.
const iv = Buffer.alloc(16, 9);
for (const enc of encodings) {
  const c = cipherFor("aes-256-cbc", iv);
  const parts = [c.update(plain.subarray(0, 40), undefined, enc), c.update(plain.subarray(40), undefined, enc), c.final(enc)];
  console.log(enc, JSON.stringify(parts));
}

const attempt = (label: string, run: () => unknown) => {
  try {
    console.log(label, JSON.stringify(run()));
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message, Object.keys(e).join());
  }
};

for (const make of [cipherFor, (alg: string, v: Buffer | null) => decipherFor(alg, v, null)]) {
  const block = Buffer.alloc(16, 3);
  const c = make("aes-256-cbc", iv);
  c.setAutoPadding(false);
  attempt("buffer first", () => c.update(block).length);
  attempt("hex", () => c.update(block, undefined, "hex"));
  attempt("to base64", () => c.update(block, undefined, "base64"));
  attempt("to unknown", () => c.update(block, undefined, "nope"));
  attempt("HEX again", () => c.update(block, undefined, "HEX"));
  attempt("buffer between", () => c.update(block, undefined, "buffer").length);
  attempt("final utf8", () => c.final("utf8"));
  attempt("final again", () => c.final("hex"));

  const alias = make("aes-256-cbc", iv);
  alias.setAutoPadding(false);
  attempt("binary", () => alias.update(block, undefined, "binary").length);
  attempt("latin1", () => alias.update(block, undefined, "latin1").length);
  attempt("final buffer", () => alias.final().length);

  const unknown = make("aes-256-cbc", iv);
  unknown.setAutoPadding(false);
  attempt("unknown first", () => unknown.update(block, undefined, "nope"));
  attempt("the input was consumed", () => unknown.update(block, undefined, "hex"));
}

// `final()` without an encoding returns a Buffer and leaves the held text out.
for (const enc of ["base64", "utf8", "utf16le"]) {
  const d = decipherFor("aes-256-cbc", iv, null);
  d.setAutoPadding(false);
  const e = cipherFor("aes-256-cbc", iv);
  e.setAutoPadding(false);
  const sealed = e.update(Buffer.from("0123456789abcd\u00e9 0123456789abc\u20ac"));
  attempt(`${enc} held`, () => d.update(sealed.subarray(0, 16), undefined, enc));
  attempt(`${enc} rest`, () => d.update(sealed.subarray(16), undefined, enc));
  attempt(`${enc} final`, () => d.final());
  attempt(`${enc} final again`, () => d.final(enc));
}

// Two objects never share what they hold back.
const a = cipherFor("aes-256-gcm", Buffer.alloc(12, 1));
const b = cipherFor("aes-256-gcm", Buffer.alloc(12, 2));
let left = "";
let right = "";
for (const byte of plain) {
  left += a.update(Buffer.from([byte]), undefined, "base64");
  right += b.update(Buffer.from([byte]), undefined, "base64");
}
console.log(left + a.final("base64"));
console.log(right + b.final("base64"));
