import * as crypto from "node:crypto";

// update() reads a string in an unknown input encoding as UTF-8; an unknown
// output encoding and one of a stream write throw.
const attempt = (label: string, run: () => unknown) => {
  try {
    const v = run();
    console.log(label, Buffer.isBuffer(v) ? `<${v.toString("hex")}>` : typeof v);
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
};
const key = Buffer.alloc(16, 1);
for (const [name, iv] of [["aes-128-ctr", 16], ["aes-128-cbc", 16], ["aes-128-gcm", 12]] as [string, number][]) {
  const make = (): any => crypto.createCipheriv(name, key, Buffer.alloc(iv, 2));
  attempt(`${name} input`, () => make().update("0123456789abcdef", "nope"));
  attempt(`${name} input of a Buffer`, () => make().update(Buffer.from("0123456789abcdef"), "nope"));
  attempt(`${name} output`, () => make().update("0123456789abcdef", "utf8", "nope"));
  attempt(`${name} final`, () => make().final("nope"));
  attempt(`${name} write`, () => make().write("abc", "nope"));
  attempt(`${name} end`, () => make().end("abc", "nope"));
  attempt(`${name} setDefaultEncoding`, () => make().setDefaultEncoding("nope"));
}
