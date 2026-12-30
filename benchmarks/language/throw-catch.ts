// sizes: 100 600
// operation: one call in try, every second one throws, 1000 per unit
const N = Number(process.argv[2] ?? 1);
function check(i: number) { if (i % 2) throw new Error("odd " + i); return i; }
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { try { sum += check(i); } catch (e) { sum += (e as Error).message.length; } }
console.log(sum);
