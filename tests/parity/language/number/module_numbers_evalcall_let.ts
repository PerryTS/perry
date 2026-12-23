// R-NUM-GLOBAL: a direct eval calls a function that reads before the declarator.
function f() { return g + 1; }
try { console.log(eval("f()")); } catch (e: any) { console.log(e.constructor.name); }
let g = 7;
console.log(g + 1);
export {};
