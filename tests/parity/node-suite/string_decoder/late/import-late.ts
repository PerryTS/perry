// R-STDLIB-BIRTH: the named-import path mints the constructor without a
// namespace read; its prototype is born with it. An instance is created
// before the prototype is read through the constructor.
import { StringDecoder } from "string_decoder";
const d = new StringDecoder("utf8");
const viaInstance = Object.getPrototypeOf(d);
console.log(viaInstance === StringDecoder.prototype, d instanceof StringDecoder);
console.log(Object.getOwnPropertyNames(StringDecoder.prototype).join(","));
console.log(d.write(Buffer.from("héllo")), typeof StringDecoder.prototype.text);
