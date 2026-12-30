// sizes: 100 600
// operation: one value of an async generator, 1000 per unit
const N = Number(process.argv[2] ?? 1);
async function* count(n: number) { for (let i = 0; i < n; i++) yield i; }
async function main() {
  let sum = 0;
  for (let r = 0; r < N; r++) for await (const v of count(1000)) sum += v;
  console.log(sum);
}
main();
