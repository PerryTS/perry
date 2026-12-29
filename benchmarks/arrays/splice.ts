// sizes: 500 3000
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const list: number[] = [];
  for (let i = 0; i < 500; i++) list.splice(list.length >> 1, 0, i);
  for (let i = 0; i < 250; i++) sum += list.splice((i * 7) % list.length, 1)[0];
  sum += list.length;
}
console.log(sum);
