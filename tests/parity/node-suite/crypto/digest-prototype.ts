import { Hash, Hmac, createHash, createHmac } from "node:crypto";
import { Transform, PassThrough } from "node:stream";

const hmacProto = Hmac.prototype;
const hashProto = Hash.prototype;
for (const p of [hashProto, hmacProto]) {
  const lazy = Object.getPrototypeOf(p);
  console.log(Object.getOwnPropertyNames(p).join(","));
  console.log(Object.keys(p).join(","));
  console.log(lazy.constructor.name, Object.getOwnPropertyNames(lazy).join(","));
  console.log(Object.getPrototypeOf(lazy) === Transform.prototype);
  console.log(p.write === Transform.prototype.write, p.pipe === Transform.prototype.pipe, p.on === Transform.prototype.on);
}
console.log(Object.getPrototypeOf(hashProto) === Object.getPrototypeOf(hmacProto));
console.log(hashProto._transform === hmacProto._transform, hashProto._flush === hmacProto._flush);

const hash = createHash("sha256");
hash.on("readable", () => console.log("readable"));
console.log(hash.write("a"));
hash.end("bc");
console.log(hash.read().toString("hex"));

const mac = createHmac("sha256", "key");
const sink = new PassThrough();
console.log(mac.pipe(sink) === sink);
mac.end("abc");
console.log(sink.read().toString("hex"));

for (const digest of [createHash("sha256"), createHmac("sha256", "key")]) {
  digest._transform("616263", "hex", () => console.log("transformed"));
  digest._flush(() => console.log("flushed"));
  console.log(digest.read().toString("hex"));
}
