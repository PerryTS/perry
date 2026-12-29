// A global the program sets after code from text has run is read by later
// code from text.
class P { x: number; constructor(x: number) { this.x = x; } }
function thr(o: any) { return o.x; }
console.log((0, eval)("1"));
function install() { (globalThis as any).thr = thr; }
install();
console.log(thr(new P(1)));
console.log((0, eval)(process.argv[2] ?? "globalThis.thr({ y: 5, x: 7 })"));
