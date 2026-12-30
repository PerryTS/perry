// sizes: 200 1200
// operation: one queue of 1000 numbers filled and emptied
// A FIFO queue: push at the end, shift at the front.
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const queue: number[] = [];
  for (let i = 0; i < 1000; i++) queue.push(i ^ r);
  while (queue.length > 0) {
    const v = queue.shift()!;
    sum += v;
    if (v % 5 === 0) queue.push(v + 1);
  }
}
console.log(sum);
