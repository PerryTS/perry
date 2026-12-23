// A key object is a key only where one is expected, and only a secret one signs.
import * as crypto from "node:crypto";
import { Hmac } from "node:crypto";

(process as any).noDeprecation = true;

function show(label: string, run: () => any) {
  try {
    console.log(label, run());
  } catch (err: any) {
    console.log(label, "throws", err.name, err.code, err.message);
  }
}

const bytes = Buffer.alloc(16, 1);
const { publicKey, privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
const pair: any = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
const hmacKey = await crypto.subtle.importKey("raw", bytes, { name: "HMAC", hash: "SHA-256" }, true, ["sign"]);
const keys: Record<string, any> = {
  "secret KeyObject": crypto.createSecretKey(bytes),
  "public KeyObject": publicKey,
  "private KeyObject": privateKey,
  "secret CryptoKey": hmacKey,
  "public CryptoKey": pair.publicKey,
  "private CryptoKey": pair.privateKey,
};
const byValue: any = crypto.createHmac;

for (const [name, key] of Object.entries(keys)) {
  show(`${name} sha256 chain`, () => crypto.createHmac("sha256", key).update("a").digest("hex"));
  show(`${name} sha512 chain`, () => crypto.createHmac("sha512", key).update("a").digest("hex"));
  show(`${name} local`, () => {
    const h = crypto.createHmac("sha256", key);
    h.update("a");
    return h.digest("hex");
  });
  show(`${name} options`, () => crypto.createHmac("sha256", key, { encoding: "hex" }).update("a").digest("hex"));
  show(`${name} value`, () => byValue("sha256", key).update("a").digest("hex"));
  show(`${name} new`, () => new Hmac("sha256", key).update("a").digest("hex"));
  show(`${name} before the digest`, () => crypto.createHmac("nope", key));
  show(`${name} cipher`, () => crypto.createCipheriv("aes-128-cbc", key, bytes).final("hex"));
  show(`${name} hash data`, () => crypto.createHash("sha256").update(key).digest("hex"));
  show(`${name} hmac data`, () => crypto.createHmac("sha256", "k").update(key).digest("hex"));
}
