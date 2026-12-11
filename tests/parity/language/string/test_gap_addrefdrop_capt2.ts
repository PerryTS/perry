// @ts-nocheck
// A sole-owned string grown by += handed to a runtime holder, appended to, then read through the holder
// (binding kind capt2).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_map_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Map(); h.set('k',s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['map_val', c_map_val()]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
function c_map_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Map(); h.set(s,1); return h; };
  const h = hold(0);
  s += "X";
  return () => ([...h.keys()][0]);
}
try { R.push(['map_key', c_map_key()]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
function c_set_add() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Set(); h.add(s); return h; };
  const h = hold(0);
  s += "X";
  return () => ([...h][0]);
}
try { R.push(['set_add', c_set_add()]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
function c_arr_idx() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[0]; h[0]=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_idx', c_arr_idx()]); } catch (e) { R.push(['arr_idx', () => 'THROW ' + (e && e.message)]); }
function c_arr_ext() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[]; h[3]=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h[3]);
}
try { R.push(['arr_ext', c_arr_ext()]); } catch (e) { R.push(['arr_ext', () => 'THROW ' + (e && e.message)]); }
function c_arr_push() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1]; h.push(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_push', c_arr_push()]); } catch (e) { R.push(['arr_push', () => 'THROW ' + (e && e.message)]); }
function c_arr_unshift() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1]; h.unshift(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_unshift', c_arr_unshift()]); } catch (e) { R.push(['arr_unshift', () => 'THROW ' + (e && e.message)]); }
function c_arr_fill() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Array(2).fill(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill', c_arr_fill()]); } catch (e) { R.push(['arr_fill', () => 'THROW ' + (e && e.message)]); }
function c_arr_fill_range() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1,2,3].fill(s,1,2); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_fill_range', c_arr_fill_range()]); } catch (e) { R.push(['arr_fill_range', () => 'THROW ' + (e && e.message)]); }
function c_arr_splice() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1,2]; h.splice(1,0,s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_splice', c_arr_splice()]); } catch (e) { R.push(['arr_splice', () => 'THROW ' + (e && e.message)]); }
function c_arr_with() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1].with(0,s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_with', c_arr_with()]); } catch (e) { R.push(['arr_with', () => 'THROW ' + (e && e.message)]); }
function c_arr_concat() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1].concat(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat', c_arr_concat()]); } catch (e) { R.push(['arr_concat', () => 'THROW ' + (e && e.message)]); }
function c_arr_concat_arr() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[1].concat([s]); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_concat_arr', c_arr_concat_arr()]); } catch (e) { R.push(['arr_concat_arr', () => 'THROW ' + (e && e.message)]); }
function c_arr_of() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=Array.of(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_of', c_arr_of()]); } catch (e) { R.push(['arr_of', () => 'THROW ' + (e && e.message)]); }
function c_arr_lit() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[s]; return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['arr_lit', c_arr_lit()]); } catch (e) { R.push(['arr_lit', () => 'THROW ' + (e && e.message)]); }
function c_arr_spread() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=[0, ...[s]]; return h; };
  const h = hold(0);
  s += "X";
  return () => (h[1]);
}
try { R.push(['arr_spread', c_arr_spread()]); } catch (e) { R.push(['arr_spread', () => 'THROW ' + (e && e.message)]); }
function c_obj_field() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={a:1}; h.a=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.a);
}
try { R.push(['obj_field', c_obj_field()]); } catch (e) { R.push(['obj_field', () => 'THROW ' + (e && e.message)]); }
function c_obj_new() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={}; h.p=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_new', c_obj_new()]); } catch (e) { R.push(['obj_new', () => 'THROW ' + (e && e.message)]); }
function c_obj_lit() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={p:s}; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_lit', c_obj_lit()]); } catch (e) { R.push(['obj_lit', () => 'THROW ' + (e && e.message)]); }
function c_obj_computed() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={}; h['k'+1]=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.k1);
}
try { R.push(['obj_computed', c_obj_computed()]); } catch (e) { R.push(['obj_computed', () => 'THROW ' + (e && e.message)]); }
function c_obj_spill() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={}; for(let i=0;i<40;i++) h['p'+i]=i; h.z=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.z);
}
try { R.push(['obj_spill', c_obj_spill()]); } catch (e) { R.push(['obj_spill', () => 'THROW ' + (e && e.message)]); }
function c_obj_dict() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={a:1,b:2}; delete h.a; h.c=s; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.c);
}
try { R.push(['obj_dict', c_obj_dict()]); } catch (e) { R.push(['obj_dict', () => 'THROW ' + (e && e.message)]); }
function c_obj_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={}; h[s]=1; return h; };
  const h = hold(0);
  s += "X";
  return () => (Object.keys(h)[0]);
}
try { R.push(['obj_key', c_obj_key()]); } catch (e) { R.push(['obj_key', () => 'THROW ' + (e && e.message)]); }
function c_obj_values() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=Object.values({p:s}); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['obj_values', c_obj_values()]); } catch (e) { R.push(['obj_values', () => 'THROW ' + (e && e.message)]); }
function c_obj_assign() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=Object.assign({}, {p:s}); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_assign', c_obj_assign()]); } catch (e) { R.push(['obj_assign', () => 'THROW ' + (e && e.message)]); }
function c_obj_spread() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h={...{p:s}}; return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['obj_spread', c_obj_spread()]); } catch (e) { R.push(['obj_spread', () => 'THROW ' + (e && e.message)]); }
function c_cls_field() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { class K{ constructor(v){ this.v=v; } } const h=new K(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.v);
}
try { R.push(['cls_field', c_cls_field()]); } catch (e) { R.push(['cls_field', () => 'THROW ' + (e && e.message)]); }
function c_promise() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=Promise.resolve(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['promise', c_promise()]); } catch (e) { R.push(['promise', () => 'THROW ' + (e && e.message)]); }
function c_promise_new() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Promise(r=>r(s)); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['promise_new', c_promise_new()]); } catch (e) { R.push(['promise_new', () => 'THROW ' + (e && e.message)]); }
function c_timer() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Promise(r=>setTimeout(r,0,s)); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['timer', c_timer()]); } catch (e) { R.push(['timer', () => 'THROW ' + (e && e.message)]); }
function c_gen_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=(function*(x){ yield x; })(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.next().value);
}
try { R.push(['gen_arg', c_gen_arg()]); } catch (e) { R.push(['gen_arg', () => 'THROW ' + (e && e.message)]); }
function c_args_strict() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=(function(){ 'use strict'; return arguments; })(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['args_strict', c_args_strict()]); } catch (e) { R.push(['args_strict', () => 'THROW ' + (e && e.message)]); }
function c_args_sloppy() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=(function(){ return arguments; })(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['args_sloppy', c_args_sloppy()]); } catch (e) { R.push(['args_sloppy', () => 'THROW ' + (e && e.message)]); }
function c_rest() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=((...a)=>a)(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['rest', c_rest()]); } catch (e) { R.push(['rest', () => 'THROW ' + (e && e.message)]); }
function c_apply() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=(function(){ return arguments; }).apply(null,[s]); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['apply', c_apply()]); } catch (e) { R.push(['apply', () => 'THROW ' + (e && e.message)]); }
function c_bind() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=(function(a){ return a; }).bind(null,s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h());
}
try { R.push(['bind', c_bind()]); } catch (e) { R.push(['bind', () => 'THROW ' + (e && e.message)]); }
function c_closure_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=((x)=>()=>x)(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h());
}
try { R.push(['closure_arg', c_closure_arg()]); } catch (e) { R.push(['closure_arg', () => 'THROW ' + (e && e.message)]); }
function c_re_exec() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=/b/.exec(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.input);
}
try { R.push(['re_exec', c_re_exec()]); } catch (e) { R.push(['re_exec', () => 'THROW ' + (e && e.message)]); }
function c_re_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.replace(/zzz/,'q'); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['re_replace_nomatch', c_re_replace_nomatch()]); } catch (e) { R.push(['re_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_lit_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.replace('zz','q'); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['lit_replace_nomatch', c_lit_replace_nomatch()]); } catch (e) { R.push(['lit_replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_trim_identity() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.trim(); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['trim_identity', c_trim_identity()]); } catch (e) { R.push(['trim_identity', () => 'THROW ' + (e && e.message)]); }
function c_split_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.split('zz'); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['split_nomatch', c_split_nomatch()]); } catch (e) { R.push(['split_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_re_split_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.split(/zz/); return h; };
  const h = hold(0);
  s += "X";
  return () => (h[0]);
}
try { R.push(['re_split_nomatch', c_re_split_nomatch()]); } catch (e) { R.push(['re_split_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_regexp_src() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new RegExp(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.source);
}
try { R.push(['regexp_src', c_regexp_src()]); } catch (e) { R.push(['regexp_src', () => 'THROW ' + (e && e.message)]); }
function c_error_msg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new Error(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.message);
}
try { R.push(['error_msg', c_error_msg()]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
function c_string_obj() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=new String(s); return h; };
  const h = hold(0);
  s += "X";
  return () => (String(h));
}
try { R.push(['string_obj', c_string_obj()]); } catch (e) { R.push(['string_obj', () => 'THROW ' + (e && e.message)]); }
function c_structured() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=structuredClone({p:s}); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['structured', c_structured()]); } catch (e) { R.push(['structured', () => 'THROW ' + (e && e.message)]); }
function c_json_rt() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=JSON.parse(JSON.stringify({p:s})); return h; };
  const h = hold(0);
  s += "X";
  return () => (h.p);
}
try { R.push(['json_rt', c_json_rt()]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
function c_tostring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s.toString(); return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
function c_template() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=`${s}`; return h; };
  const h = hold(0);
  s += "X";
  return () => (h);
}
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
function c_alias() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const hold = (t) => { const h=s; return h; };
  const h = hold(0);
  s += "X";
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
