// @ts-nocheck
// A sole-owned string grown by += handed to a runtime holder, appended to, then read through the holder
// (binding kind gen).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function* g_map_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set('k',s);
  yield 0;
  s += "X";
  yield () => (h.get('k'));
}
function c_map_val() { const it = g_map_val(); it.next(); return it.next().value; }
try { R.push(['map_val', c_map_val()]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
function* g_map_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set(s,1);
  yield 0;
  s += "X";
  yield () => ([...h.keys()][0]);
}
function c_map_key() { const it = g_map_key(); it.next(); return it.next().value; }
try { R.push(['map_key', c_map_key()]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
function* g_set_add() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Set(); h.add(s);
  yield 0;
  s += "X";
  yield () => ([...h][0]);
}
function c_set_add() { const it = g_set_add(); it.next(); return it.next().value; }
try { R.push(['set_add', c_set_add()]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
function* g_weakmap_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const k={}; const h=new WeakMap(); h.set(k,s);
  yield 0;
  s += "X";
  yield () => (h.get(k));
}
function c_weakmap_val() { const it = g_weakmap_val(); it.next(); return it.next().value; }
try { R.push(['weakmap_val', c_weakmap_val()]); } catch (e) { R.push(['weakmap_val', () => 'THROW ' + (e && e.message)]); }
function* g_arr_idx() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[0]; h[0]=s;
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_arr_idx() { const it = g_arr_idx(); it.next(); return it.next().value; }
try { R.push(['arr_idx', c_arr_idx()]); } catch (e) { R.push(['arr_idx', () => 'THROW ' + (e && e.message)]); }
function* g_arr_ext() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[]; h[3]=s;
  yield 0;
  s += "X";
  yield () => (h[3]);
}
function c_arr_ext() { const it = g_arr_ext(); it.next(); return it.next().value; }
try { R.push(['arr_ext', c_arr_ext()]); } catch (e) { R.push(['arr_ext', () => 'THROW ' + (e && e.message)]); }
function* g_arr_push() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.push(s);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_push() { const it = g_arr_push(); it.next(); return it.next().value; }
try { R.push(['arr_push', c_arr_push()]); } catch (e) { R.push(['arr_push', () => 'THROW ' + (e && e.message)]); }
function* g_arr_unshift() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.unshift(s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_arr_unshift() { const it = g_arr_unshift(); it.next(); return it.next().value; }
try { R.push(['arr_unshift', c_arr_unshift()]); } catch (e) { R.push(['arr_unshift', () => 'THROW ' + (e && e.message)]); }
function* g_arr_fill() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Array(2).fill(s);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_fill() { const it = g_arr_fill(); it.next(); return it.next().value; }
try { R.push(['arr_fill', c_arr_fill()]); } catch (e) { R.push(['arr_fill', () => 'THROW ' + (e && e.message)]); }
function* g_arr_fill_range() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1,2,3].fill(s,1,2);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_fill_range() { const it = g_arr_fill_range(); it.next(); return it.next().value; }
try { R.push(['arr_fill_range', c_arr_fill_range()]); } catch (e) { R.push(['arr_fill_range', () => 'THROW ' + (e && e.message)]); }
function* g_arr_splice() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1,2]; h.splice(1,0,s);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_splice() { const it = g_arr_splice(); it.next(); return it.next().value; }
try { R.push(['arr_splice', c_arr_splice()]); } catch (e) { R.push(['arr_splice', () => 'THROW ' + (e && e.message)]); }
function* g_arr_with() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].with(0,s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_arr_with() { const it = g_arr_with(); it.next(); return it.next().value; }
try { R.push(['arr_with', c_arr_with()]); } catch (e) { R.push(['arr_with', () => 'THROW ' + (e && e.message)]); }
function* g_arr_concat() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].concat(s);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_concat() { const it = g_arr_concat(); it.next(); return it.next().value; }
try { R.push(['arr_concat', c_arr_concat()]); } catch (e) { R.push(['arr_concat', () => 'THROW ' + (e && e.message)]); }
function* g_arr_concat_arr() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].concat([s]);
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_concat_arr() { const it = g_arr_concat_arr(); it.next(); return it.next().value; }
try { R.push(['arr_concat_arr', c_arr_concat_arr()]); } catch (e) { R.push(['arr_concat_arr', () => 'THROW ' + (e && e.message)]); }
function* g_arr_of() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Array.of(s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_arr_of() { const it = g_arr_of(); it.next(); return it.next().value; }
try { R.push(['arr_of', c_arr_of()]); } catch (e) { R.push(['arr_of', () => 'THROW ' + (e && e.message)]); }
function* g_arr_lit() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[s];
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_arr_lit() { const it = g_arr_lit(); it.next(); return it.next().value; }
try { R.push(['arr_lit', c_arr_lit()]); } catch (e) { R.push(['arr_lit', () => 'THROW ' + (e && e.message)]); }
function* g_arr_spread() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[0, ...[s]];
  yield 0;
  s += "X";
  yield () => (h[1]);
}
function c_arr_spread() { const it = g_arr_spread(); it.next(); return it.next().value; }
try { R.push(['arr_spread', c_arr_spread()]); } catch (e) { R.push(['arr_spread', () => 'THROW ' + (e && e.message)]); }
function* g_obj_field() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={a:1}; h.a=s;
  yield 0;
  s += "X";
  yield () => (h.a);
}
function c_obj_field() { const it = g_obj_field(); it.next(); return it.next().value; }
try { R.push(['obj_field', c_obj_field()]); } catch (e) { R.push(['obj_field', () => 'THROW ' + (e && e.message)]); }
function* g_obj_new() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h.p=s;
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_obj_new() { const it = g_obj_new(); it.next(); return it.next().value; }
try { R.push(['obj_new', c_obj_new()]); } catch (e) { R.push(['obj_new', () => 'THROW ' + (e && e.message)]); }
function* g_obj_lit() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={p:s};
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_obj_lit() { const it = g_obj_lit(); it.next(); return it.next().value; }
try { R.push(['obj_lit', c_obj_lit()]); } catch (e) { R.push(['obj_lit', () => 'THROW ' + (e && e.message)]); }
function* g_obj_computed() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h['k'+1]=s;
  yield 0;
  s += "X";
  yield () => (h.k1);
}
function c_obj_computed() { const it = g_obj_computed(); it.next(); return it.next().value; }
try { R.push(['obj_computed', c_obj_computed()]); } catch (e) { R.push(['obj_computed', () => 'THROW ' + (e && e.message)]); }
function* g_obj_spill() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; for(let i=0;i<40;i++) h['p'+i]=i; h.z=s;
  yield 0;
  s += "X";
  yield () => (h.z);
}
function c_obj_spill() { const it = g_obj_spill(); it.next(); return it.next().value; }
try { R.push(['obj_spill', c_obj_spill()]); } catch (e) { R.push(['obj_spill', () => 'THROW ' + (e && e.message)]); }
function* g_obj_dict() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={a:1,b:2}; delete h.a; h.c=s;
  yield 0;
  s += "X";
  yield () => (h.c);
}
function c_obj_dict() { const it = g_obj_dict(); it.next(); return it.next().value; }
try { R.push(['obj_dict', c_obj_dict()]); } catch (e) { R.push(['obj_dict', () => 'THROW ' + (e && e.message)]); }
function* g_obj_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h[s]=1;
  yield 0;
  s += "X";
  yield () => (Object.keys(h)[0]);
}
function c_obj_key() { const it = g_obj_key(); it.next(); return it.next().value; }
try { R.push(['obj_key', c_obj_key()]); } catch (e) { R.push(['obj_key', () => 'THROW ' + (e && e.message)]); }
function* g_obj_values() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.values({p:s});
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_obj_values() { const it = g_obj_values(); it.next(); return it.next().value; }
try { R.push(['obj_values', c_obj_values()]); } catch (e) { R.push(['obj_values', () => 'THROW ' + (e && e.message)]); }
function* g_obj_assign() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.assign({}, {p:s});
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_obj_assign() { const it = g_obj_assign(); it.next(); return it.next().value; }
try { R.push(['obj_assign', c_obj_assign()]); } catch (e) { R.push(['obj_assign', () => 'THROW ' + (e && e.message)]); }
function* g_obj_spread() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={...{p:s}};
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_obj_spread() { const it = g_obj_spread(); it.next(); return it.next().value; }
try { R.push(['obj_spread', c_obj_spread()]); } catch (e) { R.push(['obj_spread', () => 'THROW ' + (e && e.message)]); }
function* g_cls_field() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  class K{ constructor(v){ this.v=v; } } const h=new K(s);
  yield 0;
  s += "X";
  yield () => (h.v);
}
function c_cls_field() { const it = g_cls_field(); it.next(); return it.next().value; }
try { R.push(['cls_field', c_cls_field()]); } catch (e) { R.push(['cls_field', () => 'THROW ' + (e && e.message)]); }
function* g_promise() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.resolve(s);
  yield 0;
  s += "X";
  yield () => (h);
}
function c_promise() { const it = g_promise(); it.next(); return it.next().value; }
try { R.push(['promise', c_promise()]); } catch (e) { R.push(['promise', () => 'THROW ' + (e && e.message)]); }
function* g_promise_new() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>r(s));
  yield 0;
  s += "X";
  yield () => (h);
}
function c_promise_new() { const it = g_promise_new(); it.next(); return it.next().value; }
try { R.push(['promise_new', c_promise_new()]); } catch (e) { R.push(['promise_new', () => 'THROW ' + (e && e.message)]); }
function* g_timer() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>setTimeout(r,0,s));
  yield 0;
  s += "X";
  yield () => (h);
}
function c_timer() { const it = g_timer(); it.next(); return it.next().value; }
try { R.push(['timer', c_timer()]); } catch (e) { R.push(['timer', () => 'THROW ' + (e && e.message)]); }
function* g_gen_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function*(x){ yield x; })(s);
  yield 0;
  s += "X";
  yield () => (h.next().value);
}
function c_gen_arg() { const it = g_gen_arg(); it.next(); return it.next().value; }
try { R.push(['gen_arg', c_gen_arg()]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
function* g_args_strict() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ 'use strict'; return arguments; })(s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_args_strict() { const it = g_args_strict(); it.next(); return it.next().value; }
try { R.push(['args_strict', c_args_strict()]); } catch (e) { R.push(['args_strict', () => 'THROW ' + (e && e.message)]); }
function* g_args_sloppy() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ return arguments; })(s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_args_sloppy() { const it = g_args_sloppy(); it.next(); return it.next().value; }
try { R.push(['args_sloppy', c_args_sloppy()]); } catch (e) { R.push(['args_sloppy', () => 'THROW ' + (e && e.message)]); }
function* g_rest() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=((...a)=>a)(s);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_rest() { const it = g_rest(); it.next(); return it.next().value; }
try { R.push(['rest', c_rest()]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
function* g_apply() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ return arguments; }).apply(null,[s]);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_apply() { const it = g_apply(); it.next(); return it.next().value; }
try { R.push(['apply', c_apply()]); } catch (e) { R.push(['apply', () => 'THROW ' + (e && e.message)]); }
function* g_bind() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(a){ return a; }).bind(null,s);
  yield 0;
  s += "X";
  yield () => (h());
}
function c_bind() { const it = g_bind(); it.next(); return it.next().value; }
try { R.push(['bind', c_bind()]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
function* g_closure_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=((x)=>()=>x)(s);
  yield 0;
  s += "X";
  yield () => (h());
}
function c_closure_arg() { const it = g_closure_arg(); it.next(); return it.next().value; }
try { R.push(['closure_arg', c_closure_arg()]); } catch (e) { R.push(['closure_arg', () => 'THROW ' + (e && e.message)]); }
function* g_re_exec() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=/b/.exec(s);
  yield 0;
  s += "X";
  yield () => (h.input);
}
function c_re_exec() { const it = g_re_exec(); it.next(); return it.next().value; }
try { R.push(['re_exec', c_re_exec()]); } catch (e) { R.push(['re_exec', () => 'THROW ' + (e && e.message)]); }
function* g_re_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.replace(/zzz/,'q');
  yield 0;
  s += "X";
  yield () => (h);
}
function c_re_replace_nomatch() { const it = g_re_replace_nomatch(); it.next(); return it.next().value; }
try { R.push(['re_replace_nomatch', c_re_replace_nomatch()]); } catch (e) { R.push(['re_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function* g_lit_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.replace('zz','q');
  yield 0;
  s += "X";
  yield () => (h);
}
function c_lit_replace_nomatch() { const it = g_lit_replace_nomatch(); it.next(); return it.next().value; }
try { R.push(['lit_replace_nomatch', c_lit_replace_nomatch()]); } catch (e) { R.push(['lit_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function* g_trim_identity() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.trim();
  yield 0;
  s += "X";
  yield () => (h);
}
function c_trim_identity() { const it = g_trim_identity(); it.next(); return it.next().value; }
try { R.push(['trim_identity', c_trim_identity()]); } catch (e) { R.push(['trim_identity', () => 'THROW ' + (e && e.message)]); }
function* g_split_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.split('zz');
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_split_nomatch() { const it = g_split_nomatch(); it.next(); return it.next().value; }
try { R.push(['split_nomatch', c_split_nomatch()]); } catch (e) { R.push(['split_nomatch', () => 'THROW ' + (e && e.message)]); }
function* g_re_split_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.split(/zz/);
  yield 0;
  s += "X";
  yield () => (h[0]);
}
function c_re_split_nomatch() { const it = g_re_split_nomatch(); it.next(); return it.next().value; }
try { R.push(['re_split_nomatch', c_re_split_nomatch()]); } catch (e) { R.push(['re_split_nomatch', () => 'THROW ' + (e && e.message)]); }
function* g_regexp_src() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new RegExp(s);
  yield 0;
  s += "X";
  yield () => (h.source);
}
function c_regexp_src() { const it = g_regexp_src(); it.next(); return it.next().value; }
try { R.push(['regexp_src', c_regexp_src()]); } catch (e) { R.push(['regexp_src', () => 'THROW ' + (e && e.message)]); }
function* g_error_msg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Error(s);
  yield 0;
  s += "X";
  yield () => (h.message);
}
function c_error_msg() { const it = g_error_msg(); it.next(); return it.next().value; }
try { R.push(['error_msg', c_error_msg()]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
function* g_string_obj() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new String(s);
  yield 0;
  s += "X";
  yield () => (String(h));
}
function c_string_obj() { const it = g_string_obj(); it.next(); return it.next().value; }
try { R.push(['string_obj', c_string_obj()]); } catch (e) { R.push(['string_obj', () => 'THROW ' + (e && e.message)]); }
function* g_structured() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=structuredClone({p:s});
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_structured() { const it = g_structured(); it.next(); return it.next().value; }
try { R.push(['structured', c_structured()]); } catch (e) { R.push(['structured', () => 'THROW ' + (e && e.message)]); }
function* g_json_rt() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=JSON.parse(JSON.stringify({p:s}));
  yield 0;
  s += "X";
  yield () => (h.p);
}
function c_json_rt() { const it = g_json_rt(); it.next(); return it.next().value; }
try { R.push(['json_rt', c_json_rt()]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
function* g_tostring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.toString();
  yield 0;
  s += "X";
  yield () => (h);
}
function c_tostring() { const it = g_tostring(); it.next(); return it.next().value; }
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
function* g_template() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=`${s}`;
  yield 0;
  s += "X";
  yield () => (h);
}
function c_template() { const it = g_template(); it.next(); return it.next().value; }
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
function* g_alias() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s;
  yield 0;
  s += "X";
  yield () => (h);
}
function c_alias() { const it = g_alias(); it.next(); return it.next().value; }
try { R.push(['alias', c_alias()]); } catch (e) { R.push(['alias', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v;
    try { const g = await f; v = await g(); } catch (e) { v = 'THROW ' + (e && e.message); }
    console.log(n, JSON.stringify(v));
  }
})();
