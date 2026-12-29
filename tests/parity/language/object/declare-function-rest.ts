// A rest parameter's declared type is that of all its arguments together, not
// of each one: a declared native function still gets every number as a number.
declare function fmax(...values: number[]): number;

// Node has no C `fmax`; this gives it the same function.
(globalThis as any).fmax = Math.max;

console.log(fmax(1.5, 2.5));
