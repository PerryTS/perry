// The keys come from an object that is no literal.
const k: any = process.argv[2] ?? "constructor";
const source: any = JSON.parse('{"isInteger":5}');
Object.assign((0 as any)[k], source);
console.log(typeof Number.isInteger, typeof Number.isFinite);
