// R-NUM-GLOBAL: a direct eval in the module may write the binding.
let e1: any = 1;
let e2: any = 2;
function probeE1() { return e1 + 1; }
function probeE2() { return e2 + 1; }
console.log(probeE1(), probeE2());
eval("e1 = 'from eval'");
console.log(probeE1(), probeE2());
(globalThis as any).e2 = "global";
console.log(probeE2());
