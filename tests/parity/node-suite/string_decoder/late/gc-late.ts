// R-STDLIB-BIRTH under a scheduled moving GC: string_decoder is first
// required inside an allocating loop (i == 10); its prototype is born there
// and read back after the loop, with an instance made at i == 20.
let keep: any = null, SD: any = null, d: any = null, early = "";
for (let i = 0; i < 400000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 10) SD = require("string_decoder").StringDecoder;
  if (i === 20) { d = new SD("utf8"); early = d.write(Buffer.from([0xe2, 0x82])); }
}
const proto = SD.prototype;
console.log(Object.getOwnPropertyNames(proto).join(","), proto.constructor === SD);
console.log(Object.getPrototypeOf(d) === proto, d instanceof SD, JSON.stringify(early), d.end(Buffer.from([0xac])));
const desc = Object.getOwnPropertyDescriptor(proto, "lastTotal")!;
console.log(typeof desc.get, desc.get!.name, desc.enumerable, typeof proto.text, proto.write.name, "last", keep.v);
