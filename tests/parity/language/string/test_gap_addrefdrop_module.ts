// @ts-nocheck
// A sole-owned string grown by += handed to a runtime holder, appended to, then read through the holder
// (binding kind module).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
let m_map_val = "";
function c_map_val() {
  for (let i = 0; i < N; i++) m_map_val += "ab";
  const h=new Map(); h.set('k',m_map_val);
  m_map_val += "X";
  return () => (h.get('k'));
}
try { R.push(['map_val', c_map_val()]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
let m_map_key = "";
function c_map_key() {
  for (let i = 0; i < N; i++) m_map_key += "ab";
  const h=new Map(); h.set(m_map_key,1);
  m_map_key += "X";
  return () => ([...h.keys()][0]);
}
try { R.push(['map_key', c_map_key()]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
let m_set_add = "";
function c_set_add() {
  for (let i = 0; i < N; i++) m_set_add += "ab";
  const h=new Set(); h.add(m_set_add);
  m_set_add += "X";
  return () => ([...h][0]);
}
try { R.push(['set_add', c_set_add()]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
let m_weakmap_val = "";
function c_weakmap_val() {
  for (let i = 0; i < N; i++) m_weakmap_val += "ab";
  const k={}; const h=new WeakMap(); h.set(k,m_weakmap_val);
  m_weakmap_val += "X";
  return () => (h.get(k));
}
try { R.push(['weakmap_val', c_weakmap_val()]); } catch (e) { R.push(['weakmap_val', () => 'THROW ' + (e && e.message)]); }
let m_arr_idx = "";
function c_arr_idx() {
  for (let i = 0; i < N; i++) m_arr_idx += "ab";
  const h=[0]; h[0]=m_arr_idx;
  m_arr_idx += "X";
  return () => (h[0]);
}
try { R.push(['arr_idx', c_arr_idx()]); } catch (e) { R.push(['arr_idx', () => 'THROW ' + (e && e.message)]); }
let m_arr_ext = "";
function c_arr_ext() {
  for (let i = 0; i < N; i++) m_arr_ext += "ab";
  const h=[]; h[3]=m_arr_ext;
  m_arr_ext += "X";
  return () => (h[3]);
}
try { R.push(['arr_ext', c_arr_ext()]); } catch (e) { R.push(['arr_ext', () => 'THROW ' + (e && e.message)]); }
let m_arr_push = "";
function c_arr_push() {
  for (let i = 0; i < N; i++) m_arr_push += "ab";
  const h=[1]; h.push(m_arr_push);
  m_arr_push += "X";
  return () => (h[1]);
}
try { R.push(['arr_push', c_arr_push()]); } catch (e) { R.push(['arr_push', () => 'THROW ' + (e && e.message)]); }
let m_arr_unshift = "";
function c_arr_unshift() {
  for (let i = 0; i < N; i++) m_arr_unshift += "ab";
  const h=[1]; h.unshift(m_arr_unshift);
  m_arr_unshift += "X";
  return () => (h[0]);
}
try { R.push(['arr_unshift', c_arr_unshift()]); } catch (e) { R.push(['arr_unshift', () => 'THROW ' + (e && e.message)]); }
let m_arr_fill = "";
function c_arr_fill() {
  for (let i = 0; i < N; i++) m_arr_fill += "ab";
  const h=new Array(2).fill(m_arr_fill);
  m_arr_fill += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill', c_arr_fill()]); } catch (e) { R.push(['arr_fill', () => 'THROW ' + (e && e.message)]); }
let m_arr_fill_range = "";
function c_arr_fill_range() {
  for (let i = 0; i < N; i++) m_arr_fill_range += "ab";
  const h=[1,2,3].fill(m_arr_fill_range,1,2);
  m_arr_fill_range += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill_range', c_arr_fill_range()]); } catch (e) { R.push(['arr_fill_range', () => 'THROW ' + (e && e.message)]); }
let m_arr_splice = "";
function c_arr_splice() {
  for (let i = 0; i < N; i++) m_arr_splice += "ab";
  const h=[1,2]; h.splice(1,0,m_arr_splice);
  m_arr_splice += "X";
  return () => (h[1]);
}
try { R.push(['arr_splice', c_arr_splice()]); } catch (e) { R.push(['arr_splice', () => 'THROW ' + (e && e.message)]); }
let m_arr_with = "";
function c_arr_with() {
  for (let i = 0; i < N; i++) m_arr_with += "ab";
  const h=[1].with(0,m_arr_with);
  m_arr_with += "X";
  return () => (h[0]);
}
try { R.push(['arr_with', c_arr_with()]); } catch (e) { R.push(['arr_with', () => 'THROW ' + (e && e.message)]); }
let m_arr_concat = "";
function c_arr_concat() {
  for (let i = 0; i < N; i++) m_arr_concat += "ab";
  const h=[1].concat(m_arr_concat);
  m_arr_concat += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat', c_arr_concat()]); } catch (e) { R.push(['arr_concat', () => 'THROW ' + (e && e.message)]); }
let m_arr_concat_arr = "";
function c_arr_concat_arr() {
  for (let i = 0; i < N; i++) m_arr_concat_arr += "ab";
  const h=[1].concat([m_arr_concat_arr]);
  m_arr_concat_arr += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat_arr', c_arr_concat_arr()]); } catch (e) { R.push(['arr_concat_arr', () => 'THROW ' + (e && e.message)]); }
let m_arr_of = "";
function c_arr_of() {
  for (let i = 0; i < N; i++) m_arr_of += "ab";
  const h=Array.of(m_arr_of);
  m_arr_of += "X";
  return () => (h[0]);
}
try { R.push(['arr_of', c_arr_of()]); } catch (e) { R.push(['arr_of', () => 'THROW ' + (e && e.message)]); }
let m_arr_lit = "";
function c_arr_lit() {
  for (let i = 0; i < N; i++) m_arr_lit += "ab";
  const h=[m_arr_lit];
  m_arr_lit += "X";
  return () => (h[0]);
}
try { R.push(['arr_lit', c_arr_lit()]); } catch (e) { R.push(['arr_lit', () => 'THROW ' + (e && e.message)]); }
let m_arr_spread = "";
function c_arr_spread() {
  for (let i = 0; i < N; i++) m_arr_spread += "ab";
  const h=[0, ...[m_arr_spread]];
  m_arr_spread += "X";
  return () => (h[1]);
}
try { R.push(['arr_spread', c_arr_spread()]); } catch (e) { R.push(['arr_spread', () => 'THROW ' + (e && e.message)]); }
let m_obj_field = "";
function c_obj_field() {
  for (let i = 0; i < N; i++) m_obj_field += "ab";
  const h={a:1}; h.a=m_obj_field;
  m_obj_field += "X";
  return () => (h.a);
}
try { R.push(['obj_field', c_obj_field()]); } catch (e) { R.push(['obj_field', () => 'THROW ' + (e && e.message)]); }
let m_obj_new = "";
function c_obj_new() {
  for (let i = 0; i < N; i++) m_obj_new += "ab";
  const h={}; h.p=m_obj_new;
  m_obj_new += "X";
  return () => (h.p);
}
try { R.push(['obj_new', c_obj_new()]); } catch (e) { R.push(['obj_new', () => 'THROW ' + (e && e.message)]); }
let m_obj_lit = "";
function c_obj_lit() {
  for (let i = 0; i < N; i++) m_obj_lit += "ab";
  const h={p:m_obj_lit};
  m_obj_lit += "X";
  return () => (h.p);
}
try { R.push(['obj_lit', c_obj_lit()]); } catch (e) { R.push(['obj_lit', () => 'THROW ' + (e && e.message)]); }
let m_obj_computed = "";
function c_obj_computed() {
  for (let i = 0; i < N; i++) m_obj_computed += "ab";
  const h={}; h['k'+1]=m_obj_computed;
  m_obj_computed += "X";
  return () => (h.k1);
}
try { R.push(['obj_computed', c_obj_computed()]); } catch (e) { R.push(['obj_computed', () => 'THROW ' + (e && e.message)]); }
let m_obj_spill = "";
function c_obj_spill() {
  for (let i = 0; i < N; i++) m_obj_spill += "ab";
  const h={}; for(let i=0;i<40;i++) h['p'+i]=i; h.z=m_obj_spill;
  m_obj_spill += "X";
  return () => (h.z);
}
try { R.push(['obj_spill', c_obj_spill()]); } catch (e) { R.push(['obj_spill', () => 'THROW ' + (e && e.message)]); }
let m_obj_dict = "";
function c_obj_dict() {
  for (let i = 0; i < N; i++) m_obj_dict += "ab";
  const h={a:1,b:2}; delete h.a; h.c=m_obj_dict;
  m_obj_dict += "X";
  return () => (h.c);
}
try { R.push(['obj_dict', c_obj_dict()]); } catch (e) { R.push(['obj_dict', () => 'THROW ' + (e && e.message)]); }
let m_obj_key = "";
function c_obj_key() {
  for (let i = 0; i < N; i++) m_obj_key += "ab";
  const h={}; h[m_obj_key]=1;
  m_obj_key += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['obj_key', c_obj_key()]); } catch (e) { R.push(['obj_key', () => 'THROW ' + (e && e.message)]); }
let m_obj_values = "";
function c_obj_values() {
  for (let i = 0; i < N; i++) m_obj_values += "ab";
  const h=Object.values({p:m_obj_values});
  m_obj_values += "X";
  return () => (h[0]);
}
try { R.push(['obj_values', c_obj_values()]); } catch (e) { R.push(['obj_values', () => 'THROW ' + (e && e.message)]); }
let m_obj_assign = "";
function c_obj_assign() {
  for (let i = 0; i < N; i++) m_obj_assign += "ab";
  const h=Object.assign({}, {p:m_obj_assign});
  m_obj_assign += "X";
  return () => (h.p);
}
try { R.push(['obj_assign', c_obj_assign()]); } catch (e) { R.push(['obj_assign', () => 'THROW ' + (e && e.message)]); }
let m_obj_spread = "";
function c_obj_spread() {
  for (let i = 0; i < N; i++) m_obj_spread += "ab";
  const h={...{p:m_obj_spread}};
  m_obj_spread += "X";
  return () => (h.p);
}
try { R.push(['obj_spread', c_obj_spread()]); } catch (e) { R.push(['obj_spread', () => 'THROW ' + (e && e.message)]); }
let m_cls_field = "";
function c_cls_field() {
  for (let i = 0; i < N; i++) m_cls_field += "ab";
  class K{ constructor(v){ this.v=v; } } const h=new K(m_cls_field);
  m_cls_field += "X";
  return () => (h.v);
}
try { R.push(['cls_field', c_cls_field()]); } catch (e) { R.push(['cls_field', () => 'THROW ' + (e && e.message)]); }
let m_promise = "";
function c_promise() {
  for (let i = 0; i < N; i++) m_promise += "ab";
  const h=Promise.resolve(m_promise);
  m_promise += "X";
  return () => (h);
}
try { R.push(['promise', c_promise()]); } catch (e) { R.push(['promise', () => 'THROW ' + (e && e.message)]); }
let m_promise_new = "";
function c_promise_new() {
  for (let i = 0; i < N; i++) m_promise_new += "ab";
  const h=new Promise(r=>r(m_promise_new));
  m_promise_new += "X";
  return () => (h);
}
try { R.push(['promise_new', c_promise_new()]); } catch (e) { R.push(['promise_new', () => 'THROW ' + (e && e.message)]); }
let m_timer = "";
function c_timer() {
  for (let i = 0; i < N; i++) m_timer += "ab";
  const h=new Promise(r=>setTimeout(r,0,m_timer));
  m_timer += "X";
  return () => (h);
}
try { R.push(['timer', c_timer()]); } catch (e) { R.push(['timer', () => 'THROW ' + (e && e.message)]); }
let m_gen_arg = "";
function c_gen_arg() {
  for (let i = 0; i < N; i++) m_gen_arg += "ab";
  const h=(function*(x){ yield x; })(m_gen_arg);
  m_gen_arg += "X";
  return () => (h.next().value);
}
try { R.push(['gen_arg', c_gen_arg()]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
let m_args_strict = "";
function c_args_strict() {
  for (let i = 0; i < N; i++) m_args_strict += "ab";
  const h=(function(){ 'use strict'; return arguments; })(m_args_strict);
  m_args_strict += "X";
  return () => (h[0]);
}
try { R.push(['args_strict', c_args_strict()]); } catch (e) { R.push(['args_strict', () => 'THROW ' + (e && e.message)]); }
let m_args_sloppy = "";
function c_args_sloppy() {
  for (let i = 0; i < N; i++) m_args_sloppy += "ab";
  const h=(function(){ return arguments; })(m_args_sloppy);
  m_args_sloppy += "X";
  return () => (h[0]);
}
try { R.push(['args_sloppy', c_args_sloppy()]); } catch (e) { R.push(['args_sloppy', () => 'THROW ' + (e && e.message)]); }
let m_rest = "";
function c_rest() {
  for (let i = 0; i < N; i++) m_rest += "ab";
  const h=((...a)=>a)(m_rest);
  m_rest += "X";
  return () => (h[0]);
}
try { R.push(['rest', c_rest()]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
let m_apply = "";
function c_apply() {
  for (let i = 0; i < N; i++) m_apply += "ab";
  const h=(function(){ return arguments; }).apply(null,[m_apply]);
  m_apply += "X";
  return () => (h[0]);
}
try { R.push(['apply', c_apply()]); } catch (e) { R.push(['apply', () => 'THROW ' + (e && e.message)]); }
let m_bind = "";
function c_bind() {
  for (let i = 0; i < N; i++) m_bind += "ab";
  const h=(function(a){ return a; }).bind(null,m_bind);
  m_bind += "X";
  return () => (h());
}
try { R.push(['bind', c_bind()]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
let m_closure_arg = "";
function c_closure_arg() {
  for (let i = 0; i < N; i++) m_closure_arg += "ab";
  const h=((x)=>()=>x)(m_closure_arg);
  m_closure_arg += "X";
  return () => (h());
}
try { R.push(['closure_arg', c_closure_arg()]); } catch (e) { R.push(['closure_arg', () => 'THROW ' + (e && e.message)]); }
let m_re_exec = "";
function c_re_exec() {
  for (let i = 0; i < N; i++) m_re_exec += "ab";
  const h=/b/.exec(m_re_exec);
  m_re_exec += "X";
  return () => (h.input);
}
try { R.push(['re_exec', c_re_exec()]); } catch (e) { R.push(['re_exec', () => 'THROW ' + (e && e.message)]); }
let m_re_replace_nomatch = "";
function c_re_replace_nomatch() {
  for (let i = 0; i < N; i++) m_re_replace_nomatch += "ab";
  const h=m_re_replace_nomatch.replace(/zzz/,'q');
  m_re_replace_nomatch += "X";
  return () => (h);
}
try { R.push(['re_replace_nomatch', c_re_replace_nomatch()]); } catch (e) { R.push(['re_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_lit_replace_nomatch = "";
function c_lit_replace_nomatch() {
  for (let i = 0; i < N; i++) m_lit_replace_nomatch += "ab";
  const h=m_lit_replace_nomatch.replace('zz','q');
  m_lit_replace_nomatch += "X";
  return () => (h);
}
try { R.push(['lit_replace_nomatch', c_lit_replace_nomatch()]); } catch (e) { R.push(['lit_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_trim_identity = "";
function c_trim_identity() {
  for (let i = 0; i < N; i++) m_trim_identity += "ab";
  const h=m_trim_identity.trim();
  m_trim_identity += "X";
  return () => (h);
}
try { R.push(['trim_identity', c_trim_identity()]); } catch (e) { R.push(['trim_identity', () => 'THROW ' + (e && e.message)]); }
let m_split_nomatch = "";
function c_split_nomatch() {
  for (let i = 0; i < N; i++) m_split_nomatch += "ab";
  const h=m_split_nomatch.split('zz');
  m_split_nomatch += "X";
  return () => (h[0]);
}
try { R.push(['split_nomatch', c_split_nomatch()]); } catch (e) { R.push(['split_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_re_split_nomatch = "";
function c_re_split_nomatch() {
  for (let i = 0; i < N; i++) m_re_split_nomatch += "ab";
  const h=m_re_split_nomatch.split(/zz/);
  m_re_split_nomatch += "X";
  return () => (h[0]);
}
try { R.push(['re_split_nomatch', c_re_split_nomatch()]); } catch (e) { R.push(['re_split_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_regexp_src = "";
function c_regexp_src() {
  for (let i = 0; i < N; i++) m_regexp_src += "ab";
  const h=new RegExp(m_regexp_src);
  m_regexp_src += "X";
  return () => (h.source);
}
try { R.push(['regexp_src', c_regexp_src()]); } catch (e) { R.push(['regexp_src', () => 'THROW ' + (e && e.message)]); }
let m_error_msg = "";
function c_error_msg() {
  for (let i = 0; i < N; i++) m_error_msg += "ab";
  const h=new Error(m_error_msg);
  m_error_msg += "X";
  return () => (h.message);
}
try { R.push(['error_msg', c_error_msg()]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
let m_string_obj = "";
function c_string_obj() {
  for (let i = 0; i < N; i++) m_string_obj += "ab";
  const h=new String(m_string_obj);
  m_string_obj += "X";
  return () => (String(h));
}
try { R.push(['string_obj', c_string_obj()]); } catch (e) { R.push(['string_obj', () => 'THROW ' + (e && e.message)]); }
let m_structured = "";
function c_structured() {
  for (let i = 0; i < N; i++) m_structured += "ab";
  const h=structuredClone({p:m_structured});
  m_structured += "X";
  return () => (h.p);
}
try { R.push(['structured', c_structured()]); } catch (e) { R.push(['structured', () => 'THROW ' + (e && e.message)]); }
let m_json_rt = "";
function c_json_rt() {
  for (let i = 0; i < N; i++) m_json_rt += "ab";
  const h=JSON.parse(JSON.stringify({p:m_json_rt}));
  m_json_rt += "X";
  return () => (h.p);
}
try { R.push(['json_rt', c_json_rt()]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
let m_tostring = "";
function c_tostring() {
  for (let i = 0; i < N; i++) m_tostring += "ab";
  const h=m_tostring.toString();
  m_tostring += "X";
  return () => (h);
}
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
let m_template = "";
function c_template() {
  for (let i = 0; i < N; i++) m_template += "ab";
  const h=`${m_template}`;
  m_template += "X";
  return () => (h);
}
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
let m_alias = "";
function c_alias() {
  for (let i = 0; i < N; i++) m_alias += "ab";
  const h=m_alias;
  m_alias += "X";
  return () => (h);
}
try { R.push(['alias', c_alias()]); } catch (e) { R.push(['alias', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v;
    try { const g = await f; v = await g(); } catch (e) { v = 'THROW ' + (e && e.message); }
    console.log(n, JSON.stringify(v));
  }
})();
