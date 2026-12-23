// Only a `delete` under a run-time key.
const k: any = process.argv[2] ?? "constructor";
const q: any = process.argv[3] ?? "isInteger";
const C: any = (0 as any)[k];
delete C[q];
console.log(typeof Number.isInteger, typeof Number.isFinite);
