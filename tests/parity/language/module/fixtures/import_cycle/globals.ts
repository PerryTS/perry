import "./globals_caller.ts";
export var table: any;
var fn: any, counter = 0;
export function fill(n: number) {
  class Reg { static last: any = { n, d: ["d" + n] }; static all: any[] = []; tag = "r" + n; static note(x: any) { Reg.all.push(x); Reg.last = x; return Reg.all.length; } }
  Reg.note({ s: "s" + n }); Reg.note(new Reg());
  fn = () => [Reg.last, Reg.all, `t${n}:${Reg.all.length}`];
  table = table || new Map(); table.set("k" + n, { v: [n, `v${n}`] });
  counter = (counter || 0) + n;
}
export function report(t: string) { console.log(t, JSON.stringify(fn && fn()), table && JSON.stringify([...table]), counter); }
export function size() { return counter; }
console.log("body");
