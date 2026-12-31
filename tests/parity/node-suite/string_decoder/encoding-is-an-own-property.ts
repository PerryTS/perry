// `encoding` is an ordinary own data property of a decoder.
import { StringDecoder } from "node:string_decoder";

const d: any = new StringDecoder("UTF-8");
console.log(Object.hasOwn(d, "encoding"), d.hasOwnProperty("encoding"), d.propertyIsEnumerable("encoding"));
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(d, "encoding")));
console.log(Object.hasOwn(d, "write"), Object.hasOwn(d, "lastNeed"), Object.hasOwn(d, "nope"));
console.log(Object.getOwnPropertyDescriptor(d, "write"), "write" in d, "nope" in d);

// A write changes the property, not the decoding, and adds no second key.
d.encoding = "hex";
d.extra = 1;
console.log(d.encoding, d.write(Buffer.from("é")), JSON.stringify(Object.keys(d)), JSON.stringify({ ...d }));

console.log(delete d.encoding, d.encoding, Object.hasOwn(d, "encoding"), JSON.stringify(Object.keys(d)));

const names: string[] = [];
for (const k in new StringDecoder("latin1") as any) names.push(k);
console.log(names.includes("encoding"), Object.getOwnPropertyNames(new StringDecoder("ucs2")).join());
