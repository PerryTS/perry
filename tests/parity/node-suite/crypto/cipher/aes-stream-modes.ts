import * as crypto from "node:crypto";

// CTR, CFB, CFB8, CFB1 and OFB give every byte back at once, whatever the
// split, and take no padding.
const hex = (s: string) => Buffer.from(s, "hex");
const keys: Record<string, Buffer> = {
  "128": hex("2b7e151628aed2a6abf7158809cf4f3c"),
  "192": hex("8e73b0f7da0e6452c810f32b809079e562f8ead2522c6b7b"),
  "256": hex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4"),
};
const plain = hex(
  "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51" +
    "30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710",
);
const iv = hex("000102030405060708090a0b0c0d0e0f");
const counter = hex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");

// The first blocks of NIST SP 800-38A, appendix F.
const nist: [string, string][] = [
  ["aes-128-ctr", "874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff"],
  ["aes-192-ctr", "1abc932417521ca24f2b0459fe7e6e0b090339ec0aa6faefd5ccc2c6f4ce8e94"],
  ["aes-256-ctr", "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c5"],
  ["aes-128-cfb", "3b3fd92eb72dad20333449f8e83cfb4ac8a64537a0b3a93fcde3cdad9f1ce58b"],
  ["aes-192-cfb", "cdc80d6fddf18cab34c25909c99a417467ce7f7f81173621961a2b70171d3d7a"],
  ["aes-256-cfb", "dc7e84bfda79164b7ecd8486985d386039ffed143b28b1c832113c6331e5407b"],
  ["aes-128-cfb8", "3b79424c9c0dd436bace9e0ed4586a4f"],
  ["aes-128-cfb1", "68b3"],
  ["aes-128-ofb", "3b3fd92eb72dad20333449f8e83cfb4a7789508d16918f03f53c52dac54ed825"],
  ["aes-192-ofb", "cdc80d6fddf18cab34c25909c99a4174fcc28b8d4c63837c09e81700c1100401"],
  ["aes-256-ofb", "dc7e84bfda79164b7ecd8486985d38604febdc6740d20b3ac88f6ad82a4fb08d"],
];
for (const [name, expected] of nist) {
  const start = name.endsWith("ctr") ? counter : iv;
  const c = crypto.createCipheriv(name, keys[name.slice(4, 7)], start);
  const out = c.update(plain.subarray(0, expected.length / 2), undefined, "hex") + c.final("hex");
  console.log(name, out, out === expected);
}

for (const bits of ["128", "192", "256"]) {
  for (const mode of ["ctr", "cfb", "cfb1", "cfb8", "ofb"]) {
    const name = `aes-${bits}-${mode}`;
    const key = keys[bits];
    const c = crypto.createCipheriv(name, key, iv);
    const whole = c.update(plain);
    console.log(name, whole.toString("hex"), c.final().length);
    let wrong = 0;
    for (let step = 1; step <= 33; step++) {
      const e = crypto.createCipheriv(name, key, iv);
      const d = crypto.createDecipheriv(name, key, iv);
      const sealed: Buffer[] = [];
      const opened: Buffer[] = [];
      for (let at = 0; at < plain.length; at += step) {
        const piece = plain.subarray(at, at + step);
        const s = e.update(piece);
        const o = d.update(s);
        if (s.length !== piece.length || o.length !== piece.length) wrong++;
        sealed.push(s);
        opened.push(o);
      }
      sealed.push(e.final());
      opened.push(d.final());
      if (!Buffer.concat(sealed).equals(whole) || !Buffer.concat(opened).equals(plain)) wrong++;
    }
    console.log(name, "wrong splits:", wrong);
  }
}

// The counter is the whole 128-bit block and wraps.
for (const start of ["ffffffffffffffffffffffffffffffff", "00000000ffffffffffffffffffffffff", "000000000000000000000000fffffffe"]) {
  const c = crypto.createCipheriv("aes-256-ctr", keys["256"], hex(start));
  console.log(start, c.update(plain.subarray(0, 20), undefined, "hex"), c.update(plain.subarray(20), undefined, "hex"));
}

const loose = crypto.createCipheriv("aes-128-ctr", keys["128"], iv);
loose.setAutoPadding(false);
console.log(loose.update("abc", "utf8", "hex"), JSON.stringify(loose.final("hex")));

const piped = crypto.createCipheriv("AES-128-CTR", keys["128"], counter);
const out: Buffer[] = [];
piped.on("data", (b: Buffer) => out.push(b));
piped.on("end", () => console.log("stream", Buffer.concat(out).toString("hex")));
piped.write(plain.subarray(0, 5));
piped.end(plain.subarray(5, 32));
