// A program class named like a builtin is that class: its calls take the class
// switch, and the builtin of the name keeps its own methods. The helper modules
// have the builtin and the program's class of one name meet at one call.
import "./fixtures/class_named_like_builtin/declared.ts";
import "./fixtures/class_named_like_builtin/imported.ts";
class Set { items: number[] = []; add(x: number) { if (!this.has(x)) this.items.push(x); return this; } has(x: number) { return this.items.includes(x); } }
class Sub extends Set { has(x: number) { return this.items.some((y) => y === x); } }
const Real = globalThis.Set; const r = new Real([1, 2, 2]); console.log(r.has(2), r.has(5), r.size, r.add(9).size);
const g = new globalThis.Set<number>(); g.add(4); console.log(g.has(4), g.has(1), [...g].join());
function f(s: any, x: number) { return s.has(x); }
const a = new Set().add(1).add(1), b = new Sub(); b.add(2); b.add(2);
console.log(a.items.length, b.items.length, f(a, 1), f(b, 1), f(r, 9), f(new globalThis.Map([[3, 4]]), 3));
function h(s: Set, x: number) { return s.has(x); }
console.log(h(a, 1), h(b, 2), h(r as any, 9), h(new globalThis.Set([6]) as any, 6));
class Promise2 { then(x: number) { return x + 1; } } console.log(new Promise2().then(3));
