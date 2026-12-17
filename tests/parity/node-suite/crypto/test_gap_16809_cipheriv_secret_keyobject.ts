// #16809: createCipheriv / createDecipheriv accept a secret KeyObject key and
// use its bytes, the same as the raw key Buffer, whether they are called
// directly or reached as values.
import * as crypto from "node:crypto";
const raw = Buffer.alloc(32, 7);
const key = crypto.createSecretKey(raw);
const iv = Buffer.alloc(16, 3);
const asValue: any = crypto.createCipheriv;
const decipherAsValue: any = crypto.createDecipheriv;
const encrypt = (c: any) => Buffer.concat([c.update("secret KeyObject", "utf8"), c.final()]).toString("hex");
const direct = encrypt(crypto.createCipheriv("aes-256-cbc", key, iv));
console.log(direct, direct === encrypt(crypto.createCipheriv("aes-256-cbc", raw, iv)));
console.log("as value", encrypt(asValue("aes-256-cbc", key, iv)) === direct);
for (const make of [crypto.createDecipheriv, decipherAsValue]) {
  const d = make("aes-256-cbc", key, iv);
  console.log(Buffer.concat([d.update(Buffer.from(direct, "hex")), d.final()]).toString("utf8"));
}
