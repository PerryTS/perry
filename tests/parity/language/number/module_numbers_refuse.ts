// R-NUM-GLOBAL must refuse every binding below: somewhere in the program it gets a non-Number.
let ok = 1;
let u: any = 1;
let nl: any = 1;
let s: number = 1;
let o: any = 1;
let ps: any = 1;
let pu: any = 1;
let pb: any = 1;
let da: any = 1;
let dobj: any = 1;
let never: any = 1;
let viaCallee: any = 1;
let viaClosure: any = 1;
let viaParam: any = 1;
var bg: any = 1;
let tv: any = 1;
let fu: any = 0;
let logical: any = 0;

function probeOk() { return ok + 1; }
function probeU() { return u + 1; }
function probeNl() { return nl + 1; }
function probeS() { return (s as any) + 1; }
function probeO() { return o + 1; }
function probePs() { return ps + 1; }
function probePu() { return pu + 1; }
function probePb() { return pb + 1; }
function probeDa() { return da + 1; }
function probeDobj() { return dobj + 1; }
function probeNever() { return never + 1; }
function probeViaCallee() { return viaCallee + 1; }
function probeViaClosure() { return viaClosure + 1; }
function probeViaParam() { return viaParam + 1; }
function probeBg() { return bg + 1; }
function probeTv() { return tv + 1; }
function probeFu() { return fu + 1; }
function probeLogical() { return logical + 1; }
export function unused() { never = "never"; }
function assign(v: any) { viaCallee = v; }
function param(v: any) { viaParam = v; }
function maybe(k: number): any { if (k) return "str"; throw new Error("x"); }

console.log(probeOk(), probeU(), probeNl(), probeS(), probeO(), probePs(), probePu(), probePb(), probeDa(), probeDobj());
u = undefined;
nl = null;
s = "s" as any;
o = { valueOf() { return 100; } };
ps += "x";
pu += undefined;
try { pb += 1n; } catch (e: any) { console.log(e.constructor.name); }
[da] = [] as any;
({ q: dobj } = { q: "q" } as any);
assign("c");
const h = () => { viaClosure = "k"; };
h();
param(Number("3") > 2 ? "param" : 3);
bg = 10n;
try { tv = maybe(0); } catch {}
console.log(probeTv());
try { tv = maybe(1); } catch {}
let count = 0;
for (let i = 0; count < 4; i++, count++, fu = i > 1 ? "f" : i) { console.log(probeFu()); }
logical ||= "l";
console.log(probeU(), probeNl(), probeS(), probeO(), probePs(), probePu(), probePb());
console.log(probeDa(), probeDobj(), probeNever(), probeViaCallee(), probeViaClosure(), probeViaParam(), String(probeBg === null), probeTv(), probeFu(), probeLogical(), probeOk());
try { console.log(probeBg()); } catch (e: any) { console.log(e.constructor.name); }
