// A program that allocates without a loop of its own still collects: 8 GB of
// strings, a megabyte alive. The first half is a recursion, the second a
// callback that a built-in runs. Every allocation is made by the runtime.
const MB = 1 << 20;
let total = 0;

function halves(depth: number): number {
  if (depth === 0) {
    const s = "x".repeat(MB - 1) + String(total % 10);
    total += s.length;
    return s.charCodeAt(MB - 1) - 48;
  }
  return halves(depth - 1) + halves(depth - 1);
}
console.log(halves(12), total / MB);

const digits = Array.from({ length: 4096 }, (_, i) => i);
console.log(
  digits.reduce((sum, i) => {
    const s = "y".repeat(MB - 1) + String(i % 10);
    total += s.length;
    return sum + s.charCodeAt(MB - 1) - 48;
  }, 0),
  total / MB,
);
