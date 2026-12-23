// `Object.getOwnPropertyDescriptor` kept in a variable hands out
// `Object.defineProperty` under a run-time key.
const key: string = process.argv[7] ?? "defineProperty";
const ctor: string = process.argv[8] ?? "constructor";
const O: any = ({} as any)[ctor];
const C: any = (0 as any)[ctor];
const read: any = Object.getOwnPropertyDescriptor;
read(O, key).value(C, "isInteger", { value: 5, configurable: true, writable: true });
console.log(typeof Number.isInteger);
