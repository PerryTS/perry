// sizes: 5000 50000
// operation: one setter and one getter call, 1000 per unit
const N = Number(process.argv[2] ?? 1);
class Counter {
  value = 0;
  get scaled(): number { return this.value * 3 + 7; }
  set input(x: number) { this.value = x & 255; }
}
const c = new Counter();
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { c.input = i + r; sum += c.scaled; }
console.log(sum);
