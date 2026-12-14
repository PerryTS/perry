// @ts-nocheck
// A sole-owned string grown by += handed to a runtime holder, appended to, then read through the holder
// (binding kind modx).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
let m_map_val = "";
function add_map_val(t) { m_map_val += t; }
function c_map_val() {
  for (let i = 0; i < N; i++) add_map_val("ab");
  const h=new Map(); h.set('k',m_map_val);
  add_map_val("X");
  return () => (h.get('k'));
}
try { R.push(['map_val', c_map_val()]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
let m_map_key = "";
function add_map_key(t) { m_map_key += t; }
function c_map_key() {
  for (let i = 0; i < N; i++) add_map_key("ab");
  const h=new Map(); h.set(m_map_key,1);
  add_map_key("X");
  return () => ([...h.keys()][0]);
}
try { R.push(['map_key', c_map_key()]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
let m_set_add = "";
function add_set_add(t) { m_set_add += t; }
function c_set_add() {
  for (let i = 0; i < N; i++) add_set_add("ab");
  const h=new Set(); h.add(m_set_add);
  add_set_add("X");
  return () => ([...h][0]);
}
try { R.push(['set_add', c_set_add()]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
let m_weakmap_val = "";
function add_weakmap_val(t) { m_weakmap_val += t; }
function c_weakmap_val() {
  for (let i = 0; i < N; i++) add_weakmap_val("ab");
  const k={}; const h=new WeakMap(); h.set(k,m_weakmap_val);
  add_weakmap_val("X");
  return () => (h.get(k));
}
try { R.push(['weakmap_val', c_weakmap_val()]); } catch (e) { R.push(['weakmap_val', () => 'THROW ' + (e && e.message)]); }
let m_arr_idx = "";
function add_arr_idx(t) { m_arr_idx += t; }
function c_arr_idx() {
  for (let i = 0; i < N; i++) add_arr_idx("ab");
  const h=[0]; h[0]=m_arr_idx;
  add_arr_idx("X");
  return () => (h[0]);
}
try { R.push(['arr_idx', c_arr_idx()]); } catch (e) { R.push(['arr_idx', () => 'THROW ' + (e && e.message)]); }
let m_arr_ext = "";
function add_arr_ext(t) { m_arr_ext += t; }
function c_arr_ext() {
  for (let i = 0; i < N; i++) add_arr_ext("ab");
  const h=[]; h[3]=m_arr_ext;
  add_arr_ext("X");
  return () => (h[3]);
}
try { R.push(['arr_ext', c_arr_ext()]); } catch (e) { R.push(['arr_ext', () => 'THROW ' + (e && e.message)]); }
let m_arr_push = "";
function add_arr_push(t) { m_arr_push += t; }
function c_arr_push() {
  for (let i = 0; i < N; i++) add_arr_push("ab");
  const h=[1]; h.push(m_arr_push);
  add_arr_push("X");
  return () => (h[1]);
}
try { R.push(['arr_push', c_arr_push()]); } catch (e) { R.push(['arr_push', () => 'THROW ' + (e && e.message)]); }
let m_arr_unshift = "";
function add_arr_unshift(t) { m_arr_unshift += t; }
function c_arr_unshift() {
  for (let i = 0; i < N; i++) add_arr_unshift("ab");
  const h=[1]; h.unshift(m_arr_unshift);
  add_arr_unshift("X");
  return () => (h[0]);
}
try { R.push(['arr_unshift', c_arr_unshift()]); } catch (e) { R.push(['arr_unshift', () => 'THROW ' + (e && e.message)]); }
let m_arr_fill = "";
function add_arr_fill(t) { m_arr_fill += t; }
function c_arr_fill() {
  for (let i = 0; i < N; i++) add_arr_fill("ab");
  const h=new Array(2).fill(m_arr_fill);
  add_arr_fill("X");
  return () => (h[1]);
}
try { R.push(['arr_fill', c_arr_fill()]); } catch (e) { R.push(['arr_fill', () => 'THROW ' + (e && e.message)]); }
let m_arr_fill_range = "";
function add_arr_fill_range(t) { m_arr_fill_range += t; }
function c_arr_fill_range() {
  for (let i = 0; i < N; i++) add_arr_fill_range("ab");
  const h=[1,2,3].fill(m_arr_fill_range,1,2);
  add_arr_fill_range("X");
  return () => (h[1]);
}
try { R.push(['arr_fill_range', c_arr_fill_range()]); } catch (e) { R.push(['arr_fill_range', () => 'THROW ' + (e && e.message)]); }
let m_arr_splice = "";
function add_arr_splice(t) { m_arr_splice += t; }
function c_arr_splice() {
  for (let i = 0; i < N; i++) add_arr_splice("ab");
  const h=[1,2]; h.splice(1,0,m_arr_splice);
  add_arr_splice("X");
  return () => (h[1]);
}
try { R.push(['arr_splice', c_arr_splice()]); } catch (e) { R.push(['arr_splice', () => 'THROW ' + (e && e.message)]); }
let m_arr_with = "";
function add_arr_with(t) { m_arr_with += t; }
function c_arr_with() {
  for (let i = 0; i < N; i++) add_arr_with("ab");
  const h=[1].with(0,m_arr_with);
  add_arr_with("X");
  return () => (h[0]);
}
try { R.push(['arr_with', c_arr_with()]); } catch (e) { R.push(['arr_with', () => 'THROW ' + (e && e.message)]); }
let m_arr_concat = "";
function add_arr_concat(t) { m_arr_concat += t; }
function c_arr_concat() {
  for (let i = 0; i < N; i++) add_arr_concat("ab");
  const h=[1].concat(m_arr_concat);
  add_arr_concat("X");
  return () => (h[1]);
}
try { R.push(['arr_concat', c_arr_concat()]); } catch (e) { R.push(['arr_concat', () => 'THROW ' + (e && e.message)]); }
let m_arr_concat_arr = "";
function add_arr_concat_arr(t) { m_arr_concat_arr += t; }
function c_arr_concat_arr() {
  for (let i = 0; i < N; i++) add_arr_concat_arr("ab");
  const h=[1].concat([m_arr_concat_arr]);
  add_arr_concat_arr("X");
  return () => (h[1]);
}
try { R.push(['arr_concat_arr', c_arr_concat_arr()]); } catch (e) { R.push(['arr_concat_arr', () => 'THROW ' + (e && e.message)]); }
let m_arr_of = "";
function add_arr_of(t) { m_arr_of += t; }
function c_arr_of() {
  for (let i = 0; i < N; i++) add_arr_of("ab");
  const h=Array.of(m_arr_of);
  add_arr_of("X");
  return () => (h[0]);
}
try { R.push(['arr_of', c_arr_of()]); } catch (e) { R.push(['arr_of', () => 'THROW ' + (e && e.message)]); }
let m_arr_lit = "";
function add_arr_lit(t) { m_arr_lit += t; }
function c_arr_lit() {
  for (let i = 0; i < N; i++) add_arr_lit("ab");
  const h=[m_arr_lit];
  add_arr_lit("X");
  return () => (h[0]);
}
try { R.push(['arr_lit', c_arr_lit()]); } catch (e) { R.push(['arr_lit', () => 'THROW ' + (e && e.message)]); }
let m_arr_spread = "";
function add_arr_spread(t) { m_arr_spread += t; }
function c_arr_spread() {
  for (let i = 0; i < N; i++) add_arr_spread("ab");
  const h=[0, ...[m_arr_spread]];
  add_arr_spread("X");
  return () => (h[1]);
}
try { R.push(['arr_spread', c_arr_spread()]); } catch (e) { R.push(['arr_spread', () => 'THROW ' + (e && e.message)]); }
let m_obj_field = "";
function add_obj_field(t) { m_obj_field += t; }
function c_obj_field() {
  for (let i = 0; i < N; i++) add_obj_field("ab");
  const h={a:1}; h.a=m_obj_field;
  add_obj_field("X");
  return () => (h.a);
}
try { R.push(['obj_field', c_obj_field()]); } catch (e) { R.push(['obj_field', () => 'THROW ' + (e && e.message)]); }
let m_obj_new = "";
function add_obj_new(t) { m_obj_new += t; }
function c_obj_new() {
  for (let i = 0; i < N; i++) add_obj_new("ab");
  const h={}; h.p=m_obj_new;
  add_obj_new("X");
  return () => (h.p);
}
try { R.push(['obj_new', c_obj_new()]); } catch (e) { R.push(['obj_new', () => 'THROW ' + (e && e.message)]); }
let m_obj_lit = "";
function add_obj_lit(t) { m_obj_lit += t; }
function c_obj_lit() {
  for (let i = 0; i < N; i++) add_obj_lit("ab");
  const h={p:m_obj_lit};
  add_obj_lit("X");
  return () => (h.p);
}
try { R.push(['obj_lit', c_obj_lit()]); } catch (e) { R.push(['obj_lit', () => 'THROW ' + (e && e.message)]); }
let m_obj_computed = "";
function add_obj_computed(t) { m_obj_computed += t; }
function c_obj_computed() {
  for (let i = 0; i < N; i++) add_obj_computed("ab");
  const h={}; h['k'+1]=m_obj_computed;
  add_obj_computed("X");
  return () => (h.k1);
}
try { R.push(['obj_computed', c_obj_computed()]); } catch (e) { R.push(['obj_computed', () => 'THROW ' + (e && e.message)]); }
let m_obj_spill = "";
function add_obj_spill(t) { m_obj_spill += t; }
function c_obj_spill() {
  for (let i = 0; i < N; i++) add_obj_spill("ab");
  const h={}; for(let i=0;i<40;i++) h['p'+i]=i; h.z=m_obj_spill;
  add_obj_spill("X");
  return () => (h.z);
}
try { R.push(['obj_spill', c_obj_spill()]); } catch (e) { R.push(['obj_spill', () => 'THROW ' + (e && e.message)]); }
let m_obj_dict = "";
function add_obj_dict(t) { m_obj_dict += t; }
function c_obj_dict() {
  for (let i = 0; i < N; i++) add_obj_dict("ab");
  const h={a:1,b:2}; delete h.a; h.c=m_obj_dict;
  add_obj_dict("X");
  return () => (h.c);
}
try { R.push(['obj_dict', c_obj_dict()]); } catch (e) { R.push(['obj_dict', () => 'THROW ' + (e && e.message)]); }
let m_obj_key = "";
function add_obj_key(t) { m_obj_key += t; }
function c_obj_key() {
  for (let i = 0; i < N; i++) add_obj_key("ab");
  const h={}; h[m_obj_key]=1;
  add_obj_key("X");
  return () => (Object.keys(h)[0]);
}
try { R.push(['obj_key', c_obj_key()]); } catch (e) { R.push(['obj_key', () => 'THROW ' + (e && e.message)]); }
let m_obj_values = "";
function add_obj_values(t) { m_obj_values += t; }
function c_obj_values() {
  for (let i = 0; i < N; i++) add_obj_values("ab");
  const h=Object.values({p:m_obj_values});
  add_obj_values("X");
  return () => (h[0]);
}
try { R.push(['obj_values', c_obj_values()]); } catch (e) { R.push(['obj_values', () => 'THROW ' + (e && e.message)]); }
let m_obj_assign = "";
function add_obj_assign(t) { m_obj_assign += t; }
function c_obj_assign() {
  for (let i = 0; i < N; i++) add_obj_assign("ab");
  const h=Object.assign({}, {p:m_obj_assign});
  add_obj_assign("X");
  return () => (h.p);
}
try { R.push(['obj_assign', c_obj_assign()]); } catch (e) { R.push(['obj_assign', () => 'THROW ' + (e && e.message)]); }
let m_obj_spread = "";
function add_obj_spread(t) { m_obj_spread += t; }
function c_obj_spread() {
  for (let i = 0; i < N; i++) add_obj_spread("ab");
  const h={...{p:m_obj_spread}};
  add_obj_spread("X");
  return () => (h.p);
}
try { R.push(['obj_spread', c_obj_spread()]); } catch (e) { R.push(['obj_spread', () => 'THROW ' + (e && e.message)]); }
let m_cls_field = "";
function add_cls_field(t) { m_cls_field += t; }
function c_cls_field() {
  for (let i = 0; i < N; i++) add_cls_field("ab");
  class K{ constructor(v){ this.v=v; } } const h=new K(m_cls_field);
  add_cls_field("X");
  return () => (h.v);
}
try { R.push(['cls_field', c_cls_field()]); } catch (e) { R.push(['cls_field', () => 'THROW ' + (e && e.message)]); }
let m_promise = "";
function add_promise(t) { m_promise += t; }
function c_promise() {
  for (let i = 0; i < N; i++) add_promise("ab");
  const h=Promise.resolve(m_promise);
  add_promise("X");
  return () => (h);
}
try { R.push(['promise', c_promise()]); } catch (e) { R.push(['promise', () => 'THROW ' + (e && e.message)]); }
let m_promise_new = "";
function add_promise_new(t) { m_promise_new += t; }
function c_promise_new() {
  for (let i = 0; i < N; i++) add_promise_new("ab");
  const h=new Promise(r=>r(m_promise_new));
  add_promise_new("X");
  return () => (h);
}
try { R.push(['promise_new', c_promise_new()]); } catch (e) { R.push(['promise_new', () => 'THROW ' + (e && e.message)]); }
let m_timer = "";
function add_timer(t) { m_timer += t; }
function c_timer() {
  for (let i = 0; i < N; i++) add_timer("ab");
  const h=new Promise(r=>setTimeout(r,0,m_timer));
  add_timer("X");
  return () => (h);
}
try { R.push(['timer', c_timer()]); } catch (e) { R.push(['timer', () => 'THROW ' + (e && e.message)]); }
let m_gen_arg = "";
function add_gen_arg(t) { m_gen_arg += t; }
function c_gen_arg() {
  for (let i = 0; i < N; i++) add_gen_arg("ab");
  const h=(function*(x){ yield x; })(m_gen_arg);
  add_gen_arg("X");
  return () => (h.next().value);
}
try { R.push(['gen_arg', c_gen_arg()]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
let m_args_strict = "";
function add_args_strict(t) { m_args_strict += t; }
function c_args_strict() {
  for (let i = 0; i < N; i++) add_args_strict("ab");
  const h=(function(){ 'use strict'; return arguments; })(m_args_strict);
  add_args_strict("X");
  return () => (h[0]);
}
try { R.push(['args_strict', c_args_strict()]); } catch (e) { R.push(['args_strict', () => 'THROW ' + (e && e.message)]); }
let m_args_sloppy = "";
function add_args_sloppy(t) { m_args_sloppy += t; }
function c_args_sloppy() {
  for (let i = 0; i < N; i++) add_args_sloppy("ab");
  const h=(function(){ return arguments; })(m_args_sloppy);
  add_args_sloppy("X");
  return () => (h[0]);
}
try { R.push(['args_sloppy', c_args_sloppy()]); } catch (e) { R.push(['args_sloppy', () => 'THROW ' + (e && e.message)]); }
let m_rest = "";
function add_rest(t) { m_rest += t; }
function c_rest() {
  for (let i = 0; i < N; i++) add_rest("ab");
  const h=((...a)=>a)(m_rest);
  add_rest("X");
  return () => (h[0]);
}
try { R.push(['rest', c_rest()]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
let m_apply = "";
function add_apply(t) { m_apply += t; }
function c_apply() {
  for (let i = 0; i < N; i++) add_apply("ab");
  const h=(function(){ return arguments; }).apply(null,[m_apply]);
  add_apply("X");
  return () => (h[0]);
}
try { R.push(['apply', c_apply()]); } catch (e) { R.push(['apply', () => 'THROW ' + (e && e.message)]); }
let m_bind = "";
function add_bind(t) { m_bind += t; }
function c_bind() {
  for (let i = 0; i < N; i++) add_bind("ab");
  const h=(function(a){ return a; }).bind(null,m_bind);
  add_bind("X");
  return () => (h());
}
try { R.push(['bind', c_bind()]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
let m_closure_arg = "";
function add_closure_arg(t) { m_closure_arg += t; }
function c_closure_arg() {
  for (let i = 0; i < N; i++) add_closure_arg("ab");
  const h=((x)=>()=>x)(m_closure_arg);
  add_closure_arg("X");
  return () => (h());
}
try { R.push(['closure_arg', c_closure_arg()]); } catch (e) { R.push(['closure_arg', () => 'THROW ' + (e && e.message)]); }
let m_re_exec = "";
function add_re_exec(t) { m_re_exec += t; }
function c_re_exec() {
  for (let i = 0; i < N; i++) add_re_exec("ab");
  const h=/b/.exec(m_re_exec);
  add_re_exec("X");
  return () => (h.input);
}
try { R.push(['re_exec', c_re_exec()]); } catch (e) { R.push(['re_exec', () => 'THROW ' + (e && e.message)]); }
let m_re_replace_nomatch = "";
function add_re_replace_nomatch(t) { m_re_replace_nomatch += t; }
function c_re_replace_nomatch() {
  for (let i = 0; i < N; i++) add_re_replace_nomatch("ab");
  const h=m_re_replace_nomatch.replace(/zzz/,'q');
  add_re_replace_nomatch("X");
  return () => (h);
}
try { R.push(['re_replace_nomatch', c_re_replace_nomatch()]); } catch (e) { R.push(['re_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_lit_replace_nomatch = "";
function add_lit_replace_nomatch(t) { m_lit_replace_nomatch += t; }
function c_lit_replace_nomatch() {
  for (let i = 0; i < N; i++) add_lit_replace_nomatch("ab");
  const h=m_lit_replace_nomatch.replace('zz','q');
  add_lit_replace_nomatch("X");
  return () => (h);
}
try { R.push(['lit_replace_nomatch', c_lit_replace_nomatch()]); } catch (e) { R.push(['lit_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_trim_identity = "";
function add_trim_identity(t) { m_trim_identity += t; }
function c_trim_identity() {
  for (let i = 0; i < N; i++) add_trim_identity("ab");
  const h=m_trim_identity.trim();
  add_trim_identity("X");
  return () => (h);
}
try { R.push(['trim_identity', c_trim_identity()]); } catch (e) { R.push(['trim_identity', () => 'THROW ' + (e && e.message)]); }
let m_split_nomatch = "";
function add_split_nomatch(t) { m_split_nomatch += t; }
function c_split_nomatch() {
  for (let i = 0; i < N; i++) add_split_nomatch("ab");
  const h=m_split_nomatch.split('zz');
  add_split_nomatch("X");
  return () => (h[0]);
}
try { R.push(['split_nomatch', c_split_nomatch()]); } catch (e) { R.push(['split_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_re_split_nomatch = "";
function add_re_split_nomatch(t) { m_re_split_nomatch += t; }
function c_re_split_nomatch() {
  for (let i = 0; i < N; i++) add_re_split_nomatch("ab");
  const h=m_re_split_nomatch.split(/zz/);
  add_re_split_nomatch("X");
  return () => (h[0]);
}
try { R.push(['re_split_nomatch', c_re_split_nomatch()]); } catch (e) { R.push(['re_split_nomatch', () => 'THROW ' + (e && e.message)]); }
let m_regexp_src = "";
function add_regexp_src(t) { m_regexp_src += t; }
function c_regexp_src() {
  for (let i = 0; i < N; i++) add_regexp_src("ab");
  const h=new RegExp(m_regexp_src);
  add_regexp_src("X");
  return () => (h.source);
}
try { R.push(['regexp_src', c_regexp_src()]); } catch (e) { R.push(['regexp_src', () => 'THROW ' + (e && e.message)]); }
let m_error_msg = "";
function add_error_msg(t) { m_error_msg += t; }
function c_error_msg() {
  for (let i = 0; i < N; i++) add_error_msg("ab");
  const h=new Error(m_error_msg);
  add_error_msg("X");
  return () => (h.message);
}
try { R.push(['error_msg', c_error_msg()]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
let m_string_obj = "";
function add_string_obj(t) { m_string_obj += t; }
function c_string_obj() {
  for (let i = 0; i < N; i++) add_string_obj("ab");
  const h=new String(m_string_obj);
  add_string_obj("X");
  return () => (String(h));
}
try { R.push(['string_obj', c_string_obj()]); } catch (e) { R.push(['string_obj', () => 'THROW ' + (e && e.message)]); }
let m_structured = "";
function add_structured(t) { m_structured += t; }
function c_structured() {
  for (let i = 0; i < N; i++) add_structured("ab");
  const h=structuredClone({p:m_structured});
  add_structured("X");
  return () => (h.p);
}
try { R.push(['structured', c_structured()]); } catch (e) { R.push(['structured', () => 'THROW ' + (e && e.message)]); }
let m_json_rt = "";
function add_json_rt(t) { m_json_rt += t; }
function c_json_rt() {
  for (let i = 0; i < N; i++) add_json_rt("ab");
  const h=JSON.parse(JSON.stringify({p:m_json_rt}));
  add_json_rt("X");
  return () => (h.p);
}
try { R.push(['json_rt', c_json_rt()]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
let m_tostring = "";
function add_tostring(t) { m_tostring += t; }
function c_tostring() {
  for (let i = 0; i < N; i++) add_tostring("ab");
  const h=m_tostring.toString();
  add_tostring("X");
  return () => (h);
}
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
let m_template = "";
function add_template(t) { m_template += t; }
function c_template() {
  for (let i = 0; i < N; i++) add_template("ab");
  const h=`${m_template}`;
  add_template("X");
  return () => (h);
}
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
let m_alias = "";
function add_alias(t) { m_alias += t; }
function c_alias() {
  for (let i = 0; i < N; i++) add_alias("ab");
  const h=m_alias;
  add_alias("X");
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
