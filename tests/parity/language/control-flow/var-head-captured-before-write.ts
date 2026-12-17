// A var declared in a loop head is the one binding of its function; the
// head writes it each time it runs. A closure created before such a write
// (before the loop, inside it, inside an enclosing loop, a hoisted function
// declaration, a class method or static block, across a generator or async
// resume, a try/finally or a switch) must read the binding, not a copy taken
// when it was created. One block per shape.

// c01_before_forof
{
function f(a: number[]): any { const g = () => (v as any); for (var v of a) {} return g(); }
console.log("c01_before_forof", f([4, 5]));
}

// c02_before_forin
{
function f(o: any): any { const g = () => (k as any); for (var k in o) {} return g(); }
console.log("c02_before_forin", f({ p: 1, q: 2 }));
}

// c03_before_cfor
{
function f(n: number): any { const g = () => (j as any); for (var j = 0; j < n; j++) {} return g(); }
console.log("c03_before_cfor", f(3));
}

// c04_inside_forof
{
function f(a: number[]): any { const fs: any[] = []; for (var v of a) { fs.push(() => v); } return fs.map((h) => h()).join(","); }
console.log("c04_inside_forof", f([1, 2, 3]));
}

// c05_inside_before_write
{
function f(a: number[]): any { const out: any[] = []; let g: any = null; for (var v of a) { if (g) out.push(g()); g = () => v; } out.push(g()); return out.join(","); }
console.log("c05_inside_before_write", f([1, 2, 3]));
}

// c06_after_only
{
function f(a: number[]): any { for (var v of a) {} const g = () => v; return g(); }
function h(o: any): any { for (var k in o) {} return (() => k)(); }
console.log("c06_after_only", f([7, 8]), h({ x: 1, y: 2 }));
}

// c07_nested_fn
{
function f(a: number[]): any { function inner() { return (v as any); } const before = inner(); for (var v of a) {} return [before, inner()].join(","); }
function f2(a: number[]): any { const mk = () => () => (v as any); const g = mk(); for (var v of a) {} return g(); }
console.log("c07_nested_fn", f([3, 9]), f2([5, 6]));
}

// c08_fndecl_hoisted
{
function f(n: number): any { const before = r(); var x = n * 2; const mid = r(); for (var y of [n, n + 1]) {} return [before, mid, r(), t()].join(","); function r() { return (x as any); } function t() { return (y as any); } }
console.log("c08_fndecl_hoisted", f(4));
}

// c09_generator
{
function* gen(a: number[]): any { const g = () => (v as any); for (var v of a) yield g(); yield "end:" + g(); }
function* gen2(o: any): any { const g = () => (k as any); yield g(); for (var k in o) { yield g(); } }
console.log("c09_generator", [...gen([1, 2, 3])].join(","), [...gen2({ a: 1, b: 2 })].join(","));
}

// c10_async
{
async function f(a: number[]): Promise<any> { const g = () => (v as any); const out: any[] = []; for (var v of a) { await 0; out.push(g()); } await null; out.push(g()); return out.join(","); }
f([4, 5, 6]).then((r) => console.log("c10_async", r));
}

// c11_try_finally
{
function f(a: number[]): any { const g = () => (v as any); let r: any = "none"; try { for (var v of a) { if (v > 1) throw new Error("x"); } } catch (e) { r = "caught:" + g(); } finally { r = r + "|fin:" + g(); } return r; }
console.log("c11_try_finally", f([1, 2, 3]));
}

// c12_switch
{
function f(k: number, a: number[]): any { let g: any = () => "none"; switch (k) { case 0: g = () => (v as any); case 1: for (var v of a) {} break; default: v = 9; } return [g(), v].join(","); }
console.log("c12_switch", f(0, [1, 2]), f(1, [3]), f(2, [4]));
}

// c13_class_method
{
function f(a: number[]): any { class K { m() { return (v as any); } } const k = new K(); const first = k.m(); for (var v of a) {} return [first, k.m()].join(","); }
console.log("c13_class_method", f([3, 4]));
}

// c14_static_block
{
function f(o: any): any { const gs: any[] = []; class K { static { gs.push(() => (k as any)); } } for (var k in o) {} return gs[0]() + ":" + typeof K; }
console.log("c14_static_block", f({ a: 1, z: 2 }));
}

// c15_destr_head
{
function f(ps: number[][]): any { const g = () => [(p as any), (q as any)].join("/"); for (var [p, q] of ps) {} return g(); }
function h(os: any[]): any { const g = () => (w as any); for (var { w } of os) {} return g(); }
console.log("c15_destr_head", f([[1, 2], [3, 4]]), h([{ w: 5 }, { w: 6 }]));
}

// c16_forin_inside
{
function f(o: any): any { const fs: any[] = []; for (var k in o) fs.push(() => k); return fs.map((h) => h()).join(","); }
console.log("c16_forin_inside", f({ a: 1, b: 2, c: 3 }));
}

// c17_outer_loop
{
function f(): any { const fs: any[] = []; for (let r = 0; r < 3; r++) { fs.push(() => (v as any)); for (var v of [r * 10, r * 10 + 1]) {} } return fs.map((h) => h()).join(","); }
function g(): any { const fs: any[] = []; for (let r = 0; r < 3; r++) { for (var v of [r * 10, r * 10 + 1]) {} fs.push(() => v); } return fs.map((h) => h()).join(","); }
console.log("c17_outer_loop", f(), g());
}

// c18_module_top
const g = () => (mv as any);
const before = g();
for (var mv of [11, 12]) {}
console.log("c18_module_top", before, g());

// c19_plain_var
{
function f(n: number): any { var x = n * 2; const g = () => x; var y = n + 1; const h = () => y; return [g(), h()].join(","); }
function f2(n: number): any { const g = () => (x as any); var x = n * 3; return g(); }
console.log("c19_plain_var", f(5), f2(2));
}

// c20_cfor_inside
{
function f(n: number): any { const fs: any[] = []; for (var j = 0; j < n; j++) fs.push(() => j); return fs.map((h) => h()).join(","); }
function g(n: number): any { const fs: any[] = []; for (let r = 0; r < 2; r++) { fs.push(() => (j as any)); for (var j = r; j < r + 1; j++) {} } return fs.map((h) => h()).join(","); }
console.log("c20_cfor_inside", f(3), g(0));
}

// c21_arrow_body_var
{
const f = (a: number[]): any => { const g = () => (v as any); for (var v of a) {} return g(); };
const h = function (o: any): any { const g = () => (k as any); for (var k in o) {} return g(); };
console.log("c21_arrow_body_var", f([1, 2]), h({ m: 1 }));
}

// c22_method_body
{
class C { run(a: number[]): any { const g = () => (v as any); for (var v of a) {} return g(); } static s(a: number[]): any { const g = () => (v as any); for (var v of a) {} return g(); } }
console.log("c22_method_body", new C().run([1, 2]), C.s([3, 4]));
}

// c23_catch_shadow
{
function f(o: any): any { const g = () => (e as any); let inner: any; try { throw 1; } catch (e) { const ge = () => e; for (var e in o) {} inner = ge(); } return [g(), (e as any), inner].join(","); }
console.log("c23_catch_shadow", f({ p: 1, q: 2 }));
}
