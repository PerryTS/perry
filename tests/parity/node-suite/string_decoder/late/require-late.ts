// R-STDLIB-BIRTH: StringDecoder.prototype is born with its constructor, on
// first use, through require. Its keys, descriptors and methods match Node.
const out: string[] = [];
for (let i = 0; i < 1000; i++) out.push("x" + i);
const sd = require("string_decoder");
const SD = sd.StringDecoder;
const proto = SD.prototype;
console.log(Object.getOwnPropertyNames(proto).join(","));
console.log(proto.constructor === SD, typeof proto.write, proto.write.name, proto.write.length);
const desc = Object.getOwnPropertyDescriptor(proto, "lastNeed")!;
console.log(typeof desc.get, desc.enumerable, desc.configurable, desc.get!.name);
const d = new SD("utf8");
console.log(d instanceof SD, Object.getPrototypeOf(d) === proto, d.write(Buffer.from([0xe2, 0x82])), d.end(Buffer.from([0xac])));
console.log(require("string_decoder").StringDecoder === SD, out.length);
