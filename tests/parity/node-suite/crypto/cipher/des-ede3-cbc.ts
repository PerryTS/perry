import * as crypto from "node:crypto";

// Triple DES has 8-byte blocks, where AES has 16.
const attempt = (label: string, run: () => unknown) => {
  try {
    const v = run();
    console.log(label, Buffer.isBuffer(v) ? `<${v.toString("hex")}>` : typeof v);
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message, Object.keys(e).join());
  }
};
// NIST SP 800-67, appendix B, whose three blocks are ECB: a zero IV and one
// block at a time give the same.
const nistKey = Buffer.from("0123456789abcdef23456789abcdef01456789abcdef0123", "hex");
for (const [block, expected] of [["The qufc", "a826fd8ce53b855f"], ["k brown ", "cce21c8112256fe6"], ["fox jump", "68d5c05dd9b6b900"]]) {
  const c = crypto.createCipheriv("des-ede3-cbc", nistKey, Buffer.alloc(8)).setAutoPadding(false);
  const got = c.update(block, "utf8", "hex") + c.final("hex");
  console.log(got, got === expected);
}

const key = Buffer.from(Array.from({ length: 24 }, (_, i) => i * 7));
const iv = Buffer.from("0011223344556677", "hex");
const plain = Buffer.from("The quick brown fox jumps over the lazy dog, twice and again.");
for (let length = 0; length <= 25; length++) {
  const c = crypto.createCipheriv("des-ede3-cbc", key, iv);
  const whole = Buffer.concat([c.update(plain.subarray(0, length)), c.final()]);
  let wrong = 0;
  for (let step = 1; step <= 17; step++) {
    const e = crypto.createCipheriv("DES3", key, iv);
    const d = crypto.createDecipheriv("des3", key, iv);
    const sealed: Buffer[] = [];
    const opened: Buffer[] = [];
    for (let at = 0; at < length; at += step) sealed.push(e.update(plain.subarray(at, Math.min(at + step, length))));
    sealed.push(e.final());
    for (let at = 0; at < whole.length; at += step) opened.push(d.update(whole.subarray(at, at + step)));
    opened.push(d.final());
    if (!Buffer.concat(sealed).equals(whole) || !Buffer.concat(opened).equals(plain.subarray(0, length))) wrong++;
  }
  console.log(length, whole.toString("hex"), "wrong splits:", wrong);
}

// What each call holds back.
const c = crypto.createCipheriv("des-ede3-cbc", key, iv);
console.log([7, 1, 8, 9, 0].map((n) => c.update(plain.subarray(0, n)).length).join(), c.final().length);
const d = crypto.createDecipheriv("des-ede3-cbc", key, iv);
console.log([7, 1, 8, 9, 0].map((n) => d.update(plain.subarray(0, n)).length).join());

const make = (encrypt: boolean, padding: boolean, input: Buffer) => () => {
  const cipher = encrypt ? crypto.createCipheriv("des-ede3-cbc", key, iv) : crypto.createDecipheriv("des-ede3-cbc", key, iv);
  cipher.setAutoPadding(padding);
  return Buffer.concat([cipher.update(input), cipher.final()]);
};
for (const encrypt of [true, false]) {
  for (const padding of [true, false]) {
    for (const length of [0, 5, 8, 12, 16]) {
      attempt(`${encrypt ? "encrypt" : "decrypt"} padding=${padding} ${length}`, make(encrypt, padding, plain.subarray(0, length)));
    }
  }
}
// Padding of 0, of 9 and with a wrong byte in it.
for (const tail of ["0000000000000000", "0909090909090909", "0000000000000102", "0808080808080808"]) {
  const e = crypto.createCipheriv("des-ede3-cbc", key, iv).setAutoPadding(false);
  const sealed = Buffer.concat([e.update(tail, "hex"), e.final()]);
  attempt(`padding ${tail}`, make(false, true, sealed));
}
