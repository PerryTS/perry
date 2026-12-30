// sizes: 3000 20000
// operation: one closure made, kept and called, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const adder = (a: number) => (b: number) => a + b;
let sum = 0;
for (let r = 0; r < N; r++) {
  const all: ((b: number) => number)[] = [];
  for (let i = 0; i < 1000; i++) all.push(adder(i));
  for (const f of all) sum += f(r);
}
console.log(sum);
