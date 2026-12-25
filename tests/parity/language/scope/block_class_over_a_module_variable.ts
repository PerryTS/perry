// A class declared in a block hides a module variable of the same name in that
// block, and only there.
import * as path from "node:path";
const a: any = { x() { return "const"; } }, b: any = 5, c: any = Object.assign(() => 0, { x() { return "function"; } });
let d: any = "let"; var e: any = [1, 2];
const p: any = path;
{ class a { static x() { return "class"; } static s = 1; y() { return a.s; } } console.log((() => a.x())(), a.x(), typeof a, new a() instanceof a, new a().y(), a.s); }
{ class b { static x() { return "class"; } } console.log((() => b.x())(), b.x(), typeof b, b.name); }
{ class c { static x() { return "class"; } } console.log(c.x(), [c].map((k) => k.x()).join()); }
if (a) { class d { static x() { return "class"; } } console.log(d.x()); { class d { static x() { return "inner"; } } console.log(d.x()); } console.log(d.x()); }
for (const i of [1, 2]) { class e { static x() { return i; } } console.log(e.x(), (() => new e() instanceof e)()); }
{ class p { static join() { return "class"; } } console.log(p.join(), (() => p.join())()); }
{ class path { static join() { return "class"; } } console.log(path.join(), (() => path.join())()); }
switch (1) { case 1: class b { static x() { return "switch"; } } console.log(b.x()); }
try { class a { static x() { return "try"; } } console.log(a.x()); } finally { console.log(a.x()); }
{ class b {} (globalThis as any).B = b; }
console.log(a.x(), b, c.x(), d, e.length, p.join("a", "b"), path.join("a", "b"), (globalThis as any).B.name);
switch (1 as number) { case 1: const early = () => b; try { console.log(typeof early()); } catch (e: any) { console.log(e.name); } class b { static x() { return "after"; } } console.log((early() as any).x(), b.x()); }
switch (1 as number) { case 1: const early = () => Free; try { console.log(typeof early()); } catch (e: any) { console.log(e.name); } class Free {} console.log(early() === Free); }
{ const early = () => a; try { console.log(typeof early()); } catch (e: any) { console.log(e.name); } class a { static x() { return "after"; } } console.log(early().x()); }
console.log(a.x(), b);
