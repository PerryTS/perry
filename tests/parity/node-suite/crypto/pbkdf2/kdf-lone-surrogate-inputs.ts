import * as crypto from "node:crypto";

// A lone surrogate is U+FFFD in the UTF-8 bytes of a string input.
for (const text of ["a\ud800b1234", "\udc00aaaaa", "\u00e9aaaaaa", "\u{1F600}aaaa"]) {
  const bytes = Buffer.from(text);
  const same = (derive: (input: any) => any) =>
    Buffer.from(derive(text)).equals(Buffer.from(derive(bytes)));
  console.log("bytes:", bytes.toString("hex"));
  console.log("pbkdf2:", same((v) => crypto.pbkdf2Sync(v, v, 1, 16, "sha1")));
  console.log("scrypt:", same((v) => crypto.scryptSync(v, v, 16, { N: 2 })));
  console.log("hkdf:", same((v) => crypto.hkdfSync("sha1", v, v, v, 16)));
  console.log("argon2:", same((v) =>
    (crypto as any).argon2Sync("argon2id", {
      message: v, nonce: v, parallelism: 1, tagLength: 16, memory: 8, passes: 1,
    })));
  console.log("hmac key:", same((v) => crypto.createHmac("sha1", v).update("x").digest()));
  console.log("hash:", same((v) => crypto.createHash("sha256").update(v).digest()));
}
console.log(
  "literals:",
  crypto.createHash("sha256").update("\ud800").digest("hex"),
  crypto.createHash("md5").update("\ud800").digest("hex"),
  crypto.createHmac("sha256", "\ud800").update("\udc00").digest("hex"),
  crypto.createHmac("sha256", "\ud800").update("\udc00").digest().toString("hex"),
);
crypto.pbkdf2("\ud800", "\ud800", 1, 16, "sha1", (error, derived) => {
  console.log("async:", error, derived.toString("hex"));
});
