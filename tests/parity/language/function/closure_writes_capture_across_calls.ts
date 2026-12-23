// A function copied into its caller copies its closures' creation; what the closure writes is the copied local.
import { tally, lastOf, countG, lastArrow, bump, Box } from "./fixtures/closure_writes_lib.ts";
function set1(x: any): any { let v: any = 0; const f = () => { v = x; }; f(); return v; }
function add(n: number): number { const f = () => { n++; }; f(); f(); return n; }
function peek(a: any, b: any): any { let v: any = a; const get = () => v; v = b; return get(); }
const twice = (x: any): any => { let v: any = 1; [x, x].forEach((y) => { v = y; }); return v; };
function callerA(): any { const a = set1("s"), b = set1(5); return [a + 1, b + 1]; }
function callerB(): any { let s = 0; for (let i = 0; i < 3; i++) { s += add(i); } return s; }
function callerC(): any { return [peek(1, "p") + 1, peek("q", 2) + 1, twice("t") + 1, twice(7) + 1]; }
console.log("same module", callerA(), callerB(), callerC());
console.log("top level", set1("z") + 1, set1(2) + 1, add(40), peek(0, "w") + 1, twice("m") + 1);
function callerD(): any { return [tally([1, 2]), tally(["a"]), lastOf([1, 2]) + 1, lastOf(["a"]) + 1, lastArrow([3]) + 1, lastArrow(["c"]) + 1]; }
console.log("imported", callerD(), tally([1, 2, 3]), lastOf(["k"]) + 1, bump(1), bump(10));
console.log("imported generic", countG<number>([1, 2]), countG<string>(["a"]));
console.log("imported class", new Box().fill(["f"]) + 1, new Box().fill([4]) + 1);
