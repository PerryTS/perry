import { createCipheriv, createDecipheriv } from "node:crypto";

// Cipher and Decipher decode string data by UTF-16 code unit and take the same
// data types and encodings as Hash.
const key = Buffer.alloc(16, 1);
const iv = Buffer.alloc(16, 2);
const text = "é€😀\ud83d";
const cipher = () => createCipheriv("aes-128-cbc", key, iv);
const decipher = () => createDecipheriv("aes-128-cbc", key, iv);

function report(label: string, run: () => unknown) {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const name of ["utf8", "latin1", "ascii", "UTF16LE", "base64", "nope", "", {}] as any[]) {
  report(`cipher ${JSON.stringify(name)}`, () => {
    const c = cipher();
    return c.update(text, name, "hex") + c.final("hex");
  });
}

const c = cipher();
const sealed = c.update(text, "latin1", "latin1") + c.final("latin1");
const d = decipher();
console.log("decipher", d.update(sealed, "latin1", "hex") + d.final("hex"));

for (const make of [cipher, decipher] as any[]) {
  report("odd hex", () => make().update("abc", "hex"));
  report("array buffer", () => make().update(new ArrayBuffer(8)));
  report("missing", () => make().update());
  report("output unknown", () => make().update("x", "utf8", "nope"));
  report("output buffer", () => Buffer.isBuffer(make().update("x", "utf8", "buffer")));
}
report("final buffer", () => Buffer.isBuffer(cipher().final("buffer" as any)));
report("final unknown", () => cipher().final("nope"));
