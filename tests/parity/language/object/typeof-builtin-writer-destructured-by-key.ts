// `Object.defineProperty` taken by a computed destructuring.
const key: string = process.argv[7] ?? "defineProperty";
const C: any = (0 as any)[process.argv[8] ?? "constructor"];
const { [key]: f } = Object as any;
f(C, "isInteger", { value: 5, configurable: true, writable: true });
console.log(typeof Number.isInteger);
