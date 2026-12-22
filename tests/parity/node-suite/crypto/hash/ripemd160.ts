import * as crypto from "node:crypto";

const inputs = ["", "abc", "a".repeat(1000)];
for (const name of ["ripemd160", "RSA-RIPEMD160", "ripemd-160", "rmd160"]) {
  for (const input of inputs) {
    console.log(name, input.length, crypto.createHash(name).update(input).digest("hex"));
    console.log(name, input.length, "hmac", crypto.createHmac(name, "key").update(input).digest("base64"));
  }
}
const hashes = crypto.getHashes();
console.log("listed:", hashes.includes("ripemd160"), hashes.includes("RSA-RIPEMD160"));
const split = crypto.createHash("ripemd160").update("ab");
const copy = split.copy();
console.log("copy:", split.update("c").digest("hex"), copy.update("c").digest("hex"));
