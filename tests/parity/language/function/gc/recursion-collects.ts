// A program that allocates without a loop of its own still collects: a
// recursion makes 4 GB of strings, a megabyte alive. Every allocation is made
// by the runtime. See callbacks-collect.ts.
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
