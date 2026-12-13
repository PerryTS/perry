import { kindOf, plane, TOTAL } from "./fixtures/widths.ts";
console.log(TOTAL, plane.length, kindOf(0x41), kindOf(0x1100), kindOf(0x2601), kindOf(0x301), kindOf(0x1f600));
plane[0x41] = 3;
console.log(kindOf(0x41), plane[0x10000]);
