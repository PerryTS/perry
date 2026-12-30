// sizes: 500 4000
// operation: one await of an async function, 1000 per unit
const N = Number(process.argv[2] ?? 1);
async function add(a: number, b: number): Promise<number> { return a + b; }
async function main() {
  let sum = 0;
  for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) sum = await add(sum, i);
  console.log(sum);
}
main();
