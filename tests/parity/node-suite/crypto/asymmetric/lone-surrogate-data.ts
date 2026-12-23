import * as crypto from "node:crypto";

// A lone surrogate is U+FFFD in the UTF-8 bytes of a string input.
const text = "a\ud800b";
const bytes = Buffer.from(text);
const ed = crypto.generateKeyPairSync("ed25519");
const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
for (const [name, algorithm, keys] of [["ed25519", null, ed], ["rsa", "sha256", rsa]] as [string, any, any][]) {
  const signature = crypto.sign(algorithm, bytes, keys.privateKey);
  console.log(name, crypto.sign(algorithm, text as any, keys.privateKey).equals(signature));
  console.log(name, crypto.verify(algorithm, text as any, keys.publicKey, signature));
}
const sealed = crypto.publicEncrypt(rsa.publicKey, text as any);
console.log("rsa", crypto.privateDecrypt(rsa.privateKey, sealed).toString("hex"));

// `createSecretKey` decodes the text itself, not its UTF-8 bytes.
for (const encoding of [undefined, "utf8", "latin1", "utf16le", "hex"] as any[]) {
  console.log(encoding, crypto.createSecretKey(text, encoding).export().toString("hex"));
}
