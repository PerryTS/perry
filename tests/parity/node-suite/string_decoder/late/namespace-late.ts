// R-STDLIB-BIRTH: a namespace import mints StringDecoder through the
// namespace; its prototype exists before code reads the constructor, and
// the namespace and a named import agree on it.
import * as sdns from "string_decoder";
import { StringDecoder as Named } from "string_decoder";
const out: string[] = [];
for (let i = 0; i < 1000; i++) out.push("y" + i);
const SD = sdns.StringDecoder;
const proto = SD.prototype;
console.log(Object.getOwnPropertyNames(proto).join(","), Object.keys(sdns).sort().join(","));
const d = new SD("utf8");
console.log(Object.getPrototypeOf(d) === proto, d instanceof SD, proto.constructor === SD);
console.log(d.write(Buffer.from([0xf0, 0x9f])), d.end(Buffer.from([0x98, 0x80])).length);
console.log(Named.prototype === proto, Named === SD, out.length);
