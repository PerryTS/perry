// `declare function gc()` names the global function that Perry always has. Node has it only with --expose-gc.
declare function gc(): void;
const g = gc;
console.log(typeof g, typeof gc, g === (globalThis as any).gc, typeof [gc][0]);
let live: any = { a: [1, 2, 3] };
console.log(gc(), g(), live.a.length);
if (typeof gc === "function") console.log("called", gc() === undefined);
