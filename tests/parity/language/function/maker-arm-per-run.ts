// A function that returns a closure it makes in an arm of a conditional is a
// closure maker like any other: the variables its closures capture belong to
// one call (ECMA-262 10.2.1.1 step 7, 9.1.2.4). A closure from outside the
// call, returned from another arm, keeps what it had.
class Aa { q = 1; }
class Bb { p = 0; q = "b"; }
class Cc { o = 0; p = 0; q = null; }

// arms
function mk_arms(c: any): any {
  let cell: any; let fn: any;
  if (c === 0) fn = () => cell; else if (c === 1) fn = () => { const v = cell; return v; }; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_arms = mk_arms(0).set(new Aa()); const b_arms = mk_arms(1).set(new Bb()); const c_arms = mk_arms(2);
console.log("arms", 0, a_arms().q);
console.log("arms", 1, b_arms().q);
console.log("arms", 2, c_arms() === undefined);
// outside
let sh_outside: any = new Cc(); const cached_outside = () => sh_outside;
function mk_outside(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = cached_outside; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
function mkr_outside(c: any): any {
  let cell: any;
  if (c) return cached_outside;
  const fn: any = () => cell; fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_outside = mk_outside(1); a_outside.set(new Aa()); const b_outside = mk_outside(0); b_outside.set(new Bb()); const d_outside = mk_outside(1); d_outside.set(new Aa());
const e_outside = mkr_outside(1); const f_outside = mkr_outside(0).set(new Bb()); const g_outside = mkr_outside(0).set(new Aa());
console.log("outside", 0, a_outside().q);
console.log("outside", 1, b_outside().q);
console.log("outside", 2, a_outside.get().q);
console.log("outside", 3, b_outside.get().q);
console.log("outside", 4, d_outside.get().q);
console.log("outside", 5, e_outside().q);
console.log("outside", 6, f_outside().q);
console.log("outside", 7, g_outside().q);
// param
function mk_param(p: any, c: any): any {
  let cell: any; let fn: any;
  if (c) fn = p; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const o_param = () => new Cc(); const a_param = mk_param(o_param, 1); a_param.set(new Aa()); const b_param = mk_param(o_param, 0); b_param.set(new Bb());
const e_param = mk_param(b_param, 1); e_param.set(new Aa());
console.log("param", 0, b_param().q);
console.log("param", 1, b_param.get().q);
console.log("param", 2, a_param().q);
console.log("param", 3, o_param.get().q);
console.log("param", 4, e_param().q);
// thisarm
function Mk_thisarm(this: any, c: any): any {
  let cell: any;
  this.get = () => cell; this.set = (v: any) => { cell = v; return this; };
  if (c) return this; else return { get: () => cell, set: (v: any) => { cell = v; }, me: this };
}
const a_thisarm = new (Mk_thisarm as any)(1); a_thisarm.set(new Aa()); const b_thisarm = new (Mk_thisarm as any)(0); b_thisarm.set(new Bb());
const c_thisarm = new (Mk_thisarm as any)(1); c_thisarm.set(new Cc());
console.log("thisarm", 0, a_thisarm.get().q);
console.log("thisarm", 1, b_thisarm.get().q);
console.log("thisarm", 2, b_thisarm.me.get().q);
console.log("thisarm", 3, c_thisarm.get().q);
// deadarm
function out_deadarm(): any { return new Cc(); }
function mk_deadarm(c: any): any {
  let cell: any; let fn: any = null;
  if (c === 99) fn = () => cell;
  if (fn === null) fn = out_deadarm;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const a_deadarm = mk_deadarm(1); a_deadarm.set(new Aa()); const b_deadarm = mk_deadarm(2); b_deadarm.set(new Bb());
console.log("deadarm", 0, a_deadarm.get().q);
console.log("deadarm", 1, b_deadarm.get().q);
console.log("deadarm", 2, a_deadarm().q);
// loop
function mk_loop(n: any): any {
  let cell: any; const fns: any[] = []; let fn: any;
  for (let i = 0; i < n; i++) { if (i % 2) fn = () => cell; else fn = () => { const v = cell; return v; }; fns.push(fn); }
  fn.set = (v: any) => { cell = v; return fn; }; fn.all = fns; return fn;
}
const a_loop = mk_loop(3).set(new Aa()); const b_loop = mk_loop(2).set(new Bb());
console.log("loop", 0, a_loop().q);
console.log("loop", 1, a_loop.all[0]().q);
console.log("loop", 2, b_loop.all[1]().q);
console.log("loop", 3, b_loop().q);
// kept
const list_kept: any[] = [];
function mk_kept(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  list_kept.push(fn); list_kept.push((v: any) => { cell = v; }); return fn;
}
const a_kept = mk_kept(1); const b_kept = mk_kept(0); list_kept[1](new Aa()); list_kept[3](new Bb());
console.log("kept", 0, a_kept().q);
console.log("kept", 1, b_kept().q);
console.log("kept", 2, list_kept[0]().q);
console.log("kept", 3, list_kept[2]().q);
// recursion
function mk_recursion(n: any): any {
  let cell: any; let fn: any; let inner: any = null;
  if (n > 0) { inner = mk_recursion(n - 1); fn = () => cell; } else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.inner = inner; return fn;
}
const a_recursion = mk_recursion(2); a_recursion.set(new Aa()); a_recursion.inner.set(new Bb()); a_recursion.inner.inner.set(new Cc());
const b_recursion = mk_recursion(1); b_recursion.inner.set(new Aa());
console.log("recursion", 0, a_recursion().q);
console.log("recursion", 1, a_recursion.inner().q);
console.log("recursion", 2, a_recursion.inner.inner().q);
console.log("recursion", 3, b_recursion() === undefined);
console.log("recursion", 4, b_recursion.inner().q);
// generator
function* gen_generator(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  const v = yield fn; cell = v; yield fn; return fn;
}
const ga_generator = gen_generator(1); const a_generator = ga_generator.next().value; ga_generator.next(new Aa());
const gb_generator = gen_generator(0); const b_generator = gb_generator.next().value; gb_generator.next(new Bb());
console.log("generator", 0, a_generator().q);
console.log("generator", 1, b_generator().q);
// async
async function am_async(c: any): Promise<any> {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; await null; return fn;
}
let a_async: any, b_async: any;
const pa_async = am_async(1).then((f: any) => { a_async = f.set(new Aa()); }); const pb_async = am_async(0).then((f: any) => { b_async = f.set(new Bb()); });
Promise.all([pa_async, pb_async]).then(() => {
console.log("async", 0, a_async().q);
console.log("async", 1, b_async().q);
});
// sharedouter
function outer_sharedouter(): any {
  let shared: any;
  function mkA(c: any): any { let fn: any; if (c) fn = () => shared; else fn = () => shared; fn.set = (v: any) => { shared = v; return fn; }; return fn; }
  function mkB(c: any): any { let own: any; let fn: any; if (c) fn = () => own ?? shared; else fn = () => shared; fn.set = (v: any) => { own = v; return fn; }; return fn; }
  return { mkA, mkB };
}
const o_sharedouter = outer_sharedouter(); const a_sharedouter = o_sharedouter.mkA(1); const b_sharedouter = o_sharedouter.mkA(0); a_sharedouter.set(new Aa());
const c_sharedouter = o_sharedouter.mkB(1); const d_sharedouter = o_sharedouter.mkB(1).set(new Bb()); const o2_sharedouter = outer_sharedouter(); const e_sharedouter = o2_sharedouter.mkA(1);
console.log("sharedouter", 0, b_sharedouter().q);
console.log("sharedouter", 1, c_sharedouter().q);
console.log("sharedouter", 2, d_sharedouter().q);
console.log("sharedouter", 3, e_sharedouter() === undefined);
// sharedmodule
let sh_sharedmodule: any;
function mk_sharedmodule(c: any): any { let fn: any; if (c) fn = () => sh_sharedmodule; else fn = () => sh_sharedmodule; fn.set = (v: any) => { sh_sharedmodule = v; return fn; }; return fn; }
const a_sharedmodule = mk_sharedmodule(1).set(new Aa()); const b_sharedmodule = mk_sharedmodule(0);
console.log("sharedmodule", 0, b_sharedmodule().q);
console.log("sharedmodule", 1, a_sharedmodule().q);
// tryfinally
function mk_tryfinally(c: any): any {
  let cell: any; let fn: any;
  try { if (c === 1) throw new Error("x"); if (c === 0) fn = () => cell; } catch (e) { fn = () => { const v = cell; return v; }; } finally { if (!fn) fn = () => cell; }
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
function mkf_tryfinally(c: any): any {
  let cell: any; const get = () => cell; const set = (v: any) => { cell = v; return get; };
  try { if (c) return set; return get; } finally { if (c === 2) cell = new Cc(); }
}
const a_tryfinally = mk_tryfinally(0).set(new Aa()); const b_tryfinally = mk_tryfinally(1).set(new Bb()); const c_tryfinally = mk_tryfinally(2).set(new Cc());
const d_tryfinally = mkf_tryfinally(1)(new Aa()); const e_tryfinally = mkf_tryfinally(2)(new Bb()); const f_tryfinally = mkf_tryfinally(0); const g_tryfinally = mkf_tryfinally(2);
console.log("tryfinally", 0, a_tryfinally().q);
console.log("tryfinally", 1, b_tryfinally().q);
console.log("tryfinally", 2, c_tryfinally().q);
console.log("tryfinally", 3, d_tryfinally().q);
console.log("tryfinally", 4, e_tryfinally().q);
console.log("tryfinally", 5, f_tryfinally() === undefined);
console.log("tryfinally", 6, g_tryfinally(undefined)() === undefined);
// ternary
function mk_ternary(c: any): any {
  let cell: any; const fn: any = c ? () => cell : () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_ternary = mk_ternary(1).set(new Aa()); const b_ternary = mk_ternary(0).set(new Bb());
console.log("ternary", 0, a_ternary().q);
console.log("ternary", 1, b_ternary().q);
// andor
function mk_andor(c: any): any {
  let cell: any; const fn: any = (c && (() => cell)) || (() => { const v = cell; return v; });
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_andor = mk_andor(1).set(new Aa()); const b_andor = mk_andor(0).set(new Bb());
console.log("andor", 0, a_andor().q);
console.log("andor", 1, b_andor().q);
// nullish
const given_nullish: any = () => new Cc();
function mk_nullish(p: any): any {
  let cell: any; const fn: any = p ?? (() => cell);
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const a_nullish = mk_nullish(null).set(new Aa()); const b_nullish = mk_nullish(undefined).set(new Bb()); const c_nullish = mk_nullish(given_nullish).set(new Aa()); const d_nullish = mk_nullish(given_nullish);
console.log("nullish", 0, a_nullish().q);
console.log("nullish", 1, b_nullish().q);
console.log("nullish", 2, c_nullish().q);
console.log("nullish", 3, c_nullish.get() === undefined);
console.log("nullish", 4, a_nullish.get().q);
// switch
function mk_switch(c: any): any {
  let cell: any; let fn: any;
  switch (c) { case 0: fn = () => cell; break; case 1: fn = () => { const v = cell; return v; }; break; default: fn = () => cell; }
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_switch = mk_switch(0).set(new Aa()); const b_switch = mk_switch(1).set(new Bb()); const c_switch = mk_switch(5).set(new Cc());
console.log("switch", 0, a_switch().q);
console.log("switch", 1, b_switch().q);
console.log("switch", 2, c_switch().q);
// onesite
function mk_onesite(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const all_onesite: any[] = []; for (let i = 0; i < 3; i++) all_onesite.push(mk_onesite(i));
all_onesite[0].set(new Aa()); all_onesite[2].set(new Bb());
console.log("onesite", 0, all_onesite[0]().q);
console.log("onesite", 1, all_onesite[1]() === undefined);
console.log("onesite", 2, all_onesite[2]().q);
// inside
function mk_inside(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
function use_inside(x: any, y: any): any { const p = mk_inside(1); const q = mk_inside(0); p.set(x); q.set(y); return [p, q]; }
const r_inside = use_inside(new Aa(), new Bb()); const t_inside = use_inside(new Cc(), new Aa());
console.log("inside", 0, r_inside[0]().q);
console.log("inside", 1, r_inside[1]().q);
console.log("inside", 2, t_inside[0]().q);
console.log("inside", 3, t_inside[1]().q);
// afterloop
function mk_afterloop(n: any): any {
  let cell: any; let fn: any; let i = 0;
  while (i < n) i++;
  if (i) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_afterloop = mk_afterloop(2).set(new Aa()); const b_afterloop = mk_afterloop(0).set(new Bb());
console.log("afterloop", 0, a_afterloop().q);
console.log("afterloop", 1, b_afterloop().q);
