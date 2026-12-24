// The descriptors come from an object that is no literal.
const k: any = process.argv[2] ?? "constructor";
const source: any = JSON.parse('{"isInteger":{"value":5}}');
Object.defineProperties((0 as any)[k], source);
console.log(typeof Number.isInteger, typeof Number.isFinite);
