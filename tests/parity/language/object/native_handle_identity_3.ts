// #10821 -- object identity for native-handle receivers.
const e: any = new TextEncoder();
const d: any = new TextDecoder();
console.log(typeof e, typeof d, typeof d.decode, typeof e.encode);
console.log(Object.prototype.toString.call(e), Object.prototype.toString.call(d));
console.log(e.encoding, d.encoding, d.fatal, d.ignoreBOM);
const bound = d.decode.bind(d);
console.log(bound(new Uint8Array([104, 105])), d.decode(new Uint8Array([111, 107])));
const u8 = e.encode("hi");
console.log(u8 instanceof Uint8Array, u8[0], u8[1]);
const dest = new Uint8Array(4);
const r = e.encodeInto("ab", dest);
console.log(r.read, r.written, dest[0], dest[1]);
