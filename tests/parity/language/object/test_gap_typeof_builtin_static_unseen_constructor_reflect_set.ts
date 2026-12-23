// Reflect.set writes on its fourth argument.
const k: any = process.argv[2] ?? "constructor";
const o: any = {};
Reflect.set(o, "isInteger", 5, (0 as any)[k]);
console.log(typeof Number.isInteger, typeof Number.isFinite, typeof o.isInteger);
