// The program declares `gc` and sets its own `globalThis.gc`: every read, `typeof` and call sees it.
declare function gc(...a: any[]): any;
let n = 0;
(globalThis as any).gc = (x: any) => { n++; return "mine " + x; };
const g = gc;
console.log(typeof g, typeof gc, g === (globalThis as any).gc, gc(1), g(2), n);
(globalThis as any).gc = 5;
console.log(typeof gc, gc);
delete (globalThis as any).gc;
console.log(typeof (globalThis as any).gc);
