// A builtin constructor is reached without its name and written under a
// run-time key: no line of the program names the member.
const k: any = process.argv[2] ?? "constructor";
const q: any = process.argv[3] ?? "isInteger";
const C: any = (0 as any)[k];
C[q] = 5;
console.log(typeof Number.isInteger, typeof Number.isFinite, typeof Array.prototype.map);
