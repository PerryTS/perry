// Regression tests: TextDecoder / TextEncoder registry handles on type-erased receivers.
const enc: any = new (globalThis as any).TextEncoder();
console.log(typeof enc.encode);
const bound = enc.encode.bind(enc);
const u8 = bound("hi");
console.log(u8 instanceof Uint8Array, u8[0], u8[1]);
const dest = new Uint8Array(8);
const r = enc.encodeInto("hi", dest);
console.log(r.read, r.written, dest[0], dest[1]);
