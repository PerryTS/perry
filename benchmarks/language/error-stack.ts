// sizes: 150 1100
// operation: one Error thrown through 5 calls and its stack read, 100 per unit
const N = Number(process.argv[2] ?? 1);
function deep(n: number): number { if (n === 0) throw new Error("not found"); return deep(n - 1) + 1; }
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 100; i++) { try { sum += deep(5); } catch (e) { if ((e as Error).stack!.startsWith("Error: not found\n")) sum++; } }
console.log(sum);
