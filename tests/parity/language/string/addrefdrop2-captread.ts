// @ts-nocheck
// A sole-owned string grown by += handed to a codegen-store holder (alias, scalar-replaced slot, field,
// element, loop binding), grown again, then read through the holder (binding kind captread).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const KEEP = [];
function keep(o) { KEEP.push(o); return o; }
class P1 { a: string; b: number; constructor(a: string, b: number) { this.a = a; this.b = b; } }
class P2 { a: string; b: number; constructor(v: string) { this.a = v; this.b = 1; } }
class P3 { f: string = ""; g: any = null; setF(v: string) { this.f = v; } }
class P4 { #f = ""; set(v) { this.#f = v; } get() { return this.#f; } }
class P5 { static s: string = ""; }
function* gen1(x) { yield x; }
function* gen2(a) { for (const v of a) yield v; }
let ms: string = "";

function c_let_alias() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = rd();
  s += 'X';
  return t;
}
try { console.log('let_alias', c_let_alias()); } catch (e) { console.log('let_alias', 'THROW ' + (e && e.message)); }

function c_let_alias_any() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t: any = rd();
  s += 'X';
  return t;
}
try { console.log('let_alias_any', c_let_alias_any()); } catch (e) { console.log('let_alias_any', 'THROW ' + (e && e.message)); }

function c_let_alias_cond() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = N > 0 ? rd() : 'no';
  s += 'X';
  return t;
}
try { console.log('let_alias_cond', c_let_alias_cond()); } catch (e) { console.log('let_alias_cond', 'THROW ' + (e && e.message)); }

function c_assign_alias() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; t = rd();
  s += 'X';
  return t;
}
try { console.log('assign_alias', c_assign_alias()); } catch (e) { console.log('assign_alias', 'THROW ' + (e && e.message)); }

function c_assign_alias_seq() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; t = (0, rd());
  s += 'X';
  return t;
}
try { console.log('assign_alias_seq', c_assign_alias_seq()); } catch (e) { console.log('assign_alias_seq', 'THROW ' + (e && e.message)); }

function c_assign_capt() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; const rt = () => t; t = rd();
  s += 'X';
  return rt();
}
try { console.log('assign_capt', c_assign_capt()); } catch (e) { console.log('assign_capt', 'THROW ' + (e && e.message)); }

function c_assign_capt_box() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; const wt = (v) => { t = v; }; const rt = () => t; wt(''); t = rd();
  s += 'X';
  return rt();
}
try { console.log('assign_capt_box', c_assign_capt_box()); } catch (e) { console.log('assign_capt_box', 'THROW ' + (e && e.message)); }

function c_scalar_obj() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const o = { a: rd(), b: 1 };
  s += 'X';
  return o.a;
}
try { console.log('scalar_obj', c_scalar_obj()); } catch (e) { console.log('scalar_obj', 'THROW ' + (e && e.message)); }

function c_scalar_obj_set() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const o = { a: '', b: 1 }; o.a = rd();
  s += 'X';
  return o.a;
}
try { console.log('scalar_obj_set', c_scalar_obj_set()); } catch (e) { console.log('scalar_obj_set', 'THROW ' + (e && e.message)); }

function c_scalar_arr() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = [rd(), 'y'];
  s += 'X';
  return a[0];
}
try { console.log('scalar_arr', c_scalar_arr()); } catch (e) { console.log('scalar_arr', 'THROW ' + (e && e.message)); }

function c_scalar_new() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = new P1(rd(), 1);
  s += 'X';
  return p.a;
}
try { console.log('scalar_new', c_scalar_new()); } catch (e) { console.log('scalar_new', 'THROW ' + (e && e.message)); }

function c_ctor_this() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = new P2(rd());
  s += 'X';
  return p.a;
}
try { console.log('ctor_this', c_ctor_this()); } catch (e) { console.log('ctor_this', 'THROW ' + (e && e.message)); }

function c_class_field() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = keep(new P3()); p.f = rd();
  s += 'X';
  return p.f;
}
try { console.log('class_field', c_class_field()); } catch (e) { console.log('class_field', 'THROW ' + (e && e.message)); }

function c_class_field_any() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = keep(new P3()); p.g = rd();
  s += 'X';
  return p.g;
}
try { console.log('class_field_any', c_class_field_any()); } catch (e) { console.log('class_field_any', 'THROW ' + (e && e.message)); }

function c_class_method() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = keep(new P3()); p.setF(rd());
  s += 'X';
  return p.f;
}
try { console.log('class_method', c_class_method()); } catch (e) { console.log('class_method', 'THROW ' + (e && e.message)); }

function c_private_field() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = keep(new P4()); p.set(rd());
  s += 'X';
  return p.get();
}
try { console.log('private_field', c_private_field()); } catch (e) { console.log('private_field', 'THROW ' + (e && e.message)); }

function c_static_field() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  P5.s = rd();
  s += 'X';
  return P5.s;
}
try { console.log('static_field', c_static_field()); } catch (e) { console.log('static_field', 'THROW ' + (e && e.message)); }

