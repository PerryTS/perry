import * as path from "node:path";
const p: any = path;
const vals: any[] = [1, null, undefined, {}, [], true, () => 1, Symbol("s"), 5n, new Date(0), Object.create(null), function nm() {}, "x".repeat(3), NaN, -0];
for (const ns of ["posix", "win32"]) for (const f of ["resolve","join","normalize","isAbsolute","dirname","basename","extname","parse","format","relative","toNamespacedPath","matchesGlob"]) for (const v of vals) {
  try { const r = p[ns][f](v); console.log(ns, f, typeof r); } catch (e: any) { console.log(ns, f, e.name, e.code, e.message); }
}
for (const g of [() => p.relative("a", 1), () => p.basename("a", 1), () => p.join("a", 1), () => p.resolve("/a", 1), () => p.matchesGlob("a", 1), () => p.resolve(1), ()=>path.join(1 as any), ()=>path.dirname(1 as any)]) try { console.log(typeof g()); } catch (e: any) { console.log(e.code, e.message); }
