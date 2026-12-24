// Two-argument Math.min and Math.max: order, NaN, zero sign and nesting.
function clip(start: number, count: number, rangeStart: number, rangeCount: number): number {
  return Math.min(start + count, rangeStart + rangeCount) - Math.max(start, rangeStart);
}

console.log(clip(1, 10, 3, 4));
console.log(Math.min(4, -2), Math.max(4, -2));
console.log(Math.min(NaN, 1), Math.max(1, NaN));
console.log(1 / Math.min(0, -0), 1 / Math.max(-0, 0));