function c_obj_dyn() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const o: any = keep({}); o.k = rd();
  s += 'X';
  return o.k;
}
try { console.log('obj_dyn', c_obj_dyn()); } catch (e) { console.log('obj_dyn', 'THROW ' + (e && e.message)); }

function c_obj_lit_escape() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const o = keep({ a: rd(), b: 2 });
  s += 'X';
  return o.a;
}
try { console.log('obj_lit_escape', c_obj_lit_escape()); } catch (e) { console.log('obj_lit_escape', 'THROW ' + (e && e.message)); }

function c_obj_nested() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const o = keep({ inner: { a: rd() } });
  s += 'X';
  return o.inner.a;
}
try { console.log('obj_nested', c_obj_nested()); } catch (e) { console.log('obj_nested', 'THROW ' + (e && e.message)); }

function c_obj_ctor_escape() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const p = keep(new P1(rd(), 2));
  s += 'X';
  return p.a;
}
try { console.log('obj_ctor_escape', c_obj_ctor_escape()); } catch (e) { console.log('obj_ctor_escape', 'THROW ' + (e && e.message)); }

function c_arr_lit_escape() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep([rd(), 'q']);
  s += 'X';
  return a[0];
}
try { console.log('arr_lit_escape', c_arr_lit_escape()); } catch (e) { console.log('arr_lit_escape', 'THROW ' + (e && e.message)); }

function c_arr_push() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a: string[] = keep([]); a.push(rd());
  s += 'X';
  return a[0];
}
try { console.log('arr_push', c_arr_push()); } catch (e) { console.log('arr_push', 'THROW ' + (e && e.message)); }

function c_arr_push_any() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a: any[] = keep([1, {}]); a.push(rd());
  s += 'X';
  return a[2];
}
try { console.log('arr_push_any', c_arr_push_any()); } catch (e) { console.log('arr_push_any', 'THROW ' + (e && e.message)); }

function c_arr_push_obj() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep([]); a.push({ v: rd() });
  s += 'X';
  return a[0].v;
}
try { console.log('arr_push_obj', c_arr_push_obj()); } catch (e) { console.log('arr_push_obj', 'THROW ' + (e && e.message)); }

function c_arr_idx() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep(['', '']); a[1] = rd();
  s += 'X';
  return a[1];
}
try { console.log('arr_idx', c_arr_idx()); } catch (e) { console.log('arr_idx', 'THROW ' + (e && e.message)); }

function c_arr_idx_num() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep([0, 0]); a[1] = rd();
  s += 'X';
  return a[1];
}
try { console.log('arr_idx_num', c_arr_idx_num()); } catch (e) { console.log('arr_idx_num', 'THROW ' + (e && e.message)); }

function c_arr_append() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep([]); a[a.length] = rd();
  s += 'X';
  return a[0];
}
try { console.log('arr_append', c_arr_append()); } catch (e) { console.log('arr_append', 'THROW ' + (e && e.message)); }

function c_arr_ext() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const a = keep([]); a[2] = rd();
  s += 'X';
  return a[2];
}
try { console.log('arr_ext', c_arr_ext()); } catch (e) { console.log('arr_ext', 'THROW ' + (e && e.message)); }

function c_destr_arr() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const [t] = [rd()];
  s += 'X';
  return t;
}
try { console.log('destr_arr', c_destr_arr()); } catch (e) { console.log('destr_arr', 'THROW ' + (e && e.message)); }

function c_destr_obj() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  const { a: t } = { a: rd() };
  s += 'X';
  return t;
}
try { console.log('destr_obj', c_destr_obj()); } catch (e) { console.log('destr_obj', 'THROW ' + (e && e.message)); }

function c_for_of_arr() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; for (const v of [rd()]) t = v;
  s += 'X';
  return t;
}
try { console.log('for_of_arr', c_for_of_arr()); } catch (e) { console.log('for_of_arr', 'THROW ' + (e && e.message)); }

function c_for_of_gen() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; for (const v of gen1(rd())) t = v;
  s += 'X';
  return t;
}
try { console.log('for_of_gen', c_for_of_gen()); } catch (e) { console.log('for_of_gen', 'THROW ' + (e && e.message)); }

function c_for_of_gen2() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; for (const v of gen2([rd()])) t = v;
  s += 'X';
  return t;
}
try { console.log('for_of_gen2', c_for_of_gen2()); } catch (e) { console.log('for_of_gen2', 'THROW ' + (e && e.message)); }

function c_for_in_val() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = ''; const o = { k: rd() }; for (const k in o) t = o[k];
  s += 'X';
  return t;
}
try { console.log('for_in_val', c_for_in_val()); } catch (e) { console.log('for_in_val', 'THROW ' + (e && e.message)); }

function* g_frame() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = rd();
  yield 0;
  s += 'X';
  yield t;
}
{ const it = g_frame(); it.next(); console.log('gen_frame', it.next().value); }
async function a_frame() {
  let s: string = String.fromCharCode(97, 98).slice(2); const rd = () => s;
  for (let i = 0; i < N; i++) s += 'ab';
  let t = '';
  t = rd();
  await 0;
  s += 'X';
  return t;
}
a_frame().then((v) => console.log('async_frame', v));
console.log('kept', KEEP.length);
