// The constructor of a hash or an HMAC makes another one, with or without new.
import * as crypto from "node:crypto";

const hash: any = crypto.createHash("md5");
const hmac: any = crypto.createHmac("md5", "key");

console.log(new hash.constructor("sha256").update("a").digest("hex"));
console.log(hash.constructor("sha256").update("a").digest("hex"));
console.log(new hash.constructor("shake128", { outputLength: 8 }).update("a").digest("hex"));
console.log(new hmac.constructor("sha256", "key").update("a").digest("hex"));
const Hmac = hmac.constructor;
console.log(Hmac("sha256", "key").update("a").digest("hex"));

const second = Reflect.construct(hash.constructor, ["sha1"]);
console.log(second instanceof hash.constructor, second.constructor === hash.constructor);
console.log(second instanceof crypto.Hash, second instanceof crypto.Hmac);
try {
  new hash.constructor();
} catch (error: any) {
  console.log(error.name, error.code);
}
