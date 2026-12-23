// A byte is ToUint8 of the number: modulo 256, whatever its size.
const values = ["1e20", "-1e20", "9223372036854775808", "18446744073709551616", "1e300", "9007199254740993", "-1.9", "511.5", "NaN", "-Infinity"].map(Number);
const stored = new Uint8Array(values.length);
values.forEach((v, i) => { stored[i] = v; });
console.log(new Uint8Array(values).join());
console.log(Uint8Array.from(values).join(), Uint8Array.of(...values).join());
console.log(Buffer.from(values).join(), Buffer.from({ length: 1, 0: 1e20 } as any).join());
console.log(stored.join());
export {};
