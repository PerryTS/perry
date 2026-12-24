// The function that writes is a value itself.
const k: any = process.argv[2] ?? "constructor";
const define = Object.defineProperty;
define((0 as any)[k], "isInteger", { value: 5 });
console.log(typeof Number.isInteger, typeof Number.isFinite);
