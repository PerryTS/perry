// As recursion-collects.ts, in a callback that a built-in runs.
const MB = 1 << 20;
let total = 0;

const digits = Array.from({ length: 4096 }, (_, i) => i);
console.log(
  digits.reduce((sum, i) => {
    const s = "y".repeat(MB - 1) + String(i % 10);
    total += s.length;
    return sum + s.charCodeAt(MB - 1) - 48;
  }, 0),
  total / MB,
);
