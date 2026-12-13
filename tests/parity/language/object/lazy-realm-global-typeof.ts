// typeof as the first touch of builtin globals, then the same values again.
const t = [typeof Map, typeof Set, typeof Math, typeof JSON, typeof Reflect, typeof Uint8Array, typeof Uint32Array, typeof TextDecoder, typeof Function, typeof Array];
const first = [Map, Math, Uint8Array, TextDecoder];
console.log(t.join(","));
console.log(first[0] === Map, first[1] === Math, first[2] === Uint8Array, first[3] === TextDecoder);
console.log(typeof (globalThis as any).Map, typeof (globalThis as any).Math, typeof (globalThis as any).NotAGlobal);
