// A width table: a module-global Uint8Array built by its init through integer
// element reads under bitwise operators (`plane[p] | FLAG`). The read
// leaves through the complete keyed [[Get]] when its guard declines; under
// CTEVAL the module is imaged.
const NARROW = 1;
const FLAG = 4;
const ranges = [0x20, 0x7e, 2, 0x1100, 0x115f, 2, 0x2600, 0x26ff, FLAG, 0x300, 0x36f, 0];
export const plane = new Uint8Array(0x10000).fill(NARROW);
function mark(start: number, end: number, kind: number): void {
  for (let p = start; p <= Math.min(end, 0xffff); p++) {
    plane[p] = kind === FLAG ? plane[p] | FLAG : kind;
  }
}
for (let i = 0; i < ranges.length; i += 3) {
  mark(ranges[i] | 0, ranges[i + 1] | 0, ranges[i + 2] | 0);
}
let total = 0;
for (let p = 0; p < 0x3000; p++) {
  total += plane[p] & 3;
}
export const TOTAL = total;
export function kindOf(c: number): number {
  return c < 0x10000 ? plane[c] | 0 : NARROW;
}
