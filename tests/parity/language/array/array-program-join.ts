// ECMA-262 23.1.3.36: Array.prototype.toString calls the `join` it finds on
// the array, so an own or inherited `join` of the program runs wherever an
// array becomes a string, and what it writes is seen afterwards.
{
  class Box { v: number = 3; get(): number { return this.v; } }
  const box = new Box(); let hits = 0;
  let cur: number | string = 0;
  const a: any = [1.5, 2.5];
  a.join = function () { hits += 1; (box as any).v = "str"; cur = "text"; return "J" + hits; };
  function sum(xs: number[]) { let t = 0; for (let i = 0; i < xs.length; i++) t += xs[i]; return t; }
  console.log(sum(a), box.get() + 1, cur);
  console.log(`${a}`); console.log(box.get() + 1, cur, typeof cur, hits);
}
{
  const nums: number[] = [1, 2, 3];
  const a: any = [0];
  a.join = function (this: any) { nums.push("z" as any); nums[0] = { a: 1 } as any; this.length = 0; return nums; };
  let r = ""; try { r = a.toString(); } catch (e: any) { r = e.constructor.name; }
  let out = ""; for (const n of nums) out += typeof n + ",";
  console.log(out, nums.length, a.length, typeof r, (r as any) === (nums as any));
  console.log(typeof nums[0], (nums[0] as any).a, nums[0] + 1, nums[3] + 1);
}
{
  let last: any = undefined;
  const a: any = [5, 6];
  a.join = function (this: any, sep: any) { last = this; return sep === undefined ? "none" : "sep"; };
  const k = a + "";
  console.log(k, last === a, last && last.length, last ? "set" : "unset");
  const lit: any = { x: 1 };
  const b: any = [1]; b.join = function () { delete lit.x; lit.y = 2; return "b"; };
  const m: any = { b: "hit" }; console.log(m[b], lit.x, lit.y, Object.keys(lit).join());
}
{
  let log: string[] = [];
  function mk(tag: string) { return function (this: any, sep?: any) { log.push(tag + ":" + this.length + ":" + typeof sep + ":" + arguments.length); return "J" + tag; }; }
  const a: any = [1, 2]; a.join = mk("assign");
  console.log(String(a), `${a}`, a + "", a.toString(), "x".concat(a), [a].join(), [[a]].join("-"), [a, 1] + "");
  const b: any = [1, 2]; Object.defineProperty(b, "join", { value: mk("define"), configurable: true });
  console.log(String(b), `${b}`, b + "", b.toString(), "x".concat(b), [b].join());
  const c: any = [1, 2, 3]; Object.defineProperty(c, "join", { get() { return mk("getter"); } });
  console.log(String(c), `${c}`, c + "", c.toString(), [c].join());
  const k: any = ["jo", "in"].reduce((x: string, y: string) => x + y);
  const d: any = [1]; d[k] = mk("computed");
  console.log(String(d), `${d}`, d + "", d.toString(), [d].join());
  const e: any = [1]; Object.assign(e, { join: mk("oassign") });
  console.log(String(e), `${e}`, e + "", e.toString(), [e].join());
  const f: any = [7, 8]; f.join = 5; console.log(String(f), f + "", f.toString());
  const g: any = [7, 8]; g.join = () => 42; console.log(String(g), typeof String(g), g + "", g.toString());
  const h: any = Object.keys({ p: 1 }); h.join = mk("keys"); console.log(String(h), h + "", h.toString());
  const i: any = [1]; i.join = mk("key"); const o: any = { Jkey: "found" }; console.log(o[i], i in o, Reflect.get(o, i));
  const j: any = [1]; j.join = mk("json"); console.log(JSON.stringify(j), j.toLocaleString());
  console.log(Array.prototype.toString.call(a), Array.prototype.toString.apply({ length: 1, join: mk("like") } as any));
  console.log(log.join("|"));
}
{
  let log: string[] = [];
  const P: any = Object.create(Array.prototype); P.join = function (this: any) { log.push("P" + this.length); return "protoJ"; };
  const a: any = [1, 2]; Object.setPrototypeOf(a, P); console.log([a].join(), a + "", a.toString());
  class X extends Array { join(s?: any): string { log.push("X" + this.length + typeof s); return "classJ"; } }
  const x: any = new X(); x.push(1, 2); console.log(x + "", x.toString());
  class Y extends Array { constructor() { super(); } get join(): any { return () => { log.push("Y" + this.length); return "getJ"; }; } }
  const y: any = new Y(); y.push(4); console.log(y + "", y.toString());
  function F() {} F.prototype = P;
  const r: any = Reflect.construct(Array, [3], F as any); console.log(r + "", r.toString());
  const z: any = [1, 2]; z.__proto__ = P; console.log(z + "");
  const nn: any = [1, 2]; Object.setPrototypeOf(nn, { toString: Array.prototype.toString }); console.log(nn.toString());
  console.log(log.join("|"));
}
export {};
