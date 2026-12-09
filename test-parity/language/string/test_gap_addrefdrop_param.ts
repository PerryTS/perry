// @ts-nocheck
// A sole-owned string grown by += handed to a runtime holder, appended to, then read through the holder
// (binding kind param).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_map_val(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set('k',s);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['map_val', c_map_val("")]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
function c_map_key(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set(s,1);
  s += "X";
  return () => ([...h.keys()][0]);
}
try { R.push(['map_key', c_map_key("")]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
function c_set_add(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Set(); h.add(s);
  s += "X";
  return () => ([...h][0]);
}
try { R.push(['set_add', c_set_add("")]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
function c_weakmap_val(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const k={}; const h=new WeakMap(); h.set(k,s);
  s += "X";
  return () => (h.get(k));
}
try { R.push(['weakmap_val', c_weakmap_val("")]); } catch (e) { R.push(['weakmap_val', () => 'THROW ' + (e && e.message)]); }
function c_arr_idx(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[0]; h[0]=s;
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_idx', c_arr_idx("")]); } catch (e) { R.push(['arr_idx', () => 'THROW ' + (e && e.message)]); }
function c_arr_ext(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[]; h[3]=s;
  s += "X";
  return () => (h[3]);
}
try { R.push(['arr_ext', c_arr_ext("")]); } catch (e) { R.push(['arr_ext', () => 'THROW ' + (e && e.message)]); }
function c_arr_push(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.push(s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_push', c_arr_push("")]); } catch (e) { R.push(['arr_push', () => 'THROW ' + (e && e.message)]); }
function c_arr_unshift(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.unshift(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_unshift', c_arr_unshift("")]); } catch (e) { R.push(['arr_unshift', () => 'THROW ' + (e && e.message)]); }
function c_arr_fill(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Array(2).fill(s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill', c_arr_fill("")]); } catch (e) { R.push(['arr_fill', () => 'THROW ' + (e && e.message)]); }
function c_arr_fill_range(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1,2,3].fill(s,1,2);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill_range', c_arr_fill_range("")]); } catch (e) { R.push(['arr_fill_range', () => 'THROW ' + (e && e.message)]); }
function c_arr_splice(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1,2]; h.splice(1,0,s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_splice', c_arr_splice("")]); } catch (e) { R.push(['arr_splice', () => 'THROW ' + (e && e.message)]); }
function c_arr_with(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].with(0,s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_with', c_arr_with("")]); } catch (e) { R.push(['arr_with', () => 'THROW ' + (e && e.message)]); }
function c_arr_concat(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].concat(s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat', c_arr_concat("")]); } catch (e) { R.push(['arr_concat', () => 'THROW ' + (e && e.message)]); }
function c_arr_concat_arr(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].concat([s]);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat_arr', c_arr_concat_arr("")]); } catch (e) { R.push(['arr_concat_arr', () => 'THROW ' + (e && e.message)]); }
function c_arr_of(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=Array.of(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_of', c_arr_of("")]); } catch (e) { R.push(['arr_of', () => 'THROW ' + (e && e.message)]); }
function c_arr_lit(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[s];
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_lit', c_arr_lit("")]); } catch (e) { R.push(['arr_lit', () => 'THROW ' + (e && e.message)]); }
function c_arr_spread(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=[0, ...[s]];
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_spread', c_arr_spread("")]); } catch (e) { R.push(['arr_spread', () => 'THROW ' + (e && e.message)]); }
function c_obj_field(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={a:1}; h.a=s;
  s += "X";
  return () => (h.a);
}
try { R.push(['obj_field', c_obj_field("")]); } catch (e) { R.push(['obj_field', () => 'THROW ' + (e && e.message)]); }
function c_obj_new(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h.p=s;
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_new', c_obj_new("")]); } catch (e) { R.push(['obj_new', () => 'THROW ' + (e && e.message)]); }
function c_obj_lit(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={p:s};
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_lit', c_obj_lit("")]); } catch (e) { R.push(['obj_lit', () => 'THROW ' + (e && e.message)]); }
function c_obj_computed(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h['k'+1]=s;
  s += "X";
  return () => (h.k1);
}
try { R.push(['obj_computed', c_obj_computed("")]); } catch (e) { R.push(['obj_computed', () => 'THROW ' + (e && e.message)]); }
function c_obj_spill(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; for(let i=0;i<40;i++) h['p'+i]=i; h.z=s;
  s += "X";
  return () => (h.z);
}
try { R.push(['obj_spill', c_obj_spill("")]); } catch (e) { R.push(['obj_spill', () => 'THROW ' + (e && e.message)]); }
function c_obj_dict(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={a:1,b:2}; delete h.a; h.c=s;
  s += "X";
  return () => (h.c);
}
try { R.push(['obj_dict', c_obj_dict("")]); } catch (e) { R.push(['obj_dict', () => 'THROW ' + (e && e.message)]); }
function c_obj_key(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; h[s]=1;
  s += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['obj_key', c_obj_key("")]); } catch (e) { R.push(['obj_key', () => 'THROW ' + (e && e.message)]); }
function c_obj_values(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.values({p:s});
  s += "X";
  return () => (h[0]);
}
try { R.push(['obj_values', c_obj_values("")]); } catch (e) { R.push(['obj_values', () => 'THROW ' + (e && e.message)]); }
function c_obj_assign(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.assign({}, {p:s});
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_assign', c_obj_assign("")]); } catch (e) { R.push(['obj_assign', () => 'THROW ' + (e && e.message)]); }
function c_obj_spread(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h={...{p:s}};
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_spread', c_obj_spread("")]); } catch (e) { R.push(['obj_spread', () => 'THROW ' + (e && e.message)]); }
function c_cls_field(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  class K{ constructor(v){ this.v=v; } } const h=new K(s);
  s += "X";
  return () => (h.v);
}
try { R.push(['cls_field', c_cls_field("")]); } catch (e) { R.push(['cls_field', () => 'THROW ' + (e && e.message)]); }
function c_promise(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.resolve(s);
  s += "X";
  return () => (h);
}
try { R.push(['promise', c_promise("")]); } catch (e) { R.push(['promise', () => 'THROW ' + (e && e.message)]); }
function c_promise_new(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>r(s));
  s += "X";
  return () => (h);
}
try { R.push(['promise_new', c_promise_new("")]); } catch (e) { R.push(['promise_new', () => 'THROW ' + (e && e.message)]); }
function c_timer(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>setTimeout(r,0,s));
  s += "X";
  return () => (h);
}
try { R.push(['timer', c_timer("")]); } catch (e) { R.push(['timer', () => 'THROW ' + (e && e.message)]); }
function c_gen_arg(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function*(x){ yield x; })(s);
  s += "X";
  return () => (h.next().value);
}
try { R.push(['gen_arg', c_gen_arg("")]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
function c_args_strict(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ 'use strict'; return arguments; })(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['args_strict', c_args_strict("")]); } catch (e) { R.push(['args_strict', () => 'THROW ' + (e && e.message)]); }
function c_args_sloppy(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ return arguments; })(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['args_sloppy', c_args_sloppy("")]); } catch (e) { R.push(['args_sloppy', () => 'THROW ' + (e && e.message)]); }
function c_rest(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=((...a)=>a)(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['rest', c_rest("")]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
function c_apply(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(){ return arguments; }).apply(null,[s]);
  s += "X";
  return () => (h[0]);
}
try { R.push(['apply', c_apply("")]); } catch (e) { R.push(['apply', () => 'THROW ' + (e && e.message)]); }
function c_bind(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=(function(a){ return a; }).bind(null,s);
  s += "X";
  return () => (h());
}
try { R.push(['bind', c_bind("")]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
function c_closure_arg(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=((x)=>()=>x)(s);
  s += "X";
  return () => (h());
}
try { R.push(['closure_arg', c_closure_arg("")]); } catch (e) { R.push(['closure_arg', () => 'THROW ' + (e && e.message)]); }
function c_re_exec(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=/b/.exec(s);
  s += "X";
  return () => (h.input);
}
try { R.push(['re_exec', c_re_exec("")]); } catch (e) { R.push(['re_exec', () => 'THROW ' + (e && e.message)]); }
function c_re_replace_nomatch(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.replace(/zzz/,'q');
  s += "X";
  return () => (h);
}
try { R.push(['re_replace_nomatch', c_re_replace_nomatch("")]); } catch (e) { R.push(['re_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_lit_replace_nomatch(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.replace('zz','q');
  s += "X";
  return () => (h);
}
try { R.push(['lit_replace_nomatch', c_lit_replace_nomatch("")]); } catch (e) { R.push(['lit_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_trim_identity(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.trim();
  s += "X";
  return () => (h);
}
try { R.push(['trim_identity', c_trim_identity("")]); } catch (e) { R.push(['trim_identity', () => 'THROW ' + (e && e.message)]); }
function c_split_nomatch(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.split('zz');
  s += "X";
  return () => (h[0]);
}
try { R.push(['split_nomatch', c_split_nomatch("")]); } catch (e) { R.push(['split_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_re_split_nomatch(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.split(/zz/);
  s += "X";
  return () => (h[0]);
}
try { R.push(['re_split_nomatch', c_re_split_nomatch("")]); } catch (e) { R.push(['re_split_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_regexp_src(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new RegExp(s);
  s += "X";
  return () => (h.source);
}
try { R.push(['regexp_src', c_regexp_src("")]); } catch (e) { R.push(['regexp_src', () => 'THROW ' + (e && e.message)]); }
function c_error_msg(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Error(s);
  s += "X";
  return () => (h.message);
}
try { R.push(['error_msg', c_error_msg("")]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
function c_string_obj(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=new String(s);
  s += "X";
  return () => (String(h));
}
try { R.push(['string_obj', c_string_obj("")]); } catch (e) { R.push(['string_obj', () => 'THROW ' + (e && e.message)]); }
function c_structured(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=structuredClone({p:s});
  s += "X";
  return () => (h.p);
}
try { R.push(['structured', c_structured("")]); } catch (e) { R.push(['structured', () => 'THROW ' + (e && e.message)]); }
function c_json_rt(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=JSON.parse(JSON.stringify({p:s}));
  s += "X";
  return () => (h.p);
}
try { R.push(['json_rt', c_json_rt("")]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
function c_tostring(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.toString();
  s += "X";
  return () => (h);
}
try { R.push(['tostring', c_tostring("")]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
function c_template(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=`${s}`;
  s += "X";
  return () => (h);
}
try { R.push(['template', c_template("")]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
function c_alias(s) {
  void arguments.length;
  for (let i = 0; i < N; i++) s += "ab";
  const h=s;
  s += "X";
  return () => (h);
}
try { R.push(['alias', c_alias("")]); } catch (e) { R.push(['alias', () => 'THROW ' + (e && e.message)]); }
function c_args_get(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  const t = arguments[0];
  p += "X";
  return () => t;
}
try { R.push(['args_get', c_args_get("")]); } catch (e) { R.push(['args_get', () => 'THROW ' + (e && e.message)]); }
function c_args_get_map(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  const h = new Map(); h.set('k', arguments[0]);
  p += "X";
  return () => h.get('k');
}
try { R.push(['args_get_map', c_args_get_map("")]); } catch (e) { R.push(['args_get_map', () => 'THROW ' + (e && e.message)]); }
function c_args_unmap(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  Object.defineProperty(arguments, '0', { writable: false });
  p += "X";
  return () => [arguments[0], p];
}
try { R.push(['args_unmap', c_args_unmap("")]); } catch (e) { R.push(['args_unmap', () => 'THROW ' + (e && e.message)]); }
function c_args_unmap_delete(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  const a = arguments;
  const h = [a[0]];
  p += "X";
  return () => [h[0], a[0], p];
}
try { R.push(['args_read_arr', c_args_unmap_delete("")]); } catch (e) { R.push(['args_read_arr', () => 'THROW ' + (e && e.message)]); }
function c_args_spread(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  const h = [...arguments];
  p += "X";
  return () => h[0];
}
try { R.push(['args_spread', c_args_spread("")]); } catch (e) { R.push(['args_spread', () => 'THROW ' + (e && e.message)]); }
function c_args_slice(p) {
  void arguments.length;
  for (let i = 0; i < N; i++) p += "ab";
  const h = Array.prototype.slice.call(arguments);
  p += "X";
  return () => h[0];
}
try { R.push(['args_slice', c_args_slice("")]); } catch (e) { R.push(['args_slice', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v;
    try { const g = await f; v = await g(); } catch (e) { v = 'THROW ' + (e && e.message); }
    console.log(n, JSON.stringify(v));
  }
})();
