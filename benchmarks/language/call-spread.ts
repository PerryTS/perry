// sizes: 1000 8000
// operation: one call with a spread array into rest parameters, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const log = (level: number, ...rest: number[]) => level + rest.length + rest[2];
const args = [1, 2, 3, 4];
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { args[2] = i; sum += log(r, ...args); }
console.log(sum);
