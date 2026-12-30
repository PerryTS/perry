// sizes: 100 800
// operation: one async job in Promise.all, 1000 per unit
const N = Number(process.argv[2] ?? 1);
async function job(i: number): Promise<number> { await null; return i * 2; }
async function main() {
  let sum = 0;
  for (let r = 0; r < N; r++) {
    const jobs: Promise<number>[] = [];
    for (let i = 0; i < 1000; i++) jobs.push(job(i));
    for (const v of await Promise.all(jobs)) sum += v;
  }
  console.log(sum);
}
main();
