// `Object.defineProperty` taken from its descriptor under a run-time key.
const key: string = process.argv[7] ?? "defineProperty";
const C: any = (0 as any)[process.argv[8] ?? "constructor"];
const f: any = Object.getOwnPropertyDescriptor(Object, key)!.value;
f(C, "isInteger", { value: 5, configurable: true, writable: true });
console.log(typeof Number.isInteger);
