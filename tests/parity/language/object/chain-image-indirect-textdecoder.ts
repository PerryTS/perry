// CHAINIMG: a declared-layout family born indirectly (computed global name and a
// realm-core touch, never written in the source) takes the generic birth.
console.log(Object.getPrototypeOf([]) === Array.prototype);
const name = ["Text", "Decoder"].join("");
const C: any = (globalThis as any)[name];
const td: any = new C();
console.log(td.encoding, td.fatal, td.ignoreBOM, td.decode(new Uint8Array([104, 105])));
const p: any = Object.getPrototypeOf(td);
console.log(Object.getOwnPropertyNames(p).sort().join(","), p[Symbol.toStringTag]);
const d = Object.getOwnPropertyDescriptor(p, "decode")!;
console.log(d.writable, d.enumerable, d.configurable, Object.prototype.toString.call(td));
